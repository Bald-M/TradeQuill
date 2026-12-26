if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_REF -ne 'refs/heads/codex/186-windows-qa') { throw 'Only on a disposable Windows profile' }
$zone = (Get-TimeZone).Id
$first = (Get-Date).Date
$secondZone = Get-TimeZone -Id 'Line Islands Standard Time'
$secondTime = [TimeZoneInfo]::ConvertTimeFromUtc([DateTime]::UtcNow,$secondZone)
if ($secondTime.Date -ne $first.AddDays(1) -or $secondTime.Hour -lt 9) { throw 'Run in the real UTC 19:01 to 23:30 window' }
try {
    Start-Desktop
    Check-Ui 'today'
    Check-Storage 'sent'
    Assert-Toasts 'before-zone-change' 1
    Close-Desktop
    Start-Desktop
    Check-Ui 'restart'
    Check-Storage 'sent'
    Assert-Toasts 'before-zone-change-repeat' 1
    Close-Desktop
    Set-TimeZone -Id $secondZone.Id
    [TimeZoneInfo]::ClearCachedData()
    Record 'local-date-change' @{from=$zone; to=(Get-TimeZone).Id; utc=[DateTime]::UtcNow.ToString('o'); expected=$secondTime.ToString('o')}
    if ((Get-Date).Date -ne $first.AddDays(1) -or (Get-Date).Hour -lt 9) { throw 'Expected next local date after 09:00' }
    Start-Desktop
    Check-Ui 'next'
    Check-Storage 'next'
    Assert-Toasts 'next-local-day' 2
    $todayToasts = @($script:observed.history | Where-Object { $_ -match '今日 1 项待办，另有 1 项逾期未完成。' })
    $nextToasts = @($script:observed.history | Where-Object { $_ -match '今日 0 项待办，另有 2 项逾期未完成。' })
    if ($todayToasts.Count -ne 1 -or $nextToasts.Count -ne 1) { throw 'Unexpected next-day summary' }
    Close-Desktop
    Start-Desktop
    Check-Ui 'restart'
    Check-Storage 'next'
    Assert-Toasts 'next-local-day-repeat' 2
} finally {
    Close-Desktop
    Set-TimeZone -Id $zone
    [TimeZoneInfo]::ClearCachedData()
    if ((Get-TimeZone).Id -ne $zone) { throw 'Failed to restore initial time zone' }
    Record 'original-zone-restored' $zone
}
