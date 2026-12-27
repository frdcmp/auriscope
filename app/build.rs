//! Stamps the build with `git describe`, so a development build can say so,
//! and on Windows puts in the icon. The manifest is GPUI's own.
//!
//! Outside a git checkout — a release tarball, or a distribution's vendored
//! build — this is simply empty and the app reports its plain Cargo version.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let describe = Command::new("git")
        .args(["describe", "--tags", "--always", "--dirty", "--abbrev=7"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=AURISCOPE_GIT_DESCRIBE={describe}");

    // Rebuild when HEAD moves. Only when these exist: naming a missing path
    // makes cargo rerun the script on every single build.
    for p in ["../.git/HEAD", "../.git/refs"] {
        if Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }

    println!("cargo:rerun-if-changed=windows");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("resources.o");
    let made = Command::new("x86_64-w64-mingw32-windres")
        .args(["-I", "windows", "windows/resources.rc", "-O", "coff", "-o"])
        .arg(&out)
        .status()
        .expect("windres, from mingw-w64, is needed");
    assert!(made.success(), "windres failed");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
