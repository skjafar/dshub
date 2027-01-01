## [0.5.1] - 2027-01-01 - DSHub in the terminal and datastream library 0.5

- **CAUTION: DSHub now needs datastream library 0.5.0.0 or later in the device.** The default ports are now TCP 22009, UDP 22011 (data and discovery) and UDP 22012 (stream). A scan does not find a device with the old ports 2009 and 2011.
- You can change the default ports in the Preferences, and in `dshub-tui` with the key `O` in the Connect view. If a connection on a default port fails, the message tells you what to do.
- New **Release control** button. DSHub can also release the Control of a different interface, after a question that names it. The top bar, and the first line of `dshub-tui`, show who has Control.
- DSHub releases its Control when it disconnects or closes, on TCP and UDP. It waits at most 100 ms for this.
- On UDP, DSHub shows "Control held" only after its own Take Control, and says that all UDP clients share Control. A refused Take Control no longer shows as held.
- DSHub shows "Connected" on TCP only after the first reply. If another client has the device, one message says so, and the attempt stops. After a network loss, DSHub connects again with longer delays.
- A refused write or command shows its reason, for example "Refused: the device does not permit this value".
- If a scan finds no device, DSHub and `dshub-tui` tell you that a firewall can be the cause. They can then query all addresses of one network. You select the network, and a message shows the risk first.
- New command **`dshub-tui`**: DSHub in a terminal, for a computer with no desktop or for an SSH session. Each DSHub package installs it together with `dshub`. It connects to a device, shows and writes values, sends commands, plots, records, and shows the dashboards and the data stream. It uses the Profiles and the safety rules of DSHub.
- The Connect view of `dshub-tui` has fields for the IP address, the port and the transport.
- For Linux computers with no desktop, each release also has `dshub-tui` as one static file for x86_64 and ARM64. It needs no libraries and no graphics.
- `dshub-tui` is tested on Linux (x86_64 and ARM64), with simulators and with a stream from a real SCE-CC. On Windows and macOS, only automatic tests have used it.
- **CAUTION: `E_STOP` and `EMERGENCY STOP` in `dshub-tui` are not a safety device.** They need the network, the computer and the terminal.
- The parts of DSHub with no user interface are now in the package `dshub-core`. DSHub works as before.

## [0.4.0] - 2026-12-24 - Stream pane

- New **Stream** pane for devices that send their samples over UDP (datastream stream protocol version 1). It receives, for example, the 16 channels of SCE-CC at 48 kHz, plots them live and shows each loss with its cause. The other panes keep their polling rate.
- The pane makes one plot for each type and unit, with a common time axis, cursors, Pause and time windows from 10 ms to 10 minutes. Integer flags show as lanes. You can name their bits, and the Profile keeps the names.
- **Record** writes the full stream to a raw file or a CSV file. DSHub can convert a raw file to CSV.
- The Stream pane is tested with simulators on Linux. The test with a real device is not done yet.
- **CAUTION: before you go back to DSHub 0.3.10 or older,** close the Stream pane in all layouts and Workspaces. If you do not, the older version cannot read the settings, and starts with default preferences and layouts. It keeps your old settings in a file with the name `dshub-native-v1-unreadable-….ron` in the application data folder. The Profiles stay, but an older version removes the names of the stream flags when it saves a Profile.

## [0.3.10] - 2026-12-22 - Live separate windows

- A separate window now draws live data while the main window is hidden, for example on a workspace that is not shown or behind a full-screen window. Each window now has its own frames. Before, all windows stopped on Wayland compositors such as Hyprland.
- The data intake continues while all windows are hidden. A Plot has no gap when its window is shown again, and the event queue no longer fills.
- When you close a separate window, it closes at once, also while the main window is hidden.
- A trace that is hidden in the Plot legend no longer sets the vertical range. With Follow live on, the vertical axis fits the visible traces. With Follow live off, hiding or showing a trace fits the vertical axis to the visible traces in the current time range. When you show a trace again after all traces were hidden, the Plot shows its window again with the vertical axis fitted to that trace.

