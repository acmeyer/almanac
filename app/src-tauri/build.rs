fn main() {
    // The updater test runs in a release build. Only that test build needs the reporter.
    println!("cargo::rustc-check-cfg=cfg(selftest_update)");
    println!("cargo::rerun-if-env-changed=VITE_SELFTEST_UPDATE");
    if std::env::var_os("VITE_SELFTEST_UPDATE").is_some_and(|s| !s.is_empty()) {
        println!("cargo::rustc-cfg=selftest_update");
    }
    tauri_build::build()
}
