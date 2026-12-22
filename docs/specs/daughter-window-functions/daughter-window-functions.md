# Spec: Daughter windows have the same functions as the main window

**Status:** draft 2026-12-22. Base: `ui/daughter-window-redraw` (`a20a079`), or master after the merge of that branch.

How to use this spec: implement one target at a time. Tick a target only when its acceptance checks pass. Write the date next to it. Rule: present the plan to the user and get approval before any file change.

## 1. Problem

Some functions work only in the main window. The user found them in the T6 check of the `daughter-window-redraw` spec (section 7.6 there, 2026-12-20). The code of that spec did not add these four defects. They were in master `daddcfa` before.

| # | Defect | Cause in the code |
|---|---|---|
| F1 | The size of a daughter window is not saved on Wayland. The daughter shows at 950 × 511, and the settings file keeps 900 × 600. | `daughter_pass` (`src/ui/mod.rs`) reads the size only from `viewport().inner_rect`. egui-winit gives `inner_rect` only when winit gives a window position (`inner_rect_in_points`). Wayland gives no position, so the value is empty. |
| F2 | `/`, Ctrl+S and Ctrl+K do nothing when a daughter window has the keyboard focus. | Only the main pass calls `Desktop::keyboard`, with the input of the main window. |
| F3 | Toasts show only in the main window. If the main window is hidden, the user does not see a refusal or an error at once. | Only the main pass calls `toasts::show`. "Undo" in a toast also runs only in the main pass (`session.undo`). |
| F4 | "Plot" on an entry in a daughter window adds the trace to a Plot in the main window. The user wants it in the same daughter window. | `PaneRequest` does not name its source window. `apply_pass` uses only the main dock. |

Two more findings come from the code. P0 must confirm them with a test:

- **H1 – Ctrl+S in the main window does not always save a draft in a daughter window.** This is a possible defect of the `daughter-window-redraw` change, not of master.
  - The main pass sets the `SAVE_REQUEST` flag, and the next main pass removes it. A daughter now draws in its own frame.
  - If the daughter draws no frame between these two passes, it does not see the flag. This is probable when no device is connected, because then nothing asks the daughter for a frame.
  - On master, the daughters drew in the main frame, so they always saw the flag. The draft is not lost: it stays unsaved.
- **H2 – `/` does not work in the Commands pane, in all windows.** The filter field of `commands` (`src/ui/panes.rs`) does not call `take_search_focus`. The Registers, Parameters, System Registers and Activity log fields do. The T6 note of the user for step 11 ("not commands") probably describes this, and not Ctrl+S.

**Goal:** an operator can use a daughter window alone, also while the main window is hidden.

## 2. Requirements

| ID | Requirement |
|---|---|
| R1 | The size of a daughter window is saved, and the daughter opens again at that size, on Wayland, X11 and Windows. The position stays as it is now: Wayland gives no position. |
| R2 | A saved size does not cause a resize loop. DSHub gives the saved size to the window builder in each main pass, and egui sends a resize command when that value changes. |
| R3 | An idle application writes no settings file. |
| R4 | `/`, Ctrl+S and Ctrl+K work in the window that has the keyboard focus, also while the main window is hidden. A key acts in one window only, except where D1 says more. |
| R5 | `/` works in the Commands pane, and the field shows the `/` hint. |
| R6 | A toast is visible in a daughter window. Its close button and "Undo" work there, also while the main window is hidden. |
| R7 | "Plot" in a daughter window adds the trace to a Plot in that window. "Plot" in the main window does not change. |
| R8 | An idle daughter window draws no more frames than now, except while a toast is visible. |
| R9 | The rules in `CLAUDE.md` stay true, in particular: Control for writes, refusal and unknown-outcome states, and confirmation of commands. A command from the palette asks for confirmation in each window. |

## 3. Decisions

The user already selected the main point of F4: the trace goes to the same daughter window. The other points are open.

| ID | Subject | Options |
|---|---|---|
| D1 | Which drafts Ctrl+S saves | (a) **All drafts that are in view in all windows** (recommended: this is the behaviour of master and of the Guide text). (b) Only the drafts in the window that has the focus. |
| D2 | Where the command palette opens a pane | (a) **In the window where the user pushed Ctrl+K. A pane that can exist only once, and is open, gets the focus where it is** (recommended). (b) Always in the main window. |
| D3 | Preferences, Profiles, Workspaces and Guide from the palette of a daughter | (a) **They open in the main window, and DSHub asks for the focus of the main window** (recommended: small change). On Wayland, the compositor can refuse the focus request. (b) They open in the daughter window. (c) The palette of a daughter does not list them. |
| D4 | Where a toast shows | (a) **In each window, as the confirmation dialog does. A close in one window closes it in all windows** (recommended: the user sees it in each case). (b) Only in the window that has the focus, or in the main window if no window has it. |
| D5 | "Plot" in a daughter window with no Plot | (a) **Open a new Plot in the same daughter window** (recommended). (b) Use a Plot in the main window. |
| D6 | "Duplicate pane" and the log button of the state strip in a daughter window (they also go to the main window now) | (a) **"Duplicate pane" stays in the same window. The log button shows the open Activity log, or opens it in the same window** (recommended). (b) No change. |

