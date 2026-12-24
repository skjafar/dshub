# Spec: "Stream" pane for the fast data stream of a datastream device

**Status:** closed 2026-12-24, with one open item: T12, the check on the SCE-CC board. Decisions D1–D8 are made (2026-12-23). P0–P7 and P9 are done. Base: master `2db3784` (DSHub 0.3.10).

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

DSHub reads registers one by one, so a Plot gets at most some tens of samples per second. The datastream library v0.4.0.0 adds a continuous stream over UDP. The SCE-CC controller sends 16 channels at 48 kHz with it. DSHub cannot receive or show this stream.

**Goal:** a dockable pane "Stream" that subscribes to a source, plots it live, shows each loss, and records the full data. The rest of DSHub works as before.

### 1.1 Sources

| Source | Version |
|---|---|
| Protocol: `docs/stream-protocol.md`, protocol version 1 | `github.com/skjafar/datastream`, branch `ds/udp-streaming`, commit `42e4912` (not on `main`) |
| Reference client `tools/test_stream.py`, device core `src/dsStream.c`, simulator `tests/host/sim_board.c` | same commit |
| SCE-CC source: `CM4/application/source/adc_stream.c`, `Common/header/adc_store.h` | SCE-CC branch `ds/udp-streaming`, commit `88e4c86` (not on SCE-CC master) |

DSHub writes the protocol again in Rust, from the document. It does not link or copy the library. The library has a different licence (PolyForm Noncommercial) from DSHub (MIT).

### 1.2 Protocol facts that control the design

Checked in the document and in `dsStream.c`:

- **One subscriber.** The device identifies the subscriber by its IP address and port. DSHub must use one socket for SUBSCRIBE, RENEW, UNSUBSCRIBE and the data.
- **After a crash of DSHub,** the device answers FULL to a new socket until the old lease ends (default 2 s).
- **Replies have no request number.** Only one request of each kind can wait for a reply at a time.
- **Each SUBSCRIBE starts a new stream** with sequence 0. A retry of SUBSCRIBE also does this. Packets of the old stream can still be in the socket buffer.
- **A sequence jump is not always a network loss.** The device also increments the sequence for a packet that it drops because its network buffers are low. The STATUS counter `packets_dropped_tx` separates the two causes.
- **`gap_frames` and flag bit 0 can be lost** with the packet that carries them. Thus DSHub must calculate the lost frames from `first_index`, and compare `descriptor_version` in each packet.
- **After a gap, the decimation starts a new group.** With N > 1, `first_index` is then not a multiple of N from the start.
- **A data packet has no scale.** The scale of each frame is the one of its `descriptor_version`. Data received before a range change must keep the old scale.
- **MEAN changes the type:** I32 and F32 channels come as F32. U32 channels give the last sample of the group.
- **With PICK and N > 1,** a signal faster than half of the reduced rate shows as a false slow signal, and short pulses of FLAGS can be missed. The pane must say so.
- **Counters are u32.** `frames_read` wraps after 24.8 hours at 48 kHz. Calculate differences with a wrap.
- **A FROZEN or STOPPED source can send no data.** This is not a network error.

### 1.3 SCE-CC facts

Source 1, name "ADC", 16 channels, 48 kHz:

| Channels | Names | Type | Unit |
|---|---|---|---|
| 0–7 | ADC0–ADC7 | I32 | V |
| 8–10 | VIN, VOUT, VOUT_REF | F32 | V |
| 11–14 | P, I, FF, DUTY | F32 | none |
| 15 | FLAGS | U32 | none |

- **The type and the unit alone give the four groups that the user wants.** DSHub needs no channel names in its code for this.
- **DESCRIBE does not give the names of the FLAGS bits.** `adc_store.h` defines them: bit 0 regulation sample, bit 1 loop on, bit 2 duty at the minimum, bit 3 duty at the maximum, bits 8–11 setpoint source (0 = `V_PS_SETPOINT`, 1–6 = the waveform mode). See D6.
- VIN and VOUT are new in each row. The other loop values change only at a regulation sample. They are 0 while the loop is off.

### 1.4 Measurements (2026-12-23, i5-7300U, this computer)

| Measurement | Result |
|---|---|
| `sim_board` and `test_stream.py`, 8 × I32, 48 kHz, 6 s | 1091 packets/s, no loss |
| Second host during the stream | FULL |
| Lease of 1000 ms with no renewal | data stops at 0.996 s |
| Raw recording, 8 channels | 1.58 MB/s |
| CSV recording, 8 integer channels | 72 bytes per frame = 3.5 MB/s |
| Reduce 16 channels to 900 pixel columns, all raw data of 1 s / 10 s / 30 s | 1.6 / 38 / 153 ms per frame |
| The same from blocks of 64 frames that exist already, 30 s | 1.1 ms per frame |
| Make these blocks as the data comes in | at most 4 ms for each second of stream |

Calculated for 16 channels at 48 kHz: 22 frames in a packet, 2182 packets/s, 25.7 Mbit/s, 3.07 MB/s of samples.

Conclusions:

- A scan of the raw data in each frame is too slow above some seconds. The pane needs ready min/max blocks.
- The event queue of `src/runtime.rs` holds 20,000 events and drops telemetry when it is full. The stream must not go through it.

### 1.5 DSHub facts

