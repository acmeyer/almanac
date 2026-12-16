fn main() {
    // The target triple names the engine binary (engine/bin/llama-server-<triple>), as Tauri names sidecars.
    println!("cargo:rustc-env=ALMANAC_TARGET={}", std::env::var("TARGET").unwrap());
    println!("cargo:rerun-if-changed=build.rs");
}
