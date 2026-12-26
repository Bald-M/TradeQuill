$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64') { throw 'Disposable x64 Windows host required' }
if (!( [Environment]::UserInteractive )) { throw 'Interactive desktop required' }
if (Test-Path (Join-Path $env:APPDATA 'com.tradequill.desktop')) { throw 'Expected an empty data directory' }
if (Get-Process -Name tradequill -ErrorAction SilentlyContinue) { throw 'Unexpected existing app' }
$env:PYTHONUTF8 = '1'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
[void](New-Item -ItemType Directory evidence -Force)
$os = Get-CimInstance Win32_OperatingSystem
$aid = 'com.tradequill.desktop'
$ext = if ($env:SCENE -like '*nsis') {'.exe'} else {'.msi'}
$script:appProcess = $null
function Record([string]$eventName, $value) {
    $line = @{ step=$eventName; data=$value; at=(Get-Date).ToString('o') } | ConvertTo-Json -Depth 6 -Compress
    Add-Content evidence/observations.jsonl $line -Encoding UTF8
    Write-Host $line
}
function Inspect-Notifications([string]$scene) {
    $output = & .\toast\target\debug\qa186-toast.exe
    if ($LASTEXITCODE) { throw 'Unable to read app notification history' }
    $script:observed = ($output | ConvertFrom-Json)
    Record $scene $script:observed
    return $script:observed.count
}
. ./settings.ps1
function Install-Desktop([string]$source) {
    $files = @(Get-ChildItem $source -Recurse -File | Where-Object { $_.Extension -eq $ext })
    if ($files.Count -ne 1) { throw 'Unexpected installer list' }
    $file = $files[0]
    $signature = (Get-AuthenticodeSignature -FilePath $file.FullName).Status.ToString()
    if ($ext -eq '.msi') {
        $result = Start-Process -FilePath msiexec.exe -ArgumentList @('/i', ('"' + $file.FullName + '"'), '/qn','/norestart') -Wait -PassThru
    } else {
        $result = Start-Process -FilePath $file.FullName -ArgumentList '/S' -Wait -PassThru
    }
    Record "$source-install" @{file=$file.Name; sha256=(Get-FileHash $file.FullName).Hash; exit=$result.ExitCode; signature=$signature}
    if ($env:SCENE -like 'upgrade-*') {
        $roots = @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*')
        $entries = @(Get-ItemProperty -Path $roots -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like 'TradeQuill*' })
        Record "$source-application-list" @{count=$entries.Count;versions=@($entries | ForEach-Object { [string]$_.DisplayVersion })}
    }
    return $result.ExitCode
}
function Start-Desktop {
    if (Get-Process -Name tradequill -ErrorAction SilentlyContinue) { throw 'Previous app is running' }
    $dirs = @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('CommonPrograms'))
    $links = @(Get-ChildItem $dirs -Filter 'TradeQuill.lnk' -Recurse -File)
    if ($links.Count -lt 1) { throw 'No installed shortcut' }
    $link = $links[0]
    $shell = New-Object -ComObject Shell.Application
    $item = $shell.Namespace($link.DirectoryName).ParseName($link.Name)
    $linkId = $item.ExtendedProperty('System.AppUserModel.ID')
    $exe = (New-Object -ComObject WScript.Shell).CreateShortcut($link.FullName).TargetPath
    $script:installedPath = $exe
    $script:installedHash = (Get-FileHash -LiteralPath $exe).Hash
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exe))
    try {
        $reader.BaseStream.Position = 0x3c
        $header = $reader.ReadUInt32()
        $reader.BaseStream.Position = $header
        if ($reader.ReadUInt32() -ne 0x4550) { throw 'Invalid executable signature' }
        if ($reader.ReadUInt16() -ne 0x8664) { throw 'Expected an x86_64 application' }
    } finally { $reader.Dispose() }
    Record 'executable' @{arch='x86_64'; machine='0x8664'; signature=(Get-AuthenticodeSignature -FilePath $exe).Status.ToString()}
    Record 'shortcut' @{id=$linkId; count=$links.Count; binary=$script:installedHash; version=(Get-Item $exe).VersionInfo.ProductVersion}
    if ($linkId -ne $aid) { throw 'Wrong notification identity' }
    Start-Process -FilePath $link.FullName
    $end = [datetime]::UtcNow.AddSeconds(45)
    do {
        Start-Sleep -Milliseconds 500
        $script:appProcess = Get-Process -Name tradequill -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Select-Object -First 1
    } while ((!$script:appProcess -or !$script:appProcess.MainWindowHandle) -and [datetime]::UtcNow -lt $end)
    if (!$script:appProcess -or !$script:appProcess.MainWindowHandle) { throw 'No installed window' }
    [void]$script:appProcess.Handle
    Record 'client-area' ([Qa186Window]::TestSize($script:appProcess.MainWindowHandle))
    Record 'launch' @{title=$script:appProcess.MainWindowTitle; session=$script:appProcess.SessionId}
    Start-Sleep -Seconds 4
    $views = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($script:appProcess.Id)" | Where-Object { $_.Name -eq 'msedgewebview2.exe' })
    Record 'WebView2' @{count=$views.Count; version=(Get-Item $views[0].ExecutablePath).VersionInfo.ProductVersion}
    if (!$views.Count) { throw 'Missing WebView2' }
}
function Close-Desktop {
    if ($script:appProcess -and !$script:appProcess.HasExited) {
        [void]$script:appProcess.CloseMainWindow()
        if (!$script:appProcess.WaitForExit(10000)) { throw 'App failed to exit normally' }
        Record 'exit' $script:appProcess.ExitCode
    }
}
. ./native.ps1
function Retry-CleanSetup {
    if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:SCENE -notlike 'upgrade-*') { throw 'Disposable upgrade VM required' }
    if ($script:appProcess -and !$script:appProcess.HasExited) { throw 'Close app first' }
    if (!(Test-Path $script:legacyPath) -or (Get-FileHash -LiteralPath $script:legacyPath).Hash -ne $legacyHash) { throw 'Unexpected legacy binary' }
    if ($ext -eq '.msi') {
        $package = @(Get-ChildItem legacy -File -Filter '*.msi' -Recurse)
        if ($package.Count -ne 1) { throw 'Missing previous installer' }
        $result = Start-Process -FilePath msiexec.exe -ArgumentList @('/x', ('"' + $package[0].FullName + '"'), '/qn','/norestart') -Wait -PassThru
    } else {
        $uninstall = Join-Path (Split-Path $script:legacyPath) 'uninstall.exe'
        $result = Start-Process -FilePath $uninstall -ArgumentList '/S' -Wait -PassThru
    }
    Record 'fallback-remove-previous-app' @{exit=$result.ExitCode}
    if ($result.ExitCode -notin @(0,3010)) { throw 'Previous installer removal failed' }
    Check-Storage 'retained'
    if ((Install-Desktop 'release') -notin @(0,3010)) { throw 'Reinstallation failed' }
    Start-Desktop
    Check-Ui 'home'
    if ($legacyHash -eq $script:installedHash) { throw 'Reinstall retained legacy binary' }
    Record 'fallback-reinstalled' @{binary=$script:installedHash}
}
function Check-Storage([string]$name) {
    $output = python store.py $name
    if ($LASTEXITCODE) { throw "Storage scene failed: $name" }
    Record $name ($output | ConvertFrom-Json)
}
Record 'host' @{os=$os.Caption;version=$os.Version;arch=$env:RUNNER_ARCH;interactive=[Environment]::UserInteractive; scene=$env:SCENE;phase=$env:QA_PHASE}
$originalQuiet = $null
try {
    if ($env:SCENE -in @('reminders','record','candidate','candidate-record','transient','overnight')) {
        $originalQuiet = Set-QuietMode 0
    }
    if ($env:SCENE -like 'upgrade-*') {
        if ((Install-Desktop 'legacy') -notin @(0,3010)) { throw 'Legacy install failed' }
        Start-Desktop
        Check-Ui 'legacy'
        $legacyHash = $script:installedHash
        $script:legacyPath = $script:installedPath
        Close-Desktop
        Check-Storage 'legacy-seed'
    }
    $exitCode = Install-Desktop 'release'
    if ($exitCode -in @(0,3010)) {
        Start-Desktop
        Check-Ui 'home'
    } elseif ($env:SCENE -notlike 'upgrade-*') { throw "Setup returned $exitCode" }
    if ($env:SCENE -like 'upgrade-*') {
        $replaced = ($exitCode -in @(0,3010) -and $legacyHash -ne $script:installedHash)
        $upgradeEvent = if ($env:QA_PHASE -eq 'stable') { 'stable-release-upgrade' } else { 'same-version-replacement' }
        Record $upgradeEvent @{binaryChanged=$replaced;installerExit=$exitCode;previous=$legacyHash;after=$script:installedHash}
        if (!$replaced) {
            Close-Desktop
            Retry-CleanSetup
        }
        Check-Storage 'upgrade'
        Close-Desktop
        Start-Desktop
        Check-Ui 'home'
        Check-Storage 'upgrade'
    } elseif ($env:SCENE -eq 'preflight') {
        Record 'start-apps' @(Get-StartApps | Where-Object { $_.Name -eq 'TradeQuill' } | Select-Object Name,AppID)
        [void](Inspect-Notifications 'baseline')
        Close-Desktop
        Check-Storage 'seed'
        Start-Desktop
        Check-Storage 'observe'
        [void](Inspect-Notifications 'submitted')
        Check-Ui 'preflight'
        Set-AppNotifications 0
        Set-AppNotifications 1
    } else {
        Check-Storage 'new'
        if ($env:SCENE -in @('clean-nsis','reports')) { . ./reports.ps1 }
        if ($env:SCENE -in @('reminders','record','candidate','candidate-record','transient','overnight')) { . ./reminders.ps1 }
    }
} finally {
    Close-Desktop
    if ($null -ne $originalQuiet) { [void](Set-QuietMode $originalQuiet) }
}
