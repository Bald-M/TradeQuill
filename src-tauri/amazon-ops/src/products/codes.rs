//! 关联、更正和停用编码映射。日期都是 YYYY-MM-DD，按文本比较先后。
use chrono::NaiveDate;
use rusqlite::{params, Connection, Transaction};
use serde::Deserialize;
use serde_json::json;

use super::input::{id, past_date, text};
use super::view::{get_code, history, replaced, rows, CodeRow};
use super::{
    changed, exists, invalid, lookup, not_found, storage, transact, Code, Error, OwnerKind, Result,
    Revision,
};
use crate::{audit, new_id, now, Actor};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BindInput {
    pub variant_id: String,
    pub code: Code,
    pub effective_from: String,
    /// 从哪里得知这条对应关系。
    pub source: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CorrectInput {
    /// 要替换的当前有效映射。
    pub revision: Revision,
    pub variant_id: String,
    pub code: Code,
    pub effective_from: String,
    pub source: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndInput {
    pub kind: OwnerKind,
    pub revision: Revision,
    /// 从这一天起不再有效。等于生效日表示作废。
    pub effective_to: String,
    pub reason: String,
}

/// 检查过的映射内容。
struct Entry {
    variant_id: String,
    code: Code,
    from: String,
    source: String,
}

impl Entry {
    fn checked(input: BindInput, today: NaiveDate) -> Result<Self> {
        Ok(Self {
            variant_id: id(input.variant_id, "variantId", "子款")?,
            code: input.code.checked()?,
            from: past_date(&input.effective_from, "effectiveFrom", "生效日期", today)?,
            source: text(&input.source, "source", "来源", 1..=200)?,
        })
    }
}

/// 新增一条映射。编码已关联时拒绝，即使子款相同，也由人更正原映射。
pub fn bind_code(
    conn: &mut Connection,
    actor: &Actor,
    input: BindInput,
    today: NaiveDate,
) -> Result<Revision> {
    let entry = Entry::checked(input, today)?;
    transact(conn, actor, |tx| {
        check(tx, &entry, None)?;
        insert(tx, actor, &entry, None)
    })
}

/// 用新内容替换当前有效的映射。旧行从新的生效日起关闭，编码和子款不改写。
/// 新生效日更早时，同一编码在更正前的旧行也只用到这一天，因此按日期查到的是更正后的归属。
/// 编码以外的子款、店铺或厂家也可以换，但店铺 SKU 与厂家款号不能互换。
pub fn correct_code(
    conn: &mut Connection,
    actor: &Actor,
    input: CorrectInput,
    today: NaiveDate,
) -> Result<Revision> {
    let reason = reason(&input.reason)?;
    let revision = input.revision;
    let input = BindInput {
        variant_id: input.variant_id,
        code: input.code,
        effective_from: input.effective_from,
        source: input.source,
    };
    let entry = Entry::checked(input, today)?;
    transact(conn, actor, |tx| {
        let old = open_row(tx, entry.code.kind(), &revision)?;
        if old.variant_id == entry.variant_id
            && old.code.code == entry.code
            && entry.from >= old.effective_from
        {
            return Err(invalid("内容没有变化。"));
        }
        let earlier = check(tx, &entry, Some(&old))?;
        // 唯一索引只允许一条有效映射，先关闭旧行。新生效日不晚于起始日的作废，不再匹配任何日期。
        for row in std::iter::once(&old).chain(&earlier) {
            let to = entry.from.as_str().max(&row.effective_from);
            close(tx, actor, row, to, &reason)?;
        }
        insert(tx, actor, &entry, Some(&old.id))
    })
}

pub fn end_code(
    conn: &mut Connection,
    actor: &Actor,
    input: EndInput,
    today: NaiveDate,
) -> Result<()> {
    let to = past_date(&input.effective_to, "effectiveTo", "停用日期", today)?;
    let reason = reason(&input.reason)?;
    transact(conn, actor, |tx| {
        let old = open_row(tx, input.kind, &input.revision)?;
        if to < old.effective_from {
            let message = format!("停用日期不能早于生效日期 {}。", old.effective_from);
            return Err(invalid(message).at("effectiveTo"));
        }
        close(tx, actor, &old, &to, &reason)
    })
}

fn reason(value: &str) -> Result<String> {
    text(value, "reason", "原因", 1..=200)
}

/// 按读取时的版本取当前有效的映射。已关闭、版本已变或不存在时要求刷新。
fn open_row(tx: &Transaction<'_>, kind: OwnerKind, revision: &Revision) -> Result<CodeRow> {
    let filter = "c.uid = ?1 AND c.version = ?2 AND c.effective_to IS NULL AND c.deleted = 0";
    let mut found = rows(tx, kind, filter, params![revision.id, revision.version])?;
    found.pop().ok_or_else(changed)
}

/// 检查关联是否存在、编码是否冲突。`old` 是本次要替换的旧行。
/// 返回要一起缩短的行：编码与新映射相同，是 `old` 更正前的旧行，并且生效日之后仍有效。
fn check(tx: &Transaction<'_>, entry: &Entry, old: Option<&CodeRow>) -> Result<Vec<CodeRow>> {
    let variant = "SELECT 1 FROM ops_variants v JOIN ops_styles s ON s.uid = v.style_id
         WHERE v.uid = ?1 AND v.deleted = 0 AND s.deleted = 0";
    if !exists(tx, variant, [&entry.variant_id])? {
        return Err(not_found("子款").at("variantId"));
    }
    let kind = entry.code.kind();
    let (owner_id, owner_field, key_field, message) = match &entry.code {
        Code::StoreSku { store_id, .. } => (
            store_id,
            "storeId",
            "sku",
            "该店铺的 SKU 已关联其他记录，请核对后更正原映射。",
        ),
        Code::Factory { factory_id, .. } => (
            factory_id,
            "factoryId",
            "articleNo",
            "该厂家的款号和规格已关联其他记录，请核对后更正原映射。",
        ),
    };
    let owner = format!(
        "SELECT 1 FROM {} WHERE uid = ?1 AND deleted = 0",
        kind.table()
    );
    if !exists(tx, &owner, [owner_id])? {
        return Err(not_found(kind.label()).at(owner_field));
    }

    // 新映射从生效日起一直有效，之后仍匹配任何日期的行都算重叠。
    let overlaps =
        |row: &CodeRow| old.is_none_or(|old| old.id != row.id) && row.matches_after(&entry.from);
    let mut same = history(tx, &entry.code)?;
    same.retain(overlaps);
    if let Some(row) = same.iter().find(|row| row.effective_to.is_none()) {
        return Err(conflict(row, message).at(key_field));
    }
    let chain = old.map_or(Ok(Vec::new()), |old| replaced(tx, old))?;
    let (earlier, others): (Vec<_>, Vec<_>) = same
        .into_iter()
        .partition(|row| chain.iter().any(|old| old.id == row.id));
    // 挡住生效日的历史，连同原因。
    let mut blocked: Vec<(CodeRow, String)> = others
        .into_iter()
        .map(|row| (row, "日期与历史映射重叠".into()))
        .collect();

    // 同一店铺的 ASIN 或 FNSKU 只能属于一个子款，不检查其他店铺。
    if let Code::StoreSku {
        store_id,
        asin,
        fnsku,
        ..
    } = &entry.code
    {
        let filter = "c.store_id = ?1 AND c.variant_id <> ?2 AND (c.asin = ?3 OR c.fnsku = ?4)
             AND c.deleted = 0";
        let params = params![store_id, entry.variant_id, asin, fnsku];
        for row in rows(tx, kind, filter, params)? {
            let Code::StoreSku {
                sku: used,
                asin: used_asin,
                fnsku: used_fnsku,
                ..
            } = &row.code.code
            else {
                continue;
            };
            if !overlaps(&row) || earlier.iter().any(|old| old.id == row.id) {
                continue;
            }
            let same_asin = asin.is_some() && asin == used_asin;
            let (field, label) = match (same_asin, fnsku.is_some() && fnsku == used_fnsku) {
                (true, true) => ("asin", "ASIN 和 FNSKU"),
                (true, false) => ("asin", "ASIN"),
                (false, _) => ("fnsku", "FNSKU"),
            };
            let place = format!(
                "SKU「{used}」，对应 {} / {}",
                row.style_code, row.variant_code
            );
            if row.effective_to.is_none() {
                let message = format!(
                    "该店铺的 {label} 已登记在 {place}，请核对。两条都要改到新的子款时，\
                     用同一个生效日期先更正那条、清空 {label}，保存这条后再补上。"
                );
                return Err(conflict(&row, message).at(field));
            }
            let reason = format!("该店铺的 {label} 曾登记在 {place}");
            blocked.push((row, reason));
        }
    }
    if let Some((row, reason)) = blocked.iter().max_by_key(|(row, _)| &row.effective_to) {
        let to = row.effective_to.as_deref().unwrap_or_default();
        let message = format!("{reason}，请选择 {to} 或之后。");
        return Err(conflict(row, message).at("effectiveFrom"));
    }
    Ok(earlier)
}

fn conflict(row: &CodeRow, message: impl Into<String>) -> Error {
    Error {
        style_id: Some(row.style_id.clone()),
        ..Error::new("product_code_conflict", message)
    }
}

fn insert(
    tx: &Transaction<'_>,
    actor: &Actor,
    entry: &Entry,
    replaces: Option<&str>,
) -> Result<Revision> {
    // 审计里留下保存时支持该子款的候选依据。
    let reasons: Vec<String> = lookup::candidates(tx, &entry.code, &entry.from)?
        .into_iter()
        .filter(|candidate| candidate.variant_id == entry.variant_id)
        .flat_map(|candidate| candidate.reasons)
        .map(|reason| reason.code)
        .collect();
    let row = Revision {
        id: new_id(),
        version: 1,
    };
    let (by, at) = (actor.to_string(), now());
    match &entry.code {
        Code::StoreSku {
            store_id,
            sku,
            asin,
            fnsku,
        } => tx.execute(
            "INSERT INTO ops_store_skus (uid, variant_id, source, effective_from, replaces_id,
                entered_by, entered_at, updated_by, updated_at, store_id, sku, asin, fnsku)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                row.id,
                entry.variant_id,
                entry.source,
                entry.from,
                replaces,
                by,
                at,
                store_id,
                sku,
                asin,
                fnsku
            ],
        )?,
        Code::Factory {
            factory_id,
            article_no,
            spec,
        } => tx.execute(
            "INSERT INTO ops_factory_codes (uid, variant_id, source, effective_from, replaces_id,
                entered_by, entered_at, updated_by, updated_at, factory_id, article_no, spec)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?6, ?7, ?8, ?9, ?10)",
            params![
                row.id,
                entry.variant_id,
                entry.source,
                entry.from,
                replaces,
                by,
                at,
                factory_id,
                article_no,
                spec
            ],
        )?,
    };
    let detail = json!({ "source": entry.source, "candidateReasons": reasons });
    let entity = (entry.code.kind().code_table(), row.id.as_str(), 1);
    audit::created_with(tx, actor, entity, &detail).map_err(storage)?;
    Ok(row)
}

fn close(tx: &Transaction<'_>, actor: &Actor, old: &CodeRow, to: &str, reason: &str) -> Result<()> {
    let kind = old.code.code.kind();
    let table = kind.code_table();
    tx.execute(
        &format!(
            "UPDATE {table} SET effective_to = ?2, ended_reason = ?3, version = version + 1,
                updated_by = ?4, updated_at = ?5 WHERE uid = ?1"
        ),
        params![old.id, to, reason, actor.to_string(), now()],
    )?;
    let after = get_code(tx, kind, &old.id)?;
    let entity = (table, old.id.as_str(), i64::from(after.version));
    audit::updated(tx, actor, entity, old, &after).map_err(storage)
}
