#!/usr/bin/env bash
# Install or update Auriscope on Linux, for one user, no root.
#
#   curl -fsSL https://raw.githubusercontent.com/frdcmp/auriscope/main/install.sh | bash
#
# This downloads the latest GitHub release, checks its SHA-256 and installs it
# under ~/.local: the binary, a desktop entry, the icon and the AppStream
# metainfo. Run it again to update; it does nothing if you are already current.
#
# Options, after `bash -s --` when piping:
#
#   --source          build from source instead: the checkout this script sits
#                     in, or a clone of `main` in ~/.cache/auriscope-src
#   --git             bleeding edge: always fetch the newest `main` and build
#                     that, ignoring any checkout you are standing in
#   --version vX.Y.Z  a specific release instead of the latest
#   --force           reinstall even if that version is already installed
#   --skill           also install the Claude Code skill, even with no ~/.claude
#   --no-skill        never install it (the default is: only if ~/.claude exists)
#   --no-path         do not touch your shell rc, just warn if PATH is missing
#   --uninstall       remove everything this script installed
#
# On Windows, use install.ps1 instead:
#   irm https://raw.githubusercontent.com/frdcmp/auriscope/main/install.ps1 | iex
#
set -euo pipefail

REPO="frdcmp/auriscope"
APP_ID="io.github.frdcmp.Auriscope"
PREFIX="${AURISCOPE_PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin/auriscope"
# The headless analysis binary, installed beside the app. Older releases do
# not carry it, so everything below treats it as optional.
CLI_BIN="$PREFIX/bin/auriscope-cli"
SHARE="$PREFIX/share"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/auriscope-src"
# The Claude Code skill: how a model is told what auriscope-cli can do. It
# lives outside $PREFIX because that is where Claude Code looks, so it is
# installed only when that directory already exists — finding it is the signal
# that the tool is wanted here — or when --skill asks outright.
SKILLS="${CLAUDE_SKILLS_DIR:-$HOME/.claude/skills}"
SKILL_DIR="$SKILLS/auriscope-cli"

MODE=release
VERSION=""
FORCE=0
# auto: install the skill if ~/.claude/skills is there. force: make it. no: never.
SKILL=auto
# --git: build the newest main rather than whatever checkout we are in.
FRESH=0
# Whether we may add $PREFIX/bin to the shell rc when it is missing from PATH.
PATH_FIX=yes

say() { printf '\033[1m%s\033[0m\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is required"; }

# Piped through `bash`, this script has no file to read its own header out of,
# so the help lives here rather than in a `sed` over "$0".
usage() {
  sed 's/^  //' <<'HELP'
  Install or update Auriscope on Linux, for one user, no root.

    curl -fsSL https://raw.githubusercontent.com/frdcmp/auriscope/main/install.sh | bash

  Options, after `bash -s --` when piping:

    --source          build from source instead: the checkout this script sits
                      in, or a clone of `main` in ~/.cache/auriscope-src
    --git             bleeding edge: always fetch the newest `main` and build
                      that, ignoring any checkout you are standing in
    --version vX.Y.Z  a specific release instead of the latest
    --force           reinstall even if that version is already installed
    --skill           also install the Claude Code skill, even with no ~/.claude
    --no-skill        never install it (the default is: only if ~/.claude exists)
    --no-path         do not touch your shell rc, just warn if PATH is missing
    --uninstall       remove everything this script installed

  On Windows, use install.ps1 instead:
    irm https://raw.githubusercontent.com/frdcmp/auriscope/main/install.ps1 | iex
HELP
}

while [ $# -gt 0 ]; do
  case "$1" in
    --source) MODE=source ;;
    --git) MODE=source; FRESH=1 ;;
    --uninstall) MODE=uninstall ;;
    --version)
      [ $# -ge 2 ] || die "--version needs a tag, for example: --version v0.2.0"
      VERSION="$2"; shift ;;
    --force) FORCE=1 ;;
    --skill) SKILL=force ;;
    --no-skill) SKILL=no ;;
    --no-path) PATH_FIX=no ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

