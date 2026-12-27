# Spec: DSHub in the terminal (`dshub-tui`)

**Status:** active 2026-12-26. Decisions D1–D8 are made (2026-12-26). P0 and P2 are done. P3 is next. Base: master `9cc9d1f` (DSHub 0.4.0).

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
| R15 | `dshub-tui [ADDRESS] [--udp] [--profile NAME] [--fps N] [--read-only]` starts it. `--read-only` refuses Control, writes and commands. |
| R16 | It also starts with no address, and shows the Connect view. |

### 3.3 Resources (release build)

| ID | Requirement |
|---|---|
| R17 | Program size at most 6 MB. Memory at most 20 MB with 30 registers at 5 Hz and four plots of 10 min. |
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

| Key | Function | Key | Function |
|---|---|---|---|
| `1`–`8` | Select a view | `/` | Find |
| Arrows, PgUp, PgDn | Select a row | `Enter` | Write or use |
| `Tab` | Next area | `Esc` | Cancel or go back |
| `C` | Take Control (asks first) | `D` | Connect view |
| `a` | Automatic read on or off | `R` | Recording on or off |
| `p` | Add to the Plot | `f` | Display format |
| `F1` or `?` | Help | `q`, `Ctrl+C` | Quit (asks if a recording runs) |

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
- [ ] **P3 – Frame of the TUI:** start and end, loop, keys, Connect, status line, Log. *Accept:* T5, and T2 for these views.
- [ ] **P4 – Data and writes:** Registers, Parameters, System Registers, Inspector, Control, writes and Commands. *Accept:* T3, T4. Then show it to the user before P5.
- [ ] **P5 – Plot and recording.** *Accept:* T2, T6, T7, T8.
- [ ] **P6 – Dashboards as cards.** *Accept:* T2 and T3 with the CNC dashboards.
- [ ] **P7 – Stream.** *Accept:* T8, T9.
- [ ] **P8 – Delivery and checks:** GitHub workflow, T10, T11.
- [ ] **P9 – Records:** README, `CONTEXT.md`, `CLAUDE.md` commands, `REGRESSION.md`, changelog, tracker.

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

- **Paced output.** After each part of a picture, the TUI asks the terminal for a status reply (`ESC [ 5 n`). The replies give the speed of the connection. The TUI sends a large picture in parts that keep the connection busy for at most 60 ms. The changed cells of a key go first. If the terminal does not reply, the drawing continues.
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

**Open item:** the Windows and macOS parts of `storage.rs` are not compiled and not tested. The new test runs there only in the GitHub workflow, after a push.

**Trap:** `cargo test` with `-j 3` used all memory of the computer two times, and the kernel stopped the desktop application. Use one job and a memory limit (`systemd-run --user --scope -p MemoryMax=2G`).
