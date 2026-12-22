# Spec: Daughter windows keep drawing when the main window is hidden

**Status:** done 2026-12-20 (active 2026-12-16, draft 2026-12-16). Base: master `daddcfa`.

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date and the commit next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

A daughter window stops when the main window is not shown. The daughter window stays on the screen, but its content does not change. When the main window is shown again, the daughter window continues.

- **Evidence from the user (DSHub 0.3.9, Hyprland, two monitors):**
  - The main window is on monitor 1. A daughter window with a Plot is on monitor 2.
  - The user changes the workspace so that the main window is not shown, and the daughter Plot is still shown.
  - The daughter Plot stops. It looks like a hang.
  - When the user shows the workspace of the main window again, the daughter Plot continues.
- **Facts (master `daddcfa`):**
  - DSHub draws each daughter window as an immediate viewport: `ctx.show_viewport_immediate` in `Desktop::ui` (`src/ui/mod.rs:2344`). An immediate viewport has no frame of its own. It draws only during a frame of its parent, the main window.
  - A daughter window can ask for a frame, but eframe sends that request to the parent (`eframe-0.38.0/src/native/glow_integration.rs:661`, `EventResult::RepaintNext(parent)`).
  - On Wayland, winit gives `RedrawRequested` only after the compositor sends a frame callback (`winit-0.30.13/src/platform_impl/linux/wayland/window/state.rs`, `FrameCallbackState`). Hyprland sends no frame callbacks to a window on a workspace that is not shown.
  - When `RedrawRequested` does not come in 250 ms, eframe runs only `App::logic` for that window, with no egui pass and no paint (`eframe-0.38.0/src/native/run.rs`, `MISSED_REDRAW_TIMEOUT`, `PassMode::LogicOnly`).
  - DSHub does not implement `App::logic`. All work is in `Desktop::ui`:
    - `session.drain()` (`src/ui/mod.rs:2142`) takes readings and events from the backend.
    - `session.sync()` (`src/ui/mod.rs:2490`) sends the changed subscriptions and keeps only the Plot histories that a pane asked for in this frame.
    - The daughter windows, the toasts, autosave and the requests to move, add and close panes.
  - Hypothesis H1: while the main window is hidden, the readings stay in the backend and are not added to the Plot histories. When the main window is shown again, the history of that time is missing or arrives at one time. P0 must confirm or reject this.
  - Hypothesis H2: the backend keeps the readings in a queue with no limit while the main window is hidden, so memory increases. P0 must confirm or reject this.
  - The vsync setting in `src/main.rs` is not the cause. It prevents a different hang (a blocked buffer swap on a hidden window).
  - Other platforms: on Windows and X11, eframe paints windows that are minimized or not visible directly (`run.rs`, `is_invisible_or_minimized`). P0 must record the behaviour on X11 (`WAYLAND_DISPLAY` not set) for comparison.
- **Goal:** each window that the compositor shows draws its live data, whatever the state of the other windows. The data intake does not depend on a visible window. Performance and all current functions stay the same.

## 2. Requirements

| ID | Requirement |
|---|---|
| R1 | A daughter window that the compositor shows draws new data at its normal rate while the main window is hidden (workspace not shown, or a fullscreen window over it). |
| R2 | The main window that is shown draws new data while all daughter windows are hidden. |
| R3 | The data intake (`drain`), the subscriptions and the Plot histories continue while a window is hidden. When the window is shown again, its Plots show the full history, with no gap that the device data does not have. |
| R4 | The backend queue does not increase with no limit while a window is hidden. |
| R5 | A hidden window does no egui pass and no paint, unless the eframe rules for hidden windows ask for one. No busy loop (see egui issue 8326). |
| R6 | Performance stays the same or better: frame time of each window, CPU use when idle and when live, and the number of frames for each second. The limits are in section 4, T5. |
| R7 | All functions of daughter windows stay the same. See the list in section 2.1. |
| R8 | The rules in `CLAUDE.md` stay true: one shared live session for all windows, no network I/O on the drawing thread, read-only system registers, Control for writes, refusal and unknown-outcome states, drifted bindings. |
| R9 | The behaviour on X11 and Windows does not become worse. |

