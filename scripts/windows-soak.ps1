# WIN-10, the 24-hour soak (chapter 90), on the test machine.
#
# Before: the driver installed and Driver Verifier on for it (with a reboot),
# someone logged on at the desktop, the app built optimised with debug
# assertions on, which keeps the test switches (an unoptimised debug build's
# audio thread misses periods on the test VM):
#
#   set CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
#   cargo build --release -p cachyq-audio-mixer --features tauri/custom-protocol
#
# (the UI built first, `pnpm build`, into dist\), and the layout
# written by `win_step3 soak-layout`, which prints the folder and the three
# endpoint names used here. Run in the logged-on user's desktop session (a
# scheduled task with /it), not over SSH: Windows carries no audio otherwise.
#
#   powershell -ExecutionPolicy Bypass -File scripts\windows-soak.ps1 `
#     -App <the app's exe> -Vadctl target\release\cachyq-vadctl.exe `
#     -ConfigDir <the folder> -Strip1 "CachyQ (System)" -Strip2 "CachyQ (Virtual 5)" `
#     -Recorder "CachyQ (Stream Mic)" -Out C:\cachyq-w4\soak
#
# What it does:
# - waits until the machine has been up for -BootMinutes (15, as the row
#   says for the VM: the first minutes after a start have stalls of their own);
# - starts `cachyq-vadctl stall-probe` just before the app, for the whole run
#   and a few minutes more, writing to stall-probe.txt: a line whenever one of
#   its threads (one kept on each processor and one free) is woken 5 ms or more
#   late. On the VM the row takes a line showing every thread late as the
#   witness of a whole-machine stall; on the real PC it only explains one;
# - starts the app with CACHYQ_TEST_DRIVER=1, the folder, and the soak switch
#   CACHYQ_TEST_SOAK_EVERY_S=600 (a virtual strip added, renamed and removed
#   every 10 minutes);
# - plays a 1 kHz sine at 0.5 into strip 1 and a 440 Hz sine into the second
#   strip, and records B1 (default mode, after its first 300 ms), for the
#   whole run, with cachyq-vadctl, each endpoint found once by its exact name;
#   each of the three writes every glitch and own fault to <name>-events.txt;
# - shows the window every hour (a second launch brings it forward) and hides
#   it again a minute later (closing the window hides it in the tray);
# - writes the engine's private memory and handle count, and Driver
#   Verifier's pool figures for the driver, at the start, at 1 h and every
#   hour after, to soak.csv;
# - at the end, quits the app through its normal exit path (the end-of-session
#   messages, so the engine writes its stop line, which the log copies here),
#   killing it only if it has not left after -QuitSeconds, waits for the stall
#   probe's closing line, and writes the recorder's and players' reports.
# The judgement against the row's limits is made from those files and the
# app's log (%LOCALAPPDATA%\cachyq-audio-mixer\logs).

param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Vadctl,
    [Parameter(Mandatory)] [string] $ConfigDir,
    [Parameter(Mandatory)] [string] $Strip1,
    [Parameter(Mandatory)] [string] $Strip2,
    [Parameter(Mandatory)] [string] $Recorder,
    [Parameter(Mandatory)] [string] $Out,
    [double] $Hours = 24,
    [int] $CycleSeconds = 600,
    # How often the window is shown, sampled and hidden (60: every hour, as
    # the row says; shorter for a trial run).
    [double] $WindowMinutes = 60,
    # How long the app has to leave after the end-of-session messages before
    # it is killed.
    [int] $QuitSeconds = 30,
    # How long the machine must have been up before the soak starts (0: no wait).
    [int] $BootMinutes = 15,
    # The stall probe's threshold in ms (the row's 5 ms).
    [int] $ProbeLateMs = 5
)

