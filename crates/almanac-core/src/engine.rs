//! The bundled engine: llama.cpp's `llama-server`, started as a child process on a private
//! localhost port with a random API key, and stopped when Almanac stops.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::llm::Llm;
use crate::models::ModelFile;
use crate::workspace::Workspace;

pub const TARGET: &str = env!("ALMANAC_TARGET");

fn exe_name(base: &str) -> String {
    if cfg!(windows) { format!("{base}.exe") } else { base.to_owned() }
}

/// Where the engine binary is: `$ALMANAC_ENGINE`; next to the running program (how the apps ship
/// it); else `engine/bin/` in a source checkout the program was built from.
pub fn find_binary() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("ALMANAC_ENGINE") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
        bail!("ALMANAC_ENGINE is set to {}, which isn't a file", p.display());
    }
    let names = [exe_name("llama-server"), exe_name(&format!("llama-server-{TARGET}"))];
    crate::bundle::find(&names).context(
        "Can't find the engine (llama-server) next to Almanac. If you built Almanac from source, run engine/build.sh.",
    )
}

#[derive(Debug, Clone)]
pub struct EngineOptions {
    pub model: ModelFile,
    pub context: u32,
    pub gpu_layers: i32,
    pub threads: u32,
    /// Tokens of reasoning per answer: -1 no limit, 0 none.
    pub reasoning_budget: i32,
    pub log_path: PathBuf,
    /// Where to note the engine's process id, so a later run can stop it if Almanac was killed.
    pub run_dir: PathBuf,
    /// It runs a speech model (see [`crate::voice`]), not a chat model: no reasoning settings, and
    /// it doesn't start without the model's projector, which is what hears or speaks.
    pub speech: bool,
}

impl EngineOptions {
    pub fn from_workspace(ws: &Workspace, model: ModelFile) -> Self {
        let s = &ws.settings;
        EngineOptions {
            model,
            context: s.engine.context,
            gpu_layers: s.engine.gpu_layers,
            threads: s.engine.threads,
            reasoning_budget: s.agent.reasoning_budget(),
            log_path: ws.logs_dir().join("engine.log"),
            run_dir: ws.state_dir().join("run"),
            speech: false,
        }
    }

    /// For a speech model, in an engine of its own beside the chat model's. `log` names its log.
    pub fn for_speech(ws: &Workspace, model: ModelFile, log: &str) -> Self {
        EngineOptions {
            model,
            // Room for about ten minutes of audio.
            context: 16384,
            gpu_layers: ws.settings.engine.gpu_layers,
            threads: ws.settings.engine.threads,
            reasoning_budget: 0,
            log_path: ws.logs_dir().join(log),
            run_dir: ws.state_dir().join("run"),
            speech: true,
        }
    }
}

