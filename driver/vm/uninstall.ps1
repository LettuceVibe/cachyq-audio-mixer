# Takes the test driver out of the VM again: every endpoint node, the root node,
# the driver package and the test certificate. Run elevated in the VM after
# `driver\vm\devcon.cmd remove` and `verifier /reset`, then restart it.
$ids = (pnputil /enum-devices /deviceid "cachyqvad\Endpoint" | Select-String "Instance ID:\s+(.+)$").Matches | ForEach-Object { $_.Groups[1].Value.Trim() }
foreach ($id in $ids) { pnputil /remove-device "$id" | Out-Null }
"child nodes removed: " + @($ids).Count
$lines = pnputil /enum-drivers
for ($i = 0; $i -lt $lines.Count; $i++) {
  if ($lines[$i] -match "Original Name:\s+cachyqvad\.inf") {
    $pub = ($lines[$i-1] -replace ".*:\s+","").Trim()
    pnputil /delete-driver $pub /uninstall /force | Select-Object -Last 1
  }
}
foreach ($store in "TrustedPublisher","Root","My") { certutil -delstore $store "CachyQ Test Driver Signing" | Out-Null }
"left: devices " + @(pnputil /enum-devices /deviceid "cachyqvad\Endpoint" | Select-String "Instance ID").Count + ", root " + @(pnputil /enum-devices /deviceid "Root\cachyqvad" | Select-String "Instance ID").Count + ", packages " + @(pnputil /enum-drivers | Select-String "cachyqvad").Count + ", certificates " + @(Get-ChildItem Cert:\LocalMachine\Root, Cert:\LocalMachine\TrustedPublisher, Cert:\LocalMachine\My | Where-Object Subject -like "*CachyQ Test*").Count
