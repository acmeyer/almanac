// No console window behind the app on Windows release builds.
#![cfg_attr(not(any(debug_assertions, selftest_update)), windows_subsystem = "windows")]

fn main() {
    // On Linux this program also runs sandboxed commands: see almanac_core::sandbox.
    almanac_core::run_helper_if_asked();
    almanac_app::run();
}