### 2.1 Functions of daughter windows to keep

1. Each daughter window has the device state strip, its own dock and its own title with the device and Profile name.
2. Drag of a tab to another window, to the main window and to a new window (`PaneRequest`, `moved`).
3. A close of a daughter window returns its panes to the main window.
4. Window size and position are saved with the layout. A window on a monitor that is gone moves next to the main window.
5. Confirmation dialogs (`confirm_modal`), toasts, keyboard shortcuts, the command palette and `/` search behave the same in each window.
6. Plot screenshots (`save_plot_shots`) and the "Add to Plot" request (`PaneRequest::Plot`).
7. Autosave: `touched` is set by edits and geometry changes in each window, and an idle application writes nothing.
8. Hold, cursor and zoom state of a Plot in one window do not change a Plot in another window.

## 3. Decisions

**Selected by the user on 2026-12-17:** D1 = C1 (deferred daughter windows) with C2 (data intake in `App::logic`). D2 = (a). D3 = (a). D4 = (a).

| ID | Subject | Options |
|---|---|---|
| D1 | The method | The result of P1. The candidates are in section 3.1. The spec session compares them with numbers and recommends one. The user selects. |
| D2 | Data while all windows are hidden | (a) **Keep the subscriptions and the histories of the panes of the last frame of each window** (recommended: the Plot has no gap when the user shows it again). (b) Stop the subscriptions of hidden windows (less device traffic, but gaps in the Plots). |
| D3 | Changes to eframe | (a) **No fork or patch of eframe** (recommended: no maintenance cost at each egui update). (b) A `[patch]` of eframe, and a pull request upstream. Select (b) only if P1 shows that no other method meets R1–R7. |
| D4 | Test on the user's desktop | The Hyprland tests move a window to a workspace that is not shown, with `hyprctl`. (a) **The spec session asks the user before each run** (recommended). (b) The tests run in a nested Hyprland or a headless compositor, if P1 finds a reliable one. |

### 3.1 Candidates for P1

- **C1 – Deferred viewports.** Draw each daughter window with `show_viewport_deferred`. Each window then has its own frame, so the compositor paces each window by itself.
  - The callback must be `Send + Sync + 'static`, so it cannot borrow `Desktop`. The shared state (session, layout, Profiles, preferences, the pane requests) goes in `Arc<Mutex<…>>` or a similar type.
  - Each window must apply its own pane requests (move, add, close), because the main window may not draw.
  - The subscriptions and the wanted histories come from a pass of each window. `sync()` must merge the sets of all windows, and keep the set of a hidden window (D2).
  - Questions for P1: lock scope and cost; which state each window must own; whether a modal or a toast in one window blocks another; the order of frames between windows.
- **C2 – Data work in `App::logic`.** Move `drain()`, `sync()` and the work that needs no `Ui` into `logic`, which runs while a window is hidden.
  - This meets R3 and R4, but not R1 alone. It can join C1 or C3.
- **C3 – A frame host other than the main window.** Keep the immediate viewports, but find a way to run the egui pass of the main window when it gets no frame callback, with no paint of the main window. For example: run the pass from `logic`, or from the frame of a visible daughter window.
  - P1 must find if egui 0.38 and eframe 0.38 permit this with no patch. If not, this candidate needs D3 (b).
- **C4 – Other.** A method that P1 finds, for example a newer eframe or winit version, or a compositor setting. A compositor setting alone is not a fix, because users of DSHub use other compositors. Record it as a workaround only.

For each candidate, P1 records: R1–R9 met or not, the size of the change (files and lines), the risk to each function in section 2.1, the performance numbers of T5, and the work at the next egui update.

## 4. Tests

