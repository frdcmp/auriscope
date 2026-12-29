#!/usr/bin/env bash
# Auriscope as it is being written: builds it, opens it, and at every change of
# the source builds it again and opens it anew where it was.
#
#   ./dev.sh [FILE]
#
# A build that fails leaves the window that is open alone, and so does a
# recording until it is over. Closing the window ends it. Needs jq.
#
# While there is a file target/dev.hold nothing is built or opened: `touch` it before
# many changes and remove it after the last, and the window opens anew only once.
set -uo pipefail
cd "$(dirname "$(realpath "$0")")"

APP=$PWD/target/debug/auriscope
SEEN=$(mktemp)
PID=
trap 'rm -f "$SEEN"; [ -z "$PID" ] || kill "$PID" 2>/dev/null' EXIT
trap 'exit 0' INT TERM HUP

build() { cargo build --quiet --workspace --features auriscope-app/driver; }
ctl() { "$APP" ctl "$@" 2>/dev/null; }
# What was changed since the last build.
changed() { find src app assets Cargo.toml Cargo.lock build.rs -type f -newer "$SEEN" -print -quit | grep -q .; }
start() { "$APP" "$@" & PID=$!; }

touch "$SEEN"
build || exit
[ $# = 0 ] || set -- "$(realpath "$1")"
start "$@"

while kill -0 "$PID" 2>/dev/null; do
  sleep 1
  [ ! -e target/dev.hold ] || continue
  changed || continue
  # Whoever is writing may not be done yet.
  while changed; do touch "$SEEN"; sleep 3; done
  echo "dev: building"
  build || { echo "dev: it does not build; the window stays as it was"; continue; }
  kill -0 "$PID" 2>/dev/null || break
  while [ "$(ctl state | jq -r '.studio.phase // empty')" = recording ]; do sleep 1; done
  ctl save >/dev/null
  was=$(ctl state)
  kill "$PID"; wait "$PID" 2>/dev/null
  file=$(jq -r '.studio.project // .file // empty' <<<"$was")
  start ${file:+"$file"}
  for _ in $(seq 50); do ctl state >/dev/null && break; sleep 0.2; done
  ctl wait >/dev/null
  if [ "$(jq -r '.studio.project // empty' <<<"$was")" ]; then
    ctl track "$(jq -r .studio.track <<<"$was")" >/dev/null
    ctl view $(jq -r '.studio.view | map(tostring) | join(" ")' <<<"$was") >/dev/null
        ctl seek "$(jq -r .studio.at <<<"$was")" >/dev/null
    [ "$(jq -r .studio.script_window <<<"$was")" != true ] || ctl script_panel on >/dev/null
  fi
  echo "dev: open again"
done
