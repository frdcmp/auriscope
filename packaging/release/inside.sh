#!/usr/bin/env bash
# The part of release.sh that runs in the container, on a clean copy of the
# commit: inside.sh check | linux | windows
set -euo pipefail
export CARGO_TARGET_DIR=/work/target-$1 CARGO_TERM_COLOR=never
ID=io.github.frdcmp.Auriscope
NAME=auriscope-$TAG-x86_64-$1
# Compiled once on Windows: nothing here can make them.
export GPUI_SHADERS_DIR=$PWD/packaging/windows-shaders/0.3.0

package() { # the folder of the programs, and their ending
  local out=/work/package-$1/auriscope
  rm -rf "/work/package-$1"
  mkdir -p "$out/skills/auriscope-cli/reference"
  cp "$2/auriscope$3" "$2/auriscope-cli$3" LICENSE README.md "$out/"
  cat assets/fonts/OFL.txt assets/fonts/OFL-Inter.txt >"$out/OFL-fonts.txt"
  # The Claude Code skill, assembled: in the repository its references are
  # symlinks into docs/, no use to whoever unpacks an archive.
  cp skills/auriscope-cli/SKILL.md "$out/skills/auriscope-cli/"
  cp docs/{CLI,QC_SPECS,RECORD,EFFECTS}.md specs/starter.toml "$out/skills/auriscope-cli/reference/"
}

case $1 in
  check)
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo clippy --locked --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
    cargo test --locked --workspace
    cargo check --locked --workspace --no-default-features
    ;;
  linux)
    cargo build --release --locked
    package linux "$CARGO_TARGET_DIR/release" ""
    cp assets/$ID.{desktop,svg,metainfo.xml,mime.xml} /work/package-linux/auriscope/
    tar -C /work/package-linux -czf "/work/dist/$NAME.tar.gz" auriscope
    ;;
  windows)
    cargo build --release --locked --target x86_64-pc-windows-gnu
    programs=$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release
    # The compiler's own libraries are not on anyone's Windows.
    if x86_64-w64-mingw32-objdump -p "$programs"/auriscope{,-cli}.exe | grep -iE 'DLL Name: (lib|.*pthread)'; then
      echo "the program needs a library that Windows does not have" >&2
      exit 1
    fi
    package windows "$programs" .exe
    (cd /work/package-windows && rm -f "/work/dist/$NAME.zip" && zip -qr "/work/dist/$NAME.zip" auriscope)
    ;;
esac
