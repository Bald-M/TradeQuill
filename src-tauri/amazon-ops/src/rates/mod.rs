//! 物流费率库。原件和草稿先落库，只有负责人确认事务会发布成本参数。
mod impact;
mod integrity;
mod legacy;
mod model;
mod page;
pub use impact::*;
pub use integrity::check_integrity;
pub use legacy::{retire_legacy, LegacyAction, LegacyRate};
pub use model::*;
pub use page::{rate_page, PageQuery, RatePage};

use amazon_core::{
    validate_save, ParamRecord, ParamSnapshot, ParamSource, ParamStatus, ParamValue,
};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{audit, new_id, now, params, Actor};

#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        storage_error()
    }
}

type Result<T> = std::result::Result<T, Error>;

fn invalid(message: impl Into<String>) -> Error {
    Error::new("rate_invalid", message)
}
fn stale() -> Error {
    Error::new("rate_changed", "报价已变更或已处理，请刷新后再核对。")
}
fn storage_error() -> Error {
    Error::new("rate_storage", "物流费率读取或写入失败，请重试。")
}
fn denied() -> Error {
    Error::new("owner_required", "只有本库绑定的负责人可以确认报价或费率。")
}

fn transact<T>(conn: &mut Connection, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = f(&tx)?;
    tx.commit()?;
    Ok(value)
}

fn created(tx: &Transaction<'_>, actor: &Actor, table: &str, id: &str) -> Result<()> {
    audit::created(tx, actor, table, id, 1).map_err(|_| storage_error())
}

fn records(conn: &Connection) -> Result<Vec<ParamRecord>> {
    params::records(conn).map_err(|_| storage_error())
}

/// #71 接入前只信任系统凭据库，调用方无法经 IPC 传入身份或角色。
pub trait OwnerStore {
    fn register(&self, id: &str) -> std::result::Result<String, String>;
    fn identity(&self, id: &str) -> std::result::Result<Option<String>, String>;
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Unbound,
    Owner,
    Member,
    Unavailable,
}

pub(crate) fn access(conn: &Connection, store: &impl OwnerStore) -> Result<Access> {
    let owner: Option<(String, String)> = conn
        .query_row(
            "SELECT uid,identity_ref FROM ops_rate_owner WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, identity)) = owner else {
        return Ok(Access::Unbound);
    };
    Ok(match store.identity(&id) {
        Ok(Some(actual)) if identity == actual => Access::Owner,
        Ok(_) => Access::Member,
        Err(_) => Access::Unavailable,
    })
}

pub fn bind(conn: &mut Connection, actor: &Actor, store: &impl OwnerStore) -> Result<()> {
    transact(conn, |tx| {
        if !matches!(actor, Actor::Human(_)) || access(tx, store)? != Access::Unbound {
            return Err(denied());
        }
        let id = new_id();
        let identity = store.register(&id).map_err(|_| {
            Error::new(
                "keyring_unavailable",
                "无法写入系统钥匙串，请检查权限后重试。",
            )
        })?;
        tx.execute(
            "INSERT INTO ops_rate_owner(uid,identity_ref,updated_by,updated_at)
             VALUES (?1,?2,?3,?4)",
            params![id, identity, actor.to_string(), now()],
        )?;
        created(tx, actor, "ops_rate_owner", &id)
    })
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn original_bytes(conn: &Connection, id: &str) -> Result<Source> {
    if id.len() != 36 {
        return Err(invalid("原件编号无效。"));
    }
    let (source,hash)=conn.query_row(
        "SELECT name,tool,content,sha256 FROM ops_rate_sources WHERE uid=?1 AND deleted=0 AND length(content)<=5242880",
        [id],|r|Ok((Source{name:r.get(0)?,tool:r.get(1)?,content:r.get(2)?,mapping:None},r.get::<_,String>(3)?))
    ).optional()?.ok_or_else(||Error::new("source_missing","报价原件不存在，请核对备份。"))?;
    source.validate()?;
    if checksum(&source.content) != hash {
        return Err(Error::new(
            "source_mismatch",
            "原件完整性校验失败，不能使用，请核对备份。",
        ));
    }
    Ok(source)
}

/// 按整批校验、整批写入，Excel 里有一行不合法时不留下孤立原件或部分报价。
pub fn submit(
    conn: &mut Connection,
    actor: &Actor,
    source: Source,
    drafts: Vec<Draft>,
) -> Result<Vec<Revision>> {
    transact(conn, |tx| submit_in(tx, actor, source, drafts))
}

pub(crate) fn submit_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    source: Source,
    drafts: Vec<Draft>,
) -> Result<Vec<Revision>> {
    source.validate()?;
    if drafts.is_empty() || drafts.len() > 200 {
        return Err(invalid("每次请提交 1–200 条报价或费率。"));
    }
    let hash = checksum(&source.content);
    let mapping = source
        .mapping
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let source_id = new_id();
    let at = now();
    tx.execute(
        "INSERT INTO ops_rate_sources(uid,name,tool,content,sha256,mapping,updated_by,updated_at)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            source_id,
            source.name,
            source.tool,
            source.content,
            hash,
            mapping,
            actor.to_string(),
            at
        ],
    )?;
    created(tx, actor, "ops_rate_sources", &source_id)?;
    let history = params::policy_records(tx).map_err(|_| storage_error())?;
    let mut snapshots = std::collections::BTreeMap::new();
    let mut saved = Vec::new();
    for (i, mut draft) in drafts.into_iter().enumerate() {
        let from = date(&draft.effective_from)?;
        let snapshot = snapshots
            .entry(from)
            .or_insert_with(|| ParamSnapshot::resolve(&history, from));
        let valid = draft
            .validate(snapshot)
            .map_err(|e| invalid(format!("第 {} 条：{}", i + 1, e.message)))?;
        let id = new_id();
        tx.execute(
            "INSERT INTO ops_rate_entries(uid,source_uid,rate_table,rate_key,effective_from,
             effective_to,detail,updated_by,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                id,
                source_id,
                valid.values[0].0.table,
                valid.key,
                valid.from.to_string(),
                valid.to.to_string(),
                serde_json::to_string(&draft.detail)?,
                actor.to_string(),
                at
            ],
        )?;
        created(tx, actor, "ops_rate_entries", &id)?;
        saved.push(Revision { id, version: 1 });
    }
    Ok(saved)
}

