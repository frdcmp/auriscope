# Where the release archives are built, for Linux and Windows alike.
# An old Ubuntu on purpose: a program runs on the glibc it was linked with and
# on newer ones, never on older ones.
FROM ubuntu:22.04
ARG RUST
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl git pkg-config zip \
      libasound2-dev libxkbcommon-x11-dev libxcb1-dev libfontconfig-dev libwayland-dev cmake \
      gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 \
    && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path \
      --profile minimal --default-toolchain "$RUST" -c rustfmt -c clippy -t x86_64-pc-windows-gnu
