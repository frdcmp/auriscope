#!/usr/bin/env bash
# Builds the release here, for Linux and Windows, tries it, and publishes it.
#
#   ./release.sh            check, build and try the last commit; publish nothing
#   ./release.sh publish    the same, then tag it, push, and make the GitHub release
#
# The version is the one in Cargo.toml. Needs Docker (or Podman as docker), Wine
# to try the Windows program, a Mac to reach with ssh for the macOS one (macmini,
# or AURISCOPE_MAC), and gh, signed in, to publish. The first time takes
# longer; everything it keeps is in target/release-build, safe to delete.
# RELEASING.md has the whole procedure.
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"

say() { printf '\033[1m%s\033[0m\n' "$*"; }
die() { echo "release: $*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is needed"; }

case "${1:-build}" in
  build) PUBLISH=0 ;;
  publish) PUBLISH=1 ;;
  -h|--help) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"; exit ;;
  *) die "unknown word: $1 (try --help)" ;;
esac

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
TAG=v$VERSION
RUST=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
HEAD=$(git rev-parse HEAD)
WORK=$PWD/target/release-build
DIST=$WORK/dist
LINUX=auriscope-$TAG-x86_64-linux.tar.gz
WINDOWS=auriscope-$TAG-x86_64-windows.zip
MACOS=auriscope-$TAG-x86_64-macos.zip
MAC=${AURISCOPE_MAC:-macmini}

# ---- before the long part ---------------------------------------------------

