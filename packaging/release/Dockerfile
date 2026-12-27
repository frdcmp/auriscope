# Where the release archives are built. Two of them, by BASE:
#
# - Linux on an old Ubuntu: a program runs on the glibc it was linked with and
#   on newer ones, never on older ones.
# - Windows on a recent Debian: linked by the MinGW of 2022, a program made by
#   Rust 1.101 stops at its first thread-local.
ARG BASE=ubuntu:22.04
FROM $BASE
ARG RUST
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl git pkg-config zip \
      libasound2-dev libxkbcommon-x11-dev libxcb1-dev libfontconfig-dev libwayland-dev cmake \
      gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 \
    && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path \
      --profile minimal --default-toolchain "$RUST" -c rustfmt -c clippy -t x86_64-pc-windows-gnu
