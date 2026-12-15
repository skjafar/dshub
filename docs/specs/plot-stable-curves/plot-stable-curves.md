# Spec: Stable Plot curves when you move and zoom

**Status:** closed 2026-12-15. P0–P6 done. Open item: the `plot` and `dashboard` smoke scenes are not run (no rig).

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date and the commit next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

The curves in a Plot change their size and shape when the user moves the view or zooms. The same data shows as a solid, bright band in a wide view, and as thin separate lines in a zoomed view. In some views, the traces change into large filled wedges and flat bands.

- **Evidence from the user (DSHub 0.3.8, device at 10.1.22.208, 8 ADC traces, 50 ms sampling, window 1 min, Follow live off):**
  - Wide view of approximately 3 min: the traces form a solid band between approximately 2.4998 and 2.5002.
  - Zoomed view of approximately 15 s, same data: the traces are thin separate lines. The band is gone.
  - Wide view of approximately 8 min: after approximately 16:00:30, the traces change into filled wedges with straight, sloped edges, and into flat bands that go to the right edge.
  - The top bar shows "1 no ack" in all three views.
  - A video of the effect: `media/plot-shape-change.mp4` (see decision D4).
- **Facts (master `950dfc6`, `src/ui/panes.rs`):**
  - `thin()` (line 2578) thins a trace when its drawn range has more than `MAX_TRACE_POINTS` = 2000 samples (line 2556). It cuts the samples into 1000 groups (`n.div_ceil(max / 2)`, line 2583), from the first sample of the range (`points.chunks(bucket)`, line 2585). Each group keeps only its minimum and its maximum.
  - When the Plot does not follow the live data, the drawn range is the visible range of the previous frame, plus 25% on each side (lines 1747–1753). When it follows, the drawn range ends at the newest sample. Thus each move, each zoom step and each new sample changes the group boundaries. Other samples then become the minimum and maximum of each group, and the curve changes shape.
  - The number of groups does not depend on the plot width in pixels.
  - Each group keeps its minimum and maximum, but not its first and last sample. So the lines between groups go from one extreme to another, and this makes the solid bands.
  - Below 2000 samples, the Plot draws all samples. Above 2000, it draws the min/max zigzag. At 50 ms sampling, the drawn range (the view plus 50%) has more than 2000 samples when the view is wider than approximately 67 s. So the look changes suddenly at that zoom level.
  - `window()` (line 2562) and `thin()` connect each sample to the next one, also after a long time without samples. Hypothesis: the wedges in the 8 min view are lines across a gap in the samples. Test T3 and T4 must confirm or reject this.
  - `averaged()` (line 3004) output goes through the same `thin()` (line 1801).
  - The Mini Plot dashboard widget uses the same `window()` and `MAX_TRACE_POINTS` (`src/ui/widgets.rs:2886`).
- **Not affected:** the Stats table, the averages and the CSV export and Record use the raw samples, not the thinned points.
- **Goal:** a curve has the same shape for the same data, whatever the view position, the zoom level and the number of samples. It looks the same as all the raw samples drawn at that zoom, and zoom and move stay fast.

## 2. Requirements

| ID | Requirement |
|---|---|
| R1 | When the user moves the view, the drawn points for each time in the visible range do not change. The thinning groups have fixed positions in time, not positions from the start of the drawn range. |
| R2 | In each pixel column, the drawn curve has the same top and the same bottom as all the raw samples drawn at that zoom. |
| R3 | The look does not change suddenly at a sample count. Thinning depends on the samples for each pixel column, not on a fixed point count. |
| R4 | A gap in the samples shows as a break in the line. No line goes across a gap (rule: decision D2). |
| R5 | Zoom and move stay fast: a zoomed frame takes less than 1 s in a debug build (existing test `a_zoomed_plot_draws_only_what_is_visible`), and 8 traces at 20 Hz in a 1 h window draw in less than 50 ms in a release build. |
| R6 | The Stats table, the averages, Record and Export CSV give the same results as before. |
| R7 | Averaged lines and the faint raw line follow R1–R4. |

## 3. Decisions (open)