# The version already installed, or empty.
#
# Builds before 0.1.1 have no --version flag: they take the argument as a file
# path and open the window instead of printing anything, so this must never
# wait for the process. `timeout` kills that case and the empty answer means
# "too old to ask, reinstall".
installed_version() {
  [ -x "$BIN" ] || return 0
  local probe="timeout -k 1 5"
  command -v timeout >/dev/null 2>&1 || probe=""
  # No display, no stdin, no window: belt and braces if timeout is missing.
  DISPLAY= WAYLAND_DISPLAY= $probe "$BIN" --version </dev/null 2>/dev/null | head -1 || true
}
# Just the number, for comparing against a tag.
bare_version() { installed_version | awk '{print $1}'; }
# A build from git rather than a release; the printed line carries a suffix.
is_dev_build() { case "$(installed_version)" in *\(dev*) return 0 ;; *) return 1 ;; esac; }

# The file an interactive shell of $SHELL actually reads, for the PATH line.
shell_rc() {
  case "$(basename "${SHELL:-}")" in
    zsh)  echo "${ZDOTDIR:-$HOME}/.zshrc" ;;
    bash) echo "$HOME/.bashrc" ;;
    fish) echo "$HOME/.config/fish/config.fish" ;;
    *)    echo "$HOME/.profile" ;;
  esac
}
PATH_MARK="# >>> auriscope >>>"
PATH_MARK_END="# <<< auriscope <<<"
# $PREFIX/bin must be on PATH or `auriscope-cli` is unreachable and the window
# opens only from the launcher. Piped from curl there is no stdin left to ask
# on, so this writes the line and says so plainly; --no-path only warns.
ensure_path() {
  case ":$PATH:" in *":$PREFIX/bin:"*) return 0 ;; esac
  local rc; rc="$(shell_rc)"
  if [ "$PATH_FIX" = no ]; then
    echo "note: $PREFIX/bin is not on your PATH; add it to $rc to run auriscope in a terminal."
    return 0
  fi
  if [ -f "$rc" ] && grep -qF "$PATH_MARK" "$rc"; then
    say "$PREFIX/bin is already in $rc — open a new terminal, or: source $rc"
    return 0
  fi
  # Write $HOME rather than the expanded path, so the line survives a move.
  local dir="$PREFIX/bin"
  case "$dir" in "$HOME"/*) dir="\$HOME${dir#"$HOME"}" ;; esac
  mkdir -p "$(dirname "$rc")"
  if [ "$(basename "${SHELL:-}")" = fish ]; then
    printf '\n%s\nfish_add_path %s\n%s\n' "$PATH_MARK" "$dir" "$PATH_MARK_END" >> "$rc"
  else
    {
      printf '\n%s\n' "$PATH_MARK"
      printf 'case ":$PATH:" in\n'
      printf '  *":%s:"*) ;;\n' "$dir"
      printf '  *) export PATH="%s:$PATH" ;;\n' "$dir"
      printf 'esac\n%s\n' "$PATH_MARK_END"
    } >> "$rc"
  fi
  say "Added $dir to your PATH in $rc — open a new terminal, or: source $rc"
}

case "$(uname -s)" in
  Linux) ;;
  MINGW*|MSYS*|CYGWIN*)
    die "on Windows, run install.ps1 in PowerShell instead:
  irm https://raw.githubusercontent.com/$REPO/main/install.ps1 | iex" ;;
  *) die "unsupported OS $(uname -s); Auriscope ships for Linux and Windows" ;;
esac

# ---- uninstall ------------------------------------------------------------

if [ "$MODE" = uninstall ]; then
  rm -f "$BIN" "$CLI_BIN" \
    "$SHARE/applications/$APP_ID.desktop" \
    "$SHARE/metainfo/$APP_ID.metainfo.xml" \
    "$SHARE/mime/packages/$APP_ID.xml" \
    "$SHARE/icons/hicolor/scalable/apps/$APP_ID.svg" \
    "$SHARE"/icons/hicolor/*/apps/"$APP_ID".png
  command -v update-desktop-database >/dev/null && update-desktop-database "$SHARE/applications" || true
  command -v update-mime-database >/dev/null && [ -d "$SHARE/mime" ] && update-mime-database "$SHARE/mime" || true
  if [ -d "$SKILL_DIR" ] && [ ! -L "$SKILL_DIR" ]; then
    rm -rf "${SKILL_DIR:?}"
    say "Claude Code skill removed from $SKILL_DIR"
  fi
  rc="$(shell_rc)"
  if [ -f "$rc" ] && grep -qF "$PATH_MARK" "$rc"; then
    sed -i "/^$PATH_MARK\$/,/^$PATH_MARK_END\$/d" "$rc"
    say "PATH line removed from $rc"
  fi
  say "Auriscope removed from $PREFIX"
  exit 0
