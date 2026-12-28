# Resources used by the port work (Codex, cargo/rustc builds, port test windows) over a 5 s window.
$cores = (Get-CimInstance Win32_Processor | Measure-Object NumberOfLogicalProcessors -Sum).Sum
$names = 'codex', 'cargo', 'rustc', 'hazama-livemaker', 'ffmpeg'
$match = { $names -contains $_.ProcessName -or $_.ProcessName -like 'hazama_livemaker*' }
$before = @{}
Get-Process | Where-Object $match | ForEach-Object { $before[$_.Id] = $_.CPU }
Start-Sleep -Seconds 5
$cpu = 0; $ram = 0; $count = 0
Get-Process | Where-Object $match | ForEach-Object {
    if ($before.ContainsKey($_.Id)) { $cpu += ($_.CPU - $before[$_.Id]) / 5 }
    $ram += $_.WorkingSet64; $count++
}
$os = Get-CimInstance Win32_OperatingSystem
"processes: $count; CPU: {0:N1} of $cores cores ({1:N0}%); RAM: {2:N1} GB; PC free RAM: {3:N1} of {4:N1} GB" -f `
    $cpu, (100 * $cpu / $cores), ($ram / 1GB), ($os.FreePhysicalMemory / 1MB), ($os.TotalVisibleMemorySize / 1MB)
