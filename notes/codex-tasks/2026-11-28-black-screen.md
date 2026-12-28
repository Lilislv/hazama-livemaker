# Codex task: chapter start goes black forever in the real window (regression)

Same rules as `notes/codex-tasks/2026-11-28-reading-input.md` (read it and its RESULT first).
Use `CARGO_TARGET_DIR=target/codex-reading`.

## Regression
After the reading-input changes, starting a chapter in the real Windows window turns the screen black
and it stays black: clicks, Enter, Esc, right click do nothing; the caption stays "сценарий"; the process
is idle (no CPU) and responding. Before those changes the same steps showed the chapter background
and text. stderr only has a warning about a missing tutorial image (`ImgNew ... missing, left empty`).

## Reproduce in the real window (hidden desktop, does not disturb the user)
PowerShell 5.1:
```powershell
. D:\ns2\orig-copy\orig.ps1
# build, then copy target\codex-reading\release\hazama-livemaker.exe to D:\ns2\livemaker\target\port-qa\
Get-Process hazama-livemaker -ErrorAction SilentlyContinue | Stop-Process -Force
[void][HazamaOrig]::LaunchCommand('HazamaPortQA', 'cmd.exe /c "D:\ns2\livemaker\target\port-qa\hazama-livemaker.exe 2> D:\ns2\livemaker\target\port-qa\stderr.log"', 'D:\ns2\livemaker\target\port-qa')
# if the agent is not running: [void][HazamaOrig]::LaunchCommand('HazamaPortQA', 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File D:\ns2\orig-copy\port-agent.ps1', 'D:\ns2\orig-copy')
Start-Sleep 7
Invoke-Port 'click 150 288'; Start-Sleep 4      # title: start
Invoke-Port 'key 13'; Start-Sleep 3             # tutorial page -> navigator
Invoke-Port 'move 500 230'; Start-Sleep 1; Invoke-Port 'click 500 230'; Start-Sleep 2   # chapter node -> dialog
Invoke-Port 'move 260 337'; Start-Sleep 1; Invoke-Port 'click 260 337'                  # 開始
Start-Sleep 6; Invoke-Port 'shot D:\ns2\orig-copy\shots\port\x.png'                      # black
```
Agent commands: `shot <png>`, `click x y`, `rclick x y`, `move x y`, `key <vk>`, `keydown/keyup <vk>`,
`wheel <delta> x y`, `char <text>`, `windows` (lists windows with captions).
The port's save folder there is `target\port-qa\hazama-save` (delete it to start again from the imported
save `D:\ns2\orig-copy\save-at-copy.dat`). Do NOT touch `D:\ns2\orig-copy\game` or launch the original.

## Expected (original, shots `D:\ns2\orig-copy\shots\orig\o12-read.png` .. `o16.png`)
After 開始 the original shows a chapter title card on black (arc, chapter, person, date in red with an
underline, falling petals, a silhouette on the right) for a few seconds, fades to black, then shows the
chapter background, then the first text line with the blue wait triangle after the last character.

## Do
1. Find why the window path hangs (transition that never ends, a suspended idle handler or spinning
   wait that is never resumed in `tick()`, a render path that draws nothing, input guarded by
   `transition.is_some()`, etc.) and fix it. Make the title card display like the original if it is part
   of the same code path.
2. Add a headless regression test that drives the same path as the window (`windows.rs` `App` logic is
   not testable headless; extract what is needed or test the `Title`/VM state machine the window uses).
3. Verify in the real window with the commands above: title card, background, text, wait triangle,
   right click menu open/close, Space hide/restore, quick bar icons. Save shots to
   `D:\ns2\orig-copy\shots\port\codex-*.png` and look at them.
4. Run the crate tests and clippy. Write `notes/codex-tasks/2026-11-28-black-screen-RESULT.md`.