| ID | Test | Confirms the problem if | Passes after the fix if |
|---|---|---|---|
| T1 | Hyprland test (script in this folder): start DSHub with the emulator and a daughter Plot on a visible workspace. Move the main window to a workspace that is not shown (`hyprctl dispatch movetoworkspacesilent`). Count the frames of the daughter window for 10 s (a debug counter or a log line), and take two screenshots of the daughter window (`grim`) 5 s apart. Move the main window back. | The daughter window has 0 frames, and the two screenshots are the same. | The daughter window has frames at its normal rate, and the Plot moves between the screenshots. |
| T2 | The same as T1, but hide all daughter windows and keep the main window shown. | (Record the result on master.) | The main window draws at its normal rate. |
| T3 | History test: run T1 for 60 s with a Plot in the main window. Show the main window again. Compare the history of the main Plot with the emulator samples of that time. Also record the backend queue length or the memory of the process. | The main Plot has a gap or a sudden step, or the queue and memory increase for the full time. | No gap that the emulator data does not have, and the queue and memory stay level. |
| T4 | Unit tests for the new structure (for example: requests of a daughter window applied with no main frame; the subscription set merged from all windows, with D2). | — | All pass. |
| T5 | Performance, release build, main window and two daughter windows, 8 traces at 20 Hz, 1 h Plot window: frame time of each window (median and 95th percentile), CPU use when idle (not connected) and when live, frames for each second. Measure on master first. | (Record the numbers on master.) | Frame times not more than 10 % higher than master. Idle CPU not higher than master. No window draws more than the eframe limit when nothing changes. |
| T6 | Functions of section 2.1: the existing tests (for example `save_and_restore_preserves_native_layout_profiles_and_windows`, `a_hold_in_one_window_is_not_reset_by_another`) and a manual check list in this folder, done by the user. | — | All pass. The user approves the check list. |
| T7 | Regression: the checks in `docs/specs/REGRESSION.md` for the areas "Shell, windows and themes" (`workspace native-window light`), "Plot" (`plot`) and "Dialogs". | — | All pass. |
| T8 | X11 comparison: T1 and T2 with `WAYLAND_DISPLAY` not set (XWayland), before and after. | (Record.) | Not worse than before. |

## 5. Targets

- [x] **P0 – Confirm.** (2026-12-17, not committed) Write the T1 script and a frame counter that a test build can read. Run T1, T2, T3, T5 and T8 on master. Confirm or reject H1 and H2. Record the results in section 7. *Ask the orchestrator for the rig, and the user before each Hyprland run (D4).*
- [x] **P1 – Investigate.** (2026-12-17, not committed; D1 = C1, D2–D4 = (a)) Make a small prototype of C1, and of C3 if eframe permits it, on the spec branch. Measure T1 and T5 for each. Fill the comparison table in section 7 and recommend one method. *Accept:* the user selects D1–D4.
- [x] **P2 – Data intake.** (2026-12-17) Do C2: move `drain()`, `sync()` and the work that needs no `Ui` to `App::logic`, with D2. *Accept:* T3, T4, T6.
- [x] **P3 – Window frames.** (2026-12-17) Implement the method of D1. Remove the prototype code that D1 does not use. *Accept:* T1, T2, T4, T5, T6, T8.
- [x] **P4 – Checks.** (2026-12-20) Run T7 on the rig. Give the T6 check list to the user. *Accept:* all pass, and the user approves.
- [x] **P5 – Records.** (2026-12-17) Tracker, `CHANGELOG.md` (under "Unreleased"), `docs/specs/REGRESSION.md` (add T1 and T3 if they are not in `cargo test`). *Accept:* the checks of `docs/specs/REGRESSION.md` for the changed areas pass.

## 6. Files

`src/ui/mod.rs` (`Desktop`, `App::ui`, a new `App::logic`, the daughter windows and the pane requests), `src/ui/session.rs` (`drain`, `sync`, the subscription and history sets), `src/ui/panes.rs` and `src/ui/widgets.rs` (only where a pane needs the new state type), `src/main.rs` (only if the native options change), `src/ui/tests.rs`, `Cargo.toml` and `Cargo.lock` (only with D3 (b) or a version change that P1 recommends and the user approves), `CHANGELOG.md` (under "Unreleased" only), `docs/specs/SPECS_TRACKER.md`, `docs/specs/REGRESSION.md`, and this folder. Scripts and `logs/` in this folder. `src/backend/` does not change, unless H2 is confirmed and the user approves the change.

**Rig:** T1–T3, T5, T7 and T8 need the emulator ports. Ask the orchestrator first. T1–T3 and T8 also move windows on the user's desktop: ask the user before each run (D4).