## [0.3.9] - 2026-12-16 - Stable Plot curves

- Plot curves keep the same shape when you move the view, zoom or change the window size. A dense curve no longer changes into a filled band, and a gap in the samples no longer shows as a filled wedge. egui_plot 0.39 (in 0.3.8) changed dense lines into filled bands; DSHub now turns this off.
- The Plot thins each trace in columns of at most one pixel, at fixed times. Each column keeps its first, lowest, highest and last sample, so the curve has the same top and bottom as all the samples. The curve no longer changes its look at 2000 samples.
- A line stops at a gap in the samples: a time between two samples of more than 5 times the typical time of that trace. The Mini Plot widget uses the same thinning and gaps.

## [0.3.8] - 2026-12-14 - egui 0.38

- Update to egui/eframe 0.38, egui_dock 0.23, egui_plot 0.39, egui-phosphor 0.15, jiff 1.1 and if-addrs 0.16, and to the latest compatible versions of the other dependencies. Rust 1.95 or newer is required.
- Tables keep their row spacing. Plot grid lines are lighter.
- Data tables and write fields on the built-in dashboards are 2 px taller, so that their text fits with the new text rendering of egui 0.38.

## [0.3.7] - 2026-12-14 - Dependency security update

- serde_json is updated to 1.0.157. This version repairs three security advisories: RUSTSEC-2026-0650 (a deep JSON file can overflow the stack), RUSTSEC-2026-0649 (a `RawValue` read from a `Map` skips the JSON validation) and RUSTSEC-2026-0659 (a `bool` map key can make an error message that is not UTF-8). DSHub reads JSON from the Profile files and values files that users import.
- serde, serde_core and serde_derive are updated to 1.0.230, and pin-project-lite to 0.2.19. The earlier versions were yanked.
- Use this version instead of 0.3.6. It has the same changes as 0.3.6.

## [0.3.6] - 2026-12-14 - A clearer interface

- The top bar shows if this session has Control, as a lock segment. It also shows the number of writes that are pending, that have no acknowledgement, or that the device refused. A Ctrl+K button opens the command palette. A separate window shows the device state in a strip at its top.
- Data panes show a status icon beside a value that has a problem. Hover the icon to see the problem. Healthy values have no colour. The Status column is removed. Command outcomes show beside Send.
- In a narrow data pane, a More menu holds the toolbar actions. Right-click a row for Read, Plot, Copy name and Copy value.
- In a Plot, scroll zooms the time axis and Shift+scroll zooms the value axis. View and Export menus hold the Plot settings and exports. The Plot has fewer grid lines.
- The Map Editor has the tabs Registers, Parameters, System Registers, Commands and Board types. Each row has an inline details panel and buttons to move it up, move it down or remove it. Alt+Up and Alt+Down move the row that has focus. Bit names show in an aligned table.
- In the built-in CNC dashboard, EMERGENCY STOP has a red fill, and Reset E-stop is farther from it. In a narrow pane, dashboard widgets go to the next row.
- Ctrl+scroll and a touchpad pinch zoom the full interface.
- Digit grouping in dashboard numbers is off by default. Saved settings keep their value.

## [0.3.5] - 2026-12-06 - Plot windows, sampling and speed

- A zoomed or moved Plot draws quickly. Before, a zoomed view drew each trace along all of its length, and a dashed trace made one shape for each dash. On noisy data, one frame took minutes. Now a Plot draws only the visible time, with a margin. A dashed trace that is very long on the screen is drawn as a solid line.
- A Plot keeps every sample its window shows: the "Samples kept per trace" preference is now a minimum, and history covers the longest open Plot window (up to two million samples per trace). Before, 20,000 samples at 10 Hz held only about 33 minutes, so a 1 h window never filled.
- A window chosen for a Plot applies to the view even when it is not following live.
- Plot windows can be typed in the Custom field beside the window list, for example `45 min`, `2 h` or `1 h 30 min`, up to 7 days; the Preferences default window also goes up to 7 days.
- The crosshair also draws a horizontal line through the pointer in the Plot being hovered.
- Preferences › Data has separate **Widget sampling time** and **Plot sampling time** settings, replacing the shared "Widget and plot interval". Plots keep the rate they had. Each Plot can set its own with **Sampling** in its toolbar; a trace shown in several Plots is read as often as the fastest of them asks.
- The default widget sampling time is 500 ms, down from 100 ms, leaving link capacity for Plots; the default plot sampling time stays 100 ms. Saved settings keep their values.
- A Plot whose traces arrive less often than its sampling time asks shows the rate it actually gets beside **Sampling**, for example `≈ 113 ms`, with the reason on hover.

