# Full coverage task — result (in progress)

Started 2026-12-05. This is a working record, updated as items are verified.

## Constraints

Offline builds only, with CARGO_TARGET_DIR=target/codex-reading. Original game data stays read only; never launch the original executable. Native QA uses only HazamaPortQA and Invoke-Port. Do not edit src/preview.rs, src/hdpak.rs, or the HD/DPI rendering/scaling/sizing code in src/windows.rs. Do not touch dist. Notes contain no story text.

## Work and evidence

- Read the requested task and preceding visual QA instructions. Repository has no .git directory. Inventory and implementation investigation started.

## Remaining

- Generate complete script/function/property/TpWord/system-variable inventory with counts, script IDs/lines, and implementation status.
- Investigate and repair ura routing, read/Ctrl skip and read marks, all scripted effects and dictionary first-view behavior.
- Add core_coverage audit module and wire sync.sh; run effect tests and hidden-desktop native QA with cov-* screenshots.
- Run crate tests, clippy with warnings denied, fmt, full audit including campaign; copy verified build to target/port-qa.

## Item update: read-mark import

- Decoded the original Status103 read table: per-script parallel arrays of TextIns instruction indices and page ordinals, followed by a bookmark. All 32 tables in the imported fixture parsed; the bookmark is preserved.
- Text-start callbacks now receive the actual read flag. Completed pages add marks; marks remain global across slot loads. Read-state audit using the real chapter script passes. Unit tests cover table encoding, deduplication, and malformed input.
- Whole-script inventory now also records original TpWord tags, condition references, speed references, and configured versus merely declared component properties. All 542 scripts and 1,138 novel blocks parse.
- Still checking page-boundary behavior, skip cancellation/banner, and native QA. This update is not a full-parity claim.

## Item update: ura routing and dictionary

- Added right-button-release dispatch (property 40) and prevent release-only controls from activating a background on button-down. Unconditional TextIns commands now ignore optional controls that were not created, before expanding their variables.
- The ura audit now uses a valid route-table record (id 158), opens the original confirmation, and starts the original scenario with the ura flag set. An earlier synthetic fixture exposed a nonexistent route; it was corrected rather than treating that run as success.
- Direct database getters now select the matching record of their named table. The dictionary handler reads another field of that selected record to decide whether to start its effect.
- The dictionary audit uses entry id 6 and the original handler/idle script at 00001878.lsb:1505 and :2352. It observes the delayed face image, looping sound request, and the script's seen flag. The condition in these scripts is an entry metadata field plus the global disable flag; do not replace it with an invented one-shot trigger.
- Idle scheduling was raised from 100 ms to the window timer cadence. PLUSX/PLUSY offsets now affect layers, and parent alpha affects descendants.
- Native verification of these items is still pending. One initial hidden-desktop capture exists, but it does not verify the effects.

## Item update: effect execution (in verification)

- Live novel events now run the game's original event scripts when the message component supplies that handler. This exercises the scripted shakes, transitions, sounds, waits and flags through VM commands. Static capture and custom components retain the direct event fallback.
- Added screen transition state and bitmap composition outside the protected renderer. The original factory's 0..38 ID-to-class mapping was recovered through static inspection; exact visual fidelity and parameter coverage still need native checks. Do not equate endpoint tests with original-renderer parity.
- Read-page timing metadata is retained and passed to native reveal. Negative speed semantics still require verification. Sound tracks now participate in Exists, and finished registered sounds can replay through MediaPlay.
- Current core_coverage tests pass for imported read marks, skip/banner/cancel, a valid ura flow, dictionary effect state, and quake plus a colour-overlay sample. Existing live startup/chat regressions have exposed further scheduler differences and are being investigated; the full task is not complete.

## Continuation 2026-12-05

- Read continuation priorities; preserving the Box alpha, frame pacer, DPI and protected renderer changes. Fixed native fixture: `dist/0.6.5/windows-x64/hazama-save` (copied into QA before each run).
- Baseline offline crate tests pass: 50 library, 1 binary, 17 integration. Remaining coverage/native and scripted exits are still in progress.

## Continuation: fixed-save startup and text layers

- Reproduced the reported new-node startup black screen using the prescribed save in the hidden native window. It parks at a hidden text pause in `000004A7.lsb:12`; visible-message-only input gating discarded the input required to continue. `reader_ready` now permits scripted text pauses without a visible message box, while preserving modal and event-blocking gates.
- Added `core_coverage::fixed_save_new_chapter_live_start`, using the fixed save, selecting its actual New node, using live timed playback, asserting that hidden pauses accept input, and reaching visible reading. Passed. Native Enter advances from the parked black screen to background/text (`cov-fixed-after-hidden-input.png`). This preserves the script pause rather than automatically skipping it.
- Shadow text now uses the same wrapping and pitch as the foreground, without adding a second Message control. Caption size now accounts for the border flag used by rendering; native title suffix is checked below.
- Full offline audit in progress; the first pass passes the campaign, live startup/chat, ura, dictionary, wipe and quake/flash checks. A cursor-position assertion exposed synthetic shadow classification and has been corrected; rerun pending.

