# Spec: Adapt DSHub to datastream library 0.5.1.0

**Status:** closed, 2027-01-01 (started 2026-12-30). All targets P0 to P6 are done. Open: the duration, the firmware version and the `skipped` value of T16 are not recorded. Base: master `218ae6f` (DSHub 0.4.0 with `dshub-tui`).

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

DSHub does not contain the datastream library. It has its own implementation of the protocol, and it speaks to devices that use the library. DSHub follows library 0.3.3.1, and 0.4.0.0 for the stream. The library is now at **0.5.1.0** (`673b8d6`, 2026-12-29). The SCE-CC firmware uses it from version 0.31.

**Goal:** DSHub, `dshub-tui` and the emulator work correctly with devices that have library 0.5.0.0 or later. Older libraries are not supported (D2).

### 1.1 What changed in the library

| Version | Change | Effect on DSHub |
|---|---|---|
| 0.3.4.0 | A device can refuse a value: reply -10, `VALUE_ERROR` | **Change:** DSHub shows "UNKNOWN" (F6) |
| 0.3.4.1 | TCP joins partial packets | Documents and emulator only |
| 0.3.5.0 | A second TCP client is accepted, and then closed in approximately 50 ms | **Change:** DSHub connects again and again (F5) |
| 0.3.6.0 | One TCP segment can carry many requests and replies | None. DSHub sends one request at a time (section 5.5). |
| 0.4.0.0 | Data stream | Done in DSHub 0.4.0 |
| 0.5.0.0 | Take Control with value 0 now **releases** Control. TCP Control ends with the connection. | **Change:** no release in DSHub, and wrong texts (F3, F4, F7) |
| 0.5.1.0 | New default ports: TCP 22009, UDP 22011, stream UDP 22012, CLI TCP 22013 | **Change:** DSHub does not find these devices (F1, F2) |

These items did not change: the 8-byte packets, the discovery packets, the stream protocol (version 1; `dsStream.c` is the same as in 0.4.0.0) and the system registers.

### 1.2 Findings

I ran the present DSHub core against a simulated device with the rules of `dsTCP.c` and `datastream.c` 0.5.1.0. The script is `scripts/probe/run.sh`, and the results are in `logs/P0-before.txt`. The simulated device is not the real library. P0 repeats the main checks on a board, if the user permits it.

| ID | Finding | State |
|---|---|---|
| F1 | **The scan does not find a device with the new ports.** It sends only to UDP 2011 (`scanner.rs:48`). | Confirmed: 0 devices |
| F2 | **An address with no port uses 2009 or 2011**, so the connection is refused. The Stream pane uses 2012. | Confirmed for TCP |
| F3 | **A refused Take Control shows as "Control held"** until the next heartbeat (up to 1 s). `communicator.rs:414` does not look at the status. | Confirmed |
| F4 | **DSHub cannot release Control.** After a release by a different interface, it says "Control was taken by no interface". | Confirmed |
| F5 | **A second TCP client connects 10 times in 10 s.** It shows "Connected" and "Connection restored" each time, but it never works. | Confirmed |
| F6 | **A refused value shows as `status=-10 (UNKNOWN)`.** | Confirmed |
| F7 | **On UDP, a second DSHub shows "Control held" but never took it.** After the first DSHub leaves, UDP keeps Control. | Confirmed |
| F8 | The device list keeps one device for each IP address (`session.rs:752`). | Not relevant after D3: the scan uses one port, so a second device on one address does not occur in normal use |
| F9 | **DSHub stores the address of a scanned device with no port** (`ui/mod.rs:1379`). A device with its own TCP port then stops working after a restart of DSHub. The "Recent" list stores the port. | From the code. P1 adds the test before the correction. |
| F10 | Value 103 of `CONTROL_INTERFACE` has no name. It is the control panel of the SCE-CC. | From the code |
| F11 | **The scan does not find a device if a firewall on the computer is active.** The device replies from its own address, and the request went to the broadcast address, so the firewall drops the reply. Found on the SCE-CC board on 2027-01-01. | Section 8.8 |