## [0.3.4] - 2026-11-26 - Plot analysis and saved values

- Each Plot lists only its own traces. **Add trace…** offers traces other Plots in the Profile use, and × removes a trace from that Plot alone, with Undo. A trace no Plot shows is dropped.
- **Link time** shares the time axis, window, Pause, Follow live, cursors and the crosshair read-out between linked Plots, including Plots in other windows. Off by default.
- **Stats** adds a table under a Plot with each trace's current value, minimum, maximum, mean, peak-to-peak, standard deviation and sample count over the visible time, computed from every recorded sample. A **Σ** beside each trace puts it in the table or takes it out. The table fills the pane with columns whose width changes only with the pane; values show the decimals set in Preferences › Data (default 6), fewer, down to 2, when they would not fit.
- **Cursors** places two draggable cursors, A and B. The table then covers the span between them and adds each trace's value at A, at B and their difference.
- **Avg** beside a trace draws its moving average over a number of samples, starting at the first full window; its statistics leave out the samples before that. **Show raw** adds the raw samples faintly, and the Stats table lists each line drawn.
- **Save values…** in the Registers and Parameters panes reads the ticked entries from the device and saves them to a `.dshub-values` file. **Restore values…** matches a file's entries by name; entries whose address or type changed are flagged, unticked until accepted and listed again before sending; missing, read-only and already-equal entries are skipped; retyped values are converted by value; each write shows its outcome.
- Write fields keep the keyboard after Enter, and after a confirmation closes, so the next value can be typed and sent straight away.
- A Dropdown can have a bit mask: its options then choose the value of those bits alone, and choosing one rewrites only those bits of the last reading, after any earlier write has been read back.
- Importing a Profile whose widgets write or send commands without asking now offers to make them all ask first or to import the Profile as is, instead of always making them ask.
- Hold to confirm for critical commands works: the hold no longer stopped counting after 0.8 s, and a second open window no longer reset it.

- Emulator: behaves as a device built on the datastream library. TCP serves one client at a time and reads one frame per receive, answering a partial frame with a size error instead of joining it with the next. Writable registers and parameters take any value, as `dsSetRegister()` and `dsSetParameter()` do; homing and E-stop override setpoints instead of refusing writes, and unusable parameter values fall back to defaults. Reset firmware restarts without a reply. Size-error replies carry address 0, as in datastream 0.3.3.1.

## [0.3.3] - 2026-11-13 - Write fields

- Registers, Parameters and the Inspector have a Write column with a field for every read/write entry; values are no longer edited in place. Enter sends, Esc discards, and there are no Write buttons, here or in dashboard Data Table and Value Write widgets. A write field is outlined, with the reason on hover, while its value is unsent, refused or unacknowledged, or when the device reads back a different value.
- Data Table write fields are always shown on writable rows, not only on hover.
- Double-clicking a column divider in the Registers, Parameters and Commands tables fits the column to its contents; columns can be narrowed to a sliver but not hidden.
- Changed-value outlines are drawn inside their fields, so table rows no longer clip them.
- A container fitted to its contents no longer scrolls, including in edit mode while one of its widgets is hovered, and a container narrower than 160 px no longer scrolls sideways.
- Plot legends sit at the top left, and the crosshair read-out is only as wide as its names and values.
- A widget sized to its content fit no longer clips its last row; write fields are exactly one control tall.
- Emulator: axes follow a trapezoidal motion profile and stop on target; the former model overshot by about half the move and oscillated, so homing could take a minute to settle. Homing seeks the switch, backs off and approaches again, then sets the home position, so it is visible even from home. Setpoint writes and jogs for a homing axis are refused.

