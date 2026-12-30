//! 按日期查编码当时的映射。查不到时给出候选子款和依据，不写入、不预选。
use chrono::NaiveDate;
use rusqlite::{Connection, ToSql};
use serde::Serialize;

use super::view::{history, CodeRow};
use super::{Attribute, Code, Error, Result};

const MAX_CANDIDATES: usize = 20;

/// 候选依据。`code` 固定不变，`text` 供界面显示。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reason {
    pub code: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub variant_id: String,
    pub style_id: String,
    pub style_code: String,
    pub style_name: String,
    pub variant_code: String,
    pub attributes: Vec<Attribute>,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Lookup {
    pub resolved: Option<CodeRow>,
    /// 只在没有映射时给出。
    pub candidates: Vec<Candidate>,
}

pub fn lookup(conn: &Connection, code: Code, on: NaiveDate) -> Result<Lookup> {
    let (code, on) = (code.checked()?, on.to_string());
    let resolved = resolve(conn, &code, &on)?;
    let mut found = Vec::new();
    if resolved.is_none() {
        found = candidates(conn, &code, &on)?;
        found.truncate(MAX_CANDIDATES);
    }
    Ok(Lookup {
        resolved,
        candidates: found,
    })
}

/// 店铺 SKU 在某天对应的映射，供订单、退货等按日期归属商品（#49、#180、#182）。
/// 更正当天的订单和之后的补改无法只靠日期还原，调用方应把返回的 `id` 与订单行一起保存。
pub fn resolve_store_sku(
    conn: &Connection,
    store_id: &str,
    sku: &str,
    on: NaiveDate,
) -> Result<Option<CodeRow>> {
    let code = Code::StoreSku {
        store_id: store_id.into(),
        sku: sku.into(),
        asin: None,
        fnsku: None,
    };
    resolve(conn, &code.checked()?, &on.to_string())
}

/// 厂家款号在某天对应的映射。保存要求同 [`resolve_store_sku`]。
pub fn resolve_factory_code(
    conn: &Connection,
    factory_id: &str,
    article_no: &str,
    spec: &str,
    on: NaiveDate,
) -> Result<Option<CodeRow>> {
    let code = Code::Factory {
        factory_id: factory_id.into(),
        article_no: article_no.into(),
        spec: spec.into(),
    };
    resolve(conn, &code.checked()?, &on.to_string())
}

/// 没有映射时返回空，不取最近的一条。导入的库可能有重叠区间，此时报错，不替人选择。
fn resolve(conn: &Connection, code: &Code, on: &str) -> Result<Option<CodeRow>> {
    let mut rows = history(conn, code)?;
    rows.retain(|row| row.matches(on));
    if rows.len() > 1 {
        return Err(Error::new(
            "product_history_invalid",
            "该编码在同一天有多条映射，请先核对编码历史。",
        ));
    }
    Ok(rows.pop())
}

/// 店铺 SKU 的候选依据，由强到弱：排序、代码、说明、子款。
const STORE_REASONS: &str = "
    WITH live AS (
        SELECT * FROM ops_store_skus WHERE deleted = 0 AND effective_from <= :on
            AND (effective_to IS NULL OR effective_to > :on)
    ), other_days AS (
        SELECT * FROM ops_store_skus WHERE deleted = 0 AND store_id = :owner AND sku = :code
            AND (effective_to IS NULL OR effective_to > effective_from)
    )
    SELECT 1 AS strength, 'sameStoreFnsku' AS reason, '同店铺的 FNSKU 相同' AS text, variant_id
        FROM live WHERE store_id = :owner AND fnsku = :fnsku
    UNION SELECT 2, 'sameStoreAsin', '同店铺的 ASIN 相同', variant_id
        FROM live WHERE store_id = :owner AND asin = :asin
    UNION SELECT 3, 'sameStoreSkuCase', '同店铺的 SKU 只有大小写不同：' || min(sku), variant_id
        FROM live WHERE store_id = :owner AND sku <> :code AND lower(sku) = lower(:code)
        GROUP BY variant_id
    UNION SELECT 4, 'sameStoreSkuPast',
        '同店铺的 SKU 曾关联此子款，' || max(effective_to) || ' 起停用', variant_id
        FROM other_days WHERE effective_to <= :on GROUP BY variant_id
    UNION SELECT 5, 'sameStoreSkuLater',
        '同店铺的 SKU 从 ' || min(effective_from) || ' 起才关联此子款', variant_id
        FROM other_days WHERE effective_from > :on GROUP BY variant_id
    UNION SELECT 6, 'otherStoreAsin', '其他店铺的 ASIN 相同', variant_id
        FROM live WHERE store_id <> :owner AND asin = :asin
    UNION SELECT 7, 'otherStoreSku', '其他店铺有同名 SKU，不代表同一商品', variant_id
        FROM live WHERE store_id <> :owner AND sku = :code
    UNION SELECT 8, 'variantCode', 'SKU 与子款编号相同', uid
        FROM ops_variants WHERE code = :code";

