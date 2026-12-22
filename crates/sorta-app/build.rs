//! Windows gives a program's main thread 1 MB of stack, which isn't enough to open a second window.
//! This is what it has on a Mac and on Linux.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo::rustc-link-arg-bins=/STACK:8388608");
    }
}