## [0.3.2] - 2026-11-12 - Consistent widgets

- System register reads answered with the operation code (6), as earlier emulators and firmware did, are accepted again. They were discarded as unmatched, so each one waited out the request timeout: readings nearly froze and the request queue backed up.
- A device on this machine whose discovery reply claims a loopback address is reached on loopback, so an emulator serving only on 127.0.0.1 connects from the scan list.

- A new connection reads the rows in view once, so tables no longer show "Unread" until Live or Read all is used.
- Commands pane: the Profile's commands come first and library commands below; critical commands are marked, and Send shows the argument it will use.
- Status bar shows the round-trip time, requests answered per second, and a warning when the request queue is backing up.
- Disconnect button in the top bar. Ctrl+S saves the dashboard or map changes in view. Preferences has an interface scale, which Ctrl + and Ctrl − also change.
- Built-in dashboards are read-only: "Duplicate to edit" makes an editable copy. A built-in that was edited before this version is kept as "(previous)" when it is replaced.
- A Profile can name the board types it is for. DSHub warns when the connected device reports another board and offers the matching Profile.
- Plot panes have their own time window, a Normalise view, and Undo for Clear data.
- Dashboards can **Fit width** in view mode. Thresholds, limits, scale factors, command codes and array lengths change only by typing, never by an accidental drag.
- A read the device refuses is shown as "Read refused" instead of a value, and is never plotted or recorded.
- The request rate limit holds when many values are polled at once (it let concurrent polls through together).
- Each polled address has at most one read waiting, so polling faster than the device answers no longer fills the request queue ahead of operator reads, writes and commands.
- Switching Profile while connected asks first. Imported Profiles report sections that could not be read, and their write and command widgets ask before acting.
- Discovery connects to the address a reply came from and flags a reply that claims another.
- Device data repaints at most about 40 times a second, and the backend uses two worker threads: about half the CPU on busy dashboards.
- Input controls have outlines of at least 3:1 contrast. Warning, error and information statuses carry a shape as well as a colour; the dark theme's amber and the light theme's green and amber were changed so they also differ in brightness. Extra threshold colours and plot traces have light-theme variants, and traces past the fourth are dashed.
- Hold-to-confirm works with Space or Enter. Segmented choices are underlined and report their selection to screen readers.
- A late acknowledgement settles a write or command shown as "Unknown". A recording that cannot be written stops and says so. Profile files are synced before replacing the old one, which is kept as `.json.bak`. CSV exports escape quotes and formulas.
- CI runs on every push to master, checks advisories, licences and sources with cargo-deny, pins actions by commit, and publishes SHA-256 checksums with each release.
- The emulator can delay replies (`--latency-ms`) and drop UDP replies (`--drop-rate`, `--seed`) for testing slow and lossy links.
- Dashboard widgets share one layout: content starts the same distance from every widget's edge, widgets inside a group draw no second border, and every widget's title is the same quiet caption. Corner radii are named theme values.
- A healthy reading shows no status mark; only stale, refused, unread or offline readings are marked and explained. A table whose rows all share one status says it once in its title.
- Choosing an entry for a widget fills its Unit from the map, or empties it when the map has none; the unit can then be edited. Value Write shows its unit.
- Disabled dashboard controls say why on hover: Edit mode, no connection, no Control, or a read-only entry. Write and command outcomes are one status glyph beside the control, so widgets no longer grow while a write is pending; the jog pad shows its last outcome in its centre.
- Buttons have a Style: Action, Neutral or Danger (red text and outline). Buttons coloured by their first threshold convert on load; EMERGENCY STOP is Danger.
- Encoder Display is merged into Value Readout, which can multiply by a factor with fixed decimals and show the raw value. Stored Encoder Displays and version-one Profiles convert on load, and exports still write them as encoder displays.
- Value Write no longer overflows its box. Bars, gauge arcs, unlit lamps and clear bits have a track tone that is visible on the light theme.
- Gauges are centred and show threshold zones and ticks; Progress Bars are thicker, can show their limits, and mark each threshold. The Dropdown fills its width. Text size scales every part of a widget.
- Large decimal numbers on dashboards are grouped in threes with thin spaces (Preferences → Data → Group digits; inputs are never grouped).
- Status Matrix: "A set bit is" OK, Warning or Error. Mini-Plot fills its box, uses the trace palette and shows the latest value in its title. Data Table inputs appear on the hovered row, and tables can name their columns. Labels can be aligned, semibold and weak or accent.
- Redesigned CNC dashboards. Operator: a short position trend in each axis group, quiet Disable and Stop buttons beside the actions that start motion, and limits on the spindle load bar. Trends: four larger plots with the latest value in their titles, beside driver states and link health. Tuning: tables with column headings and a Flash memory group. The CNC Profile gains write limits (spindle speed 0–24000 RPM, no negative gains, speeds or jog distance) and a 1000-count jog step.
- A widget's status no longer runs over its title: the title shortens, and a narrow widget shows the mark alone.

