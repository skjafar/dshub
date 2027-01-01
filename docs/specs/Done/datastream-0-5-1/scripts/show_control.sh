#!/usr/bin/env bash
# Shows the Control functions of DSHub with the emulator. The network is
# isolated and the settings are temporary, so it needs no rig and changes no
# setting of the user.
# Use: docs/specs/Done/datastream-0-5-1/scripts/show_control.sh [DSHUB]
# Type a command in this terminal while DSHub runs:
#   take      a different UDP client takes Control
#   release   a different UDP client releases Control
#   owner     show the owner of Control in the device
set -eu
cd "$(dirname "$0")/../../../../.."
program=$(realpath "${1:-target/debug/dshub}")
state=$(mktemp -d); trap 'rm -rf "$state"' EXIT
XDG_DATA_HOME=$state XDG_CONFIG_HOME=$state unshare -rn bash -c '
  ip link set lo up
  python3 -u emulator/dshub_emulator.py --local >/dev/null 2>&1 &
  emulator=$!
  "$1" >/dev/null 2>&1 &
  dshub=$!
  (while kill -0 $dshub 2>/dev/null; do sleep .2; done; sleep .3
   echo "DSHub ended."; python3 "$2" owner; kill $emulator) &
  echo "Connect DSHub to 127.0.0.1. Commands here: take, release, owner"
  while kill -0 $emulator 2>/dev/null; do
    if read -r -t 1 command; then python3 "$2" "$command"; fi
  done' _ "$program" docs/specs/Done/datastream-0-5-1/scripts/udp_client.py
