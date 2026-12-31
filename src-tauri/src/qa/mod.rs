//! Sprint 4 原生桌面验收驱动。只存在于一次性分支，不进入 main。
//!
//! `tests/sprint4.rs` 用隔离目录启动应用；这里把 `lib.js` 和 `scenarios/<名>.js` 注入页面，
//! 页面再经唯一的 `checkpoint` 命令回来截图、按键、造故障和结束。

#[cfg(windows)]
mod cdp;
mod seed;
mod snapshot;

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{mpsc, Mutex, MutexGuard},
    time::Duration,
};

use rusqlite::Connection;
use serde::Serialize;
use tauri::{webview::PageLoadEvent, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::storage::{self, backup, restore::RestoreRuntime};

pub(crate) const IDENTIFIER: &str = "com.tradequill.sprint4.qa";
const DATABASES: [&str; 2] = ["tradequill.sqlite3", "agent-access.sqlite3"];
/// 测试程序被强行结束时，应用也不会一直留在屏幕上。
const WATCHDOG: Duration = Duration::from_secs(300);
const REPLY_LIMIT: Duration = Duration::from_secs(20);

/// 正在独占业务库的连接，见 `hold` / `release`。
static HOLD: Mutex<Option<Connection>> = Mutex::new(None);

#[derive(Debug, Serialize)]
pub(crate) struct StepError {
    code: &'static str,
    message: &'static str,
}

fn fault(code: &'static str, message: &'static str) -> StepError {
    StepError { code, message }
}

/// 细节只进本次运行的 stderr 文件，不回给页面。
fn logged<E: std::fmt::Display>(
    code: &'static str,
    message: &'static str,
) -> impl FnOnce(E) -> StepError {
    move |error| {
        eprintln!("QA {code}: {error}");
        fault(code, message)
    }
}

impl From<rusqlite::Error> for StepError {
    fn from(error: rusqlite::Error) -> Self {
        logged("QA_DATABASE", "隔离数据库操作失败。")(error)
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 隔离数据目录：环境变量指定的绝对路径，且里面有测试程序写的 `isolated` 标记。
pub(crate) fn dir() -> Result<PathBuf, String> {
    std::env::var_os("TRADEQUILL_QA")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir.join("isolated").is_file())
        .ok_or_else(|| "缺少验收用的隔离目录。".into())
}

/// 代替系统钥匙串：全部凭据放在隔离目录的一个文件里，重启后仍在。
pub(crate) fn secrets<T>(
    change: impl FnOnce(&mut BTreeMap<String, String>) -> T,
) -> Result<T, String> {
    static FILE: Mutex<()> = Mutex::new(());
    let _guard = locked(&FILE);
    let path = dir()?.join("qa-secrets.json");
    let before: BTreeMap<String, String> = if path.is_file() {
        fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or("无法读取隔离凭据文件。")?
    } else {
        BTreeMap::new()
    };
    let mut items = before.clone();
    let result = change(&mut items);
    if items != before {
        fs::write(&path, serde_json::json!(items).to_string())
            .map_err(|_| "无法写入隔离凭据文件。")?;
    }
    Ok(result)
}

/// 模型地址只用端口拼成，不可能指向外网；没有给端口时指向不可用的端口。
#[cfg(not(test))]
pub(crate) fn model_endpoint() -> &'static str {
    static URLS: std::sync::OnceLock<[String; 2]> = std::sync::OnceLock::new();
    let [plain, tls] = URLS.get_or_init(|| {
        let port = port("TRADEQUILL_QA_MODEL_PORT");
        ["http", "https"].map(|scheme| format!("{scheme}://127.0.0.1:{port}"))
    });
    // 行为 tls 见 qa/model.rs：同一个端口收下连接，但不回应握手。
    let behavior = dir().map(|dir| fs::read_to_string(dir.join("model-behavior")));
    if matches!(behavior, Ok(Ok(name)) if name == "tls") {
        tls
    } else {
        plain
    }
}

fn port(variable: &str) -> u16 {
    std::env::var(variable)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9)
}

