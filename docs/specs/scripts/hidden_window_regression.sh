#!/usr/bin/env bash
# The hidden-window tests of docs/specs/REGRESSION.md, in a network namespace
# that has only the local interface.
# Usage: hidden_window_regression.sh DSHUB t1|t3   (Hyprland, with the rig; ask the user first)
# The results go to target/hidden-window/.
# redraw_test.py stops if a window is on a special workspace, because Hyprland
# 0.57 gives no number for it. This script gives it the name in place of the number.
set -euo pipefail
cd "$(dirname "$0")/../../.."
[ -n "${ISOLATED:-}" ] || ISOLATED=1 exec unshare -rn bash -c 'ip link set lo up && exec bash "$0" "$@"' "$PWD/docs/specs/scripts/hidden_window_regression.sh" "$@"
exec python3 -B - "$2" --binary "$(realpath "$1")" --label "$PWD/target/hidden-window/$2" <<'PY'
import json, sys
sys.path.insert(0, 'docs/specs/Done/daughter-window-redraw')
import redraw_test
redraw_test.layout = lambda: {c['address']: c['workspace'].get('id', c['workspace']['name'])
                              for c in json.loads(redraw_test.hypr('clients', '-j'))}
redraw_test.BINARY = redraw_test.Path(sys.argv[3])
redraw_test.main()
PY