- Tokio cannot set the receive buffer of a `UdpSocket`. The crate `socket2` can. It is already in `Cargo.lock` as a dependency of Tokio (0.6.7).
- Linux limits the buffer to `net.core.rmem_max`. It is 4 MB here, but some systems have 208 KB. That is only some tens of milliseconds of this stream.
- `thin()` in `src/ui/panes.rs` keeps the first, lowest, highest and last sample of each column, with columns at fixed times. The stream uses the same rule, so curves do not change shape when the view moves.
- `.allow_band(false)` is necessary for each `Line` (see the spec "Stable Plot curves").
- A release build draws 56,340 line points in 10 ms. 16 channels in 900 columns with 4 points give 57,600 points. Thus the drawing itself uses the most time.

## 2. Requirements

### 2.1 Reception (backend)

| ID | Requirement |
|---|---|
| R1 | The receiver runs on Tokio in `src/backend/`. The drawing thread does no network I/O and no file I/O. |
| R2 | The protocol code has no egui type and no view code. All field reads check the length. A bad datagram is counted and ignored. It never causes a panic. |
| R3 | The socket accepts datagrams only from the selected device address. It asks for a receive buffer of 4 MB, reads the real size back, and the pane shows a warning with the remedy if the size is smaller. |
| R4 | RENEW goes out at least every lease / 3. A slow or hidden window, or a slow disk, does not delay it. |
| R5 | DSHub finds each loss: lost packets, frames that the device skipped, late or double packets, and bad packets. Section 2.4 gives the rules. |
| R6 | A change of the descriptor causes a new DESCRIBE. Each frame keeps the scale and the offset of its own descriptor version. |
| R7 | The memory for the stream has a fixed limit (D3). When it is full, the oldest data goes out. The reception never waits for the pane. |
| R8 | A stream start is not a write: it does not need Control. The stream is independent of the register connection, so a disconnect of the session does not stop it. |
| R9 | DSHub sends UNSUBSCRIBE at Stop and when the application closes. |

### 2.2 Pane

| ID | Requirement |
|---|---|
| R10 | Settings: address (empty = the address of the session), port (default 2012), source, channels, mode, N, lease, time window, and the Y scale of each plot (automatic or fixed). |
| R11 | "Describe" shows the sources and the channels with name, unit and type. All names, units and types come from DESCRIBE. |
| R12 | Changes of the source, channels, mode, N or lease during a stream apply with one "Apply" click. The pane says that a new stream starts. These settings are locked during a recording. |
| R13 | The X axis is time from the index and `rate_hz`. Lines stop at each loss, and a marker shows it. The text of the marker gives the cause and the number of frames. |
| R14 | "Pause" stops only the display. Reception and recording continue, and the paused view keeps its data (D3). |
| R15 | The status line shows: state, lease, packets/s, frames/s, lost packets, skipped frames, and the STATUS counters of the device. Each state has a text and a glyph, not only a colour. |
| R16 | The pane settings are saved with the layouts and Workspaces. Live data, the stream state and the descriptor are not saved. DSHub does not start a stream by itself at a start of the application. |
| R17 | The pane works in a daughter window, also while the main window is hidden. |
| R18 | With PICK and N > 1, the pane shows a hint about false signals and missed pulses. |

### 2.3 Performance (release build, this computer)

| ID | Requirement |
|---|---|
| R19 | 16 channels at 48 kHz for 10 min from the simulator: no lost packet and no bad packet at the receiver. |
| R20 | A pass of the pane with 16 channels, 900 px and a window of 10 s: 95th percentile below 20 ms. The pane draws at most 25 frames/s. |
| R21 | The other panes keep their frame time and polling rate during a stream (difference at most 10 %, not counting the Stream pane itself). |
| R22 | A pane that is not visible draws nothing. DSHub without a stream uses 0 % CPU as now. |

### 2.4 Loss rules

- Expected index = `first_index` + `frame_count` × N of the last accepted packet.
- **Lost packets** = the forward jump of `sequence`, with a u32 wrap. A packet with an older sequence is late or double: count it and drop it.
- **Lost frames** = `first_index` − expected index. If the sequence has no jump, they are frames that the device skipped. If the sequence has a jump, `gap_frames` of this packet are skipped frames, and the others are in the lost packets.
- The change of `packets_dropped_tx` tells how many of the lost packets the device did not send. The remaining ones are network or host losses.
- After each SUBSCRIBE, all counters start at 0 and packets of the old stream are dropped.
- If the index goes back, or `rate_hz` changes, a new time line starts. DSHub does not join it to the old one.
- If the descriptor changes two times before DSHub gets a DESCRIBE reply, the scale of the data between the changes is unknown. DSHub shows a break with "scale unknown" there, and does not guess (approved 2026-12-23).

## 3. Decisions

The user accepted the recommended option (a) for all of D1–D8 on 2026-12-23. The other options stay here as a record. After P0, the user accepted a different drawing method for D2 (section 8): one mesh for each trace in place of lines.

