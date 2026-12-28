# Claude fixes — 2026-12-07

## Loading screen after the credits chapter (campaign stopped after 153 chapters)
- Cause: after the credits chapter the flow Resets out of reading into `000019DD.lsb`; its `Wait 1 ms`
  (command 10, ローディング) came back from `Title::next_page` as a reader delay while `reading` was
  already false. Callers (window `advance_reading`, audit walker) drop the delay when not reading,
  so the flow stayed parked at command 11, not spinning, with only the ローディング layer.
- Fix (`src/main.rs`, `Title::next_page`): a non-spinning timed Wait while nobody reads lets the VM
  time pass (`vm.tick(ms)`) and keeps stepping.
- Check: fresh campaign, 175 chapters, 46,722 pages, no stall past chapter 194 (previous run ended at
  153). Log `target/claude-campaign-fresh.log`.

## Navigator glow cursor cut to a square
- `スクロール縦矩形` / `スクロール横矩形` load `ナビスクロールバー.gal` as a one-frame cinema. The
  scripts flicker its ZoomX/ZoomY (SetProp ids are +1: `SetProp 7` = ZoomX, `132` = ZoomY;
  value `50 + Random(拡縮値)`, 256 = 100 %). Bounds already used the zoom, but cinema sprites were
  drawn at native size and clipped to the zoomed box (a quarter of the glow).
- Fix: `Layer::zoom` (component ZoomX/ZoomY factors, `Component::zoom_scale` split out of
  `display_size`); `preview::draw_sprite` scales sprite positions, sizes, rectangles and LCM text by it.
- Check: headless 2× render of the navigator — round glow centred on the list edge as in the original.
  The /256 unit is confirmed by the original's glow size (~39 px at the scripts' values).

## Checked, no change needed
- Title copyright caption renders in full (`Ver2.0.0.4`).

Crate tests 79/79, clippy `-D warnings` clean, rustfmt clean on the edited files.

## dist/0.6.8 (2026-12-07)
- Contents since 0.6.7: loading-screen continuation after the credits chapter and navigator glow zoom
  (Claude); ending song ends and the game continues, original save slots 1-4/50 load, report puzzle
  mouse drag/snap/completion with native drag capture, sound fades reach the audio device, audit-driver
  timing fixes (Codex, see `codex-tasks/2026-12-06-next-RESULT.md`); hd.pak LRU cache (384 MB).
- Checks: crate tests 82/82, clippy `-D warnings`, full audit 137 passed / 0 failed (Codex,
  `target/codex-reading/b-full-audit.log`); 0.6.8 exe starts to the title on the QA desktop.
- Package: exe, path files and `hazama-save` copied from 0.6.7.
