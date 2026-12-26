function Assert-Toasts([string]$label, [int]$count, [string]$auth='Enabled') {
    Start-Sleep -Seconds 2
    $found = Inspect-Notifications $label
    if ($script:observed.read -ne 'returned') { throw 'Windows notification history was unavailable' }
    if ($auth -and $script:observed.authorization -ne $auth) { throw "Unexpected notification setting for $label" }
    if ($found -ne $count) { throw "Expected $count toasts for $label, got $found" }
    if ($count -gt 0) {
        foreach ($item in $script:observed.history) {
            if ($item -notmatch 'TradeQuill 跟进提醒' -or $item -notmatch '今日 [01] 项待办，另有 [12] 项逾期未完成。') { throw 'Unexpected notification body' }
        }
    }
}
if ((Get-Date).Hour -lt 9) { throw 'Use a local time after 09:00' }
Assert-Toasts 'fresh' 0 ''
Close-Desktop
Check-Storage 'seed'
if ($env:SCENE -eq 'overnight') { . ./overnight.ps1; return }
if ($env:SCENE -eq 'record' -or $env:SCENE -eq 'candidate-record') {
    Check-Storage 'fail-record'
    Start-Desktop
    Check-Ui 'failed'
    Check-Storage 'unsent'
    Assert-Toasts 'record-failed' 1
    Check-Storage 'fix-record'
    Check-Ui 'retry'
    Check-Storage 'sent'
    Assert-Toasts 'only-record-retried' 1
} elseif ($env:SCENE -eq 'transient') {
    $script:control = Join-Path $env:LOCALAPPDATA 'QA186-notify-test'
    if (Test-Path $script:control) { throw 'Test control must start empty' }
    New-Item -ItemType Directory $script:control | Out-Null
    $log = Join-Path $script:control 'commands.txt'
    Start-Desktop
    Check-Ui 'initial-observation'
    Check-Storage 'observe'
    [void](Inspect-Notifications 'uncontrolled')
    Close-Desktop
    $seen = @([IO.File]::ReadAllLines($log))
    Record 'commands-before-controlled-run' $seen
    if ($seen.Count -lt 2 -or $seen[0] -ne 'received' -or $seen[1] -ne 'rejected') { throw 'Initial command did not reject' }
    Move-Item $log (Join-Path $script:control 'previous-commands.txt')
    & .\toast\target\debug\qa186-toast.exe clear-qa-registration
    if ($LASTEXITCODE) { throw 'Unable to reset test-only toasts' }
    Check-Storage 'clear'
    [void](New-Item -ItemType File (Join-Path $script:control 'barrier'))
    Start-Desktop
    Check-Ui 'transient'
    if ((@(Get-Content $log) -join ',') -ne 'received,rejected') { throw 'Unexpected initial failure sequence' }
    Record 'commands-after-error' @([IO.File]::ReadAllLines($log))
    Check-Storage 'unsent'
    Assert-Toasts 'first-command-rejected' 0 ''
    Check-Ui 'submitted'
    Check-Storage 'sent'
    Assert-Toasts 'recovered-from-rejection' 1
} else {
    Start-Desktop
    Check-Ui 'registered'
    Check-Storage 'sent'
    Assert-Toasts 'initial-registration' 1
    Close-Desktop
    & .\toast\target\debug\qa186-toast.exe clear-qa-registration
    if ($LASTEXITCODE) { throw 'Unable to reset test-only registration toast' }
    Check-Storage 'clear'
    Set-AppNotifications 0
    Start-Desktop
    Check-Ui 'disabled'
    Check-Storage 'unsent'
    Assert-Toasts 'denied' 0 'DisabledForApplication'
    Set-AppNotifications 1
    Check-Ui 'recovered'
    Check-Storage 'sent'
    Assert-Toasts 'delivered' 1
}
Check-Ui 'focus'
Check-Storage 'sent'
Assert-Toasts 'after-refocus' 1
Close-Desktop
Start-Desktop
Check-Ui 'restart'
Check-Storage 'sent'
Assert-Toasts 'same-day-restart' 1

if ($env:SCENE -eq 'transient') {
    Record 'commands-after-restart' @([IO.File]::ReadAllLines($log))
    if ((@(Get-Content $log) -join ',') -ne 'received,rejected,submitted') { throw 'Unexpected failure retry count' }
}
