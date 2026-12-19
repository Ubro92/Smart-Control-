#Requires -RunAsAdministrator
# Registers a scheduled task that starts CamLite hidden at logon, with the
# elevated rights PawnIO needs to read the CPU temperature.
$exe = Join-Path $PSScriptRoot 'camlite.exe'
if (-not (Test-Path $exe)) { throw "camlite.exe not found next to this script" }

$action    = New-ScheduledTaskAction -Execute $exe -Argument 'run' -WorkingDirectory $PSScriptRoot
$trigger   = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Highest
$settings  = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
             -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 5 -RestartInterval (New-TimeSpan -Minutes 1) -Hidden

Register-ScheduledTask -TaskName 'CamLite' -Action $action -Trigger $trigger `
    -Principal $principal -Settings $settings -Force | Out-Null
Write-Host "CamLite will start hidden at every logon. Start it now with: Start-ScheduledTask -TaskName CamLite"
