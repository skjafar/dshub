# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop

DSHub is a native desktop application (Rust, egui/eframe, Tokio) for Linux, Windows and macOS. It has no web view and no HTML. Use desktop conventions, not web or mobile conventions.

## Users

- Primary: embedded engineers. They connect to a device over TCP or UDP, examine raw registers and parameters, plot live signals, edit register maps and send commands during firmware development and bring-up.
- Secondary: operators. They monitor equipment (for example a CNC machine) on dashboards that an engineer prepared.

## Product Purpose

DSHub is a workstation to monitor and control devices over TCP and UDP. It shows live device data, lets the user write registers and parameters safely, and records and plots signals. Success means that the user always knows the current device state and the real outcome of each write.

## Operating Context

- One device connection for each application. All native windows share the same live session, readings, control state and log.
- Panes: Registers, Parameters, Plot, Inspector, Map Editor, dashboards with sixteen widget kinds, and the log. Panes dock in the main window or in daughter windows.
- Profiles keep maps, metadata, commands, dashboards, named Workspaces and layouts. Values can be saved to and restored from `.dshub-values` files.
- A bundled Python emulator simulates a CNC device for development and screenshots.

## Capabilities and Constraints

- Writes and commands require Control on the current transport. A queued operation is not an acknowledgement. The interface must show refusal and unknown-outcome states.
- System registers are read-only in every data pane and widget.
- A binding that drifted from its captured entry identity stops polling and blocks writes until the user reviews it.
- Never block the drawing thread on network I/O.
- Keep compatibility with the version-one portable Profile format and all sixteen dashboard widget kinds.

## Brand Commitments

- Fonts: the bundled Inter (interface text) and JetBrains Mono (numeric and raw data) in `assets/fonts/`.
- Two themes, dark and light. Status colours must stay distinguishable in both themes.
- Dense, readable and explicit about the current device state. Stable numeric alignment.
- Slight decorative animation is permitted. Animation must not compete with device information.
- All interface text uses ASD-STE100 Simplified Technical English.
- Not binding: a dark-first look and a cyan accent. The current theme uses both, but future work can change them.

## Evidence on Hand

- Screenshots of the current look: `docs/screenshots/` (workspace, cnc, plot, registers, editor, light).
- The smoke harness `tests/native-smoke.sh` renders the real application against the emulator and saves screenshots.
- No user research, testimonials or usage metrics are on hand. Do not invent them.

## Product Principles

1. The device state is always explicit: connection, control, pending, refused and unknown outcomes are visible.
2. Engineer speed first: dense information, keyboard access and exact values, without loss of readability for operators.
3. Safety before convenience: no silent write, no write to a read-only or drifted binding.
4. Calm and precise: the interface does not compete with device data.
