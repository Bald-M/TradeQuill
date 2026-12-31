//! 可回放的合成样例（#168）：四类事件各一条，编号和时间固定，内容带 `synthetic: true`。
//! 没有接入真实消息源，第一个真实来源上线后移除。

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;

use super::rules::BOOK;
use super::{
    chain_of, complete, completion, dispatch, invalid, record_in, submit, transact, BusinessObject,
    NewEvent, Receipt, Result, Scope, ScopeKind, SourceKind,
};
use crate::tasks::{self, Stage};
use crate::Actor;

const STORES: [&str; 2] = ["sample-store-a", "sample-store-b"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SampleInput {
    pub sample: SourceKind,
    /// 只用于人工操作样例，不填为第一个店铺。
    pub store_id: Option<String>,
    /// 对象版本，1 或 2。
    pub object_version: String,
}

/// 回放一条样例。重复回放得到同一事件，不写入任何内容。
pub fn replay_sample(conn: &mut Connection, actor: &Actor, input: SampleInput) -> Result<Receipt> {
    let version = input.object_version;
    if !["1", "2"].contains(&version.as_str()) {
        return Err(invalid("样例的对象版本只有 1 和 2。"));
    }
    let store = match input.store_id.as_deref() {
        None => STORES[0],
        Some(id) if input.sample == SourceKind::Manual && STORES.contains(&id) => id,
        Some(_) => return Err(invalid("只有人工操作样例可以选择店铺，且须为样例店铺。")),
    };
    let batch =
        |source, source_key: &str, event_type: &str, id: &str, occurred_at: &str| NewEvent {
            scope: Scope {
                kind: ScopeKind::LaunchPool,
                id: "sample-pool".into(),
            },
            source,
            source_key: source_key.into(),
            event_type: event_type.into(),
            object: BusinessObject {
                kind: "supplierBatch".into(),
                id: id.into(),
                version: version.clone(),
            },
            payload: json!({ "synthetic": true }),
            occurred_at: occurred_at.into(),
        };
    let finalized = |source_key: &str, id: &str| NewEvent {
        scope: Scope {
            kind: ScopeKind::Store,
            id: store.into(),
        },
        source: SourceKind::Manual,
        source_key: source_key.into(),
        event_type: "product.finalized".into(),
        object: BusinessObject {
            kind: "product".into(),
            id: id.into(),
            version: version.clone(),
        },
        payload: json!({ "synthetic": true }),
        occurred_at: "2027-01-04T03:00:00Z".into(),
    };
    match input.sample {
        SourceKind::Schedule => {
            let event = batch(
                SourceKind::Schedule,
                "2027-01-04",
                "supplier.checkDue",
                "SAMPLE-BATCH-1",
                "2027-01-04T01:00:00Z",
            );
            submit(conn, actor, event)
        }
        SourceKind::ExternalMessage => {
            let event = batch(
                SourceKind::ExternalMessage,
                "sample-message-1",
                "supplier.batchReceived",
                "SAMPLE-BATCH-2",
                "2027-01-04T02:00:00Z",
            );
            submit(conn, actor, event)
        }
        SourceKind::Manual => submit(
            conn,
            actor,
            finalized("sample-finalize-1", "SAMPLE-STYLE-1"),
        ),
        SourceKind::UpstreamCompleted => {
            let event = finalized("sample-finalize-2", "SAMPLE-STYLE-2");
            let receipt = submit(conn, actor, event)?;
            complete_upstream(conn, actor, receipt)
        }
    }
}

/// 完成定款生成的图片和文案任务；已完成的改为重投它的完成事件。结果合并成一份回执。
fn complete_upstream(conn: &mut Connection, actor: &Actor, mut total: Receipt) -> Result<Receipt> {
    let upstream = [total.created.clone(), total.existing.clone()].concat();
    for id in upstream {
        let task = tasks::get(conn, &id)?;
        let receipt = if task.status == Stage::Done {
            let (event_id, duplicate) = transact(conn, |tx| {
                record_in(tx, actor, &completion(chain_of(tx, &id)?, &task))
            })?;
            dispatch(conn, event_id, duplicate, BOOK)
        } else {
            complete(conn, actor, &id, task.version)?
        };
        total.event_id = receipt.event_id;
        total.duplicate &= receipt.duplicate;
        total.pending |= receipt.pending;
        total.created.extend(receipt.created);
        total.existing.extend(receipt.existing);
    }
    Ok(total)
}
