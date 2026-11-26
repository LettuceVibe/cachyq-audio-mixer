# WIN-05's exits that need no hand (Ctrl-C, taskkill /F, the crash switch)
# and WIN-07's stall, on the test machine (chapter 90).
#
# Before: the driver installed, someone logged on at the desktop, and a
# build of the app that keeps the test switches (a debug build, or release
# with debug assertions on: see windows-soak.ps1). Run in the logged-on
# user's desktop session (a scheduled task with /it), not over SSH: Windows
# carries no audio otherwise.
#
#   powershell -ExecutionPolicy Bypass -File scripts\windows-exits.ps1 `
#     -App <the app's exe> -Vadctl <cachyq-vadctl.exe> -Out C:\cachyq-w4\exits
#
# Each case starts the app on a test folder of its own (the starter layout
# on the first start), plays into "CachyQ (System)", ends the app, and
# checks: no endpoint of the driver active within 1 s of the process ending
# (measured with a fresh cachyq-vadctl started once the process is gone, so
# the figure includes that program's own start); none disabled or unplugged
# either; the player told its device is gone and not hanging; the profile and
# its backup written after Ctrl-C and not after the other two.
#
# Tray Quit, Task Manager's End task and signing out need a person at the
# desktop: docs/windows-manual-checklist.md.