/// What the loaded model's chat template supports, from the engine's /props.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TemplateCaps {
    pub supports_tools: bool,
    pub supports_tool_calls: bool,
    pub supports_parallel_tool_calls: bool,
    pub supports_reasoning_effort: bool,
    pub reasoning_effort_levels: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Props {
    chat_template_caps: TemplateCaps,
    modalities: Modalities,
    default_generation_settings: GenerationSettings,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct GenerationSettings {
    n_ctx: Option<u32>,
}

impl Props {
    /// A model may support fewer tokens than the configured cache holds.
    fn context(&self, requested: u32) -> u32 {
        match self.default_generation_settings.n_ctx {
            Some(limit) if limit > 0 => requested.min(limit),
            _ => requested,
        }
    }
}

#[cfg(test)]
#[test]
fn context_respects_the_engines_slot_limit() {
    let props: Props = serde_json::from_str(r#"{"default_generation_settings":{"n_ctx":4096}}"#).unwrap();
    assert_eq!(props.context(8192), 4096);
    assert_eq!(props.context(2048), 2048);
    assert_eq!(Props::default().context(8192), 8192);
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Modalities {
    pub vision: bool,
}

pub struct Engine {
    child: tokio::process::Child,
    _registered: Registered,
    _guard: Guard,
    pub model: ModelFile,
    pub context: u32,
    pub caps: TemplateCaps,
    /// The model can see images: its vision projector is loaded.
    pub vision: bool,
    /// The model has a vision projector, but the engine couldn't start with it.
    pub vision_failed: bool,
    pub llm: Llm,
    pub log_path: PathBuf,
}

impl Engine {
    /// Starts the engine and waits until the model is loaded.
    pub async fn start(opts: EngineOptions) -> Result<Engine> {
        Self::start_with(find_binary()?, opts).await
    }

    /// Starts the engine with the model's vision projector, when there is one beside it. If it
    /// won't start with it, it starts without: the model still answers, without seeing images.
    pub async fn start_with(binary: PathBuf, opts: EngineOptions) -> Result<Engine> {
        if opts.model.mmproj.is_none() || opts.speech {
            return Self::launch(binary, opts).await;
        }
        let without = EngineOptions { model: ModelFile { mmproj: None, ..opts.model.clone() }, ..opts.clone() };
        match Self::launch(binary.clone(), opts).await {
            Ok(engine) => Ok(engine),
            Err(e) => {
                eprintln!("The engine didn't start with the vision projector, so it's starting without it: {e:#}");
                let mut engine = Self::launch(binary, without).await?;
                engine.vision_failed = true;
                Ok(engine)
            }
        }
    }

    async fn launch(binary: PathBuf, opts: EngineOptions) -> Result<Engine> {
        stop_orphans(&opts.run_dir);
        let port = free_port()?;
        let key = random_key();
        if let Some(dir) = opts.log_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let log =
            std::fs::File::create(&opts.log_path).with_context(|| format!("creating {}", opts.log_path.display()))?;

        let mut cmd = tokio::process::Command::new(&binary);
        cmd.arg("--model").arg(&opts.model.path);
        if let Some(projector) = &opts.model.mmproj {
            cmd.arg("--mmproj").arg(projector);
        }
        configure_listener(&mut cmd, port, &key);
        cmd.args(["--ctx-size", &opts.context.to_string(), "--gpu-layers", &opts.gpu_layers.to_string()]);
        configure_generation(&mut cmd);
        if opts.threads > 0 {
            cmd.args(["--threads", &opts.threads.to_string()]);
        }
        if opts.speech {
            // Every recording is new, so a prompt cache (up to 8 GB by default) would only hold
            // recordings that never come back.
            cmd.args(["--cache-ram", "0"]);
        } else {
            cmd.args(["--reasoning-budget", &opts.reasoning_budget.to_string()]);
        }
        if opts.reasoning_budget > 0 && !opts.speech {
            cmd.args([
                "--reasoning-budget-message",
                "\n\nI've thought about this long enough. Time to answer with what I have.\n",
            ]);
        }
        cmd.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
        cmd.kill_on_drop(true);
        // Its own process group, so Ctrl-C in a terminal (which stops an answer) doesn't stop the engine.
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x0000_0200 | 0x0800_0000); // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        // On Linux the kernel stops the engine if Almanac dies, however it dies (see `Guard`).
        #[cfg(target_os = "linux")]
        // SAFETY: prctl is async-signal-safe and touches only the new process.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }

        let mut child = cmd.spawn().with_context(|| format!("starting {}", binary.display()))?;
        // Noted until the engine stops, including when this start is abandoned midway (the
        // future dropped): the child is then killed on drop, and this forgets it.
        let pidfile = opts.run_dir.join(format!("engine-{}-{}.pid", std::process::id(), child.id().unwrap_or(0)));
        let registered = Registered::new(child.id(), pidfile);
        let guard = Guard::new(&child);

        let llm = Llm::new(format!("http://127.0.0.1:{port}"), key);
        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                bail!("The engine stopped while loading the model ({status}).\n{}", log_tail(&opts.log_path, 15));
            }
            match llm.health().await {
                Ok(true) => break,
                _ if started.elapsed() > Duration::from_secs(900) => {
                    let _ = child.kill().await;
                    bail!("The engine took more than 15 minutes to load the model.\n{}", log_tail(&opts.log_path, 15));
                }
                _ => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
        let props: Props = llm.get_json("/props").await.unwrap_or_default();
        Ok(Engine {
            child,
            _registered: registered,
            _guard: guard,
            model: opts.model,
            context: props.context(opts.context),
            caps: props.chat_template_caps,
            vision: props.modalities.vision,
            vision_failed: false,
            llm,
            log_path: opts.log_path,
        })
    }

    pub fn supports_tools(&self) -> bool {
        self.caps.supports_tools || self.caps.supports_tool_calls
    }

    /// The engine's process id, for stopping it from a signal handler.
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Stops the engine if Almanac dies without stopping it (force quit, crash), so a model doesn't
/// keep its memory until Almanac next starts.
///
/// - Linux: the kernel does it (`PR_SET_PDEATHSIG`, set as the engine starts).
/// - macOS: a watcher: this program, started again as `PROGRAM __engine-watch OWNER ENGINE`.
/// - Windows: a job object, which ends the engine when its last handle (ours) closes.
///
/// If none of these could be set up, the pidfile catches the engine the next time Almanac starts.
struct Guard {
    #[cfg(target_os = "macos")]
    _watcher: Option<tokio::process::Child>,
    #[cfg(windows)]
    _job: Option<job::Job>,
}

impl Guard {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(unused_variables))]
    fn new(engine: &tokio::process::Child) -> Guard {
        Guard {
            #[cfg(target_os = "macos")]
            _watcher: engine.id().filter(|_| crate::helpers_available()).and_then(|pid| {
                let mut cmd = tokio::process::Command::new(std::env::current_exe().ok()?);
                cmd.args(["__engine-watch", &std::process::id().to_string(), &pid.to_string()]);
                cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                // Stopped with the engine; its own process group, so Ctrl-C doesn't stop it.
                cmd.kill_on_drop(true).process_group(0);
                cmd.spawn().ok()
            }),
            #[cfg(windows)]
            _job: engine.raw_handle().and_then(job::Job::for_process),
        }
    }
}

/// The engine watcher (macOS): stops the engine (ENGINE) once Almanac (OWNER) is gone, and quits
/// once the engine is.
pub(crate) fn watch_main(mut args: impl Iterator<Item = String>) -> ! {
    let mut pid = || args.next().and_then(|a| a.parse::<u32>().ok());
    let (Some(owner), Some(engine)) = (pid(), pid()) else {
        eprintln!("usage: __engine-watch OWNER ENGINE");
        std::process::exit(2);
    };
    #[cfg(unix)]
    {
        // SAFETY: changes only how this process handles signals.
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
            libc::signal(libc::SIGHUP, libc::SIG_IGN);
        }
        loop {
            std::thread::sleep(Duration::from_millis(250));
            if !process_alive(engine) {
                std::process::exit(0);
            }
            // Its parent is the owner until the owner dies.
            // SAFETY: getppid has no preconditions.
            if unsafe { libc::getppid() } as u32 != owner {
                kill_engine(engine, false);
                for _ in 0..50 {
                    std::thread::sleep(Duration::from_millis(100));
                    if !process_alive(engine) {
                        std::process::exit(0);
                    }
                }
                kill_engine(engine, true);
                std::process::exit(0);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (owner, engine);
        eprintln!("the engine watcher is only used on macOS");
        std::process::exit(2);
    }
}

#[cfg(windows)]
mod job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    /// A job holding the engine: Windows ends it when the job's last handle closes, which
    /// happens when this is dropped or when Almanac exits, however it exits.
    pub struct Job(HANDLE);

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn for_process(process: std::os::windows::io::RawHandle) -> Option<Job> {
            // SAFETY: plain Win32 calls on a handle we own; the job is closed if setting it up fails.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let job = Job(job);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const std::ffi::c_void,
                    std::mem::size_of_val(&info) as u32,
                );
                (set != 0 && AssignProcessToJobObject(job.0, process as HANDLE) != 0).then_some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closes the handle this owns, once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// An engine this process started: in the list for stopping it when the process is killed,
/// and in a pidfile for stopping it next time if the process dies outright.
struct Registered {
    pid: Option<u32>,
    pidfile: PathBuf,
}

impl Registered {
    fn new(pid: Option<u32>, pidfile: PathBuf) -> Registered {
        if let Some(pid) = pid {
            running().lock().unwrap().push((pid, pidfile.clone()));
            if let Some(dir) = pidfile.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&pidfile, pid.to_string());
        }
        Registered { pid, pidfile }
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        if let Some(pid) = self.pid {
            running().lock().unwrap().retain(|(p, _)| *p != pid);
        }
        let _ = std::fs::remove_file(&self.pidfile);
    }
}

/// Engines this process has started and not yet stopped (with their pidfiles), for stopping
/// them when it's killed.
fn running() -> &'static std::sync::Mutex<Vec<(u32, PathBuf)>> {
    static RUNNING: std::sync::Mutex<Vec<(u32, PathBuf)>> = std::sync::Mutex::new(Vec::new());
    &RUNNING
}

