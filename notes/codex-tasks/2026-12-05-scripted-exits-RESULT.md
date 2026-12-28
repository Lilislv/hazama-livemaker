# Scripted exits ? result (in progress)

Offline investigation pending after continuation priorities. No parity claim yet. Original executable will not be launched; native checks use HazamaPortQA and the fixed save.

## Implemented and audited

- Spoiler-free scan of all 542 current scripts: three unmuted Terminate commands. Actual stored locations are `000000F2.lsb:904`, `sys-exit:0`, and `sys-quit-selection:31`. Two inbound jumps to the first are `000000F2.lsb:747` and `:899`. Some supplied locations describe different commands in the current data: `0000227A.lsb:60` is Caption, and this script contains no Terminate. No forced exit was added to it.
- The LPB project close hook was previously discarded. It is now retained and executed before a Terminate is reported to the host; explicit window close runs the same hook. Status persistence failures keep the window open and report the error instead of silently discarding progress.
- Native termination is checked even on a tick with no redraw. Scripted fullscreen state now drives borderless fullscreen and restores the previous window style/rectangle. Existing HD/DPI renderer code is preserved.
- Added `audit_scripted_exits.rs` to `sync.sh`. All three original termination opcodes pass hook/status/restart checks; the original notice block at `000000F2.lsb:895` reaches `:904`; the error-style components at `:76-77` are created. All four current tests pass (the fourth records only the expected clipboard character count, no text).
- Native verification is in progress. Initial exit QA setup exposed a fixed-save arc mismatch in the pre-existing fixture helper, which selected a chapter absent in that save. The helper now selects the fixed save's actual New node and follows its hidden pauses to visible reading before installing the audit location. Earlier unsuccessful launches are not counted as exit verification.

## Native exit check

- All three original Terminate sites were run in separate hidden-desktop launches, restoring the fixed save before each launch. Each run ended with zero game windows and a changed status file; stderr was empty. These are explicit opcode-site fixtures with normal reading setup, not claims that the entire preceding sequences have been replayed natively. Per-path native restart checks and remaining visual/timing checks follow.

## Native restart evidence

- Repeated each real termination site with the fixed save, then relaunched using its resulting QA status without restoring the fixture between exit and restart. All three exits had zero game windows and a changed status file; all three restarts created one title window. Closing those restarted windows through WM_CLOSE also exercised the project hook. Log: `target/codex-reading/continue-exit-native.log`; inspected shots `cov-exit-restart-0.png`, `-1.png`, `-2.png`.
- Fullscreen was entered using the original settings action and its confirmation. Native overlap-style bits became zero; the scripted confirmation/timeout remained live.

## continue2 regression check 2026-12-06

- Repeated all three native exit/restart fixtures on the updated engine, restoring the prescribed fixed save before each exit launch. All exits closed the game window and changed status; all restarts created one title window. Closing the restarted windows still uses the project hook. Log: `target/codex-reading/continue2-exits-native.log`.
- Full audit passed the original termination sites, notice path, error-style components and persistence checks after the back-screen image replacement and input changes. No additional exit locations or forced exits were introduced; no original executable was launched and `dist` was unchanged.