fn phase() -> u32 {
    std::env::var("TRADEQUILL_QA_PHASE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
}

fn scenario() -> Result<String, String> {
    std::env::var("TRADEQUILL_QA_SCENARIO")
        .ok()
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()))
        .ok_or_else(|| "缺少场景名。".into())
}

/// 运行时读取脚本，改 JS 不用重新编译。
fn script() -> Result<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/qa");
    let name = scenario()?;
    let read = |file: String| {
        fs::read_to_string(root.join(&file)).map_err(|_| format!("读不到脚本 {file}。"))
    };
    let work = read(format!("scenarios/{name}.js"))?;
    // 开头写了 `// uses: <文件>` 的场景，先接上 qa/ 下的那个文件。
    let shared = work
        .lines()
        .take_while(|line| line.starts_with("//"))
        .find_map(|line| line.strip_prefix("// uses: "))
        .map_or(Ok(String::new()), |file| read(file.trim().into()))?;
    let info = serde_json::json!({
        "scenario": name,
        "phase": phase(),
        "os": std::env::consts::OS,
        "port": port("TRADEQUILL_QA_PORT"),
        "ci": std::env::var_os("CI").is_some(),
    });
    Ok(format!(
        "(() => {{\nif (window.__qa) return;\nwindow.__qa = true;\nconst QA = {info};\n{}\n{shared}\n{work}\n}})();",
        read("lib.js".into())?,
    ))
}

/// 编译时没有带 qa/tauri.json，或运行时没有隔离目录，就直接退出，窗口都不会打开。
pub(crate) fn driver(
) -> impl Fn(&tauri::Webview, &tauri::webview::PageLoadPayload<'_>) + Send + Sync + 'static {
    let configured = option_env!("TAURI_CONFIG").is_some_and(|json| json.contains(IDENTIFIER));
    let ready = if configured {
        dir().map(|_| ())
    } else {
        Err("编译时没有带验收配置，请用 qa/run.sh 运行。".into())
    };
    if let Err(message) = ready {
        eprintln!("QA {message}");
        std::process::exit(2);
    }
    std::thread::spawn(|| {
        std::thread::sleep(WATCHDOG);
        eprintln!("QA 超过运行上限，自动退出。");
        std::process::exit(3);
    });
    if let Ok(seed) = std::env::var("TRADEQUILL_QA_PREPARE") {
        std::process::exit(prepare(&seed));
    }
    |view, payload| {
        if payload.event() != PageLoadEvent::Finished {
            return;
        }
        let started = script().and_then(|js| view.eval(js).map_err(|error| error.to_string()));
        if let Err(message) = started {
            eprintln!("QA {message}");
        }
    }
}

/// 启动前的准备：只执行一个种子。此时没有窗口，应用也还没有打开业务库。返回退出码。
fn prepare(seed: &str) -> i32 {
    println!("QA prepare {seed}");
    let done = dir()
        .map_err(logged("QA_DISABLED", "当前不是验收环境。"))
        .and_then(|dir| seed::run(seed, &dir));
    match done {
        Ok(_) => 0,
        Err(StepError { code, message }) => {
            eprintln!("QA prepare {seed} {code}: {message}");
            4
        }
    }
}

/// 页面唯一的入口。步骤名只允许字母、数字、`-` 和 `_`，日志里不会出现页面文字；
/// `note` 只追加到证据目录的 notes.txt。
#[tauri::command]
pub(crate) async fn checkpoint(
    app: tauri::AppHandle,
    step: String,
    note: Option<String>,
) -> Result<Option<String>, StepError> {
    let dir = dir().map_err(logged("QA_DISABLED", "当前不是验收环境。"))?;
    if step.is_empty()
        || step.len() > 100
        || !step
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    {
        return Err(fault("QA_STEP", "步骤名不合法。"));
    }
    println!("QA {} p{} {step}", scenario().unwrap_or_default(), phase());
    save(&dir.join("last"), &step)?;
    // 模型服务的脚本，不进公开的 notes.txt。后台任务另用一份，和同时进行的对话分开。
    let script = match step.as_str() {
        "script" => Some("model-script.json"),
        "jobscript" => Some("model-script-job.json"),
        _ => None,
    };
    if let Some(file) = script {
        save(&dir.join(file), note.unwrap_or_default())?;
        return Ok(None);
    }
    // 较长的证据单独存一个文件，和截图放在一起，不进 notes.txt。
    if let Some(name) = step.strip_prefix("file-") {
        save(&dir.join(format!("{name}.txt")), note.unwrap_or_default())?;
        return Ok(None);
    }
    if let Some(note) = note {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("notes.txt"))
            .and_then(|mut file| writeln!(file, "[p{} {step}]\n{note}\n", phase()))
            .map_err(logged("QA_FILE", "无法写入隔离目录。"))?;
    }
    tauri::async_runtime::spawn_blocking(move || perform(&app, &dir, &step))
        .await
        .map_err(logged("QA_STEP", "步骤没有执行完。"))?
}

