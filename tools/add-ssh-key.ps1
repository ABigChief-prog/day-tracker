# Adds this PC's deploy key to abigchief@192.168.1.2 (asks for your SSH password once).
$pub = Get-Content "$env:USERPROFILE\.ssh\c2pserver_ed25519.pub"
$pub | ssh -o StrictHostKeyChecking=accept-new abigchief@192.168.1.2 "umask 077; mkdir -p ~/.ssh; grep -qxF '$pub' ~/.ssh/authorized_keys 2>/dev/null || cat >> ~/.ssh/authorized_keys"
if ($LASTEXITCODE -eq 0) { Write-Host 'Key added. You can close this tab.' -ForegroundColor Green } else { Write-Host 'Failed - check the password and try again.' -ForegroundColor Red }