## 4. Tests

Do T1–T8 before the fix and after the fix. Record both results in section 7.

| ID | Test | Before the fix | Passes if |
|---|---|---|---|
| T1 | Unit test of the size function: the viewport input has a content size and no `inner_rect`. | The saved size does not change. | The saved size is the content size. |
| T2 | Hyprland: `persist_test.py` of the `daughter-window-redraw` spec, step 7 and step 16. First correct its search pattern for the saved sizes: the file has `size:(900.0,600.0)`. | Step 7 fails (confirmed 2026-12-20). Step 16 passes. | Both pass. |
| T3 | Hyprland: a floating daughter. Resize it with the compositor, then count the frames and the size changes for 10 s. Do it at an interface scale of 1.0 and 1.5. Start DSHub again. | (Record.) | The size stays level, there is no resize loop, and the size after the start is the same at both scales. |
| T4 | Unit tests with key events in a daughter pass and no main pass: `/`, Ctrl+S, Ctrl+K. | No effect. | `/` gives the focus to a field of the daughter only. Ctrl+S saves as D1 says. Ctrl+K opens the palette in the daughter only. |
| T5 | H1: unit test. The main pass gets Ctrl+S, a second main pass follows, then the daughter pass runs with a changed dashboard. | The draft stays unsaved, if H1 is true. | The draft is saved (D1 (a)). |
| T6 | H2: unit test. `/` with only a Commands pane in view. | The field gets no focus, if H2 is true. | The field gets the focus. |
| T7 | Unit tests of the toasts: a daughter pass with a toast and no main pass. Close it, and use "Undo". | No toast in the daughter. | The toast shows (D4). Close removes it from all windows. "Undo" restores the widget. |
| T8 | Unit tests of `apply_pass`: "Plot" from the main window and from a daughter, with a Plot and without a Plot in the source window. The D6 requests. | All go to the main dock. | Each goes to the window that D5 and D6 give. |
| T9 | Frames: the idle phase of `redraw_test.py t5`, and `redraw_test.py t1`. | 0 frames/s idle. 23 frames/s in T1. | The same values. |
| T10 | Regression: the checks in `docs/specs/REGRESSION.md` for all changed areas. | — | All pass. |
| T11 | Manual check by the user on Hyprland: steps 7, 10–13 and 15 of `t6-checklist.md`, and the same steps with the main window hidden. | Fail (2026-12-20). | All pass. |

## 5. Targets

- [ ] **P0 – Confirm.** Write T4–T8 and run them before the fix. Confirm or reject H1 and H2. *Accept:* the results are in section 7, and the user selected D1–D6.
- [ ] **P1 – Size (F1).** Use the content size of the viewport when `inner_rect` is empty. Do not save the size of a minimized, maximized or full-screen window. *Accept:* T1, T2, T3.
- [ ] **P2 – Plot target (F4).** Give each pane request its source window, and apply it there. *Accept:* T8.
- [ ] **P3 – Keyboard (F2, H1, H2).** Read the keys in each window pass. Keep the search and save requests for each window until that window used them. Give the palette an owner window. *Accept:* T4, T5, T6.
- [ ] **P4 – Toasts (F3).** Show the toasts as D4 says. Run "Undo" in the pass of each window. Ask each window for a frame when a toast comes, changes or ends. *Accept:* T7, T9.
- [ ] **P5 – Checks and records.** T10 and T11. Update the Guide text, `CHANGELOG.md` (under "Unreleased") and the tracker. *Accept:* all pass, and the user approves.

**Sequence:** if H1 is true, the orchestrator can ask for the H1 fix before the next release, because it is a possible defect of the `daughter-window-redraw` change.

## 6. Files

`src/ui/mod.rs` (`keyboard`, `open_pane`, `apply_pass`, `PaneRequest`, `daughter_pass`, `daughter_frame`, the Guide), `src/ui/toasts.rs`, `src/ui/palette.rs`, `src/ui/panes.rs` (the filter field of the Commands pane, the pane requests), `src/ui/widgets.rs` (only `save_requested`), `src/ui/session.rs` (only the toasts and "Undo"), `src/ui/tests.rs`, `docs/specs/daughter-window-redraw/persist_test.py` (only the search pattern), `CHANGELOG.md` (under "Unreleased" only), `docs/specs/SPECS_TRACKER.md`, `docs/specs/REGRESSION.md`, and this folder. `src/backend/` does not change.

**Rig:** T2, T3, T9, T10 and T11 need the emulator ports. Ask the orchestrator first. Use only the emulator. T3 and T9 also change windows on the desktop of the user: ask the user before each run.

**Risks:**

- **Resize loop (R2):** on Wayland, winit applies a size request only to a floating window. T3 must use a floating window.
- **Tiled windows:** the compositor sets the size of a tiled window. DSHub then saves the tiled size. This is correct for the next start, but a window that later floats opens at that size.
- **The same key in two windows:** egui keeps the search and save flags in memory that all viewports share. Each flag must name its window.

## 7. Results

None. The spec is a draft.
