#!/usr/bin/env bash
# Shows dshub-tui with the emulated CNC, in an isolated network and with a
# temporary data folder. It needs the rig. Build first:
#   cargo build --locked --release -p dshub-tui
# Usage: tui_demo.sh [stream] [OPTIONS of dshub-tui]
# "stream" adds a stream device (16 channels at 48 kHz) with a loss each 8 s,
# and a Profile with the names of the SCE-CC flags. Press 7, then S. Build also:
#   cargo build --locked --release --example stream_device
# The machine moves until you take Control.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$(git -C "$here" rev-parse --show-toplevel)"
[ -n "${ISOLATED:-}" ] || ISOLATED=1 exec unshare -rn bash -c 'ip link set lo up && exec bash "$0" "$@"' "$here/tui_demo.sh" "$@"
data=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$data"' EXIT
# Plot 1 has three traces: press 5.
mkdir -p "$data/dshub/tui"
trace() { echo "{\"binding\": {\"space\": \"register\", \"address\": $1, \"name\": \"$2\", \"data_type\": \"uint32_t\"}, \"scale\": $3}"; }
echo "{\"plots\": {\"cnc_motor_controller\": [{\"traces\": [$(trace 4 SPINDLE_RPM 1), $(trace 13 SPINDLE_SPEED_SETPOINT 1), $(trace 5 SPINDLE_LOAD 100)]}]}}" >"$data/dshub/tui/settings.json"
python3 -u emulator/dshub_emulator.py --local >/dev/null 2>&1 &
sleep 1
python3 "$here/cnc_motion.py" >/dev/null 2>&1 &
profile="CNC Motor Controller"
if [ "${1:-}" = stream ]; then
  shift
  profile=$data/demo.dshub-profile
  python3 - "$profile" <<'PY'
import json, sys
maps = {k: open(f'assets/maps/cnc_{f}.map').read() for k, f in (('registers', 'registers'), ('parameters', 'parameters'))}
flags = json.load(open('docs/specs/scripts/sce-cc-flags.json'))['flags']
json.dump({'dshub_profile': 1, 'name': 'Stream demo', 'maps': maps,
           'metadata': {'registers': {}, 'parameters': {}, 'streamFlags': flags}}, open(sys.argv[1], 'w'))
PY
  # The device is the job, so the trap stops it.
  target/release/examples/stream_device 22012 >/dev/null 2>&1 < <(while sleep 8; do echo "lose 3"; sleep 8; echo "gap 480"; done) &
fi
XDG_DATA_HOME=$data target/release/dshub-tui 127.0.0.1 --profile "$profile" "$@"
