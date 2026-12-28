# Codex task: everything the original engine does, in the port (horror effects included)

Rules as in `notes/codex-tasks/2026-11-28-visual-batch4.md`: offline only, no downloads, original game
read only, never launch the original EXE, `CARGO_TARGET_DIR=target/codex-reading`, real-window QA only on
the hidden desktop (`. D:\ns2\orig-copy\orig.ps1`, `Invoke-Port`), no story text / spoilers in notes
(refer to scripts by id, chapters by number). Claude owns `src/preview.rs`, `src/hdpak.rs` and the HD/DPI
code in `src/windows.rs` (render/scale/size); do not edit those parts. Everything else is yours.

The user reads the game in the port and wants to lose NOTHING compared with the original, especially the
horror moments. Reported in the real window:
1. 裏ルート (ura route) does not work (branch nodes offer it; choosing it does nothing useful).
2. Read-skip / Ctrl skip (既読スキップ, `CTRLスキップON`, the message box idle script, the
   `既読スキップ中` banner) is not implemented properly: compare with how the scripts drive it
   (`ノベルシステム\メッセージボックス\アイドル時.lsb`, `プレビューメニュー処理.lsb`, read marks in the status).
3. Horror effects at chapter ends and elsewhere must all work: screen shake (QUAKE / TpWord events),
   flashes, colour/negative/mosaic/blur style effects, transitions, PropMotion, timed Wait, movies, sounds,
   text effects, forced input blocking, anything scripted. The user saw an intense sequence at the end of a
   chapter in the original and expects the same in the port.
4. Dictionary (事典) → 出来事: on the FIRST view of an entry a screamer appears (check the scripts for the
   condition, e.g. a per-entry flag); it must happen exactly as in the original.

## Do
A. Inventory (write `notes/2026-12-05-coverage.md`, no story text): scan ALL scripts in
   `target/game-data/*.lsb` (parser: `hazama_livemaker::script::Script`) and list every command name,
   every LiveParser function id/name, every property id set or read, every TpWord token/event and command
   (including inside novel text blocks), every system variable (`@...`), with use counts and example
   script:line. For each, state the port status: full / partial (what is missing) / stub (returns a default
   or ignores it) / errors. Find stubs by reading `src/vm.rs`, `src/scene.rs`, `src/novel.rs`,
   `src/cinema.rs` (catch-all arms, constant returns, "ignore" comments, unused property ids).
B. Implement every partial/stub item that affects what the player sees, hears or can do, ordered by
   impact: items 1–4 above first, then the rest of the inventory. Keep game logic in 960x540 game units.
C. For each horror/effect item, find a place in the scripts where it is used and build a headless audit
   test (module `core_coverage` in `target/core-audit`, add to `sync.sh`) that drives the VM there and checks
   the effect state (component properties, shake offsets, motion, sounds). Then verify the visible result in
   the real window on the hidden desktop and save shots `D:\ns2\orig-copy\shots\port\cov-*.png`.
D. Crate tests, clippy `-D warnings`, fmt, full audit (campaign included). Copy the build to
   `target\port-qa`. Do not touch `dist`.
E. Write `notes/codex-tasks/2026-12-05-full-coverage-RESULT.md` EARLY and update it after every item
   (what was fixed, how it was verified, what is left).
