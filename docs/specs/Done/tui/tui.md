# Spec: DSHub in the terminal (`dshub-tui`)

**Status:** closed 2026-12-30, with open items (section 10.11). Decisions D1–D8 are made (2026-12-26). P0–P9 are done. Base: master `ff0194b`.

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

DSHub needs a graphical desktop with OpenGL. Thus it is not practical on a small computer near the device, or in an SSH session.

**Goal:** a second application, `dshub-tui`, that runs in a terminal. An engineer can use it in place of DSHub to monitor and control a device. It uses few resources and works well over SSH. It uses the same backend, Profiles and safety rules as DSHub.

### 1.1 Facts from the code

| Part | Dependency on egui | Result |
|---|---|---|
| `src/backend/`, `src/runtime.rs` | none | The TUI can use it as it is. |
| `src/model.rs` | the conversion of the text enums to `WidgetText`, and the arrow icons | Small change. |
| `src/ui/session.rs` (connection, Control, writes, subscriptions, histories) | none directly; it owns `stream_pane::Live`, which uses egui | Move the stream out, then the session is free of egui. |
| `src/ui/profile_store.rs`, `src/ui/recording.rs`, `src/diagnostics.rs` | only `eframe::storage_dir` | One small function replaces it. |
| Panes, widgets, Plot, theme (`src/ui/`) | full | The TUI needs its own views. |

More facts that control the design:

- **All dependencies are in one Cargo package.** A TUI in this package also compiles egui and eframe.
- **A TCP device serves one client at a time** (`PROTOCOL.md`). DSHub and the TUI cannot use the same device over TCP at the same time.
- **DSHub writes the Profile files** and removes the files of deleted Profiles. It does not look for changes from other programs.
- **`diagnostics::init` writes the log to stderr.** In a TUI, this text destroys the screen.
- **A critical command needs a press-and-hold.** Most terminals do not report the release of a key, so a TUI cannot do this.

### 1.2 Measurements (2026-12-26, i5-7300U)

I made a small prototype with a copy of the real DSHub backend and Ratatui 0.30. It polled 30 registers from the emulator at 5 Hz each. It drew a table and a plot in a terminal of 120 × 40.

| Item | DSHub 0.4.0 | TUI prototype |
|---|---|---|
| Program size | 24.0 MB | 1.5 MB |
| Packages in the build | 302 | 106 |
| Memory (RSS) | 137 MB with a hidden Stream pane (P7 of the Stream spec) | 4.7 MB with no stream |
| Processor, connected, no polling | 0.016 % (not connected) | 0.0 % |
| Processor, 150 readings/s, 10 frames/s | not measured | 4.0 % of one core |
| Terminal output, 10 frames/s | – | 24 KB/s |
| Terminal output, 4 frames/s | – | 11 KB/s |

The memory values are not from the same conditions. P0 measures both applications with the same task. The final TUI will be larger than the prototype.

**Conclusion:** the goal is possible. The output is small enough for a slow SSH connection.

## 2. The best tools

| Tool | Language, licence | For | Against |
|---|---|---|---|
| **Ratatui 0.30 with crossterm 0.29** (recommended) | Rust, MIT | It uses the DSHub backend directly. Tables, charts with braille dots and gauges are included. It sends only the changed cells. `TestBackend` permits screen tests with no terminal. Active development. | We write the text input, the focus and the dialogs, or use small crates. |
| Cursive 0.21 | Rust, MIT | It has dialogs, focus and text input. | No charts. The last stable release is from August 2024. |
| Textual 8 | Python, MIT | Very good widgets and styles. | It needs Python on each computer. The protocol, Control and loss rules must be written a second time. |
| Bubble Tea | Go, MIT | A good and popular framework. | The same second implementation of the backend. |
| FTXUI, notcurses | C++, C | Fast graphics. | A second language in the build, and an interface to the Rust backend. |

A second implementation of the backend is a safety risk: two programs can then have different rules for writes and Control. Thus Rust is the correct language here, and Ratatui is the best tool in Rust.

Other tools:

- **Text input:** `tui-input` 0.15 (MIT), or a small field of our own. P0 decides.
- **Screen tests:** `insta` 1.49 (Apache-2.0), only for the tests. It compares a screen with a saved text file.
- **Terminal tests:** a pseudo-terminal with Python, and `tmux`. Both are on this computer.
- **Not necessary:** a new asynchronous framework, a mouse library or a plot library.

## 3. Requirements

### 3.1 Safety

| ID | Requirement |
|---|---|
| R1 | The TUI uses the same session code as DSHub: writes need Control, system registers are read-only, and a queued write is not a confirmed write. |
| R2 | No single key writes a value or sends a command. Each needs a dialog or a selected button, and then Enter. |
| R3 | Each write shows its result as a glyph and a text: Sending, Confirmed, Refused or Unknown. |
| R4 | A critical command needs the typed name of the device (D6). |
| R5 | Pasted text goes only into a text field. It never operates a key command (bracketed paste). |
| R6 | Text from the device or from a file cannot send control sequences to the terminal. |
| R7 | If the connection is lost, the values show as old, and writes are blocked. |
| R8 | A binding that does not agree with the map stops its polling and blocks its writes, as in DSHub. The TUI shows "Needs review". |
| R9 | If the SSH connection ends, the TUI stops the stream, disconnects, completes the recording files and ends. In `tmux` it continues. |
| R10 | The terminal is normal again after an exit, an error or a panic. |

**CAUTION:** `E_STOP` in the TUI, as in DSHub, is not a safety device. An SSH connection can be late or can stop.

### 3.2 Use

| ID | Requirement |
|---|---|
| R11 | All functions work with the keyboard. The last line shows the keys of the present view, and F1 shows all keys. The mouse is optional. |
| R12 | It works in a terminal of 80 × 24. In a smaller one, it shows a message and continues the session. |
| R13 | It uses the 16 colours of the terminal, so it follows a dark or a light theme. It obeys `NO_COLOR`. A status never uses only colour. |
| R14 | Plots use braille dots. A setting selects ASCII for a terminal or a font without them. |
| R15 | `dshub-tui [ADDRESS] [--udp] [--profile NAME] [--fps N] [--read-only]` starts it. `--read-only` refuses Control, writes and commands. `--ascii` uses only plain characters. |
| R16 | It also starts with no address, and shows the Connect view. |

### 3.3 Resources (release build)

| ID | Requirement |
|---|---|
| R17 | The program size has no limit; each build measures and shows it (decision of the user, 2026-12-29; before: at most 6 MB). Memory at most 20 MB with 30 registers at 5 Hz and four plots of 10 min. |
| R18 | Processor time 0 % when connected with no polling (below 0.1 %). At most 5 % of one core with the task of section 1.2. |
| R19 | At most 10 frames/s, and no frame if nothing changed. At most 30 KB/s of terminal output with the task of section 1.2. |
| R20 | It needs no OpenGL, X11, Wayland or font files. The Linux program has no library dependencies (static, musl). |
| R21 | The drawing never waits for the network or the disk. A slow terminal does not delay the polling, the lease of a stream or a recording. |

## 4. Decisions

The user accepted the recommended option (a) for all of D1–D8 on 2026-12-26. The other options stay here as a record.

| ID | Subject | Options |
|---|---|---|
| D1 | **Tool** | (a) **Ratatui with crossterm** (recommended, section 2). (b) Cursive. (c) Textual or Bubble Tea, with a second backend. |
| D2 | **Structure of the code** | (a) **A Cargo workspace with three packages: `dshub-core` (backend, model, session, Profiles, recordings; no egui), `dshub` (the present application) and `dshub-tui`** (recommended: the compiler makes sure that the core has no egui, and the TUI builds fast). (b) One package with the features `gui` and `tui` (fewer moved files, but each check must run for each feature). (c) A separate repository with a copy of the backend (the copies become different). |
| D3 | **Functions of the first version** | (a) **Connect, Registers, Parameters, System Registers, Inspector, writes, Commands, Plot, recording and Log. Then Dashboards as cards, and the Stream as the last step** (recommended). (b) The same without Dashboards and Stream. (c) All functions of DSHub, also the Map Editor and the dashboard editor (very large, and a terminal is not good for a canvas). |
| D4 | **Access over SSH** | (a) **Start `dshub-tui` on the computer near the device, in a normal SSH session. `tmux` keeps it in operation** (recommended: SSH gives the user check and the encryption, and the fast stream stays on that computer). (b) A server for SSH inside DSHub (a new security surface). (c) A background service with many clients (a large project, but DSHub and the TUI could then share one device). |
| D5 | **Profiles and settings** | (a) **The TUI reads the Profiles of DSHub and imports `.dshub-profile` files, but it does not change a Profile. Its own settings are in its own file** (recommended: two programs cannot overwrite each other). (b) The TUI also changes Profiles, with a lock file. |
| D6 | **Critical commands** | (a) **Type the name of the device, then Enter** (recommended: safe in each terminal). (b) Press Enter two times in 3 s (faster, but a held key can do it). (c) Do not permit critical commands in the TUI. |
| D7 | **Delivery** | (a) **A separate program `dshub-tui` in each GitHub release: static for Linux x86_64 and ARM64, and also Windows and macOS. The AUR gets a second package later, on your word** (recommended). (b) One program, `dshub --tui` (one file, but 24 MB, and it needs the build for the desktop). |
| D8 | **Commands with no screen** (for scripts, for example `dshub-tui read SPINDLE_RPM`) | (a) **Not in this spec. The core makes a later spec for this easy** (recommended). (b) Add `scan`, `read`, `write` and `record` now. |

