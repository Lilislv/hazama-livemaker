# Codex task: visual parity batch 4

Same rules and tools as `notes/codex-tasks/2026-11-28-visual-batch3.md` (read it first). Batch 3 was cut
off by a PC shutdown at 09:26 without a RESULT note. Claude checked its changes in the real window:
- fixed: 雑談 topic list appears (`port\n04-chat.png`), title intro movie, purple title hover
  (`port\n03-hover.png`), coloured person names (reference, save screen), quick bar icon enlarges on hover.
- Crate tests pass (58). Build in `dist/0.5.9`.

Still wrong (real-window shots in `D:\ns2\orig-copy\shots\port\n*.png`, originals in `...\orig\`):
1. Leaving 雑談 with the exit button (922,505): the guide bows (`port\n06.png`) and the port stays there;
   clicks do nothing; only Esc gets out. The original returns to the title. Fix this path (same kind of
   live-wait/reading-state problem as the chat intro).
2. Quick bar hover tooltip box above the icon is missing (`orig\q04-hover.png` vs `port\n09-qhover.png`).
3. Text log: first line listed twice; no scrollbar with arrow buttons on the right edge; the
   `ログ表示中` label without its yellow frame, too dark (`orig\q05-log.png` vs `port\n10-log.png`).
4. Save screen (5th quick bar icon): no screen background (reading view shows through), title bar not
   full width, thumbnails missing, right-hand slot headers `セーブデータ2/4` missing, excerpt clipped on
   the wrong side (`orig\q06-save.png` vs `port\n11-save.png`). Check the load screen (6th icon) too.
5. Album: confirm the imported original screenshots show (`orig\c11-album.png`).
6. Navigator: yellow frame on the selected/new node (`orig\q01.png`).
7. Tutorial prompt ending `。` and the remaining items of batch 3 not yet done.

Verify each in the real window (hidden desktop, `Invoke-Port`), run crate tests, clippy and the audit
modules, and write `notes/codex-tasks/2026-11-28-visual-batch4-RESULT.md` EARLY and update it after each
fixed item (so a shutdown does not lose the record).
