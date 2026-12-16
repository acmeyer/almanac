//! Running commands for the assistant inside an OS sandbox.
//!
//! A command may read system files (programs, libraries) and the folders it was given, write
//! only to writable folders and its own temporary folder, and use the network only when allowed.
//!
//! | OS | Mechanism |
//! |---|---|
//! | macOS | Seatbelt: `sandbox-exec` with a generated profile |
//! | Linux | Landlock (files) and seccomp (network), applied by `almanac __sandbox` before it runs the command |
//! | Windows | none yet: every command needs the person's approval |

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
mod macos;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// On Linux, sandboxed commands are run by the program itself, started again as
/// `PROGRAM __sandbox POLICY SCRIPT` (see [`crate::run_helper_if_asked`]). Landlock and seccomp
/// apply to the calling thread, which is why that runs before any threads start.
pub(crate) fn helper_main(mut args: impl Iterator<Item = String>) -> ! {
    #[cfg(target_os = "linux")]
    {
        match (args.next(), args.next()) {
            (Some(policy), Some(script)) => {
                // Only returns if it couldn't run the command.
                if let Err(e) = linux::helper_main(&policy, &script) {
                    eprintln!("Almanac's sandbox couldn't start: {e:#}");
                }
            }
            _ => eprintln!("usage: __sandbox POLICY SCRIPT"),
        }
        std::process::exit(126);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = args.next();
        eprintln!("the sandbox helper is only used on Linux");
        std::process::exit(2);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Policy {
    /// Folders (and files) commands may read, besides system locations.
    pub readable: Vec<PathBuf>,
    /// Folders (and files) commands may write. Always readable too.
    pub writable: Vec<PathBuf>,
    /// Inside readable or writable folders, but never writable (Almanac's own settings and state).
    pub protected: Vec<PathBuf>,
    pub network: bool,
    /// The command's temporary folder (TMPDIR), always writable.
    pub tmp_dir: PathBuf,
    /// The home folder commands see (HOME), always writable.
    pub home_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Kind {
    Seatbelt,
    Landlock,
    None,
}

/// Which sandbox this computer can use.
/// Keep the same sandbox between the approval check and launch. If it later fails
/// to start, return the error instead of falling back to an unrestricted command.
pub fn kind() -> Kind {
    static KIND: std::sync::OnceLock<Kind> = std::sync::OnceLock::new();
    *KIND.get_or_init(detect)
}

fn detect() -> Kind {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/sandbox-exec").exists() {
            return Kind::Seatbelt;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if linux::landlock_supported() {
            return Kind::Landlock;
        }
    }
    Kind::None
}

#[derive(Debug, Clone)]
pub struct Output {
    /// stdout and stderr together, in order.
    pub text: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    /// Bytes of output dropped beyond the limit.
    pub dropped: usize,
}

const MAX_CAPTURE: usize = 4 * 1024 * 1024;

/// Runs a shell command line in the sandbox (or, where there is none, directly).
pub async fn run(
    policy: &Policy,
    script: &str,
    cwd: &Path,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Output> {
    std::fs::create_dir_all(&policy.tmp_dir)?;
    std::fs::create_dir_all(&policy.home_dir)?;
    let mut cmd = command(policy, script)?;
    cmd.current_dir(cwd);
    cmd.env_clear();
    for (k, v) in environment(policy) {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = cmd.spawn().context("starting the command")?;
    let pid = child.id();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut captured: Vec<u8> = Vec::new();
    let mut dropped = 0usize;
    let mut out_buf = [0u8; 8192];
    let mut err_buf = [0u8; 8192];
    let (mut out_open, mut err_open) = (true, true);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut timed_out = false;
    let mut cancelled = false;

    let mut keep = |bytes: &[u8], captured: &mut Vec<u8>| {
        let room = MAX_CAPTURE.saturating_sub(captured.len());
        captured.extend_from_slice(&bytes[..bytes.len().min(room)]);
        dropped += bytes.len().saturating_sub(room);
    };

    while out_open || err_open {
        tokio::select! {
            n = stdout.read(&mut out_buf), if out_open => match n {
                Ok(0) | Err(_) => out_open = false,
                Ok(n) => keep(&out_buf[..n], &mut captured),
            },
            n = stderr.read(&mut err_buf), if err_open => match n {
                Ok(0) | Err(_) => err_open = false,
                Ok(n) => keep(&err_buf[..n], &mut captured),
            },
            _ = &mut deadline => { timed_out = true; break; }
            _ = cancel.cancelled() => { cancelled = true; break; }
        }
    }
    if timed_out || cancelled {
        kill_tree(pid);
        let _ = child.kill().await;
    }
    // A command can close its output and keep running (a background process): don't wait forever.
    let status = match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(status) => status.ok(),
        Err(_) => {
            kill_tree(pid);
            let _ = child.kill().await;
            None
        }
    };
    Ok(Output {
        text: String::from_utf8_lossy(&captured).to_string(),
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        cancelled,
        dropped,
    })
}

#[cfg(unix)]
fn kill_tree(pid: Option<u32>) {
    if let Some(pid) = pid {
        // SAFETY: the command runs in its own process group, whose id is its pid.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
fn kill_tree(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
    }
}

/// The program, arguments and sandbox wrapper for a command line.
fn command(policy: &Policy, script: &str) -> Result<tokio::process::Command> {
    // stderr joins stdout so the two stay in order.
    #[cfg(unix)]
    let script = format!("exec 2>&1\n{script}");
    match kind() {
        #[cfg(target_os = "macos")]
        Kind::Seatbelt => Ok(macos::command(policy, &script)),
        #[cfg(target_os = "linux")]
        Kind::Landlock => linux::command(policy, &script),
        _ => {
            let _ = policy;
            #[cfg(windows)]
            {
                let mut cmd = tokio::process::Command::new("powershell.exe");
                cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script]);
                Ok(cmd)
            }
            #[cfg(not(windows))]
            {
                let mut cmd = tokio::process::Command::new("/bin/bash");
                cmd.arg("-c").arg(script);
                Ok(cmd)
            }
        }
    }
}

/// A small, clean environment: nothing from Almanac's own environment (which may hold secrets)
/// except what programs need to run.
fn environment(policy: &Policy) -> Vec<(String, String)> {
    let mut env = Vec::new();
    for key in ["PATH", "LANG", "LC_ALL", "LC_CTYPE", "USER", "LOGNAME", "SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT"] {
        if let Ok(v) = std::env::var(key) {
            env.push((key.to_owned(), v));
        }
    }
    if !env.iter().any(|(k, _)| k == "LANG") {
        env.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    let tmp = policy.tmp_dir.to_string_lossy().to_string();
    let home = policy.home_dir.to_string_lossy().to_string();
    env.extend([
        ("HOME".into(), home.clone()),
        ("TMPDIR".into(), format!("{tmp}/")),
        ("TMP".into(), tmp.clone()),
        ("TEMP".into(), tmp),
        ("TERM".into(), "dumb".into()),
        ("NO_COLOR".into(), "1".into()),
        ("PAGER".into(), "cat".into()),
        ("GIT_PAGER".into(), "cat".into()),
        ("XDG_CONFIG_HOME".into(), format!("{home}/.config")),
        ("XDG_CACHE_HOME".into(), format!("{home}/.cache")),
        ("XDG_DATA_HOME".into(), format!("{home}/.local/share")),
    ]);
    #[cfg(unix)]
    env.push(("SHELL".into(), "/bin/bash".into()));
    env
}

/// Commands that delete or overwrite files. Even in Auto mode they ask first: a convenience,
/// not a security boundary (the sandbox is that).
pub fn looks_destructive(script: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(
            r"(?x)
            (^|[;&|(`\n{])\s*(sudo\s+|exec\s+|command\s+|nohup\s+)?(rm|rmdir|unlink|shred|truncate|dd|mkfs\S*|srm|trash|Remove-Item|del|erase|rd)\b
            | (^|[;&|(`\n{])\s*(sudo\s+)?mv\s
            | \bgit\s+(clean|reset\s+--hard|checkout\s+--|restore|push\s+(-f|--force))
            | \bfind\b[^\n]*\s-delete\b
            | \bxargs\b[^\n]*\brm\b",
        )
        .unwrap()
    });
    re.is_match(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_destructive_commands() {
        for s in
            ["rm -rf build", "cd x && rm a", "git reset --hard", "find . -name '*.o' -delete", "mv a b", "sudo rm x"]
        {
            assert!(looks_destructive(s), "{s}");
        }
        for s in ["ls -la", "cargo build", "grep -r rmdir src", "echo hi > out.txt", "python3 format.py", "git status"]
        {
            assert!(!looks_destructive(s), "{s}");
        }
    }

    #[cfg(unix)]
    fn policy(dir: &Path) -> Policy {
        let readable = dir.join("readable");
        let writable = dir.join("writable");
        std::fs::create_dir_all(&readable).unwrap();
        std::fs::create_dir_all(&writable).unwrap();
        Policy {
            readable: vec![readable],
            writable: vec![writable.clone()],
            protected: vec![writable.join("protected")],
            network: false,
            tmp_dir: dir.join("tmp"),
            home_dir: dir.join("home"),
        }
    }

    /// On Linux the sandbox runs through the almanac program: CI sets ALMANAC_SANDBOX_HELPER to it.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[tokio::test]
    async fn sandbox_limits_files_and_network() {
        if cfg!(target_os = "linux") && std::env::var_os("ALMANAC_SANDBOX_HELPER").is_none() {
            eprintln!("skipped: set ALMANAC_SANDBOX_HELPER to target/debug/almanac");
            return;
        }
        // A folder in the home directory: commands can't see it unless it is granted.
        let home = dirs::home_dir().unwrap();
        let base = tempfile::tempdir_in(&home).unwrap();
        let dir = base.path().canonicalize().unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "secret").unwrap();
        let p = policy(&dir);
        std::fs::write(dir.join("readable/r.txt"), "readable").unwrap();
        let cancel = CancellationToken::new();
        let run_ok = |script: String| {
            let p = p.clone();
            let cancel = cancel.clone();
            let cwd = dir.join("writable");
            async move { run(&p, &script, &cwd, Duration::from_secs(20), &cancel).await.unwrap() }
        };

        let out = run_ok(format!("cat {}", dir.join("readable/r.txt").display())).await;
        assert_eq!(out.text.trim(), "readable");
        let out = run_ok(format!("cat {}", secret.display())).await;
        assert_ne!(out.exit_code, Some(0), "read a file outside the policy: {}", out.text);
        let out = run_ok("echo hi > w.txt && cat w.txt".into()).await;
        assert_eq!(out.text.trim(), "hi");
        let out = run_ok(format!("echo x > {}/r2.txt", dir.join("readable").display())).await;
        assert_ne!(out.exit_code, Some(0), "wrote to a read-only folder");
        let out = run_ok("curl -s -m 5 https://example.com > /dev/null && echo NET || echo NONET".into()).await;
        assert!(out.text.contains("NONET"), "{}", out.text);
        let out = run_ok("echo $HOME; echo tmp > $TMPDIR/t && cat $TMPDIR/t; git --version".into()).await;
        assert!(out.text.contains(&dir.join("home").display().to_string()), "{}", out.text);
        assert!(out.text.contains("tmp\n") && out.text.contains("git version"), "{}", out.text);
        assert!(!out.text.contains("Operation not permitted"), "{}", out.text);
        // Seatbelt can take back part of a writable folder. Landlock can't, so on Linux Almanac never
        // creates that situation: Access refuses writable grants holding its folder.
        #[cfg(target_os = "macos")]
        {
            let out = run_ok("mkdir -p protected && echo x > protected/p.txt".into()).await;
            assert_ne!(out.exit_code, Some(0), "wrote to a protected folder");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn times_out_and_keeps_order() {
        if cfg!(target_os = "linux") && std::env::var_os("ALMANAC_SANDBOX_HELPER").is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let p = policy(&dir);
        let cancel = CancellationToken::new();
        let out =
            run(&p, "echo one; echo two >&2; echo three", &dir.join("writable"), Duration::from_secs(10), &cancel)
                .await
                .unwrap();
        assert_eq!(out.text, "one\ntwo\nthree\n");
        let out = run(&p, "sleep 30", &dir.join("writable"), Duration::from_millis(300), &cancel).await.unwrap();
        assert!(out.timed_out);
    }
}
