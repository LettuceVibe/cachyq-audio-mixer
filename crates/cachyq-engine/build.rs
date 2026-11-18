//! Turns on the native backend (`cfg(native_backend)`) for Windows, where it
//! is the only backend, and anywhere the cargo feature `native` asks for it,
//! so its tests run against the fakes on Linux too.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(native_backend)");
    let windows = std::env::var("CARGO_CFG_WINDOWS").is_ok();
    let feature = std::env::var("CARGO_FEATURE_NATIVE").is_ok();
    if windows || feature {
        println!("cargo::rustc-cfg=native_backend");
    }
}
