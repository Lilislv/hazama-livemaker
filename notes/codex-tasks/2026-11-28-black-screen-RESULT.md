# Black-screen regression result — 2026-11-28

Fixed chapter startup in the real Windows window and verified it on `HazamaPortQA`.

## Cause and changes

- Startup yields a live text delay in `000015E3.lsb` after clearing the navigator, before a visible message box exists. `App::tick()` required `reader_ready()` before advancing that delay. With no message box, it could never resume the script that creates the box. `Title::playback_ready()` now separates timed playback from visible reading input, while retaining the modal-handler guard.
- Ordinary live `Wait` commands now suspend until their VM deadline, including outside idle handlers. Live `PropMotion` interpolates with the scripted duration and easing. Named motions remain discoverable while running and disappear on completion or deletion, allowing the title-card waits to finish correctly. Static headless captures keep their existing instant behavior.
- Caption height includes trailing line spacing, placing the title-card underline below the date instead of through it.
- Native quick-log verification exposed a separate right-click dispatch error: LSB property 39 is button-down; the port used property 40. Corrected that mapping and consume the release when button-down already handled the gesture, so closing history returns to reading without opening a second menu.

Main changes: `src/main.rs`, `src/windows.rs`, `src/vm.rs`, `src/scene.rs`.

## Regression coverage

Added `target/core-audit/audit_black_screen.rs` and included it in `target/core-audit/sync.sh`. Navigator setup uses static playback; the chapter-start click and subsequent frames use the window's live VM mode, resume policy, and shared timed-playback guard. The test advances simulated time without a window, sleeps, or direct script-stepping shortcuts.

It checks the title card, a timed delay with no visible message box, the chapter background, the first message and animated wait cursor, stable text while waiting, modal menu open/close, and history return through both the shortcut and native quick-log button-down path. Added a crate test for named-motion lifetime and cancellation, and anchored the mouse-dispatch test to literal property 39.

## Verification

All builds use `CARGO_TARGET_DIR=target/codex-reading`; commands run offline.

- `cargo test --offline --release`: passed, 55 tests (37 library, 1 binary, 17 integration).
- `cargo clippy --offline --release -- -D warnings`: passed without warnings.
- `cargo fmt --check`: passed.
- Expanded `core_black_screen`: passed.
- Existing `core_reading_input`: passed, all 11 tests.
- Full application audit, including the fresh campaign: passed, all 29 tests, 646.87 seconds. The expanded live-input regression and reading-input suite were also checked after the final native mouse-dispatch correction.
- Final audit after that correction, skipping only the already completed campaign: passed, all 28 remaining tests, 47.34 seconds.

Logs: `target/codex-reading/black-screen-crate-tests.log`, `black-screen-clippy.log`, `black-screen-regression.log`, `black-screen-reading-tests.log`, `black-screen-full-audit.log`, and `black-screen-final-audit.log`.

## Native-window QA

Built the release executable, copied it into `target/port-qa`, and followed the supplied hidden-desktop sequence using the imported save. The QA executable and release executable have identical SHA-256 hashes. Previous port saves were moved to timestamped backups within `target/port-qa`.

Saved and visually inspected captures under `D:/ns2/orig-copy/shots/port/`:

- `codex-before.png`: reproduced the original persistent black screen.
- `codex-start-12.png`: chapter card with captions, red date, underline, petals, and silhouette.
- `codex-start-22.png`, `codex-start-28.png`: black interval and subsequent background.
- `codex-final-menu-closed.png`: first message, blue wait triangle after its final character, and quick-bar icons without colored square backgrounds.
- `codex-final-menu.png`: fully opened right-click menu; another right click returns to the same message.
- `codex-final-space-hidden.png`, `codex-final-space-restored.png`: Space hides/restores the message and quick bar.
- `codex-final-quick-log.png`, `codex-final-quick-log-closed.png`: quick-bar history opens and right click returns to reading.

Compared the chapter card with the supplied original capture. The startup sequence now proceeds through the card, black interval, background, and first text without input.

No downloads, original-game launches, original-game writes, or repository initialization were performed. No story text or keys are included in this note.

No failures remain in the requested startup and input checks. The broad campaign audit still emits existing missing/malformed cinema-resource warnings outside this task.