**Good news:** DSHub sends 1 or 2 to take Control, never 0. Thus it can take Control and write with the new library.

**Until this spec is done:** type the address with its port, for example `192.168.1.10:22009`. In the Stream pane, type `192.168.1.10:22012`.

### 1.3 Decisions that the firmware project already has

The files `network_ports/dshub_prompt.md` and `control_release/dshub_prompt.md` of the SCE-CC firmware project ask DSHub for these changes. This spec contains all their items. F3 (the refused request), F5, F6, F8 and F9 are new.

## 2. Requirements

### 2.1 Ports

| ID | Requirement |
|---|---|
| R1 | The scan sends to the default UDP port (22011). |
| R2 | A device that replies two times shows one time. |
| R3 | A port in a typed address, a stored address or a scan reply always has priority. |
| R4 | The default ports are TCP 22009, UDP and discovery 22011, and stream 22012. **The user can edit them in the Preferences**, for devices with other port numbers, and can set them back. They are used for the scan, for an address with no port and for an empty stream address. They are settings of the program, not of a Profile. |
| R5 | If a connection with a default port fails, the message shows the port. It tells the user to type the port, to edit the default ports or to update the firmware. The hint in the Stream pane shows the port that DSHub will use. |

### 2.2 Control

| ID | Requirement |
|---|---|
| R6 | "Release control" is next to the Control state. It is a request with value 0. DSHub shows it when an interface has Control. For the Control of another interface, it asks for a confirmation that names the interface (D4). |
| R7 | DSHub shows "Control held" only after its own Take Control, and only if the device confirms it: the reply is 5, and `CONTROL_INTERFACE` shows this transport. |
| R8 | CAUTION: an old library **takes** Control on a release request. After each release, DSHub reads `CONTROL_INTERFACE`. If DSHub then has Control, it tells the user that the library of the device is old. |
| R9 | Immediately before a release, DSHub reads the owner. If the owner is not the one that the user saw, DSHub sends nothing and tells the user. |
| R10 | Disconnect and the end of the program release Control first, if DSHub holds it. They wait at most 100 ms for the replies. This includes the end by SIGTERM on Linux and macOS. A device that does not reply does not block the end of the program. |
| R11 | After a new connection, DSHub does not take Control automatically. It tells the user, as now. |
| R12 | The messages are different for "another interface took Control" and "Control was released". Value 103 has the name "the control panel". |
| R13 | On UDP, the interface says that all UDP clients share Control (D5). |
| R20 | The top bar shows who has Control, next to "Take control" (added by the user on 2026-12-30). `dshub-tui` shows the same in its first line. |
| R21 | After a scan with no reply, DSHub and `dshub-tui` tell the user that a firewall can be the cause. They offer to query all addresses of one network, with one request to each. The user selects the network and sees the risk first (decided by the user on 2027-01-01). |

### 2.3 Connection and refused values

| ID | Requirement |
|---|---|
| R14 | DSHub shows "Connected" on TCP only after the first reply of the device, as it already does on UDP. |
| R15 | If the device closes a new TCP connection at once, the message says that another client can be the cause. A first attempt then stops. An automatic reconnect continues, with a longer delay each time. |
| R16 | Status -10 has the name `VALUE_ERROR`. A refused write shows its reason, for example "Refused: the device does not permit this value". |

### 2.4 Compatibility

| ID | Requirement |
|---|---|
| R17 | DSHub needs library 0.5.0.0 or later. It does not block an older device, but it does not support it. |
| R18 | Profiles, layouts and stored addresses with a port stay valid. A stored address with no port uses the new default port. |
| R19 | `dshub-tui` has the same functions, and `--read-only` also refuses a release. |

## 3. Decisions (2026-12-30, by the user)