## 7. Results

### 7.1 P0 – Confirm (master `daddcfa`, 2026-12-17)

**Instruments (only in the `native-smoke` build):**

- The `redraw` scene in `src/ui/smoke.rs`: a main Plot and `DSHUB_SMOKE_DAUGHTERS` daughter Plots (default 1). Each Plot has 8 traces at 50 ms and a 1 h window.
- `DSHUB_FRAME_LOG`: one line for each pass of each window. The line has the wall-clock time, the pass time, the events that `drain()` took and the newest sample that the Plots of the window show. The main pass time does not include the daughter callbacks. It includes the buffer swaps of the immediate daughters.
- `DSHUB_HISTORY_DUMP`: the Plot histories, written again each second.
- `Session::drain` returns the number of events.
- The script `redraw_test.py` (T1, T2, T3, T5, `--x11` for T8). The results are in `logs/master-*/result.json`.

**Test conditions:**

- Hyprland 0.57.2, release build, emulator on 127.0.0.1. The script moves the window to workspace 97, which no monitor shows. The script uses the Lua dispatcher `hl.dsp.window.move`, and after each move it checks that no other window moved.
- Each phase (before, hidden, after) is 10 s, except where the table gives a different time.

**T1 (main window hidden) and T2 (daughter hidden), Wayland:**

| Test | Window | Before: frames/s | Hidden: frames/s | After: frames/s | Largest number of events in one pass after |
|---|---|---|---|---|---|
| T1 (hidden 31 s) | main | 20.0 | **0** | 27.0 | **5015** |
| T1 | daughter | 20.0 | **0** | 27.0 | — |
| T2 (hidden 12 s) | main | 20.0 | 19.9 | 24.7 | 9 |
| T2 | daughter | 20.0 | 19.9 (hidden, no paint) | 24.7 | — |

- T1 confirms the problem. The daughter draws no frame while the main window is hidden.
- The `grim` screenshots of the daughter show the same Plot. On the first run, a Hyprland permission dialog for `grim` held the screenshot for 27 s, so the hidden time is 31 s. Thus the script now stops `grim` after 3 s.
- T2 passes on master. The main window continues at 20 frames/s. The hidden daughter still runs its egui pass (1.16 ms) in each main frame, because an immediate viewport runs with its parent.

**T3 (main window hidden 150 s), Wayland:**

| Item | Before | Hidden | After |
|---|---|---|---|
| Frames/s, main and daughter | 20.5 | 0 | 25.7 |
| Events in the first pass after | — | — | **20,000** (the queue limit) |
| Samples of each trace, in the hidden time ± 5 s | — | 2710 of 3223 | — |
| Largest gap of each trace | — | **25.7 s** (1 gap) | — |
| Memory (RSS) | 159.0 MB | 159.2 → 165.2 MB | 166.2 MB |
| CPU | 17.6 % | 2.2 % | 26.8 % |

- **H1 is confirmed.** All the samples of the hidden time stay in the queue. They arrive in one pass when the window is shown again. After approximately 125 s (20,000 events at 160 events/s), the queue drops the oldest telemetry, and each Plot gets a gap. In this test, the gap was 25.7 s and 513 samples for each trace.
- **H2 is rejected.** `MAX_QUEUED_EVENTS = 20_000` in `src/runtime.rs` limits the queue. Memory increased by 6 MB in 150 s, and then stopped.

**T5 (performance), release, main window and 2 daughters, 60 s each:**

| Item | Idle (not connected) | Live, 8 traces at 20 Hz |
|---|---|---|
| CPU | 0.0 % | 10.5 % |
| Frames/s, each window | 0 | 20.0 |
| Pass time, main without daughters (median / p95) | — | 1.96 / 3.97 ms |
| Pass time, daughter 1 / daughter 2 (median / p95) | — | 0.33 / 0.56 ms, 0.67 / 1.37 ms |
| Memory (RSS) | 153–165 MB | 165–166 MB |

**T8 (XWayland, `WAYLAND_DISPLAY` not set):**

