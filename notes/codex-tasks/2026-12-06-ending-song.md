# Codex task (queued): ending song — rename, playback position, end detection

Rules as before; no story text. Found by Claude while driving the campaign to the final scenarios
(audit `CAMPAIGN_FORCE_GAIDEN=1`, see `target/core-audit/audit_campaign.rs`).

The ending/credits script `00000FCF.lsb` runs long PropMotions (30–120 s) and then
`Wait (Exists("エンディング") == true)` at `00000FCF.lsb:83` (waits while the component exists), and
`MovieStop "エンディング"` at `:109`. `00001533.lsb:32` does `SetProp "BGM" 0 "エンディング"` — the playing
BGM sound component is RENAMED to `エンディング`. The clock idle script `000023C1.lsb:39-106` reads
`GetProp("エンディング", 44)` (playback position) to show timed lyrics/song title and fades them out.

Needed in the port (headless AND window):
1. `SetProp(sound, 0 /* name */, new)` renames a sound/movie component and its audio track (Exists,
   GetProp, MovieStop, ObjDel must follow the new name).
2. Property 44 of a playing sound reports its playback position in ms (from the audio player in the
   window; headless: advance with VM time), so the lyrics timing works.
3. A non-looping sound disappears (Exists false) when it finishes playing; headless uses the decoded
   duration. Otherwise the credits wait forever (the campaign audit stalls there now:
   "READ stalled at 00000FCF.lsb:82 … spinning=true").
Add audit coverage and verify in the real window that the credits end and the game continues.