| ID | Subject | Decision |
|---|---|---|
| D1 | When to start | After the TUI targets P3–P7 are in master. P0 starts before that, because it does not change the files of the TUI branch. |
| D2 | Old devices | Support only library 0.5.0.0 and later. |
| D3 | Old ports | Only the new default ports, with a hint when a connection fails. The user can edit the default ports. No scan on UDP 2011 and no second attempt on the old port. |
| D4 | Release of the Control of another interface | Yes, with a confirmation. |
| D5 | Control on UDP | DSHub holds Control only after its own Take Control, and shows "Control held (shared on UDP)". |
| D6 | Release at the end | Always, on TCP and UDP. The wait is at most 100 ms. |
| D7 | Version of DSHub | 0.5.1. The orchestrator sets it. |

## 4. Tests

The tests use the emulator with `--library 0.5`. `docs/specs/scripts/library_rules.sh` runs `crates/core/tests/library_rules.rs` in an isolated network.

| ID | Test | Now | Passes if |
|---|---|---|---|
| T1 | Scan with the default port, and with an edited port | 0 devices | The device shows one time, and connects with TCP and UDP. |
| T2 | An address with no port: a device, an edited default port, and no device | fails | The first two connect. With no device, the error comes in at most 5 s and has the hint of R5. |
| T3 | Stored addresses from DSHub 0.4.0 with a port, and a scanned device with its own TCP port (F9) | F9 fails | They still connect after a restart of DSHub. |
| T4 | Stream with an empty address field, with the default port and an edited one | fails | The stream starts. |
| T5 | Take, write, release, write, take, on TCP and UDP | no release | After the release, DSHub sends no write and shows "Control released". |
| T6 | Take Control that the device refuses | shows "held" | DSHub never shows "held". |
| T7 | Release on a device with the old rules | – | DSHub says that the library of the device is old. |
| T8 | A different interface takes or releases Control. DSHub releases the Control of another interface, also when the owner changes during the confirmation. | wrong text | The correct text for each. DSHub sends no release at its end if it does not hold Control. No release goes to a changed owner. |
| T9 | Disconnect and end of the program with Control: window closed, `q`, SIGTERM, TCP and UDP | UDP stays | The device shows 0, and the end takes at most 100 ms more. The same for a device that does not reply. |
| T10 | Second TCP client on a new device, for 30 s | 10 connections in 10 s | It never shows "Connected". One clear message. The first client continues. |
| T11 | Network lost for 30 s and 90 s with Control on TCP. The device can keep the old connection for up to 60 s. | – | DSHub connects again with no action, and asks the user to take Control. |
| T12 | A refused value (-10) in a table, a widget and the TUI | "UNKNOWN" | The reason shows. The status is Refused, not Unknown. |
| T13 | The conformance vectors, with the new vectors: release, release with no owner, a write after a release, -10 | – | Pass. |
| T14 | All checks of `REGRESSION.md`: tests, clippy, 20 scenes, TUI safety tests | – | Pass. |
| T15 | SCE-CC with firmware 0.31, outputs off: T1, T2, T4, T5, T9 | – | Pass. **Needs the board and your permission.** |
| T16 | Blocked test from the TUI spec: a stream from a real SCE-CC in `dshub-tui`, with the default ports, for approximately 10 minutes. Write down the duration, the firmware version and the losses. | – | `lost` stays at 0. **The user does this test**, before the merge if possible. |

T1 to T14 use emulators in an isolated network. T15 and T16 use a real device. The result of T16 also closes the open item "Stream from a real SCE-CC" of the TUI spec: report it to the orchestrator.

## 5. Design

### 5.1 Ports

- `types.rs` has the new default ports. The Preferences have a group "Default ports" with three fields (TCP; UDP and discovery; stream) and a button that sets the defaults back. The settings of `dshub-tui` have the same three values.
- `Session` gets the ports from the settings. The scan, `endpoint()` and the stream address use them.
- DSHub stores the address of a scanned device with its port, if this port is not the default port. With no port in the address, the user can change between TCP and UDP. A change of the transport also changes the stored port of a scanned device.

**Address box of `dshub-tui`** (merged from the TUI spec, `218ae6f`): the box shows and uses the ports from the settings. A default port in the box is not typed text, so it follows a change of the default ports. A port that the user typed, or a stored port that is not the default port, stays. The list "Recent" always stores the port of the connection, and this port has priority (R3).

