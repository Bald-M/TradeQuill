//! 界面和后端各写一份的名称要逐个对上。界面源码编译进测试，任何一边改名或漏掉都会失败。

use super::*;
use crate::ai::agent::{host::task_tools, AGENT_DISABLED};
use std::collections::{BTreeMap, BTreeSet};

const JOBS: &str = include_str!("../../../../../../src/lib/agent-jobs.ts");
const CHAT: &str = include_str!("../../../../../../src/lib/chat.ts");
const COMMANDS: &str = include_str!("../../../../agent_job_commands.rs");

/// `start` 之后、`end` 之前的源码。
#[track_caller]
fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let rest = source.split_once(start);
    let rest = rest.unwrap_or_else(|| panic!("找不到 {start}")).1;
    rest.split_once(end).unwrap().0
}

/// 一段对象或类型最外层的键。
fn keys(block: &str) -> BTreeSet<&str> {
    let name = |text: &&str| {
        let mut bytes = text.bytes();
        !text.is_empty() && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    let lines = block.lines().filter_map(|line| line.strip_prefix("  "));
    let keys = lines.filter_map(|line| Some(line.split_once(':')?.0));
    keys.filter(name).collect()
}

/// 一段源码里写出的错误码。
fn codes(source: &str) -> BTreeSet<&str> {
    let code = |text: &&str| {
        let mut bytes = text.bytes();
        text.len() > 3 && bytes.all(|byte| byte.is_ascii_uppercase() || byte == b'_')
    };
    source.split('"').filter(code).collect()
}

fn camel(name: &str) -> String {
    let mut words = name.split('_');
    let first = words.next().unwrap().to_owned();
    words.fold(first, |name, word| {
        name + &word[..1].to_uppercase() + &word[1..]
    })
}

#[test]
fn the_page_calls_every_command_with_the_arguments_it_takes() {
    let calls = JOBS.split("return invoke").skip(1).map(|call| {
        let arguments = between(call, "{", "}").split(',').map(str::trim);
        let arguments = arguments.filter(|name| !name.is_empty());
        let name = between(call, "(\"", "\"");
        (name, arguments.map(str::to_owned).collect::<Vec<_>>())
    });
    // 应用句柄和共享状态由 Tauri 提供，其余由界面传来，参数名换成驼峰。
    let commands = COMMANDS.split("async fn ").skip(1).map(|command| {
        let parameters = between(command, "(", "\n)").lines().map(str::trim);
        let given = parameters.filter(|line| !line.is_empty() && !line.contains("tauri::"));
        let given = given.map(|line| camel(line.split_once(':').unwrap().0));
        (command.split_once('(').unwrap().0, given.collect())
    });
    let calls: BTreeMap<_, _> = calls.collect();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls, commands.collect());
}

#[test]
fn the_page_reads_every_field_of_a_job() {
    let desk = Desk::new();
    desk.run(Deepseek, desk.input(), |_, _| Say::Done);
    let jobs = desk.jobs();
    let fields = |value: &Value| -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    let declared = |blocks: &[(&str, &str)]| -> BTreeSet<String> {
        let keys = blocks
            .iter()
            .flat_map(|(source, name)| keys(between(source, name, "\n}")));
        keys.map(str::to_owned).collect()
    };
    let job = declared(&[
        (JOBS, "interface AgentJob extends ModelChoice {"),
        (CHAT, "interface ModelChoice {"),
    ]);
    assert_eq!(job, fields(&jobs["latest"][0]));
    let both = declared(&[(JOBS, "interface AgentJobs {")]);
    assert_eq!(both, fields(&jobs));
}

#[test]
fn the_page_names_every_tool_the_agent_can_call() {
    let labels = |source, name: &str| {
        let start = format!("{name}: Record<string, string> = {{");
        keys(between(source, &start, "\n}"))
    };
    let names = |tools: Vec<protocol::ToolSpec>| -> BTreeSet<&str> {
        tools.into_iter().map(|tool| tool.name).collect()
    };
    let chat = labels(CHAT, "toolLabels");
    assert_eq!(chat, names(task_tools()));
    // 领取由平台自己做，识别报价只有一个工具。
    let mut tools = names(host::declarations(true));
    tools.extend(["task_claim", quote::TOOL]);
    let jobs = labels(JOBS, "jobToolLabels");
    assert_eq!(&jobs | &chat, tools);
}

#[test]
fn the_page_explains_every_reason_a_job_can_end_with() {
    // 只在开始或读取时返回，不会写进运行记录。
    let earlier = BTreeSet::from([
        "AGENT_UNAVAILABLE",
        "AI_DISABLED",
        "JOB_RUNNING",
        "KEY_MISSING",
        "MODEL_INVALID",
        "NOTES_TOO_LONG",
        "SOURCE_NOT_ENABLED",
        "TEXT_MISSING",
        "TOO_MANY_TASKS",
    ]);
    // 前一个写在共用的模块里，其余由账本给出。
    let mut ends = BTreeSet::from([
        AGENT_DISABLED,
        "MODEL_BUDGET_EXCEEDED",
        "MODEL_CAP_REQUIRED",
        "MODEL_PRICE_MISSING",
        "MODEL_USAGE_UNAVAILABLE",
    ]);
    for source in [
        include_str!("../../job.rs"),
        include_str!("../host.rs"),
        include_str!("../quote.rs"),
    ] {
        ends.extend(&codes(source) - &earlier);
    }
    // 用户自己停止时只写「已停止」，没有另外的原因。
    let reasons = between(JOBS, "reasons: Record<string, string> = {", "\n}");
    assert_eq!(&keys(reasons) | &BTreeSet::from(["STOPPED"]), ends);
    // 这两种结束不放回任务，界面另有说明。
    let settled = between(JOBS, "settledCodes: readonly (string | null)[] = [", "]");
    let kept = BTreeSet::from(["TASK_FAILED", "LEASE_LOST"]);
    assert_eq!(codes(settled), &ends - &kept);
}
