# Shared scripts for the specs

Each spec uses these scripts. Do not write a new script for a job that one of them does. If a spec needs more, improve the script here, keep its old use working, and update this file. Put only a script for one spec in the folder of that spec.

`.gitignore` ignores each folder with the name `scripts/`. Add a new file here with `git add -f`.

No script here uses a physical device. A script that needs the rig (TCP 22009, UDP 22011) says so in its table.

## Stream devices

The datastream library has a different licence from DSHub. `get_stream_boards.sh` puts it in a cache folder outside the repository. Do not copy its code into DSHub.

| Script | Use |
|---|---|
| `get_stream_boards.sh [FOLDER]` | Get the library at a fixed commit, and build `sim_board` and `stream_board` |
| `stream_board.c` | A device with the 16 SCE-CC channels at 48 kHz. Commands on its standard input make gaps, lost packets, a frozen source and a descriptor change |
| `stream_boards.py` | Python module: start a device on a free local port, load the reference client |
| `record_stream_vectors.py OUTPUT.json` | Record the byte vectors of the stream protocol (`tests/stream-vectors.json`) |
| `stream_buffer.py [BYTES ...]` | Measure how long a UDP receive buffer holds the full stream |

`DSHUB_DATASTREAM` names the cache folder, if it is not `~/.cache/dshub-datastream`.

`sce-cc-flags.json` has the names of the FLAGS bits of SCE-CC. Import it in the Stream pane with **Names** > **Import…**.

## Datastream library rules

`library_rules.sh [TEST NAME]` runs `crates/core/tests/library_rules.rs` with the emulator. Each test has its own isolated network, so it needs no rig and takes approximately 15 s after the build.

## Stream pane

These scripts run DSHub with the test device `examples/stream_device.rs`, in a network namespace that has only the local interface. They need Linux with `unshare` and `ip`. Build first:

```sh
cargo build --locked --release --features native-smoke --bin dshub --example stream_device
```

The arguments DSHUB and STREAM_DEVICE are then `target/release/dshub` and `target/release/examples/stream_device`.

| Script | Use | Rig |
|---|---|---|
| `show_pane.sh [SECONDS] [dark\|light]` | Show the pane, and type faults of the device in the terminal | no |
| `pane_frame_time.py DSHUB STREAM_DEVICE SECONDS SPAN...` | Frame rate, frame time, processor time and memory. SPAN can also hide the pane, set a still pointer or add register polling | only with polling |
| `record_load.py DSHUB STREAM_DEVICE SECONDS record\|record-csv FOLDER` | Record the full stream, and look for missing frames with a second reader (`check_raw.py`) | no |
| `polling_with_stream.py DSHUB STREAM_DEVICE SECONDS ROUNDS` | Polling rate and layout time of a Plot, with and without a stream | yes |
| `idle_cpu.py DSHUB_A DSHUB_B SECONDS ROUNDS` | Processor time of two builds with no device, at the same time | no |
| `hidden_window.py DSHUB STREAM_DEVICE [SECONDS]` | The pane in a daughter window while the main window is hidden (Hyprland, ask the user first) | yes |
| `hidden_window_regression.sh DSHUB t1\|t3` | The hidden-window tests of `REGRESSION.md` (Hyprland, ask the user first) | yes |

## Speed

| Program | Use |
|---|---|
| `plot_frame_bench/` | Measure layout, paint and full frame time of 57,600 line points in four plots, and the delay of a UDP receiver at the same time. It opens a window: do not cover it |

```sh
CARGO_TARGET_DIR=target cargo build --release -j 2 --manifest-path docs/specs/scripts/plot_frame_bench/Cargo.toml
target/release/plot_frame_bench noise lines 15
```
