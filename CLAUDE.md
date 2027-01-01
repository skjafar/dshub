# Native Rust application

The repository is a Cargo workspace: the root package `dshub` is the desktop application, and `crates/core` (`dshub-core`) has all parts with no user interface. The core must not use egui, eframe or rfd. `crates/tui` (`dshub-tui`) is DSHub in a terminal and uses only the core. The production application is egui/eframe + Tokio, implemented in Rust. The former Tauri application was removed; its sources are kept at the `tauri-reference` tag.

Read `CONTEXT.md` for architecture and `docs/egui-migration.md` for migration decisions and verification. Existing protocol details remain in `PROTOCOL.md`.

## Commands

```sh
cargo run --locked
cargo fmt --all --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo build --locked --release
cargo test --locked --test emulator -- --ignored
bash tests/native-smoke.sh
bash tests/native-smoke.sh registers editor   # only the named scenes
cargo run --locked -p dshub-tui -- 127.0.0.1  # DSHub in a terminal
bash build.sh tui                             # static Linux program (needs the musl target)
```

The emulator and rendering harness need free TCP 22009 / UDP 22011. The rendering harness is Linux-only and isolates application settings. Do not run smoke fixtures against physical devices.

## Engineering rules

- Never block the egui drawing thread on network I/O. Submit actions to the session actor.
- Keep protocol behavior in `crates/core/src/backend/`; keep application models and view behavior separate.
- This migration intentionally defers the user's standalone Rust backend review. Avoid unrelated protocol redesign while accepting the native interface.
- Every read binding carries captured entry identity. Drifted bindings must stop polling and block writes until explicitly reviewed.
- System registers are read-only in every data pane and widget.
- Writes and commands require Control on the current transport. Queuing is not acknowledgement. Preserve refusal and unknown-outcome states.
- Each new function needs a decision: DSHub, `dshub-tui`, or both. Put rules that both use in the core.
- In `dshub-tui`, no key writes to a device without a dialog or a selected button, and then Enter. It never changes a Profile.
- `UPDATE_SCREENS=1 cargo test -p dshub-tui` writes the approved screens again. Look at each changed screen before you keep it.
- Every native viewport shares one live session. Closing a daughter returns its panes to the main workspace. Native window geometry is persisted with layouts.
- Profile map drafts must preserve dashboards modified after the draft opened. Keep live readings and pending operations out of persistence.
- Use the existing version-one portable Profile format for import/export and preserve compatibility with all sixteen dashboard widget kinds.
- Keep line-ending-only changes out of diffs. Shell scripts use LF; Windows batch scripts use CRLF.

## Spec orchestration

One session is the **orchestrator**. It writes or starts the specs, starts one **spec session** for each spec, gives out the rig, checks the finished work, merges it and does all release work.

Paths: a spec is in `docs/specs/<name>/<name>.md`. The tracker is `docs/specs/SPECS_TRACKER.md`. The regression list is `docs/specs/REGRESSION.md`. Finished specs move to `docs/specs/Done/`.

**No commit without approval.** Spec sessions and the orchestrator never commit unless the user approves that commit.

### Spec tracker

`docs/specs/SPECS_TRACKER.md` tracks all specs. Keep it current:

1. When you create a spec, add a row to the overview table and a one-line brief under "Draft specs". Write the date of creation.
2. When the work on a spec starts, change its status to Active and move its brief to "Active specs".
3. When a spec is finished, change its status to Done (or Closed, if an item stays open). Write the date of implementation and the main result in the table.
4. For a finished spec, write a short record: a brief of one or two lines, and two to five benefits, with measured numbers (before → after) where the spec has them. Write the open items of a Closed spec.
5. Keep the tracker short. A reader must see the state of all specs in less than a minute.
6. Update the tracker in the same commit as the spec change.

### Rules for a spec session

1. Work on one spec only, on your own branch `<area>/<task>` in your own worktree, from the latest master. **Plan first:** before you change a file, present a plan to the user and get the user's approval. Do this for each spec and for each later change of the plan.
2. Change only the files that your brief permits, and only in your own worktree. Never change files in the main checkout.
3. Confirm each finding with a test before the fix. Run the same test after the fix. Record both results in the spec.
4. Keep the scripts and `logs/` in the spec folder. Update the spec tracker. Put changelog lines under "Unreleased" only.
5. Ask the user before your commit, and commit only after the user approves. Make one commit for the finished spec, on your branch. Write the commit text in Simplified Technical English, with no tool names, vendor names or attribution lines.
6. **Do not commit on `master` or `main`, do not merge, do not push.** Commit only on your own branch. When the orchestrator tells you that master moved, rebase your branch onto master in your worktree. The orchestrator does all merges and repairs the merge conflicts that remain at the merge.
7. **Do not do release work:** no version numbers, tags, GitHub releases or changes to the `dshub-bin` AUR package. Only the orchestrator does release work.
8. **The rig is shared.** The rig is the emulator ports (TCP 22009 and UDP 22011, used by the emulator test, the conformance test and `tests/native-smoke.sh`) and the physical devices on the network. Ask the orchestrator for the rig before you use it. Tell it when you stop. Never run smoke fixtures against physical devices.
9. Ask the user directly for device actions (cable, power, network). Tell the orchestrator about the request too.
10. Before you report a finished spec, run `cargo fmt --all --check`, `cargo test --locked --workspace` and `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`. With the rig, also run the checks in `docs/specs/REGRESSION.md` for the areas that you changed.
11. Report to the orchestrator: at each finished target, at each decision for the user, when you are blocked, and when the spec is finished. **Blocked tests:** if a test cannot run because a feature is missing, record it in your spec as an open item and report it to the orchestrator. Do not drop the test.

### Rules for the orchestrator

1. At most **2** active spec sessions. There are no file locks: each session works in its own worktree. The orchestrator repairs merge conflicts when it rebases a branch before the merge.
2. Give the rig to one session at a time. Record who holds it.
3. Before a merge, check: the targets and their before/after results; the full diff (no debug code, no files outside the brief); a clean build with no new warnings; the checks in `docs/specs/REGRESSION.md` for the changed areas; the spec, its logs and the tracker; the commit text.
4. Merge: rebase onto master, run the tests again if master changed, then fast-forward only. Commit only after the user approves. Push only when the user says "push".
5. After a merge: tell the other active sessions that master moved, delete the branch, move the spec folder to `docs/specs/Done/`, and update the tracker. Archive the session after the user agrees.
6. Remove each spec worktree, with its `target/` folder, after its merge or when its spec stops. First make sure that it has no work that is not committed or not copied. Each worktree builds its own `target/` folder of many GB.
7. Tell the user in one line about each request from a session for a user action or decision.
8. When a session reports a blocked test, add it as a test to the open spec that can run it. If no open spec fits, ask the user.
9. Only the orchestrator does release work: the version number, the CHANGELOG release section, tags, GitHub releases and the `dshub-bin` AUR package.

## Design direction

DSHub serves embedded engineers inspecting raw device data and operators monitoring equipment. The interface should be calm, precise and capable: dense, readable and explicit about current device state. Use tonal hierarchy and stable numeric alignment. Status information must remain distinguishable in both dark and light themes. Slight decorative animation is permitted, but avoid decoration and animation that compete with device information.