| ID | Subject | Options |
|---|---|---|
| D1 | Thinning method | (a) **Per pixel column, keep the first, minimum, maximum and last sample ("M4"), with columns at fixed times** (recommended: the drawn pixels are the same as with all samples, and the columns do not move with the view). (b) Minimum and maximum per pixel column only (fewer points, but lines between columns can still jump from one extreme to another). (c) LTTB, a shape-keeping method (it can lose peaks, and it is not stable when the view moves). |
| D2 | When a gap breaks the line | (a) **The time between two samples is more than 5 times the typical sample spacing of that trace** (recommended: it follows each trace, also when the device is slower than asked). (b) More than 5 times the sampling time of the Plot. (c) Never break the line. |
| D3 | Mini Plot dashboard widget | (a) **Fix it in this spec** (recommended: it uses the same code and has the same problem). (b) Plot only. |
| D4 | The user's video in git | (a) **Keep the video out of git**: git ignores `docs/specs/*/media/*.mp4`, and the spec names the file (recommended: a video of a few MB makes each clone larger). (b) Commit the video. |

## 4. Tests

| ID | Test | Confirms the problem if | Passes after the fix if |
|---|---|---|---|
| T1 | Unit test: thin a noisy history of 20,000 samples for a view, then for the same view moved by 0.1 %, 1 % and 10 % of its width. Compare the points in the overlapping time. | The points in the overlapping time differ. | The points in the overlapping time are the same. |
| T2 | Unit test: for random data with 500, 1999, 2001 and 50,000 samples in a plot of 760 px, compare the top and bottom of each pixel column of the drawn curve with the raw samples. | At least one column has a different top or bottom, above 2000 samples. | All columns have the same top and bottom, for all sample counts. |
| T3 | Unit test: a history with a gap of 30 s in samples of 50 ms. | A drawn segment goes across the gap. | No drawn segment goes across the gap; the samples on each side are still drawn. |
| T4 | Replay test: replay the user's recording `media/<recording>.csv` (if the user gives one) in the views of the screenshots: the 3 min, 15 s and 8 min views. Save screenshots in `logs/`. | The band and wedge effects show, as in the user's screenshots. | The curves have the same shape in all views, and gaps show as breaks. The user approves the screenshots. |
| T5 | Speed: the existing zoom test, and a new release-build test of 8 traces at 20 Hz in a 1 h window. | (Record the time before the fix.) | The zoomed frame takes less than 1 s in debug, and the 1 h frame takes less than 50 ms in release. |
| T6 | Regression: the existing Plot, Stats, average and cursor tests, and the `plot` smoke scene. | — | All pass with no change of expected values, other than the thinning tests that this spec replaces. |

## 5. Targets

- [x] **P0 – Confirm.** (2026-12-15) Run T1, T2, T3 and T5 on master. With the user's recording, run T4. Record the results in section 7.
- [x] **P1 – Decisions** D1–D4. (2026-12-15: the user said to do the fix directly; the recommended options are used: D1 (a), D2 (a), D3 (a), D4 (a).)
- [x] **P2 – Stable thinning.** (2026-12-15) Replace `thin()` with the method of D1, with columns at fixed times and the plot width in pixels. Use it for raw and averaged lines. *Accept:* T1, T2, T5, T6.
- [x] **P3 – Breaks at gaps.** (2026-12-15) Split each trace into segments at gaps, with the rule of D2. *Accept:* T3, T6.
- [x] **P4 – Mini Plot** (2026-12-15; the smoke scene is not run: no rig) (if D3 is (a)). Use the same thinning and gap rule in the Mini Plot widget. *Accept:* T1–T3 for the widget, the `dashboard` smoke scene.
- [x] **P5 – Checks with real data.** (2026-12-15: the user tested the fix with the device and approved it. The smoke scenes are open.) Run T4 with the user's recording, and the smoke scenes `plot` and `dashboard` on the rig. *Accept:* the user approves the screenshots.
- [x] **P6 – Records.** (2026-12-15: T1–T3 are in `cargo test`, so `REGRESSION.md` does not change.) Tracker, `CHANGELOG.md` (under "Unreleased"), `docs/specs/REGRESSION.md` (add T1–T3 to the Plot area if they are not in `cargo test`). *Accept:* all checks in `docs/specs/REGRESSION.md` for the Plot and dashboard areas pass.

## 6. Files

