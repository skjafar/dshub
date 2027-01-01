"""The task of T6 and T7: 15 registers and 15 parameters in four plots."""
import json, re
from pathlib import Path


def settings(folder, span, table_ms=500):
    """Writes the settings of dshub-tui: 30 values at 5 Hz, `span` in s."""
    def entries(space, name):
        text = Path(f'assets/maps/{name}').read_text()
        found = re.findall(r'^\s*(\w+)\s+(\w+)\s*;', text, re.M)
        assert len(found) >= 15, (name, found)
        return [dict(space=space, name=n, data_type=t, address=i) for i, (t, n) in enumerate(found[:15])]
    values = entries('register', 'cnc_registers.map') + entries('parameter', 'cnc_parameters.map')
    plots = [dict(span=span, traces=[dict(binding=b) for b in values[i:i + 8]]) for i in range(0, 30, 8)]
    file = Path(folder, 'dshub/tui/settings.json')
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(json.dumps(dict(poll_ms=table_ms, plot_ms=200, plots={'cnc_motor_controller': plots})))
