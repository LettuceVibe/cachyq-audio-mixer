# WIN-05, the driver's side: how long after the owner is killed its endpoint
# is no longer active, with a program playing into it. Run in the test VM from
# the repository's root: powershell -File driver\vm\killtime.ps1 -Guid "{...}"
# where the GUID is the second part of the render endpoint's id for "System".
param([string]$Guid, [int]$Runs = 3, [string]$How = "kill")
$key = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\$Guid"
$env:CACHYQ_TEST_DRIVER = "1"
for ($r = 0; $r -lt $Runs; $r++) {
  $owner = Start-Process -FilePath target\debug\cachyq-vadctl.exe -ArgumentList "open","hello","create","r","cachyq.strip.1","System","create","c","cachyq.bus.b1","B1","map","1","map","2","hang" -PassThru -WindowStyle Hidden
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ((Get-ItemProperty $key -ErrorAction SilentlyContinue).DeviceState -ne 1 -and $sw.ElapsedMilliseconds -lt 15000) { Start-Sleep -Milliseconds 20 }
  $up = $sw.ElapsedMilliseconds
  $player = Start-Process -FilePath target\debug\cachyq-vadctl.exe -ArgumentList "play","System","20000" -PassThru -WindowStyle Hidden -RedirectStandardOutput "$env:TEMP\player$r.txt"
  Start-Sleep -Milliseconds 3000
  $sw.Restart()
  Stop-Process -Id $owner.Id -Force
  while ((Get-ItemProperty $key).DeviceState -eq 1 -and $sw.ElapsedMilliseconds -lt 20000) { Start-Sleep -Milliseconds 10 }
  $gone = $sw.ElapsedMilliseconds
  $null = $player.WaitForExit(25000)
  $pl = $sw.ElapsedMilliseconds
  "run {0}: active {1} ms after start; not active {2} ms after the kill; player ended after {3} ms: {4}" -f $r, $up, $gone, $pl, ((Get-Content "$env:TEMP\player$r.txt" | Select-Object -Last 1))
  Start-Sleep -Milliseconds 1500
}
