# Dashboards for the terminal (`dshub-tui`)

Status: **Draft** (2026-12-30). Area: `crates/tui`. Needs the master with the datastream spec.
The user decided on 2026-12-30: this spec starts after the merge of the spec for datastream library 0.5.1.0. That merge is done (2027-01-01).
The decisions D1–D6 wait for the user. The spec session presents them with its plan.

## 1. Problem

`dshub-tui` shows the dashboards of DSHub as cards. A designer made them for a wide window with a mouse. In a terminal of 100x30, a dashboard has 24 visible rows.

The five dashboards of the user's SCE2-CC Profile, measured by the TUI session with no device:

| Dashboard | Widgets | Rows | Main problem |
|---|---|---|---|
| Operator | 6 containers | 38 | A part of Voltage and the setpoints are below the first screen |
| Regulation | 6 mini plots, 2 containers | 55 | Five of the six plots become tall cards |
| Configuration | 7 tables, 2 containers | 72 | Long tables, and many cut names |
| Diagnostics | 9 containers | 86 | Many rows show only a bit number with no name |
| ADC | 13 containers | 104 | Each channel repeats the same seven rows |

Facts from the code:

- `crates/tui/src/dash.rs` puts the widgets of a Profile dashboard on a sheet of cards. A mini plot has 5 rows in a container and 8 rows in its own card (`PLOT`).
- A `Binding` in the core (`crates/core/src/model.rs`) has the space, the address, the name, the type and the array size. `Binding::matches` compares all of them with the map. A write calls `App::bound`, which refuses a binding that does not match.
- The TUI never changes a Profile (rule in `CLAUDE.md`).
- `crates/tui` reads JSON now. It has no TOML library.

## 2. Requirements

- **R1** The user can make dashboards that are only for `dshub-tui`. The DSHub dashboards do not change.
- **R2** A dashboard for daily operation shows its values, its state and its buttons on one screen of 100x30.
- **R3** The user can edit a dashboard with a text editor, also over SSH.
- **R4** Units, value names, limits and command data come from the Profile. The file does not repeat them.
- **R5** Each element has a captured identity. If the map is different, the element stops its polling, blocks its writes and shows "Needs review".
- **R6** The safety rules R1–R10 of the TUI spec stay. System registers are read-only. Writes and commands need Control, a dialog or a selected button, and then Enter.
- **R7** A file is data from outside. The TUI removes control characters, has a limit for the file size and the number of elements, and never stops because of an incorrect file. It shows the file, the line and the reason.
- **R8** With no TUI dashboard for a Profile, the TUI works as now.
- **R9** The Profile format does not change. An older DSHub can remove an unknown field when it saves a Profile.

## 3. Solution (proposal)

One text file for each dashboard, in its own folder. The file has rows, and each row has one or more cards. A card has compact elements:

| Element | Rows | Shows |
|---|---|---|
| `values` | 1 each | name, value, unit, state |
| `bars` | 1 each | name, bar, value, unit |
| `trends` | 1 each | name, value, trend in one line |
| `bits` | 1 or more | only the active bits; the option `named` shows all bits that have a name |
| `table` | 1 for each channel | one column for each value of equal channels |
| `setpoints` | 1 each | name, value, unit, `[ Write ]` |
| `buttons` | 1 for a group | commands of the Profile |

### Mock: Operator, 100x30

```
 DSHub ● Connected  SCE2  10.0.0.34 TCP  ◆ Control: this session                            SCE2-CC
  1 Registers  2 Parameters  3 System  4 Commands  5 Plot  6 Dashboard  7 Stream  8 Log  D Connect
 Operator  1 of 2 · terminal
╭ Machine ───────────────────────────────────────╮╭ Interlocks ────────────────────────────────────╮
│ Machine state   On                             ││ Active     none                                │
│ Power supply    Ready                          ││ Warnings   dI/dt limited                       │
│ Regulator       Voltage loop                   ││ First      none                                │
│ [ Standby ]  [ On ]  [ Off ]  [ Reset ]        ││ [ Soft interlock ]                             │
╰────────────────────────────────────────────────╯╰────────────────────────────────────────────────╯
╭ Output ──────────────────────────────────────────────────────────────────────────────────────────╮
│ Current    ██████████████░░░░░░░░░░░░░░░░░   4.52 A     ▁▂▃▄▅▅▆▆▆▆▆▆▆▆▆▆▆▆                       │
│ Voltage    █████████░░░░░░░░░░░░░░░░░░░░░░   2.31 V     ▁▁▂▃▄▄▅▅▅▅▅▅▅▅▅▅▅▅                       │
│ Resistance                                   0.51 Ω     ▅▅▅▅▅▅▅▅▅▅▅▅▅▅▅▅▅▅                       │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Setpoints ───────────────────────────────────────────────────────────────────────────────────────╮
│ Current setpoint         4.50 A   [ Write ]                                                      │
│ Current limit           10.00 A   [ Write ]                                                      │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

The names and the values in the mock are examples.

### Example of a file (TOML, option A of D2)

```toml
name = "Operator"
profile = "SCE2-CC"

