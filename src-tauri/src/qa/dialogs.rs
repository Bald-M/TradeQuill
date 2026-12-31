//! 操作产品真正打开的两个系统窗口：选数据库文件的窗口，和加载前的确认框。
//! 页面点「选择文件…」以后，用步骤 `system-<动作>` 操作。每一步先等窗口出现，做完再等它关掉。
//!
//! - `picker`、`confirm`：只等窗口出现，返回窗口上的文字。
//! - `cancel`：在选文件窗口里取消。
//! - `choose`：选中那个文件并点「打开」。
//! - `decline`、`load`：在确认框里点「取消」、「加载」。
//! - `shot-<名>`：截整个屏幕。系统窗口不在页面截图里。
//!
//! 只动这个进程自己的窗口：Windows 用窗口消息；macOS 在主线程上操作主窗口下面挂着的 sheet。
//! macOS 的选文件窗口由另一个系统进程绘制，应用点不了它的「打开」，要请系统按回车。
//! 按键和截屏只在 GitHub 的机器上执行，在本机会打扰用户。

use super::{fault, unused, StepError};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Picker,
    Confirm,
}

pub(super) fn run(
    step: &str,
    window: &tauri::WebviewWindow,
    file: &Path,
    dir: &Path,
) -> Result<Option<String>, StepError> {
    let shown = |kind| {
        until(WAIT, || native::describe(window, kind))?
            .ok_or(fault("QA_SYSTEM", "系统窗口没有出现。"))
    };
    let closed = |kind| {
        until(WAIT, || {
            Ok(native::describe(window, kind)?.is_none().then_some(()))
        })?
        .ok_or(fault("QA_SYSTEM", "系统窗口没有关掉。"))
    };
    let text = match step {
        "picker" => shown(Kind::Picker)?,
        "confirm" => shown(Kind::Confirm)?,
        "cancel" => {
            let text = shown(Kind::Picker)?;
            native::cancel(window)?;
            closed(Kind::Picker)?;
            text
        }
        "choose" => {
            shown(Kind::Picker)?;
            let how = native::choose(window, file)?;
            closed(Kind::Picker)?;
            how
        }
        "decline" | "load" => {
            let text = shown(Kind::Confirm)?;
            native::answer(window, step == "load")?;
            closed(Kind::Confirm)?;
            text
        }
        _ => match step.split_once('-') {
            Some(("shot", name)) => screen(&unused(dir, &format!("shot-system-{name}")))
                .map_or_else(|error| error, |()| "saved".into()),
            _ => return Err(fault("QA_STEP", "没有这个动作。")),
        },
    };
    Ok(Some(text))
}

