# Run as Administrator. Removes the Block rules Windows created when
# the firewall prompt was dismissed, then allows TCP 24808 + the host exe.
Get-NetFirewallRule -DisplayName "winiriflow-server.exe" -ErrorAction SilentlyContinue |
    Remove-NetFirewallRule

$exe = Join-Path (Split-Path $PSScriptRoot -Parent) "target\release\winiriflow-server.exe"
if (-not (Get-NetFirewallRule -DisplayName "WiniriFlow" -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -DisplayName "WiniriFlow" -Direction Inbound -Protocol TCP -LocalPort 24808 -Action Allow -Profile Any | Out-Null
} else {
    Set-NetFirewallRule -DisplayName "WiniriFlow" -Enabled True -Action Allow -Profile Any
}

if (Test-Path $exe) {
    if (-not (Get-NetFirewallRule -DisplayName "WiniriFlow App" -ErrorAction SilentlyContinue)) {
        New-NetFirewallRule -DisplayName "WiniriFlow App" -Direction Inbound -Program $exe -Action Allow -Profile Any | Out-Null
    }
}

Write-Host "Firewall unblocked. On the Linux client use host 10.0.0.6 port 24808"
Get-NetFirewallRule | Where-Object { $_.DisplayName -like "*winiri*" } |
    Format-Table DisplayName, Enabled, Direction, Action, Profile -AutoSize