## 5. Design

### 5.1 Structure (D2 (a))

```
dshub-core   backend/  runtime  model  session  profile_store  recording  diagnostics
   ^    ^
   |    +---- dshub       egui panes, windows, Plot, Map Editor
   +--------- dshub-tui   app (state, keys)  views/  widgets/  terminal (start, end, signals)
```

- **First move, then add.** The move to `dshub-core` is its own target, and DSHub must work exactly as before after it.
- `dshub` exports the core modules again under the present names, so most of its code does not change.
- Rust does not permit `dshub` to give the core enums their conversion to `WidgetText`. These places call `as_str()`.
- `session.rs` no longer owns the stream view. The `dshub` application owns it next to the session.
- The rules to show a value, a status or a write result are in the core. Both applications then show the same text.

### 5.2 One loop

```
keys, resize ---+
backend events -+--> state --> draw, at most 10 frames/s, only if something changed --> terminal
signals --------+
```

- The network runs on Tokio, as in DSHub. A separate thread reads the keys.
- The writer to the terminal can block on a slow SSH connection. Then the loop skips frames. The backend has its own tasks and continues.
- The log goes only to the log file and to the Log view.

### 5.3 Keys

The letter of a key can be small or capital. The labels show capital letters. (Comment of the user, 2026-12-27. The mocks in section 6 show the old labels.)

| Key | Function | Key | Function |
|---|---|---|---|
| `1`–`8` | Select a view | `/` | Find |
| Arrows, PgUp, PgDn | Select a row | `Enter` | Write or use |
| `Tab` | Next area | `Esc` | Cancel or go back |
| `C` | Take Control (asks first) | `D` | Connect view |
| `A` | Automatic read on or off | `R` | Recording on or off |
| `G` | Add to the Plot (P5) | `F` | Display format |
| `Space` | Read the selected value one time | `P` | Select a Profile |
| `N` | Next plot or next dashboard | Arrows in the Dashboard | Select a control |
| `F1` or `?` | Help | `Q`, `Ctrl+C` | Quit (asks if a recording runs) |
| `S` in the Stream | Start (a dialog opens first) or stop | `X` in the Stream | Show or hide channels |
| `F` in the Stream | Record the stream to a file | `+` `-` `←` `→` `End` | Time window, move in time, newest data |

### 5.4 Not in this spec

- The Map Editor, the dashboard editor, layouts, Workspaces and daughter windows.
- Saved values (`.dshub-values`): a later step, because a restore needs its own review view.
- A shared session between DSHub and the TUI.

## 6. Mocks

The program in `mocks/` drew these screens with Ratatui, so the tool can really draw them. The values are examples. [mocks.html](mocks/mocks.html) shows them in colour.

### M1 Registers, Inspector and the results of writes

```text
 DSHub ● Connected  CNC-01  10.0.0.21:2009 TCP  ◆ Control: this session   CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Registers  15 of 15  ⟳ 500 ms ──────────────────────────────────────╮╭ Inspector ────────────────╮
│Addr Name                               Value Unit      Last write   ││SPINDLE_SPEED_SETPOINT     │
│   0 CONTROLLER_STATE                2  READY        R               ││Address  13                │
│   1 MOTOR_X_ENCODER                   12 480 counts R               ││Type     uint32_t          │
│   2 MOTOR_Y_ENCODER                   -3 215 counts R               ││Raw      0x00001770        │
│   3 MOTOR_Z_ENCODER                      800 counts R               ││Limits   0 … 24 000 RPM    │
│   4 SPINDLE_RPM                        5 998 RPM    R               ││Read     0.3 s ago         │
│   5 SPINDLE_LOAD                          41 %      R               ││                           │
│   6 MOTOR_X_ENABLED                        1        R               ││Spindle speed setpoint.    │
│   7 MOTOR_Y_ENABLED                        1        R               ││                           │
│   8 MOTOR_Z_ENABLED                        1        R               ││Last 60 s                  │
│   9 SPINDLE_ENABLED                        1        R               ││▁▁▁▁▁▁▁▂▃▅▇██████████████  │
│  10 MOTOR_X_SETPOINT                  12 500 counts RW ✖ Refused    ││min 0       max 6 000      │
│  11 MOTOR_Y_SETPOINT                  -3 200 counts RW              ││                           │
│  12 MOTOR_Z_SETPOINT                     800 counts RW ? Unknown    ││                           │
│  13 SPINDLE_SPEED_SETPOINT             6 000 RPM    RW ✔ Confirmed  ││                           │
│  14 JOG_DISTANCE                         100 counts RW … Sending    ││                           │
│                                                                     ││                           │
│                                                                     ││                           │
╰─────────────────────────────────────────────────────────────────────╯╰───────────────────────────╯
 ✔ SPINDLE_SPEED_SETPOINT = 6 000 RPM: the device confirmed the write
 ↑↓ Select  Enter Write  / Find  r Read  a Auto-read  p Plot  f Format  F1 Help  q Quit
```

### M2 Write a value

```text
 DSHub ● Connected  CNC-01  10.0.0.21:2009 TCP  ◆ Control: this session   CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Registers  15 of 15  ⟳ 500 ms ──────────────────────────────────────╮╭ Inspector ────────────────╮
│Addr Name                               Value Unit      Last write   ││SPINDLE_SPEED_SETPOINT     │
│   0 CONTROLLER_STATE                2  READY        R               ││Address  13                │
│   1 MOTOR_X_ENCODER                   12 480 counts R               ││Type     uint32_t          │
│   2 MOTOR_Y_ENCODER                   -3 215 counts R               ││Raw      0x00001770        │
│   3 MOTOR_Z_ENCODE╔ Write SPINDLE_SPEED_SETPOINT ════════════════════════════╗ 0 … 24 000 RPM    │
│   4 SPINDLE_RPM   ║ Device value  6 000 RPM   (read 0.2 s ago)               ║ 0.3 s ago         │
│   5 SPINDLE_LOAD  ║ Limits        0 … 24 000 RPM                             ║                   │
│   6 MOTOR_X_ENABLE║                                                          ║speed setpoint.    │
│   7 MOTOR_Y_ENABLE║ New value      7500▏         RPM                         ║                   │
│   8 MOTOR_Z_ENABLE║ Raw           0x00001D4C                                 ║s                  │
│   9 SPINDLE_ENABLE║                                                          ║▃▅▇██████████████  │
│  10 MOTOR_X_SETPOI║ Enter sends the value to CNC-01. Esc cancels.            ║    max 6 000      │
│  11 MOTOR_Y_SETPOI║                                                          ║                   │
│  12 MOTOR_Z_SETPOI╚══════════════════════════════════════════════════════════╝                   │
│  13 SPINDLE_SPEED_SETPOINT             6 000 RPM    RW              ││                           │
│  14 JOG_DISTANCE                         100 counts RW              ││                           │
│                                                                     ││                           │
│                                                                     ││                           │
╰─────────────────────────────────────────────────────────────────────╯╰───────────────────────────╯

 Enter Send  Esc Cancel  Tab Next field
```

### M3 Plot with a recording

