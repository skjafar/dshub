# Spec tracker

The rules for this file are in the "Spec orchestration" section of `CLAUDE.md`.

## Overview

| Spec | Status | Created | Implemented | Main result |
|---|---|---|---|---|
| [Adapt DSHub to datastream library 0.5.1.0](Done/datastream-0-5-1/datastream-0-5-1.md) | Closed | 2026-12-29 | 2027-01-01 | DSHub works with the new ports and the Control rules of library 0.5; the details of the stream test on an SCE-CC are not recorded |
| [Dashboards for the terminal](tui-dashboards/tui-dashboards.md) | Draft | 2026-12-30 | — | — |
| [DSHub in the terminal (`dshub-tui`)](Done/tui/tui.md) | Closed | 2026-12-26 | 2026-12-30 | `dshub-tui` monitors and controls a device over SSH with 11 MB of memory (DSHub 79.5 MB); the look of the screens on Windows and macOS is open |
| [Stream pane](Done/stream-pane/stream-pane.md) | Closed | 2026-12-23 | 2026-12-24 | DSHub plots and records 16 channels at 48 kHz with no loss; the check on the SCE-CC board (T12) is open |
| [Daughter windows have the same functions as the main window](daughter-window-functions/daughter-window-functions.md) | Draft | 2026-12-22 | — | — |
| [Daughter windows draw when the main window is hidden](Done/daughter-window-redraw/daughter-window-redraw.md) | Done | 2026-12-16 | 2026-12-20 | A daughter draws at 20 frames/s with the main window hidden; no Plot gaps |
| [Stable Plot curves](Done/plot-stable-curves/plot-stable-curves.md) | Done | 2026-12-15 | 2026-12-15 | No filled bands; curves stay the same when the view moves |

## Draft specs

- **Dashboards for the terminal (Draft):** compact dashboards for `dshub-tui` in text files, because the DSHub dashboards need 38 to 104 rows and a terminal shows 24. The datastream spec is merged, so it can start. Decisions D1–D6 wait for the user.
- **Daughter windows have the same functions as the main window (Draft):** save the daughter size on Wayland, and make the shortcuts, the toasts and "Plot" work in a daughter window. Decisions D1–D6 wait for the user.

## Active specs

None.

## Done specs

- **Adapt DSHub to datastream library 0.5.1.0 (Closed):** DSHub and `dshub-tui` find and control devices with library 0.5.0.0 or later. They release Control, show who has it, and show the reason of a refused value.
  - Scan and connection with no port: no device with library 0.5.1.0 found → found on the new default ports, which the user can edit.
  - Control at the end of the program: it stayed in the device → released in approximately 130 ms on an SCE-CC, on TCP and UDP.
  - Scan behind a firewall: 0 devices → the board is found, with a query of all addresses after a question.
  - Rules of the library: 21 of 21 tests pass in isolated networks, with no rig.
  - Open: the duration, the firmware version and the `skipped` value of the stream test on an SCE-CC (T16). The user reported no losses.

- **DSHub in the terminal (Closed):** `dshub-tui` is DSHub in a terminal, and each DSHub package installs it. It has the same backend, Profiles and safety rules as DSHub. The parts with no user interface are now in `dshub-core`.
  - The task with four plots of 10 min: 79.5 → 10.9 MB of memory, and 14 → 3 % of one core.
  - Program size: 24 MB → 5.8 MB, one static file with no library and no graphics.
  - A key over SSH with 200 ms and 128 kbit/s: up to 11.6 s in the first prototype → 0.26 s (median).
  - Stream of 16 channels at 48 kHz for 10 min with a recording: 0 of 1.3 million packets lost.
  - Each end of the program (key, signal, lost terminal) gives a complete recording.
  - A stream from a real SCE-CC had no losses (report of the user), and the checks on ARM64 hardware pass.
  - Open: the look of the screens on Windows and macOS, signatures for Windows and macOS, and the cause of one loss of 0.17 s in a run of 20 min.

- **Stream pane (Closed):** a dockable pane receives the fast UDP stream of a datastream device, plots it by type and unit, shows each loss with its cause, and records the full data as raw or CSV.
  - Sample rate in DSHub: some tens of samples/s (register polling) → 48,000 samples/s on 16 channels.
  - 20 min with a recording: 2,618,016 packets, 0 lost, memory level at 238 MB.
  - Drawing in the 10 s window: 25 frames/s, 95 % frame time 14 to 18 ms in 7 of 9 runs (limit 20 ms), 22 and 23 ms in 2 runs.
  - The polling rate of the other panes (20.00 samples/s) and the idle processor time (0.016 %) do not change.
  - Open: T12 on an SCE-CC with an ANA board; the file dialog for a raw file; a check by hand on Windows and macOS; the cause of the 2 slow runs.

- **Daughter windows draw when the main window is hidden (Done):** on Wayland, the daughters drew only in a frame of the main window, so a hidden main window stopped them. Each daughter is now a deferred viewport with its own frame, and the data intake runs in `App::logic`.
  - Hyprland T1, shown daughter with the main window hidden: 0 → 23.4 frames/s.
  - T3, main window hidden 150 s: one 25.7 s gap in each Plot trace and a full 20,000-event queue → no gap, largest drain 9 events.
  - XWayland T2, main pass with a hidden daughter: 985 ms → 2.6 ms.
  - Live CPU with the same window sizes: 25.1 % → 25.5 %. Pass time of all windows: +2 %. Idle: 0 % → 0 %.
  - Regression smoke scenes, the emulator and conformance tests pass.

- **Stable Plot curves (Done):** egui_plot 0.39 filled dense lines as bands, and the DSHub thinning moved with the view. The fix turns off the bands, thins in fixed pixel columns (first, lowest, highest, last sample) and breaks lines at gaps, also in the Mini Plot.
  - Points that stay the same when the view moves by 0.1 %, 1 %, 10 %: 763 of 1137, 798 of 1128, 846 of 1025 → all.
  - Pixel columns with a wrong top or bottom, at 2001 and 50,000 samples: 392 and 313 of 760 → 0.
  - Line segments across a 30 s gap: 1 → 0.
  - 1 h, 8 traces of 72,000 samples, release: 3.1 ms as bands → 10.0 ms as true lines.
  - The `plot` and `dashboard` smoke scenes pass.