## Continuation: native clipboard and fullscreen

- Reading and document clipboard checks now compare a normalized content hash and UTF-16 character count against the exact headless fixture/document source, without recording the text. Both passed. Clipboard formats were cloned before each check, F7 was disabled afterward, and the original clipboard text was confirmed restored; the document-path QA configuration was also restored. Logs: `continue-clipboard.log` and `continue-clipboard-doc.log` under `target/codex-reading`.
- Fullscreen was exercised through the original settings action: window overlap-style bits changed from CF0000 to zero, and the original confirmation appeared (`cov-fullscreen-confirm.png`). The script's timeout rollback remains enabled.
- Native exit/restart checks: each of the three Terminate fixtures closes and persists status; each subsequent real launch creates the title window. Captures `cov-exit-restart-0.png` through `-2.png`; log `continue-exit-native.log`.

## Continuation 2026-12-06 (continue2)

- Resumed the six items in `2026-12-05-continue2.md`. Source contains unrecorded continuation changes (fixed-step idle scheduler and additional QA fixtures); these are being verified rather than counted as completed work. Baseline offline crate tests pass.
- Original executable remains unlaunched, game data read only, `dist` unchanged. Native checks restore the prescribed 0.6.5 save before each launch. Protected renderer and HD/DPI code remain outside this task's edits.

### continue2 item 1: original idle clock

- Static inspection (never executing the original) recovered `ApplicationEventsIdle` at VA `0x1be870`, its step routine at `0x1be6e4`, the 16 ms budget at `0x1c30f8`, and default frame divisor 1 at `0x1cdf24`. The 15 ms value at `0x1c30fc` is subtracted from elapsed time for overrun accounting, not an additional delay. The sleep subtracts work time from the 16 ms budget.
- Retained the existing elapsed-time fixed-step scheduler, independent of display frequency. Corrected suspension handling so a pause over 300 ms discards callbacks before running a burst. Cadence and suspension regressions are in `windows.rs`.
- Found a separate native speed symptom: a resumed effect left its expired deadline in the existing Reading view. Clearing it when a page requests input prevents unintended advancement. The guide now remains at the original page pause (`0000001C.lsb:2421`) in native trace. `continue2-guide-trace3.log`; `cov-c2-guide-seq-6.png`. Guide layering remains under investigation.

### continue2 item 3: badge placement (verification ongoing)

- Reproduced the badge obscuring the route button in a native fixture. The LCM text image has pixel height 40 and scale 0.8 inside a 32 px stage. Treating its height as points enlarged it; treating its bottom anchor as a top anchor placed it over its parent. Corrected the conversion and anchor in Cinema sprite metadata, without changing the protected renderer. Native original-small-badge comparison and route-button screenshots are being checked.
- Corrected the native ura fixture: actual fixed-save routing no longer silently sets every route flag to 3. A separate explicit `unlock_ura` fixture option is reserved for the synthetic New-badge case. Actual fixed-save navigator offers the route button without this override (`cov-c2-ura-fixed.png`).

### continue2 item 2: guide flow and CG replacement

- Root cause of the missing/covered guide was back-screen replacement registration. The original CHANGECG handler reads outgoing geometry/priority as `NAME_2` while evaluating the incoming image. The port overwrote `NAME`, so those reads returned defaults (native portrait priority 0, under the navigator movie). The VM now reserves the outgoing name before property evaluation. Renaming also preserves named motions and child links.
- Added a fixed-save guide regression after hovering a New node: dialogue waits for input, guide priority is at least 600, and it draws after the navigator background. Native trace confirms priority 600 with the original placement. Inspected `cov-c2-guide-seq-6.png`: aligned foreground/shadow, guide over the dimmed navigator, hover information behind the modal content. Enter opens settings; the close button returns to the navigator (`cov-c2-guide-settings.png`, `cov-c2-guide-return.png`).
- Hover tracking now recognizes leave-only controls and remembers shields created by OnMouseIn for later OnMouseOut. No game script or story content was changed.

### continue2 item 6: input coverage

- Implemented native OnKeyUp and OnKeyRepeat dispatch, and writes to `@ActiveCompo`. Text entry now checks the underlying editable control and PR_READONLY; derived Memo-layout text shadows can no longer be selected as editable text. Added regressions for shadows/read-only controls and distinct down/up/repeat callbacks. Broader input/native verification continues.

### continue2 item 3: native badge verification

- Inspected `cov-c2-ura-new-visible.png`: the synthetic New route badge is visible above the button, and the button label is unobscured. Graphic owners now allow decorations to extend outside their bounds; explicit clip properties and text viewports still clip. The actual fixed-save route test uses no route-flag override.

