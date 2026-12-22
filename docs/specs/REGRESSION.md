# Regression list

Before a merge, run the checks for each area that a spec changes. A spec that adds a test that later specs must run adds it here.

## All changes

These checks need no rig:

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
```

## Device communication (`src/backend/`, `src/ui/session.rs`, `emulator/`)

These checks need the rig (free TCP 2009 and UDP 2011):

```sh
cargo test --locked --test emulator -- --ignored
cargo test --locked --test conformance -- --ignored
```

## Interface areas

These smoke scenes need the rig. Run the scenes of each changed area with `bash tests/native-smoke.sh <scenes>`, and look at the screenshots.

| Area | Scenes |
|---|---|
| Data panes and Inspector | `registers parameters system commands inspector log` |
| Plot | `plot` |
| Dashboards and widgets | `dashboard cnc cnc-edit` |
| Map Editor and binding review | `editor review` |
| Shell, windows and themes | `workspace native-window light` |
| Dialogs | `profiles preferences guide` |

For a change to the windows, the frames or the data intake (`src/ui/mod.rs`, `src/ui/session.rs`), also run the hidden-window tests. They need Hyprland and the rig. They move windows of the DSHub process that they start, so ask the user first. Build first: `cargo build --locked --release --features native-smoke --target-dir target/native-smoke-build`.

```sh
python3 docs/specs/Done/daughter-window-redraw/redraw_test.py t1   # the shown daughter must draw at approximately 20 frames/s
python3 docs/specs/Done/daughter-window-redraw/redraw_test.py t3   # no history gap > 0.5 s
```

A change to the theme, the colours or the shared controls (`src/ui/theme.rs`, `src/ui/colors.rs`, `src/ui/controls.rs`) affects all areas: run all scenes with `bash tests/native-smoke.sh`.