| ID | Subject | Options |
|---|---|---|
| D1 | **Plot layout** | (a) **Automatic groups by type and unit, one plot for each group, one above the other, with a common time axis. U32 channels are digital lanes at the bottom. The user can move a channel to another plot, hide a plot and change its height** (recommended: it gives exactly the four plots for SCE-CC with no names in the code, and it works for other devices). (b) Fixed SCE-CC layout (simple, but it breaks for each other device). (c) No automatic groups: the user adds each plot and its channels. |
| D2 | **Data reduction for the screen** | (a) **First, lowest, highest and last sample for each pixel column, from ready blocks of 64 and 256 frames; raw samples when the zoom is deep. Lanes show high, low or "changes" for each column** (recommended: each peak stays visible, curves do not move, and 30 s cost 1.1 ms in place of 153 ms). (b) Only a filled band between the lowest and the highest sample (less work, but a slow signal becomes a band). (c) Draw every Nth sample (peaks get lost). |
| D3 | **Buffer length in memory** | (a) **30 s of raw data (92 MB for 16 channels), and 10 min of 256-frame blocks (29 MB). The raw length is a setting, with a limit of 512 MB. "Pause" keeps its raw data, so the maximum is about two times the raw size** (recommended). (b) 10 s of raw data and 10 min of blocks (31 MB + 29 MB; for small computers). (c) 5 min of raw data (922 MB; too much for a computer with 8 GB). |
| D4 | **Recording format** | (a) **Raw binary ".dsraw" as the default, and CSV as a choice. "Convert to CSV" makes a CSV from a raw file** (recommended; section 4.3 gives the format). (b) Raw and CSV, with no conversion in DSHub: a Python script converts. (c) CSV only (about 6–10 MB/s for 16 channels, estimated: 20–35 GB per hour). |
| D5 | **When the stream stops, or the device refuses** | (a) **The plots stay, with zoom and cursors, and a banner gives the state. FULL: no automatic retry; the buttons are "Try again" and "Wait until free" (one try every 2 s). A lost lease or no data: DSHub subscribes again by itself for 30 s, then it stops and says so. Each interruption is a break with a marker** (recommended). (b) The same, but never subscribe again by itself (you see each problem, but a long recording ends at a short network fault). (c) Clear the plots at each stop. |
| D6 | **Names of the FLAGS bits** (DESCRIBE does not give them) | (a) **Lanes with neutral names ("bit 0") for each bit that was high, and an editor in the pane for names and fields (first bit, width, value names). The names are saved in the Profile of the device. The SCE-CC names are a small file that you import once** (recommended: no device names in the code). (b) The SCE-CC names built into DSHub. (c) Extend the protocol so that DESCRIBE gives bit names (the best long-term solution, but it changes the library and the firmware). |
| D7 | **Number of streams** | (a) **One stream and one Stream pane in DSHub** (recommended: a device accepts one subscriber, and the pane can be in its own window). (b) One stream, many panes that show different channels. (c) Many streams from different devices. The code keeps the stream separate from the pane, so (b) can come later. |
| D8 | **When you close the pane during a stream** | (a) **The stream stops. During a recording, DSHub refuses to close the pane and says why** (recommended: as for unsaved dashboard changes). (b) The stream continues in the background, and the status bar shows it. |

## 4. Design

### 4.1 Structure

```
UDP socket -> receiver task (backend) -> store (bounded, shared) -> Stream pane
                     |                         ^ snapshot, short lock
                     +-> bounded queue -> writer thread -> recording file
```

- **`src/backend/stream/protocol.rs`:** encode and decode of all messages. No I/O.
- **`src/backend/stream/receiver.rs`:** the task with the socket, requests with 3 tries, the lease, STATUS once each second, the loss rules and the states.
- **`src/backend/stream/store.rs`:** raw samples as 4-byte words in chunks, the 64-frame and 256-frame blocks, the breaks, and the descriptors by version. Blocks start at multiples of the size in frames, so they do not move. A block never goes across a break. Finished chunks do not change and are shared by reference, so the pane holds the lock only to copy references.
- **`src/backend/stream/record.rs`:** the writer thread and the two formats.
- **`src/ui/stream_pane.rs`:** the view. It sends requests through a separate channel to the receiver, not through the connection actor. A slow connect of the session must not delay a Stop.
- **Repaint:** new data asks for a frame at most every 40 ms, through the present notifier.

### 4.2 States

| State | Meaning | Text in the pane |
|---|---|---|
| Stopped | No subscription | "Stopped" |
| Starting | DESCRIBE or SUBSCRIBE waits for a reply | "Starting…" |
| Streaming | Data comes in | "Streaming", with the lease time |
| No data | No data for 1 s or 3 × N / rate, the longer one | "No data", or "Source frozen" / "Source stopped" from STATUS |
| Reconnecting | A new try after a lost lease or a restart of the device | "Connection lost, try n" |
| Refused | FULL or another status code | "Another host uses the stream", or the reason |
| No answer | 3 requests with no reply | "No answer from address:port" |

### 4.3 Recording

- **Content:** all received frames of the selected channels, after the PICK or MEAN of the device and before the reduction for the screen.
- **`.dsraw`:** 8 bytes `DSRAW001`, the start time (u64, microseconds since 1970), then records. Each record is a u16 length and one datagram as received. The first record is the DESCRIBE reply, and a new DESCRIBE reply comes after each descriptor change. Thus the file describes itself. The records have the same form as in `test_stream.py --out`.
- **A new subscription:** DSHub writes the DESCRIBE reply again, because the sequence starts again (approved 2026-12-23).
- **CSV:** columns `index`, `time_s`, then each channel with its unit, in engineering values. U32 channels stay integers. A loss shows as a jump of `index`. The time of the start is in the file name.
- **A scale that is not known:** the cells of the CSV stay empty. If the channels, the units or the rate change, the CSV continues in a new file (`name-2.csv`), because one table has one header.
- **Location:** the `recordings` folder, as for the present recordings.
- **A slow disk:** the queue to the writer holds 32 MB (about 10 s). If it is full, DSHub drops recording data, counts it, and shows an error. The reception and the lease continue.
- The pane shows the file size, the time and the free disk space. The recording stops with an error message at less than 1 GB of free space.

