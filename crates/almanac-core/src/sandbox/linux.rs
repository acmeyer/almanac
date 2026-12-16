//! The Linux sandbox: Landlock limits which files a command can read and write, and a seccomp
//! filter stops it opening network sockets.
//!
//! Both have to be applied by the process that then runs the command, so Almanac starts a helper,
//! `almanac __sandbox <policy> <script>`, which restricts itself and then becomes `bash -c script`.
//!
//! Landlock only allows (it can't take back part of an allowed folder), so readable system
//! locations are listed one by one, leaving out home folders, removable drives and temporary folders.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use landlock::{
    ABI, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
    path_beneath_rules,
};

use super::Policy;

const ABI_WANTED: ABI = ABI::V5;

// Landlock needs ABI 3 to restrict file truncation. Take newer protections where
// available, but never advertise a sandbox that lacks the minimum file rules.
fn ruleset() -> Result<Ruleset> {
    Ok(Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V3))?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(ABI_WANTED))?)
}

pub fn landlock_supported() -> bool {
    // Probe in a throwaway thread: restricting the probe thread itself is harmless.
    std::thread::spawn(|| {
        ruleset()
            .and_then(|r| Ok(r.create()?.restrict_self()?))
            .map(|s| s.ruleset != RulesetStatus::NotEnforced)
            .unwrap_or(false)
    })
    .join()
    .unwrap_or(false)
}

/// Finds the program that acts as the sandbox helper: `$ALMANAC_SANDBOX_HELPER` (for tests), else
/// this program itself (the CLI, the desktop app and almanac-eval all can).
fn helper() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("ALMANAC_SANDBOX_HELPER") {
        return Ok(PathBuf::from(p));
    }
    // The program itself runs the sandbox: see `crate::run_helper_if_asked`.
    std::env::current_exe().context("can't find this program, which runs sandboxed commands")
}

pub fn command(policy: &Policy, script: &str) -> Result<tokio::process::Command> {
    let mut cmd = tokio::process::Command::new(helper()?);
    cmd.arg("__sandbox").arg(serde_json::to_string(policy)?).arg(script);
    Ok(cmd)
}

/// System locations commands may read: everything at the top level except personal and
/// temporary folders, and within /run and /var, everything but users' and temporary folders.
fn system_readable() -> Vec<PathBuf> {
    let skip_top = ["home", "root", "media", "mnt", "tmp", "lost+found", "run", "var", "snap"];
    let mut out = Vec::new();
    let list = |dir: &Path, skip: &[&str], out: &mut Vec<PathBuf>| {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !skip.contains(&name.as_str()) {
                    out.push(e.path());
                }
            }
        }
    };
    list(Path::new("/"), &skip_top, &mut out);
    list(Path::new("/run"), &["user", "media"], &mut out);
    list(Path::new("/var"), &["tmp", "mail", "spool"], &mut out);
    // Snap packages are programs; each user's snap data lives in their home folder.
    out.push(PathBuf::from("/snap"));
    out
}

/// Entry point of `almanac __sandbox POLICY SCRIPT`: restricts this process, then runs the script.
/// Only returns on failure.
pub fn helper_main(policy_json: &str, script: &str) -> Result<()> {
    let policy: Policy = serde_json::from_str(policy_json).context("reading the sandbox policy")?;
    let abi = ABI_WANTED;
    let read = AccessFs::from_read(abi);
    let all = AccessFs::from_all(abi);

    let mut readable: Vec<PathBuf> = system_readable();
    readable.extend(policy.readable.iter().cloned());
    let mut writable: Vec<PathBuf> = policy.writable.clone();
    writable.push(policy.tmp_dir.clone());
    writable.push(policy.home_dir.clone());
    let devices = ["/dev/null", "/dev/zero", "/dev/tty", "/dev/full"];

    let status = ruleset()?
        .create()?
        .add_rules(path_beneath_rules(&readable, read))?
        .add_rules(path_beneath_rules(&writable, all))?
        .add_rules(path_beneath_rules(devices, AccessFs::from_file(abi)))?
        .restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced {
        bail!("this kernel doesn't support Landlock, so commands can't be sandboxed");
    }
    if !policy.network {
        block_network()?;
    }
    let err = std::process::Command::new("/bin/bash").arg("-c").arg(script).exec();
    Err(err).context("running bash")
}

/// Refuses new internet sockets (IPv4 and IPv6) and raw packet sockets. Local (Unix) sockets
/// still work, as many programs use them internally.
fn block_network() -> Result<()> {
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
        TargetArch,
    };
    use std::collections::BTreeMap;

    let arch = if cfg!(target_arch = "aarch64") { TargetArch::aarch64 } else { TargetArch::x86_64 };
    let family = |f: i32| -> Result<SeccompRule> {
        Ok(SeccompRule::new(vec![SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, f as u64)?])?)
    };
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    rules.insert(libc::SYS_socket, vec![family(libc::AF_INET)?, family(libc::AF_INET6)?, family(libc::AF_PACKET)?]);
    // io_uring can open sockets without the socket() call.
    rules.insert(libc::SYS_io_uring_setup, vec![]);
    let filter = SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), arch)?;
    let program: BpfProgram = filter.try_into()?;
    seccompiler::apply_filter(&program)?;
    Ok(())
}