### 5.2 Control

- The session keeps one more state: "this connection took Control". It becomes true with reply 5, and false with a release, a loss or a new connection.
- `controlled()` needs this state **and** the correct value of `CONTROL_INTERFACE`.
- After each reply to a type 5 request, DSHub reads `CONTROL_INTERFACE` at once. It no longer shows the value that it sent as a reading.
- A new connection never has Control by itself: the user clicks "Take control" first.

### 5.3 Release at the end

Disconnect stops the request queue at once: DSHub sends no request that still waits in it. If this connection holds Control, DSHub then reads the owner, sends the release and closes the connection, in at most 100 ms.

- If the owner changed, DSHub sends no release.
- If the device does not send the owner in 50 ms, DSHub sends the release on UDP without this check. On TCP it sends none, because the device ends Control with the connection.
- `on_exit` of DSHub and the end of the TUI use the same function, `Session::close()`. A new connection to a different device also releases the old one first.
- SIGTERM ends DSHub as before, but after the release. It does not need a frame of the window.
- **Limit:** if a UDP connection is lost and comes back, DSHub does not hold Control any more (R11), so it does not release it at the end. "Release control" in the toolbar does it.

TCP and UDP now use one request loop (`run_communicator`), because each step of a release is necessary for both.

### 5.4 Emulator

- `--library 0.5` is the default. It has the new ports, the release, the end of Control with the TCP connection, the refusal of a second client, joined partial packets and -10 for a value that is not permitted (a negative jog distance, or a parameter that the controller cannot use).
- `--library 0.3` has the rules of 0.3.3.1 and the old ports. P5 decides if the old rules stay for T7 only.
- With library 0.5, it uses TCP keep-alive with an interval of 5 s, as the firmware does (`FreeRTOSIPConfig.h`). Thus it ends a dead connection.
- `--tcp-port` and `--udp-port` set other ports. `--refuse-control` refuses each request for Control.
- The rig ports are now TCP 22009 and UDP 22011, also in `CLAUDE.md`.

### 5.5 Not in this spec

- **Many requests in one TCP segment.** It can make reads much faster: the firmware project measured approximately 1,500 reads/s with single requests and 76,000 reads/s with this method. It needs a new design of the request queue. It can be a later spec.
- Control for one UDP client (`client_control` in the firmware project).
- CRC-8 packets and the CLI port.

## 6. Plan

- [x] **P0 – Test devices.** (2026-12-30: section 8.1.) Add the new rules to the emulator, and the new vectors. Compare the emulator with the library. *Accept:* each finding that stays relevant has a test that fails now. F9 and the stream port get their tests in P1, because the TUI branch changes that code.
- [x] **P1 – Ports:** (2026-12-30: section 8.2.) scan, default ports with their fields in the Preferences, stream port, stored addresses, default rules of the emulator. *Accept:* T1–T4.
- [x] **P2 – Control:** (2026-12-30: section 8.3.) state, release, messages, release at the end. *Accept:* T5–T9. Then show it to the user.
- [x] **P3 – Connection and refused values:** (2026-12-30: section 8.5.) first reply on TCP, second client, -10. *Accept:* T10–T12.
- [x] **P4 – TUI:** (2026-12-30: sections 8.4 and 8.5.) A release in the Control dialog, the messages, help and screen tests. *Accept:* T5, T8, T9 and T12 in the TUI; `--read-only` sends no release.
- [x] **P5 – All checks:** (2027-01-01: T13 and T14 pass, T15: section 8.8, T16 by the user: section 8.6.) T13, T14, and T15 and T16 with the user.
- [x] **P6 – Records:** (2027-01-01: section 8.7.) `PROTOCOL.md` (version, ports, Control, status -10, TCP, compatibility table), README, `CONTEXT.md`, `CLAUDE.md` (rig ports), `BUILDING.md`, `aur-bin/README.md` (ports), `emulator/README.md`, `REGRESSION.md`, changelog, tracker.