### 4.4 Screen

```
[address:port] [Describe] [source v] [Channels 16/16 v] [PICK v] [N 1] [Start] [Record v]
Streaming · lease 2.0 s · 2182 pkt/s · 48.0 kframes/s · lost 0 · skipped 0 · device …
[Pause] [Follow] [Window 1 s v] [Cursors]
+ I32 · V ---------------- ADC0 … ADC7 -------------------------- Y auto/fixed +
+ F32 · V ---------------- VIN, VOUT, VOUT_REF ------------------ Y auto/fixed +
+ F32 -------------------- P, I, FF, DUTY ----------------------- Y auto/fixed +
+ U32 lanes -------------- FLAGS bits and fields ----------------------------- +
```

- The time axis, the zoom, the crosshair and the cursors are common to all plots of the pane.
- Time windows: 10 ms to 10 min. Windows longer than the raw buffer use the blocks, and the pane says so.
- A narrow pane wraps the controls. The plots scroll when they do not fit.

### 4.5 Not in this spec

- Replay of a `.dsraw` file in the pane, an FFT, a trigger, and stream channels in dashboards or in normal Plots.
- A change of the protocol or of the firmware.

## 5. Tests

`sim_board` has 8 I32 channels only. It has no F32, no FLAGS, no gaps, no losses and no descriptor change. Thus this spec also needs its own test device, written in Rust from the protocol document. It has the SCE-CC channel shape and can make faults. `sim_board` stays the independent check, because other code made it.

DSHub has no stream code now, so T1–T12 have no "before" result. P0 measures the limits that the design uses. If a test finds a defect during the work, record the result before and after the fix.

| ID | Test | Passes if |
|---|---|---|
| T1 | Unit tests of the protocol: each message against byte vectors made with `test_stream.py`; cut, long and random datagrams. | All fields are correct. A bad datagram gives an error and no panic. |
| T2 | Unit tests of the loss rules: jump, wrap of u32, late and double packets, a gap with N = 1 and N > 1, a gap with a lost packet, index back, new SUBSCRIBE with old packets. | Counters and breaks are correct for each case. |
| T3 | Unit tests of the store: limits of memory, blocks against a full raw scan with random gaps, descriptor change, Pause while the buffer goes round. | Each column has the same lowest and highest value as the raw data. The memory stays below the limit. The paused view does not change. |
| T4 | Integration, test device on a free local port: describe, start, apply, stop, FULL, "Wait until free", lost renewals, device restart, bad status codes, FROZEN source. | The states and the messages are as in section 4.2 and D5. |
| T5 | Independent check with `sim_board` on another port than the rig: values, index and rate, all channels, a mask, PICK 10, MEAN 48. | Channel c of index i has the raw value i × 8 + c − 100000. For MEAN, the mean of the group. No loss. |
| T6 | Recording: `.dsraw` to CSV, and direct CSV, of the same stream; a slow writer; a full disk (simulated). | Both CSV files agree. The first bytes and records agree with section 4.3. A lost record is counted and shown, and the lease continues. |
| T7 | Load, release build: test device with 16 channels at 48 kHz for 10 min, with recording. | R19, no recording loss, and level memory. |
| T8 | Frame time, release build: 16 channels, 900 px, windows of 100 ms, 10 s, 30 s and 10 min. With and without a stream for the other panes. | R20, R21, R22. |
| T9 | Interface tests: settings survive a save and a load, no live data in the settings file, start disabled with no channel, locks during a recording, the close rule of D8, layouts of 0.3.10 load. | All pass. |
| T10 | Smoke scene `stream` with the test device, dark and light, and the present scenes of the changed areas. | The user approves the screenshots. |
| T11 | Hidden window: the pane in a daughter window, the main window hidden for 60 s (Hyprland, ask the user first). | The pane draws. The history has no gap. |
| T12 | The SCE-CC board: describe, 16 channels at full rate for 10 min, a range change, comparison of VOUT with its register. **Only with the permission of the user, when the SCE-CC firmware orchestrator gives the board.** | No loss, or each loss agrees with STATUS. The values are correct. The user approves the pane. |
| T13 | Regression: `docs/specs/REGRESSION.md` for the changed areas, and `cargo deny` for the new direct dependency. | All pass. |

## 6. Targets

- [x] **P0 – Confirm.** (2026-12-23: the buffer passes; R20 needs the changed drawing of D2, which the user accepted.) Record the byte vectors for T1 from `sim_board`. Measure how long the receive buffer holds the stream at 4 MB and at 208 KB. Measure the frame time of 57,600 line points in four plots. *Accept:* the results are in section 8, and R20 is possible. If it is not, present a changed D2 to the user.
- [x] **P1 – Decisions** D1–D8. (2026-12-23: option (a) for all.)
- [x] **P2 – Protocol and test device.** *Accept:* T1. (2026-12-23)
- [x] **P3 – Receiver, lease and states.** *Accept:* T2, T4, T5. (2026-12-23)
- [x] **P4 – Store and reduction.** *Accept:* T3. (2026-12-23)
- [x] **P5 – Pane:** settings, plots, lanes, status line, Pause. *Accept:* T8, T9. Then show the pane to the user before P6. (2026-12-23: the user approved the pane.)
- [x] **P6 – Recording and conversion.** *Accept:* T6, T7. (2026-12-23)
- [x] **P7 – Checks on this computer.** *Accept:* T10, T11, T13. (2026-12-24: the user approved the pictures and the frame rate during register readings.)
- [ ] **P8 – Check on the board.** *Accept:* T12. If the board is not available, the spec closes with T12 as an open item. (2026-12-24: open. The SCE-CC that the user has now has no ANA board, so it has no ADC signals.)
- [x] **P9 – Records.** (2026-12-24) README, `CONTEXT.md`, the Guide in the application, `PROTOCOL.md` (a link to the stream protocol), `CHANGELOG.md` under "Unreleased", `REGRESSION.md`, tracker.

