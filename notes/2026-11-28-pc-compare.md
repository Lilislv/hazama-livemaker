# 2026-11-28: port vs original, side by side on the PC

How: the original COPY (`D:\ns2\orig-copy\game`, own save) runs on the normal desktop and is driven
with real input (`D:\ns2\orig-copy\orig-desk.ps1`: `Start-OrigDesk`, `Desk-Click/RClick/Key/Wheel/Shot`,
menu strip 22 px). The port runs on the hidden desktop `HazamaPortQA` from `target\port-qa`
(`orig.ps1`: `Start-Port`, `Invoke-Port 'shot|click|rclick|key|wheel|char ...'`; the port reads window
messages, so posted input works). Windows Sandbox does not connect on this PC (put aside).
Shots: `D:\ns2\orig-copy\shots\orig\o*.png` and `...\shots\port\*.png`. Both start from the same save (arc 1).

## Same in both
- Title screen layout and buttons; navigator layout (timeline list, node chart, progress, points, clock).
  The clock is not wall time in the original either.
- Node dialog with the yellow silhouette and white noise; the posterized chapter backgrounds.
- Enter advances the tutorial; R opens the reference; Esc in the navigator returns to the title.

## Status (morning)
- Fixed by Codex and checked in the real window (build `dist/0.5.9/windows-x64`): right-click settings
  menu opens/closes, Space hides/restores, history (wheel up / Up / quick bar log), Ctrl/AUTO, A/S/C keys,
  quick bar icon transparency, wait triangle after the text, chapter title card, no black-screen hang.
  Details: `codex-tasks/2026-11-28-reading-input-RESULT.md`, `2026-11-28-black-screen-RESULT.md`.
- Batch 2 (Codex, stopped at its usage limit, checked by Claude in the window): text metrics and
  wrapping, green glossary words, `New!!` labels, navigator hover panel/frames, start dialog hover
  colours, settings menu sliders/values/checkboxes. In `dist/0.5.9`.
- Claude: Esc while reading returns to the title (the game's `ESC` idle jump stranded the view after
  the input changes), Esc in the settings menu only closes it, Esc in the navigator stays the game's.
- Left for batch 3 (`codex-tasks/2026-11-28-visual-batch3.md`, queued for 08:52): title hover colour
  (purple), quick bar over the settings menu, `。` at the end of the tutorial prompt, optional Esc fade.

## Second pass (other screens, shots `c*.png`)
- Same: reference grid and filters, dictionary menu, document screen, memo editor (except the native
  scrollbar and the edit font), chat intro.
- Wrong: 雑談 topic list never appears in the port (blocker); reference item person name colour and
  small text pitch; dictionary 人物 silhouettes opaque instead of translucent; `New!!` letter spacing;
  no title intro animation; album does not show the original's screenshots; quick bar hover
  (enlarged icon + tooltip) missing; text log duplicates the first line, no scrollbar/frame; quick save
  screen without background, thumbnails, right-hand headers and name colours; navigator node frame. All queued in
  `codex-tasks/2026-11-28-visual-batch3.md`.

## Evening (batch 3 checked, batch 4 started)
- Batch 3 (cut off by shutdown, checked in the window): 雑談 topic list works, title intro movie,
  purple title hover, coloured person names, quick bar icon enlarges. Copied to `dist/0.5.9`.
- Batch 4 (`codex-tasks/2026-11-28-visual-batch4.md`): leaving 雑談 hangs on the bow, quick bar
  tooltip, text log duplicate/scrollbar, save screen background/thumbnails/right headers, album,
  navigator node frame, tutorial `。`.

## Batch 4 checked by Claude (real window, `shots/port/m0*.png`)
- OK: leaving 雑談 returns to the title; quick bar tooltip; save screen (background, thumbnails, right
  headers, name colours, full-width title bar); tutorial prompt.
- Still wrong: the text log lists the first two lines of the current page twice (`m05-log.png`);
  the yellow frame of the selected/new navigator node is not visible (`m03-nav.png` vs `orig\q01.png`);
  text is still slightly narrower than the original (Codex: 468 vs 478 px on the reference line).
- Note: the QA save in `target\port-qa\hazama-save` advanced during Codex's QA (a later chapter);
  Codex backed up the earlier state.

## Differences (port is wrong)
1. Title: hovering a button turns it purple and shows an underlined hint to the right. The port shows
   the hint, but the button turns dark brown instead of purple (colour/tone effect on the hover image).
   Shots `orig\o04.png` vs `port\h02-title-hover.png`.
2. Tutorial and navigator: the blinking `New!!` label is missing (before the tutorial heading, on new
   chart nodes). The selected node has a yellow frame in the original.
3. Navigator: hovering a node shows an info panel with thumbnail and highlights its timeline row
   in yellow; the port goes straight to the start dialog on click.
4. Start dialog: hovering 開始/キャンセル turns the button white with red text.
5. Chapter start: the original shows a title card (arc, chapter, person, date in red with underline,
   petals, silhouette) for several seconds, then a black fade, then the background. Not seen in the port.
6. Text: the original glyphs are bolder with wider letter spacing (fixed pitch), so line breaks fall
   elsewhere; the tutorial prompt ends with `。` which the port does not show.
7. Wait cursor: a blue triangle right after the last character; the port draws it at the line start.
8. Quick bar: icons only; the port draws black/red/white 40x40 boxes behind some icons.
9. Right click while reading: settings menu (text log, read skip, auto, fullscreen, display mode,
   text/auto speed, BGM/ambient/SE volume, window opacity, checkboxes, tutorial, quit scenario);
   right click again closes it. Port: nothing happens (Codex task `codex-tasks/2026-11-28-reading-input.md`).
10. Space hides the message window and the quick bar; a click brings them back.
