//! Sprint 4 原生桌面验收：在隔离目录里逐个启动应用，跑 `src/qa/scenarios/*.js`。
//! 只存在于一次性分支。
//!
//! - `TQ_QA_ONLY=s00,s61` 只跑指定场景，不设就跑全部。
//! - `TQ_QA_EVIDENCE` 是截图和日志目录，每个场景一个子目录；缺省放在 target 的 tmp 目录。

#[path = "../src/qa/model.rs"]
mod model;

use std::{
    env,
    fs::{self, File},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// 应用自己的上限是 300 秒，见 qa/mod.rs。
const LIMIT: Duration = Duration::from_secs(240);
const STARTUP: Duration = Duration::from_secs(90);
/// 内容正常的界面截图都比这大；更小说明是空白页。
const SMALLEST_SHOT: u64 = 15_000;

/// 无论怎样离开都结束自己启动的应用。
struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn sprint4_native_desktop() {
    // 同时开多个窗口会互相抢焦点，全机一次只跑一份。
    let turn = File::create(env::temp_dir().join("tradequill-sprint4-qa.lock")).unwrap();
    if turn.try_lock().is_err() {
        println!("QA 等待另一份验收结束…");
        turn.lock().unwrap();
    }

    let evidence = env::var_os("TQ_QA_EVIDENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).join("sprint4-evidence"));
    let mut failures = Vec::new();
    for (name, phases) in selected() {
        let start = Instant::now();
        let result = scenario(&name, phases, &evidence.join(&name));
        let seconds = start.elapsed().as_secs();
        match result {
            Ok(shots) => println!("QA {name} 通过：{shots} 张截图，{seconds} 秒"),
            Err(reason) => {
                println!("QA {name} 失败：{reason}");
                failures.push(format!("{name}：{reason}"));
            }
        }
    }
    println!("QA 证据目录：{}", evidence.display());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 全部场景及其阶段数（脚本第一行的 `// phases: N`），按 `TQ_QA_ONLY` 过滤。
fn selected() -> Vec<(String, u32)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/qa/scenarios");
    let mut all: Vec<(String, u32)> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "js"))
        .map(|path| {
            let script = fs::read_to_string(&path).unwrap();
            let phases = script
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("// phases:"))
                .map_or(1, |count| count.trim().parse().expect("阶段数"));
            (
                path.file_stem().unwrap().to_string_lossy().into_owned(),
                phases,
            )
        })
        .collect();
    all.sort();
    let only = env::var("TQ_QA_ONLY").unwrap_or_default();
    let wanted: Vec<&str> = only
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    for name in &wanted {
        assert!(
            all.iter().any(|(known, _)| known == name),
            "没有场景 {name}，现有：{all:?}"
        );
    }
    all.retain(|(name, _)| wanted.is_empty() || wanted.contains(&name.as_str()));
    all
}

/// 各阶段共用一个数据目录，第二阶段就是重启后的状态。
fn scenario(name: &str, phases: u32, evidence: &Path) -> Result<usize, String> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("isolated"), "synthetic").unwrap();
    let port = free_port();
    fs::write(
        root.join("agent-settings.json"),
        format!("{{\"port\":{port}}}"),
    )
    .unwrap();
    let model = model::start(root).unwrap();

    clear(evidence);
    let mut result = Ok(());
    for phase in 1..=phases {
        result = launch(name, phase, root, port, model)
            .map_err(|reason| format!("第 {phase} 阶段{reason}"));
        if result.is_err() {
            break;
        }
    }
    let shots = collect(root, evidence);
    result?;
    let blank: Vec<&str> = shots
        .iter()
        .filter(|(_, size)| *size < SMALLEST_SHOT)
        .map(|(shot, _)| shot.as_str())
        .collect();
    if shots.is_empty() || !blank.is_empty() {
        return Err(format!("截图缺失或像是空白页：{blank:?}"));
    }
    Ok(shots.len())
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn launch(name: &str, phase: u32, root: &Path, port: u16, model: u16) -> Result<(), String> {
    for file in ["last", "outcome"] {
        let _ = fs::remove_file(root.join(file));
    }
    let output = root.join(format!("phase{phase}-stdout.txt"));
    let errors = root.join(format!("phase{phase}-stderr.txt"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_tradequill"));
    command
        .env("TRADEQUILL_QA", root)
        .env("TRADEQUILL_QA_SCENARIO", name)
        .env("TRADEQUILL_QA_PHASE", phase.to_string())
        .env("TRADEQUILL_QA_PORT", port.to_string())
        .env("TRADEQUILL_QA_MODEL_PORT", model.to_string())
        .env(
            "WEBVIEW2_USER_DATA_FOLDER",
            root.join(format!("webview-{phase}")),
        )
        .stdin(Stdio::null())
        .stdout(File::create(&output).unwrap())
        .stderr(File::create(&errors).unwrap());
    // 出网请求都指向没有服务的端口，只放行回环地址。
    for variable in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        command
            .env(variable, "http://127.0.0.1:9")
            .env(variable.to_lowercase(), "http://127.0.0.1:9");
    }
    for variable in ["NO_PROXY", "no_proxy"] {
        command.env(variable, "127.0.0.1,localhost");
    }

    let mut app = App(command.spawn().unwrap());
    let start = Instant::now();
    let ended = loop {
        if let Some(status) = app.0.try_wait().unwrap() {
            break Ok(status);
        }
        if start.elapsed() > STARTUP && !root.join("last").exists() {
            break Err("页面脚本没有开始，先用 node --check 检查脚本".to_owned());
        }
        if start.elapsed() > LIMIT {
            break Err(format!("超过 {} 秒", LIMIT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    drop(app);

    print!("{}", fs::read_to_string(&output).unwrap_or_default());
    let last = fs::read_to_string(root.join("last")).unwrap_or_default();
    let outcome = fs::read_to_string(root.join("outcome")).unwrap_or_default();
    if ended.is_ok() && outcome == "finish" {
        return Ok(());
    }
    print!("{}", fs::read_to_string(&errors).unwrap_or_default());
    let marks = fs::read_to_string(&output).unwrap_or_default();
    let failed = marks
        .lines()
        .find_map(|line| line.split(' ').find(|word| word.starts_with("failed-")))
        .unwrap_or(&last);
    Err(match ended {
        Ok(_) if !outcome.is_empty() => format!("停在 {failed}"),
        Ok(status) => format!("应用提前退出（{status}），停在 {failed}"),
        Err(reason) => format!("{reason}，停在 {failed}"),
    })
}

fn evidence_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|kind| kind == "png" || kind == "txt")
}

/// 只清理上次运行留下的截图和日志。
fn clear(evidence: &Path) {
    fs::create_dir_all(evidence).unwrap();
    for entry in fs::read_dir(evidence).unwrap() {
        let path = entry.unwrap().path();
        if evidence_file(&path) {
            fs::remove_file(path).unwrap();
        }
    }
}

/// 失败时也复制，返回截图名和大小。
fn collect(root: &Path, evidence: &Path) -> Vec<(String, u64)> {
    let mut shots = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if !evidence_file(&path) {
            continue;
        }
        let file = path.file_name().unwrap();
        let size = fs::copy(&path, evidence.join(file)).unwrap();
        if path.extension().is_some_and(|kind| kind == "png") {
            shots.push((file.to_string_lossy().into_owned(), size));
        }
    }
    shots.sort();
    shots
}
