# DSHub

DSHub is a native Rust workstation for monitoring and controlling devices over TCP and UDP. The application uses **egui / eframe** for its desktop interface and **Tokio** for device I/O. The native build has no JavaScript, Node.js, Tauri, WebView, or HTTP server dependency.

![DSHub workspace: live registers, encoder plot and device overview](docs/screenshots/workspace.png)

## Screenshots

| | |
|---|---|
| ![CNC operator dashboard with axis positions, driver state and spindle gauge](docs/screenshots/cnc.png) | ![Plot of three encoder traces following live](docs/screenshots/plot.png) |
| CNC operator dashboard | Live plot with crosshair read-out, record and replay |
| ![Registers table with typed values, units and read status](docs/screenshots/registers.png) | ![Map Editor for the register map](docs/screenshots/editor.png) |
| Registers, polled live | Map Editor |
| ![Workspace in the light theme](docs/screenshots/light.png) | |
| Light theme | |

Screenshots were taken against the bundled emulator with simulated CNC motion.

## Run

Install Rust 1.95 or newer, then run from the repository root:

```sh
cargo run --locked
```

For an optimized binary:

```sh
cargo build --locked --release
# Linux / macOS
target/release/dshub
# Windows
# target\release\dshub.exe
```

On Linux the desktop needs OpenGL/EGL, X11 or Wayland, and libxkbcommon. Native file dialogs use the desktop's XDG portal. Debian/Ubuntu build prerequisites:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev libegl1-mesa-dev libgl1-mesa-dev
```

Windows uses the MSVC Rust toolchain and Visual Studio C++ build tools. macOS uses the Xcode command-line tools. No WebKit or WebView2 installation is required.

## Work with a device

The device needs datastream library 0.5.0.0 or later. The default ports are TCP 22009, UDP 22011 (data and discovery) and UDP 22012 (stream).

1. **Scan** for devices, or enter an IP address and select **TCP** or **UDP**. If a device has different ports, type the port after the address (`192.168.1.20:3009`), or change **Default ports** in the Preferences. If a scan finds no device, a firewall on the computer can be the cause. Type the address, or let DSHub query all addresses of your network.
2. **Connect**, then **Take Control** before sending writes or commands. The top bar shows who has Control. **Release control** gives it up; if a different interface has Control, DSHub asks first. DSHub also releases its Control when it disconnects or closes.
3. Select the device's **Profile**. The bundled Default and CNC profiles include maps; CNC also includes command definitions and entry metadata. The Default Profile's **Widget showcase** dashboard shows every widget kind with live library values.
4. Use Registers, Parameters and System Registers to search, read, refresh and inspect values. System registers are read-only. Tables show each entry in its declared type (DEFAULT view) or in decimal, hexadecimal or binary, with engineering units when the map declares scale and offset. A status icon shows beside a value that has a problem; hover it to see the problem. Right-click a row to read it, plot it, or copy its name or value. In a narrow pane, the **More** menu holds the toolbar actions. Read/write entries have a Write column: type a value and press Enter to send it, or Esc to discard it. The field keeps the keyboard after sending (after the confirmation, if it asks), so the next value can be typed and sent straight away. The field stays outlined while its value is unsent, refused or unacknowledged, or when the device reads back something other than what was sent; hover it for the reason. Dashboard write fields work the same way. Double-click a column divider to fit the column to its contents. **Save values…** in the Registers and Parameters panes reads the entries you tick from the device and saves them to a `.dshub-values` file; **Restore values…** matches a file's entries by name, so a later firmware build with moved addresses still restores. The preview flags entries whose address or type changed (unticked until you tick them, and listed again before sending), skips missing and read-only entries and values the device already holds, and shows each write's outcome.
5. Add traces from a data pane to a Plot. Choose its time window from the list or type one in **Custom** (`45 min`, `2 h`, up to 7 days), and how often it reads its traces with **Sampling** (Preferences › Data sets the default **Plot sampling time**, apart from the **Widget sampling time** dashboards use; when the device answers less often than a Plot asks, the Plot shows the rate it gets); DSHub keeps every sample the longest open window shows. Each Plot lists only its own traces; **Add trace…** offers those other Plots use, and × removes a trace from that Plot alone. Tick **Link time** on Plots that should line up: linked Plots, in any window, share one time axis, window, Pause and Follow live, and hovering one shows the crosshair read-out at the same moment in the others. **Stats** adds a table under the chart with each trace's current value, minimum, maximum, mean, peak-to-peak, standard deviation and sample count over the visible time, computed from every recorded sample; the **Σ** beside each trace in the trace row puts that trace in the table or takes it out. The table fills the pane with columns whose width changes only with the pane, not with the values; values show up to the decimals set in Preferences › Data (default 6), fewer, down to 2, when they would not fit. **Cursors** places two cursors, A and B, to drag over a span: the table then covers that span and adds each trace's value at A, at B and their difference. Linked Plots share their cursors. **Avg** beside a trace draws its moving average over a number of samples, starting once the first full window of samples exists, and its statistics leave out the samples before that; **Show raw** adds the raw samples faintly behind it, and the Stats table lists each line drawn. Plots show a legend at the top left and a crosshair read-out of every trace, pause, export PNG or CSV, and record every reading to CSV for later replay.
6. Configure a Dashboard with readouts, gauges, indicators, controls, tables, alarms, containers, mini-plots and plain text labels on a snapping grid. Dashboard edits are a draft: changed widgets are outlined until **Save** (or **Ctrl+S**), and **Revert** discards them. Built-in dashboards are read-only and updated with DSHub; **Duplicate to edit** makes your own copy. **Fit width** stretches a dashboard across its pane. A Dropdown with a bit mask changes only those bits of a bitmask entry and keeps the rest as last read; it waits for the device to read back an earlier write before offering another.
7. Open a **Stream** pane for a device that sends its samples over UDP, such as SCE-CC with 16 channels at 48 kHz. See [Fast data stream](#fast-data-stream).

Press **Ctrl+K** for the command palette, **/** to focus search and **Ctrl +** / **Ctrl −** to scale the interface (also in Preferences). Ctrl+scroll and a touchpad pinch also scale the interface. In a Plot, scroll zooms the time axis and Shift+scroll zooms the value axis. The top bar shows who has Control, and the number of writes that are pending, that have no acknowledgement, or that the device refused. The status bar shows the round-trip time, requests per second, and a warning when polling asks for more than the device answers.

A Profile can name the board types it is written for; DSHub warns when the connected device reports another board. Switching Profile while connected asks first. When a Profile imported from a file has widgets that write or send commands without asking first, DSHub asks whether to make every one of them ask first or to import the Profile as is.

**Network security.** The datastream protocol has no authentication or encryption: any host that can reach a device can read it, write it and take Control. Keep devices on an isolated network or VLAN that only trusted hosts can reach. DSHub marks UDP connections and devices outside a private network as unsecured, and connects to the address a discovery reply came from, flagging replies that claim another. The Activity log can be filtered, paused and decodes the selected packet.

The Main Window owns one device session. Every pane and native daughter window shares that session. A daughter window continues to show live data while the Main Window is hidden. Drag tabs to arrange docked panes. Right-click a tab to focus it, duplicate it or move it to a native window. Window titles name the device and Profile. Closing a daughter window returns its panes to the Main Window, and a daughter window closes itself once its last pane is gone. Closing the Main Window exits the app.

Profiles own maps, metadata, commands and dashboards. **Manage Profiles** creates, duplicates, renames, imports, exports and deletes them. The Map Editor has tabs for Registers, Parameters, System Registers, Commands and Board types. Each row has a details panel, and Alt+Up and Alt+Down move the row that has focus. The Map Editor keeps changes in a draft until **Save Profile** and outlines every field that differs from the saved Profile. Address or type changes put affected bindings into **Needs review**; those bindings stop reading and writing until explicitly rebound. The review indicator includes bindings in hidden dashboards and nested containers. Profile export/import uses version-one `.dshub-profile` files, including compatibility with dashboards from the former desktop interface.

Workspaces retain named pane arrangements and daughter windows per Profile. Each Profile is stored as its own JSON file in the application data folder; preferences, current layouts, Workspaces, window geometry and plot definitions are saved after changes and on normal exit. Connection sockets, device readings, pending operations and plot samples are never restored. Warnings, errors and crash reports go to a log folder (Preferences > Logging > Open log folder).

## Fast data stream

The Stream pane receives the continuous UDP stream of a device, plots it live and shows each loss. It does not need Control, and it is independent of the register connection.

1. Open **Panes** > **Stream**. Enter the address of the device, or leave the field empty to use the address of the session. The default port is 22012.
2. Select **Describe**. DSHub reads the sources, the channels, the units and the sample rate from the device.
3. Select the source and the channels. **PICK** sends one of each N samples, and **MEAN** sends the mean of each N samples.
4. Select **Start**. To change these settings during a stream, select **Apply**. This starts a new stream.

DSHub makes one plot for each type and unit. Integer flags show as lanes at the bottom. **Names** gives names to the bits, and the Profile keeps them. For SCE-CC, import [sce-cc-flags.json](docs/specs/scripts/sce-cc-flags.json) with **Names** > **Import…**.

The lines stop at each loss, and a marker gives the cause and the number of frames. **Pause** stops only the plots. DSHub keeps 30 s of all samples, and the lowest and highest values of the last 10 minutes.

**Record** writes the full stream to the recordings folder:

- **Record raw data** makes a small `.dsraw` file (3.2 MB/s for 16 channels at 48 kHz). **Convert the last recording to CSV** and **Convert a raw file to CSV…** make a CSV from it.
- **Record CSV** writes engineering values directly (8 MB/s for the same stream).

A loss shows as a jump of `index` in the CSV. The stream settings are locked during a recording, and DSHub refuses to close the pane. The recording stops when less than 1 GB is free on the disk.

A device sends its stream to one host at a time. If the pane shows a warning about the receive buffer, follow the remedy in the warning.

## DSHub in a terminal

`dshub-tui` is DSHub in a terminal, for a computer with no desktop or for an SSH session. Each DSHub package installs it together with `dshub`. It uses the same device communication, Profiles and safety rules as DSHub. It needs no OpenGL, X11, Wayland or fonts.

**CAUTION: `E_STOP` and `EMERGENCY STOP` in `dshub-tui` are not a safety device.** They need the network, the computer and the terminal. A connection can be late or can stop.

```sh
dshub-tui 192.168.1.20 --profile "CNC Motor Controller"
```

From the repository, use `cargo run --locked --release -p dshub-tui --` in place of `dshub-tui`. In the macOS app bundle, the program is `DSHub.app/Contents/MacOS/dshub-tui`.

To use it over SSH, start it on the computer that can reach the device. The option `-t` is necessary:

```sh
ssh -t user@computer dshub-tui 192.168.1.20
```

A computer with no desktop does not need the full package. Download `dshub-tui-linux-x86_64.tar.gz` or `dshub-tui-linux-arm64.tar.gz` from the release. Each one has one static program that needs no libraries.

With no address, the program shows the Connect view. Select a device from the network, or press `I` and enter an IP address and a port. `dshub-tui --help` shows all options:

- `--read-only` refuses Control, its release, writes and commands.
- `--ascii` uses only plain characters. This is automatic in a Linux console.
- `--udp` uses UDP and not TCP.

The last lines of the screen show the keys of each view, and `F1` shows all keys. These are the most important ones:

| Key | Function |
|---|---|
| `1` to `8`, `D` | Registers, Parameters, System, Commands, Plot, Dashboard, Stream, Log and Connect |
| `/` | Find an entry |
| `C` | Take or release Control (a dialog asks first) |
| `O` in Connect | Change the default ports |
| `Enter` | Write the selected value, or use the selected button |
| `G` | Add the selected value to the Plot |
| `N` | Next plot or next dashboard |
| `R` | Start or stop a recording of the readings |
| `S`, `F` in the Stream | Start or stop the stream, and record it |
| `P` | Select a Profile |
| `Q` | Quit |

- **Control:** the first line shows who has Control. On UDP, all clients of a device share one Control.
- **One client:** a device serves one TCP client at a time. Close the connection in DSHub before you use `dshub-tui`, or use UDP.
- **Profiles:** `dshub-tui` reads the Profiles of DSHub and `.dshub-profile` files, but it does not change them. To edit maps and dashboards, use DSHub.
- **Critical commands:** type the name of the device, and then press `Enter`.
- **Recordings:** they go to the same folder as the recordings of DSHub.

`dshub-tui` is tested on Linux. On Windows and macOS, only automatic tests have used it.

On a slow link, `dshub-tui` sends large changes in small parts, so that a key has a fast reaction. This operates only when the program runs on Linux or macOS. If you use SSH to a Windows computer over a slow link, a key can have a long delay.

## Without hardware

```sh
python3 emulator/dshub_emulator.py
```

Connect to `127.0.0.1`, select the CNC Profile and Take Control. The emulator implements discovery, TCP/UDP, register and parameter operations, CNC commands and simulated motion. See [emulator/README.md](emulator/README.md) and [PROTOCOL.md](PROTOCOL.md).

The emulator has no sample stream. For the Stream pane, start the test device, and enter the address `127.0.0.1:22012`:

```sh
cargo run --locked --example stream_device -- 22012
```

## Validation

```sh
cargo fmt --all --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
# Start the Python emulator; require free TCP 22009 / UDP 22011:
cargo test --locked --test emulator -- --ignored
cargo test --locked --test conformance -- --ignored
```

An opt-in native smoke fixture renders panes against the emulator with real device control and daughter windows: `bash tests/native-smoke.sh` for all twenty scenes, or name scenes (`bash tests/native-smoke.sh registers editor`). See [the migration notes](docs/egui-migration.md) for details and validation limits.

## Source layout

| Path | Responsibility |
|---|---|
| `src/main.rs` | Native desktop entry point |
| `src/lib.rs` | Library crate shared by the binary, tests and examples; it exports the core modules again |
| `src/ui/` | egui shell, panes, dashboard widgets and review |
| `src/ui/stream_pane.rs` | Stream pane |
| `src/ui/values.rs` | Saving and restoring register and parameter values |
| `crates/core/` | Package `dshub-core`: all parts with no user interface |
| `crates/tui/` | Package `dshub-tui`: DSHub in a terminal |
| `crates/tui/tests/terminal.py` | Runs `dshub-tui` in a terminal on Linux, macOS or Windows |
| `crates/core/src/session.rs` | Session actor, writes, subscriptions and Plot histories |
| `crates/core/src/profile_store.rs`, `recording.rs` | Profile files and recordings of readings |
| `crates/core/src/model.rs` | Maps, Profiles, bindings, typed values and persistent domain models |
| `crates/core/src/profile_compat.rs` | Version-one Profile/dashboard file compatibility |
| `crates/core/src/map_files.rs` | Firmware header and command-map import/export |
| `crates/core/src/backend/` | Existing Rust commands, communicator, discovery, polling and protocol types adapted to run without Tauri |
| `crates/core/src/backend/stream/` | Sample stream: protocol, receiver, sample store and recording |
| `crates/core/src/stream_view.rs` | Rules for a stream view: groups, lanes, ranges and texts |
| `crates/core/src/runtime.rs` | Bounded in-process backend event bridge |
| `crates/core/src/cnc_dashboard.rs` | Bundled CNC operator dashboards |
| `crates/core/src/showcase_dashboard.rs` | Default Profile widget showcase |
| `crates/core/src/dashboard_kit.rs` | Grid layout helpers for bundled and generated dashboards |
| `crates/core/src/diagnostics.rs` | Rolling log file and crash reports |
| `assets/` | Embedded maps, CNC metadata, fonts and application icon |
| `emulator/` | Python CNC device emulator |
| `tests/emulator.rs` | Real TCP/UDP integration test |
| `tests/conformance.rs` | Replays `tests/protocol-vectors.json` against the emulator |
| `tests/stream.rs` | Sample stream against the test device; `tests/stream-vectors.json` has the byte vectors |
| `tests/native-smoke.sh` | Native rendering smoke scenes |
| `examples/stream_device.rs` | Test device for the sample stream |
| `examples/export_profile.rs` | Portable Profile fixture export / re-export |
| `packaging/` | Linux desktop entry and macOS app bundle |
| `aur-bin/` | Arch Linux `dshub-bin` recipe |

The former Tauri/React application was removed; its sources are kept at the `tauri-reference` tag. The backend's behavior is deliberately preserved for a separate backend review after the native application is accepted.

## Distribution

`./build.sh bin` builds the release binaries `dshub` and `dshub-tui`; `./build.sh pkg` also creates a Debian package on Debian-compatible hosts. `./build.sh tui` builds `dshub-tui` for Linux as one static file (5.8 MB on x86_64). It needs the Rust target `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl`. `build.bat bin` builds the two Windows executables. The GitHub workflow builds and checks Linux, Windows and macOS; version tags publish native archives, a macOS app bundle and the Linux Debian package. Each package contains `dshub` and `dshub-tui`. For Linux computers with no desktop, they also publish the static `dshub-tui` for x86_64 and ARM64. Windows binaries are signed and the macOS bundle is signed and notarized when the certificates are configured as repository secrets.

The AUR recipe under `aur-bin/` is published as [`dshub-bin`](https://aur.archlinux.org/packages/dshub-bin). For a new release, bump `pkgver`, run `updpkgsums` once the GitHub release exists, regenerate `.SRCINFO` with `makepkg --printsrcinfo`, and push both files to the AUR repository.

MIT license. See [LICENSE](LICENSE).
