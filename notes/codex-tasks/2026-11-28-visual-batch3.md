# Codex task: visual parity batch 3 (after the usage limit)

Same rules and tools as `notes/codex-tasks/2026-11-28-visual-batch2.md` (read it first). Batch 2 stopped
at the usage limit without a RESULT note; its source changes are in place and were checked by Claude in
the real window:
- fixed: message text metrics and wrapping (`port\z04-page.png` vs `orig\o24-page.png`), green glossary
  words, `New!!` labels, navigator hover panel/row highlight/frame (`port\z02-hover.png`), start dialog
  hover colours (`port\z03-dlg-hover.png`), settings menu sliders/values/checkboxes (`port\z06-menu.png`).
- Claude afterwards changed Esc: while reading, the `ESC` idle component is skipped in `run_idle`
  (`src/main.rs`) and the window rebuilds the title (`src/windows.rs`, `ESC_CONSUMED`,
  `Vm::key_suppressed`); Esc that closes the settings menu does not leave the scenario. Keep this
  behaviour (verified: reading Esc -> title, menu Esc -> menu closes, navigator Esc -> title).

Still to fix, each verified with a real-window shot compared with the original shot:
0. BLOCKER: 雑談 from the title hangs in the real window. Title → 雑談 (150,465) → intro line →
   click: the original slides the guide to the left and shows the topic list with icons, page `1/2`,
   `新しい話題`, help/notice/exit buttons (`orig\c14-chat.png`); the port stays on an empty blue
   message box, caption "меню игры", clicks do nothing (`port\c14-chat.png`, `port\c16-chat.png`).
   The headless campaign chat passes, so look at what the window path (Menu view, `tick()`, live
   waits/motions from the black-screen fix) does differently. Also: an extra green `NEXT` mark after
   the intro text and a red dot at the top-left of the `談話室` heading (`port\c12-chat.png` vs `orig\c13-chat.png`).
0b. Reference item detail (`orig\c04-ref-item.png` vs `port\c03-ref-item.png`): the person name after
   `人物:` is pink in the original, nearly invisible dark grey in the port; the small info text at the bottom
   uses the original's wider fixed pitch (the batch-2 text metrics apply only to the message box so far;
   apply them to captions/labels too, incl. the `New!!` labels, `orig\c06-dict.png`).
0c. Dictionary → 人物 (`orig\c07-people.png` vs `port\c07-people.png`): the coloured silhouettes are
   semi-transparent in the original, opaque in the port (object alpha/blend).
0d. Title intro animation: on start and on every return to the title, the original first shows only the
   mask, then builds the logo and buttons (`orig\c00.png`, `orig\c05.png`); the port shows the finished
   title at once (`port\c05.png`).
0e. Document → アルバム: the original shows the screenshots taken in the original game; the port shows
   `Empty` because it only reads its own `hazama-save\SS`. Import the original screenshots once (read
   only, copy into the port's save folder), like `save.dat` is imported.
0f. Quick bar hover (`orig\q04-hover.png` vs `port\q04-hover.png`, mouse over the 3rd icon at 140,528):
   the original enlarges the icon in a frame and shows a two-line tooltip box above it; the port shows
   nothing. Check every icon.
0g. Text log (`orig\q05-log.png` vs `port\q05-log.png`): the port lists the first line twice (duplicate
   history entry), uses the narrow text metrics, has no native-style scrollbar with arrow buttons along
   the full right edge, and the `ログ表示中` label lacks its yellow frame.
0g2. Save screen from the quick bar (5th icon, 240,528; `orig\q06-save.png` vs `port\q06-save.png`):
   the port has no screen background (the reading view shows through), the title bar is not full width,
   the save thumbnails are missing, the right-hand slot headers (`セーブデータ2/4`, right-aligned red
   bars) are missing, the person names are not coloured (pink/yellow in the original), and the excerpt
   line is clipped from the other side (the original shows the end of the excerpt inside the box). Check
   the load screen (6th icon) the same way. Port saves are in `target\port-qa\hazama-save`.
0h. Navigator: the selected/new node still has no yellow frame (`orig\q01.png` vs `port\q01.png`).
1. Title button hover colour: purple in the original (`orig\o04.png`), dark red/brown in the port
   (`port\e05-title-hover.png`). Find the colour/tone/blend property on the hover image and implement it.
2. The quick bar is drawn over the settings menu (`port\z06-menu.png`; original `orig\o17-rclick.png`
   shows the points bar and clock there instead). Hide it like the scripts do.
3. Tutorial prompt `左クリックまたはEnterキーを押してください。` ends with `。` in the original
   (`orig\o05.png`); the port (`port\z00-tut.png`) cuts it or covers it.
4. Esc while reading: the original fades to black with a cancel sound before the title. Optional: make the
   port play that fade too without the stranding problem described above (only if it stays reliable).
5. Then continue down `notes/2026-11-28-pc-compare.md` and compare more screens yourself with the
   ORIGINAL shots already captured; do not launch the original.

Run crate tests, clippy, your audit modules, copy the build to `target\port-qa`, verify. Write
`notes/codex-tasks/2026-11-28-visual-batch3-RESULT.md`.