| Test | Window | Before: frames/s | Hidden: frames/s | After: frames/s | Hidden: pass time main (median) |
|---|---|---|---|---|---|
| T1-X11 | main (hidden) | 60.0 | **0.9** | 59.3 | 5.7 ms |
| T1-X11 | daughter (shown) | 60.0 | **0.9** | 59.4 | — |
| T2-X11 | main (shown) | 59.7 | **1.0** | 59.1 | **985 ms** |
| T2-X11 | daughter (hidden) | 59.7 | 1.0 | 59.1 | — |

- On XWayland, the application draws at 60 frames/s when live, not 20 frames/s, with 45–53 % CPU (Wayland: 15–18 % in the same phase). The cause is not known yet. The vsync is on for X11.
- On XWayland, a hidden window of the application stops both windows at approximately 1 frame/s. In T2-X11, the main pass takes 985 ms: the buffer swap of the hidden daughter blocks in the main frame. Thus on XWayland, also R2 fails on master.
- The history has no gap in T1-X11 and T2-X11, because the main window drains approximately once each second.

**Other findings:**

- The scene starts a device discovery broadcast on the network interfaces at start, as all smoke scenes do (`auto_scan` in the default preferences). It connects only to the emulator.
- C3 limit (from the eframe 0.38 code): eframe calls `App::logic` on a root window with no frame callback only when the 250 ms deadline expires. Thus a daughter that is drawn from `logic` draws at a maximum of approximately 4 frames/s.

### 7.2 P1 – Investigate (prototypes on the spec branch, 2026-12-17)

**Prototypes.** One build has a test switch `DSHUB_PROTO`. All prototypes share these changes:

- The data intake (`drain`) is in `App::logic`. This is C2, the "base" row.
- Each window keeps its own subscription set. `sync()` sends the union of the sets (D2 (a)).
- `Desktop` is in `Arc<Mutex<…>>`, behind a new `ui::App`.

| Switch | Method |
|---|---|
| (not set) | base: immediate daughters, intake in `logic` (C2 only) |
| `c1` | C1: deferred daughters. Each daughter does its own pass, intake, pane requests and `sync()`. |
| `c3` | C3: immediate daughters. When the main window has had no pass for 200 ms, `logic` draws the daughters. |

**T1 and T2, Wayland (Hyprland), frames each second in the 10 s hidden phase:**

| Method | T1: daughter (shown) | T1: intake (`logic`) | T2: main (shown) | History gap > 0.5 s |
|---|---|---|---|---|
| master (7.1) | **0** | 0 | 19.9 | after T3: 25.7 s |
| base | **0** | 3.4 | 22.3 | none |
| C1 | **23.1** | 3.3 | 27.2 | none |
| C3 | **3.5** | 3.5 | 21.5 | none |

**T8, XWayland, frames each second in the hidden phase (normal rate: 60):**

| Method | T1: daughter (shown) | T2: main (shown) | T2: main pass median |
|---|---|---|---|
| master (7.1) | 0.9 | 1.0 | 985 ms |
| base | 0.9 | 1.0 | 988 ms |
| C1 | 1.0 | 1.0 | **2.6 ms** |
| C3 | 2.0 | not valid (1) | — |

(1) In `c3-t2-x11`, both windows ran at 0.5 frames/s from the start, before the script hid a window. The run is not valid. It was not run again, because C3 does not meet R1.

**T5 (release, main and two daughters), from section 7.1 and the P1 runs:**

| Method | CPU idle / live | Frames/s live | Main pass median / p95 | Daughter 1 | Daughter 2 |
|---|---|---|---|---|---|
| master | 0.0 % / 10.5 % | 20.0 | 1.96 / 3.97 ms | 0.33 / 0.56 ms | 0.67 / 1.37 ms |
| base | 0.0 % / 10.1 % | 20.0 | 1.88 / 3.59 ms | 0.35 / 0.70 ms | 0.54 / 1.26 ms |
| C1 | 0.0 % / 11.7 % | 20.0 | **0.55 / 1.06 ms** | 0.78 / 2.45 ms | 0.63 / 1.26 ms |
| C3 | 0.1 % / 9.7 % | 20.5 | 1.71 / 3.25 ms | 0.32 / 0.72 ms | 0.54 / 1.23 ms |

