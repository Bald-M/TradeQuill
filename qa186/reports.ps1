function Find-Button([string]$label) {
    $buttons = @(Get-UiTree | Where-Object { $_.Current.Name -eq $label -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button })
    if ($buttons.Count -ne 1) { throw "Expected one button $label, found $($buttons.Count)" }
    return $buttons[0]
}
function Use-Keys([string]$keys) {
    if ([Qa186Window]::GetForegroundWindow() -ne $script:appProcess.MainWindowHandle) { throw 'Unexpected active window' }
    [Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 750
}
function Report-Controls([string]$label) {
    Start-Sleep -Milliseconds 500
    $nodes = @(Get-UiTree)
    $names = @($nodes | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
    $names | Set-Content "evidence/$label.txt" -Encoding UTF8
    $selected = @($names | Where-Object {$_ -match '统计范围|选择月份|年份|年$|月$|2024-|日期|清空|主题|2026-|重试'})
    Record $label @{items=$selected; controls=$nodes.Count}
    Capture-Ui $label
    return $names -join ' '
}
function Open-Month {
    $btn = Find-Button '快速选择月份'
    $btn.SetFocus()
    Start-Sleep -Milliseconds 300
    Use-Keys '{ENTER}'
    if ([Windows.Automation.AutomationElement]::FocusedElement.Current.Name -ne '年份') { throw 'Year was not focused' }
}
Click-UiButton '业务管理'
Click-UiButton '产品、报价与订单'
Click-UiButton '经营统计'
[void](Report-Controls 'reports')
Click-UiButton '切换到浅色主题' $false
Open-Month
$light = Report-Controls 'month-light'
if (!$light.Contains('年份') -or !$light.Contains('12 月')) { throw 'Missing month controls' }
Use-Keys '{ESC}'
if ([Windows.Automation.AutomationElement]::FocusedElement.Current.Name -ne '快速选择月份') { throw 'Focus did not return after Escape' }
Click-UiButton '切换到深色主题'
Open-Month
$dark = Report-Controls 'month-dark'
if (!$dark.Contains('年份') -or !$dark.Contains('12 月')) { throw 'Missing month controls in dark mode' }
Use-Keys '^a2024'
Use-Keys '{TAB}{TAB}'
if ([Windows.Automation.AutomationElement]::FocusedElement.Current.Name -ne '2 月') { throw 'Keyboard did not reach February' }
Use-Keys '{ENTER}'
Click-UiButton '应用统计范围'
$range = Report-Controls 'month-result'
if (!$range.Contains('2024-02-01') -or !$range.Contains('2024-02-29')) { throw 'Unexpected leap February range' }
if (!(Find-Button '清空月份').Current.IsEnabled) { throw 'Expected the clear button to be enabled' }
Open-Month
$selectedYear = [Windows.Automation.AutomationElement]::FocusedElement.GetCurrentPropertyValue([Windows.Automation.ValuePattern]::ValueProperty)
if ($selectedYear -ne '2024') { throw 'Selected year did not persist' }
[void](Report-Controls 'month-selected')
Use-Keys '{ESC}'
Click-UiButton '清空月份'
$empty = Report-Controls 'month-clear'
$clear = Find-Button '清空月份'
$emptyTrigger = Find-Button '快速选择月份'
Record 'clear-state' @{enabled=$clear.Current.IsEnabled; description=$emptyTrigger.Current.HelpText}
if ($clear.Current.IsEnabled) { throw 'Both dates must be empty after clearing the month' }
if ($emptyTrigger.Current.HelpText -and $emptyTrigger.Current.HelpText -ne '选择月份') { throw 'Unexpected month description after clearing' }
