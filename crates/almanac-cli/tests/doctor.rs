use std::process::Command;

#[test]
fn missing_engine_fails_after_reporting_the_other_checks() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_almanac"))
        .arg("doctor")
        .env("ALMANAC_HOME", home.path())
        .env("ALMANAC_ENGINE", home.path().join("missing"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("ALMANAC_ENGINE"));
    assert!(report.lines().any(|line| line.ends_with(" library") || line.ends_with(" libraries")), "{report}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("engine check failed"));
}
