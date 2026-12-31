//! Sprint 4 原生桌面验收：在隔离目录里逐个启动应用，跑 `src/qa/scenarios/*.js`。
//! 只存在于一次性分支。
//!
//! - `TQ_QA_ONLY=s00,s61` 只跑指定场景，不设就跑全部。
//! - `TQ_QA_EVIDENCE` 是截图和日志目录，每个场景一个子目录；缺省放在 target 的 tmp 目录。

#[path = "../src/qa/model.rs"]
mod model;

use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// 应用自己的上限是 300 秒，见 qa/mod.rs。
const LIMIT: Duration = Duration::from_secs(240);
const STARTUP: Duration = Duration::from_secs(90);
/// 内容正常的界面截图都比这大（最小的约 36 KB）；全白的大窗口约 20 KB。
const SMALLEST_SHOT: u64 = 30_000;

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
    for plan in selected() {
        let name = &plan.name;
        let start = Instant::now();
        let result = scenario(&plan, &evidence.join(name));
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

/// 一个场景，设置写在脚本开头的注释里。
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Plan {
    name: String,
    /// `// phases: N`，不写就是 1。
    phases: u32,
    /// `// prepare N: <种子>`，第 N 次启动应用之前先执行，可以写多行。
    prepare: Vec<(u32, String)>,
}

impl Plan {
    fn read(path: &Path) -> Self {
        let mut plan = Self {
            name: path.file_stem().unwrap().to_string_lossy().into_owned(),
            phases: 1,
            prepare: Vec::new(),
        };
        let script = fs::read_to_string(path).unwrap();
        for line in script.lines().take_while(|line| line.starts_with("//")) {
            if let Some(count) = line.strip_prefix("// phases:") {
                plan.phases = count.trim().parse().expect("阶段数");
            } else if let Some(step) = line.strip_prefix("// prepare ") {
                let (phase, seed) = step.split_once(':').expect("准备步骤");
                plan.prepare
                    .push((phase.trim().parse().expect("阶段"), seed.trim().into()));
            }
        }
        assert!(
            plan.phases > 1 || !script.contains("PHASE"),
            "{} 用到了 PHASE，但开头的注释里没有 // phases: N",
            plan.name
        );
        plan
    }
}

/// 全部场景，按 `TQ_QA_ONLY` 过滤。
fn selected() -> Vec<Plan> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/qa/scenarios");
    let mut all: Vec<Plan> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "js"))
        .map(|path| Plan::read(&path))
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
            all.iter().any(|plan| plan.name == *name),
            "没有场景 {name}，现有：{all:?}"
        );
    }
    all.retain(|plan| wanted.is_empty() || wanted.contains(&plan.name.as_str()));
    all
}

/// 各阶段共用一个数据目录，第二阶段就是重启后的状态。
fn scenario(plan: &Plan, evidence: &Path) -> Result<usize, String> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // 用户选定的保存位置，在应用数据目录之外。
    let files = tempfile::tempdir().unwrap();
    fs::write(root.join("isolated"), "synthetic").unwrap();
    let port = free_port();
    fs::write(
        root.join("agent-settings.json"),
        format!("{{\"port\":{port}}}"),
    )
    .unwrap();
    let model = model::start(root).unwrap();

    clear(evidence);
    // 一个阶段失败后仍做后面的，一次运行能看到更多问题。
    let failures: Vec<String> = (1..=plan.phases)
        .filter_map(|phase| {
            plan.prepare
                .iter()
                .filter(|(at, _)| *at == phase)
                .try_for_each(|(_, seed)| prepare(seed, root))
                .and_then(|()| launch(&plan.name, phase, root, files.path(), port, model))
                .err()
                .map(|reason| format!("第 {phase} 阶段{reason}"))
        })
        .collect();
    let shots = collect(root, evidence);
    if !failures.is_empty() {
        return Err(failures.join("；"));
    }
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

/// 用同一个程序执行种子，执行完就退出，不打开窗口。
fn prepare(seed: &str, root: &Path) -> Result<(), String> {
    let output = Command::new(env!("CARGO_BIN_EXE_tradequill"))
        .env("TRADEQUILL_QA", root)
        .env("TRADEQUILL_QA_PREPARE", seed)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&output.stdout));
    if output.status.success() {
        return Ok(());
    }
    print!("{}", String::from_utf8_lossy(&output.stderr));
    Err(format!("启动前的准备 {seed} 没有完成"))
}