need git; need docker; need wine; need sha256sum; need ssh
ssh -o BatchMode=yes -o ConnectTimeout=15 "$MAC" true 2>/dev/null || die "the Mac ($MAC) does not answer"
[ -z "$(git status --porcelain)" ] || die "commit first: what is released is a commit"
grep -q "^version = \"$VERSION\"$" app/Cargo.toml || die "the version in app/Cargo.toml is not $VERSION"
grep -q "^pkgver=$VERSION$" packaging/arch/auriscope/PKGBUILD || die "pkgver in PKGBUILD is not $VERSION"
grep -m1 '<release ' assets/*.metainfo.xml | grep -q "version=\"$VERSION\"" || die "the first <release> in the metainfo is not $VERSION"
if [ "$PUBLISH" = 1 ]; then
  need gh
  gh auth status >/dev/null 2>&1 || die "gh is not signed in: gh auth login"
  [ "$(git branch --show-current)" = main ] || die "releases are made from main"
  git fetch -q --tags origin
  git merge-base --is-ancestor origin/main HEAD || die "origin/main has commits that are not here"
  gh release view "$TAG" >/dev/null 2>&1 && die "$TAG is already published"
  # The same commit is fine: a run that stopped between the tag and the release.
  tagged=$(git rev-parse -q --verify "$TAG^{commit}" || true)
  [ -z "$tagged" ] || [ "$tagged" = "$HEAD" ] || die "$TAG is already on another commit"
fi

# ---- build ------------------------------------------------------------------

mkdir -p "$DIST" "$WORK/cargo"
if [ "$(cat "$DIST/commit" 2>/dev/null)" = "$HEAD" ]; then
  say "Auriscope $VERSION is already built from this commit"
else
  rm -f "$DIST"/*
  say "The build containers"
  container() { # its name, and what it starts from
    docker build -q -t "auriscope-release-$1:$RUST" --build-arg BASE="$2" \
      --build-arg RUST="$RUST" packaging/release >/dev/null
  }
  container linux ubuntu:22.04
  container windows debian:trixie

  # A copy of the commit alone. It carries the tag before the repository does,
  # so that the program calls itself a release and not a development build.
  [ -d "$WORK/src/.git" ] || git clone -q . "$WORK/src"
  git -C "$WORK/src" fetch -q origin "$HEAD"
  git -C "$WORK/src" checkout -qf --detach "$HEAD"
  git -C "$WORK/src" clean -qfdx
  git -C "$WORK/src" tag -f "$TAG" >/dev/null

  # The Mac builds where it is, from the same copy: it tries the programs itself.
  on_mac() {
    git -C "$WORK/src" archive HEAD | ssh -o BatchMode=yes "$MAC" \
      'rm -rf auriscope-build/src && mkdir -p auriscope-build/src && tar -x -C auriscope-build/src'
    ssh -o BatchMode=yes "$MAC" "cd auriscope-build/src && bash packaging/release/mac.sh $TAG"
    scp -q -o BatchMode=yes "$MAC:auriscope-build/$MACOS" "$DIST/"
  }
  inside() {
    if [ "$1" = mac ]; then on_mac >"$WORK/mac.log" 2>&1; return; fi
    local image=auriscope-release-linux:$RUST
    [ "$1" != windows ] || image=auriscope-release-windows:$RUST
    docker run --rm --init --user "$(id -u):$(id -g)" -v "$WORK:/work" -w /work/src \
      -e HOME=/work -e CARGO_HOME=/work/cargo -e TAG="$TAG" \
      "$image" packaging/release/inside.sh "$1" >"$WORK/$1.log" 2>&1
  }
  say "Auriscope $VERSION: checks, Linux, Windows and macOS, together (logs in target/release-build)"
  pids=()
  trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT
  for part in check linux windows mac; do inside "$part" & pids+=($!); done
  failed=""
  i=0
  for part in check linux windows mac; do
    if wait "${pids[$i]}"; then
      say "  $part: done, ${SECONDS} s"
    else
      failed="$failed $part"
      tail -25 "$WORK/$part.log" >&2
    fi
    i=$((i + 1))
  done
  trap - EXIT
  [ -z "$failed" ] || die "failed:$failed"

  # ---- try them ---------------------------------------------------------------

  say "Trying both"
  try=$(mktemp -d)
  trap 'WINEPREFIX=$try/wine wineserver -k 2>/dev/null || true; rm -rf "$try"' EXIT
  export WINEPREFIX=$try/wine WINEDEBUG=-all WINEDLLOVERRIDES="winedbg.exe=d;mscoree,mshtml="
  mkdir "$try/linux" "$try/windows"
  tar -C "$try/linux" -xzf "$DIST/$LINUX"
  cp -r "$WORK/package-windows/auriscope" "$try/windows/"
  attempt() { # the system, the ending of its programs, what runs them
    local dir=$try/$1 end=$2 said; shift 2
    cd "$dir"
    said=$(timeout 180 "$@" "auriscope/auriscope-cli$end" --version 2>/dev/null | tr -d '\r') \
      || die "$dir: the program does not start"
    [ "$said" = "$VERSION" ] || die "$dir: the program says it is '$said', not $VERSION"
    timeout 60 "$@" "auriscope/auriscope$end" --version >/dev/null 2>&1 \
      || die "$dir: the window's program does not start"
    for words in "script template Try.csv" "project new Try.csv" "project check Try/Try.auri"; do
      # shellcheck disable=SC2086 # the words of one command
      timeout 60 "$@" "auriscope/auriscope-cli$end" $words >/dev/null 2>&1 \
        || die "$dir: failed: $words"
    done
    cd - >/dev/null
  }
  attempt linux ""
  attempt windows .exe wine

  (cd "$DIST" && for f in "$LINUX" "$WINDOWS" "$MACOS"; do sha256sum "$f" >"$f.sha256"; done)
  echo "$HEAD" >"$DIST/commit"
fi
(cd "$DIST" && sha256sum -c --quiet ./*.sha256) || die "the archives changed since they were built"
ls -lh "$DIST"/auriscope-* | awk '{print "  " $5 "  " $NF}'

# ---- publish ------------------------------------------------------------------

if [ "$PUBLISH" = 0 ]; then
  say "Built, not published. To publish: ./release.sh publish"
  exit
fi
[ -n "$tagged" ] || git tag -a "$TAG" -m "Auriscope $VERSION"
git push -q origin main "$TAG"
# gh keeps it a draft until every file is up: nobody finds half a release.
gh release create "$TAG" --verify-tag --title "$TAG" --generate-notes \
  "$DIST/$LINUX" "$DIST/$LINUX.sha256" "$DIST/$WINDOWS" "$DIST/$WINDOWS.sha256" \
  "$DIST/$MACOS" "$DIST/$MACOS.sha256"
say "Auriscope $VERSION is published, ${SECONDS} s"
