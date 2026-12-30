//! 流程的读取模型：按任务链列出事件、任务，以及待汇总项的阻塞原因。

use rusqlite::{params, Connection};
use serde::Serialize;

use super::rules::{self, Join, RuleSet, BOOK};
use super::{BusinessObject, Chain, Outcome, Result, Scope, CHAIN_COLUMNS, CHAIN_MATCH};
use crate::json_error;
use crate::tasks::{self, ExceptionKind, Hold, Stage};

const PAGE_SIZE: u32 = 30;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowPage {
    pub entries: Vec<Flow>,
    pub total: i64,
    /// 全部未完成事件数，不限于当前页。
    pub pending_events: i64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub scope: Scope,
    pub object: BusinessObject,
    pub rule_version: i64,
    /// 任一事件的内容带 `synthetic: true`。
    pub synthetic: bool,
    pub events: Vec<FlowEvent>,
    pub tasks: Vec<FlowTask>,
    /// 还没有生成的汇总任务。
    pub joins: Vec<FlowJoin>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowEvent {
    pub id: String,
    pub source: String,
    pub source_key: String,
    pub event_type: String,
    pub occurred_at: String,
    pub received_at: String,
    pub status: String,
    pub cause_task_id: Option<String>,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowTask {
    pub id: String,
    pub step: String,
    pub label: String,
    pub event_id: String,
    pub status: Stage,
    pub hold: Option<Hold>,
    pub exception: Option<ExceptionKind>,
    pub hold_note: Option<String>,
    pub assignee: Option<String>,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct FlowJoin {
    pub step: &'static str,
    pub label: &'static str,
    /// 为空表示上游已全部完成，等待继续处理完成事件。
    pub blockers: Vec<Blocker>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    pub step: &'static str,
    pub label: &'static str,
    pub state: BlockState,
    pub task_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockState {
    Missing,
    Waiting,
    Paused,
    Cancelled,
    Failed,
}

/// 有未处理完事件的流程排在最前，其余按最近的事件倒序。由调用方放在一个读取事务里。
pub fn flows(conn: &Connection, page: u32) -> Result<FlowPage> {
    if page == 0 {
        return Err("页码应从 1 开始。".to_string().into());
    }
    let (total, pending_events) = conn.query_row(
        &format!(
            "SELECT count(*), coalesce(sum(pending), 0) FROM
             (SELECT sum(status = 'pending') AS pending FROM ops_events WHERE deleted = 0
              GROUP BY {CHAIN_COLUMNS})"
        ),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let chains: Vec<Chain> = conn
        .prepare(&format!(
            "SELECT {CHAIN_COLUMNS} FROM ops_events WHERE deleted = 0 GROUP BY {CHAIN_COLUMNS}
             ORDER BY max(status = 'pending') DESC, max(id) DESC LIMIT ?1 OFFSET ?2"
        ))?
        .query_map(
            params![PAGE_SIZE, i64::from(page - 1) * i64::from(PAGE_SIZE)],
            Chain::from_row,
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(FlowPage {
        entries: chains
            .into_iter()
            .map(|chain| flow(conn, chain))
            .collect::<Result<_>>()?,
        total,
        pending_events,
        page,
        page_size: PAGE_SIZE,
    })
}

fn flow(conn: &Connection, chain: Chain) -> Result<Flow> {
    let mut stmt = conn.prepare(&format!(
        "SELECT uid, source_kind, source_key, event_type, occurred_at, received_at, status,
                cause_task_id, outcome, json_extract(payload, '$.synthetic') IS 1
         FROM ops_events WHERE {CHAIN_MATCH} AND deleted = 0 ORDER BY id"
    ))?;
    let rows = stmt.query_map(&*chain.params(&[]), |r| {
        Ok((
            FlowEvent {
                id: r.get(0)?,
                source: r.get(1)?,
                source_key: r.get(2)?,
                event_type: r.get(3)?,
                occurred_at: r.get(4)?,
                received_at: r.get(5)?,
                status: r.get(6)?,
                cause_task_id: r.get(7)?,
                outcome: Outcome::default(),
            },
            r.get::<_, Option<String>>(8)?,
            r.get::<_, bool>(9)?,
        ))
    })?;
    let mut events = Vec::new();
    let mut synthetic = false;
    for row in rows {
        let (mut event, outcome, sample) = row?;
        if let Some(outcome) = outcome {
            event.outcome = serde_json::from_str(&outcome).map_err(json_error)?;
        }
        synthetic |= sample;
        events.push(event);
    }
    drop(stmt);

    let rules = rules::find(BOOK, chain.rule_version);
    let tasks = chain_tasks(conn, &chain, rules)?;
    let has = |code: &str| tasks.iter().any(|task| task.step == code);
    let joins = rules
        .map_or(&[][..], |rules| rules.joins)
        .iter()
        .filter(|join| join.needs.iter().any(|need| has(need.code)) && !has(join.step.code))
        .map(|join| FlowJoin {
            step: join.step.code,
            label: join.step.label,
            blockers: blockers(join, &tasks),
        })
        .collect();
    Ok(Flow {
        scope: chain.scope,
        object: chain.object,
        rule_version: chain.rule_version,
        synthetic,
        events,
        tasks,
        joins,
    })
}

/// 任务链上已生成的任务，按生成顺序。规则版本不在本应用时用步骤编码代替名称。
pub(super) fn chain_tasks(
    conn: &Connection,
    chain: &Chain,
    rules: Option<&RuleSet>,
) -> Result<Vec<FlowTask>> {
    let origins: Vec<(String, String, String)> = conn
        .prepare(&format!(
            "SELECT task_id, event_id, step FROM ops_task_origins
             WHERE {CHAIN_MATCH} AND deleted = 0 ORDER BY id"
        ))?
        .query_map(&*chain.params(&[]), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    origins
        .into_iter()
        .map(|(id, event_id, step)| {
            let task = tasks::get(conn, &id)?;
            Ok(FlowTask {
                label: rules
                    .and_then(|rules| rules.label(&step))
                    .unwrap_or(&step)
                    .to_owned(),
                id,
                step,
                event_id,
                status: task.status,
                hold: task.hold,
                exception: task.exception,
                hold_note: task.hold_note,
                assignee: task.assignee,
                version: task.version,
                updated_by: task.updated_by,
                updated_at: task.updated_at,
            })
        })
        .collect()
}

/// 汇总还缺什么。派发和界面共用这一份判断，返回空才生成汇总任务。
pub(super) fn blockers(join: &Join, tasks: &[FlowTask]) -> Vec<Blocker> {
    join.needs
        .iter()
        .filter_map(|need| {
            let label = need.label;
            let task = tasks.iter().find(|task| task.step == need.code);
            let (state, reason) = match task {
                None => (BlockState::Missing, format!("缺少{label}任务")),
                Some(task) => match task.hold {
                    None if task.status == Stage::Done => return None,
                    None => (BlockState::Waiting, format!("{label}尚未完成")),
                    Some(Hold::Paused) => (BlockState::Paused, format!("{label}已暂停")),
                    Some(Hold::Cancelled) => (BlockState::Cancelled, format!("{label}已取消")),
                    Some(Hold::Exception) => {
                        let details: Vec<&str> = task
                            .exception
                            .map(ExceptionKind::label)
                            .into_iter()
                            .chain(task.hold_note.as_deref())
                            .collect();
                        (
                            BlockState::Failed,
                            format!("{label}失败：{}", details.join("，")),
                        )
                    }
                },
            };
            Some(Blocker {
                step: need.code,
                label,
                state,
                task_id: task.map(|task| task.id.clone()),
                reason,
            })
        })
        .collect()
}