P1 is the most urgent target, because without it the scan does not find an SCE-CC with firmware 0.31. A release after P1 is possible.

One session does all targets in sequence, because P1 to P3 change the same files.

## 7. Files and risks

- **Core:** `backend/types.rs`, `scanner.rs`, `commands.rs`, `communicator.rs`, `stream/protocol.rs`, `session.rs`, and `stream_view.rs` (new in the TUI branch).
- **DSHub:** `src/ui/mod.rs`, `controls.rs`, `colors.rs`, `write_field.rs`, `panes.rs`, `stream_pane.rs`, `smoke.rs`, `tests.rs`. **TUI:** `app.rs`, `views/`, its screen files.
- **Tests:** `emulator/dshub_emulator.py`, `tests/`, `examples/stream_device.rs`, `tests/native-smoke.sh`, and the records of P6.

**Risks:**

- **A release on an old device takes Control**, also from another interface. DSHub does not support these devices (D2). R8 tells the user what occurred.
- **A race on Control.** DSHub reads the owner each second. If another interface takes Control in this time, a release of DSHub can end that Control. DSHub reads the owner immediately before a release, so the time becomes a few milliseconds.
- **Other clients that send 0 to take Control** stop working with the new library. DSHub does not have this problem. Check your ESP32 tools and scripts.
- **A firewall** that permits only the old ports blocks DSHub. The records tell the user.
- **Library copies:** the folder `~/UserWorkspace/datastream` is old (May 2026) and has changes that are not committed. This spec does not use or change it. The reference is commit `673b8d6` on GitHub.

## 8. Results

Section 1.2 has the first results of the draft.

### 8.1 P0 (2026-12-30)

- **The emulator agrees with the library.** `scripts/library/compare.py` builds the real `datastream.c`, `dsRegisters.c` and `dsParameters.c` of `673b8d6` on the PC. It sends the same 200,031 random requests to it and to the emulator. All replies and all owners of Control are the same (`logs/P0-emulator-library.txt`). The task code (`dsTCP.c`, `dsUDP.c`) does not run in this test: I compared it by reading.
- **The Python tests pass:** 12 before, 15 with the new rules. They include the 16 old and 10 new conformance vectors, and the rules for TCP.
- **All 9 tests of `library_rules.rs` fail with the present DSHub**, each at the correct check (`logs/P0-tests-before.txt`):

| Test | Finding | Present result |
|---|---|---|
| `the_scan_finds_a_device_on_the_new_port` | F1 | 0 devices |
| `an_address_with_no_port_uses_the_new_ports` | F2 | Connection refused |
| `a_refused_take_control_never_shows_as_held` | F3 | "Control held" shows |
| `a_release_by_another_interface_is_not_a_take` | F4 | "taken by no interface" |
| `a_disconnect_releases_control` | F4, T9 | On UDP, the device keeps owner 2. On TCP, the device releases it. |
| `a_second_tcp_client_never_shows_as_connected` | F5 | 5 times "Connected" in 5 s |
| `a_refused_value_shows_its_reason` | F6 | "UNKNOWN" |
| `a_second_udp_client_holds_control_only_after_its_own_take` | F7 | "Control held" shows |
| `the_control_panel_has_a_name` | F10 | "another interface" |

### 8.2 P1 (2026-12-30)

| Test | Before | After |
|---|---|---|
| T1: scan, default port and edited port | 0 devices | Pass: 1 device, and it connects with TCP and UDP |
| T2: address with no port | Connection refused | Pass, also with edited default ports |
| T2: no device on the default port | no hint | Pass: the hint shows the port. A port that is not the default port gives no hint. The 4 attempts together take less than 10 s. |
| T3, F9: scanned device with its own ports | port 2009 after a restart | Pass: 3009 for TCP and 3011 for UDP |
| T2, T3: address box of `dshub-tui` | port 2009 for an incomplete address (`logs/P1-box-before.txt`) | Pass: the box shows and uses the ports from the settings, also after the user changes them |
| T4: stream with an empty address | port 2012 | Pass on 22012 and on the edited port 23012, with `dshub-tui` and the test device (`scripts/stream_ports.py`) |