fn save(path: &Path, content: impl AsRef<[u8]>) -> Result<(), StepError> {
    fs::write(path, content).map_err(logged("QA_FILE", "无法写入隔离目录。"))
}

fn perform(app: &tauri::AppHandle, dir: &Path, step: &str) -> Result<Option<String>, StepError> {
    let window = app
        .get_webview_window("main")
        .ok_or(fault("QA_WINDOW", "主窗口不存在。"))?;
    let (verb, rest) = step.split_once('-').unwrap_or((step, ""));
    match verb {
        "start" => window
            .set_focus()
            .map_err(logged("QA_WINDOW", "无法激活窗口。"))?,
        "dir" => return Ok(Some(dir.to_string_lossy().into_owned())),
        "requests" => {
            return Ok(Some(
                fs::read_to_string(dir.join("model-requests.txt")).unwrap_or_default(),
            ))
        }
        "bodies" => {
            let count: usize = rest
                .parse()
                .map_err(logged("QA_STEP", "请写要读几个请求。"))?;
            let lines = fs::read_to_string(dir.join("model-bodies.jsonl")).unwrap_or_default();
            let lines: Vec<&str> = lines.lines().collect();
            let recent = &lines[lines.len().saturating_sub(count)..];
            return Ok(Some(format!("[{}]", recent.join(","))));
        }
        "model" => save(&dir.join("model-behavior"), rest)?,
        // 只读 CI 机器的剪贴板。QA.ci 为假时场景不要点「复制」，否则会覆盖用户的内容。
        "clipboard" if std::env::var_os("CI").is_some() => {
            let text = app.clipboard().read_text();
            return Ok(Some(
                text.map_err(logged("QA_CLIPBOARD", "读不到剪贴板。"))?,
            ));
        }
        // 系统的「键盘导航」，没有设置时是空字符串。只读。
        #[cfg(target_os = "macos")]
        "keyboard" => {
            let output = std::process::Command::new("defaults")
                .args(["read", "-g", "AppleKeyboardUIMode"])
                .output()
                .map_err(logged("QA_KEYBOARD", "读不到键盘导航设置。"))?;
            let mode = String::from_utf8_lossy(&output.stdout);
            return Ok(Some(mode.trim().to_owned()));
        }
        "small" => resize(&window, 900, 600)?,
        "large" => resize(&window, 1280, 820)?,
        // 滚动条占宽度时，WebKit 按剩下的宽度比较断点，1280 的窗口不算 1280 宽。
        "wide" => resize(&window, 1320, 820)?,
        "size" => {
            let (which, gap) = rest.split_once('-').unwrap_or_default();
            let gap = gap
                .parse::<u32>()
                .ok()
                .filter(|gap| *gap <= 80)
                .ok_or(fault("QA_WINDOW", "窗口高度修正值不合法。"))?;
            match which {
                "large" => resize(&window, 1280, 820 + gap)?,
                _ => resize(&window, 900, 600 + gap)?,
            }
        }
        // 隐藏后页面对 WebKit 不可见，和锁屏、合盖时一样。
        "hide" => window
            .hide()
            .map_err(logged("QA_WINDOW", "无法隐藏窗口。"))?,
        "show" => window
            .show()
            .map_err(logged("QA_WINDOW", "无法显示窗口。"))?,
        "shot" => native::capture(&window, &unused(dir, step))?,
        "key" => native::press(&window, rest)?,
        // 真实的鼠标单击。焦点落在哪里、有没有焦点框，两种 WebView 不同，脚本触发的点击测不出来。
        "mouse" => {
            let point = rest
                .split_once('-')
                .and_then(|(x, y)| Some((x.parse::<u16>().ok()?, y.parse::<u16>().ok()?)));
            let (x, y) = point.ok_or(fault("QA_MOUSE", "点击位置不合法。"))?;
            native::click(&window, x.into(), y.into())?;
        }
        // hold 连读取也挡住；hold-writes 只占写锁，和外部工具执行 BEGIN IMMEDIATE 一样。
        "hold" => {
            let db = connect(dir, DATABASES[0])?;
            db.execute_batch(if rest == "writes" {
                "BEGIN IMMEDIATE"
            } else {
                "BEGIN EXCLUSIVE"
            })?;
            *locked(&HOLD) = Some(db);
        }
        "release" => drop(locked(&HOLD).take()),
        "break" => rename(dir, rest, &hidden(rest))?,
        "heal" => rename(dir, &hidden(rest), rest)?,
        "failsave" => holding(dir, rest)?.execute_batch(&format!(
            "CREATE TRIGGER \"qa_insert_{rest}\" BEFORE INSERT ON \"{rest}\"
                BEGIN SELECT raise(ABORT, 'qa'); END;
             CREATE TRIGGER \"qa_update_{rest}\" BEFORE UPDATE ON \"{rest}\"
                BEGIN SELECT raise(ABORT, 'qa'); END;"
        ))?,
        "savesok" => holding(dir, rest)?.execute_batch(&format!(
            "DROP TRIGGER \"qa_insert_{rest}\"; DROP TRIGGER \"qa_update_{rest}\";"
        ))?,
        "count" => {
            let sql = format!("SELECT count(*) FROM \"{rest}\"");
            let count: i64 = holding(dir, rest)?.query_row(&sql, [], |row| row.get(0))?;
            return Ok(Some(count.to_string()));
        }
        "seed" => return seed::run(rest, dir),
        // 放行模型服务里等在这个名字上的一轮，见 qa/model.rs 的 Round。
        "open" => save(&dir.join(format!("gate-{rest}")), "")?,
        "other" => return second(dir, rest).map(Some),
        // 由测试程序强制结束进程，应用没有收尾的机会。页面可以继续操作，中断落在哪一步不固定。
        "crash" => save(&dir.join("outcome"), "crash")?,
        "keep" => snapshot::keep(dir, rest)?,
        "compare" => {
            let kept = snapshot::kept(dir, rest);
            return json(Ok(snapshot::compare(&kept, &dir.join(DATABASES[0]))?));
        }
        "backup" => return json(backup::create_backup(dir, &chosen()?)),
        "restore" => {
            let runtime = app.state::<RestoreRuntime>();
            return json(runtime.prepare_restore(dir, &chosen()?));
        }
        // 「加载数据库文件」选中文件、确认之后的部分，和 lib.rs 的 import_database 相同。
        "import" => {
            app.state::<crate::ChatRuntime>().0.cancel();
            app.state::<crate::ai::job::JobRuntime>().cancel();
            let source = chosen()?.with_extension("sqlite3");
            return json(storage::import_database(dir.to_path_buf(), &source).map(Some));
        }
        "finish" | "fail" => {
            drop(locked(&HOLD).take());
            let healthy = DATABASES.iter().try_fold(true, |healthy, name| {
                let state: String =
                    connect(dir, name)?
                        .query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
                Ok::<_, StepError>(healthy && state == "ok")
            });
            let passed = verb == "finish" && matches!(healthy, Ok(true));
            // Tauri 会丢掉退出码，测试程序只认这个文件。
            save(&dir.join("outcome"), if passed { "finish" } else { "fail" })?;
            app.exit(0);
        }
        // 其余名字只是日志标记。
        _ => {}
    }
    Ok(None)
}

