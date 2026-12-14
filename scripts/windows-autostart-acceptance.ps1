param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\shift-monitor.exe'),
    [string]$EvidenceDirectory = (Join-Path $PSScriptRoot '..\target\autostart-acceptance')
)

$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$EvidenceDirectory = [System.IO.Path]::GetFullPath($EvidenceDirectory)
New-Item -ItemType Directory -Force -Path $EvidenceDirectory | Out-Null
$valueName = 'Shift Monitor'
$runPath = 'Software\Microsoft\Windows\CurrentVersion\Run'
$approvedPath = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'

function Read-AppValue($hive, $path) {
    $key = $hive.OpenSubKey($path, $false)
    try {
        if ($null -eq $key -or $key.GetValueNames() -notcontains $valueName) {
            return @{ Exists = $false }
        }
        return @{
            Exists = $true
            Kind = $key.GetValueKind($valueName).ToString()
            Data = $key.GetValue($valueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        }
    } finally {
        if ($null -ne $key) { $key.Dispose() }
    }
}

function Read-Snapshot {
    return [ordered]@{
        UserRun = Read-AppValue ([Microsoft.Win32.Registry]::CurrentUser) $runPath
        UserApproved = Read-AppValue ([Microsoft.Win32.Registry]::CurrentUser) $approvedPath
        MachineRun = Read-AppValue ([Microsoft.Win32.Registry]::LocalMachine) $runPath
        MachineApproved = Read-AppValue ([Microsoft.Win32.Registry]::LocalMachine) $approvedPath
    }
}

function Invoke-StartupCommand($action) {
    $result = & $Executable --autostart $action 2>&1
    $exitCode = $LASTEXITCODE
    Add-Content -LiteralPath (Join-Path $EvidenceDirectory 'commands.log') -Value "--autostart $action : exit=$exitCode`n$($result -join "`n")"
    if ($exitCode -ne 0) { throw "--autostart $action failed: $result" }
    return ($result -join "`n").Trim()
}

$before = Read-Snapshot
$before | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'before.json')
$previousConfigExists = Test-Path Env:SHIFT_MONITOR_CONFIG
$previousConfig = if ($previousConfigExists) { (Get-Item Env:SHIFT_MONITOR_CONFIG).Value } else { $null }
$testProcess = $null
$testPassed = $false
try {
    $initialStatus = Invoke-StartupCommand 'status'
    Invoke-StartupCommand 'enable' | Out-Null
    $registered = Read-AppValue ([Microsoft.Win32.Registry]::CurrentUser) $runPath
    $expectedCommand = '"' + $Executable + '" --tray'
    if (!$registered.Exists -or $registered.Data -cne $expectedCommand) {
        throw 'Startup command does not match the release executable and --tray argument'
    }
    $enabledStatus = Invoke-StartupCommand 'status'
    if ($enabledStatus -ne 'enabled') {
        throw 'Startup registration exists but Windows Startup Apps blocks it; no OS override was made'
    }
    $env:SHIFT_MONITOR_CONFIG = Join-Path $EvidenceDirectory 'config.json'
    $testProcess = Start-Process -FilePath $Executable -ArgumentList '--tray' -WindowStyle Hidden -PassThru `
        -RedirectStandardOutput (Join-Path $EvidenceDirectory 'resident.stdout.log') `
        -RedirectStandardError (Join-Path $EvidenceDirectory 'resident.stderr.log')
    Start-Sleep -Seconds 2
    $testProcess.Refresh()
    if ($testProcess.HasExited) { throw 'Startup command exited instead of remaining resident' }
    if ((Get-Item -LiteralPath (Join-Path $EvidenceDirectory 'resident.stderr.log')).Length -ne 0) {
        throw 'Resident process wrote an error; inspect resident.stderr.log'
    }
    Invoke-StartupCommand 'disable' | Out-Null
    if ((Read-AppValue ([Microsoft.Win32.Registry]::CurrentUser) $runPath).Exists) {
        throw 'Disable did not remove the current-user startup entry'
    }
    if ((Invoke-StartupCommand 'status') -ne 'disabled') { throw 'Disable status mismatch' }
    $testPassed = $true
} finally {
    $processCleanupError = $null
    if ($null -ne $testProcess) {
        try {
            $testProcess.Refresh()
            if (!$testProcess.HasExited) {
                Stop-Process -Id $testProcess.Id -ErrorAction SilentlyContinue
                if (!$testProcess.WaitForExit(5000)) { throw 'Resident test process did not stop' }
            }
        } catch {
            # Process cleanup must never prevent restoring the original Run value.
            $processCleanupError = $_.Exception.Message
        } finally {
            $testProcess.Dispose()
        }
    }
    if ($previousConfigExists) {
        Set-Item Env:SHIFT_MONITOR_CONFIG -Value $previousConfig
    } else {
        Remove-Item Env:SHIFT_MONITOR_CONFIG -ErrorAction SilentlyContinue
    }
    $runKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($runPath, $true)
    try {
        if ($before.UserRun.Exists) {
            if ($null -eq $runKey) { throw 'Cannot restore original startup key' }
            $runKey.SetValue($valueName, $before.UserRun.Data, [Microsoft.Win32.RegistryValueKind]$before.UserRun.Kind)
        } elseif ($null -ne $runKey) {
            $runKey.DeleteValue($valueName, $false)
        }
    } finally {
        if ($null -ne $runKey) { $runKey.Dispose() }
    }
    $after = Read-Snapshot
    $after | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'after.json')
    if (($before | ConvertTo-Json -Depth 8 -Compress) -cne ($after | ConvertTo-Json -Depth 8 -Compress)) {
        throw 'Startup snapshot mismatch after restoration; inspect before.json and after.json'
    }
    if ($null -ne $processCleanupError) { throw $processCleanupError }
    if ((Test-Path Env:SHIFT_MONITOR_CONFIG) -ne $previousConfigExists) {
        throw 'Configuration environment override existence was not restored'
    }
    if ($previousConfigExists -and (Get-Item Env:SHIFT_MONITOR_CONFIG).Value -cne $previousConfig) {
        throw 'Configuration environment override value was not restored'
    }
}
if ($testPassed) {
    Write-Output 'PASS: current-user enable/status/registered-command launch/disable; all four registry snapshots restored.'
    Write-Output 'This verifies startup registration and its launch command, not a real sign-out/reboot.'
}
