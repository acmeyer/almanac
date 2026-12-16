//! The macOS sandbox: a Seatbelt profile run with `sandbox-exec`.
//!
//! Seatbelt applies the last matching rule, so the profile allows reading the whole disk, takes
//! back the places personal files live (home folders, external drives, temporary folders), then
//! gives back the folders in the policy.

use super::Policy;

const BASE: &str = r#"(version 1)
(deny default)
(allow process-exec)
(allow process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow user-preference-read)
(allow ipc-posix-sem)
(allow ipc-posix-shm-read-data (ipc-posix-name "apple.shm.notification_center"))
(allow mach-lookup
    (global-name "com.apple.bsd.dirhelper")
    (global-name "com.apple.system.opendirectoryd.libinfo")
    (global-name "com.apple.system.notification_center")
    (global-name "com.apple.system.logger")
    (global-name "com.apple.logd"))
(allow file-ioctl (literal "/dev/null") (literal "/dev/zero") (literal "/dev/urandom") (literal "/dev/tty"))

; Reading: the system, apps and developer tools; not personal files or other apps' temporary files.
(allow file-read-metadata)
(allow file-read*)
(deny file-read*
    (subpath "/Users")
    (subpath "/Volumes")
    (subpath "/private/var/folders")
    (subpath "/private/tmp")
    (subpath "/private/var/tmp")
    (subpath "/cores"))
; Apple's command line tools (git, python3, clang) keep a lookup cache in the user's temporary folder.
(allow file-read* file-write* (regex #"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db"))

; Writing: nowhere but the devices every program uses, until the policy below.
(allow file-write-data (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty") (literal "/dev/dtracehelper"))
"#;

const NETWORK: &str = r#"
(allow network*)
(allow system-socket)
(allow mach-lookup
    (global-name "com.apple.dnssd.service")
    (global-name "com.apple.trustd")
    (global-name "com.apple.trustd.agent")
    (global-name "com.apple.SystemConfiguration.configd")
    (global-name "com.apple.SystemConfiguration.DNSConfiguration")
    (global-name "com.apple.networkd")
    (global-name "com.apple.nsurlsessiond"))
"#;

pub fn profile(policy: &Policy) -> (String, Vec<(String, String)>) {
    let mut sb = String::from(BASE);
    let mut params = Vec::new();
    let mut param = |prefix: &str, i: usize, path: &std::path::Path| {
        let key = format!("{prefix}_{i}");
        params.push((key.clone(), path.to_string_lossy().to_string()));
        key
    };

    let readable: Vec<String> = policy
        .readable
        .iter()
        .chain(policy.writable.iter())
        .chain([&policy.tmp_dir, &policy.home_dir])
        .enumerate()
        .map(|(i, p)| format!("(subpath (param \"{}\"))", param("READ", i, p)))
        .collect();
    sb.push_str(&format!("(allow file-read* {})\n", readable.join(" ")));

    let writable: Vec<String> = policy
        .writable
        .iter()
        .enumerate()
        .map(|(i, p)| format!("(subpath (param \"{}\"))", param("WRITE", i, p)))
        .collect();
    if !writable.is_empty() {
        sb.push_str(&format!("(allow file-write* {})\n", writable.join(" ")));
    }
    if !policy.protected.is_empty() {
        let protected: Vec<String> = policy
            .protected
            .iter()
            .enumerate()
            .map(|(i, p)| format!("(subpath (param \"{}\"))", param("PROTECT", i, p)))
            .collect();
        sb.push_str(&format!("(deny file-write* {})\n", protected.join(" ")));
    }
    // The command's own temporary and home folders live in Almanac's state folder: allowed last.
    let own = [&policy.tmp_dir, &policy.home_dir]
        .iter()
        .enumerate()
        .map(|(i, p)| format!("(subpath (param \"{}\"))", param("OWN", i, p)))
        .collect::<Vec<_>>();
    sb.push_str(&format!("(allow file-write* {})\n", own.join(" ")));
    if policy.network {
        sb.push_str(NETWORK);
    }
    (sb, params)
}

pub fn command(policy: &Policy, script: &str) -> tokio::process::Command {
    let (profile, params) = profile(policy);
    let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
    cmd.arg("-p").arg(profile);
    for (k, v) in params {
        cmd.arg("-D").arg(format!("{k}={v}"));
    }
    cmd.arg("/bin/bash").arg("-c").arg(script);
    cmd
}