In master, base and C3, the main pass includes the daughter passes and their buffer swaps. In C1, each daughter has its own frame. Thus the sum of the three passes is a better comparison: master 2.96 ms, C1 1.96 ms (medians).

**Comparison:**

| | C1 deferred | C3 drawn from `logic` | C2 alone (base) |
|---|---|---|---|
| R1 | **Met** (23 frames/s) | Not met (max. approx. 4 frames/s, the eframe 250 ms deadline) | Not met |
| R2 | Met | Met | Met |
| R3, R4 | Met (with C2) | Met (with C2) | Met |
| R5 | Met: a hidden window does no pass | Met | Met |
| R6 | Main pass −72 %. Daughter 1 pass +136 %, because it now does its own intake and `sync()`. Live CPU +11 %. P3 must decrease the daughter pass. | Approximately the same as master. Idle 0.2 frames/s. | Same as master |
| R7 | Risk: see below | Low risk | No change |
| R8 | Met: one session in one `Desktop` | Met | Met |
| R9 | XWayland: T2 improves (main pass 985 ms → 2.6 ms). The frame rate stays at 1 frame/s, as on master. | No change | No change |
| Change size (prototype) | `src/ui/mod.rs` +436 / −175 lines (all prototypes together), `session.rs` +28 / −5, `main.rs` 1 line | Small: one function on top of base | Part of all methods |
| Work at the next egui update | Medium: `show_viewport_deferred` and the `Send + Sync` callback are stable API | Low, but it depends on the 250 ms deadline in eframe | Low |

**C1 risks to the functions of section 2.1:**

- 3 (close): if the user closes a daughter while the main window is hidden, the empty window stays until the next pass of the main window. egui removes a child viewport only at the end of a pass of its parent. P3 must remove it at once or hide it.
- 2 (drag to a new window): a new window opens only at the next pass of the main window. When the main window is shown, this is the next frame.
- 5 (dialogs, toasts): the lock on `Desktop` is held for one window pass at a time. The prototype found no lock contention (`try_lock` logged no error).
- 1, 4, 6, 7, 8: no change found in the prototype. T6 must confirm.

**C4 – other methods.** No egui or eframe version fixes the problem:

- eframe 0.38.1 has no change for this problem.
- egui issue 5145 ("Wayland: app freezes if viewport is behind main window") is open.
- Draft pull request 8867 runs a hidden root only when an immediate child has input. It does not draw live data.
- A compositor setting is a workaround only.

**Recommendation:** C1 with C2 (D1), D2 (a), D3 (a), D4 (a). C1 is the only method that meets R1 with no patch of eframe.

### 7.3 P2 and P3 – Implementation (2026-12-17)

**P2 – Data intake (C2, D2 (a)):**

- `App::logic` drains the backend events. eframe calls `logic` before each pass, and also every 250 ms while the main window gets no frame.
- Each window keeps the subscriptions and the Plot histories of its last pass (`Session::end_pass`). `sync()` sends the union of all windows. A hidden window keeps its sets until it closes (`retain_windows`).

**P3 – Window frames (C1):**

- `ui::App` holds the `Desktop` in `Arc<Mutex<…>>`. Each daughter is a deferred viewport (`show_daughters`). Its callback locks the `Desktop` and calls `daughter_frame`.
- `daughter_frame` does the work of the main pass that the window needs: the intake, the Plot subscriptions (only when the last main pass is older than 250 ms or the layout changed), the window pass, the pane requests (`apply_pass`) and `sync()`.
- When a daughter closes, egui removes it in its next frame, with no main pass (see the fix of step 20 in 7.6).
- The main pass applies its pane requests before it registers the daughters. A new torn-off window thus opens in the same frame.
- The `/` and Ctrl+S flags are cleared at the start of the main pass, not at the end. Thus a daughter sees a key of the last main pass, as on master.
- The `DSHUB_PROTO` switch and the C3 code are removed.

**Finding of P3 (code review):** in the P1 C1 prototype, a daughter frame called `sync()` with only its own Plot history wants. This dropped a history that only another window kept, for example a MiniPlot in the main window. Fix: each window keeps its history set (`window_histories`).

