#!/usr/bin/env bash
# Confirms the findings of the spec with the DSHub core and a simulated device
# (rules of datastream 0.5.1.0). Each test has its own isolated network.
# Time: approximately 15 s after the build. It uses no rig port outside.
set -eu
cd "$(dirname "$0")"
target=$(git rev-parse --show-toplevel)/target/ds-probe
CARGO_TARGET_DIR=$target CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2} cargo build -q --locked
out=$target/results; mkdir -p "$out"
export XDG_DATA_HOME=$out/data
one() {
  unshare -rn bash -c "ip link set lo up; ip link add d0 type dummy
    ip addr add 10.9.0.1/24 brd + dev d0; ip link set d0 up
    python3 device.py 22009 22011 $2 >'$out/device-$1.txt' 2>&1 & device=\$!; sleep .5
    timeout 40 '$target/debug/ds_probe' $1 >'$out/$1.txt' 2>&1; sleep .2; kill \$device"
}
one scan "" & one refused refuse & one tcp "" & one udp "" & one name "" & wait
for t in scan refused tcp udp name; do
  echo "=== $t"; cat "$out/$t.txt"; echo "--- device"; sort "$out/device-$t.txt" | uniq -c
done
