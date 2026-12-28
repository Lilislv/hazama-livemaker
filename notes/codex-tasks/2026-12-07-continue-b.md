# Codex task: finish the 2026-12-06 batch, items 3-4 (2026-12-07, after the usage-limit reset)

Your previous run (`2026-12-07-continue.md`) finished items 1-2 (see `2026-12-06-next-RESULT.md`) and
stopped at the usage limit in the middle of item 3. Your partial item-3 edits are still in `src`
(e.g. the default integer zoom of 256 in `scene.rs`, `component_defaults_tests`, report QA scripts in
`target/codex-reading/report-*.ps1`). Same rules as before (offline, original data read only, never
launch the original executable, no story text in notes, do not touch `dist`, `CARGO_BUILD_JOBS=6`, at
most one campaign audit at a time). Close every QA window you open before you finish.

Claude changed meanwhile (keep these):
- `src/main.rs` `Title::next_page`: a non-spinning timed Wait while not reading ticks VM time and keeps
  stepping (fixes the loading-screen stop after the credits chapter).
- `src/scene.rs` `Layer::zoom` + `Component::zoom_scale`, `src/preview.rs` `draw_sprite`: cinema sprites
  follow the component's ZoomX/ZoomY (navigator glow cursor). Integer zoom stays 256 = 100 %.

Do:
0. FIRST: the full audit on the current tree (Claude, 2026-12-07 ~11:30, log
   `target/claude-full-audit.log`) has 2 failures that were passing on 2026-12-06:
   - `core_coverage::fixed_save_native_skip_fixture` → `Error: "skip button"` (no スキップボタン after the
     skip.json seed);
   - `core_deep_audit::encyclopedia` → after ヘルプ pick 0, `expected clean return to Title from ヘルプ;
     reading=false buttons=[]`.
   They still fail with Claude's `next_page` change disabled and with the default integer zoom of 256
   disabled, so they come from the item-1/2 or partial item-3 edits. Fix them before anything else.
3. Report puzzle: dragging parts with the mouse, `スナップ判定`, completion (`0000001E.lsb` ~3095-3170)
   unlocking the next side story — headless audit plus real-window check with mouse drag.
4. Remaining coverage inventory items.
Then run the full crate suite, clippy `-D warnings`, `cargo fmt` on files you edited (also format
`examples/inspect_original_slots.rs`), and the full audit. Update `2026-12-06-next-RESULT.md` after each
item (technical only).