```text
 DSHub ● Connected  CNC-01  10.0.0.21:2009 TCP  ◇ Monitoring only   CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Plot 1  60 s  live  Y auto ──────────────────────────────────────────────────────────────────────╮
│6 500│                                                                                            │
│     │                           ⢸⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⢀⡀⣀⡠⠤⠤⠖⠔⠒⠒⠚⠚⠛⠙⠋⠛⠙⠉⠋⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉│
│     │                           ⢸          ⢀⣠⠤⠊⠋⠉                                                │
│     │                           ⢸        ⣀⠖⠋                                                     │
│4 750│                           ⢸      ⢠⠞⠁                                                       │
│     │                           ⢸     ⡔⠃                ⣀   ⢀⡀            ⣀⡀   ⣀   ⢀⡀   ⣀   ⢀⡀   │
│     │                           ⢸   ⢀⠜⠁   ⡠⢄  ⡰⠒⢦⡀⣠⠏⠙⢄⢀⠜⠉⠳⣄⣰⠋⠈⢦⡀      ⠈⠣⣀⡴⠁⠙⢆⣠⠊⠈⠳⣄⡴⠃⠈⢦⣠⠞⠁⠳⣄⡰⠃⠈⢦⣠⠖│
│3 000│                           ⢸   ⡜⢀⠤⢄⢀⡴⠁⠈⠓⠚⠁  ⠉⠁   ⠉                                          │
│     │                           ⢸  ⡜⢠⠋  ⠉                                                        │
│     │                           ⢸⡔⠙⠒⠋                                                            │
│1 250│⠞⠉⢣⡀⡰⠋⠙⣄⢀⠜⠉⢳⡀⣠⠋⠙⢆⣀⡴⠉⠳⣀⣠⠊⠙⢦⣀⡴⠁⠇                                                              │
│     │   ⠉    ⠁   ⠈⠁   ⠉   ⠈⠁   ⠉⢸⡜                                                               │
│     │⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣠⠃                                                               │
│-500 │                                                                                            │
│     └────────────────────────────────────────────────────────────────────────────────────────────│
│ -60 s                         -45 s             -30 s             -15 s                       now│
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Traces ──────────────────────────────────────────────────────────────────────────────────────────╮
│    Trace                    Now        Min        Max        Mean       Unit                     │
│━━  SPINDLE_RPM              5 998      0          6 043      3 912.4    RPM                      │
│━━  SPINDLE_SPEED_SETPOINT   6 000      0          6 000      4 200.0    RPM                      │
│━━  SPINDLE_LOAD ×100        41         9          44         27.8       %  gap 5.0 s             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
 ● Recording  recording-20261226-191500.csv  1 204 samples
 Space Pause  +- Zoom time  ←→ Move  c Cursors  y Y range  e Edit traces  R Record  F1 Help
```

### M4 Connect

```text
 DSHub ○ Not connected     CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Devices on the network ──────────────────────────────────────────────────────────────────────────╮
│   Name               Address           Board          Firmware     Ports                         │
│▸  CNC-01             10.0.0.21         CNC            2.0          TCP 2009  UDP 2011            │
│   SCE-CC             10.0.0.34         Custom 2       4.1          TCP 2009  UDP 2011            │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Recent ──────────────────────────────────────────────────────────────────────────────────────────╮
│   Name               Address           Transport      Last used    Profile                       │
│   CNC-01             10.0.0.21         TCP            today 14:02  CNC Motor Controller          │
│   bench board        192.168.1.50      UDP            22 Dec       Default                       │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
 Scan complete: 2 devices
 ↑↓ Select  Enter Connect  t TCP/UDP  s Scan again  i Type an address  P Profile  q Quit
```

### M5 Critical command

```text
 DSHub ● Connected  CNC-01  10.0.0.21:2009 TCP  ◆ Control: this session   CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Commands  12 of 34  Find:  ──────────────────────────────────────────────────────────────────────╮
│  Code Command                    Description                                       Last result   │
│     0 ENABLE_ALL_MOTORS          Enable all motor axes                                           │
│     1 DISABLE_ALL_MOTORS         Disable all motor axes                                          │
│     8 ENABLE_SPIN╔ Critical command ══════════════════════════════════════════╗    ✔ Confirmed   │
│     9 DISABLE_SPI║ Send RESET_FIRMWARE (65002) to CNC-01?                     ║                  │
│    10 HOME_ALL   ║ The device restarts, and this connection ends.             ║    ✔ Confirmed   │
│    14 E_STOP     ║                                                            ║                  │
│    15 RESET_E_STO║ Type the name of the device:  CNC▏                         ║                  │
│    16 CLEAR_ERROR║                                                            ║                  │
│    20 JOG_X_POSIT║ Enter works only when the name is correct.                 ║                  │
│ 65000 READ_FLASH ║                                                            ║                  │
│ 65001 WRITE_FLASH╚════════════════════════════════════════════════════════════╝                  │
│ 65002 RESET_FIRMWARE             Restart the device                                              │
│                                                                                                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

 Enter Send  Esc Cancel
```

### M6 Dashboard

```text
 DSHub ● Connected  CNC-01  10.0.0.21:2009 TCP  ◆ Control: this session   CNC Motor Controller
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
╭ Axes   CNC Control 1/3 ────────────────────────╮╭ Spindle ───────────────────────────────────────╮
│ X      12 480 counts   ● Enabled               ││ Speed        5 998 / 24 000 RPM                │
│    target    12 500                            ││  25% ██████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
│                                                ││ Load            41 %   ● Normal                │
│ Y      -3 215 counts   ● Enabled               ││  41% ████████████████░░░░░░░░░░░░░░░░░░░░░░░░░ │
│    target    -3 200                            ││                                                │
│                                                ││                                                │
│ Z         800 counts   ● Enabled               │╰────────────────────────────────────────────────╯
│    target       800                            │╭ Actions ───────────────────────────────────────╮
│                                                ││ [ Enable all ] [ Disable all ] [ Home all ]    │
│                                                ││                                                │
╰────────────────────────────────────────────────╯│ Jog  [ X- ][ X+ ]  [ Y- ][ Y+ ]  [ Z- ][ Z+ ]  │
╭ Spindle speed  20 s ───────────────────────────╮│ Step ‹ 100 counts ›                            │
│6 500│                              ⢀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀││                                                │
│     │                ⣀⣀⠤⠤⠔⠒⠒⠒⠋⠉⠉⠉⠉⠉⠉           ││ [ E-STOP ]                                     │
│     │           ⣀⠤⠖⠊⠉⠁                         ││                                                │
│     │        ⣠⠖⠋                               │╰────────────────────────────────────────────────╯
│     │     ⢀⡴⠊                                  │╭ Alarms ────────────────────────────────────────╮
│     │   ⢀⡴⠋                                    ││ ● No active alarms                             │
│     │  ⢠⠊                                      ││                                                │
│     │ ⡴⠁                                       ││                                                │
│0    │⡔⠁                                        ││                                                │
╰────────────────────────────────────────────────╯╰────────────────────────────────────────────────╯
 The layout of the canvas is not used here. Edit dashboards in the DSHub desktop application.
 Tab Next control  Enter Use  [ ] Dashboard  F1 Help
```

### M7 Stream

```text
 DSHub ● Connected  SCE-CC  10.0.0.34:2009 TCP  ◇ Monitoring only   SCE-CC
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log
 ● Streaming  ADC 16 ch 48 kHz  lease 2.0 s  2 182 pkt/s  lost 0  skipped 120  window 100 ms
╭ I32 · V   ADC0 ADC1 … ADC7   ╎ 62 ms: the device skipped 120 frames ─────────────────────────────╮
│ 6 V│   ⣀⣀⣀⣀              ⢀⣀⣠⣀⡀              ⢀⣀⣄⣀⡀              ⣀⣀⣀⣀               ⣀⣀⣀⣀           │
│    │⣠⠴⠛⠉⠛⠛⠉⠛⢦⣄        ⢀⣠⠞⠋⠉⠛⠈⠙⠻⢦⡀        ⢀⣤⠞⠋⠁⠛⠈⠙⠳⣄⡀        ⢀ ⠘⠉⠁⠛⠉⠙⠶⣄         ⣠⡶⠋⠉⠛⠈⠉⠻⢦⣄        │
│    │⠉⠟⠁    ⠈⢻⠙⠳⣤⣀  ⢀⣠⡴⠛⠁⠋     ⠙⢷⠙⠷⣄⡀  ⢀⣠⡶⠋⡾⠋     ⠙⠈⠙⢦⣄⡀  ⣀⣠⠾⠋      ⠈⠻⠈⠻⢦⣀   ⣀⣴⠞⠁⠟⠁    ⠈⠻⠉⠳⣤⣀   ⣠⡴│
│    │⠉        ⠙⢷⣄⠉⠛⠛⠋⠁⣴⡞⠁        ⠹⣧⡀⠉⠛⠛⠉⠁⣴⠟        ⠈⠻⣦⠈⠙⠛⠛⠉⠁⣾⠋        ⠈⢿⣄⠉⠛⠛⠛⠉⣠⡾⠃        ⠙⢷⣄⠉⠛⠛⠋⠁⣠│
│    │          ⠈⠻⣷⣤⣤⣴⡿⠋           ⠈⠻⣶⣤⣤⣴⠟⠁           ⠙⠿⣦⣤⣤⣾⠟⠁           ⠙⢷⣤⣤⣤⡾⠏           ⠈⠻⣷⣤⣤⣴⠾⠋│
│-6 V│             ⠉⠉⠁               ⠈⠉⠉⠁               ⠈⠉⠉                ⠉⠉⠉                ⠉⠉⠁  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ F32 · V   VIN VOUT VOUT_REF ─────────────────────────────────────────────────────────────────────╮
│28 V│                                                                                             │
│    │⠛⠉⠉⠉⠛⠓⠒⠖⠒⠛⠋⠉⠉⠙⠓⠒⠖⠒⠚⠋⠉⠉⠙⠓⠒⠲⠒⠚⠋⠉⠉⠙⠛⠒⠲⠖⠒⠛⠉⠉⠉⠛⠒⠒⠖⠒⠛⠋⠉⠉⠛⠓⠒⠖⠒⠛⠋ ⠈⠙⠓⠒⠶⠒⠚⠛⠉⠉⠙⠛⠒⠲⠒⠚⠛⠉⠉⠉⠛⠒⠲⠒⠒⠛⠉⠉⠉⠛⠒⠒⠶⠒⠛│
│    │                                                                                             │
│    │                                                                                             │
│    │⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⢤⣤⣤⣄⣀⣀⣀⣀⣀⣀⣀⣤⣤⡤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⢤⣤⣤⣄⣀⣀⣀⣀⣀⣀⣀⣤⣤ ⠠⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⠤⢤⣤⣤⣄⣀⣀⣀⣀⣀⣀⣀⣤⣤⡤⠤⠤⠤⠤⠤⠤│
│ 8 V│                                                                                             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ F32   P I FF DUTY ───────────────────────────────────────────────────────────────────────────────╮
│0.70│                                                                                             │
│    │       ⢀                            ⡀                            ⡀                           │
│    │⣤⣴⣶⣾⡿⠿⠿⠿⠿⠿⠿⣷⣶⣦⣤⣀⣀          ⢀⣀⣤⣴⣶⣾⡿⠿⠿⠿⠿⠿⠿⣷⣶⣦⣤⣀⣀            ⢠⣴⣶⣾⠿⠿⠿⠿⠿⠿⠿⣷⣶⣦⣤⣀⡀          ⢀⣀⣤⣤⣶⣾⡿⠿│
│    │⠉⠉⠁          ⠉⠙⠛⠿⠿⣿⣶⣶⣶⣶⣶⣶⣾⠿⠿⠛⠋⠉⠁          ⠉⠙⠛⠿⠿⣿⣶⣶⣶⣶⣶⣶⣾⠿⠟ ⠈⠉⠁          ⠉⠉⠛⠻⠿⣷⣶⣶⣶⣶⣶⣶⣶⠿⠿⠛⠋⠉    │
│    │                     ⠈⠁                            ⠁                           ⠈⠈            │
│0.30│                                                                                             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Flags ───────────────────────────────────────────────────────────────────────────────────────────╮
│ Regulation     ▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀╎▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁▀▀▁▁  │
│ Loop on        ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀╎▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀  │
│ Duty at max    ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▀▀▀▀▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╎▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
 ● Recording  stream-20261226-191500.dsraw  1.9 GB  free 44 GB  lost 0 packets
 s Start/Stop  d Describe  Space Pause  +- Time  x Channels  R Record raw  F1 Help
```