## [0.3.1] - 2026-11-10 - Dashboard redesign

- Dashboard edits are a draft saved with Save or discarded with Revert; changed widgets are outlined as in the Map Editor, and leaving edit mode, switching dashboards or closing the pane waits until the draft is saved or reverted.
- The Default Profile has a Widget showcase dashboard with every widget kind under a caption, bound to the library's system registers so it shows live values on any device; writes go to PLACEHOLDER and ask first. Existing settings gain it once, appended to the Default Profile's dashboards. The Status Matrix no longer clips its last column at narrow widths.
- Label widget: borderless text on a dashboard. It is kept in the Profile's native dashboards; the version-one dashboard section, read by the former application, leaves it out.
- Value Readout, State LED, Dropdown, Progress Bar, Value Write, Button and Label widgets have no card border. Any widget's label is optional (an empty label drops the title row unless the reading needs attention), a State LED whose states have no labels shows only its lamp, Progress Bar and Value Write can hide their value text, and every widget has an adjustable text size.
- Directional Control buttons sit on a 3×3 compass grid: north at the top, diagonals in the corners, the centre empty; rows without a direction are left out. The CNC Operator dashboard has one Jog pad beside the Machine group (Y+ north, Y− south, X+ east, X− west, Z+ north-east, Z− south-west) with the jog step, instead of a jog control in each axis group.
- The LED Indicator is merged into the State LED, configured only by its states. Dashboards and version-one Profiles with an LED Indicator load it as a State LED: its on value becomes a state with its On label and colour, and its Off label a grey state for every other value. Exports write it as a State LED.
- Threshold colours are chosen from swatches: grey, red, yellow and green, blue and cyan (all following the theme), four extra colours, or any colour from a picker. A chosen colour keeps the rule's role, which Profiles also export for readers without colours.
- Button labels are centred.
- Redesigned bundled dashboards: CNC Operator, Trends and Tuning, and the Widget showcase, are laid out on a regular grid with titled groups of equal height, widgets sized to their content and no clipped values. The CNC Tuning panel lists every parameter in per-axis tables with readable names. Settings that hold the earlier layouts receive the new ones once; Profiles whose maps were changed, and dashboards of your own, are left as they are.
- Data Table and Alarm List rows are aligned columns: a status dot (with text only when a reading needs attention), name, value, unit and, for writable rows, the input and Write button. Alarm rows show their state label.
- Borderless widgets shrink to one line of text (24 px); State LED and Encoder Display shrink to one line inside their card.
- Button and Directional Control commands are picked from the Profile's command list, or entered as a custom code.
- The emulator listens on all network interfaces by default, so other machines can connect; `--local` keeps it on loopback. Discovery replies advertise the local address that routes to the requesting machine.

