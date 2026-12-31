//! 商品档案的读取：款式分页、款式详情和编码映射。
use std::collections::BTreeMap;

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension, Params};
use serde::{Deserialize, Serialize};

use super::input::{id, text};
use super::{invalid, not_found, number, Attribute, Code, OwnerKind, Result};

const PAGE_SIZE: u32 = 30;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageQuery {
    /// 从 1 开始。
    pub page: u32,
    /// 匹配款式编号、名称、子款编号，现在和过去的任一编码，或一个完整的映射编号。
    #[serde(default)]
    pub filter: String,
}

/// 店铺或厂家。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Owner {
    pub id: String,
    pub version: u32,
    pub name: String,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductItem {
    pub id: String,
    pub version: u32,
    pub code: String,
    pub name: String,
    pub variant_count: u32,
    /// 今天有效的店铺 SKU 条数。
    pub sku_count: u32,
    /// 今天有效的厂家款号涉及的厂家数。
    pub factory_count: u32,
    /// 款式、子款和编码中最近一次改动。
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductPage {
    pub items: Vec<ProductItem>,
    pub page: u32,
    pub page_size: u32,
    pub total: u32,
    pub stores: Vec<Owner>,
    pub factories: Vec<Owner>,
    pub today: String,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    pub id: String,
    pub version: u32,
    pub code: String,
    pub name: String,
    pub notes: String,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct VariantDetail {
    pub id: String,
    pub version: u32,
    pub code: String,
    pub attributes: Vec<Attribute>,
    /// 当前有效的在前，其余按生效日倒序。
    pub codes: Vec<CodeRow>,
}

#[derive(Debug, Serialize)]
pub struct StyleDetail {
    pub style: Style,
    pub variants: Vec<VariantDetail>,
    /// 更正过的当前映射，按编号列出它更正前的旧映射，由近到远，含其他款式的。
    pub earlier: BTreeMap<String, Vec<CodeRow>>,
    pub stores: Vec<Owner>,
    pub factories: Vec<Owner>,
}

/// 编码连同店铺或厂家的名称。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedCode {
    #[serde(flatten)]
    pub code: Code,
    pub owner_name: String,
}

/// 一条编码映射。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeRow {
    pub id: String,
    pub version: u32,
    pub variant_id: String,
    pub style_id: String,
    pub style_code: String,
    pub variant_code: String,
    pub code: OwnedCode,
    pub source: String,
    pub effective_from: String,
    /// 不含当天。为空表示当前有效。
    pub effective_to: Option<String>,
    pub ended_reason: Option<String>,
    /// 更正后的新映射指向被替换的旧映射。
    pub replaces_id: Option<String>,
    pub entered_by: String,
    pub entered_at: String,
    pub updated_by: String,
    pub updated_at: String,
}

impl CodeRow {
    /// 某天是否有效。
    pub(super) fn matches(&self, on: &str) -> bool {
        self.effective_from.as_str() <= on && self.effective_to.as_deref().is_none_or(|to| to > on)
    }

    /// 从某天起是否还匹配任何日期。起止同日的行不匹配任何日期。
    pub(super) fn matches_after(&self, from: &str) -> bool {
        self.effective_to
            .as_deref()
            .is_none_or(|to| to > from && to > self.effective_from.as_str())
    }
}

/// 列表和计数共用的筛选。用 instr 而不是 LIKE，% 和 _ 按原文匹配。
const MATCHES: &str = "s.deleted = 0 AND (?1 = ''
    OR instr(lower(s.code), lower(?1)) > 0 OR instr(lower(s.name), lower(?1)) > 0
    OR EXISTS (SELECT 1 FROM ops_variants v WHERE v.style_id = s.uid AND v.deleted = 0 AND (
        instr(lower(v.code), lower(?1)) > 0
        OR EXISTS (SELECT 1 FROM ops_store_skus c WHERE c.variant_id = v.uid AND c.deleted = 0
            AND (instr(lower(c.sku), lower(?1)) > 0 OR instr(lower(c.asin), lower(?1)) > 0
                OR instr(lower(c.fnsku), lower(?1)) > 0 OR c.uid = lower(?1)))
        OR EXISTS (SELECT 1 FROM ops_factory_codes c WHERE c.variant_id = v.uid AND c.deleted = 0
            AND (instr(lower(c.article_no), lower(?1)) > 0 OR c.uid = lower(?1))))))";

