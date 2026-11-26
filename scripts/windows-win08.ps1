# WIN-08 on the test machine (chapter 90): a virtual strip removed and added
# again 1 000 times, 50 ms apart, while a test player reopens its stream each
# time it is told the device is gone; then 150 times 1.5 s apart, so that the
# player is attached at every removal. Judged by Driver Verifier's pool
# figures for the driver, before and after.
#
# Before: Driver Verifier on for the driver (`verifier /standard /driver
# cachyqvad.sys`, then a restart), someone logged on at the desktop, and the
# app NOT running (this holds the driver's control handle itself). Run in the
# logged-on user's desktop session (a scheduled task with /it), not over SSH.
#
#   powershell -ExecutionPolicy Bypass -File scripts\windows-win08.ps1 `
#     -Vadctl <cachyq-vadctl.exe> -Out C:\cachyq-w4\win08

param(
    [Parameter(Mandatory)] [string] $Vadctl,
    [Parameter(Mandatory)] [string] $Out,
    [int] $FastCount = 1000,
    [int] $FastGapMs = 50,
    [int] $SlowCount = 150,
    [int] $SlowGapMs = 1500
)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$log = Join-Path $Out 'win08.log'
function Say($text) {
    $line = "{0:yyyy-MM-dd HH:mm:ss.fff} {1}" -f (Get-Date), $text
    Add-Content -Path $log -Value $line
    Write-Output $line
}
$env:CACHYQ_TEST_DRIVER = '1'
$name = 'CachyQ (Test Cycle)'

# The driver's block of `verifier /query`, whole, and its pool figures (NonPaged / Paged).
function Pool($when) {
    $all = (& verifier /query 2>&1 | Out-String)
    $at = $all.IndexOf('cachyqvad.sys')
    $block = if ($at -ge 0) { $all.Substring($at, [Math]::Min(1500, $all.Length - $at)) } else { '' }
    Set-Content -Path (Join-Path $Out "verifier-$when.txt") -Value $all
    $figures = @($block -split "`r?`n" | Where-Object { $_ -match 'Pool (Allocations|Bytes)' } | ForEach-Object { $_.Trim() })
    Say ("pool {0}: {1}" -f $when, $(if ($at -lt 0) { 'cachyqvad.sys is not in verifier /query: is Driver Verifier on for it?' } else { $figures -join '; ' })) | Out-Null
    return $figures
}

if (Get-Process -Name cachyq-audio-mixer -ErrorAction SilentlyContinue) { throw 'the app is running: quit it first' }
$before = Pool 'before'

# The player: reopens on the endpoint each time its stream ends.
$stop = Join-Path $Out 'stop'
Remove-Item $stop -ErrorAction SilentlyContinue
$loop = Start-Job -ArgumentList $Vadctl, $name, $stop, (Join-Path $Out 'player.txt') -ScriptBlock {
    param($vadctl, $name, $stop, $file)
    $env:CACHYQ_TEST_DRIVER = '1'
    $opens = 0
    while (-not (Test-Path $stop)) {
        $r = & $vadctl wait-active "$name" 60000 play "$name" 600000 2>&1
        $opens++
        Add-Content -Path $file -Value ("{0:HH:mm:ss.fff} {1}" -f (Get-Date), ($r -join ' / '))
    }
    $opens
}

foreach ($round in @(@($FastCount, $FastGapMs), @($SlowCount, $SlowGapMs))) {
    $count, $gap = $round
    Say "cycle: $count times, $gap ms apart"
    $result = & $Vadctl open hello cycle cachyq.test.cycle 'Test Cycle' $count $gap 2>&1
    foreach ($line in $result) { Say "  $line" }
}

New-Item -ItemType File -Path $stop | Out-Null
$opens = Receive-Job -Job $loop -Wait -AutoRemoveJob -ErrorAction SilentlyContinue
Say "the player opened its stream $opens time(s) in all; each run is in player.txt"
Start-Sleep -Seconds 5
$after = Pool 'after'
Say ("judge: the driver's non-paged pool use after should equal before, within one page (4096 bytes). Before: {0}. After: {1}." -f ($before -join '; '), ($after -join '; '))
Say "then: no bug check (no new file in C:\Windows\Minidump) and no verifier stop"
