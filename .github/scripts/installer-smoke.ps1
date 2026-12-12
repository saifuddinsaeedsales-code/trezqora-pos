# TREZQORA installer smoke check (CI only, Windows runner).
# Installs the NSIS installer silently, checks the app exists, starts it, checks it is still
# running after -RunSeconds, closes it, uninstalls silently and checks the program files are gone.
# Any failure exits 1 with a line starting "SMOKE FAIL:".
#
# -Fault is for the self-test only: it injects a known fault so CI can prove the check fails.
#   MissingApp : deletes the installed app before the "app exists" check.
#   ExitEarly  : replaces the installed app with hostname.exe (prints one line, exits at once).
# The installed copy is always uninstalled at the end, even on failure.
param(
    [Parameter(Mandatory = $true)][string]$Installer,
    [int]$RunSeconds = 30,
    [ValidateSet('None', 'MissingApp', 'ExitEarly')][string]$Fault = 'None'
)

$ErrorActionPreference = 'Stop'
$Product = 'TREZQORA'
# The installed binary keeps the Cargo package name (src-tauri/Cargo.toml: trezqora-app), not the product name.
$ProcName = 'trezqora-app'
$ExeName = "$ProcName.exe"
$DefaultDir = Join-Path $env:LOCALAPPDATA $Product
# The app keeps the shop's database here (src-tauri/src/state.rs resolve_paths), inside the default install folder.
$DataDir = Join-Path $DefaultDir 'Data'
$DataMarker = Join-Path $DataDir 'smoke-keep.txt'
$UninstallKeys = @(
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$Product",
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$Product",
    "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\$Product"
)
$LogDir = Join-Path $env:RUNNER_TEMP "trezqora-smoke-$Fault"
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

function Step([string]$m) { Write-Host "SMOKE: $m" }
function Fail([string]$m) { throw "SMOKE FAIL: $m" }

function Get-UninstallEntry {
    foreach ($k in $UninstallKeys) {
        if (Test-Path $k) { return Get-ItemProperty $k }
    }
    return $null
}

function Get-InstallDir {
    $e = Get-UninstallEntry
    if ($e -and $e.PSObject.Properties['InstallLocation'] -and $e.InstallLocation) {
        return $e.InstallLocation.Trim('"').TrimEnd('\')
    }
    if ($e -and $e.PSObject.Properties['UninstallString'] -and $e.UninstallString) {
        return Split-Path ($e.UninstallString.Trim('"') -replace '"?\s+/.*$', '') -Parent
    }
    return $DefaultDir
}

function Stop-App {
    Get-Process -Name $ProcName -ErrorAction SilentlyContinue | ForEach-Object {
        [void]$_.CloseMainWindow()
        if (-not $_.WaitForExit(10000)) { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    }
}

function Show-AppOutput([string]$dir) {
    Write-Host '----- what the app wrote (stdout) -----'
    Get-Content (Join-Path $LogDir 'app-stdout.txt') -ErrorAction SilentlyContinue | Write-Host
    Write-Host '----- what the app wrote (stderr) -----'
    Get-Content (Join-Path $LogDir 'app-stderr.txt') -ErrorAction SilentlyContinue | Write-Host
    Write-Host "----- files under $dir -----"
    Get-ChildItem -Path $dir -Recurse -Force -ErrorAction SilentlyContinue |
        ForEach-Object { Write-Host "$($_.FullName) ($($_.Length) bytes)" }
    Write-Host '----- Windows Application log: errors for this app (last 10 min) -----'
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Level = 2; StartTime = (Get-Date).AddMinutes(-10) } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match [regex]::Escape($ExeName) } |
        Select-Object -First 5 | ForEach-Object { Write-Host $_.Message }
    Write-Host '----- end -----'
}

function Invoke-Uninstall([string]$dir) {
    $u = Join-Path $dir 'uninstall.exe'
    if (-not (Test-Path $u)) { return $false }
    Step "uninstalling silently: $u /S"
    $p = Start-Process -FilePath $u -ArgumentList '/S' -PassThru -Wait
    Step "uninstaller exit code: $($p.ExitCode)"
    # The NSIS uninstaller re-launches itself from TEMP; wait for the files to go.
    $deadline = (Get-Date).AddSeconds(120)
    while ((Get-Date) -lt $deadline -and ((Test-Path (Join-Path $dir $ExeName)) -or (Test-Path $u))) {
        Start-Sleep -Seconds 2
    }
    return $true
}

