function Get-NotificationSettings {
    $root = [Windows.Automation.AutomationElement]::RootElement
    $roots = $root.FindAll([Windows.Automation.TreeScope]::Children, [Windows.Automation.Condition]::TrueCondition)
    $settings = @($roots | Where-Object { $_.Current.Name -eq 'Settings' })
    if ($settings.Count -ne 1) { throw "Expected Windows Settings, found $($settings.Count)" }
    $settings[0].FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
}
function Get-NotificationControls {
    $elements = @(Get-NotificationSettings)
    $result = @()
    foreach ($element in $elements) {
        $na = $element.Current.Name
        $id = $element.Current.AutomationId
        $type = $element.Current.ControlType.ProgrammaticName
        $toggle = $null
        $supported = $element.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)
        if ($na -match 'TradeQuill|notifications|Do not disturb' -or $id -like '*tradequill*' -or $supported) {
            $val = if ($supported) {$toggle.Current.ToggleState.ToString()} else {'n/a'}
            $result += @{name=$na;id=$id;type=$type;toggle=$val}
        }
    }
    Record 'Settings-controls' $result
    return $elements
}
function Set-AppNotifications([int]$enabled) {
    if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REF -ne 'refs/heads/codex/186-windows-qa') { throw 'Only on a disposable Windows profile' }
    Start-Process 'ms-settings:notifications'
    Start-Sleep -Seconds 6
    $elements = @(Get-NotificationControls)
    $quiet = @($elements | Where-Object { $_.Current.Name -eq 'Do not disturb' -and $_.Current.AutomationId -like '*MuteNotification*ToggleSwitch' })
    if ($env:SCENE -ne 'preflight' -and ($quiet.Count -ne 1 -or [int]$quiet[0].GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -ne 0)) { throw 'Do not disturb became active' }
    $found = @()
    foreach ($element in $elements) {
        if ($element.Current.Name -notlike '*TradeQuill*' -and $element.Current.AutomationId -notlike '*tradequill*') { continue }
        $toggle = $null
        if ($element.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) { $found += $toggle }
    }
    if ($found.Count -ne 1) { throw "Expected a single TradeQuill notification switch, found $($found.Count)" }
    if ([int]$found[0].Current.ToggleState -ne $enabled) { $found[0].Toggle() }
    Start-Sleep -Seconds 2
    if ([int]$found[0].Current.ToggleState -ne $enabled) { throw 'Windows toggle failed to change state' }
    [void](Inspect-Notifications "notification-setting-$enabled")
}
function Set-QuietMode([int]$enabled) {
    if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REF -ne 'refs/heads/codex/186-windows-qa') { throw 'Only on a disposable Windows profile' }
    Start-Process 'ms-settings:notifications'
    Start-Sleep -Seconds 6
    $matchesQuiet = @(Get-NotificationSettings | Where-Object { $_.Current.Name -eq 'Do not disturb' -and $_.Current.AutomationId -like '*MuteNotification*ToggleSwitch' })
    if ($matchesQuiet.Count -ne 1) { throw 'Unable to verify Do not disturb' }
    $toggle = $matchesQuiet[0].GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
    $initial = [int]$toggle.Current.ToggleState
    if ($initial -ne $enabled) { $toggle.Toggle(); Start-Sleep -Seconds 2 }
    $current = [int]$toggle.Current.ToggleState
    Record 'quiet-mode' @{before=$initial; after=$current}
    if ($current -ne $enabled) { throw 'Do not disturb mismatch' }
    return $initial
}