const SELECT_ENTRIES: &str = "SELECT e.uid,e.version,e.rate_key,e.status,e.effective_from,e.effective_to,e.detail,e.param_refs,
    e.updated_by,e.updated_at,s.uid,s.name,s.tool,s.sha256,s.updated_by,s.updated_at,e.rate_table
    FROM ops_rate_entries e LEFT JOIN ops_rate_sources s ON s.uid=e.source_uid AND s.deleted=0
    WHERE e.deleted=0";

fn read_entry(row: &rusqlite::Row<'_>) -> Result<Entry> {
    let status: String = row.get(3)?;
    let confirmed = status == "confirmed";
    // 交接或恢复的库可能含有不完整的嵌套 JSON。禁止把缺档位的记录交给详情页。
    let detail: Detail = serde_json::from_str(&row.get::<_, String>(6)?)?;
    let (table, value) = match &detail {
        Detail::Freight { quote, .. } => ("freight_quote", quote),
        Detail::Fulfillment { bands, .. } => ("fba_fulfillment_fee", bands),
        Detail::Storage { schedule, .. } => ("storage_monthly", schedule),
    };
    if row.get::<_, String>(16)? != table {
        return Err(stale());
    }
    amazon_core::cost::validate_rate(table, value)
        .map_err(|_| invalid("物流费率内容不完整，请核对数据来源或从备份恢复。"))?;
    Ok(Entry {
        id: row.get(0)?,
        version: row.get(1)?,
        key: row.get(2)?,
        status,
        draft: Draft {
            effective_from: row.get(4)?,
            effective_to: row.get(5)?,
            detail,
        },
        params: serde_json::from_str(&row.get::<_, String>(7)?)?,
        confirmed_by: if confirmed { Some(row.get(8)?) } else { None },
        confirmed_at: if confirmed { Some(row.get(9)?) } else { None },
        source: SourceInfo {
            id: row.get(10)?,
            name: row.get(11)?,
            tool: row.get(12)?,
            sha256: row.get(13)?,
            entered_by: row.get(14)?,
            entered_at: row.get(15)?,
        },
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub today: String,
    pub policy: Policy,
    pub access: Access,
    pub entries: Vec<Entry>,
    pub total: usize,
    pub pending_count: usize,
    pub expiring_count: usize,
    pub mappings: Vec<Mapping>,
    pub legacy: Vec<LegacyRate>,
}

pub fn library(conn: &Connection, store: &impl OwnerStore, today: NaiveDate) -> Result<Library> {
    let history = params::policy_records(conn).map_err(|_| storage_error())?;
    let policy = model::policy(&ParamSnapshot::resolve(&history, today))?;
    let legacy = params::legacy_rates(conn)
        .map_err(|_| storage_error())?
        .into_iter()
        .map(|p| LegacyRate {
            window_status: (p.status == ParamStatus::Active).then(|| {
                page::window_status(p.effective_from, p.effective_to, today, policy.remind_days).0
            }),
            param: p.into(),
        })
        .collect();
    let catalog = page::catalog(conn, today, &policy, None)?;
    let mut stmt=conn.prepare("SELECT mapping FROM ops_rate_sources WHERE id IN (
      SELECT max(id) FROM ops_rate_sources WHERE mapping IS NOT NULL GROUP BY json_extract(mapping, '$.forwarder')) ORDER BY id DESC")?;
    let mappings = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|r| Ok(serde_json::from_str(&r?)?))
        .collect::<Result<_>>()?;
    Ok(Library {
        today: today.to_string(),
        policy,
        access: access(conn, store)?,
        entries: catalog.page.entries,
        total: catalog.page.total,
        pending_count: catalog.pending,
        expiring_count: catalog.expiring,
        mappings,
        legacy,
    })
}

fn pending(tx: &Transaction<'_>, r: &Revision) -> Result<Entry> {
    if r.id.len() != 36 || r.version == 0 {
        return Err(stale());
    }
    let mut stmt = tx.prepare(&format!(
        "{SELECT_ENTRIES} AND e.uid=?1 AND e.version=?2 AND e.status='pending'"
    ))?;
    let mut rows = stmt.query(params![r.id, r.version])?;
    read_entry(rows.next()?.ok_or_else(stale)?)
}

fn update(
    tx: &Transaction<'_>,
    actor: &Actor,
    entry: &Entry,
    status: &str,
    draft: &Draft,
    validated: &model::Validated,
    refs: &[Revision],
) -> Result<Revision> {
    let changed = tx.execute(
        "UPDATE ops_rate_entries SET status=?1,version=version+1,rate_key=?2,
         effective_from=?3,effective_to=?4,detail=?5,param_refs=?6,updated_by=?7,updated_at=?8
         WHERE uid=?9 AND version=?10 AND status='pending' AND rate_table=?11",
        params![
            status,
            validated.key,
            validated.from.to_string(),
            validated.to.to_string(),
            serde_json::to_string(&draft.detail)?,
            serde_json::to_string(refs)?,
            actor.to_string(),
            now(),
            entry.id,
            entry.version,
            validated.values[0].0.table
        ],
    )?;
    if changed != 1 {
        return Err(stale());
    }
    let version = entry.version.checked_add(1).ok_or_else(stale)?;
    let before = serde_json::json!({"status":"pending","draft":entry.draft});
    let after = serde_json::json!({"status":status,"draft":draft,"params":refs});
    audit::updated(
        tx,
        actor,
        ("ops_rate_entries", &entry.id, version.into()),
        &before,
        &after,
    )
    .map_err(|_| storage_error())?;
    Ok(Revision {
        id: entry.id.clone(),
        version,
    })
}

pub fn revise(
    conn: &mut Connection,
    actor: &Actor,
    r: &Revision,
    mut draft: Draft,
) -> Result<Revision> {
    actor.require_human("核对报价").map_err(|_| denied())?;
    transact(conn, |tx| {
        let entry = pending(tx, r)?;
        let valid = draft.validate(&ParamSnapshot::resolve(
            &records(tx)?,
            date(&draft.effective_from)?,
        ))?;
        update(tx, actor, &entry, "pending", &draft, &valid, &[])
    })
}

pub fn confirm(
    conn: &mut Connection,
    actor: &Actor,
    store: &impl OwnerStore,
    r: &Revision,
) -> Result<()> {
    transact(conn, |tx| {
        if !matches!(actor, Actor::Human(_)) || access(tx, store)? != Access::Owner {
            return Err(denied());
        }
        let entry = pending(tx, r)?;
        original_bytes(tx, &entry.source.id)?;
        let history = records(tx)?;
        let mut draft = entry.draft.clone();
        let valid = draft.validate(&ParamSnapshot::resolve(
            &history,
            date(&draft.effective_from)?,
        ))?;
        let overlap = || {
            Error::new(
                "rate_overlap",
                "同一渠道或费率已有重叠生效期。请核对起止日，结束日可作为下一期的生效日。",
            )
        };
        // 新旧费率共用参数表。以渠道的两个时段键检查最新版本，旧版未限定结束日也算有效。
        if matches!(draft.detail, Detail::Freight { .. })
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM ops_params p
             WHERE deleted=0 AND table_name='freight_quote' AND status='active'
             AND param_key IN (?1||'/off_peak',?1||'/peak')
             AND version=(SELECT max(version) FROM ops_params WHERE uid=p.uid AND deleted=0)
             AND effective_from<?2 AND (effective_to IS NULL OR effective_to>?3))",
                params![valid.key, valid.to.to_string(), valid.from.to_string()],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(overlap());
        }
        let source = ParamSource {
            document: Some(format!("ops-rate:{}/{}", entry.source.id, entry.id)),
            entered_by: entry.source.entered_by.clone(),
            confirmed_by: Some(actor.to_string()),
            confirmed_at: Some(Utc::now().naive_utc()),
        };
        let mut refs = Vec::new();
        for (key, raw) in &valid.values {
            let record = ParamRecord {
                id: new_id(),
                version: 1,
                key: key.clone(),
                value: ParamValue::Json(raw.clone()),
                effective_from: valid.from,
                effective_to: Some(valid.to),
                status: ParamStatus::Active,
                source: source.clone(),
            };
            validate_save(&history, &record).map_err(|e| match e {
                amazon_core::CoreError::OverlappingInterval { .. } => overlap(),
                _ => invalid("参数版本或日期无效，请刷新后核对。"),
            })?;
            params::insert(tx, actor, &record).map_err(|_| storage_error())?;
            refs.push(Revision {
                id: record.id,
                version: record.version,
            });
        }
        update(tx, actor, &entry, "confirmed", &draft, &valid, &refs)?;
        Ok(())
    })
}