The results before the change are in `logs/P0-tests-before.txt` and `logs/P1-tests-before.txt`.

I did all these checks again after the move to `218ae6f`:

- **Library rules:** 4 of 11 tests pass, all tests of the ports. The other 7 are the tests of P2 and P3, and they fail as before.
- **Workspace tests:** all pass: core 97, `dshub` 125, `dshub-tui` 82, stream 23. The emulator, conformance (16 old and 10 new vectors) and slow-link tests also pass, in an isolated network. The Python tests pass (15). `fmt` and `clippy` pass for the full workspace.
- **`tui_check.py`:** 18 of 18 checks pass with its own device. 11 of 12 checks pass with the emulator. **`views` fails** and stays open for P3: it starts a second TCP client, which the new library closes (F5). With the rules of library 0.3.3.1 on the same ports, the same check passes.
- **T16, stream from a real SCE-CC (2026-12-30, by the user):** the user reported "0 lost" here, and "it works without losses" to the orchestrator. Duration, firmware version and `skipped`: not recorded.
- **Not done yet (P5):** the desktop program was not used with a window, and the scenes of `native-smoke.sh` did not run. The tests of the user interface run with no window.

### 8.3 P2 (2026-12-30)

| Test | Before | After (`library_rules.rs`, if there is no other name) |
|---|---|---|
| T5: take, write, release, write, take | no release | Pass on TCP and UDP. After the click, DSHub sends no write, also before the reply comes. |
| T6: refused Take Control | "Control held" | Pass: never "held", and a message shows the refusal |
| T7: release with the old rules | – | Pass: DSHub says that the library is old, and does not show "Control held" |
| T8: a different interface | "taken by no interface" | Pass: the correct text for a take and for a release. A question names the owner. DSHub sends no release if the owner changed, also in the last second before its end. |
| T9: end of `dshub-tui` with `q`, SIGTERM, SIGHUP (`scripts/tui_end.py`) | On UDP the device keeps owner 2 (`logs/P2-tui-end-before.txt`) | Pass: owner 0 on TCP and UDP. 4 to 30 ms, and 145 ms with a silent device (`q`, which was 30 ms before) |
| T9: end of DSHub with SIGTERM and `on_exit` (`the_end_of_the_program_releases_control`) | not measured | Pass: owner 0 on TCP and UDP, and the parent process sees SIGTERM |
| F7: second UDP client | "Control held" | Pass: held only after its own Take Control |
| F10: value 103 | "another interface" | Pass: "the control panel" |

- **Library rules:** 14 of 16 tests pass. The other 2 are the tests of P3 (F5 and F6).
- **Workspace tests:** all pass: core 96, `dshub` 128, `dshub-tui` 82, stream 23, emulator, conformance, slow link, Python 15. `fmt` and `clippy` pass. `tui_check.py` has the same result as after P1: only `views` fails, for P3.
- **One test helper of `dshub-tui` had a race:** it closed the channel of the actor, and a `Disconnect` could then show "channel closed". The helper now keeps the channel.
- **Real window (`scripts/show_control.sh`, by the user on TCP):** take, release, release of a UDP client, and the release when the window closes are correct.
- **R20, owner in the top bar (requested after this check):** the bar shows, for example, "Control: USB" or "Control: nobody" in place of "Read-only". "Take control" and "Release control" are directly after it. If the window is less than 1340 px wide, this group is in a second row, so it covers no other button. Tests: `the_toolbar_names_the_owner_of_control` and `the_control_group_has_room_in_a_small_window`. Both failed before the change.
- The texts and the release of the TUI are in section 8.4.

### 8.4 P4, the Control part (2026-12-30)

The user asked for the owner of Control in `dshub-tui` too, so this part came before P3.