### continue2 item 4: native ura and read skip

- Actual fixed-save ura selection opens its original confirmation (`cov-c2-ura-confirm.png`) and reaches visible scenario reading (`cov-c2-ura-reading.png`), with no unlock override.
- Found and fixed a native-only read-skip cancellation: the activation click remained in @LClick after the button callback and was immediately consumed again by the message idle handler as a cancellation. Component click dispatch now consumes that gesture after the callback. A regression includes the native click code before activation and checks that the next idle leaves skip enabled.
- Native trace from the imported-read-mark fixture records Flag(1), skip=true, text advancement, and skip=false after cancellation. The last active cursor and first canceled cursor are both 100; the final 30 frames have one cursor value. Logs: `continue2-skip-before.log`, `continue2-skip-after.log`; shots `cov-c2-skip-active.png`, `cov-c2-skip-cancel.png`. Initial attempts made during the fixture's scripted entrance waits were not counted as verification.
- Ctrl native fixture advanced from cursor 20 to 100 and remained stable after release; final-build repeat and screenshot inspection follow.

### continue2 item 6: runtime function gaps

- Added CopyArray (including @ParamStr), CopyMem preserving destination shape, GetItem, EncodeDate with the Delphi epoch, and EncodeTime with field validation. Tests cover call-parameter arrays, nested memory copies, date epoch and century leap-year validation. `function_sites.rs` scans exact call signatures without emitting string literals or novel text.
- Refreshed the inventory from current source, including implemented original dimensions/component type, read-only input, key release/repeat and active-component writes. Remaining partial/stub/error entries are still gaps; no full engine-parity claim.

### continue2 item 5: renderer boundary isolated natively

- Compared the original navigator reference `orig/o09-node.png` with current fixed-save captures. The original shows the scripted thin timeline line, without the two extra grey horizontal bars.
- Both reported artifacts were reproduced in the port: navigator bars and the lighter rectangle at the reading box's right edge. They disappear with base-resolution rendering and with the QA game's CPU affinity temporarily restricted to one core; the bars/rectangle return after restoring normal affinity. Affinity was restored in a finally block after each check. This isolates the defect to parallel HD rendering rather than script placement or the original assets.
- Evidence: `cov-c2-bars-hd.png`, `cov-c2-bars-base.png`, `cov-c2-bars-one-core.png`, `cov-c2-bars-restored-cores.png`, `cov-c2-reading-one-core.png`, `cov-c2-reading-restored-cores.png`. Reduced inspection copies are under `target/codex-reading/continue2-*`.
- NOT fixed in this pass: `preview.rs` owns the banded render path and is explicitly reserved for Claude by the task. No affinity workaround, renderer change, or HD/DPI change was shipped. `preview.rs` and `hdpak.rs` retain their original hashes/timestamps.

### continue2 validation and remaining work

- Final offline crate suite: 55 library + 3 binary + 19 integration = 77 passed. Release clippy with all targets and `-D warnings` passes; fmt check passes.
- Full offline audit snapshot: 55 shared library tests + 66 binary audit tests passed, including `core_campaign::fresh_campaign`, live startup/chat, imported read marks, effects, native fixtures and scripted exit checks. Log `target/codex-reading/continue2-final-audit.log`. The snapshot uses the same source and audit modules; `continue2_audit.py` isolates generated files from concurrent core-audit work. Its separate audit version also avoids Windows locking another running audit executable. One diagnostic relink collided with a running audit before that isolation adjustment; it was rerun successfully and was not counted as a passing run.
- Final native Ctrl repeat: imported-read baseline cursor 20, active cursor 100, released cursor 100. The final 30 complete trace frames have one state. `continue2-ctrl-before.log`, `continue2-ctrl-active-trace.log`, `continue2-ctrl-after.log`.
- Repeated all three native termination/restart fixtures with the current build. Each exit had zero game windows and a changed status file; each restart created one title window. `continue2-exits-native.log`. No original executable was launched.
- Current release executable is copied to `target/port-qa`; its hash matches `target/codex-reading/release/hazama-livemaker.exe`. The QA clipboard hook remained disabled (no doc-text configuration and no F7 invocation). `dist` is unchanged.
- Task remains IN PROGRESS. Item 5 needs the owner of the protected parallel HD renderer. Item 6 is not exhausted: the inventory still explicitly lists remaining media state/playback, animation/control variants, text playback/layout, effect fidelity/parameters, platform integration and unsupported generic functions. The added functions/input support and passing campaign do not establish full parity for those remaining forms.
- End-of-pass cleanup: QA window closed through WM_CLOSE, the prescribed fixed save restored and hash-checked, release/QA executable hashes matched. `continue2-cleanup.log`. No test window remains open.
