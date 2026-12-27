# Regression list

Before a merge, run the checks for each area that a spec changes. A spec that adds a test that later specs must run adds it here.

## All changes

These checks need no rig:

```sh
cargo fmt --all --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

## Device communication (`crates/core/src/backend/`, `crates/core/src/session.rs`, `emulator/`)

These checks need the rig (free TCP 2009 and UDP 2011):

```sh
cargo test --locked --test emulator -- --ignored
cargo test --locked --test conformance -- --ignored
```

## Sample stream (`crates/core/src/backend/stream/`, `src/ui/stream_pane.rs`)

`cargo test --locked --workspace` covers the protocol, the losses, the store and the recording, with a test device on a free local port. For a change to the reception, the store, the drawing or the recording, also run these scripts. They need no rig and send nothing to the network. `docs/specs/scripts/README.md` gives the build command.

```sh
D="target/release/dshub target/release/examples/stream_device"
python3 docs/specs/scripts/pane_frame_time.py $D 15 10 10::500,300 10:hidden   # 25 frames/s, 95 % of the frames < 20 ms; 0.1 frames/s when hidden
python3 docs/specs/scripts/record_load.py $D 60 record target                  # no lost packet, no missing frame
```

For a change to the protocol code, also run the independent check with the simulator of the datastream library: `docs/specs/scripts/get_stream_boards.sh`, then `cargo test --locked --test stream -- --ignored`.

## Interface areas

These smoke scenes need the rig. Run the scenes of each changed area with `bash tests/native-smoke.sh <scenes>`, and look at the screenshots.

| Area | Scenes |
|---|---|
| Data panes and Inspector | `registers parameters system commands inspector log` |
| Plot | `plot` |
| Stream pane | `stream stream-light` |
| Dashboards and widgets | `dashboard cnc cnc-edit` |
| Map Editor and binding review | `editor review` |
| Shell, windows and themes | `workspace native-window light` |
| Dialogs | `profiles preferences guide` |

For a change to the windows, the frames or the data intake (`src/ui/mod.rs`, `crates/core/src/session.rs`), also run the hidden-window tests. They need Hyprland and the rig. If a window of the desktop is on a special workspace, use `docs/specs/scripts/hidden_window_regression.sh` for t1 and t3. They move windows of the DSHub process that they start, so ask the user first. Build first: `cargo build --locked --release --features native-smoke --target-dir target/native-smoke-build`.

```sh
python3 docs/specs/Done/daughter-window-redraw/redraw_test.py t1   # the shown daughter must draw at approximately 20 frames/s
python3 docs/specs/Done/daughter-window-redraw/redraw_test.py t3   # no history gap > 0.5 s
```

A change to the theme, the colours or the shared controls (`src/ui/theme.rs`, `src/ui/colors.rs`, `src/ui/controls.rs`) affects all areas: run all scenes with `bash tests/native-smoke.sh`.
