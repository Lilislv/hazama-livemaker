# Codex task (follow-up): scripted "crashes" and self-exits must behave exactly like the original

Rules as in `notes/codex-tasks/2026-12-05-full-coverage.md`. ABSOLUTELY no story text, no quotes of
captions, no description of what the scenes are about in notes or summaries: the user has not reached
these parts. Refer to scripts by file:line only.

The game deliberately pretends to crash / closes itself at some points; the player is then expected to
restart it and continue. The port must reproduce each of these faithfully (same visuals, same timing, the
window really closing when the original closes, the status saved first so the restart continues where the
original would), never a real panic and never silently skipping it.

Places found by a scan (check each, there may be more — search all scripts for `Terminate`, error-style
boxes/captions, forced exits, full-screen/window changes, input blocking, and any LiveParser function that
touches the window or the process):
- `000000F2.lsb:76-77` (error-style box and caption), `000000F2.lsb:373` (exit with manual restart).
- `0000227A.lsb:60` (the game ends itself after a notice).
- `00001F8A.lsb:18` and `0000001C.lsb:3816` (`自動終了キー` / `自動終了マウス` handlers).
- `ノベルシステム__■終了時.lsb`, `ノベルシステム__システムメニュー__終了選択時.lsb` (normal quit path, `@Title`).
- `@FullScr` uses (`ノベルシステム__■オプション_フルスクリーン.lsb` etc.): fullscreen toggling must work in the
  window (borderless fullscreen is fine) because scripts may switch it during these scenes.

For each: write a headless audit test that reaches it from the right state and checks the result
(Terminate reached, status persisted, components shown), then verify in the real window on the hidden
desktop that the window closes / shows the same screens, and that the next launch continues correctly.
Record results in `notes/codex-tasks/2026-12-05-scripted-exits-RESULT.md` (technical only, no story).