$installDir = $DefaultDir
$installed = $false
$dataDirMade = $false
$code = 0
try {
    Step "fault injection: $Fault"
    if (-not (Test-Path -LiteralPath $Installer -PathType Leaf)) { Fail "installer not found: $Installer" }
    if ((Get-UninstallEntry) -or (Test-Path (Join-Path $DefaultDir $ExeName))) {
        Fail "$Product is already installed before the test; the runner is not clean"
    }

    # 1. Silent install.
    Step "installing silently: $Installer /S"
    $p = Start-Process -FilePath $Installer -ArgumentList '/S' -PassThru -Wait
    if ($p.ExitCode -ne 0) { Fail "installer exit code $($p.ExitCode) (expected 0)" }
    $installed = $true
    $installDir = Get-InstallDir
    Step "install folder: $installDir"
    if (-not (Get-UninstallEntry)) { Fail 'no uninstall entry in the registry after install' }

    # 2. The installed app exists.
    $exe = Join-Path $installDir $ExeName
    if ($Fault -eq 'MissingApp') { Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue }
    if ($Fault -eq 'ExitEarly') { Copy-Item -LiteralPath (Join-Path $env:WINDIR 'System32\hostname.exe') -Destination $exe -Force }
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { Fail "app not found after install: $exe" }
    if (-not (Test-Path -LiteralPath (Join-Path $installDir 'uninstall.exe') -PathType Leaf)) { Fail "uninstaller not found in $installDir" }
    Step "app found: $exe ($((Get-Item $exe).Length) bytes)"

    # 3. Start it and check it is still running after $RunSeconds.
    Step "starting app, waiting $RunSeconds s"
    $app = Start-Process -FilePath $exe -WorkingDirectory $installDir -PassThru `
        -RedirectStandardOutput (Join-Path $LogDir 'app-stdout.txt') `
        -RedirectStandardError (Join-Path $LogDir 'app-stderr.txt')
    $exited = $app.WaitForExit($RunSeconds * 1000)
    if ($exited) {
        Show-AppOutput $installDir
        Fail "app exited early with code $($app.ExitCode) (it must still be running after $RunSeconds s)"
    }
    $app.Refresh()
    Step "app still running after $RunSeconds s (pid $($app.Id), window '$($app.MainWindowTitle)')"

    # 4. Close it.
    [void]$app.CloseMainWindow()
    if (-not $app.WaitForExit(15000)) {
        Step 'app did not close from its window within 15 s; stopping it'
        Stop-Process -Id $app.Id -Force
        $app.WaitForExit(15000) | Out-Null
    }
    Stop-App
    if (Get-Process -Name $ProcName -ErrorAction SilentlyContinue) { Fail 'app is still running after close' }
    Step 'app closed'

    # 5. A synthetic marker stands in for the shop's data: uninstall must keep it.
    $dataDirMade = -not (Test-Path -LiteralPath $DataDir)
    New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
    Set-Content -LiteralPath $DataMarker -Value 'TREZQORA smoke test marker (synthetic)'
    Step "data marker written: $DataMarker"

    # 5. Silent uninstall, then the program files must be gone.
    if (-not (Invoke-Uninstall $installDir)) { Fail "uninstaller missing in $installDir" }
    $installed = $false
    $left = @($ExeName, 'uninstall.exe') | Where-Object { Test-Path (Join-Path $installDir $_) }
    if ($left) { Fail "program files still present after uninstall: $($left -join ', ')" }
    if (Get-UninstallEntry) { Fail 'uninstall entry still in the registry after uninstall' }
    if (-not (Test-Path -LiteralPath $DataMarker -PathType Leaf)) { Fail 'uninstall removed the shop data folder (data marker gone)' }
    Step 'data marker kept after uninstall'
    if (Test-Path $installDir) {
        # The shop's data lives in %LOCALAPPDATA%\TREZQORA\Data; the uninstaller keeps it by design.
        Step "remaining (kept by design, not program files):"
        Get-ChildItem -Path $installDir -Force | ForEach-Object { Write-Host "  $($_.Name)" }
    }
    Step 'PASS: install, app present, running after wait, closed, uninstalled, program files removed, data kept'
}
catch {
    Write-Host $_.Exception.Message
    $code = 1
}
finally {
    Stop-App
    if (Test-Path -LiteralPath $DataMarker) { Remove-Item -LiteralPath $DataMarker -Force -ErrorAction SilentlyContinue }
    if ($dataDirMade -and (Test-Path -LiteralPath $DataDir) -and -not (Get-ChildItem -LiteralPath $DataDir -Force)) {
        Remove-Item -LiteralPath $DataDir -Force -ErrorAction SilentlyContinue
    }
    if ($installed) {
        try { [void](Invoke-Uninstall $installDir) } catch { Write-Host "cleanup uninstall failed: $($_.Exception.Message)" }
    }
}
exit $code