/// 厂家款号的候选依据，列同上。
const FACTORY_REASONS: &str = "
    WITH live AS (
        SELECT * FROM ops_factory_codes WHERE deleted = 0 AND effective_from <= :on
            AND (effective_to IS NULL OR effective_to > :on)
    ), other_days AS (
        SELECT * FROM ops_factory_codes
            WHERE deleted = 0 AND factory_id = :owner AND article_no = :code
            AND (effective_to IS NULL OR effective_to > effective_from)
    )
    SELECT 1 AS strength, 'sameFactoryArticle' AS reason,
        '同厂家同款号，厂家规格是' || iif(min(spec) = '', '空', '「' || min(spec) || '」') AS text,
        variant_id
        FROM live WHERE factory_id = :owner AND article_no = :code AND spec <> :spec
        GROUP BY variant_id
    UNION SELECT 2, 'sameFactoryArticlePast',
        '同厂家的款号曾关联此子款，' || max(effective_to) || ' 起停用', variant_id
        FROM other_days WHERE effective_to <= :on GROUP BY variant_id
    UNION SELECT 3, 'sameFactoryArticleLater',
        '同厂家的款号从 ' || min(effective_from) || ' 起才关联此子款', variant_id
        FROM other_days WHERE effective_from > :on GROUP BY variant_id
    UNION SELECT 4, 'otherFactoryArticle', '其他厂家有相同款号，不代表同一商品', variant_id
        FROM live WHERE factory_id <> :owner AND article_no = :code
    UNION SELECT 5, 'styleOrVariantCode', '款号与款式或子款编号相同', v.uid
        FROM ops_variants v JOIN ops_styles s ON s.uid = v.style_id
        WHERE v.code = :code OR s.code = :code";

/// 按固定规则找出可能的子款，每个子款列出全部依据，先按最强的依据排序，再按编号排序。
pub(super) fn candidates(conn: &Connection, code: &Code, on: &str) -> Result<Vec<Candidate>> {
    let (reasons, params): (_, Vec<(&str, &dyn ToSql)>) = match code {
        Code::StoreSku {
            store_id,
            sku,
            asin,
            fnsku,
        } => (
            STORE_REASONS,
            vec![
                (":on", &on),
                (":owner", store_id),
                (":code", sku),
                (":asin", asin),
                (":fnsku", fnsku),
            ],
        ),
        Code::Factory {
            factory_id,
            article_no,
            spec,
        } => (
            FACTORY_REASONS,
            vec![
                (":on", &on),
                (":owner", factory_id),
                (":code", article_no),
                (":spec", spec),
            ],
        ),
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT r.reason, r.text, v.uid, v.style_id, s.code, s.name, v.code, v.attributes
         FROM ({reasons}) r
         JOIN ops_variants v ON v.uid = r.variant_id AND v.deleted = 0
         JOIN ops_styles s ON s.uid = v.style_id AND s.deleted = 0
         ORDER BY r.strength, s.code, v.code"
    ))?;
    let mut rows = stmt.query(&params[..])?;
    let mut found: Vec<Candidate> = Vec::new();
    while let Some(row) = rows.next()? {
        let reason = Reason {
            code: row.get(0)?,
            text: row.get(1)?,
        };
        let variant_id: String = row.get(2)?;
        match found.iter_mut().find(|c| c.variant_id == variant_id) {
            Some(candidate) => candidate.reasons.push(reason),
            None => found.push(Candidate {
                variant_id,
                style_id: row.get(3)?,
                style_code: row.get(4)?,
                style_name: row.get(5)?,
                variant_code: row.get(6)?,
                attributes: serde_json::from_str(&row.get::<_, String>(7)?)?,
                reasons: vec![reason],
            }),
        }
    }
    Ok(found)
}