fn launch(
    name: &str,
    phase: u32,
    root: &Path,
    files: &Path,
    port: u16,
    model: u16,
) -> Result<(), String> {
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
        .env("TRADEQUILL_QA_FILES", files)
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

    let outcome = || fs::read_to_string(root.join("outcome")).unwrap_or_default();
    let mut app = App(command.spawn().unwrap());
    let start = Instant::now();
    let ended = loop {
        if let Some(status) = app.0.try_wait().unwrap() {
            break Ok(status);
        }
        // 步骤 crash：直接杀掉进程，不经过应用自己的退出流程。
        if outcome() == "crash" {
            app.0.kill().unwrap();
        }
        if start.elapsed() > STARTUP && !root.join("last").exists() {
            break Err("页面脚本没有开始，先用 node --check 检查脚本".to_owned());
        }
        if start.elapsed() > LIMIT {
            break Err(format!("超过 {} 秒", LIMIT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(app);

    print!("{}", fs::read_to_string(&output).unwrap_or_default());
    let last = fs::read_to_string(root.join("last")).unwrap_or_default();
    let outcome = outcome();
    if let (Ok(status), "crash") = (&ended, outcome.as_str()) {
        println!("QA {name} p{phase} 已强制结束（{status}）");
        return Ok(());
    }
    if passed(&ended, &outcome) {
        return Ok(());
    }
    print!("{}", fs::read_to_string(&errors).unwrap_or_default());
    let marks = fs::read_to_string(&output).unwrap_or_default();
    let failed = marks
        .lines()
        .find_map(|line| line.split(' ').find(|word| word.starts_with("failed-")))
        .unwrap_or(&last);
    Err(match ended {
        Ok(status) if outcome == "finish" => format!("场景跑完后应用异常退出（{status}）"),
        Ok(_) if !outcome.is_empty() => format!("停在 {failed}"),
        Ok(status) => format!("应用提前退出（{status}），停在 {failed}"),
        Err(reason) => format!("{reason}，停在 {failed}"),
    })
}

/// 写下 finish 之后，应用还要正常退出才算通过。
fn passed(ended: &Result<ExitStatus, String>, outcome: &str) -> bool {
    matches!(ended, Ok(status) if status.success()) && outcome == "finish"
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

// 下面几条只测这个文件自己的判断，不启动应用。

fn read_plan(script: &str) -> Plan {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.js");
    fs::write(&path, script).unwrap();
    Plan::read(&path)
}

#[test]
fn phases_can_follow_other_leading_comments() {
    let plan = read_plan("// 说明\n// phases: 2\nrun(async () => PHASE);\n");
    assert_eq!(plan.phases, 2);
    assert_eq!(read_plan("// 说明\nrun(async () => {});\n").phases, 1);
}

#[test]
#[should_panic(expected = "用到了 PHASE")]
fn a_script_that_uses_phase_must_declare_phases() {
    read_plan("// 说明\nrun(async () => PHASE);\n");
}

#[test]
fn the_model_service_follows_a_script_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    write("model-behavior", "script");
    write(
        "model-script.json",
        r#"[{ "calls": [{ "name": "cost", "arguments": { "day": "2026-05-01" } }] },
            { "text": ["合计 ", "{{cost /data/rows/0 2}} 美元"], "end": "length-20-30" }]"#,
    );
    let port = model::start(dir.path()).unwrap();
    let ask = |path: &str, history: &str, items: Value| {
        let body = json!({ "model": "qa-model", "stream": true, "tools": [], history: items });
        let body = body.to_string();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let length = body.len();
        write!(
            stream,
            "POST {path} HTTP/1.1\r\ncontent-length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    };
    let result = r#"{"ok":true,"data":{"rows":["1.3571"]}}"#;
    for (path, field, limit, history) in [
        (
            "/chat/completions",
            "messages",
            r#""finish_reason":"length""#,
            json!([
                { "role": "assistant", "tool_calls": [{ "id": "a", "function": { "name": "cost" } }] },
                { "role": "tool", "tool_call_id": "a", "content": result },
            ]),
        ),
        (
            "/responses",
            "input",
            r#""reason":"max_output_tokens""#,
            json!([
                { "type": "function_call", "call_id": "a", "name": "cost" },
                { "type": "function_call_output", "call_id": "a", "output": result },
            ]),
        ),
        (
            "/v1/messages",
            "messages",
            r#""stop_reason":"max_tokens""#,
            json!([
                { "role": "assistant", "content": [{ "type": "tool_use", "id": "a", "name": "cost" }] },
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "a", "content": result },
                ] },
            ]),
        ),
    ] {
        let first = ask(path, field, json!([{ "role": "user", "content": "问题" }]));
        assert!(first.contains(r#""name":"cost""#), "{path}\n{first}");
        assert!(first.contains("2026-05-01"), "{path}\n{first}");
        assert!(!first.contains(limit), "{path}\n{first}");
        let second = ask(path, field, history);
        assert!(second.contains("1.36 美元"), "{path}\n{second}");
        assert!(!second.contains(r#""name":"cost""#), "{path}\n{second}");
        assert!(second.contains(limit), "{path}\n{second}");
        assert!(second.contains("tokens\":30"), "{path}\n{second}");
    }
}

#[test]
fn a_crash_after_finish_does_not_pass() {
    // 让本测试程序正常退出一次、因参数错误退出一次，得到真实的退出状态。
    let exit = |argument| {
        Command::new(env::current_exe().unwrap())
            .arg(argument)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())
    };
    assert!(passed(&exit("--list"), "finish"));
    assert!(!passed(&exit("--no-such-option"), "finish"));
    assert!(!passed(&exit("--list"), "fail"));
    assert!(!passed(&Err("超过 240 秒".into()), "finish"));
}
