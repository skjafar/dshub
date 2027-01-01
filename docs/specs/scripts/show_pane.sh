#!/usr/bin/env bash
# Shows the Stream pane with the test device (16 channels at 48 kHz).
# Usage: docs/specs/scripts/show_pane.sh [TIME_WINDOW_SECONDS] [dark|light]
#
# DSHub and the device run in a network that has only the local interface, so
# they send nothing to the network. The settings of your DSHub do not change.
# Type a fault and Enter in the terminal, for example:
#   gap 3000 | lose 5 | drop 3 | freeze | run | scale 0.0002 | restart
#   silent 1 | silent 0
# Close the window to end. Build first:
#   cargo build --release --features native-smoke --bin dshub --example stream_device
set -euo pipefail
if [ -z "${ISOLATED:-}" ]; then
    ISOLATED=1 exec unshare -rn bash -c 'ip link set lo up && exec bash "$0" "$@"' "$0" "$@"
fi
cd "$(dirname "$0")/../../.."
state=$(mktemp -d)
target/release/examples/stream_device 22012 <&0 &
device=$!
trap 'kill "$device" 2>/dev/null || true; rm -rf "$state"' EXIT
sleep .5
XDG_DATA_HOME=$state XDG_CONFIG_HOME=$state DSHUB_SMOKE_SCENE=stream \
    DSHUB_SMOKE_STREAM="22012 ${1:-1} ${2:-dark}" target/release/dshub >/dev/null 2>&1
