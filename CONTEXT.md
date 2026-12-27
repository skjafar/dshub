# DSHub native application context

The application is the root Cargo package. `cargo run --locked` launches egui/eframe; all application logic and device communication run in Rust. The former Tauri/React application was removed; its sources remain at the `tauri-reference` tag.

## Boundaries

The repository is a Cargo workspace. `crates/core` is the package `dshub-core`: device communication, session, model, Profiles, recordings and diagnostics. It must not use egui, eframe or rfd. The root package `dshub` is the desktop application, and exports the core modules again.

- `src/ui/mod.rs` owns native windows, docked panes, per-Profile layouts, dialogs and persistence. Each daughter window is a deferred viewport with its own frames, so it draws while the main window is hidden. `App::logic` takes the backend events, also while no window draws.
- `crates/core/src/session.rs` owns the live session. `src/ui/session.rs` adds the data stream and the file dialogs of the desktop application to it. It sends actions to one Tokio actor. Only that actor changes device connection and subscription state; drawing never awaits I/O.
- `crates/core/src/backend/` preserves the former application's Rust communication behavior. Tauri macros, handles and task spawning were replaced with ordinary Rust references, `runtime::AppHandle` and Tokio. Window management moved to the UI. This was an integration migration, not the separately requested backend review.
- `crates/core/src/backend/stream/` receives the fast UDP sample stream (`PROTOCOL.md`, section "Stream protocol"). It has its own socket and its own Tokio task, and uses neither the session actor nor the event queue. `protocol.rs` encodes and decodes with no I/O. `receiver.rs` owns the lease, the states and the loss rules. `store.rs` keeps the samples in a fixed amount of memory: raw samples, and blocks of 64 and 256 frames with the lowest and highest values. `record.rs` writes the files on its own thread, behind a queue with a byte limit.
- `src/ui/stream_pane.rs` draws the stream. It copies references to finished chunks under a short lock, and draws one mesh for each trace, because lines are too slow for 16 channels. New data asks only the window that shows the pane for a frame, at most 25 times each second.
- `src/ui/theme.rs` defines the visual system: tonal surfaces, ghost borders, the cyan accent and the type scale (bundled Inter and JetBrains Mono, see `assets/fonts/README.md`). Status colours come from `src/ui/colors.rs` and must stay distinguishable in both themes.
- `src/ui/write_field.rs` is the one field for writing a register or parameter, used by data panes, the Inspector and dashboard widgets: Enter sends, Esc discards, and an outline explains an unsent, refused or unacknowledged value or a read-back that differs from what was sent. Typed text stays in egui's temporary memory, never in the Profile.
- `src/ui/values.rs` saves chosen register or parameter values to `.dshub-values` files and restores them. Values are read fresh before saving. Restore matches entries by name, because addresses move between firmware builds; a changed address or type is a warning the user must accept, and each write keeps its own outcome.
- Plot panes (`src/ui/panes.rs`) keep their own trace list, Link time group, statistics, cursors and per-trace moving averages. Statistics and averages are computed from the recorded samples, never from the thinned points a chart draws.
- `src/ui/table_fit.rs` makes table columns fit their contents when a divider is double-clicked. It reads egui_extras' resize-handle id, which a test guards against egui upgrades.
- `crates/core/src/runtime.rs` holds shared backend state and a bounded queue of typed `Event`s. When full it sheds telemetry, never state transitions. Each burst of events wakes the interface once to repaint; there is no polling timer, IPC, HTTP service or WebView.
- `crates/core/src/model.rs` owns address spaces, map parsing, typed values, Profile artifacts, widget configuration and captured binding identity.
- `crates/core/src/profile_compat.rs` imports/exports the existing version-one portable Profile format and translates dashboard configurations. Native fields preserve additional native settings while a compatible dashboard section remains available to the former interface.
- `crates/core/src/map_files.rs` exports firmware-ready C structures and command definitions.

## Invariants

There is one device connection per application, and one sample stream. All native windows share its readings, control state, log and polling registry. System registers are read-only. Writes and profile commands require Control on the active transport. A queued operation is not a confirmed write: confirmation/refusal comes from device updates; a missing acknowledgement becomes an unknown outcome.

A stream start is not a write and does not need Control. DSHub never starts a stream by itself. The reception never waits for the pane or for the disk: a slow disk loses recording data, and DSHub counts and shows it. Each frame keeps the scale of its own descriptor version. DSHub never joins data across a loss, and never guesses an unknown scale. A pane that is not visible gets no frames from the stream.

Bindings capture name, map type, array extent, address and address space. Changed bindings stop subscribing and cannot write until reviewed. Review includes stored dashboards and nested containers. Map Editor drafts update maps/metadata/commands only; they must not overwrite concurrent dashboard edits.

Named Workspaces and current layouts belong to a Profile. `crates/core/src/profile_store.rs` keeps each Profile (maps, metadata, commands, dashboards) in its own JSON file in the application data folder; unreadable files are renamed aside, never deleted. Settings, layouts, native window geometry and plot definitions persist through eframe storage under a versioned schema with migrations, written only after changes. Live readings, sockets, pending operations and samples do not persist, and neither does the state of a stream. Its settings are part of the layout, and the names of its flags are part of the Profile. Use eframe's storage codec for dock states: their uninitialized geometry may contain infinities that plain JSON cannot roundtrip.

## Verification

`cargo test --locked --workspace` covers domain behavior, headless egui interactions and the sample stream against a test device on a free local port. `cargo test --locked --test emulator -- --ignored` launches the real Python emulator for TCP/UDP integration. `bash tests/native-smoke.sh` exercises twenty native rendering scenes against the emulator with isolated Linux storage and saves screenshots; name scenes (`bash tests/native-smoke.sh registers editor`) to render only those. See `docs/egui-migration.md` for evidence and the remaining platform/hardware acceptance work.
