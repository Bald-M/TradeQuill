//! s68fup：合入流程任务、商品档案和对话之后的 schema 24，另有一个等待评审的选品任务。
//!
//! 先由 s68up 建好 v0.2.0 的库，再按应用里的顺序执行中间三级升级，数据由业务函数写入，和
//! storage/tests/{schema_23,conversations}.rs 相同，那里的函数只在单元测试里可用。
//! 其余步骤（解除占用、备份清单、更高版本）沿用 s68up。

use super::{
    super::{connect, logged, secrets, snapshot, StepError, DATABASES},
    s68up,
};
use crate::ai::{
    self,
    chat::{self, context, ModelChoice},
    AiRuntime, AiSettings, Provider,
};
use amazon_ops::{products, tasks::ExceptionKind, workflow, Actor};
use rusqlite::{Connection, Transaction};
use serde_json::{from_value, json};
use std::{error::Error, fmt::Debug, path::Path};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// 报告升级里最后建的一张表。先占用它的名字，前面几张建好后才失败。
const BLOCKER: &str = "CREATE TABLE ops_finalizations(blocker TEXT);";
const MODEL: &str = "qa-model";
const QUESTION: &str = "合成对话：这款烘焙垫现在卖多少钱？";
const ANSWER: &str = "按附带的资料，售价是 12.39 美元。";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    let done = s68up::run(step, dir)?;
    if step == "old" {
        // s68up 留下的是 schema 21，解除占用、升到 24 之后重新留副本。
        s68up::run("unblock", dir)?;
        combine(dir).map_err(logged("QA_SEED", "旧库准备失败。"))?;
        snapshot::keep(dir, "old")?;
        connect(dir, DATABASES[0])?.execute_batch(BLOCKER)?;
        snapshot::keep(dir, "blocked")?;
    }
    Ok(done)
}

fn text(error: impl Debug) -> String {
    format!("{error:?}")
}

fn combine(dir: &Path) -> Outcome<()> {
    // 和应用升级时的连接一样，只关外键。connect 还会改 ALTER TABLE 的行为，不能用来跑迁移。
    let mut db = Connection::open(dir.join(DATABASES[0]))?;
    db.pragma_update(None, "foreign_keys", "OFF")?;
    upgrade(&mut db, 22, amazon_ops::migrate_workflow)?;
    flows(&mut db)?;
    upgrade(&mut db, 23, amazon_ops::migrate_products)?;
    archive(&mut db)?;
    upgrade(&mut db, 24, |tx| {
        context::migrate(tx)?;
        amazon_ops::migrate_conversations(tx)
    })?;
    conversation(&mut db, dir)?;
    // 已经启用 AI，对话页才会列出会话。填的是假密钥。
    let settings = AiSettings {
        enabled: true,
        provider: Provider::Deepseek,
        model: MODEL.into(),
    };
    ai::save_settings(dir, settings)?;
    secrets(|items| {
        items.insert(
            "com.tradequill.desktop.ai/deepseek".into(),
            "qa-synthetic-key".into(),
        );
    })?;
    Ok(())
}

fn upgrade(
    db: &mut Connection,
    version: i64,
    migrate: impl Fn(&Transaction<'_>) -> rusqlite::Result<()>,
) -> Outcome<()> {
    let tx = db.transaction()?;
    migrate(&tx)?;
    tx.pragma_update(None, "user_version", version)?;
    Ok(tx.commit()?)
}

/// 两条流程，其中一条有一个失败的任务。
fn flows(db: &mut Connection) -> Outcome<()> {
    let human = Actor::local_human();
    let mut created = Vec::new();
    for sample in ["upstreamCompleted", "manual"] {
        let input = from_value(json!({ "sample": sample, "objectVersion": "1" }))?;
        created = workflow::replay_sample(db, &human, input)
            .map_err(text)?
            .created;
    }
    let task = created.first().ok_or("样例没有生成任务。")?;
    let kind = ExceptionKind::DataMissing;
    workflow::fail(db, &human, task, 1, kind, "缺少白底主图").map_err(text)?;
    Ok(())
}

/// 示例一店的 SKU，挂在款式 SAMPLE-A 的子款 SAMPLE-A-RED 上。
fn archive(db: &mut Connection) -> Outcome<()> {
    let human = Actor::local_human();
    let input = from_value(json!({ "kind": "store", "name": "示例一店" }))?;
    let store = products::save_owner(db, &human, input).map_err(text)?.id;
    let input = from_value(json!({ "code": "SAMPLE-A", "name": "合成样品", "notes": "" }))?;
    let style = products::save_style(db, &human, input).map_err(text)?.id;
    let input = from_value(json!({ "styleId": style, "code": "SAMPLE-A-RED",
        "attributes": [{ "name": "颜色", "value": "红" }] }))?;
    let variant = products::save_variant(db, &human, input).map_err(text)?.id;
    let input = from_value(json!({ "variantId": variant, "effectiveFrom": "2026-03-01",
        "source": "合成样例",
        "code": { "kind": "storeSku", "storeId": store, "sku": "SAMPLE-1", "asin": "B0TEST0001" } }))?;
    products::bind_code(db, &human, input, "2026-12-12".parse()?).map_err(text)?;
    Ok(())
}

/// 附带待评审候选的一问一答，回复有出处和一次工具调用，提问已附到任务。
fn conversation(db: &mut Connection, dir: &Path) -> Outcome<()> {
    let (task, candidate): (String, String) = db.query_row(
        "SELECT c.task_id, c.uid FROM ops_candidates c JOIN ops_tasks t ON t.uid = c.task_id
         WHERE t.status = 'reviewing' AND c.asin = 'B0TEST0001'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let choice = ModelChoice {
        provider: Provider::Deepseek,
        model: MODEL.into(),
    };
    let id = chat::create_session(db, choice.clone())?.id;
    let runtime = AiRuntime::default();
    context::set(&runtime, dir, db, id, Some(&task), Some(&candidate)).map_err(text)?;
    let question = chat::add_user_message(db, id, QUESTION, &choice)?.id;
    let (_, target) = chat::history(db, id, false)?;
    let start = ANSWER.chars().position(|c| c == '1').unwrap_or_default();
    let outcome = chat::Outcome {
        reply: Some(chat::Reply {
            provider: Provider::Deepseek,
            model: MODEL.into(),
            text: ANSWER.into(),
            status: chat::Status::Complete,
            reported_model: None,
            input_tokens: Some(321),
            output_tokens: Some(45),
        }),
        trail: chat::Trail {
            citations: vec![json!({ "start": start, "end": start + 5, "text": "12.39",
                "state": "unverified" })],
            tools: vec![chat::ToolCall {
                tool: "data_query".into(),
                ok: true,
                error_code: None,
                called_at: "2026-12-31T08:00:00.000Z".into(),
            }],
        },
        ..chat::Outcome::default()
    };
    chat::save_outcome(db, target, outcome)?;
    context::attach(db, id, &task, &[question]).map_err(text)?;
    Ok(())
}