- **First line:** "Control: nobody", "Control: a UDP client", "Control held" or "Control held (shared on UDP)". It uses the same names as DSHub and replaces "Monitoring only" and "Control: this session". With `--read-only`, it also shows the owner. If there is no room, the name of the device goes away first.
- **Dialog (key `C`):** with own Control, it asks for the release. If a different interface has Control, the user selects between Take Control and Release Control; Take Control is the first choice. The release is for the owner that the user saw.
- **T5, T8 in the TUI:** pass (`control_can_be_released`, `the_first_line_names_the_owner_of_control`; both failed before). `tui_check.py release` passes with its own device and with the emulator. **T9** passes again (`tui_end.py`).
- **`--read-only`** sends no release (`read_only_mode_opens_no_dialog` and the test of the core).
- **All checks:** core 96, `dshub` 128, `dshub-tui` 84. `tui_check.py`: 19 of 19 with its own device, and 12 of 13 with the emulator (`views` waits for P3).

### 8.5 P3 (2026-12-30)

The results before the change are in `logs/P3-before.txt`, and after the change in `logs/P3-after.txt`.

| Test | Before | After |
|---|---|---|
| T10, second TCP client, 30 s | "Connected" again and again | Never "Connected". One message, and the attempt stops. The first client continues. |
| T11, no network for 30 s | "Connected", then lost again, because the device kept the old connection | Connects again with no action. Asks for Take Control one time. |
| T11, no network for 90 s | The same | The same as for 30 s |
| T12, refused value | `status=-10 (UNKNOWN)` | "Refused: the device does not permit this value" |
| A port that never replies (R14) | "Connected" | "No reply from the device over TCP" after 3 s |
| A device that keeps the old connection | "Connected" for each attempt | One message, and a longer delay each time (1 s to 10 s) |

- **R14:** `open()` waits for the first reply on TCP also (at most 3 s).
- **R15:** the message is "The device closed the connection at once. Possibly another client has it: a device has one TCP client at a time". It has no hint about the default port, because a device replied. Automatic connection at the start of DSHub keeps its number of attempts from the Preferences.
- **R16:** `WriteOutcome.refusal` keeps the status. The reason shows in the hover text of tables and widgets, below the write field, in the restore dialog, and in the TUI (message and Inspector). -4, -5 and -6 also have a reason in words.
- **Not a fault of DSHub:** the 90 s test failed first, because the emulator had no TCP keep-alive. The firmware has it, so the emulator now has it too (section 5.4).
- **`views` of `tui_check.py` passes with the emulator now.** It expected that Control stays after the end of the first program, which is no longer correct.
- **All checks:** core 96, `dshub` 128, `dshub-tui` 84, library rules 20 of 20, emulator, conformance, slow link, stream 23. `tui_check.py`: 19 of 19 with its own device and 13 of 13 with the emulator. `tui_end.py`: 8 of 8. `fmt` and `clippy` pass.
- **Load:** when all groups ran at the same time, four tests failed because of time limits. All of them passed in a run with less load.
- **Not done:** no check with a physical device, and no check of these texts in a real window.

### 8.6 P5 (2026-12-30)

All runs used an isolated network, so the rig was not necessary.

| Check | Result |
|---|---|
| T13, conformance vectors | Pass, also the 10 vectors for library 0.5 |
| T14, `fmt`, `clippy`, workspace tests | Pass: core 96, `dshub` 128, `dshub-tui` 84, stream 23, library rules, emulator, slow link |
| T14, 20 smoke scenes with real windows | All pass. All pictures were examined: no text is cut or covered by the new Control group. |
| T14, TUI checks | `tui_check.py` 19 of 19 and 13 of 13 (section 8.5), `tui_terminals.py` and `tui_stream.py view busy end` pass, 0 missing frames |
| T14, load of the TUI (plot, 45 s) | 4.0 % of one core (limit 5 %), 9.4 MB (20 MB), 14.7 KB/s (30 KB/s) |
| T14, hidden-window tests t1 and t3 (with the permission of the user) | Pass. The shown window draws at 20.0 and 20.3 frames/s (approximately 20 required). The largest history gap is 0.082 s in 150 s (limit 0.5 s), and no sample is missing. |
| T15, SCE-CC board (2027-01-01, with the permission of the user) | T2, T5 and T9 pass on TCP and UDP. T1 failed on this computer because of its firewall (F11), and passes with the new scan (R21). **T4 is not possible** on this board: it has no ANA board. See section 8.8. |
| T16, stream from a real SCE-CC in `dshub-tui` | Report of the user: "it works without losses". Duration: not recorded. Firmware version: not recorded. `skipped`: not recorded. |