| T4 test | Before the fix (P1 prototype `sync`) | After the fix |
|---|---|---|
| `a_pass_of_one_window_keeps_the_histories_of_the_others` | Fails: 1 of 2 histories kept | Passes |
| `subscriptions_merge_the_windows_and_a_hidden_window_keeps_its_set` | — (new structure) | Passes |
| `pane_requests_of_a_daughter_apply_with_no_main_pass` | — (new structure) | Passes |

**Known limit:** a tab that is dragged to a new window from a daughter, while the main window is hidden, opens its window at the next main pass. egui creates a viewport only in a pass of its parent.

### 7.4 T5 again: a fair comparison (2026-12-17)

The final build gave 24.9 % and 26.6 % live CPU in two T5 runs. The P1 prototype in C1 mode, run again, also gave 26–27 %, against 11.7 % in P1. Thus the conditions had changed, not the code. Hyprland tiles the windows, so the window sizes, and the cost of each pass, change with the other windows on the workspace.

For a fair comparison, the script got the options `--live-only`, `--binary` and a record of the window sizes. Nine live runs (60 s, main and two daughters) ran in turn: base, C1 prototype, final, three times. The window sizes were the same in all runs (one window 950 × 511, two windows 470 × 510).

| Round | base (immediate daughters, as master) | C1 prototype | Final (C1) |
|---|---|---|---|
| 1 | 24.6 % | 25.5 % | 25.2 % |
| 2 | 25.9 % | 26.5 % | 25.0 % |
| 3 | 24.8 % | 25.5 % | 26.4 % |
| **Mean live CPU** | **25.1 %** | **25.8 %** | **25.5 %** |
| Pass time each frame, all windows (median, round 1–3) | 5.06 ms (the main pass includes the daughters) | 5.15 ms | 5.15 ms |

- Live CPU: final +0.4 percentage points against base. This is less than the spread between rounds.
- Pass time of all windows together: +2 %. The T5 limit is +10 %.
- In base, the main pass (5.0 ms) includes the daughter passes. In C1, the main pass is 1.9–2.3 ms, and each daughter has its own frame of 1.4–1.8 ms. That frame includes the intake and `sync()`.
- Idle (final build, 60 s, no emulator): 0.0 % CPU and 0 frames/s, the same as master.
- The P1 table in 7.2 compares runs with different window sizes. Use this table for R6.

Logs: `logs/ab-<method>-<round>/`, `logs/final-t5/`, `logs/recheck-*`, `logs/thr-*`.

### 7.5 P4 – Checks (2026-12-17)

**T7 (REGRESSION.md), final build:**

| Check | Result |
|---|---|
| `bash tests/native-smoke.sh plot workspace native-window light profiles preferences guide` | All 7 PASS. Screenshots checked: no defect. `native-window` shows the main window at half width and "1 windows" in the status bar, so the daughter is open. |
| `cargo test --locked --test emulator -- --ignored` (because `session.rs` changed) | Pass |
| `cargo test --locked --test conformance -- --ignored` | Pass |
| `cargo fmt --check`, `cargo test --locked` (178 tests), `cargo clippy --all-targets --all-features -D warnings` | Pass |

**T1, T2, T3 and T8 (final build, Hyprland):**

| Test | Window hidden | master: frames/s of the shown window | Final: frames/s of the shown window | History gap > 0.5 s, master → final |
|---|---|---|---|---|
| T1 (10 s) | main | daughter **0** | daughter **23.4** | none → none (largest 0.053 s) |
| T2 (10 s) | daughter | main 19.9 | main 23.5 | none → none |
| T3 (150 s) | main | daughter 0 | daughter **20.3** | **1 gap of 25.7 s for each trace → none** (largest 0.056 s) |
| T1-X11 | main | daughter 0.9 | daughter 1.0 | none → none |
| T2-X11 | daughter | main 1.0, main pass 985 ms | main 0.9, main pass **2.6 ms** | none → none |