/// Stops every engine this process started, right away. For when the process is about to exit,
/// so nothing else will tidy up: removes their pidfiles too.
pub fn stop_all_now() {
    let engines = std::mem::take(&mut *running().lock().unwrap());
    for (pid, pidfile) in engines {
        kill_now(pid);
        let _ = std::fs::remove_file(pidfile);
    }
}

/// When this process is told to stop (SIGTERM), its terminal closes (SIGHUP) or, with
/// `interrupt`, on Ctrl-C (SIGINT), stops its engines before exiting: they hold the model in
/// memory, and Drop doesn't run. Call once, inside the Tokio runtime.
pub fn stop_engines_on_exit_signals(interrupt: bool) {
    #[cfg(unix)]
    tokio::spawn(async move {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut hup), Ok(mut term), Ok(mut int)) =
            (signal(SignalKind::hangup()), signal(SignalKind::terminate()), signal(SignalKind::interrupt()))
        else {
            return;
        };
        let code = tokio::select! {
            _ = hup.recv() => 129,
            _ = term.recv() => 143,
            _ = int.recv(), if interrupt => 130,
        };
        stop_all_now();
        std::process::exit(code);
    });
    #[cfg(windows)]
    tokio::spawn(async move {
        let Ok(mut close) = tokio::signal::windows::ctrl_close() else { return };
        let mut c = tokio::signal::windows::ctrl_c().ok();
        tokio::select! {
            _ = close.recv() => {}
            _ = async { match c.as_mut() { Some(c) if interrupt => { c.recv().await; } _ => std::future::pending::<()>().await } } => {}
        }
        stop_all_now();
        std::process::exit(1);
    });
}

