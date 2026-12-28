# Reading input task result — 2026-11-28

Implemented the requested reading controls and rendering fixes.

## Changes

- Right click already reached the message idle branch. It queued a user event, but the port paused text before the original polling dispatcher could consume it. The port now runs one turn of that original dispatcher over the preserved text frame. The system menu renders, accepts its scripted actions, and closes with right click or Esc without advancing text. Held Esc is suppressed until release after closing the menu.
- Idle handlers suspend at timed and conditional waits, resume on later frames, and retain their event identity across script jumps. A suspended handler is not dispatched again. Space hides the message window; a subsequent click or Space restores it after the restore gesture is released.
- Timer callbacks now run during idle frames. History records text, reports its extent, and implements both explicit-format and default-format `CallHist`. Wheel up and Up open history, and right click returns to reading.
- The host advances when the message idle script deletes the native wait cursor, supporting Ctrl, AUTO and skip. Hiding that cursor for its animation is kept distinct from deleting it. Native click/Enter/wheel-down handling remains guarded against duplicate advances and against advancing through hidden text or modal UI.
- A, S and C reach their original script routines. Numeric array use in AUTO expressions is supported. C now captures and exports an actual PNG under the port's own save directory, in `SS/`; captured memory images can also be used by image controls. The game directory remains read only.
- Quick-bar images now honor GAL frame transparency colors in addition to layer alpha. This removes the black/red/white icon backgrounds. Added a decoder regression covering a non-gray key color and independent alpha.
- Message cursor coordinates use the rendered line wrapping, font advances and line spacing. Rendering and cursor/history measurement share the wrapping code. Derived wait animations are retired at page boundaries so the original idle script rebuilds them at the current text end.
- Text-entry focus is exposed through `@ActiveCompo` for reading-shortcut guards.

Main files: `src/main.rs`, `src/windows.rs`, `src/vm.rs`, `src/scene.rs`, `src/gal.rs`, `src/value.rs`, `src/preview.rs`, and the new `src/text_layout.rs` (exported from `src/lib.rs`).

## Verification

All build artifacts use `CARGO_TARGET_DIR=target/codex-reading`.

- `cargo test --offline --release`: passed, 54 tests.
- `cargo clippy --offline --release`: passed without warnings.
- Added `core_reading_input` in `target/core-audit/audit_reading_input.rs` and included it in `target/core-audit/sync.sh`. The tests cover menu open/close and suspended-handler depth, Space restore by click and by held Space, history, Ctrl release, AUTO advancement, A/S/C/Up, quick-bar panels, icon transparency, cursor placement, and idle animation without text advancement.
- Focused module run: passed, 11 tests, including a system-menu action returning to reading. The C check verifies a new screenshot file; its PNG dimensions were also checked as 960 by 540.
- Rendered and visually inspected the reading view and system menu. Captures are under `target/codex-reading/`, outside notes.
- Full application audit: passed, 26 tests, including the fresh campaign, existing menu/material/save/status checks, and reading-input checks. Runtime: 584.82 seconds. The separate focused run covers all 11 reading-input tests, including the additional held-Space and system-menu-action cases.

Audit commands, after `bash target/core-audit/sync.sh`:

```powershell
$env:CARGO_TARGET_DIR='D:/ns2/livemaker/target/codex-reading'
cargo test --offline --release --manifest-path target/core-audit/Cargo.toml --bin hazama-livemaker -- --test-threads=1
cargo test --offline --release --manifest-path target/core-audit/Cargo.toml --bin hazama-livemaker --target x86_64-pc-windows-msvc core_reading_input
```

Logs: `target/codex-reading/crate-tests.log`, `clippy.log`, `reading-input.log`, and `audit-final.log`.

## Remaining limitations

No failures remain in the requested headless checks. The campaign still emits existing warnings about missing or malformed cinema resources; those are outside this input task. This run uses headless script execution and composed frames, not interactive native-window QA. The original executable was never launched, no downloads were made, and no repository was initialized.