- T3: RSS 148.97 MB → 150.59 MB over 150 s. The queue did not fill: the largest drain was 9 events. On master, the queue reached its limit of 20,000 events.
- T8: on XWayland, a hidden window still slows all windows to approximately 1 frame/s. This is the same as master, so R9 is met (not worse). The main pass no longer blocks for 985 ms.
- The screenshots were not taken: Hyprland refused `grim`, because the new permission rule applies only after a Hyprland restart. The frame log is the measurement.

**Logs:** each `logs/<label>/` folder has `result.json` (the summary) and `dshub.log`. The frame logs, the history dumps and the process samples are compressed (`*.csv.gz`). Only the screenshots of `master-t2` are kept as an example: all traces of the emulator are 0, so the screenshots show no movement.

### 7.6 T6 – Manual check by the user, and the fix of step 20 (2026-12-20)

The user did the check list `t6-checklist.md` on Hyprland with the emulator. The analysis compares each result with the code of master.

| Step | Result | Analysis |
|---|---|---|
| 1–4, 6 | A tab moves to a daughter, to the main window and to a new window only with the tab menu, not with a mouse drag. | Master behaviour: egui_dock cannot drag a tab between native windows. The check list text was wrong. Pass with the tab menu. |
| 5 | Pass | |
| 7 | Not confirmed by the user. Test `persist_test.py`: the daughter shows at 950 × 510, and `app.ron` keeps 900 × 600. | **Fails, also on master.** egui-winit gives `inner_rect` only with a window position (`inner_position()`), and Wayland gives no position. The code did not change. Follow-up item. |
| 8, 9 | Pass | |
| 10, 12 | `/` and Ctrl+K do nothing in a daughter. | Master behaviour: `Desktop::keyboard` reads only the input of the main window. Follow-up item. |
| 11 | Ctrl+S does not work in a daughter. In the main window it works, except in Commands. | Master behaviour: shortcuts are read only in the main window, and the Commands pane has no save. Follow-up item. |
| 13 | Not sure | Toasts show only in the main window, as on master. |
| 14 | Pass | The user checked it with the final build. |
| 15 | "Plot" in a daughter adds the trace to a Plot in the main window. | Master behaviour: `PaneRequest::Plot` goes to the main dock (code not changed). Follow-up item. |
| 16 | Test `persist_test.py`: in 40 s of idle time with a restored daughter, `app.ron` did not change. | **Pass** |
| 17 | The Plots of the main window and of a daughter zoom together. | Each Plot keeps its zoom under its pane id. Plots share the zoom only with "Link time". The zoom code did not change. The user confirmed that "Link time" was on. **Pass** |
| 18, 19 | Pass | |
| 20 | **Fail:** a daughter closed while the main window is hidden stays until the main window is shown. | **Defect of this branch.** `ViewportCommand::Visible(false)` does nothing on Wayland. Fixed, see below. |

**Fix of step 20:** egui removes a viewport only at the end of a pass of its parent, and the parent is the viewport whose pass registered it last. When a daughter closes, its frame now registers it once more, so it becomes its own child. Its next frame does not register it, so egui removes it, and eframe closes the window in that frame (`remove_viewports_not_in`). eframe uses the parent only for the window icon and for a repaint at close.

| Test | Before the fix | After the fix |
|---|---|---|
| T6 step 20 (user, Hyprland) | Fails: the window stays until the main window is shown | **Passes:** the window closes at once |
| T4 `a_closed_daughter_removes_itself_with_no_main_pass` (egui `Context`, viewports not embedded) | With no self-registration: the daughter stays in the viewport output | Passes: the daughter is gone after its next pass |
| Hyprland `redraw_test.py close` (main window hidden, the daughter closes through `DSHUB_SMOKE_CLOSE_FILE` as its close button does) | — | **Passes:** the daughter window is gone 0.15 s after the close. One window is left when the main window is shown again. |

**Follow-up items (master behaviour, not in this spec):**

- Daughter size on Wayland (step 7): read the size from the viewport content when `inner_rect` is empty. Wayland gives no window position.
- Shortcuts in daughter windows (steps 10–12): `/`, Ctrl+S and Ctrl+K read only the input of the main window.
- Toasts in daughter windows (step 13).
- "Add to Plot" in a daughter (step 15): add the trace to a Plot in the same window.
