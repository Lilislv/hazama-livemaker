# Codex task: reading-mode input and quick bar, like the original LiveMaker

Project: `D:\ns2\livemaker` (Rust port of a LiveMaker 3 game; not a git repo, do not init one).
Game data (read only, never write): `E:/Games/vns/jp/4gatsu_8ka_Ver2.0.0.4`. Extracted scripts for
reading: `target/game-data/*.lsb`. pylivemaker dump helper:
`PYTHONPATH=C:/Users/Serichka/AppData/Local/Temp/hazama-lm-audit-89efabd7ac9340388e44cc3e1527d3e1 py -3.12 -X utf8 C:/Users/Serichka/AppData/Local/Temp/lsbdump.py "<archive name, e.g. ノベルシステム\メッセージボックス\アイドル時.lsb>" <from> <to>`.
Rules: do not run the original game EXE, do not download anything, do not put game text or keys
into notes. No story spoilers in notes (refer to scripts by id). Use `CARGO_TARGET_DIR=target/codex-reading`.

## What changed just before this task (Claude)
- `src/vm.rs`: one-shot inputs. `Vm::click(code)`, `clicked`, `set_click_mask`, `end_input_frame`;
  `@LClick`/`@RClick`/`@WheelUp`/`@WheelDown`/`@KeyClick[vk]`/`@KeyRepeat[vk]` now report them
  (constants `CLICK_LEFT/RIGHT/WHEEL_UP/WHEEL_DOWN`, `KEY_REPEAT`, `KEY_WHEEL_DOWN=256`, `KEY_WHEEL_UP=257`).
  `@KeyPush[vk]` is also true for a tap inside the current frame.
- `src/windows.rs`: window messages feed those codes; `tick()` calls `end_input_frame()` after the idle
  handlers ran. Space in reading no longer turns the page (the message box script owns it). Esc is left
  to the game when the scene has an `ESC` idle component (`0000001C.lsc:00001F7F`).
- `src/main.rs` `run_idle`: while the port reads, the message box idle script
  (`ノベルシステム\メッセージボックス\アイドル時.lsc`) does not see left click / Enter / wheel-down
  (`set_click_mask`), because the port's own `reading_input` already turned the page.

## Problems seen in the real window (hidden-desktop QA, `D:\ns2\orig-copy\shots\port\r0*.png`)
1. Right click while reading does nothing. In the original the message box idle script opens the system
   menu (`ノベルシステム\システムメニュー\初期化.lsb`) on `@RClick` while the wait cursor exists.
   Find out why the branch is not taken in the port (Exit conditions at the top of the script, the
   `メッセージカーソル` component, `@ActiveCompo`, the idle frame timing, the mask) and make it work,
   including the menu itself (rendering, its buttons, Esc/right click closing it, returning to reading).
2. Space while reading must hide the message window (same script, branch with `@KeyClick[32]`) and the
   next click/space must show it again. That branch waits with `Wait` on `@LClick/@RClick/@KeyClick[32]`
   and then on `@LPush/@RPush/@KeyPush[32]`; make sure spinning waits inside idle handlers work with the
   one-shot inputs and do not freeze the window.
3. Wheel up and Up arrow open the history (`@KeyClick[38]`, `@KeyClick[257]`, `CallHist` and
   `プレビューメニュー処理.lsb`). Wheel down / Enter / left click advance (the port does that).
4. Ctrl skip (`@KeyPush[17] & CTRLスキップON`) and the quick bar buttons (AUTO, skip, log, text, save,
   load, search, etc., built by idle script `00001F8A.lsb`) must work, and the shortcut keys the idle
   scripts check with `@KeyClick` (A 65, S 83, C 67 in `000023C1.lsb`, Esc 27) must do what the scripts say.
5. The quick bar at the bottom (y≈500) draws each icon over a black/red/white 40x40 box. Probably wrong
   image source rectangle/state frame or a missing transparency/blend for button state images.
   Compare with how the scripts create those buttons and fix the drawing.
6. The message wait cursor (blue animated mark) is drawn at the start of the first text line instead of
   after the last character.

## How to work
- Prefer headless tests: the audit harness `target/core-audit` (`sync.sh` copies `src/` and
  appends `audit_tests.rs` etc. to `main.rs`); helpers `open_title`, `step_reading` exist in
  `audit_tests.rs` (`core_deep_audit`). Add a module `core_reading_input` that: opens a chapter, reads to a
  wait cursor, then `vm.click(CLICK_RIGHT)` + `run_idle()` and asserts the system menu components exist;
  same for Space (message box invisible, then visible again), wheel up (history box), Ctrl skip.
- Run `cargo test --offline --release` for the crate, `cargo clippy --offline --release`, and the audit
  tests you add. All existing tests must still pass.
- Write what you changed and what still fails to `notes/codex-tasks/2026-11-28-reading-input-RESULT.md`
  (no game text, no spoilers).
