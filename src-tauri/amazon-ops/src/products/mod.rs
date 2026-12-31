//! 商品档案（#170）。款式下分子款，子款关联厂家款号和店铺 SKU。
//!
//! - 编码映射按生效区间保存，含起始日、不含结束日。更正时关闭旧行并新增一行，旧行一直可按编号读取。
//!   更正到更早的日期时，同一编码更正前的旧行一起缩短，按日期查到的是更正后的归属。
//! - 同一编码重复关联时拒绝写入，不自动归并。候选只给出依据，由人选定后再保存。
//! - 店铺与厂家是团队资料，不读写个人业务表的产品和供应商。

mod codes;
mod input;
mod lookup;
mod view;

pub use crate::rates::Revision;
pub use codes::{bind_code, correct_code, end_code, BindInput, CorrectInput, EndInput};
pub use input::{date, Attribute, Code, OwnerInput, OwnerKind, StyleInput, VariantInput};
pub use lookup::{lookup, resolve_factory_code, resolve_store_sku, Candidate, Lookup, Reason};
pub use view::{
    detail, get_code, page, CodeRow, OwnedCode, Owner, PageQuery, ProductItem, ProductPage, Style,
    StyleDetail, VariantDetail,
};

use input::{checked_attributes, code, id, notes, spec_key, text};
use rusqlite::{params, Connection, Params, Row, Transaction, TransactionBehavior};
use serde::Serialize;

use crate::{audit, new_id, now, Actor};

const MAX_VARIANTS: u32 = 100;
const MAX_OWNERS: u32 = 200;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    /// 出错的输入字段。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// 冲突的映射所在的款式，供界面打开核对。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_id: Option<String>,
}

type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
            style_id: None,
        }
    }

    fn at(self, field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..self
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        storage(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        storage(error)
    }
}

fn storage<E>(_: E) -> Error {
    Error::new("product_storage", "商品档案读取或写入失败，请重试。")
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("product_invalid", message)
}

fn changed() -> Error {
    Error::new("product_changed", "档案已变更，请刷新后重试。")
}

fn not_found(label: &str) -> Error {
    Error::new(
        "product_not_found",
        format!("所选{label}不存在，请刷新后重试。"),
    )
}

/// 可修改的内容，用来判断有没有变化，也原样记入审计。
#[derive(PartialEq, Serialize)]
struct OwnerContent {
    name: String,
}

#[derive(PartialEq, Serialize)]
struct StyleContent {
    code: String,
    name: String,
    notes: String,
}

#[derive(PartialEq, Serialize)]
struct VariantContent {
    code: String,
    attributes: Vec<Attribute>,
}

pub fn save_owner(conn: &mut Connection, actor: &Actor, input: OwnerInput) -> Result<Revision> {
    let (table, label) = (input.kind.table(), input.kind.label());
    // 店铺目前只支持美国站。
    let (max, marketplace, us) = match input.kind {
        OwnerKind::Store => (80, ", marketplace", ", 'US'"),
        OwnerKind::Factory => (160, "", ""),
    };
    let after = OwnerContent {
        name: text(&input.name, "name", &format!("{label}名称"), 1..=max)?,
    };
    transact(conn, actor, |tx| {
        let select = format!("SELECT name FROM {table}");
        let before = current(tx, &select, &input.revision, |r| {
            Ok(OwnerContent { name: r.get(0)? })
        })?;
        if before.as_ref() == Some(&after) {
            return input.revision.ok_or_else(changed);
        }
        let next = next(input.revision);
        let used = format!("SELECT 1 FROM {table} WHERE name = ?1 AND uid <> ?2");
        if exists(tx, &used, [&after.name, &next.id])? {
            return Err(duplicate(format!("{label}名称已存在。")).at("name"));
        }
        let count = format!("SELECT count(*) FROM {table} WHERE deleted = 0");
        if before.is_none() && number(tx, &count, [])? >= MAX_OWNERS {
            return Err(invalid(format!("最多保存 {MAX_OWNERS} 个{label}。")));
        }
        tx.execute(
            &format!(
                "INSERT INTO {table} (uid, version, updated_by, updated_at, name{marketplace})
                 VALUES (?1, ?2, ?3, ?4, ?5{us})
                 ON CONFLICT (uid) DO UPDATE SET version = excluded.version,
                    updated_by = excluded.updated_by, updated_at = excluded.updated_at,
                    name = excluded.name"
            ),
            params![next.id, next.version, actor.to_string(), now(), after.name],
        )?;
        record(tx, actor, table, &next, before.as_ref(), &after)?;
        Ok(next)
    })
}

pub fn save_style(conn: &mut Connection, actor: &Actor, input: StyleInput) -> Result<Revision> {
    let after = StyleContent {
        code: code(&input.code, "code", "款式编号", 1..=40)?,
        name: text(&input.name, "name", "款式名称", 1..=200)?,
        notes: notes(&input.notes)?,
    };
    transact(conn, actor, |tx| {
        let select = "SELECT code, name, notes FROM ops_styles";
        let before = current(tx, select, &input.revision, |r| {
            Ok(StyleContent {
                code: r.get(0)?,
                name: r.get(1)?,
                notes: r.get(2)?,
            })
        })?;
        if before.as_ref() == Some(&after) {
            return input.revision.ok_or_else(changed);
        }
        let next = next(input.revision);
        let used = "SELECT 1 FROM ops_styles WHERE code = ?1 AND uid <> ?2";
        if exists(tx, used, [&after.code, &next.id])? {
            return Err(duplicate("款式编号已被使用，请换一个。").at("code"));
        }
        tx.execute(
            "INSERT INTO ops_styles (uid, version, updated_by, updated_at, code, name, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (uid) DO UPDATE SET version = excluded.version,
                updated_by = excluded.updated_by, updated_at = excluded.updated_at,
                code = excluded.code, name = excluded.name, notes = excluded.notes",
            params![
                next.id,
                next.version,
                actor.to_string(),
                now(),
                after.code,
                after.name,
                after.notes
            ],
        )?;
        record(tx, actor, "ops_styles", &next, before.as_ref(), &after)?;
        Ok(next)
    })
}