## 7. Files

- **New:** `src/backend/stream/` (4 files and `mod.rs`), `src/ui/stream_pane.rs`, `examples/stream_device.rs` (the test device), `tests/stream.rs`.
- **Changed:** `src/backend/mod.rs`, `src/ui/mod.rs` (pane kind, settings, close rule), `src/ui/panes.rs` (only the call of the pane and shared draw helpers), `src/ui/session.rs` (only the handle of the stream), `src/ui/smoke.rs`, `src/ui/tests.rs`, `src/model.rs` (the names of the bits, D6), `tests/native-smoke.sh`, `Cargo.toml` and `Cargo.lock` (`socket2`, and `fs4` for the free disk space, approved 2026-12-23), and the records of P9.
- This folder, with `logs/`.
- `docs/specs/scripts/`: the scripts that other specs can use later (user rule, 2026-12-23). `.gitignore` ignores this name, so add the files with `git add -f`.
- `tests/stream-vectors.json`: the byte vectors for T1 (approved 2026-12-23).

**Rig:** the automatic tests use free local ports, not the rig. The smoke scenes need the emulator ports: ask the orchestrator. T12 needs the board: ask the user.

**Risks:**

- **The stream and the control loop:** a stream loads the CM4 of the board (about 27 % at full rate, from the library changelog). Do not test on the board without permission.
- **The protocol can still change:** it is on a branch. Before P2, compare the document with commit `42e4912` again.
- **An older DSHub cannot read a layout with the new pane kind.** It then starts with default settings (section 8, P9). This is a risk only after a downgrade. The changelog states it.
- **Conflict with the draft spec "Daughter windows have the same functions as the main window":** both change `src/ui/mod.rs`. Do not run them at the same time, or merge the smaller one first.

## 8. Results

### P0 (2026-12-23)

**State:** all measurements are done. R20 does not pass with `egui_plot` lines. It passes with a changed drawing method. The user accepted this change of D2 on 2026-12-23.

**Byte vectors.** `tests/stream-vectors.json` has 31 vectors: 19 from `sim_board` and 12 from `stream_board`. They contain each message kind, all 8 status codes, PICK, MEAN, a gap, 3 dropped packets, a frozen source and a descriptor change. The reference client `test_stream.py` read the fields.

**Receive buffer** (`logs/P0-receive-buffer.txt`, 16 channels at 48 kHz, local network interface):

| Requested | Real size (Linux doubles the value) | Longest pause with no loss | Packets held |
|---|---|---|---|
| 4 MB | 8,388,608 bytes | 1656 ms | about 3650 |
| 208 KB | 425,984 bytes | 84 ms | about 185 |
| 104 KB | 212,992 bytes | 41 ms | about 92 |

**Delay of the receiver** on Tokio during the slowest drawing (`logs/P0-receiver-delay.txt`, `logs/P0-frame-time-columns-repeat.txt`): no packet lost in 7 runs of 12 to 15 s. The longest time between two packets was 13.8 ms. This includes the delay of the sender. In two of the runs, 4 more processes used all processor threads. The proposed limit (the buffer holds two times the longest delay) passes: 1656 ms and 84 ms against 27.6 ms. A real network card can use more memory for each packet, so T12 must measure this again on the board.

**Frame time** (release, 4 plots, 16 traces, 900 columns, new data in each frame; `logs/P0-frame-time.txt`). The full frame is layout, tessellation and paint with the GPU, but not the buffer swap. An empty frame has 3.9 ms (95 %).

| Drawing method | Signal | Paint with GPU, median | Full frame, median | Full frame, 95 % | R20 (< 20 ms) |
|---|---|---|---|---|---|
| `egui_plot` lines, 4 points in each column (D2 now) | noise | 14.8 ms | 29.3 ms | 38.9 ms | fails |
| the same | smooth | 4.3 ms | 17.9 ms | 29.1 ms | fails |
| the same, no soft edges | noise | 13.2 ms | 26.5 ms | 35.7 ms | fails |
| lines, only lowest and highest point | noise | 12.0 ms | 23.6 ms | 27.2 ms | fails |
| **one mesh for each trace, one bar for each column** | noise | 4.8 ms | 11.5 ms | 15.4 ms | passes |
| the same | smooth | 3.3 ms | 10.1 ms | 13.8 ms | passes |

- The mesh method again, with the receiver active: 15.8, 14.1 and 16.3 ms (95 %).
- The highest single frame of the mesh method was 43 ms. That run also saved a picture. The runs with no picture had 22 to 38 ms.
- The 10 ms of section 1.5 was only layout. Tessellation and paint were not in it.
- The test has no axis text, lanes or controls. T8 must measure the real pane.
- Other applications ran at the same time (load 3 to 5).
- `logs/P0-lines-and-columns-*.png` show both methods (left: lines, right: mesh). The shape is the same.