$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$log = Join-Path $Out 'soak.log'
function Say($text) {
    $line = "{0:yyyy-MM-dd HH:mm:ss} {1}" -f (Get-Date), $text
    Add-Content -Path $log -Value $line
    Write-Output $line
}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
namespace Soak {
    public static class Win {
        delegate bool EnumProc(IntPtr h, IntPtr l);
        [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
        [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
        [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
        // The process's top-level windows that have a title.
        public static List<IntPtr> Titled(uint pid) {
            var found = new List<IntPtr>();
            EnumWindows((h, l) => {
                uint owner;
                GetWindowThreadProcessId(h, out owner);
                var title = new StringBuilder(256);
                if (owner == pid && GetWindowTextW(h, title, 256) > 0) found.Add(h);
                return true;
            }, IntPtr.Zero);
            return found;
        }
        public static string Title(IntPtr h) {
            var title = new StringBuilder(256);
            GetWindowTextW(h, title, 256);
            return title.ToString();
        }
    }
}
'@
$WM_CLOSE = 0x0010
$WM_QUERYENDSESSION = 0x0011
$WM_ENDSESSION = 0x0016
$SMTO_ABORTIFHUNG = 0x0002

# The app's main window, by its title: the process also owns a console
# window and a tray helper, and closing the console would end the app.
$MainTitle = 'cachyq-audio-mixer'
function Visible-Windows {
    @([Soak.Win]::Titled([uint32]$proc.Id) | Where-Object { [Soak.Win]::IsWindowVisible($_) -and [Soak.Win]::Title($_) -eq $MainTitle })
}
function Show-Window {
    # A second launch hands over to the running app, which brings its window forward.
    Start-Process -FilePath $App -WindowStyle Hidden | Out-Null
    Start-Sleep -Seconds 5
    $shown = Visible-Windows
    Say ("window shown: {0} visible window(s) {1}" -f $shown.Count, (($shown | ForEach-Object { [Soak.Win]::Title($_) }) -join ', '))
}
# The app's normal exit path, the one that writes the engine's stop line
# (the audio thread's totals, which the row reports): the end-of-session
# messages Windows sends at a logoff, to the main window, shown or hidden.
# It works for a build with or without a console. Only if the app has not
# ended after $QuitSeconds is it killed, and the log says so.
function Quit-App {
    $main = @([Soak.Win]::Titled([uint32]$proc.Id) | Where-Object { [Soak.Win]::Title($_) -eq $MainTitle })
    if ($main.Count -eq 0) {
        Say "quit: no window titled $MainTitle"
    } else {
        $r = [IntPtr]::Zero
        [Soak.Win]::SendMessageTimeoutW($main[0], $WM_QUERYENDSESSION, [IntPtr]::Zero, [IntPtr]::Zero, $SMTO_ABORTIFHUNG, 5000, [ref]$r) | Out-Null
        # The app leaves while it handles this one, so the call may come back
        # with no answer: that is the normal case.
        [Soak.Win]::SendMessageTimeoutW($main[0], $WM_ENDSESSION, [IntPtr]1, [IntPtr]::Zero, $SMTO_ABORTIFHUNG, 10000, [ref]$r) | Out-Null
    }
    if ($proc.WaitForExit($QuitSeconds * 1000)) {
        Say "quit: the app left through its exit path (exit $($proc.ExitCode))"
    } else {
        Stop-Process -Id $proc.Id -Force
        Say "quit: the app had not ended $QuitSeconds s after the end-of-session messages; it was killed (Stop-Process), so its log has no stop line"
    }
}
function Hide-Window {
    foreach ($h in (Visible-Windows)) { [Soak.Win]::PostMessageW($h, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
    Start-Sleep -Seconds 3
    Say ("window hidden: {0} visible window(s)" -f (Visible-Windows).Count)
}

$csv = Join-Path $Out 'soak.csv'
if (-not (Test-Path $csv)) { Set-Content -Path $csv -Value 'time,hours,private_bytes,handles,verifier_pool' }
function Sample($started, $proc) {
    $proc.Refresh()
    $pool = (& verifier /query 2>&1 | Select-String -Pattern 'cachyqvad.sys' -Context 0, 20 | Out-String) -replace "`r?`n", ' | '
    $hours = ((Get-Date) - $started).TotalHours
    Add-Content -Path $csv -Value ('{0:s},{1:N2},{2},{3},"{4}"' -f (Get-Date), $hours, $proc.PrivateMemorySize64, $proc.HandleCount, $pool.Trim())
    Say ("sample at {0:N2} h: private {1} bytes, {2} handles" -f $hours, $proc.PrivateMemorySize64, $proc.HandleCount)
}

$env:CACHYQ_TEST_DRIVER = '1'
$env:CACHYQ_CONFIG_DIR = $ConfigDir
$env:CACHYQ_TEST_SOAK_EVERY_S = "$CycleSeconds"

Say "WIN-10 soak: $Hours h; app $App; folder $ConfigDir"

# The row: on the VM the soak starts no sooner than 15 minutes after the
# machine starts.
$boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
$upFor = (Get-Date) - $boot
if ($upFor.TotalMinutes -lt $BootMinutes) {
    $wait = [TimeSpan]::FromMinutes($BootMinutes) - $upFor
    Say ("the machine started {0:N1} min ago ({1:s}); waiting {2:N1} min, until it has been up {3} min" -f $upFor.TotalMinutes, $boot, $wait.TotalMinutes, $BootMinutes)
    Start-Sleep -Seconds ([Math]::Ceiling($wait.TotalSeconds))
} else {
    Say ("the machine has been up {0:N0} min (since {1:s})" -f $upFor.TotalMinutes, $boot)
}

# The stall probe, from before the app starts until after it has quit: the
# soak's length, the players' extra minute and the start and quit, with
# minutes to spare. Its lines carry UTC times.
$probeMs = [int64]($Hours * 3600 * 1000) + 300000
$probeFile = Join-Path $Out 'stall-probe.txt'
$probe = Start-Process -FilePath $Vadctl -ArgumentList @('stall-probe', "$probeMs", "$ProbeLateMs") `
    -RedirectStandardOutput $probeFile -NoNewWindow -PassThru
Start-Sleep -Seconds 5
if ($probe.HasExited) { Say "the stall probe ended at start-up (exit $($probe.ExitCode)): $((Get-Content $probeFile -ErrorAction SilentlyContinue) -join ' / ')"; exit 1 }
Say "stall probe: $probeMs ms, lines from $ProbeLateMs ms, in $probeFile"
# Should the script stop on an error from here on, the probe goes with it.
trap { if ($probe -and -not $probe.HasExited) { $probe.Kill() }; break }
# A build with debug assertions is a console program: its console starts
# hidden, as closing it would end the app (console event 2: a quit).
$proc = Start-Process -FilePath $App -WindowStyle Hidden -PassThru
Start-Sleep -Seconds 15
if ($proc.HasExited) { Say "the app ended at start-up (exit $($proc.ExitCode))"; $probe.Kill(); exit 1 }

# The three endpoints by their exact names, then by id: a name could
# otherwise match more than one endpoint (the soak cycle adds strips).
function EndpointId($name, $render) {
    $kind = if ($render) { 'render ' } else { 'capture' }
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        foreach ($line in (& $Vadctl list)) {
            if ($line -match '^(render |capture) active\s+(\S+) \| (.*)$' -and $Matches[1] -eq $kind -and $Matches[3] -eq $name) {
                return $Matches[2]
            }
        }
        Start-Sleep -Seconds 1
    }
    throw "no active $kind endpoint named $name"
}
$strip1Id = EndpointId $Strip1 $true
$strip2Id = EndpointId $Strip2 $true
$recId = EndpointId $Recorder $false
Say "endpoints: $Strip1 $strip1Id; $Strip2 $strip2Id; $Recorder $recId"

$ms = [int64]($Hours * 3600 * 1000) + 60000
# Each stream writes every glitch and every fault of its own to a file of its
# own as it happens: the report at the end lists only the first 50.
$env:CACHYQ_VADCTL_EVENTS = Join-Path $Out 'player1-events.txt'
$play1 = Start-Process -FilePath $Vadctl -ArgumentList @('play', $strip1Id, "$ms") `
    -RedirectStandardOutput (Join-Path $Out 'player1.txt') -NoNewWindow -PassThru
$env:CACHYQ_VADCTL_EVENTS = Join-Path $Out 'player2-events.txt'
$play2 = Start-Process -FilePath $Vadctl -ArgumentList @('play-hz', $strip2Id, "$ms", '440') `
    -RedirectStandardOutput (Join-Path $Out 'player2.txt') -NoNewWindow -PassThru
# The recorder starts once the tone is flowing (9.2: 500 ms after the streams start).
Start-Sleep -Seconds 3
$recMs = [int64]($Hours * 3600 * 1000)
# A default-mode recorder, as 9.2 says (the driver's capture endpoints carry
# no Windows processing, WIN-32). The first 300 ms are not measured: a
# capture stream starts on a buffer of silence.
$env:CACHYQ_VADCTL_EVENTS = Join-Path $Out 'recorder-events.txt'
$rec = Start-Process -FilePath $Vadctl -ArgumentList @('rec-after', $recId, "$recMs", '300') `
    -RedirectStandardOutput (Join-Path $Out 'recorder.txt') -NoNewWindow -PassThru
Remove-Item Env:CACHYQ_VADCTL_EVENTS

$started = Get-Date
Sample $started $proc
$ends = $started.AddHours($Hours)
$nextHour = $started.AddMinutes($WindowMinutes)
while ((Get-Date) -lt $ends) {
    if ($proc.HasExited) { Say "the app ended during the soak (exit $($proc.ExitCode)); its log says why"; break }
    if ((Get-Date) -ge $nextHour) {
        Sample $started $proc
        Show-Window
        Start-Sleep -Seconds ([Math]::Min(60, $WindowMinutes * 30))
        Hide-Window
        $nextHour = $nextHour.AddMinutes($WindowMinutes)
    }
    Start-Sleep -Seconds 10
}

# The recorder ends on its own at the planned length.
$rec.WaitForExit(600000) | Out-Null
Sample $started $proc
Say "recorder: $((Get-Content (Join-Path $Out 'recorder.txt') -ErrorAction SilentlyContinue) -join ' / ')"
# The players end on their own a minute after the recorder.
foreach ($p in @($play1, $play2)) { if (-not $p.WaitForExit(180000)) { $p.Kill() } }
# The app ends through its normal exit path, so the engine writes its stop
# line (the row reports its figures).
if (-not $proc.HasExited) { Quit-App }
$appLog = Join-Path $env:LOCALAPPDATA 'cachyq-audio-mixer\logs\cachyq-audio-mixer.log'
$stopLine = Select-String -Path $appLog -Pattern 'the audio thread ran' -ErrorAction SilentlyContinue | Select-Object -Last 1
if ($stopLine) { Say "engine: $($stopLine.Line)" } else { Say "engine: no stop line in $appLog" }
# The probe ends on its own a few minutes after the quit, with its totals.
if (-not $probe.WaitForExit(600000)) { $probe.Kill(); Say "stall probe: still running 10 min after the quit; killed, so it has no closing line" }
$probeLines = @(Get-Content $probeFile -ErrorAction SilentlyContinue)
Say ("stall probe: {0} line(s) of a thread {1} ms or more late; {2}" -f @($probeLines | Where-Object { $_ -match 'woken .* late' }).Count, $ProbeLateMs, ($probeLines | Select-Object -Last 1))
Say "players: $((Get-Content (Join-Path $Out 'player1.txt') -ErrorAction SilentlyContinue) -join ' / ') ; $((Get-Content (Join-Path $Out 'player2.txt') -ErrorAction SilentlyContinue) -join ' / ')"
Say "done; the app's log is in $env:LOCALAPPDATA\cachyq-audio-mixer\logs"
