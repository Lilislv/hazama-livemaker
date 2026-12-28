# Codex task: visual parity batch 2

Same rules and tools as `notes/codex-tasks/2026-11-28-black-screen.md` (read it and both RESULT notes
first). Use `CARGO_TARGET_DIR=target/codex-reading`. Real-window QA on the hidden desktop with
`. D:\ns2\orig-copy\orig.ps1` + `Invoke-Port` (copy your build to `target\port-qa` first). Reference
shots of the ORIGINAL are already in `D:\ns2\orig-copy\shots\orig\` (do not launch the original).
Full list with context: `notes/2026-11-28-pc-compare.md`. No story text or spoilers in notes.

Fix, in this order, each verified by a real-window shot compared with the original shot:

1. Message text metrics (`orig\o24-page.png` vs `port\y03.png`, same page). The original glyphs are
   bolder, with a wider fixed character pitch and a larger line height, so lines wrap at different
   characters. Find the TpWord/message box properties that set font weight, pitch/spacing and line
   spacing (and their defaults from `live.lpb`/the novel system scripts) and apply them in rendering and
   in the shared wrapping/cursor code (`src/text_layout.rs`). Also check the tutorial page
   (`orig\o05.png`: body text with spacing, heading, prompt ending with `。`).
2. Keyword colouring: glossary words appear in green in the original (same shot). The port draws them
   white. Implement the TpWord colour/link tokens the scripts use.
3. Page separator line under the text: brighter and positioned below the last line in the original.
4. `New!!` labels (blinking red/yellow): before the tutorial heading (`orig\o05.png`, `o06-nav.png`) and on
   new navigator nodes (`orig\o08-nav.png`). Missing in the port.
5. Navigator: hovering a node shows an info panel with thumbnail, highlights the timeline row in yellow,
   and frames the node (`orig\o09-node.png`); the selected node has a yellow frame (`o08-nav.png`).
6. Button hover colours: title button turns purple (`orig\o04.png`, port turns dark brown:
   `port\h02-title-hover.png`); start dialog 開始 turns white with red text on hover (`orig\o10-read.png`).
   Probably a colour/tone/blend property on the hover image.
7. Right-click settings menu (`orig\o17-rclick.png` vs `port\codex-final-menu.png`): slider knobs (mask
   images) and the numeric values (text speed, auto speed, window opacity) are missing; slider rails look
   different; the quick bar must not be drawn over the menu.

Run crate tests, clippy and your audit modules. Write
`notes/codex-tasks/2026-11-28-visual-batch2-RESULT.md` with what is fixed (with shot names) and what is not.