fi

# ---- get the files ----------------------------------------------------------

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Where the binary, the desktop entry, the SVG and the metainfo end up before
# installing. Both modes fill these four, and `cli` when there is one.
binary=""; cli=""; desktop=""; svg=""; metainfo=""; mime=""; skill=""

if [ "$MODE" = release ]; then
  need curl; need tar; need sha256sum
  [ "$(uname -m)" = x86_64 ] || die "no prebuilt binary for $(uname -m); try --source"
  if [ -z "$VERSION" ]; then
    # /releases/latest redirects to /releases/tag/vX.Y.Z; drafts and
    # pre-releases are skipped, the same way the app's own update check works.
    VERSION="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest")"
    VERSION="${VERSION##*/}"
    [ -n "$VERSION" ] || die "could not resolve the latest release"
  fi
  have="$(bare_version)"
  # A development build is never "current": installing a release over it is
  # exactly how you go back to a tested version.
  if [ "$FORCE" = 0 ] && [ -n "$have" ] && [ "v$have" = "$VERSION" ] && ! is_dev_build; then
    say "Auriscope $have is already installed and current."
    ensure_path
    exit 0
  fi
  archive="auriscope-$VERSION-x86_64-linux.tar.gz"
  url="https://github.com/$REPO/releases/download/$VERSION/$archive"
  [ -n "$have" ] && say "Updating Auriscope $have to $VERSION" \
    || say "Downloading Auriscope $VERSION"
  curl -fsSL -o "$WORK/$archive" "$url"
  curl -fsSL -o "$WORK/$archive.sha256" "$url.sha256"
  (cd "$WORK" && sha256sum -c --quiet "$archive.sha256") || die "checksum mismatch"
  tar -C "$WORK" -xzf "$WORK/$archive"
  binary="$WORK/auriscope/auriscope"
  cli="$WORK/auriscope/auriscope-cli"
  desktop="$WORK/auriscope/$APP_ID.desktop"
  svg="$WORK/auriscope/$APP_ID.svg"
  metainfo="$WORK/auriscope/$APP_ID.metainfo.xml"
  mime="$WORK/auriscope/$APP_ID.mime.xml"
  # Releases before the skill existed simply do not carry this directory.
  skill="$WORK/auriscope/skills/auriscope-cli"
else
  need cargo
  # Inside a checkout? Build that, unless --git asked for the newest main.
  here="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
  if [ "$FRESH" = 0 ] && [ -n "$here" ] \
     && grep -q '^name = "auriscope"' "$here/Cargo.toml" 2>/dev/null; then
    src="$here"
  else
    need git
    if [ -d "$CACHE/.git" ]; then
      say "Fetching the newest main into $CACHE"
      # --depth 1 clones cannot fast-forward across a force-push; reset to
      # whatever origin/main is now, which is what "bleeding edge" means.
      git -C "$CACHE" fetch --depth 1 origin main
      git -C "$CACHE" reset --hard FETCH_HEAD
    else
      git clone --depth 1 "https://github.com/$REPO.git" "$CACHE"
    fi
    # `git describe` needs tags to name the build; a depth-1 clone has none.
    git -C "$CACHE" fetch --tags --depth 1 origin 2>/dev/null || true
    src="$CACHE"
  fi
  say "Building Auriscope from $src @ $(git -C "$src" rev-parse --short=7 HEAD 2>/dev/null || echo 'no git') (release profile, a few minutes)"
  if ! (cd "$src" && cargo build --release --locked); then
    cat >&2 <<'HINT'