**Change of D2 (accepted 2026-12-23):** the reduction stays the same (first, lowest, highest, last sample of each column). Only the drawing changes:

- **More than 1 sample in a column:** one mesh for each trace. Each column is a bar from the lowest to the highest sample, joined to the column before it, with soft top and bottom edges.
- **1 sample or less in a column:** normal `egui_plot` lines through the samples. This is at most 14,400 points, half of the "lowest and highest" test. T8 must measure it.
- `egui_plot` still draws the axes and the grid, and gives the zoom.

### P2–P4 (2026-12-23)

| Test | Result | Log |
|---|---|---|
| T1 protocol | 5 tests pass: all 31 vectors, each cut length, 200,000 damaged and 200,000 random datagrams | `logs/P2-P4-tests.txt` |
| T2 loss rules | 7 tests pass | the same |
| T3 store | 7 tests pass: columns against a full scan (N = 1 and 10, 6 widths), blocks only, memory limit, Pause | the same |
| T4 states and faults | 16 tests pass with the Rust test device on free local ports | the same |
| T5 `sim_board` | passes: 1,720,304 values are correct (all channels, a mask, PICK 10, MEAN 48), no loss | `logs/P3-T5-sim-board.txt` |

**Speed of the store** (release, 16 channels, `logs/P4-store-speed.txt`): 5.3 ms for each second of stream. The first frame of a view takes 1.6 to 5.4 ms, and each next frame takes less than 0.03 ms, because finished columns stay. The memory after 40 s is 100.8 MB. These numbers are from before the corrections below, which do not change the store.

**Defects found and corrected during the work:**

| Defect | Before | After |
|---|---|---|
| After a burst of 64 datagrams, the receiver read one more and discarded it. | 19 packets lost in 5 bursts (`logs/P3-burst-before-after.txt`) | 0 |
| If the application dropped the stream together with its runtime, UNSUBSCRIBE did not go out, and the device stayed FULL until the lease ended. | `another_host_gets_full_and_can_wait` fails | passes |
| On a slow computer, a reply waited in the receive buffer behind data, and DSHub sent the request again or said "No answer". | 2 of 3 runs fail (`logs/P3-late-reply-before-after.txt`) | 3 of 3 pass |
| After a stop of the receiver of 0.7 s, DSHub subscribed again, although the buffer had all data. | 1 interruption (the same log) | 0 |

The tests passed 32 repeats with 4 copies at the same time (all processor threads full).

**Details that the design did not have:**

- The STATUS request before SUBSCRIBE gives the start values of the device counters.
- RENEW goes out each lease / 4, to be sure of the limit lease / 3.
- A U32 channel keeps the AND and the OR of its samples in place of the lowest and highest. A lane then shows for each bit if it was high, low or changed.
- If the rate or a channel type changes during a stream, the store starts empty. A recording keeps all data.
- If the index goes back, the length of the break comes from the clock of the computer.

### P5 (2026-12-23)

The pane has the settings, the status line, Pause, Follow, the time window, cursors, plots by type and unit, breaks with their cause, flag lanes, and an editor of the flag names. The Profile keeps the names in `metadata.streamFlags`, also in an exported file. `sce-cc-flags.json` has the names for SCE-CC, for one import.

**T8** (release build, 16 channels at 48 kHz, window 950 px, plots 818 px). Full frame = layout, tessellation and paint, with the GPU:

| Time window | Frames/s | Full frame, 95 % | Limit |
|---|---|---|---|
| 100 ms | 24.6–24.8 | 15.4–22.9 ms in 15 runs, 8 runs above 20 ms | no limit in R20 |
| 10 s | 24.8 / 24.8 / 24.7 | 14.0 / 12.5 / 13.7 ms | 20 ms |
| 30 s (15 s of data) | 24.8 / 24.7 | 11.2 / 10.5 ms | 20 ms |
| 10 min (full store, one round) | 24.7 | 14.3 ms | 20 ms |
| Pane behind another tab | 0.1 | – | R22 |

The plots were 818 px wide and not 900 px, because the desktop sets the window size. A width of 900 px is not measured.

**The 100 ms window.** R20 sets the limit for the 10 s window, and that window passes. The 100 ms window is an additional measurement. Its median is 12 to 18 ms, but its 95 % value moves around 20 ms. The new grid is not the cause: the build before it gives the same values. The processor ran at 0.9 to 1.1 GHz of 3.5 GHz in these runs, because the load is low. This is the probable cause, but no run with a fixed clock confirms it. A new frame comes each 40 ms, so 23 ms causes no missed frame.

R21, a Plot of 8 registers at 20 Hz in the main window and the Stream pane in a daughter window, with the emulator (`logs/P5-T8-polling.txt`, medians of 3 rounds):

| Item | No stream | With stream |
|---|---|---|
| Polling rate | 20.00 samples/s | 20.00 samples/s |
| Time between samples, 95 % | 52 ms | 52 ms |
| Layout time of the main window, 95 % | 2.58 ms | 2.59 ms |

The paint time of the main window alone is not measured, because eframe tells only the time of the last frame of any window. In this layout the daughter window draws 27 to 28 frames/s: the notifier of the readings also wakes each window, as before this spec. P7 found a second cause, see there.

R22, DSHub with no stream: 10 ms of processor time in 20 s (0.05 %).