param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Vadctl,
    [Parameter(Mandatory)] [string] $Out,
    # WIN-07 plays the reference chain (9.2): the folder `win_step3
    # soak-layout` writes, copied for the run.
    [string] $ReferenceDir = (Join-Path $env:TEMP 'cachyq-audio-mixer-test.soak'),
    [string[]] $Cases = @('ctrl-c', 'kill', 'crash', 'stall')
)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$log = Join-Path $Out 'exits.log'
function Say($text) {
    $line = "{0:yyyy-MM-dd HH:mm:ss.fff} {1}" -f (Get-Date), $text
    Add-Content -Path $log -Value $line
    Write-Output $line
}
$failed = 0
function Check($ok, $what) {
    if ($ok) { Say "  PASS $what" } else { Say "  FAIL $what"; $script:failed++ }
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Exits {
    public static class Console {
        [DllImport("kernel32.dll")] static extern bool FreeConsole();
        [DllImport("kernel32.dll")] static extern bool AttachConsole(uint pid);
        [DllImport("kernel32.dll")] static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
        [DllImport("kernel32.dll")] static extern bool GenerateConsoleCtrlEvent(uint ev, uint group);
        // Ctrl-C in the console the process runs in, as a key press there
        // would send it. This program leaves its own console for the time
        // and ignores the event itself.
        public static bool CtrlC(uint pid) {
            FreeConsole();
            if (!AttachConsole(pid)) return false;
            SetConsoleCtrlHandler(IntPtr.Zero, true);
            bool sent = GenerateConsoleCtrlEvent(0, 0);
            System.Threading.Thread.Sleep(500);
            FreeConsole();
            SetConsoleCtrlHandler(IntPtr.Zero, false);
            return sent;
        }
    }
}
'@

function Times($dir) {
    @(Get-ChildItem -Path $dir -Recurse -File -Filter *.toml -ErrorAction SilentlyContinue |
        ForEach-Object { "{0}={1:o}" -f $_.FullName.Substring($dir.Length), $_.LastWriteTimeUtc }) -join '; '
}
function Saved($before, $after) {
    # The profile and its backup both have new times.
    $b = @{}; foreach ($p in ($before -split '; ' | Where-Object { $_ })) { $k, $v = $p -split '=', 2; $b[$k] = $v }
    $newer = @(); foreach ($p in ($after -split '; ' | Where-Object { $_ })) { $k, $v = $p -split '=', 2; if ($b[$k] -ne $v) { $newer += $k } }
    return $newer
}
function Leftovers {
    # Endpoints of the driver still active, disabled or unplugged.
    @(& $Vadctl list | Where-Object { $_ -match '^(render |capture) (\S+)\s+\S+ \| CachyQ' -and $Matches[2] -ne 'notpresent' })
}

foreach ($case in $Cases) {
    Say "== $case"
    $dir = Join-Path $env:TEMP "cachyq-audio-mixer-test.exits-$case"
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    $env:CACHYQ_TEST_DRIVER = '1'
    $env:CACHYQ_CONFIG_DIR = $dir
    $env:CACHYQ_TEST_ABORT_AFTER_MS = $null
    $env:CACHYQ_TEST_STALL_AFTER_MS = $null
    if ($case -eq 'crash') { $env:CACHYQ_TEST_ABORT_AFTER_MS = '20000' }
    if ($case -eq 'stall') {
        $env:CACHYQ_TEST_STALL_AFTER_MS = '30000'
        if (-not (Test-Path (Join-Path $ReferenceDir 'profiles'))) { throw "no reference layout in ${ReferenceDir}: run win_step3 soak-layout" }
        Copy-Item -Recurse -Path $ReferenceDir -Destination $dir
    }

    # Its own console, as when started from a Command Prompt.
    $proc = Start-Process -FilePath $App -PassThru
    $up = & $Vadctl wait-active 'CachyQ (System)' 20000
    Say "  $($up -join ' / ')"
    if ($case -eq 'stall') {
        # WIN-07: the reference chain, strip 1 ("System") alone on B1
        # ("Stream Mic"); the stall comes 30 s after the engine starts.
        & $Vadctl wait-active 'CachyQ (Stream Mic)' 10000 | Out-Null
        $play = Start-Process -FilePath $Vadctl -ArgumentList @('play', '"CachyQ (System)"', '40000') `
            -RedirectStandardOutput (Join-Path $Out "$case-player.txt") -NoNewWindow -PassThru
        Start-Sleep -Seconds 1
        $rec = Start-Process -FilePath $Vadctl -ArgumentList @('rec', '"CachyQ (Stream Mic)"', '35000') `
            -RedirectStandardOutput (Join-Path $Out "$case-recorder.txt") -NoNewWindow -PassThru
        $play.WaitForExit(60000) | Out-Null
        $rec.WaitForExit(60000) | Out-Null
        $played = (Get-Content (Join-Path $Out "$case-player.txt")) -join ' '
        $recorded = (Get-Content (Join-Path $Out "$case-recorder.txt")) -join ' '
        Say "  player: $played"
        Say "  recorder: $recorded"
        Check ($played -match 'ended_with: None') 'the player saw no error'
        $silence = if ($recorded -match 'longest_silence: ([0-9a-f]+)') { [Convert]::ToInt64($Matches[1], 16) } else { -1 }
        Check ($silence -gt 0 -and $silence -le 10560) "the recorder's longest silence, $silence frames, is above 0 and at most 10 560"
        $peak = if ($recorded -match 'peak: ([0-9.]+)') { [double]$Matches[1] } else { 0 }
        Check ([Math]::Abs(20 * [Math]::Log10([Math]::Max($peak, 1e-9) / 0.5)) -le 0.1) "the tone came back at 0.5 within 0.1 dB (peak $peak)"
        Start-Sleep -Seconds 2
        $appLog = Get-Content "$env:LOCALAPPDATA\cachyq-audio-mixer\logs\cachyq-audio-mixer.log" -Raw
        # Each start of the app begins a new log.
        $runs = @([regex]::Matches($appLog, 'endpoint (\S+): the driver started free-running (\d+) time'))
        Say ("  free runs: {0}" -f (($runs | ForEach-Object { "$($_.Groups[1].Value) $($_.Groups[2].Value)" }) -join ', '))
        $strip1 = @($runs | Where-Object { $_.Groups[1].Value -eq 'cachyq.strip.2' } | ForEach-Object { [int]$_.Groups[2].Value })
        Check ((($strip1 | Measure-Object -Sum).Sum) -eq 1) 'strip 1 (cachyq.strip.2) free-ran exactly once'
        Check ($appLog -match 'CACHYQ_TEST_STALL_AFTER_MS') 'the stall switch took effect'
        Stop-Process -Id $proc.Id -Force
        $proc.WaitForExit(10000) | Out-Null
        Start-Sleep -Seconds 2
        continue
    }

    $play = Start-Process -FilePath $Vadctl -ArgumentList @('play', '"CachyQ (System)"', '120000') `
        -RedirectStandardOutput (Join-Path $Out "$case-player.txt") -NoNewWindow -PassThru
    # The first save is due 5 s after the layout settles.
    Start-Sleep -Seconds 10
    $before = Times $dir
    Say "  files before: $before"

    switch ($case) {
        'ctrl-c' { Check ([Exits.Console]::CtrlC([uint32]$proc.Id)) 'Ctrl-C sent to the app''s console' }
        'kill' { & taskkill /F /PID $proc.Id | Out-Null }
        'crash' { }
    }
    $ended = $proc.WaitForExit(40000)
    $endedAt = Get-Date
    $gone = & $Vadctl wait-inactive CachyQ 1000
    $tookMs = ((Get-Date) - $endedAt).TotalMilliseconds
    Check $ended 'the app ended'
    Say ("  exit code {0}; {1}; {2:N0} ms after the process ended, this tool's start included" -f $proc.ExitCode, ($gone -join ' / '), $tookMs)
    Check ($gone -match 'PASS') 'no endpoint of the driver active within 1 s'
    $left = Leftovers
    Check ($left.Count -eq 0) "no endpoint of the driver active, disabled or unplugged ($($left -join ' / '))"
    if ($case -eq 'crash') { Check ($proc.ExitCode -eq -1073740791) 'the exit code is 0xC0000409' }

    $player = $play.WaitForExit(10000)
    Check $player 'the player did not hang'
    if (-not $player) { $play.Kill() }
    $played = (Get-Content (Join-Path $Out "$case-player.txt")) -join ' '
    Say "  player: $played"
    Check ($played -match 'ended_with: Some\(.*88890004') 'the player was told its device is gone'

    $after = Times $dir
    $newer = Saved $before $after
    Say "  files after: $after"
    if ($case -eq 'ctrl-c') {
        Check ($newer.Count -ge 2) "the profile and its backup were written ($($newer -join ', '))"
    } else {
        Check ($newer.Count -eq 0) "nothing was saved ($($newer -join ', '))"
    }
    if ($case -eq 'crash') {
        $appLog = Get-Content "$env:LOCALAPPDATA\cachyq-audio-mixer\logs\cachyq-audio-mixer.log" -Raw
        Check ($appLog -match 'CACHYQ_TEST_ABORT_AFTER_MS') 'the abort switch took effect'
    }
    Start-Sleep -Seconds 3
}
$env:CACHYQ_TEST_ABORT_AFTER_MS = $null
$env:CACHYQ_TEST_STALL_AFTER_MS = $null
Say "== $failed check(s) failed"
exit $failed