/// 用同一个数据目录再启动一个应用进程，跑完辅助场景后返回它的结果：finish 或 fail。
fn second(dir: &Path, scenario: &str) -> Result<String, StepError> {
    const MESSAGE: &str = "第二个进程没有跑完。";
    let program = std::env::current_exe().map_err(logged("QA_OTHER", MESSAGE))?;
    let mut other = std::process::Command::new(program)
        .env("TRADEQUILL_QA_SCENARIO", scenario)
        .env("TRADEQUILL_QA_PHASE", "1")
        .env("WEBVIEW2_USER_DATA_FOLDER", dir.join("webview-other"))
        .spawn()
        .map_err(logged("QA_OTHER", MESSAGE))?;
    let start = std::time::Instant::now();
    while other
        .try_wait()
        .map_err(logged("QA_OTHER", MESSAGE))?
        .is_none()
    {
        if start.elapsed() > Duration::from_secs(90) {
            let _ = other.kill();
            let _ = other.wait();
            return Err(fault("QA_OTHER", MESSAGE));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let outcome = dir.join("outcome");
    let result = fs::read_to_string(&outcome).map_err(logged("QA_OTHER", MESSAGE))?;
    // 这个文件归测试程序判断第一个进程用。
    fs::remove_file(&outcome).map_err(logged("QA_FILE", "无法写入隔离目录。"))?;
    Ok(result)
}

/// 代替系统文件对话框：备份和恢复都固定选这个文件，它在应用数据目录之外。
fn chosen() -> Result<PathBuf, StepError> {
    std::env::var_os("TRADEQUILL_QA_FILES")
        .map(|dir| Path::new(&dir).join("qa.tqbackup"))
        .ok_or(fault("QA_FILE", "没有可以选择的目录。"))
}

/// 产品函数的返回值，内容和对应的 IPC 命令一样。
fn json(result: Result<impl Serialize, String>) -> Result<Option<String>, StepError> {
    let value = result.map_err(logged("QA_BACKUP", "备份或恢复准备失败。"))?;
    Ok(Some(serde_json::json!(value).to_string()))
}

/// 同名截图不覆盖前一张，后面的依次加 -2、-3。
fn unused(dir: &Path, step: &str) -> PathBuf {
    std::iter::once(step.to_owned())
        .chain((2..).map(|n| format!("{step}-{n}")))
        .map(|name| dir.join(format!("{name}.png")))
        .find(|path| !path.exists())
        .unwrap()
}

/// 逻辑尺寸。macOS 的内容区包含标题栏，页面量出差值后用步骤 `size-` 补上。
fn resize(window: &tauri::WebviewWindow, width: u32, height: u32) -> Result<(), StepError> {
    // macOS 把可调整的窗口压到屏幕高度以内。固定大小后，屏幕矮也能得到完整的大窗口，下沿在屏幕外。
    // 改窗口样式会把键盘焦点从页面上拿走，所以只改一次，并马上还给页面。
    #[cfg(target_os = "macos")]
    if window.is_resizable().unwrap_or(true) {
        let page: &tauri::Webview = window.as_ref();
        window
            .set_resizable(false)
            .and_then(|()| page.set_focus())
            .map_err(logged("QA_WINDOW", "无法固定窗口尺寸。"))?;
    }
    window
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(logged("QA_WINDOW", "无法调整窗口尺寸。"))
}

fn connect(dir: &Path, name: &str) -> Result<Connection, StepError> {
    let path = dir.join(name);
    if !path.is_file() {
        return Err(fault("QA_DATABASE", "隔离数据库还没有建立。"));
    }
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    // 改名只动这张表自己，不改写其他表、视图和触发器里的引用。
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON;")?;
    Ok(db)
}

/// 打开含有这张表的隔离库。
fn holding(dir: &Path, table: &str) -> Result<Connection, StepError> {
    for name in DATABASES {
        let db = connect(dir, name)?;
        let found: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )?;
        if found {
            return Ok(db);
        }
    }
    Err(fault("QA_TABLE", "两个隔离库里都没有这张表。"))
}

fn hidden(table: &str) -> String {
    format!("qa_hidden_{table}")
}

fn rename(dir: &Path, from: &str, to: &str) -> Result<(), StepError> {
    holding(dir, from)?.execute_batch(&format!("ALTER TABLE \"{from}\" RENAME TO \"{to}\""))?;
    Ok(())
}

/// 等主线程上的回调把结果送回来。
fn reply<T>(ready: mpsc::Receiver<T>) -> Result<T, StepError> {
    ready
        .recv_timeout(REPLY_LIMIT)
        .map_err(logged("QA_VIEW", "页面没有及时响应。"))
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use block2::RcBlock;
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use std::ptr::null_mut;

    /// 截取页面视口，输出 1 倍像素的 PNG。不需要屏幕录制权限，窗口在后台也可以。
    pub(super) fn capture(window: &tauri::WebviewWindow, path: &Path) -> Result<(), StepError> {
        let (done, ready) = mpsc::channel();
        window
            .with_webview(move |webview| {
                let view = webview.inner().cast::<AnyObject>();
                let host = webview.ns_window().cast::<AnyObject>();
                let complete = RcBlock::new(move |image: *mut AnyObject, _: *mut AnyObject| {
                    // SAFETY: WebKit 在主线程回调，图像在回调期间有效。
                    let _ = done.send(unsafe { png(image) });
                });
                // SAFETY: 主线程；两个指针来自仍打开的主窗口。
                unsafe {
                    let frame: NSRect = msg_send![view, bounds];
                    let layout: NSRect = msg_send![host, contentLayoutRect];
                    let scale: f64 = msg_send![host, backingScaleFactor];
                    // 视图延伸到标题栏下面，快照底部会多出同样高的空白，只取页面可见的高度。
                    let size = NSSize::new(frame.size.width, layout.size.height);
                    let width: *mut AnyObject =
                        msg_send![class!(NSNumber), numberWithDouble: size.width / scale];
                    let options: *mut AnyObject = msg_send![class!(WKSnapshotConfiguration), new];
                    let _: () = msg_send![options, setRect: NSRect::new(NSPoint::ZERO, size)];
                    let _: () = msg_send![options, setSnapshotWidth: width];
                    let _: () = msg_send![
                        view,
                        takeSnapshotWithConfiguration: options,
                        completionHandler: &*complete
                    ];
                    let _: () = msg_send![options, release];
                }
            })
            .map_err(logged("QA_VIEW", "无法访问页面。"))?;
        let image = reply(ready)?.ok_or(fault("QA_SHOT", "没有得到截图。"))?;
        save(path, image)
    }

    unsafe fn png(image: *mut AnyObject) -> Option<Vec<u8>> {
        if image.is_null() {
            return None;
        }
        let tiff: *mut AnyObject = msg_send![image, TIFFRepresentation];
        if tiff.is_null() {
            return None;
        }
        let bitmap: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
        if bitmap.is_null() {
            return None;
        }
        let options: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        // 4 是 NSBitmapImageFileTypePNG。
        let data: *mut AnyObject =
            msg_send![bitmap, representationUsingType: 4usize, properties: options];
        if data.is_null() {
            return None;
        }
        let length: usize = msg_send![data, length];
        let bytes: *const std::ffi::c_void = msg_send![data, bytes];
        (length > 0 && !bytes.is_null())
            .then(|| std::slice::from_raw_parts(bytes.cast::<u8>(), length).to_vec())
    }

    /// 向自己的窗口投递真实的 NSEvent 按键，不经过系统，也不会影响其他应用。
    pub(super) fn press(window: &tauri::WebviewWindow, name: &str) -> Result<(), StepError> {
        const SHIFT: usize = 1 << 17;
        const FUNCTION: usize = 1 << 23;
        const ARROW: usize = FUNCTION | 1 << 21;
        const DIGITS: [(u16, &str); 10] = [
            (29, "0"),
            (18, "1"),
            (19, "2"),
            (20, "3"),
            (21, "4"),
            (23, "5"),
            (22, "6"),
            (26, "7"),
            (28, "8"),
            (25, "9"),
        ];
        let (code, text, flags): (u16, &str, usize) = match name {
            "Tab" => (48, "\t", 0),
            "ShiftTab" => (48, "\u{19}", SHIFT),
            "Enter" => (36, "\r", 0),
            "Escape" => (53, "\u{1b}", 0),
            "Space" => (49, " ", 0),
            "Up" => (126, "\u{f700}", ARROW),
            "Down" => (125, "\u{f701}", ARROW),
            "Left" => (123, "\u{f702}", ARROW),
            "Right" => (124, "\u{f703}", ARROW),
            "Home" => (115, "\u{f729}", FUNCTION),
            "End" => (119, "\u{f72b}", FUNCTION),
            digit => {
                let key = digit.parse().ok().and_then(|n: usize| DIGITS.get(n));
                let (code, text) = *key.ok_or(fault("QA_KEY", "没有这个按键。"))?;
                (code, text, 0)
            }
        };
        if !window.is_focused().unwrap_or(false) {
            window
                .set_focus()
                .map_err(logged("QA_KEY", "无法激活窗口。"))?;
        }
        let (done, ready) = mpsc::channel();
        window
            .with_webview(move |webview| {
                let view = webview.inner().cast::<AnyObject>();
                let host = webview.ns_window().cast::<AnyObject>();
                let text = NSString::from_str(text);
                // SAFETY: 主线程；两个指针来自仍打开的主窗口。
                unsafe {
                    let _: bool = msg_send![host, makeFirstResponder: view];
                    let number: isize = msg_send![host, windowNumber];
                    let process: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
                    // 10 是按下，11 是抬起。
                    for kind in [10usize, 11] {
                        let time: f64 = msg_send![process, systemUptime];
                        let event: *mut AnyObject = msg_send![
                            class!(NSEvent),
                            keyEventWithType: kind,
                            location: NSPoint::ZERO,
                            modifierFlags: flags,
                            timestamp: time,
                            windowNumber: number,
                            context: null_mut::<AnyObject>(),
                            characters: &*text,
                            charactersIgnoringModifiers: &*text,
                            isARepeat: false,
                            keyCode: code
                        ];
                        let _: () = msg_send![host, sendEvent: event];
                    }
                }
                let _ = done.send(());
            })
            .map_err(logged("QA_VIEW", "无法访问页面。"))?;
        reply(ready)
    }

    /// 在页面坐标 (x, y) 处投递一次真实的左键单击，和按键一样只发给自己的窗口。
    pub(super) fn click(window: &tauri::WebviewWindow, x: f64, y: f64) -> Result<(), StepError> {
        if !window.is_focused().unwrap_or(false) {
            window
                .set_focus()
                .map_err(logged("QA_MOUSE", "无法激活窗口。"))?;
        }
        let (done, ready) = mpsc::channel();
        window
            .with_webview(move |webview| {
                let host = webview.ns_window().cast::<AnyObject>();
                // SAFETY: 主线程；指针来自仍打开的主窗口。
                unsafe {
                    let layout: NSRect = msg_send![host, contentLayoutRect];
                    // 窗口坐标从左下角算起，页面从标题栏下面开始。
                    let point = NSPoint::new(x, layout.origin.y + layout.size.height - y);
                    let number: isize = msg_send![host, windowNumber];
                    let process: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
                    // 1 是按下，2 是抬起。
                    for kind in [1usize, 2] {
                        let time: f64 = msg_send![process, systemUptime];
                        let event: *mut AnyObject = msg_send![
                            class!(NSEvent),
                            mouseEventWithType: kind,
                            location: point,
                            modifierFlags: 0usize,
                            timestamp: time,
                            windowNumber: number,
                            context: null_mut::<AnyObject>(),
                            eventNumber: 0isize,
                            clickCount: 1isize,
                            pressure: 1f32
                        ];
                        let _: () = msg_send![host, sendEvent: event];
                    }
                }
                let _ = done.send(());
            })
            .map_err(logged("QA_VIEW", "无法访问页面。"))?;
        reply(ready)
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};

    /// 进程内调用 WebView2 的 DevTools 协议，不开调试端口。
    fn devtools(
        window: &tauri::WebviewWindow,
        method: &str,
        params: Value,
    ) -> Result<Value, StepError> {
        let (done, ready) = mpsc::channel();
        let (method, params) = (method.to_owned(), params.to_string());
        window
            .with_webview(move |view| cdp::dispatch(view.controller(), method, params, done))
            .map_err(logged("QA_VIEW", "无法访问页面。"))?;
        let output = reply(ready)?.map_err(logged("QA_VIEW", "页面拒绝了这次操作。"))?;
        serde_json::from_str(&output).map_err(logged("QA_VIEW", "页面返回了无法识别的内容。"))
    }

    pub(super) fn capture(window: &tauri::WebviewWindow, path: &Path) -> Result<(), StepError> {
        let output = devtools(
            window,
            "Page.captureScreenshot",
            json!({ "format": "png", "fromSurface": true }),
        )?;
        let image = output["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .ok_or(fault("QA_SHOT", "没有得到截图。"))?;
        save(path, image)
    }

    pub(super) fn press(window: &tauri::WebviewWindow, name: &str) -> Result<(), StepError> {
        let digit = format!("Digit{name}");
        let (key, code, number, shift, text) = match name {
            "Tab" => ("Tab", "Tab", 9, 0, ""),
            "ShiftTab" => ("Tab", "Tab", 9, 8, ""),
            "Enter" => ("Enter", "Enter", 13, 0, "\r"),
            "Escape" => ("Escape", "Escape", 27, 0, ""),
            "Space" => (" ", "Space", 32, 0, " "),
            "End" => ("End", "End", 35, 0, ""),
            "Home" => ("Home", "Home", 36, 0, ""),
            "Left" => ("ArrowLeft", "ArrowLeft", 37, 0, ""),
            "Up" => ("ArrowUp", "ArrowUp", 38, 0, ""),
            "Right" => ("ArrowRight", "ArrowRight", 39, 0, ""),
            "Down" => ("ArrowDown", "ArrowDown", 40, 0, ""),
            _ => match name.as_bytes() {
                [key @ b'0'..=b'9'] => (name, digit.as_str(), i32::from(*key), 0, name),
                _ => return Err(fault("QA_KEY", "没有这个按键。")),
            },
        };
        if !window.is_focused().unwrap_or(false) {
            window
                .set_focus()
                .map_err(logged("QA_KEY", "无法激活窗口。"))?;
        }
        // 按下和字符一次发完。分两次发时，页面会在中间移动焦点，字符就落到别的控件上：
        // 选完下拉项焦点回到触发按钮，迟到的回车又把它点开。
        let down = if text.is_empty() {
            "rawKeyDown"
        } else {
            "keyDown"
        };
        for kind in [down, "keyUp"] {
            let mut event = json!({
                "type": kind,
                "key": key,
                "code": code,
                "windowsVirtualKeyCode": number,
                "nativeVirtualKeyCode": number,
                "modifiers": shift,
            });
            if kind == "keyDown" {
                event["text"] = text.into();
                event["unmodifiedText"] = text.into();
            }
            devtools(window, "Input.dispatchKeyEvent", event)?;
        }
        Ok(())
    }

    /// 在页面坐标 (x, y) 处投递一次真实的左键单击，和按键一样只发给自己的页面。
    pub(super) fn click(window: &tauri::WebviewWindow, x: f64, y: f64) -> Result<(), StepError> {
        if !window.is_focused().unwrap_or(false) {
            window
                .set_focus()
                .map_err(logged("QA_MOUSE", "无法激活窗口。"))?;
        }
        for (kind, button, buttons, count) in [
            ("mouseMoved", "none", 0, 0),
            ("mousePressed", "left", 1, 1),
            ("mouseReleased", "left", 0, 1),
        ] {
            let event = json!({
                "type": kind,
                "x": x,
                "y": y,
                "button": button,
                "buttons": buttons,
                "clickCount": count,
            });
            devtools(window, "Input.dispatchMouseEvent", event)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_shot_name_keeps_every_image() {
        let dir = tempfile::tempdir().unwrap();
        for expected in ["shot-board.png", "shot-board-2.png", "shot-board-3.png"] {
            let path = unused(dir.path(), "shot-board");
            assert_eq!(path, dir.path().join(expected));
            fs::write(path, "png").unwrap();
        }
    }
}