[[row]]
cards = ["Machine", "Interlocks"]
[[row]]
cards = ["Output"]

[card.Machine]
values = ["MACHINE_STATE", "PS_STATE", "REGULATOR_STATE"]
buttons = ["Standby", "On", "Off", "Reset"]

[card.Output]
bars = [{ name = "ADC[0]", label = "Current", min = 0, max = 10 }]
```

## 4. Decisions for the user

The recommendation is the first option.

- **D1 Identity of an entry.** A file with only names cannot show a change of the address or the type.
  - **A:** the user writes names. The user then confirms the file once in the TUI, which shows each name with its address and type. The TUI keeps the captured identity in its own settings. A change of the map or the file asks for a new review. The file stays short, and reads have the protection too.
  - **B:** the file has the address and the type of each element. A command writes them. The file is complete by itself but is long, and an edit by hand is difficult.
  - **C:** the name is the identity. This is simple, but it does not agree with `CLAUDE.md` and does not find a changed address.
- **D2 File format.**
  - **A:** TOML. It is easy to edit and permits comments. It needs one new library: P0 measures its size.
  - **B:** JSON. It needs no new library, but it has no comments and is difficult to edit by hand.
- **D3 Link to the Profile.**
  - **A:** the name in the file. The confirmation of D1 stores the internal id. If two Profiles have the same name, the TUI asks for one.
  - **B:** only the internal id. It is exact, but a person cannot read it.
- **D4 Folder.**
  - **A:** a folder `tui-dashboards` in the data folder of DSHub, and an option `--dashboard FILE` for one file from a different place.
  - **B:** only the option.
- **D5 First file from a DSHub dashboard.**
  - **A:** later. First find out if the format is good.
  - **B:** in the first version: a command writes a file from a DSHub dashboard, and the user removes the parts that are not necessary.
- **D6 First dashboards.**
  - **A:** Operator and ADC for the SCE2-CC, and one example for the CNC Profile, for the tests and the documents.
  - **B:** all five SCE2-CC dashboards.

An editor in the TUI is not a part of this spec.

## 5. Tests

Each test runs before the work, to show the problem, and after it.

| Test | Before | Pass condition |
|---|---|---|
| T1 Rows of Operator and ADC at 100x30 | 38 and 104 | Operator ≤ 24. ADC: all channels in one table |
| T2 Approved screens at 80x24, 100x30, 200x60, and with `--ascii` | – | no cut value, no cut unit |
| T3 The address, type, array size or name of an entry changes in the map | – | the element shows "Needs review", polls nothing and writes nothing |
| T4 The file changes after the confirmation | – | the changed elements need a new review before a write |
| T5 A write, a setpoint and a button with no Control, with a refusal and with no reply | – | the same results as in the present dashboards |
| T6 A system register in `setpoints` | – | an error at the load, no write |
| T7 Incorrect files: syntax, unknown name, two equal names, control characters, 10 MB, 100,000 elements | – | a clear message, the program continues |
| T8 No file for the Profile | present view | the same screens as now |
| T9 Two Profiles with the same name | – | the TUI asks, and does not select one itself |
| T10 Load with the Operator dashboard: processor, memory, output | measure | not more than the present dashboard |
| T11 The Profile files after a session | – | not changed |

Automatic tests use the emulator or a test device. A test with a real SCE2-CC needs the user's permission and the rig.

## 6. Targets

- **P0 – Confirm.** Measure T1 and T10 before the work. Measure the size of the TOML library. Show the user the mocks for Operator and ADC with the real names, before the code.
- **P1 – File and identity.** Read, check and confirm a file (D1–D4). *Accept:* T3, T4, T6, T7, T9, T11.
- **P2 – Elements and layout.** *Accept:* T1, T2, T8.
- **P3 – Writes and commands.** *Accept:* T5 and the safety checks of `tui_check.py`.
- **P4 – First dashboards (D6).** The user tries them. *Accept:* the user agrees with the format.
- **P5 – Records.** README with the file format, `CONTEXT.md`, `REGRESSION.md`, changelog, tracker. *Accept:* T10 and all checks.

## 7. Files

- New: a module for the file and its elements, and a view for them, in `crates/tui/src/`.
- Changed: `dash.rs`, `app.rs`, `args.rs`, `settings.rs`, `views/dashboard.rs`, `views/dialogs.rs`, tests and screens in `crates/tui`.
- Not changed: the Profile format and `src/` (DSHub).

## 8. Risks

- **Two sets of dashboards:** the user must keep both sets correct. D5 makes the start easier.
- **Overlap:** the spec for datastream library 0.5.1.0 also changes `app.rs`, `settings.rs`, `views/dialogs.rs`, the tests and all screens in `crates/tui`. That merge is done (2027-01-01), so there is no overlap now.
- **Public repository:** the dashboard files of the user's own Profile stay in the user's data folder. Put them in the repository only if the user agrees.

## 9. Results

None yet.
