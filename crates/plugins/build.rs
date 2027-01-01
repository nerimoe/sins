//! Builds the DLL that starts BepInEx in a game, which the plugin `bepinex` carries inside.

use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Games with BepInEx are x64.
const TARGET: &str = "x86_64-pc-windows-msvc";

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    for name in ["bepinex", "winhook"] {
        println!("cargo:rerun-if-changed={}", root.join("crates").join(name).display());
    }
    // A target directory of its own: ours is locked while this runs.
    let target_dir = PathBuf::from(env::var("OUT_DIR").unwrap()).join("bepinex");
    let profile = env::var("PROFILE").unwrap();
    let mut cargo = Command::new(env::var("CARGO").unwrap());
    cargo.current_dir(&root).args(["build", "-p", "bepinex", "--target", TARGET]);
    cargo.arg("--target-dir").arg(&target_dir);
    if profile == "release" {
        cargo.arg("--release");
    }
    assert!(cargo.status().unwrap().success(), "building the DLL that starts BepInEx failed");
    let dll = target_dir.join(TARGET).join(&profile).join("sins_bepinex.dll");
    println!("cargo:rustc-env=SINS_BEPINEX={}", dll.display());
}
