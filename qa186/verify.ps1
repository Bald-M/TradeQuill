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
$manager = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime]
$script:appProcess = $null
function Record([string]$eventName, $value) {
    $line = @{ step=$eventName; data=$value; at=(Get-Date).ToString('o') } | ConvertTo-Json -Depth 6 -Compress
    Add-Content evidence/observations.jsonl $line -Encoding UTF8
    Write-Host $line
}
function Inspect-Notifications([string]$scene) {
    $auth = $manager::CreateToastNotifier($aid).Setting.ToString()
    $all = $manager::History.GetHistory($aid)
    $items = @()
    foreach ($item in $all) {
        $items += @($item.Content.GetElementsByTagName('text') | ForEach-Object {$_.InnerText}) -join ' / '
    }
    Record $scene @{authorization=$auth; history=$items; count=$items.Count}
    return $items.Count
}
function Install-Desktop([string]$source) {
    $files = @(Get-ChildItem $source -Recurse -File | Where-Object { $_.Extension -eq $ext })
    if ($files.Count -ne 1) { throw 'Unexpected installer list' }
    $file = $files[0]
    if ($ext -eq '.msi') {
        $result = Start-Process -FilePath msiexec.exe -ArgumentList @('/i', ('"' + $file.FullName + '"'), '/qn','/norestart') -Wait -PassThru
    } else {
        $result = Start-Process -FilePath $file.FullName -ArgumentList '/S' -Wait -PassThru
    }
    Record "$source-install" @{file=$file.Name; sha256=(Get-FileHash $file.FullName).Hash; exit=$result.ExitCode}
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
    $script:installedHash = (Get-FileHash -LiteralPath $exe).Hash
    Record 'shortcut' @{id=$linkId; count=$links.Count; binary=$script:installedHash; version=(Get-Item $exe).VersionInfo.ProductVersion}
    if ($linkId -ne $aid) { throw 'Wrong notification identity' }
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=39186'
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $exe
    $start.WorkingDirectory = (Split-Path $exe)
    $start.UseShellExecute = $false
    $script:appProcess = [Diagnostics.Process]::Start($start)
    $end = [datetime]::UtcNow.AddSeconds(45)
    do {
        Start-Sleep -Milliseconds 500
        $script:appProcess.Refresh()
    } while ((!$script:appProcess -or !$script:appProcess.MainWindowHandle) -and [datetime]::UtcNow -lt $end)
    if (!$script:appProcess -or !$script:appProcess.MainWindowHandle) { throw 'No installed window' }
    Record 'launch' @{title=$script:appProcess.MainWindowTitle; session=$script:appProcess.SessionId}
    Start-Sleep -Seconds 4
    $views = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($script:appProcess.Id)" | Where-Object { $_.Name -eq 'msedgewebview2.exe' })
    Record 'WebView2' @{count=$views.Count; diagnostics=(@($views | Where-Object {$_.CommandLine -like '*--remote-debugging-port=39186*'}).Count -gt 0)}
    if (!$views.Count) { throw 'Missing WebView2' }
}
function Close-Desktop {
    if ($script:appProcess -and !$script:appProcess.HasExited) {
        [void]$script:appProcess.CloseMainWindow()
        if (!$script:appProcess.WaitForExit(10000)) { throw 'App failed to exit normally' }
        Record 'exit' $script:appProcess.ExitCode
    }
}
function Check-Ui([string]$name) {
    $output = node ui.mjs $name
    if ($LASTEXITCODE) { throw "UI scene failed: $name" }
    Record $name @($output)
}
function Check-Storage([string]$name) {
    $output = python store.py $name
    if ($LASTEXITCODE) { throw "Storage scene failed: $name" }
    Record $name ($output | ConvertFrom-Json)
}
Record 'host' @{os=$os.Caption;version=$os.Version;arch=$env:RUNNER_ARCH;interactive=[Environment]::UserInteractive; scene=$env:SCENE}
try {
    if ($env:SCENE -like 'upgrade-*') {
        if ((Install-Desktop 'legacy') -notin @(0,3010)) { throw 'Legacy install failed' }
        Start-Desktop
        Check-Ui 'legacy'
        $legacyHash = $script:installedHash
        Close-Desktop
        Check-Storage 'legacy-seed'
    }
    $exitCode = Install-Desktop 'release'
    if ($exitCode -notin @(0,3010)) { throw "Setup returned $exitCode" }
    Start-Desktop
    Check-Ui 'home'
    if ($env:SCENE -like 'upgrade-*') {
        Record 'same-version-replacement' @{binaryChanged=($legacyHash -ne $script:installedHash)}
        Check-Storage 'upgrade'
        if ($legacyHash -eq $script:installedHash) { throw 'Installer retained legacy binary' }
    } elseif ($env:SCENE -eq 'preflight') {
        [void](Inspect-Notifications 'baseline')
        Close-Desktop
        Check-Storage 'seed'
        Start-Desktop
        Check-Ui 'preflight'
        Check-Storage 'observe'
        [void](Inspect-Notifications 'submitted')
    } else {
        Check-Storage 'new'
        if ($env:SCENE -eq 'reminders') { . ./reminders.ps1 }
    }
} finally { Close-Desktop }