**Checks:** 231 tests pass (`logs/P5-tests.txt`), `cargo fmt --check` and clippy have no messages.

**T9:** passes. The locks during a recording and the refusal to close the pane come with P6.

**Defects found and corrected:**

| Defect | Before | After |
|---|---|---|
| New data asked egui for a frame with no delay, and egui then draws two frames. | 53–57 frames/s (`logs/P5-double-frames-before-after.txt`) | 24.8 frames/s |
| With 25 frames/s, the frame time in the 100 ms and 10 s windows needed more than 20 ms. The values beside the names now change 5 times each second, and a tall bar has no soft edges. | 95 %: 26.2 ms (100 ms), 20.7 ms (10 s), one round (`logs/P5-T8-frame-time.txt`) | 100 ms: 15.4–22.9 ms (15 runs). 10 s: 12.5–14.0 ms (3 runs). The two changes are not measured separately. |
| The marker of the pointer was late in the other plots, and the values disappeared. | seen in the first pictures | the pane keeps the place of the pointer and not its time |
| The Y axis of a low plot had one value only. | steps of 1 and 10 | steps of 1, 2 and 5 |

**Network:** at 11:18, the first start of the application for a picture sent the normal discovery broadcast of DSHub on the local network, one time. All other runs are in a network namespace with only the local interface.

**Scripts:** `pane_frame_time.py` (T8), `polling_with_stream.py` (R21, needs the rig), `show_pane.sh` (shows the pane with the test device).

### P6 (2026-12-23)

`record.rs` has the writer thread, the two formats and the conversion. The receiver gives each datagram to a queue and never waits. A direct CSV and a conversion use the same code. The pane has "Record", "Stop recording" and "Convert to CSV", with the time, the size, the free space and the packets that are not recorded.

**T6:** 7 tests in `tests/stream.rs` pass:

| Case | Result |
|---|---|
| Raw file with a loss, a gap, a new scale and a new subscription | The test reads the bytes itself. Each value of the CSV agrees with the device, and each jump of the index agrees with a fault. |
| Direct CSV of the same datagrams | The same bytes as the conversion |
| Slow disk (600 ms for each write, small queue) | More than 4000 packets are counted as not recorded. The stream has no loss and no interruption. |
| Less than 1 GB free, a write error, a file that exists | The recording stops with a message. The stream has no loss. The file that exists stays as it is. |
| Damaged end of a raw file | All complete records are in the CSV, and the pane tells it |
| Cancel | No CSV stays |
| Two changes before one reply, a new rate, a new subscription | Cells with no known scale are empty. A new rate starts a new file. |

One more check from the work: if the pane is behind another tab when a recording stops with an error, DSHub also shows a toast.

**T9, rest:** `a_recording_locks_the_settings_and_the_pane` passes.

**T7** (release build, `record_load.py`, DSHub draws and records 16 channels at 48 kHz; the script reads the file with its own code):

| Run | Packets | Lost packets, missing frames | File | Memory | CPU |
|---|---|---|---|---|---|
| 10 min | 1,319,763 | 0, 0 | 1.9 GB | 189 → 233 MB | 39 % of one core |
| 20 min | 2,618,016 | 0, 0 | 3.8 GB | 238 MB at 10 min, 238 MB at 20 min (highest 243 MB) | 40 % of one core |

In the 10-minute run, the memory still grew, because the store keeps blocks for 10 minutes. The 20-minute run shows that it is level after that. The files are deleted. Logs: `logs/P6-T7-10-minutes.txt`, `logs/P6-T7-20-minutes.txt`. After these runs, only two changes for clippy with no effect on the function went into the code.

**Checks:** 239 tests pass (`logs/P6-tests.txt`), `cargo fmt --check` and clippy have no messages. Not checked: the file dialog of "Convert a raw file to CSV…" (a test cannot use the dialog of the system), Windows and macOS.

**Direct CSV**, 40 s: no missing frame, 8.0 MB/s, 168 bytes for each frame, and 51 % of one core (`logs/P6-csv-40-s.txt`).

### P7 (2026-12-24)

All runs of DSHub are in a network namespace with only the local interface.

**T10:** `tests/native-smoke.sh` has the new scenes `stream` and `stream-light`, with the test device on a free local port. All 20 scenes pass, and the user approved the pictures. `logs/P7-T10/` has the two stream scenes. The two stream scenes ran again after the correction below.

**T11** (`hidden_window.py`, one run, before the correction below, `logs/P7-T11-hidden-window.txt`). The Stream pane is in a daughter window, and the main window has a Plot at 20 Hz:

| Phase | Main window | Stream pane | Longest time between frames of the pane |
|---|---|---|---|
| Main window shown, 10 s | 20.0 frames/s | 41.1 frames/s | 61 ms |
| Main window hidden, 60 s | 0 | 45.1 frames/s | 47 ms |
| Main window shown again, 10 s | 20.0 frames/s | 29.7 frames/s | 46 ms |

The recording of 83 s has 181,731 packets, no lost packet and no missing frame. The picture of the pane shows no gap (`logs/P7-T11-daughter.png`).

**T13:**

| Check | Result |
|---|---|
| Emulator test, conformance test | pass |
| `cargo deny` (all checks) | advisories, bans, licences and sources are correct |
| Hidden-window test t1 | The daughter window draws at 20.1 frames/s while the main window is hidden. |
| Hidden-window test t3 (150 s hidden) | 3217 samples for each register (expected 3216), largest gap 0.07 s. A build ran for a short time during this test. |