### M8 Smallest terminal (80 x 24), connection lost

```text
 DSHub ↻ Reconnecting  CNC-01 10.0.0.21 TCP  ◇ Control lost
  1 Reg  2 Par  3 Sys  4 Cmd  5 Plot  6 Dash  7 Strm  8 Log
╭ Registers  15 of 15  ⟳ 500 ms ───────────────────────────────────────────────╮
│Addr Name                                        Value Unit      Last write   │
│   0 CONTROLLER_STATE                         2  READY        R               │
│   1 MOTOR_X_ENCODER                            12 480 counts R               │
│   2 MOTOR_Y_ENCODER                            -3 215 counts R               │
│   3 MOTOR_Z_ENCODER                               800 counts R               │
│   4 SPINDLE_RPM                                 5 998 RPM    R               │
│   5 SPINDLE_LOAD                                   41 %      R               │
│   6 MOTOR_X_ENABLED                                 1        R               │
│   7 MOTOR_Y_ENABLED                                 1        R               │
│   8 MOTOR_Z_ENABLED                                 1        R               │
│   9 SPINDLE_ENABLED                                 1        R               │
│  10 MOTOR_X_SETPOINT                           12 500 counts RW ? Unknown    │
│  11 MOTOR_Y_SETPOINT                           -3 200 counts RW              │
│  12 MOTOR_Z_SETPOINT                              800 counts RW              │
│  13 SPINDLE_SPEED_SETPOINT                      6 000 RPM    RW              │
│  14 JOG_DISTANCE                                  100 counts RW              │
│                                                                              │
│                                                                              │
╰──────────────────────────────────────────────────────────────────────────────╯
 ! No reply from the device for 6 s. The values are old. Writes are blocked.
 ↑↓ Select  Enter Write  i Inspector  / Find  F1 Help  q Quit
```

Notes on the mocks:

- **M1:** the Inspector closes with `i`. "Last write" keeps the result of each write until the next one.
- **M3:** a line stops at a gap. The table shows the values, because a braille plot has a low resolution (2 × 4 dots for each character).
- **M6:** the widgets are in groups and in the sequence of the dashboard, not at their canvas positions. A widget that a terminal cannot show gives its name and its value.
- **M7:** each column shows the lowest and the highest sample, as in DSHub. Only the picture goes over SSH, not the 25 Mbit/s stream.
- **M8:** with fewer than 100 columns, the Inspector is hidden and the names of the views are short.

## 7. Tests

| ID | Test | Passes if |
|---|---|---|
| T1 | The move to `dshub-core`: all present tests, the emulator and conformance tests, and all smoke scenes, before and after. | The same results, and the screenshots look the same. `cargo tree -p dshub-core` has no egui, eframe or rfd. |
| T2 | Screen tests of each view at 80 × 24, 100 × 30 and 200 × 60, and one below the smallest size. | The screens agree with the approved text files. No panic at any size from 1 × 1. |
| T3 | Safety with the emulator: write without Control, refused write, no reply, critical command, `--read-only`, lost connection, changed map. | R1–R4, R7 and R8. No packet goes out for a refused action. |
| T4 | Paste of text with `q`, Enter and digits in each view. Device names, units and log lines with control sequences. | R5 and R6: nothing is written, and no control sequence reaches the terminal. |
| T5 | End of the program: `q`, Ctrl+C, panic, SIGTERM, and the end of the SSH connection, each during a recording. | R9 and R10. The file is complete, and the device accepts the next client. |
| T6 | Resources with the same task for DSHub and the TUI. | R17–R19. The spec has both results. |
| T7 | SSH to this computer, with a delay of 200 ms and a rate limit of 128 kbit/s. | The keys react within one delay plus 100 ms at 4 frames/s. No old frames wait in a queue. |
| T8 | A terminal that does not read for 60 s, during a recording and a stream. | R21: no missing sample from this cause, and the lease continues. |
| T9 | Stream, release build: 16 channels at 48 kHz for 10 min with a recording, from `examples/stream_device.rs`. | No lost packet, level memory, and at most 60 % of one core. |
| T10 | Terminals: Alacritty, `tmux`, the Linux console, Windows Terminal and macOS Terminal. | Readable, with correct lines and colours. The user checks Windows and macOS by hand, or they stay open items. |
| T11 | The static program on a Linux with no graphics, and on ARM64. | It starts and connects. ARM64 needs a device of the user, or it stays an open item. |

The tests T3, T5, T6 and T7 need the rig (emulator). T2 and T4 need nothing. Do not use a physical device without the permission of the user.

## 8. Targets

- [x] **P0 – Confirm.** (2026-12-26: possible, with the changes in section 10.1.) Repeat section 1.2 with DSHub and the prototype under the same conditions. Build the prototype static (musl) for x86_64 and ARM64. Check T7 with the prototype. *Accept:* the results are in section 10, and R17–R20 are possible.
- [x] **P1 – Decisions** D1–D8. (2026-12-26: option (a) for all. The mocks are the base for the views. The user gives comments on the real views after P4.)
- [x] **P2 – `dshub-core`.** (2026-12-27: T1 passes, section 10.2.) Move the code, with no change of function. *Accept:* T1. This can be a commit and a merge of its own, because it changes many files.
- [x] **P3 – Frame of the TUI:** (2026-12-27: section 10.3.) start and end, loop, keys, Connect, status line, Log. *Accept:* T5, and T2 for these views.
- [x] **P4 – Data and writes:** (2026-12-27: section 10.3. The recording key came here from P5, because T5 needs a recording.) Registers, Parameters, System Registers, Inspector, Control, writes and Commands. *Accept:* T3, T4. Then show it to the user before P5.
- [x] **P5 – Plot and recording.** (2026-12-28: section 10.4. In T7, 2 of 689 keys are above the limit. The stream part of T8 waits for P7.) *Accept:* T2, T6, T7, T8.
- [x] **P6 – Dashboards as cards.** (2026-12-29: section 10.5.) *Accept:* T2 and T3 with the CNC dashboards.
- [x] **P7 – Stream.** (2026-12-29: section 10.6. A stream from a real SCE-CC is an open item.) *Accept:* T8, T9.
- [x] **P8 – Delivery and checks:** GitHub workflow, T10, T11. (2026-12-30: closed with open items, section 10.7. The tests on Windows, macOS and ARM64 hardware are blocked.)
- [x] **P9 – Records:** (2026-12-30: section 10.8.) README, `CONTEXT.md`, `CLAUDE.md` commands, `REGRESSION.md`, changelog, tracker.

The TUI is useful after P4. Each later target adds one function, so a release between two targets is possible.

## 9. Files

