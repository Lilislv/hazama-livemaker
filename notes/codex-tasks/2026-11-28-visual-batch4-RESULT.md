# Visual parity batch 4 — result

Completed 2026-11-28. All seven batch-4 items were implemented and checked in the native window; batch-3 carryover was checked too.

All builds are offline in `target/codex-reading`. Native QA uses `HazamaPortQA` and the supplied `Invoke-Port` helper. Previous QA saves were moved into `target/port-qa/b4-save-backup-*` before re-importing the reference save. Original game data and screenshots remain read only. No original executable was launched, downloads made, or repository initialized.

## Changes and native evidence

1. **Chat exit:** a trailing page separator after `MESOFF` incorrectly requested an invisible click. It now continues. Idle-handler text delays reach the window scheduler, and buttonless title-movie frames remain in Title view. `b4-final-chat-list.png` and `b4-final-chat-exit.png`, followed by successful document/album entry, verify the return. The regression completes return movies and asserts that title buttons work again.
2. **Quick bar:** panel offsets now move the panel and its children together, placing the framed tooltip above the enlarged icon. Compared with `orig/q04-hover.png`. The regression checks every icon; final native captures are `b4-hover-40.png` through `b4-hover-540.png` in 50-pixel steps. All eleven were reviewed together in `target/port-qa/b4-tooltip-review.png`.
3. **History:** the final text buffer is no longer recorded again after its page separator. History retains formatting across recording, wrapping, clipping and save serialization, including legitimate identical consecutive pages. The scrollbar uses the supplied rail, knob and arrow atlases with its scripted vertical dimensions and change callback. Cinema rectangles decode pen width/colour, restoring the animated yellow label frame. Native evidence: `b4-final-log.png`, compared with `orig/q05-log.png`; arrow click and right-click return checked.
4. **Save/load:** source assignment now loads cinemas created without an initial source; completed tracks retain their final image. Horizontal/vertical image mirroring respects the mirrored anchor, restoring right-hand headers. JPEG-backed GAL images use their independent alpha plane without applying the stale editor frame colour key. Lossless icon images keep their colour key. This restores full-width title bars and preserves clean quick-bar icons. Native `b4-final-save.png`, `b4-final-save-scroll.png`, `b4-final-load.png` show backgrounds, four animated thumbnails, headers, coloured names, and scrolling excerpts clipped inside their own slot viewport. Compared with `orig/q06-save.png`.
5. **Album:** `b4-final-album.png` shows both imported original screenshots, matching `orig/c11-album.png`. Both imported files also match the original-copy files by SHA-256.
6. **Navigator:** `b4-final-nav.png` shows the new node's yellow frame. Both vertical edges were checked at RGB 255/255/0; the regression checks its scripted border. Borders are rendered consistently for image/text controls too.
7. **Tutorial and batch-3 carryover:** the prompt's ending punctuation is visible. Variable text records store decoration before link/speed; decoding that order and styling every expanded character restores the tutorial body's bold text and shared wrapping metrics. `b4-final-tutorial.png` verifies the rendered body and prompt. Settings show sliders/values/checkboxes, points and clock, with the quick bar hidden (`b4-final-settings.png`). Reference detail now obeys its fixed font size, outlined glyphs and wider cell pitch in rendering and wrapping; automatic shrinking of clipped message/memo viewports was removed. `b4-final-reference.png` shows the pink name and wider small text, compared with `orig/c04-ref-item.png`. `b4-live-people.png` confirms translucent silhouettes against `orig/c07-people.png`; `b4-final-title-hover.png` confirms purple hover. Title intro is exercised on startup and return. Quick-panel entry also exposed a fade with no remaining idle components; the window now resumes its interrupted modal handler directly after its text stack is reset, and a live regression covers dictionary/reference/document entry. Settings Esc closes only the menu; `b4-final-hidden.png` / `b4-final-restored.png` verify Space hiding/restoring the message and quick bar.

The optional Esc fade was left unchanged. Reading Esc and navigator Esc still return to the title (`b4-final-reading-esc.png`, `b4-final-navigator-esc.png`). Font rasterization is not pixel-identical to the supplied original: the reference detail's first small-text line spans about 468 px versus 478 px in the original (previously 445 px). No fonts were downloaded. Animated frame/opacity phases also differ between separately timed captures.

Shots above are under `D:/ns2/orig-copy/shots/port/`; original comparisons are under `shots/orig/`.

## Regression coverage and validation

Engine changes: `src/main.rs`, `windows.rs`, `vm.rs`, `scene.rs`, `preview.rs`, `cinema.rs`, `gal.rs`, `novel.rs`, `text_layout.rs`.

Added unit coverage for panel pivots/mirrored anchors, styled/repeated history pages, scrollbar arrow steps/clamping, held cinema keyframes, variable decoration field order and expanded-variable styles. The actual-asset regression checks opaque JPEG title-bar edges alongside the existing lossless icon transparency checks.

Added `target/core-audit/audit_visual_batch4.rs` to `sync.sh`; its five tests check live chat exit through working title controls, quick-panel entry, all quick-bar tooltips, single/style-preserving history entries and scrollbar geometry, all save/load thumbnails and right headers, opaque title-bar edges, tutorial variable formatting, the navigator frame, and reference detail font properties/pitch. Existing batch-3 tests also cover imported album screenshots, title intro, reference name colour and silhouette opacity. The settings regression now checks its actual actions, six sliders and absence of quick-menu layers rather than counting the incorrectly overlaid quick icons.

- `cargo test --offline --release`: passed, **64 tests** (46 library, 1 binary, 17 integration).
- `cargo clippy --offline --release -- -D warnings`: passed.
- `cargo fmt --check`: passed.
- Full application audit, including the fresh campaign: **37 passed**, zero failed or filtered, 309.44 seconds.
- Release build copied to `target/port-qa` and `dist/0.5.9/windows-x64`; all three executable hashes match.

Logs: `target/codex-reading/b4-final-crate.log`, `b4-final-clippy.log`, `b4-final-build.log`, `b4-complete-audit.log`. Existing missing/malformed campaign resource warnings remain recorded in the audit log; the audit harness also has an existing unused-helper warning. Root clippy passes with warnings denied.

Tested executable SHA-256: `689BA679D3CE635475FE59D3AAB2B474CF33E6451B290CFB7D4176141B7B3475`. The previous distribution executable is backed up at `target/codex-reading/b4-previous-dist.exe`; distribution saves were not changed.