/// 每 0.1 秒读一次，直到有值；到时间还没有就返回空。
fn until<T>(
    limit: Duration,
    mut read: impl FnMut() -> Result<Option<T>, StepError>,
) -> Result<Option<T>, StepError> {
    let start = Instant::now();
    loop {
        let value = read()?;
        if value.is_some() || start.elapsed() > limit {
            return Ok(value);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 执行系统自带的命令行工具，最多等 20 秒。只在 GitHub 的机器上执行。
fn tool(command: &mut Command) -> Result<(), String> {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return Err("只在 GitHub 的机器上执行".into());
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let start = Instant::now();
    loop {
        if child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            break;
        }
        if start.elapsed() > WAIT {
            let _ = child.kill();
            return Err("超过 20 秒没有结束".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
}

#[cfg(target_os = "macos")]
fn screen(path: &Path) -> Result<(), String> {
    tool(
        Command::new("/usr/sbin/screencapture")
            .args(["-x", "-t", "png"])
            .arg(path),
    )
}

#[cfg(windows)]
fn screen(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
        $canvas = [System.Drawing.Graphics]::FromImage($image)
        $canvas.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
        $image.Save($env:QA_SHOT, [System.Drawing.Imaging.ImageFormat]::Png)";
    tool(
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("QA_SHOT", path)
            // 不要弹出命令行窗口，它会盖住要拍的内容。
            .creation_flags(0x0800_0000),
    )
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::qa::{logged, reply};
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSString;
    use std::{ptr::null_mut, sync::mpsc};

    type Object = *mut AnyObject;

    /// 在主线程上取主窗口和它下面挂着的 sheet，没有时是空指针。
    fn with_sheet<T: Send + 'static>(
        window: &tauri::WebviewWindow,
        work: impl FnOnce(Object, Object) -> T + Send + 'static,
    ) -> Result<T, StepError> {
        let (done, ready) = mpsc::channel();
        window
            .with_webview(move |webview| {
                let host = webview.ns_window().cast::<AnyObject>();
                // SAFETY: 主线程；指针来自仍打开的主窗口。
                let sheet: Object = unsafe { msg_send![host, attachedSheet] };
                let _ = done.send(work(host, sheet));
            })
            .map_err(logged("QA_VIEW", "无法访问页面。"))?;
        reply(ready)
    }

    /// NSOpenPanel 继承自 NSSavePanel。
    unsafe fn is_picker(sheet: Object) -> bool {
        !sheet.is_null() && msg_send![sheet, isKindOfClass: class!(NSSavePanel)]
    }

    unsafe fn text(object: *mut NSString) -> String {
        object
            .as_ref()
            .map(|text| text.to_string())
            .unwrap_or_default()
    }

    /// 视图里的全部按钮和文字，按显示层次。
    unsafe fn controls(view: Object, found: &mut Vec<(bool, String, Object)>) {
        if view.is_null() {
            return;
        }
        if msg_send![view, isKindOfClass: class!(NSButton)] {
            let title: *mut NSString = msg_send![view, title];
            found.push((true, text(title), view));
        } else if msg_send![view, isKindOfClass: class!(NSTextField)] {
            let value: *mut NSString = msg_send![view, stringValue];
            found.push((false, text(value), view));
        }
        let children: Object = msg_send![view, subviews];
        let count: usize = msg_send![children, count];
        for index in 0..count {
            let child: Object = msg_send![children, objectAtIndex: index];
            controls(child, found);
        }
    }

    unsafe fn alert(sheet: Object) -> Vec<(bool, String, Object)> {
        let mut found = Vec::new();
        if !sheet.is_null() && !is_picker(sheet) {
            let content: Object = msg_send![sheet, contentView];
            controls(content, &mut found);
        }
        found
    }

    pub(super) fn describe(
        window: &tauri::WebviewWindow,
        kind: Kind,
    ) -> Result<Option<String>, StepError> {
        // SAFETY: 主线程；sheet 在回调期间一直挂着。
        with_sheet(window, move |_, sheet| unsafe {
            if kind == Kind::Picker {
                return is_picker(sheet).then(|| {
                    let message: *mut NSString = msg_send![sheet, message];
                    text(message)
                });
            }
            let texts: Vec<String> = alert(sheet).into_iter().map(|(_, text, _)| text).collect();
            texts.iter().any(|text| text == "加载").then(|| {
                let texts: Vec<_> = texts.into_iter().filter(|text| !text.is_empty()).collect();
                texts.join(" | ")
            })
        })
    }

    pub(super) fn cancel(window: &tauri::WebviewWindow) -> Result<(), StepError> {
        // SAFETY: 同上。
        with_sheet(window, |_, sheet| unsafe {
            if is_picker(sheet) {
                let _: () = msg_send![sheet, cancel: null_mut::<AnyObject>()];
            }
        })
    }

    pub(super) fn answer(window: &tauri::WebviewWindow, load: bool) -> Result<(), StepError> {
        let name = if load { "加载" } else { "取消" };
        // SAFETY: 同上。
        with_sheet(window, move |_, sheet| unsafe {
            for (is_button, title, button) in alert(sheet) {
                if is_button && title == name {
                    let _: () = msg_send![button, performClick: null_mut::<AnyObject>()];
                    return;
                }
            }
        })
    }

    /// 选文件窗口里现在选中的文件。
    fn selected(window: &tauri::WebviewWindow) -> Result<Option<String>, StepError> {
        // SAFETY: 同上。
        with_sheet(window, |_, sheet| unsafe {
            if !is_picker(sheet) {
                return None;
            }
            let url: Object = msg_send![sheet, URL];
            if url.is_null() {
                return None;
            }
            let path: *mut NSString = msg_send![url, path];
            Some(text(path))
        })
    }

    /// 请系统向这个应用按键。
    fn keys(lines: &str) -> Result<(), String> {
        let script = format!(
            "tell application \"System Events\"
                set frontmost of (first process whose unix id is {}) to true
                delay 0.5
                {lines}
            end tell",
            std::process::id()
        );
        tool(Command::new("/usr/bin/osascript").args(["-e", &script]))
    }

    pub(super) fn choose(window: &tauri::WebviewWindow, file: &Path) -> Result<String, StepError> {
        let path = file.to_string_lossy().into_owned();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let target = path.clone();
        // 地址是一个文件时，窗口转到它所在的文件夹并选中它。
        // SAFETY: 同上。
        with_sheet(window, move |_, sheet| unsafe {
            if is_picker(sheet) {
                let path = NSString::from_str(&target);
                let url: Object = msg_send![class!(NSURL), fileURLWithPath: &*path];
                let _: () = msg_send![sheet, setDirectoryURL: url];
            }
        })?;
        let chosen = until(Duration::from_secs(8), || {
            Ok(selected(window)?.filter(|path| path.ends_with(&*name)))
        })?;
        let mut log = vec![format!("选中 {}", chosen.is_some())];
        let gone = || {
            until(Duration::from_secs(5), || {
                Ok(describe(window, Kind::Picker)?.is_none().then_some(()))
            })
        };
        let pressed = if chosen.is_some() {
            keys("key code 36")
        } else {
            keys(&format!(
                "keystroke \"g\" using {{command down, shift down}}
                delay 2
                keystroke \"{path}\"
                delay 1
                key code 36
                delay 2
                key code 36"
            ))
        };
        log.push(format!("系统按键 {pressed:?}"));
        if gone()?.is_some() {
            return Ok(log.join("；"));
        }
        // 系统按键没有生效时，只有已经选中文件才能由应用结束这个窗口。
        let ended = with_sheet(window, |host, sheet| unsafe {
            if !is_picker(sheet) {
                return false;
            }
            let url: Object = msg_send![sheet, URL];
            if url.is_null() {
                return false;
            }
            let _: () = msg_send![host, endSheet: sheet, returnCode: 1isize];
            true
        })?;
        log.push(format!("由应用结束 {ended}"));
        Ok(log.join("；"))
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::ffi::OsStrExt;

    type Handle = isize;

    const DIALOG: &str = "#32770";
    /// 选文件窗口里文件名输入框的编号。
    const FILE_NAME: i32 = 1148;
    const OK: usize = 1;
    const CANCEL: usize = 2;
    const WM_SETTEXT: u32 = 0x000C;
    const WM_COMMAND: u32 = 0x0111;
    /// 点 TaskDialog 的一个按钮。编号见 rfd 的 message_dialog.rs。
    const TDM_CLICK_BUTTON: u32 = 0x0400 + 102;
    const LOAD: usize = 1000;
    const DECLINE: usize = 1001;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(each: extern "system" fn(Handle, isize) -> i32, list: isize) -> i32;
        fn EnumChildWindows(
            parent: Handle,
            each: extern "system" fn(Handle, isize) -> i32,
            list: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(window: Handle, process: *mut u32) -> u32;
        fn GetClassNameW(window: Handle, text: *mut u16, length: i32) -> i32;
        fn GetWindowTextW(window: Handle, text: *mut u16, length: i32) -> i32;
        fn IsWindowVisible(window: Handle) -> i32;
        fn GetDlgItem(window: Handle, id: i32) -> Handle;
        fn GetDlgCtrlID(window: Handle) -> i32;
        fn SendMessageW(window: Handle, message: u32, wide: usize, long: isize) -> isize;
        fn PostMessageW(window: Handle, message: u32, wide: usize, long: isize) -> i32;
    }

    extern "system" fn collect(window: Handle, list: isize) -> i32 {
        // SAFETY: list 是 windows 传进来的 Vec，枚举期间一直有效。
        unsafe { (*(list as *mut Vec<Handle>)).push(window) };
        1
    }

    /// 全部顶层窗口，或者一个窗口里的全部控件。
    fn windows(parent: Option<Handle>) -> Vec<Handle> {
        let mut found: Vec<Handle> = Vec::new();
        let list = &mut found as *mut Vec<Handle> as isize;
        // SAFETY: collect 只在这次调用里使用 list。
        unsafe {
            match parent {
                Some(parent) => EnumChildWindows(parent, collect, list),
                None => EnumWindows(collect, list),
            }
        };
        found
    }

    fn text(
        window: Handle,
        read: unsafe extern "system" fn(Handle, *mut u16, i32) -> i32,
    ) -> String {
        let mut buffer = [0u16; 300];
        // SAFETY: 长度和缓冲区一致。
        let length = unsafe { read(window, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
    }

    /// 这个进程里标题相符的对话框。
    fn dialog(kind: Kind) -> Option<Handle> {
        let title = match kind {
            Kind::Picker => "加载数据库文件",
            Kind::Confirm => "确认加载数据库",
        };
        windows(None).into_iter().find(|&window| {
            let mut process = 0;
            // SAFETY: 窗口随时可能关掉，这时返回 0。
            let shown = unsafe {
                GetWindowThreadProcessId(window, &mut process);
                IsWindowVisible(window) != 0
            };
            shown
                && process == std::process::id()
                && text(window, GetClassNameW) == DIALOG
                && text(window, GetWindowTextW) == title
        })
    }

    pub(super) fn describe(
        _: &tauri::WebviewWindow,
        kind: Kind,
    ) -> Result<Option<String>, StepError> {
        Ok(dialog(kind).map(|window| text(window, GetWindowTextW)))
    }

    /// 和点对话框里这个编号的按钮一样。
    fn command(dialog: Handle, id: usize) {
        // SAFETY: 句柄失效时系统返回失败。
        unsafe { PostMessageW(dialog, WM_COMMAND, id, GetDlgItem(dialog, id as i32)) };
    }

    pub(super) fn cancel(_: &tauri::WebviewWindow) -> Result<(), StepError> {
        if let Some(dialog) = dialog(Kind::Picker) {
            command(dialog, CANCEL);
        }
        Ok(())
    }

    pub(super) fn answer(_: &tauri::WebviewWindow, load: bool) -> Result<(), StepError> {
        if let Some(dialog) = dialog(Kind::Confirm) {
            let id = if load { LOAD } else { DECLINE };
            // SAFETY: 同上。
            unsafe { SendMessageW(dialog, TDM_CLICK_BUTTON, id, 0) };
        }
        Ok(())
    }

    pub(super) fn choose(_: &tauri::WebviewWindow, file: &Path) -> Result<String, StepError> {
        let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        // 窗口刚打开时还在读文件夹，太早填的内容会被清掉。
        std::thread::sleep(Duration::from_millis(1500));
        for attempt in 1..=3 {
            let Some(dialog) = dialog(Kind::Picker) else {
                break;
            };
            let edit = windows(Some(dialog)).into_iter().find(|&control| {
                // SAFETY: 同上。
                let id = unsafe { GetDlgCtrlID(control) };
                id == FILE_NAME && text(control, GetClassNameW) == "Edit"
            });
            let edit = edit.ok_or(fault("QA_SYSTEM", "选文件窗口里没有文件名输入框。"))?;
            // SAFETY: path 以 0 结尾，SendMessageW 返回之前一直有效。
            unsafe { SendMessageW(edit, WM_SETTEXT, 0, path.as_ptr() as isize) };
            command(dialog, OK);
            let gone = until(Duration::from_secs(5), || {
                Ok(self::dialog(Kind::Picker).is_none().then_some(()))
            })?;
            if gone.is_some() {
                return Ok(format!("填写文件名并点「打开」，第 {attempt} 次"));
            }
        }
        Err(fault("QA_SYSTEM", "没有选中文件。"))
    }
}