**Defect found and corrected:** T11 showed 45 frames/s, more than the 25 of R20. The cause was in the pane. It calculated the place of the pointer from the moving time axis, and the rounding changed in each frame. Thus a still pointer on a plot looked like a moving pointer, and the pane asked for one more frame. The place now comes from the screen. Test `a_still_pointer_over_a_stream_plot_asks_for_no_frame`: 14, 23 and 22 extra frames of 50 before, 0 after, in 3 runs each (`logs/P7-still-pointer-before-after.txt`).

**The readings also wake the pane.** A window with the Stream pane and 15 registers at 20 Hz, 10 s time window, two rounds (`logs/P7-frame-time-with-polling.txt`):

| Readings | Still pointer on a plot | Frames/s before | Frames/s after | Full frame after, median | Full frame after, 95 % |
|---|---|---|---|---|---|
| no | no | 24.8 / 24.6 | 24.5 / 24.8 | 13.9 / 13.0 ms | 23.9 / 17.8 ms |
| no | yes | 34.8 / 38.4 | 24.6 / 24.6 | 13.5 / 14.7 ms | 18.3 / 26.6 ms |
| yes | no | 31.9 / 30.9 | 34.6 / 31.8 | 12.2 / 13.5 ms | 24.4 / 26.0 ms |
| yes | yes | 36.8 / 36.1 | 30.8 / 34.1 | 14.9 / 14.7 ms | 32.1 / 18.9 ms |

With readings, 31 to 35 frames/s stay after the correction. The notifier of the readings wakes each window, from before this spec (`src/ui/mod.rs`, `DATA_REPAINT`). With no stream, the same daughter window draws 20 frames/s (`logs/P5-T8-polling.txt`). This spec does not change the notifier. The user accepted this rate on 2026-12-24. These windows also draw a Registers pane, so their frame times are not a check of R20.

**R20 with the final build**, Stream pane alone, 10 s window, 9 runs of 15 s (`logs/P7-frame-time-final.txt`):

| Still pointer on a plot | Frames/s | Full frame, 95 % |
|---|---|---|
| no (4 runs) | 24.7 | 15.9, 15.6, 14.4, 17.3 ms |
| yes (5 runs) | 24.7 in 4 runs, 25.5 in one run | 15.5, 23.4, 15.7, 22.0, 17.6 ms |

Two of the runs with a pointer are above the limit of 20 ms. The cause is not known. A new frame comes each 40 ms, so 23 ms causes no missed frame. The user approved P7 with this result.

**R22:**

| Item | Result |
|---|---|
| Pane behind another tab | 0.1 frames/s. One frame came in 15 s: layout 0.7 ms, full frame 6.4 ms. |
| Processor time with no stream, master `2db3784` | 0.016 % (median of 3 rounds of 20 s: 3.2, 109.0 and 3.1 ms) |
| Processor time with no stream, this branch | 0.016 % (3.1, 3.1 and 3.4 ms) |

The two programs ran at the same time (`idle_cpu.py`, `logs/P7-idle-cpu.txt`). The branch ignored the real pointer, and master did not, so the 109 ms can come from the pointer. The value of 0.05 % in P5 was one step of the 10 ms clock that the first measurement used.

**Checks with the final code:** 240 tests pass (`logs/P7-tests.txt`), `cargo fmt --check` and clippy have no messages. The emulator test, the conformance test and the two stream scenes ran again. T11, t1 and t3 did not run again after the correction, because the user approved one run of each.

**For the orchestrator:** `redraw_test.py` of the spec daughter-window-redraw stops if a window is on a special workspace of Hyprland 0.57, because such a workspace has no number. That file is not in section 7, so it is not changed. `hidden_window_regression.sh` goes around the problem.

**Scripts:** `hidden_window.py` (T11), `hidden_window_regression.sh` (t1 and t3), `idle_cpu.py` (R22), `check_raw.py` (the reader for `.dsraw` files). `pane_frame_time.py` can now also set a still pointer and poll registers.

### P9 (2026-12-24)

README, `CONTEXT.md`, `PROTOCOL.md`, `CHANGELOG.md`, `REGRESSION.md`, the Guide in the application and the tracker describe the Stream pane.

**Scripts:** all scripts of this spec and `sce-cc-flags.json` are now in `docs/specs/scripts/`, because later specs use them. The smoke scene reads the JSON file at build time, so it must not move to `Done` with this folder.

**A layout with a Stream pane in 0.3.10** (build of `2db3784`, temporary settings): the old version starts with default preferences and layouts. It keeps the settings that it cannot read as `dshub-native-v1-unreadable-….ron`. The Profiles stay.

### Open items

| Item | What is necessary |
|---|---|
| **T12:** describe, 16 channels at the full rate for 10 min, a range change, VOUT against its register | An SCE-CC with an ANA board, the permission of the user, and the board from the SCE-CC firmware orchestrator |
| The file dialog of "Convert a raw file to CSV…" | One check by hand. The conversion itself is tested. |
| Windows and macOS | One check by hand on each. The CI only builds and tests there. |
| R20 with a still pointer on a plot | 2 of 5 runs were above 20 ms (22.0 and 23.4 ms). The cause is not known. The user approved P7 with this result. |
| T11, t1 and t3 with the final code | One run of each, before the correction of the pointer. The correction only removes frames. Ask the user before a new run. |