## [0.3.0] - 2026-11-08 - Native Rust interface

- Rebuild the application with egui/eframe and an in-process Tokio backend.
- Port device panes, plots, dashboards, Profiles, map editing, binding review, native windows and Workspaces to Rust.
- Add Cargo-only builds, native release archives, emulator integration and desktop smoke checks.
- Remove the former Tauri/React application (`client/`, `src-tauri/`); its sources are kept at the `tauri-reference` tag. Defer the separate backend review.
- Fix discovered MAC addresses (read after the reserved field) and connect on the ports a Device reports; accept `IP:port` addresses.
- Keep TCP response framing aligned when a request times out mid-frame.
- Decide write outcomes from the acknowledgement status and read the value back, instead of treating the write response as a reading.
- Never drop connection, acknowledgement or error events when the event queue is full.
- Disconnect (and Cancel while connecting) takes effect immediately and discards device requests queued for the old connection.
- Jog controls require Control and keep at most one step in flight, so releasing the button stops queued motion.
- Back up unreadable saved settings instead of silently replacing them with defaults.
- Show device-action confirmations as a modal in every window; open file dialogs without blocking the interface.
- Expanding Map Editor metadata no longer marks the draft as changed.
- Reconnect with exponential backoff and bounded connect time; set `TCP_NODELAY`; verify UDP devices answer before reporting a connection; support IPv6 and host names.
- Correlate responses by their echoed operation code, so a late reply cannot acknowledge a different request; tolerate malformed UDP datagrams and Windows UDP resets.
- Explain when Control is taken by another interface and when a restored connection needs Control again.
- Repaint on device events instead of a 20 Hz timer; cache parsed maps with indexed lookups; stop copying the Profile every frame; virtualise the Activity log; thin plot traces while keeping extremes.
- Keep plot histories only for plotted addresses. Pause freezes one Plot pane while recording continues, and following live fits the Y axis.
- Settings apply immediately, use numeric fields and allow an unlimited request rate. Custom commands accept codes 0–64999.
- Deleting Profiles, Workspaces or dashboards and resetting the layout need a confirming click. Duplicated Profiles get unique names and empty names are flagged.
- Threshold comparators, colour roles, directions and data types are typed. Row conditions use the same constrained editor as widget thresholds.
- Map Editor drafts are no longer stored in layouts or Workspaces. Map errors quote the offending line.
- Mini-plots no longer capture dashboard drags or scrolling.
- Remove unused Tauri-era commands and the `base64` dependency. CI lints all features and runs the emulator integration test on Linux.
- Visual redesign: tonal dark and light themes with a restrained cyan accent; bundled Inter (tabular figures) and JetBrains Mono.
- One-row toolbar with a device chip that shows connection, transport and Control, and opens a connection panel listing discovered devices.
- Messages appear as toasts by severity and are kept in the Activity log.
- Registers, Parameters and System Registers are tables with headers, resizable columns, units, status and in-place editing (double-click or Edit, Enter to write, Esc to discard). Values not yet sent stay outlined until written or discarded.
- Activity log is a filterable table with local times; plots use clock-time axes, read-outs on hover and an empty state.
- Dashboard widgets: cards by depth, fitted read-outs, arc gauge with limits, level bars, lamps, bit grid, inline value writes, dropdowns that show the current option, and a quiet status dot.
- Widget configuration is grouped into labelled sections. Overview, Inspector, Commands, Profiles, Preferences, Workspaces and Guide are redesigned.
- The connection heartbeat shares the request rate limit with every other request.
- Settings are written only after input, window moves or imports, instead of serialised every 5 s while idle. The Map Editor no longer regenerates its map every frame, and imported rows reach the draft immediately.
- Removing a dashboard widget or a plot trace shows a toast with Undo.
- Register and Parameter panes add a DEFAULT view, now the default for new panes: each entry is shown in its declared type (integers in decimal, floats as floats, hex entries in hexadecimal).
- Engineering units: map metadata can declare scale, offset and write limits. Tables (DEFAULT view), the Inspector, plots and widgets show scaled values; writes outside the limits are refused, and confirmations show the device value next to the new one.
- Critical commands (Write Flash, Reset Firmware, or any Profile command marked critical) always ask, with a press-and-hold confirm. Confirmations name the command and device.
- Plots: crosshair read-out of every trace at the pointer, PNG export, and recording every reading to CSV with offline replay.
- Map Editor outlines every field that differs from the saved Profile until it is saved.
- Window titles, the main window's included, name the device and Profile. A daughter window closes when its last pane is closed or moved away.
- Manage Profiles can create empty Profiles, rename any Profile and delete any Profile but the last.
- Activity log: source filter, a Pause that holds the entries shown while new activity is still collected, and a packet inspector that decodes the selected frame.
- Connection panel: recent devices and Connect + Take Control. The device chip warns about unauthenticated connections (UDP, or outside a private network).
- Live tables poll only the rows in view. Ctrl+K opens a command palette; `/` focuses search.
- Status Matrix: bit names from map metadata and 8/16/32-bit layouts. Custom-drawn widgets have accessibility labels.
- Dashboard editing: visible grid with snapping, click and Ctrl/Shift-click selection, arrow-key nudge, Delete, and layout undo/redo.
- Phosphor icon font replaces Unicode symbols.
- Daughter window titles name the device and Profile; windows restored onto a missing monitor move next to the main window.
- Warnings, errors and crash reports are written to a log folder (Preferences > Logging > Open log folder).
- Profiles are stored as separate files; saved settings carry a schema version with migrations.
- Protocol conformance vectors (`tests/protocol-vectors.json`) run against the emulator in CI. PROTOCOL.md lists every status code.
- CI signs Windows builds and signs and notarizes a macOS app bundle when certificates are configured. The AUR recipe targets the native 0.3.0 release.
- The Activity log records successful register and parameter reads and writes, polled reads with polling start and stop, and plot traces starting or stopping recording, each under its own category. Previously only failures and packet dumps appeared.
- The emulator accepts `--host` to serve other machines; discovery reports the address that reaches the client.
- Match the datastream library: accept `READ_REGISTER_OK` for system register reads (the heartbeat failed against real devices), read the discovery MAC at offset 20, take the control state from the requested interface, and name every library status code. The emulator answers as the library does and PROTOCOL.md was rewritten from the library sources.
- Update to egui/eframe 0.36, egui_dock 0.21, egui_plot 0.37, egui-phosphor 0.14, rfd 0.18 and if-addrs 0.15. Rust 1.95 or newer is required.