- **New:** `crates/core/`, `crates/tui/`, and this folder.
- **Moved to `crates/core/src/`:** `backend/`, `runtime.rs`, `model.rs`, `map_files.rs`, `profile_compat.rs`, `dashboard_kit.rs`, `cnc_dashboard.rs`, `showcase_dashboard.rs`, `diagnostics.rs`, and from `src/ui/`: `session.rs`, `profile_store.rs`, `recording.rs`. Also the assets that they include.
- **Changed:** `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/ui/` (paths, and the owner of the stream), `tests/`, `.github/workflows/build.yml`, `build.sh`, and the records of P9.

**Risks:**

- **P2 changes many files.** It conflicts with each other open branch. Do not run it at the same time as the draft spec "Daughter windows have the same functions as the main window".
- **Two user interfaces need more work later.** Each new function needs a decision: DSHub, the TUI, or both.
- **Checks:** `cargo test` and `cargo clippy` must use `--workspace`, or they skip packages.
- **One TCP client:** if DSHub holds the device, the TUI must say that another client can be the cause.

## 10. Results

### 10.1 P0 (2026-12-26, i5-7300U)

**R17–R20 are possible.** The first prototype did not meet R18 (no polling) and T7. The improved prototype meets them.

The task: 15 registers and 15 parameters at 5 Hz each from the emulator, in a table with one plot of 60 s. A script moves the emulated machine, so that the values change. The terminal is 120 × 40, and the DSHub window is 950 × 1029. The TUI is the static x86_64 program. Each value comes from three runs of 60 s, if the table does not say something different. `logs/P0-*.txt` has all runs, with the load and the available memory of the computer.

The approved plan had longer runs: 2 min for the load, and 5 min for each SSH variant. P0 used 60 s for both. T6 and T7 with the real program must use the durations of the plan.

| Item | DSHub | First prototype | Improved prototype | Limit |
|---|---|---|---|---|
| Program size | 24.4 MB | 1.61 MB | 1.56 MB | 6 MB |
| Processor, connected, no polling | 1.8–2.1 % | 0.22–0.28 % | **0.03 %** | 0.1 % |
| Processor, the task, 5 frames/s | 7.1–8.7 % at 5–7 frames/s | – | **3.8–4.0 %** | 5 % |
| Processor, the task, 10 frames/s | – | 4.5–5.1 % | 5.8–6.1 % | 5 % |
| Processor, four plots of 10 min, 5 frames/s (1 run) | 13.7 % | – | 5.0 % | – |
| Memory (RSS), four plots of 10 min (1 run) | 79.5 MB | – | **4.1 MB** | 20 MB |
| Terminal output, the task | – | 14.6 KB/s | **7.7 KB/s** (5 frames/s) | 30 KB/s |
| Terminal output, all values change in each frame | – | 21 KB/s | 10.2 KB/s (5 frames/s) | 30 KB/s |

The DSHub test build has the feature `native-smoke` and one more test scene. The polling with no drawing needs 2.2 % (one run of 25 s).

**T7, one run of 60 s for each line.** The round trip is 200 ms, and the limit is 128 kbit/s in each direction. Limit for the reaction to a key: 300 ms.

| Task, 4 frames/s | Prototype | Keys | Median | 95 % | Highest |
|---|---|---|---|---|---|
| Normal | first, no reply check | 33 | 370 ms | 2,713 ms | 5,155 ms |
| Normal | first, one frame for each reply | 41 | 433 ms | 790 ms | 805 ms |
| Normal | improved | 47 | 239 ms | 284 ms | **294 ms** |
| All values change in each frame | first, no reply check | 26 | 422 ms | 4,901 ms | 7,339 ms |
| All values change in each frame | improved | 49 | 252 ms | 298 ms | 309 ms |
| Four plots | improved | 49 | 233 ms | 241 ms | 246 ms |

At 10 frames/s with no reply check, a key needed up to 11.6 s, and the delay became longer during the run. The worst case with the improved prototype is 9 ms more than the limit. P5 corrects this and measures it again.

**Static programs (R20):** the x86_64 and ARM64 (1.5 MB) programs have no library dependencies. The ARM64 program connected and drew its screen in QEMU. A real ARM64 computer stays in T11.

**Changes of the design for P3:**

- **Paced output.** After each part of a picture, the TUI asks the terminal for a status reply (`ESC [ 5 n`). The replies give the speed of the connection. The TUI sends a large picture in parts that keep the connection busy for at most 60 ms (25 ms since P5). The changed cells of a key go first. If the terminal does not reply, the drawing continues.
- **Own reader for the keys on Linux and macOS.** crossterm removes the status reply and does not report it. Windows uses the reader of crossterm and no pacing.
- **5 frames/s for data** as the default. `--fps` permits 1 to 10. A key draws immediately.
- **No frame if the picture does not change.** The heartbeat of the backend reads a system register each second.
- **A plot is calculated again only when a new column of dots starts.** The table shows the newest values.
- **A separate thread writes to the terminal,** so a slow terminal stops only this thread.

**Scripts:** `scripts/tui_load.py` (T6), `scripts/tui_ssh.py` (T7) and `scripts/cnc_motion.py`.

### 10.2 P2 (2026-12-27)

`crates/core` is the package `dshub-core`. The Cargo workspace has two packages now; P3 adds `dshub-tui`. No function of DSHub changed.

**T1, the same commands and settings before and after** (`logs/P2-*.txt`):

| Check | Before | After |
|---|---|---|
| `cargo test`, passed / failed | 240 / 0 | 241 / 0: the same 240, and 1 new test |
| clippy, all targets and features | no warning | no warning |
| Emulator, conformance and slow-link tests | 3 pass | 3 pass |
| Smoke scenes | 20 pass | 20 pass |
| Screenshots, changed pixels, any difference | – | 18 scenes ≤ 3.8 %, 2 stream scenes ≤ 11.0 % |
| Screenshots, pixels with a change of more than 5 of 255 in a colour | – | 18 scenes ≤ 3.5 %, 2 stream scenes ≤ 10.8 % |
| egui, eframe or rfd in `cargo tree -p dshub-core` | – | none, 40 packages |

The differences in the screenshots are the place of the pointer, the times, and the curves of the live stream.

**More checks of `REGRESSION.md`, release build after the move:**

| Check | Result | Limit |
|---|---|---|
| t1, main window hidden 10 s | the daughter draws 20.0 frames/s | approximately 20 |
| t3, main window hidden 150 s | largest gap 0.054 s, no gap > 0.5 s | 0.5 s |
| Stream pane, window of 10 s | 24.7 frames/s, 95 % of the frames ≤ 13.5 ms (14.0 ms with a pointer) | 25 frames/s, 20 ms |
| Stream pane behind another tab | 0.1 frames/s | 0.1 frames/s |
| Stream with a recording, 60 s | 130,784 packets, 0 lost, no missing frame | 0 lost |

**Changes that are not pure moves:**

- `session.rs` in the core has no stream and no file dialogs. `src/ui/session.rs` in `dshub` holds the core session, the stream and the dialogs. It gives access to the core session, so the panes did not change.
- `model.rs` has no conversion to `WidgetText` and no arrow icons. Four places in the interface call `as_str()`. The arrows are in `src/ui/icons.rs`.
- `storage_dir` in the core replaces `eframe::storage_dir`. The new test compares the two, and passes on Linux.
- **The assets stay in `assets/`,** and the core includes them from there. `PROTOCOL.md` links to them, and this spec does not change that file.
- `build.yml`, `build.sh`, `README.md`, `CONTEXT.md`, `CLAUDE.md`, `REGRESSION.md` and `emulator/README.md` have the new paths and commands.