The windows of the scenes are 950 px wide, so the Control group is in the second row there (R20).

### 8.7 P6 (2027-01-01)

- `PROTOCOL.md` describes library 0.5.1.0: ports, second TCP client, joined frames, release, the end of Control with the TCP connection, -10 and the compatibility table. The facts come from the source code and the changelog of the library. Its links to `src/backend/` now point to `crates/core/`.
- README, `CONTEXT.md`, `BUILDING.md`, `CLAUDE.md` (rig ports), `aur-bin/README.md` (ports), `emulator/README.md`, `REGRESSION.md` and the changelog ("Unreleased") are current.
- The protocol version "v0.2.4" is removed, because the text now names the library version.
- Last run of `fmt`, `clippy`, the workspace tests, the emulator tests and the library rules: pass.

### 8.8 T15, the SCE-CC board (2027-01-01)

Board "SCE2-CC" at 10.1.22.208, discovery version 38 (0x0026). The outputs were off. Script: `scripts/board.py`, log: `logs/P5-board.txt`. No register, parameter or command was written. At the end, the board had no owner and no subscriber.

| Test | Result |
|---|---|
| T2 | Pass: an address with no port uses TCP 22009 and UDP 22011 |
| T5 | Pass on TCP and UDP: take, release, take again |
| T9 (key `q`) | Pass: owner 0 after the end. The program ended in 131 ms (TCP) and 130 ms (UDP). |
| T1 | The normal scan does not find the board (F11). The query of all addresses finds it. |
| T4 | The board replies on UDP 22012, but it sends no data, because it has no ANA board. **Not possible here.** |

**F11, the scan and a firewall.** The board replies to the broadcast, but `firewalld` on this computer (zone `public`) drops the reply. The reply comes from 10.1.22.208, and the request went to 10.1.22.255, so the firewall sees no connection between them.

| Request to UDP 22011 | Replies |
|---|---|
| Direct to 10.1.22.208 | Yes |
| Broadcast to 10.1.22.255 or 255.255.255.255 | None |
| The same broadcasts, after one direct request from the same socket | Yes |

DSHub has always sent only broadcasts, so the new ports did not cause this.

The correction (R21, 2027-01-01):

- After a scan with no reply, both programs show the hint and offer the scan of each address. It never starts automatically.
- The question shows the networks of the computer with 254 addresses or fewer, and the risk on a company or guest network. A larger network is not in the list.
- DSHub sends one request each 2 ms, approximately 0.5 s for 254 addresses, and then listens for 5 s.

| Test | Before | After |
|---|---|---|
| `a_scan_of_each_address_finds_a_device_behind_a_firewall`, with an `nft` firewall that drops new connections | The scan finds no device, and there is no other scan | Pass: the scan of each address finds the device |
| `a_scan_of_each_address_is_only_for_a_small_network` (core) | – | Pass |
| `only_the_dialog_starts_a_scan_of_each_address` (`dshub-tui`) | – | Pass |
| `a_scan_of_each_address_needs_an_answer` (DSHub) | – | Pass |

`library_rules.sh`: 21 of 21. Workspace tests, `fmt` and `clippy`: pass. With the board, the user started the query of all addresses in DSHub, and it found the board (2027-01-01). The user also selected the text "Query all addresses".

**T4.** `tools/test_stream.py` of the library gives the same result as DSHub: source 1 "ADC" is RUNNING, the subscription is accepted, and in 5 s `frames_read` and `packets_sent` stay at 0. The user confirmed the cause: this SCE2-CC has no ANA board, so it has no samples. T4 passes with the emulator, and the user received a stream from a different SCE-CC (T16).