/// Stops an engine by process id, right away. For signal handlers, where Drop won't run.
pub fn kill_now(pid: u32) {
    #[cfg(unix)]
    // SAFETY: sends SIGKILL to the engine's process.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).output();
    }
}

fn configure_generation(cmd: &mut tokio::process::Command) {
    // Each chat budgets against the full context. One slot lets llama-server queue
    // overlapping requests, including title generation, without oversubscribing it.
    cmd.args(["--parallel", "1", "--no-webui", "--offline", "--jinja"]);
}

fn configure_listener(cmd: &mut tokio::process::Command, port: u16, key: &str) {
    // Command lines can be visible to other users. Give the key only to the child, and
    // don't let a key file inherited from another llama.cpp setup add more valid keys.
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    cmd.env("LLAMA_API_KEY", key).env_remove("LLAMA_ARG_API_KEY_FILE");
}

fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn random_key() -> String {
    let bytes: [u8; 24] = rand::random();
    hex::encode(bytes)
}

fn log_tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Stops engines left running by Almanac processes that no longer exist (killed, or crashed).
fn stop_orphans(run_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(run_dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // engine-<owner>-<engine>.pid (or engine-<owner>.pid, from older versions)
        let Some(ids) = name.strip_prefix("engine-").and_then(|n| n.strip_suffix(".pid")) else { continue };
        let Ok(owner) = ids.split('-').next().unwrap_or_default().parse::<u32>() else { continue };
        if process_alive(owner) {
            continue;
        }
        if let Ok(pid) = std::fs::read_to_string(entry.path()).unwrap_or_default().trim().parse::<u32>() {
            kill_engine(pid, false);
        }
        let _ = std::fs::remove_file(entry.path());
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// Stops an engine by its process id (SIGTERM, or SIGKILL when `force`), only if it is still an
/// engine: the id may have been reused by an unrelated program.
#[cfg(unix)]
fn kill_engine(pid: u32, force: bool) {
    let out = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "comm="]).output();
    if out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("llama-server")) {
        // SAFETY: signals a process we started.
        unsafe {
            libc::kill(pid as libc::pid_t, if force { libc::SIGKILL } else { libc::SIGTERM });
        }
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
}

#[cfg(windows)]
fn kill_engine(pid: u32, _force: bool) {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output();
    if out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("llama-server")) {
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_generations_queue_for_one_full_context_slot() {
        let mut cmd = tokio::process::Command::new("llama-server");
        configure_generation(&mut cmd);
        let args = cmd.as_std().get_args().collect::<Vec<_>>();
        assert!(args.windows(2).any(|pair| pair == ["--parallel", "1"]));
        assert!(args.contains(&std::ffi::OsStr::new("--no-webui")));
    }

    #[test]
    fn engine_key_is_private_to_the_child_environment() {
        let mut cmd = tokio::process::Command::new("llama-server");
        cmd.env("LLAMA_API_KEY", "old").env("LLAMA_ARG_API_KEY_FILE", "old.keys");
        let key = random_key();
        configure_listener(&mut cmd, 2345, &key);
        let cmd = cmd.as_std();
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--host", "127.0.0.1", "--port", "2345"]);
        let env = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(env[std::ffi::OsStr::new("LLAMA_API_KEY")], Some(std::ffi::OsStr::new(&key)));
        assert_eq!(env[std::ffi::OsStr::new("LLAMA_ARG_API_KEY_FILE")], None);
    }
}