pub fn save_variant(conn: &mut Connection, actor: &Actor, input: VariantInput) -> Result<Revision> {
    let style_id = id(input.style_id, "styleId", "款式")?;
    let after = VariantContent {
        code: code(&input.code, "code", "子款编号", 1..=40)?,
        attributes: checked_attributes(&input.attributes)?,
    };
    let spec_key = spec_key(&after.attributes)?;
    transact(conn, actor, |tx| {
        let select = "SELECT code, attributes, style_id FROM ops_variants";
        let before = current(tx, select, &input.revision, |r| {
            if r.get::<_, String>(2)? != style_id {
                return Err(invalid("子款不能改到其他款式，请新建子款。").at("styleId"));
            }
            Ok(VariantContent {
                code: r.get(0)?,
                attributes: serde_json::from_str(&r.get::<_, String>(1)?)?,
            })
        })?;
        if before.as_ref() == Some(&after) {
            return input.revision.ok_or_else(changed);
        }
        let style = "SELECT 1 FROM ops_styles WHERE uid = ?1 AND deleted = 0";
        if !exists(tx, style, [&style_id])? {
            return Err(not_found("款式").at("styleId"));
        }
        let next = next(input.revision);
        let used = "SELECT 1 FROM ops_variants WHERE code = ?1 AND uid <> ?2";
        if exists(tx, used, [&after.code, &next.id])? {
            return Err(duplicate("子款编号已被使用，请换一个。").at("code"));
        }
        let used = "SELECT 1 FROM ops_variants WHERE style_id = ?1 AND spec_key = ?2 AND uid <> ?3";
        if exists(tx, used, [&style_id, &spec_key, &next.id])? {
            return Err(duplicate("该款式已有相同规格的子款。").at("attributes"));
        }
        let count = "SELECT count(*) FROM ops_variants WHERE style_id = ?1 AND deleted = 0";
        if before.is_none() && number(tx, count, [&style_id])? >= MAX_VARIANTS {
            return Err(invalid(format!("每个款式最多 {MAX_VARIANTS} 个子款。")));
        }
        tx.execute(
            "INSERT INTO ops_variants (uid, version, updated_by, updated_at, style_id, code,
                attributes, spec_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (uid) DO UPDATE SET version = excluded.version,
                updated_by = excluded.updated_by, updated_at = excluded.updated_at,
                code = excluded.code, attributes = excluded.attributes,
                spec_key = excluded.spec_key",
            params![
                next.id,
                next.version,
                actor.to_string(),
                now(),
                style_id,
                after.code,
                serde_json::to_string(&after.attributes)?,
                spec_key
            ],
        )?;
        record(tx, actor, "ops_variants", &next, before.as_ref(), &after)?;
        Ok(next)
    })
}

/// 商品档案只由人修改。写入与审计在同一事务内完成。
fn transact<T>(
    conn: &mut Connection,
    actor: &Actor,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    actor
        .require_human("修改商品档案")
        .map_err(|message| Error::new("product_human_required", message))?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = operation(&tx)?;
    tx.commit()?;
    Ok(value)
}

/// 要更新的内容，新建时没有。版本已变或记录不存在时要求刷新。
fn current<T>(
    tx: &Transaction<'_>,
    select: &str,
    revision: &Option<Revision>,
    read: impl FnOnce(&Row<'_>) -> Result<T>,
) -> Result<Option<T>> {
    let Some(Revision { id, version }) = revision else {
        return Ok(None);
    };
    let mut stmt = tx.prepare(&format!(
        "{select} WHERE uid = ?1 AND version = ?2 AND deleted = 0"
    ))?;
    let mut rows = stmt.query(params![id, version])?;
    read(rows.next()?.ok_or_else(changed)?).map(Some)
}

/// 本次写入后的编号和版本。
fn next(revision: Option<Revision>) -> Revision {
    match revision {
        Some(Revision { id, version }) => Revision {
            id,
            version: version + 1,
        },
        None => Revision {
            id: new_id(),
            version: 1,
        },
    }
}

fn record<T: Serialize>(
    tx: &Transaction<'_>,
    actor: &Actor,
    table: &str,
    row: &Revision,
    before: Option<&T>,
    after: &T,
) -> Result<()> {
    let version = i64::from(row.version);
    match before {
        Some(before) => audit::updated(tx, actor, (table, &row.id, version), before, after),
        None => audit::created(tx, actor, table, &row.id, version),
    }
    .map_err(storage)
}

fn exists(conn: &Connection, sql: &str, params: impl Params) -> Result<bool> {
    Ok(conn.prepare(sql)?.exists(params)?)
}

fn number(conn: &Connection, sql: &str, params: impl Params) -> Result<u32> {
    Ok(conn.query_row(sql, params, |r| r.get(0))?)
}

fn duplicate(message: impl Into<String>) -> Error {
    Error::new("product_duplicate", message)
}
