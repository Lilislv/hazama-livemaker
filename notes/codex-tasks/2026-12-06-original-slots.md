# Codex task (queued): load the original game's save slots in the port

Rules as in `notes/codex-tasks/2026-12-05-continue2.md` (offline, original data read only, no spoilers).

The port imports the original `save.dat` status once (progress, read marks, settings), but the original
save slots cannot be loaded: the save/load screen lists them (metadata is in the status database), yet
loading does nothing because `Vm::read_slot` only reads the port's own `hazama-save\slotN.dat`.

`save.dat` is a VFF archive (read it with `hazama_livemaker::archive::Archive`); test copy:
`D:\ns2\orig-copy\save-at-copy.dat`. Entries: `GAMESAVEDATA1..4` (save slots), `GAMESAVEDATA50`
(scenario → reference jump), `GAMESAVEDATA150`, `STATUSSAVEDATA` (Status103, already supported).
`GAMESAVEDATA1` starts: `ca 00 00 00` (version 202?), `01 00 00 00` + `31` (slot "1"), then the current
script name `0000227A.lsb` (length-prefixed), position `d3 00 00 00`, screen size 960/540, a count, and the
serialized component list (`BASE0`, …) — i.e. a full LiveMaker VM snapshot (position, call stack,
variables, components with properties, sounds).

Do: decode GAMESAVEDATA (use pylivemaker knowledge only from memory/reasoning; no downloads), map it onto
the port's `SaveSlot` (page/index/frame/returns/variables/database/scene/sounds), and make `GameLoad` fall
back to the imported original slot when no port slot exists (import once into `hazama-save\slotN.dat`).
Verify by loading each original slot headless (reading continues at the saved page) and in the real window.
