#!/usr/bin/env bash
# Runs the tests of the datastream library rules (crates/core/tests/library_rules.rs).
# Each test has its own isolated network, so they run at the same time and need no rig.
# Time: approximately 2 minutes after the build: one test stops its network for 90 s.
# Use: docs/specs/scripts/library_rules.sh [test name filter]
set -eu
cd "$(dirname "$0")/../../.."
program=$(cargo test --locked -p dshub-core --test library_rules --no-run 2>&1 | tee /dev/stderr |
  sed -n 's/.*(\(.*library_rules-[0-9a-f]*\)).*/\1/p')
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
export XDG_DATA_HOME=$work DSHUB_ISOLATED_NETWORK=1
one() {
  if unshare -rn bash -c 'ip link set lo up; ip link add d0 type dummy
      ip addr add 10.9.0.1/24 brd + dev d0; ip link set d0 up
      cd crates/core; exec "$@"' _ "$program" --include-ignored --exact "$1" >"$work/$1" 2>&1
  then echo "PASS $1"; else echo "FAIL $1"; grep -A6 panicked "$work/$1"; touch "$work/failed"; fi
}
program=$(realpath "$program")
for test in $("$program" --list --format terse 2>/dev/null | sed -n 's/: test$//p' | grep -- "${1:-}"); do one "$test" & done
wait
[ ! -e "$work/failed" ]