**Closed 2026-12-27:** the Windows and macOS parts of `storage.rs`. The GitHub workflow passes on Linux, Windows and macOS, with 241 tests on each ([run](https://github.com/skjafar/dshub/actions/runs/52071390388)).

**Trap:** `cargo test` with `-j 3` used all memory of the computer two times, and the kernel stopped the desktop application. Use one job and a memory limit (`systemd-run --user --scope -p MemoryMax=2G`).

### 10.3 P3 and P4 (2026-12-27)

`crates/tui` is the package `dshub-tui`. It has the Connect, Registers, Parameters, System, Commands and Log views, the Inspector, Find, Control, writes, commands, the recording key and help. The views Dashboard, Plot and Stream do not show until their targets are done.

**Results** (`logs/P3-core.txt`, `logs/P4-*.txt`):

| Check | Result |
|---|---|
| T2, 9 screens at 3 sizes, and no panic at any size from 1 × 1 | pass, 27 approved files in `crates/tui/src/screens/` |
| T3, real program with the emulator and with a test device that can refuse or stay silent | pass |
| T4, unit tests and the real program | pass |
| T5, `q`, Ctrl+C, SIGTERM, SIGINT, SIGHUP and a closed terminal, each during a recording | pass: complete file, end in 0.10 s to 1.07 s, and the emulator accepts the next client |
| T5, panic on the main thread and on another thread | pass: exit code 101, complete file, normal terminal, 1 report |
| Terminal that does not read (part of T8) | 62 reads in 2 s, and SIGTERM ends the program |
| `cargo test`, passed / failed | 280 / 0: 241 as before, 2 new in the core, 37 in the TUI |
| clippy, format, licences (`cargo deny`, Linux packages) | no warning |
| DSHub: emulator, conformance and slow-link tests, and smoke scenes | 3 pass, 20 pass |

| Requirement | Test | Result |
|---|---|---|
| R1 | `write_without_control`, `confirmed_write`, and the emulator record | pass |
| R2 | `command_starts_with_cancel`, `no_single_key_writes_or_sends_a_command` | pass |
| R3 | `confirmed_write`, `refused_write`, `no_reply` | pass |
| R4 | `critical_command`, `a_device_with_no_name_needs_its_address` | pass |
| R5 | `paste`, marked and not marked, in 6 views | pass |
| R6 | `hostile_text_stays_text`, `no_control_character_goes_out` | pass |
| R7 | `lost_connection` | pass |
| R8 | `a_changed_map_blocks_the_write` (unit test only) | pass |
| R9 | `end` | pass for the recording and the connection. The stream part waits for P7. |
| R10 | `end`, panic test | pass. A closed terminal cannot be checked. |

**Resources, release build, 1 run of 40 s:** 15 registers at 2 Hz with the Inspector need 0.9 % of one core, 8.2 MB of memory and 0.21 KB/s of terminal output at 2.7 frames/s. The program has 4.9 MB. T6 with the full task comes in P5.

**Defects that the tests found, with the same test before and after:**

| Defect | Before | After |
|---|---|---|
| SIGTERM with a terminal that does not read | no end in 5 s | the program ends |
| Panic on another thread | the text names a report, but there is none | 1 report |
| Second TCP client | "No reply from the device for 0 s" | "Possibly another client has it" |

**Decisions in P3 and P4:**

- The core has three additions that DSHub does not use: `ProfileStore::read` (changes no file), `init_file_only` (log to a file only) and `Session::read_only` (a lock before the backend).
- `--profile` takes a name or a file. The TUI reads the file and does not copy it.
- Only commands that the map marks as critical need the typed name. `E_STOP` in the CNC Profile has the dialog with Cancel as the first button.
- A device that keeps Control for TCP gives it to the next TCP client. After a new connection, the TUI shows the Control that the device reports, as DSHub does.

**Comments of the user after P4:** each letter key accepts small and capital letters. `r` and `R` had different functions, so `R` is the recording and `Space` reads the selected value. The Plot gets `G` in P5, because `P` selects a Profile. The two new tests fail before the change and pass after it.

**Open items:** Windows and macOS (T10). The real SSH connection for T5 is in section 10.4.

**Scripts:** `scripts/tui_check.py` (T3, T4, T5) and `scripts/tui_demo.sh` (shows the program with the emulator).

### 10.4 P5 (2026-12-28)

The TUI has the Plot view (key `5`): up to four plots with up to eight traces, zoom, move, pause, cursors, a typed range and a scale for each trace. The TUI settings file keeps the plots for each Profile. The recording shows its file and its number of samples. The core did not change.

**Results** (`logs/P5-*.txt`):

| Check | Result |
|---|---|
| T2, 12 screens at 3 sizes | pass, 36 approved files |
| T6 | pass |
| T7 | the table tasks pass. In the Plot view, 2 of 212 keys are above the limit. |
| T5, the end of a real SSH connection during a recording, 3 tasks | pass: end after 0.12 s, complete file, and the emulator accepts the next client |
| T8, a terminal that does not read for 60 s during a recording | pass: 1,860 samples from 31 reads/s, at most 506 ms between two samples (500 ms wanted) |
| Full disk during a recording | pass: the recording stops with a message, and the program continues |
| T3, T4, T5 again, test device and emulator | pass |
| `cargo test`, passed / failed | 296 / 0 |
| clippy, format | no warning |

**T6, release build, 5 frames/s.** 2 min for each run. The DSHub values are from P0.

| Item | DSHub | TUI | Limit |
|---|---|---|---|
| Processor, connected, no polling (3 runs) | 1.8–2.1 % | 0.04 % | 0.1 % |
| Processor, the task (3 runs) | 7.1–8.7 % | 3.1 % | 5 % |
| Processor, four plots of 10 min (1 run) | 13.7 % | 3.1 % | 5 % |
| Memory (RSS), four plots of 10 min (1 run) | 79.5 MB | 10.9 MB | 20 MB |
| Terminal output, the task | – | 19–20 KB/s | 30 KB/s |
| Program size | – | 5.0 MB | 6 MB |

**T7, one run of 5 min for each line, 5 frames/s, real SSH.** The round trip is 200 ms, and the limit is 128 kbit/s. Limit for the first reaction to a key: 300 ms. All tasks ran at the same time.

| Task | Keys | Median | 95 % | Highest | Highest before |
|---|---|---|---|---|---|
| Connection only (`cat`) | 247 | 222 ms | 232 ms | 236 ms | – |
| Table, 2 Hz | 238 | 261 ms | 275 ms | 293 ms | 306 ms |
| Table, 10 Hz | 239 | 259 ms | 271 ms | 287 ms | 300 ms |
| Plot | 212 | 248 ms | 262 ms | **355 ms** | 446 ms |

The two slow keys in the Plot view needed 302 ms and 355 ms. A complete new dialog in the Plot view needs 392 ms (median) and at most 570 ms, because it has approximately 2 KB. After a pause, the plot is complete in 1.9 s (median) and at most 3.9 s. Before, it needed 23 s.

**Defects that the tests found, with the same test before and after:**

| Defect | Before | After |
|---|---|---|
| The terminal does not read, so the recording loses samples | 93 of approximately 1,700 samples | all 1,860 samples |
| One part of a picture had a number of cells as its limit | up to 14,390 bytes | approximately 400 bytes at 16 KB/s |
| The first speed estimate was too high | 262 KB/s for a link of 16 KB/s | below 20 KB/s |
| One late reply made the estimate low for ever | 1 KB/s for a link of 16 KB/s | the speed recovers |

The check of P4 for a terminal that does not read was too short to find the first defect. It did not compare the samples with the reads.

**Decisions in P5:**

- The program controls its speed with the queue on the connection. It sends 5 % faster while there is no queue, and slower when there is one. A test simulates nine cases from 4 KB/s to 100 KB/s.
- A new picture of data starts only when the picture before it is complete. Thus a plot does not show parts of different times.
- The samples of a plot are 200 ms apart. The program can change this.

**Comment of the user after P5:** the last line did not show all keys, for example `G`. Now each view shows all its keys, in two lines if the terminal is not wide enough (R11). The new test presses each key in each view and looks for its name on the screen. Before the change, each view missed 4 to 9 keys. After it, no key is missing. In a run of 50 s over SSH after this change, 2 of 36 keys in the Plot view needed 345 ms and 381 ms. The load of the computer was 6 then. The table stayed below the limit (285 ms).

**Open items:** the stream part of T8 and of R9 (P7), Windows and macOS (T10).

**Scripts:** `scripts/tui_task.py` (30 values in four plots) and `scripts/tui_screen.py` (reads the screen for the tests).

### 10.5 P6 (2026-12-29)

The TUI has the Dashboard view (key `6`). Each container of the DSHub dashboard is a card. The cards have one column below 100 characters, two from 100 and three from 160. All widget kinds show, and a gauge shows as a bar. The arrow keys select a control and `Enter` uses it. `N` shows the next dashboard. The core and DSHub did not change.

CAUTION: `EMERGENCY STOP` in the TUI is not a safety device. It needs the network, the computer and the terminal.

**Rules for the controls:**

- No control is selected when the view opens. `Enter` does nothing until the user selects a control. A control that is not on the screen loses the selection.
- A button that has no question in DSHub sends with one `Enter`: `EMERGENCY STOP`, Disable, Stop and the jog pad.
- A button does not send again before the reply to its last command. For the jog pad, this rule applies to all directions together.
- A value or an option always opens a dialog. The option list starts at the present option, and `Enter` on it sends nothing.
- A critical command always needs the typed name of the device, also if the dashboard does not ask.
- In a Profile from a file, each button asks first.
- A widget that does not agree with the map shows "Needs review". It does not read and does not write. The user corrects it in DSHub.

**Results** (`logs/P6-*.txt`):

| Check | Result |
|---|---|
| T2, 17 screens at 3 sizes | pass, 51 approved files |
| T3 with the dashboards, test device and emulator, with the packets | pass |
| T3, T4, T5, T8 again | pass |
| T6 | pass |
| T7 | the table passes. In the Dashboard and Plot views, 3 of 363 keys are above the limit, by at most 16 ms. |
| `cargo test`, passed / failed | 310 / 0 |
| clippy, format | no warning |

The arrow keys reach each control of all dashboards at three sizes. 40 `Enter` keys at one time on `EMERGENCY STOP` send one packet.

**T6, one run of 60 s for each line:**

| Item | Processor | Memory (RSS) | Terminal output |
|---|---|---|---|
| CNC Operator dashboard | 1.9 % | 8.8 MB | 5.2 KB/s |
| CNC Trends dashboard | 2.1 % | 8.9 MB | 6.5 KB/s |
| The task of P5 (plot of 60 s) | 3.8 % (P5: 3.1 %) | 9.2 MB | 14.8 KB/s |
| Limit | 5 % | 20 MB | 30 KB/s |

The program has 5.1 MB (limit 6 MB). The task of P5 needs more than before, because a picture now goes out in more parts on a fast terminal.

**T7, one run of 5 min for each line,** with the conditions of P5. `N` changes the full dashboard, so it is the largest reaction.

| Task | Keys | Median | 95 % | Highest | Above 300 ms | Before the corrections |
|---|---|---|---|---|---|---|
| Connection only (`cat`) | 249 | 222 ms | 234 ms | 237 ms | 0 | – |
| Dashboard, `N` | 164 | 254 ms | 273 ms | 316 ms | 1 | 21 of 175, highest 517 ms |
| Plot | 199 | 262 ms | 281 ms | 311 ms | 2 | 8 of 214, highest 486 ms (busy computer) |
| Table | 237 | 261 ms | 275 ms | 282 ms | 0 | – |

A complete new dashboard needs 0.8 s (median) and at most 2.1 s.

**Defects of the paced output.** The first run of T7 was above the limit. The first correction (pauses in a large reaction) made the result worse: 21 of 164 keys in the Dashboard view. A new simulation uses the real output code with keys and data, and it showed the causes:

| Defect | Correction |
|---|---|
| The first request went out with a large picture. The delay seemed to be 344 ms, not 200 ms, so a queue was permitted. | The first request goes alone. The first picture waits for the reply, at most 0.6 s. |
| A new key waited behind the rest of the last key. | The new key goes first. |
| The speed increased until a queue came, again and again. | The replies during a queue show the speed of the link. The program stays below it and tries a higher speed after 120 s. |

In the simulation, 145 of 322 keys were above 300 ms before, and 0 of 1,075 after. Each of nine simulated links uses at least 85 % of its speed.

**The tests can fail.** Each of these rules was removed for a moment, and its test failed: the wait for a reply, no selection of a hidden control, and the typed name for a critical command. The first version of the tests did not find the last one, because all critical buttons in the CNC Profile ask in any case. A new test with a button that does not ask finds it.

**Defects that the tests found:** there was no space between the result of a button and the next button, and a long time in the option list was cut. Both are correct now.

**Open items:** the same as in P5.

### 10.6 P7 (2026-12-29)

The TUI has the Stream view (key `7`). The device sends the samples to the computer that runs `dshub-tui`. Only the picture goes over SSH.

- `S` opens the start dialog: address, source, samples (pick or mean), N, lease, memory and channels. The dialog reads the channels of the device, and `Enter` starts the stream. `S` also stops a stream.
- Each type and unit has one plot, as in DSHub. Each column shows the lowest and the highest sample.
- The flags show as lanes, with their names from the Profile.
- A loss is a break in the curve, with a mark. The last line of the frame shows its cause and its length.
- `F` records to a raw file or a CSV file. The view shows the size, the free disk space and the packets that are not in the file.

**Changes in the core and in DSHub (decision 1a).** The rules for a stream view moved from `src/ui/stream_pane.rs` to `crates/core/src/stream_view.rs`: settings, groups, lanes, ranges and texts. The rules did not change, and their tests moved with them. The TUI and DSHub now show the same texts.

**Rules for safety (R9):**

- Only `Enter` in the start dialog starts a stream, and only after the device gave its channels. A new address needs the channels of the new device.
- If a different computer has the stream, the TUI sends one request, shows a message and does not try again.
- A start needs no Control, also with `--read-only`. It changes no value in the device.
- At each end of the program, the device gets UNSUBSCRIBE first. Then the program completes the file.

**Not in the TUI (decision 4a):** the editor for the flag names, the move of a channel to a different plot, and the conversion of a raw file to CSV.

**Results** (`logs/P7-*.txt`):

| Check | Result |
|---|---|
| T2, 23 screens at 3 sizes | pass, 69 approved files. The older screens changed only in the line of the tabs and in the help |
| T5, six ways to end during a stream, with a raw and a CSV recording | pass: UNSUBSCRIBE after ≤ 0.14 s, end after ≤ 0.26 s, no missing frame in the 12 files |
| T7, 200 ms, 128 kbit/s, 5 min, full stream and raw recording | 175 of 178 keys ≤ 300 ms, median 256 ms, longest 337 ms |
| T8, the terminal does not read for 60 s | pass: 2,929,850 frames, 0 lost, a renewal of the lease each 0.5 s |
| T9, 16 channels at 48 kHz, 10 min, raw recording | pass in 2 of 2 runs: 1,309,286 and 1,309,223 packets, 0 lost, 16 % and 8 % of one core (limit 60 %) |
| T9 for 13 min and for 20 min | 13 min: 1,701,983 packets, 0 lost. **20 min: 368 of 2,618,237 packets lost** (see below) |
| T9, 1 min, CSV recording | pass: 47 % of one core, 486 MB |
| The second program on a busy device | one request, a message, and no loss in the first program |
| T3, T4, T5, T8 of P3 to P6 again | pass |
| `cargo test`, passed / failed | 317 / 0 |
| clippy, format | no warning |

**Memory during a stream.** The memory increases while the history of 10 min fills. Then it is level: 98.6 MB after 12 min and also after 20 min. The store alone has 62.3 MB after 12 min and 62.4 MB after 40 min.

**A loss in the run of 20 min.** The program lost 368 packets (0.17 s of data). During this run, the computer had no free memory, and the kernel ended a different program. The program did not record the time of the loss, so this cause is probable but not proven. The script now shows the losses and the free memory for each interval, and the next run of 10 min lost nothing. A run of 25 min is not valid, because the computer went into suspend.

**DSHub after the move:**

| Check | Result | Limit |
|---|---|---|
| Stream pane, window of 10 s | 24.5 frames/s, 95 % of the frames ≤ 18.0 ms (another program used the computer) | 25 frames/s, 20 ms |
| Stream pane behind another tab | 0.1 frames/s | 0.1 frames/s |
| Stream with a recording, 60 s | 130,605 packets, 0 lost, no missing frame | 0 lost |
| Smoke scenes `stream` and `stream-light` | pass | – |

**Notes for the tests:**

- Two of the three slow keys in T7 come when the output tries a higher speed, each 120 s (section 10.5).
- The simulated slow link of T7 changes the sequence of some UDP packets on the local interface. A small receiver without DSHub code shows the same (0 lost, 2 to 6 of 26,000 late). The backend does not use a late packet. So T7 counts the packets that the kernel dropped (0), and T9 checks each frame without this link.

**Defect that a test found:** a narrow column of samples could reach into the next dot, and also into a loss. Only a column that is wider than a dot now fills more than one dot.

**Open items:** a stream from a real SCE-CC (the user must connect it), and the items of P5.

### 10.7 P8 (2026-12-30)

**Delivery.** The workflow has a new job `tui` for four systems: Linux x86_64, Linux ARM64, Windows and macOS. Each run builds the program, shows its size, uses it in a terminal and makes the archive with a checksum. On Linux, the job also runs the tests with the static C library and makes sure that the program needs no library. A release needs both jobs. The DSHub files do not change. `build.sh tui` builds the static program on a Linux computer. There is no `.deb` package for `dshub-tui` (decision of the user).

**Size** (no limit, only measured):

| Program | Bytes |
|---|---|
| Linux x86_64, static | 5,793,008 |
| Linux ARM64, static | 4,938,528 |
| Linux x86_64, not static | 5,610,392 |
| Windows, macOS | not known; the first workflow run shows them |

**New check for all systems:** `crates/tui/tests/terminal.py` is the terminal and the device. It uses a pseudo-terminal on Linux and macOS, and a pseudo console on Windows. It tests the keys, a write, and each way to end the program during a recording.

**Results** (`logs/P8-*.txt`):

| Check | Result |
|---|---|
| Static program: T3, T5, T8 and the stream checks | pass |
| T11: static program in an empty root folder (no library, no `/proc`, no `/dev`, no graphics) | pass with the test device and the emulator. One check needs a file that is not in this folder |
| T11: ARM64 program in QEMU | pass |
| T10: `tmux` | pass: frames, keys, a new size and the end |
| T10: Alacritty | pass: lines, signs, dots and colours, in two pictures |
| T10: settings of a Linux console | pass after a correction (below) |
| T6, static and normal program at the same time | 1.4 % and 1.2 % of one core, 6.7 MB and 9.6 MB |
| Stream with a recording, static program, 60 s | 130,987 packets, 0 lost, 11 % of one core |
| `cargo test`, passed / failed | 318 / 0; with the static C library 171 / 0 |
| Emulator and conformance tests of DSHub | pass |
| Compile check and clippy for Windows and macOS, on Linux | no error, no warning after a correction (below) |
| clippy, format | no warning |

**Test on GitHub: blocked.** The user decided not to push the branch before the merge (2026-12-30). So the workflow did not run, and the program never ran on Windows, macOS or ARM64 hardware. The compile check on Linux uses the official compiler with the libraries of Windows and macOS. It found 13 warnings about code that Windows does not use. The workflow makes each warning an error, so its Windows job would fail. This is correct now.

CAUTION: The first push of master runs the new job for the first time. A release waits until all systems pass, also a release of DSHub.

**Defect: a Linux console could not show the status signs.** Its font has at most 512 characters. None of five usual fonts has `✔`, `✖` or `◇`, and the console shows the same sign for each. So a confirmed and a refused command looked almost the same. `--ascii` changed only the plots. Now it changes all signs, and it is automatic in a Linux console: `+` confirmed, `x` refused, `?` not known, `.` sending. The new test looks at all screens. It failed before the correction and passes after it.

**Possible defects on Windows and macOS.** They come from a review of the code. A test on these systems must show them before a correction:

- **Windows:** the program does not react when the window closes, so a recording can be incomplete.
- **macOS:** `poll()` has known problems with terminals, so `Esc` can wait for the next key.

**Open items:**

| Item | What it needs |
|---|---|
| Blocked: `terminal.py` on Windows and macOS, with the two possible defects | a workflow run, after a push that the user approves |
| Blocked: the static program on ARM64 hardware (T11) | a workflow run, or an ARM64 computer of the user |
| Windows Terminal, macOS Terminal and a real Linux console (T10) | the user looks at them |
| A stream from a real SCE-CC | the user connects it |
| Signatures for Windows and macOS | certificates |

### 10.8 P9 (2026-12-30)

The records are in `README.md` ("DSHub in a terminal"), `CONTEXT.md`, `CLAUDE.md`, `docs/specs/REGRESSION.md`, the changelog ("Unreleased") and the tracker. The scripts of this spec now find the repository themselves, so they also work when this folder moves to `Done/`. Then the paths in `REGRESSION.md` and the link in the tracker must change.

Each command of the new texts ran one time on Linux (`logs/P9-commands.txt`), and all checks pass. The final program needs 4.2 % of one core and 9.8 MB for the task with the plot (limits 5 % and 20 MB).

T7 with the plot: 281 ms for 95 % of the keys in 5 min, highest 343 ms (2 of 209 keys above 300 ms). A run of 1 min gave 316 ms, because the output measures the link in the first 20 s. So the regression list asks for 5 min.

**Open items of the spec:**

| Item | What it needs |
|---|---|
| Blocked: Windows and macOS, with two possible defects (section 10.7) | a workflow run after a push |
| Blocked: ARM64 hardware (T11) | a workflow run, or an ARM64 computer of the user |
| Windows Terminal, macOS Terminal and a real Linux console (T10) | the user looks at them |
| A stream from a real SCE-CC | the user connects it |
| Signatures for Windows and macOS | certificates |
| A loss of 368 packets in one run of 20 min, with a probable but not proven cause (section 10.6) | a look at the losses in the next long runs |

### 10.9 Corrections after the review (2026-12-30)

The review of the commit found the first defect and named the second one as a risk. A new test showed each of them before the correction (`logs/P9-review.txt`).

| Defect | Test before | Test after |
|---|---|---|
| **Option list of a dashboard.** The user sent a new option, opened the list again and selected the old one before a new reading. The program sent nothing and said "The device has this value now". The device could keep the option that the user did not want. | fails | passes for the states Sending, Confirmed, Unknown and Refused |
| **Unmarked paste in two reads,** for example in a Linux console. In an open Write dialog, a pasted `7500` with a line end wrote the value. | `paste` fails: one write to address 13 | passes with the test device and the emulator |

**Rules now:**

- One rule decides if a reading shows the result of the last write. It applies to all option lists, not only to lists for some bits. The reading must be newer than the confirmation or, after a refused write, newer than the write. After a write with no reply, it must be newer than the write by 5 s, because the write could arrive late.
- Without such a reading, the list opens with no selected option, and `Enter` sends nothing. The dialog says "Wait until the device shows the last write".
- An `Enter` less than 20 ms after text is a part of a paste and does nothing. A person needs more time for the next key.

`cargo test` has 320 passed and 0 failed. The correction of the paste also changes one line for Windows, which was not compiled again.

### 10.10 Address box in the Connect view (2026-12-30)

The user asked for fields for the IP address and the port in the Connect view. The dialog of the key `I` was easy to miss, so a box at the top of the view replaces it. It has the IP address, the port and the transport.

- `I`, or `Up` in the first line of the list, goes to the box. `Down` or `Esc` goes back. If there is no device and no recent device, the box has the keys at the start.
- In the box, letters are text and not shortcut keys. `Ctrl+C` ends the program.
- The port shows the usual port of the transport or the port that the device reported, until the user types one. A pasted `address:port` goes into the two fields.
- The box starts with the last address and its transport. New text replaces the old text of a field.
- An incorrect address or port shows an error, and the program sends nothing. A held `Enter` starts one connection only.
- When a connection comes while the user types a different address, the view does not change.

Tests: three new tests in `crates/tui/src/tests.rs`, the approved screens `address-*`, and the check `address` of `tui_check.py` with the test device and the emulator (`logs/P10-address.txt`). `cargo test` has 323 passed and 0 failed.

### 10.11 Results after the merge (2027-01-01)

This section replaces the lists of open items in sections 10.7 and 10.8.

**Closed items:**

| Item | Result |
|---|---|
| Stream from a real SCE-CC | The user reports: "it works without losses". The duration, the firmware version and `skipped` are not recorded. |
| Real Linux console (T10) | The user looked at it and reports it as done. |
| ARM64 hardware (T11) | The `tui` job for Linux ARM64 passes in the workflow run 53055515292 (commit `218ae6f`). The job for Linux x86_64 passes too. |
| Late `Esc` on macOS | `Esc` came after 103 ms in the same run. |

**The same run failed on Windows and macOS.** Commit `6f712c1` corrects the checks, not the program:

| Failure | Cause |
|---|---|
| macOS, test of the live plot | The test expected more turns than a slow computer can do. |
| macOS, `terminal.py` | The check read the terminal settings after the session ended. |
| Windows, four tests of `terminal.rs` | They test the paced output, which Windows does not have. They are ignored there. |
| Windows, `terminal.py` | Very probably, the screen reader of the check did not continue a full line in the next row. Only a new run can prove this. |

**Known limit:** on Windows, `dshub-tui` has no paced output. If a user connects to a Windows computer with SSH over a slow link, a key can have a long delay. The README says this.

**Open items:**

- The look of the screens in Windows Terminal and macOS Terminal.
- Signatures for Windows and macOS. They need certificates.
- The cause of the loss of 368 packets in one run of 20 min (section 10.6).

**The next run, 53118118565 (commit `172060a`):** all jobs pass, except `tui` for Windows. There, the keys, the write and the end with `Q` pass. So the screen reader of the check was the cause of the damaged picture. One defect of the program is confirmed:

| | Before | Now |
|---|---|---|
| The window closes on Windows | Windows ended the program at once (exit code 3221225786). The recording had no samples, and nothing released Control. | The program handles the close event and runs its normal end. Run 53127928547 (commit `d346870`) proves it on Windows: exit code 1, 46 samples, the file is complete, and Control is released with TCP and UDP. |
| A stream recording on a slow disk, at the end of the program | The disconnect waited for the file: 1.5 s in the test, and at most 10 s. | The disconnect does not wait for the file. |

- Windows gives approximately 5 s after the close event. The handler of `tokio` does not return, so the program has this time. `Ctrl+Break` and the signal `Ctrl+C` of another program use the same code.
- The sequence at the end, on all systems: the stop message to the device of the stream, the recording of the readings, the release of Control and the disconnect, and then the file of the stream.
- If the stop message is lost, the subscription ends by itself: after 2 s, or after the time that the user set (0.5 to 60 s).

Tests: `the_end_does_not_wait_for_the_file_of_a_stream_first` failed before the change and passes now. `terminal.py` has the new check `control_ends`: it takes Control, closes the window, and looks for the release, with TCP and UDP. It passes on Linux. The screen `lost` now has a new time for each picture, because the old test could fail on a busy computer. `cargo test` has 339 passed and 0 failed (`logs/P11-window.txt`).

**Limits:** Windows normally does not tell an interactive program about a log off or a shutdown, so a recording can then be incomplete. Windows can also cut the file of a stream if the disk needs more than approximately 5 s.

**One installation (2027-01-01, by the user):** `dshub-tui` is a part of DSHub and not a separate tool. Each DSHub package (AUR, Debian, archives, macOS app bundle) contains both programs. The separate downloads for Windows and macOS are removed. The static files for Linux stay, for computers with no desktop.
