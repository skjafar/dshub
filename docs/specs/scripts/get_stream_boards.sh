#!/usr/bin/env bash
# Gets the datastream library at a fixed commit and builds two stream devices
# for this computer. The library has a different licence from DSHub, so it
# stays outside the repository.
#
# Usage: get_stream_boards.sh [FOLDER]
#   FOLDER   default: ${XDG_CACHE_HOME:-~/.cache}/dshub-datastream
# Results: FOLDER/bin/sim_board    (from the library: 8 x I32 at 48 kHz)
#          FOLDER/bin/stream_board (stream_board.c: 16 channels, with faults)
#          FOLDER/src/tools/test_stream.py (the reference client)
set -euo pipefail
commit=42e4912
url=https://github.com/skjafar/datastream
branch=ds/udp-streaming
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-${XDG_CACHE_HOME:-$HOME/.cache}/dshub-datastream}
mkdir -p "$out/bin"
[ -d "$out/src/.git" ] || git clone -q -b "$branch" "$url" "$out/src"
git -C "$out/src" -c advice.detachedHead=false checkout -q "$commit"
flags="-DDS_STREAM_HOST_TEST -I$out/src/tests/host/mock -I$out/src/include -std=c11 -Wall -Wextra -O2"
for board in "$out/src/tests/host/sim_board.c" "$here/stream_board.c"; do
    ${CC:-gcc} $flags -o "$out/bin/$(basename "$board" .c)" "$board" "$out/src/src/dsStream.c" -lm
done
echo "$out"