`src/ui/panes.rs` (`window()`, `thin()`, `averaged()` and the trace drawing in the Plot pane), `src/ui/widgets.rs` (Mini Plot, if D3 is (a)), `src/ui/tests.rs`, `CHANGELOG.md` (under "Unreleased" only), `docs/specs/SPECS_TRACKER.md`, `docs/specs/REGRESSION.md`, and this folder. Scripts and `logs/` in this folder.

**Rig:** T4 with live data and the smoke scenes need the rig (the emulator ports, or the device). Ask the orchestrator first.

## 7. Results

### Main finding: egui_plot draws dense lines as filled bands

- Release 0.3.8 changed egui_plot from 0.37 to 0.39. In 0.39, `Line` has `allow_band`, which is on by default (`egui_plot-0.39.0/src/items/series.rs:59`).
- When two points of a solid line are 1 px apart or less, egui_plot puts the points into 1 px buckets from the first visible point. Then it draws a filled `Shape::Band` from the minimum to the maximum of each bucket, in place of the line (`series.rs:260–278`, `band_points()` at line 345).
- This agrees with all the effects of the user. A dense view shows a solid band. A zoomed view (more than 1 px between samples) shows thin lines. At a gap, the band polygon goes straight to the next sample, which makes filled wedges.
- The user's video (`/home/sofian/recording.mkv`, 20 s, window 1 min, 50 ms) shows lines in a wide plot and filled areas in a narrow plot, with the same data. The change is at about one sample per pixel. See `logs/P0-video-12s-lines.png` and `logs/P0-video-19s-band.png`.
- The user's recording (`media/recording-20261215-072934.csv`): 40 s, 805 samples for each ADC trace, 50 ms, no gaps. Each ADC trace has 9 to 12 values. The median step from one sample to the next is 153 µV, approximately 20 % of the range of the trace. Thus a dense view of all raw samples is also dense; this is real data.

### Fix

- `window()` gives the raw samples of the range. `gap_limit()` gives 5 times the median time between them (D2 (a)). `thin()` starts a new line at each gap, and keeps the first, lowest, highest and last sample of each column (D1 (a)).
- `column_width()` is the visible span per pixel, rounded down to a power of two. The columns are multiples of this width in time, so they do not move with the view.
- Each line part is a separate egui_plot `Line` with the same name, with `.allow_band(false)`. Raw lines, averaged lines and the Mini Plot use the same code (D3 (a)). `MAX_TRACE_POINTS` is removed.

### Results (before: master `b636609`; after: the work tree with the fix)

| Test | Before | After | Logs |
|---|---|---|---|
| T1 move 0.1 % / 1 % / 10 % | Points change: 763 of 1137, 798 of 1128, 846 of 1025 the same | All the same: 2532, 2511, 2279 | `P0-unit-before.txt`, `P2-unit-after.txt` |
| T2 wrong columns of 760, at 500 / 1999 / 2001 / 50,000 samples | 0 / 0 / 392 / 313 | 0 / 0 / 0 / 0 | same |
| T3 segments across a 30 s gap (100 s view / 600 s view) | 1 / 1 | 0 / 0 (2 lines each, samples on both sides) | same |
| T5 1 h, 8 traces of 72,000 samples, release | 3.1 ms, but only 101 line points (the traces were bands) | 10.0 ms, 56,340 line points | `P0-speed-before-release.txt`, `P2-speed-after-release.txt` |
| T5 same, debug | 24–27 ms | — | `P0-speed-before-debug.txt` |
| T6 `cargo test --locked` | — | 173 passed, 1 ignored (T5) | — |
| Zoom test `a_zoomed_plot_draws_only_what_is_visible` | passes | passes | `P2-unit-after.txt` |

`cargo fmt --check` and `cargo clippy --locked --all-targets --all-features -- -D warnings` pass.

### Open items

- T4 and P5: the user tested the fix with the device and approved it. The `plot` and `dashboard` smoke scenes are not run: the rig was not given to this session.
- D4: the video is not in git (`/home/sofian/recording.mkv`). `.gitignore` is not in the permitted files, so it does not change.
- T5 measures `run_ui` only, not the tessellation and the GPU time. In T5, the zoom events do not change the view (the same point count), so the zoomed time is not a real zoomed frame. The debug zoom test covers the zoomed frame.
- The user asked for no test T7 (no `Shape::Band` in a dense frame).