# Changelog

All notable changes to DSHub.

## [0.2.4] - 2026-07-26

- Added `CHANGELOG.md` to document the application release history.
- Added a digit-editable "thumbwheel" numeric input (`ThumbwheelInput`) — click a digit to highlight it, use Up/Down to step it odometer-style, Shift+Left/Right to move the highlight (growing decimal precision on floats) — and rolled it out to every write field: Parameters Panel, Registers Panel, the Data Edit dialog, the Sys Command panel, and the Data Table widget.
- Added optional scientific notation display to the Value Read, Gauge, Progress Bar, Encoder Display, System Info, Data Table, and Alarm List widgets, with automatic scientific notation for very small float magnitudes regardless of the configured display mode.
- Data Table widget: rewrote to auto-detect per-row writability from the device map (parameters are always writable; registers depend on `accessPermit`), with inline write cells, min/max/step validation, and an optional write-confirmation dialog.
- Fixed float register/parameter values being plotted, aggregated into statistics, and exported to CSV as raw IEEE-754 bit patterns instead of their decoded value (Plot Panel).
- Fixed the widget address autocomplete losing in-progress search text while live device data was updating (Widget Config Dialog).
- Fixed plot polling tasks silently stopping on a device reconnect instead of resuming.
- Added `build.bat` for building and packaging DSHub on Windows.