pub fn page(conn: &Connection, query: PageQuery, today: NaiveDate) -> Result<ProductPage> {
    if !(1..=1_000_000).contains(&query.page) {
        return Err(invalid("页码超出范围。").at("page"));
    }
    let filter = text(&query.filter, "filter", "搜索内容", 0..=200)?;
    let today = today.to_string();
    // 当天有效的映射。
    const LIVE: &str = "v.style_id = s.uid AND c.deleted = 0 AND c.effective_from <= ?2
        AND (c.effective_to IS NULL OR c.effective_to > ?2)";
    let mut stmt = conn.prepare(&format!(
        "SELECT s.uid, s.version, s.code, s.name,
            (SELECT count(*) FROM ops_variants v WHERE v.style_id = s.uid AND v.deleted = 0),
            (SELECT count(*) FROM ops_variants v
                JOIN ops_store_skus c ON c.variant_id = v.uid WHERE {LIVE}),
            (SELECT count(DISTINCT c.factory_id) FROM ops_variants v
                JOIN ops_factory_codes c ON c.variant_id = v.uid WHERE {LIVE}),
            (SELECT max(at) FROM (
                SELECT s.updated_at AS at
                UNION ALL SELECT v.updated_at FROM ops_variants v WHERE v.style_id = s.uid
                UNION ALL SELECT c.updated_at FROM ops_variants v
                    JOIN ops_store_skus c ON c.variant_id = v.uid WHERE v.style_id = s.uid
                UNION ALL SELECT c.updated_at FROM ops_variants v
                    JOIN ops_factory_codes c ON c.variant_id = v.uid WHERE v.style_id = s.uid))
         FROM ops_styles s WHERE {MATCHES} ORDER BY s.id DESC LIMIT ?3 OFFSET ?4"
    ))?;
    let offset = (query.page - 1) * PAGE_SIZE;
    let items = stmt.query_map(params![filter, today, PAGE_SIZE, offset], |r| {
        Ok(ProductItem {
            id: r.get(0)?,
            version: r.get(1)?,
            code: r.get(2)?,
            name: r.get(3)?,
            variant_count: r.get(4)?,
            sku_count: r.get(5)?,
            factory_count: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?;
    let total = format!("SELECT count(*) FROM ops_styles s WHERE {MATCHES}");
    Ok(ProductPage {
        items: items.collect::<rusqlite::Result<_>>()?,
        page: query.page,
        page_size: PAGE_SIZE,
        total: number(conn, &total, [&filter])?,
        stores: owners(conn, OwnerKind::Store)?,
        factories: owners(conn, OwnerKind::Factory)?,
        today,
    })
}

pub fn detail(conn: &Connection, style_id: &str) -> Result<StyleDetail> {
    let style_id = id(style_id.into(), "styleId", "款式")?;
    let style = conn
        .query_row(
            "SELECT uid, version, code, name, notes, updated_by, updated_at FROM ops_styles
             WHERE uid = ?1 AND deleted = 0",
            [&style_id],
            |r| {
                Ok(Style {
                    id: r.get(0)?,
                    version: r.get(1)?,
                    code: r.get(2)?,
                    name: r.get(3)?,
                    notes: r.get(4)?,
                    updated_by: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| not_found("款式").at("styleId"))?;
    let mut codes = Vec::new();
    for kind in [OwnerKind::Store, OwnerKind::Factory] {
        let filter = "v.style_id = ?1 AND c.deleted = 0";
        codes.extend(rows(conn, kind, filter, [&style_id])?);
    }
    codes.sort_by(|a, b| {
        let order = (a.effective_to.is_some(), &b.effective_from, &b.id);
        order.cmp(&(b.effective_to.is_some(), &a.effective_from, &a.id))
    });
    let mut earlier = BTreeMap::new();
    for row in codes.iter().filter(|row| row.effective_to.is_none()) {
        if row.replaces_id.is_some() {
            earlier.insert(row.id.clone(), replaced(conn, row)?);
        }
    }
    let mut variants = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT uid, version, code, attributes FROM ops_variants
         WHERE style_id = ?1 AND deleted = 0 ORDER BY id",
    )?;
    let mut found = stmt.query([&style_id])?;
    while let Some(row) = found.next()? {
        let id: String = row.get(0)?;
        variants.push(VariantDetail {
            version: row.get(1)?,
            code: row.get(2)?,
            attributes: serde_json::from_str(&row.get::<_, String>(3)?)?,
            codes: codes
                .iter()
                .filter(|c| c.variant_id == id)
                .cloned()
                .collect(),
            id,
        });
    }
    Ok(StyleDetail {
        style,
        variants,
        earlier,
        stores: owners(conn, OwnerKind::Store)?,
        factories: owners(conn, OwnerKind::Factory)?,
    })
}

/// 按编号读取一条映射，不论是否已关闭，供旧订单还原当时的归属。
pub fn get_code(conn: &Connection, kind: OwnerKind, id: &str) -> Result<CodeRow> {
    let mut found = rows(conn, kind, "c.uid = ?1", [id])?;
    found.pop().ok_or_else(|| not_found("映射"))
}

/// 更正前的旧映射，沿 `replaces_id` 往回，由近到远。
pub(super) fn replaced(conn: &Connection, row: &CodeRow) -> Result<Vec<CodeRow>> {
    let kind = row.code.code.kind();
    let mut found: Vec<CodeRow> = Vec::new();
    let mut next = row.replaces_id.clone();
    // 导入的库里可能首尾相接，走到已列出的一条就停。
    while let Some(id) = next.filter(|id| found.iter().all(|old| old.id != *id)) {
        let old = get_code(conn, kind, &id)?;
        next = old.replaces_id.clone();
        found.push(old);
    }
    Ok(found)
}

fn owners(conn: &Connection, kind: OwnerKind) -> Result<Vec<Owner>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT uid, version, name FROM {} WHERE deleted = 0 ORDER BY id",
        kind.table()
    ))?;
    let owners = stmt.query_map([], |r| {
        Ok(Owner {
            id: r.get(0)?,
            version: r.get(1)?,
            name: r.get(2)?,
        })
    })?;
    Ok(owners.collect::<rusqlite::Result<_>>()?)
}

/// 同一编码的全部映射，含已关闭的。
pub(super) fn history(conn: &Connection, code: &Code) -> Result<Vec<CodeRow>> {
    match code {
        Code::StoreSku { store_id, sku, .. } => rows(
            conn,
            OwnerKind::Store,
            "c.store_id = ?1 AND c.sku = ?2 AND c.deleted = 0",
            [store_id, sku],
        ),
        Code::Factory {
            factory_id,
            article_no,
            spec,
        } => rows(
            conn,
            OwnerKind::Factory,
            "c.factory_id = ?1 AND c.article_no = ?2 AND c.spec = ?3 AND c.deleted = 0",
            [factory_id, article_no, spec],
        ),
    }
}

/// 筛选条件里 c 是映射，v 是子款。
pub(super) fn rows(
    conn: &Connection,
    kind: OwnerKind,
    filter: &str,
    params: impl Params,
) -> Result<Vec<CodeRow>> {
    let (owner_id, columns) = match kind {
        OwnerKind::Store => ("store_id", "c.sku, c.asin, c.fnsku"),
        OwnerKind::Factory => ("factory_id", "c.article_no, c.spec"),
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT c.uid, c.version, c.variant_id, v.style_id, s.code, v.code, c.source,
            c.effective_from, c.effective_to, c.ended_reason, c.replaces_id, c.entered_by,
            c.entered_at, c.updated_by, c.updated_at, o.name, o.uid, {columns}
         FROM {} c
         JOIN ops_variants v ON v.uid = c.variant_id
         JOIN ops_styles s ON s.uid = v.style_id
         JOIN {} o ON o.uid = c.{owner_id}
         WHERE {filter} ORDER BY c.id",
        kind.code_table(),
        kind.table()
    ))?;
    let rows = stmt.query_map(params, |r| {
        Ok(CodeRow {
            id: r.get(0)?,
            version: r.get(1)?,
            variant_id: r.get(2)?,
            style_id: r.get(3)?,
            style_code: r.get(4)?,
            variant_code: r.get(5)?,
            code: OwnedCode {
                owner_name: r.get(15)?,
                code: match kind {
                    OwnerKind::Store => Code::StoreSku {
                        store_id: r.get(16)?,
                        sku: r.get(17)?,
                        asin: r.get(18)?,
                        fnsku: r.get(19)?,
                    },
                    OwnerKind::Factory => Code::Factory {
                        factory_id: r.get(16)?,
                        article_no: r.get(17)?,
                        spec: r.get(18)?,
                    },
                },
            },
            source: r.get(6)?,
            effective_from: r.get(7)?,
            effective_to: r.get(8)?,
            ended_reason: r.get(9)?,
            replaces_id: r.get(10)?,
            entered_by: r.get(11)?,
            entered_at: r.get(12)?,
            updated_by: r.get(13)?,
            updated_at: r.get(14)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
