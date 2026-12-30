#!/bin/sh
# T11: runs PROGRAM in an empty root folder: no library, no terminal database,
# no graphics, no /proc and no /dev. tui_check.py starts it in its namespace:
#   PROGRAM=/path/of/the/static/dshub-tui tui_check.py empty_root.sh [NAME...]
set -e
root=$(mktemp -d "$XDG_DATA_HOME/root-XXXX")
mkdir -p "$root/data"
mount --bind "$XDG_DATA_HOME" "$root/data"
cp "$PROGRAM" "$root/dshub-tui"
export XDG_DATA_HOME=/data
exec chroot "$root" /dshub-tui "$@"