The build failed. If it stopped on a missing system library, install:
  Arch:           sudo pacman -S alsa-lib libxkbcommon libxkbcommon-x11 libxcb fontconfig wayland
  Debian/Ubuntu:  sudo apt install libasound2-dev libxkbcommon-x11-dev libxcb1-dev libfontconfig-dev libwayland-dev
and run this again.
HINT
    exit 1
  fi
  binary="$src/target/release/auriscope"
  cli="$src/target/release/auriscope-cli"
  desktop="$src/assets/$APP_ID.desktop"
  svg="$src/assets/$APP_ID.svg"
  metainfo="$src/assets/$APP_ID.metainfo.xml"
  mime="$src/assets/$APP_ID.mime.xml"
  skill="$src/skills/auriscope-cli"
fi

# ---- install ----------------------------------------------------------------

say "Installing to $PREFIX"
install -Dm755 "$binary" "$BIN"
# Only if this version has one: an archive from before it existed should
# install the app rather than fail over a missing file. An `if` and not
# `a && b`, which under `set -e` would end the script when the file is
# absent, while `|| true` would hide a real failure to install it.
if [ -n "$cli" ] && [ -f "$cli" ]; then
  install -Dm755 "$cli" "$CLI_BIN"
fi
# The launcher session does not always have ~/.local/bin on PATH, so the
# desktop entry names the binary by absolute path.
mkdir -p "$SHARE/applications"
sed "s|^Exec=.*|Exec=$BIN %f|" "$desktop" > "$SHARE/applications/$APP_ID.desktop"
install -Dm644 "$svg" "$SHARE/icons/hicolor/scalable/apps/$APP_ID.svg"
install -Dm644 "$metainfo" "$SHARE/metainfo/$APP_ID.metainfo.xml"
# What a .auri file is, so that a double click opens it. Not in older releases.
if [ -f "$mime" ]; then
  install -Dm644 "$mime" "$SHARE/mime/packages/$APP_ID.xml"
  command -v update-mime-database >/dev/null 2>&1 && update-mime-database "$SHARE/mime" || true
fi
if command -v rsvg-convert >/dev/null 2>&1; then
  for s in 16 24 32 48 64 128 256 512; do
    mkdir -p "$SHARE/icons/hicolor/${s}x${s}/apps"
    rsvg-convert -w "$s" -h "$s" "$svg" -o "$SHARE/icons/hicolor/${s}x${s}/apps/$APP_ID.png"
  done
fi
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$SHARE/applications" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$SHARE/icons/hicolor" 2>/dev/null || true

# The skill, if this version ships one and this machine wants it. Copied with
# -L so the references, which are symlinks into docs/ in the repository, land
# as real files: the installed skill has to stand on its own.
# A symlink is somebody's checkout: they keep it up to date themselves.
skill_installed=""
if [ -L "$SKILL_DIR" ]; then
  :
elif [ "$SKILL" != no ] && [ -n "$skill" ] && [ -d "$skill" ] \
   && { [ "$SKILL" = force ] || [ -d "$SKILLS" ] || [ -d "$HOME/.claude" ]; }; then
  mkdir -p "$SKILL_DIR"
  # Replace rather than merge: a reference renamed upstream should not linger.
  rm -rf "${SKILL_DIR:?}/reference"
  cp -RL "$skill/." "$SKILL_DIR/"
  skill_installed="$SKILL_DIR"
fi

now="$(installed_version)"
say "Done: $BIN (${now:-${VERSION:-installed}})"
if [ -x "$CLI_BIN" ]; then
  say "Also: $CLI_BIN (analysis without a window)"
fi
if [ -n "$skill_installed" ]; then
  say "Also: $skill_installed (Claude Code skill; --no-skill to skip)"
fi
ensure_path
