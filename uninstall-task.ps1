#Requires -RunAsAdministrator
Stop-ScheduledTask -TaskName 'CamLite' -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName 'CamLite' -Confirm:$false -ErrorAction SilentlyContinue
Write-Host "CamLite task removed."
