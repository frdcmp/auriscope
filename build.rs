//! Stamps the build with `git describe`, so a development build can say so.
//! On macOS it also links clang's runtime, see `clang_runtime`.
//!
//! Outside a git checkout — a release tarball, or a distribution's vendored
//! build — this is simply empty and the app reports its plain Cargo version.

use std::path::Path;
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
    for p in [".git/HEAD", ".git/refs"] {
        if Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        clang_runtime();
    }
}

/// The MP3 encoder's C code asks the processor what it can do with a function
/// of clang's runtime, which Rust does not link on macOS. Every program that
/// has this library links it too.
fn clang_runtime() {
    let cc = std::env::var("CC").unwrap_or_else(|_| "clang".into());
    let found = Command::new(cc)
        .arg("--print-file-name=libclang_rt.osx.a")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| std::path::PathBuf::from(s.trim()))
        .filter(|p| p.is_file());
    if let Some(dir) = found.as_deref().and_then(Path::parent) {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
    }
}
