Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Drawing,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Qa186Window {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rc);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rc);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    public static Rect ClientArea(IntPtr h) {
        Rect c;
        Point offset = new Point();
        if (!GetClientRect(h,out c) || !ClientToScreen(h,ref offset)) throw new Exception("Cannot find client rectangle");
        c.Left += offset.X;
        c.Right += offset.X;
        c.Top += offset.Y;
        c.Bottom += offset.Y;
        return c;
    }
    public static string TestSize(IntPtr h) {
        Rect c,w;
        uint dpi=GetDpiForWindow(h);
        if (!GetClientRect(h,out c) || !GetWindowRect(h,out w)) throw new Exception("Missing window bounds");
        int width = 900 * (int)dpi / 96;
        int height = 600 * (int)dpi / 96;
        if (!MoveWindow(h,20,18,width+w.Right-w.Left-c.Right,height+w.Bottom-w.Top-c.Bottom,true)) throw new Exception("Unable to move window");
        if (!GetClientRect(h,out c) || c.Right!=width || c.Bottom!=height) throw new Exception("Unexpected client size");
        return String.Format("{0}x{1} @ {2} dpi",c.Right,c.Bottom,dpi);
    }
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][Qa186Window]::SetProcessDPIAware()
function Get-UiTree {
    $window = [Windows.Automation.AutomationElement]::FromHandle($script:appProcess.MainWindowHandle)
    $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
}
function Capture-Ui([string]$name) {
    $b = [Qa186Window]::ClientArea($script:appProcess.MainWindowHandle)
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $x = [Math]::Max([int]$b.Left,0)
    $y = [Math]::Max([int]$b.Top,0)
    $w = [Math]::Min([int]$b.Right,$screen.Width) - $x
    $h = [Math]::Min([int]$b.Bottom,$screen.Height) - $y
    if ($w -le 0 -or $h -le 0) { throw 'Window not visible on desktop' }
    $image = New-Object System.Drawing.Bitmap $w, $h
    $ctx = [Drawing.Graphics]::FromImage($image)
    try {
        $ctx.CopyFromScreen($x,$y,0,0,$image.Size)
        $image.Save((Join-Path $PSScriptRoot "evidence/$name.png"),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $ctx.Dispose(); $image.Dispose() }
}
function Focus-Desktop {
    $hwnd = $script:appProcess.MainWindowHandle
    [void][Qa186Window]::ShowWindow($hwnd,6)
    Start-Sleep -Milliseconds 750
    [void][Qa186Window]::ShowWindow($hwnd,9)
    [void][Qa186Window]::SetForegroundWindow($hwnd)
    Start-Sleep -Milliseconds 1700
    if ([Qa186Window]::GetForegroundWindow() -ne $hwnd) { throw 'Failed to restore installed app focus' }
}
function Click-UiButton([string]$name,[bool]$required=$true) {
    $buttons = @(Get-UiTree | Where-Object {$_.Current.Name -eq $name -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button})
    if (!$buttons.Count -and !$required) { return }
    if ($buttons.Count -ne 1) { throw "Expected one button $name, got $($buttons.Count)" }
    $pattern = $buttons[0].GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
    Start-Sleep -Milliseconds 1000
}
function Check-Ui([string]$name) {
    $expected = @{disabled='系统通知已关闭';failed='记录失败';retry='已补记';recovered='已提交今日提醒';submitted='已提交今日提醒';transient='系统提醒发送失败';next='已提交今日提醒'}
    $hwnd = $script:appProcess.MainWindowHandle
    [void][Qa186Window]::SetForegroundWindow($hwnd)
    [void](Get-UiTree)
    Start-Sleep -Milliseconds 1400
    try {
        $loaded = $false
        $start = [datetime]::UtcNow
        for ($attempt = 0; $attempt -lt 55; $attempt++) {
            $tree = @(Get-UiTree)
            $nav = @($tree | Where-Object {$_.Current.Name -in @('跳过','业务管理','工作台')})
            if ($nav.Count -gt 0) { $loaded = $true; break }
            if ($script:appProcess.HasExited) { throw 'App exited while loading' }
            if ($attempt -in @(4,14,29,50)) {
                Record 'loading' @{step=$name; nodes=$tree.Count; db=(Test-Path (Join-Path $env:APPDATA 'com.tradequill.desktop/tradequill.sqlite3'));elapsed=([datetime]::UtcNow-$start).TotalSeconds}
                if ($attempt -eq 14) { Focus-Desktop }
            }
            Start-Sleep -Seconds 1
        }
        if (!$loaded) { throw 'Desktop did not become ready within a minute' }
        Start-Sleep -Milliseconds 800
        Click-UiButton '跳过' $false
        if ($name -notin @('home','legacy')) {
            Click-UiButton '业务管理'
            if ($name -eq 'transient') {
                $cmdfile = Join-Path $script:control 'commands.txt'
                for ($turn = 0; $turn -lt 35 -and !(Test-Path $cmdfile); $turn++) { Start-Sleep -Milliseconds 300 }
                if ((@(Get-Content $cmdfile) -join ',') -ne 'received') { throw 'Missing first notification command' }
                [void](New-Item -ItemType File (Join-Path $script:control 'reject-now'))
                Start-Sleep -Seconds 2
            }
            if ($name -in @('retry','recovered','focus','submitted')) { Focus-Desktop }
        }
        $names = @(Get-UiTree | ForEach-Object {$_.Current.Name} | Where-Object {$_})
        $text = $names -join ' '
        $names | Set-Content "evidence/$name.txt" -Encoding UTF8
        $status = @($names | Where-Object {$_ -match '提醒|通知|已暂停提交|QA186|业务管理|今日待办|逾期未完成|跟进日历|本地模式|客户管理|工作台|^0\.\d\.\d'})
        Record $name @{nodes=$names.Count; observed=$status}
        if ($name -in @('home','legacy')) {
            foreach ($label in @('工作台','业务管理','客户管理','本地模式')) { if (!$text.Contains($label)) {throw "Missing $label"} }
            if ($text.Contains('需要桌面环境')) {throw 'Not a desktop'}
            if ($env:QA_PHASE -eq 'stable' -and $name -eq 'legacy') {
                if ($text -notmatch '(?<![0-9])0\.0\.1(?![0-9])') { throw 'Unexpected previous release version' }
            } elseif ($env:QA_PHASE -notin @('transient','preflight','candidate') -and $text -notmatch '(?<![0-9])0\.1\.0(?![0-9])') {throw 'Unexpected desktop version'}
        } else {
            foreach ($label in @('跟进日历','今日待办','QA186-TODAY')) { if (!$text.Contains($label)) {throw "Missing $label"} }
            if ($expected.ContainsKey($name) -and !$text.Contains($expected[$name])) { throw "Bad reminder state: $name" }
            if ($name -eq 'disabled' -and (!$text.Contains('Windows') -or !$text.Contains('已暂停提交'))) { throw 'Missing Windows guidance' }
            if ($name -eq 'transient' -and !$text.Contains('QA186 simulated transient notification failure')) { throw 'Unexpected source of failure' }
            if ($name -in @('restart','before-nine') -and $text.Contains('已提交今日提醒')) { throw 'Sent twice' }
        }
    } finally { Capture-Ui $name }
}
