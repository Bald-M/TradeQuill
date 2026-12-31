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

/// 店铺 SKU 的候选依据，由强到弱：排序、代码、说明、子款、结束日期。
///
/// `own` 是同一编码的全部映射，`past` 是其中每个子款最近结束的一条，`chain` 从它沿更正往后，
/// 只走编码和子款都没变的（例如补录 ASIN）。再往后还有更正，说明已改成别的编码或子款，不算停用。
const STORE_REASONS: &str = "
    WITH RECURSIVE live AS (
        SELECT * FROM ops_store_skus WHERE deleted = 0 AND effective_from <= :on
            AND (effective_to IS NULL OR effective_to > :on)
    ), own AS (
        SELECT * FROM ops_store_skus WHERE deleted = 0 AND store_id = :owner AND sku = :code
    ), past AS (
        SELECT uid, variant_id, max(effective_to) AS ended FROM own
            WHERE effective_to > effective_from AND effective_to <= :on GROUP BY variant_id
    ), chain AS (
        SELECT uid, variant_id FROM past
        UNION SELECT own.uid, own.variant_id FROM chain
            JOIN own ON own.replaces_id = chain.uid AND own.variant_id = chain.variant_id
    ), corrected AS (
        SELECT chain.variant_id FROM chain JOIN ops_store_skus c ON c.replaces_id = chain.uid
            WHERE c.deleted = 0
                AND (c.uid, chain.variant_id) NOT IN (SELECT uid, variant_id FROM chain)
    )
    SELECT 1 AS strength, 'sameStoreFnsku' AS reason, '同店铺的 FNSKU 相同' AS text, variant_id,
        NULL AS ended FROM live WHERE store_id = :owner AND fnsku = :fnsku
    UNION SELECT 2, 'sameStoreAsin', '同店铺的 ASIN 相同', variant_id, NULL
        FROM live WHERE store_id = :owner AND asin = :asin
    UNION SELECT 3, 'sameStoreSkuCase', '同店铺的 SKU 只有大小写不同：' || min(sku), variant_id,
        NULL FROM live WHERE store_id = :owner AND sku <> :code AND lower(sku) = lower(:code)
        GROUP BY variant_id
    UNION SELECT 4, 'sameStoreSkuPast',
        '同店铺的 SKU 曾关联此子款，' || ended || ' 起停用', variant_id, ended
        FROM past WHERE variant_id NOT IN corrected
    UNION SELECT 5, 'sameStoreSkuCorrected',
        '同店铺的 SKU 曾关联此子款，' || ended || ' 起已更正', variant_id, ended
        FROM past WHERE variant_id IN corrected
    UNION SELECT 6, 'sameStoreSkuLater',
        '同店铺的 SKU 从 ' || min(effective_from) || ' 起才关联此子款', variant_id, NULL
        FROM own WHERE effective_from > :on
            AND (effective_to IS NULL OR effective_to > effective_from) GROUP BY variant_id
    UNION SELECT 7, 'otherStoreAsin', '其他店铺的 ASIN 相同', variant_id, NULL
        FROM live WHERE store_id <> :owner AND asin = :asin
    UNION SELECT 8, 'otherStoreSku', '其他店铺有同名 SKU，不代表同一商品', variant_id, NULL
        FROM live WHERE store_id <> :owner AND sku = :code
    UNION SELECT 9, 'variantCode', 'SKU 与子款编号相同', uid, NULL
        FROM ops_variants WHERE code = :code";

/// 厂家款号的候选依据，写法同上。厂家规格也是编码的一部分，历史按“子款 + 规格”分别归并。
/// 先列规格与查询相同的历史，再列当天有效的其他规格（`used`），最后列其他规格的历史（`other`），
/// 在说明里写出规格（`label`）。当天有效的规格不再列它的历史，否则会把在用的写成已停用。
const FACTORY_REASONS: &str = "
    WITH RECURSIVE live AS (
        SELECT * FROM ops_factory_codes WHERE deleted = 0 AND effective_from <= :on
            AND (effective_to IS NULL OR effective_to > :on)
    ), used AS (
        SELECT variant_id, spec FROM live WHERE factory_id = :owner AND article_no = :code
    ), own AS (
        SELECT *, spec <> :spec AS other, CASE spec WHEN :spec THEN ''
                WHEN '' THEN '（厂家规格是空）' ELSE '（厂家规格「' || spec || '」）' END AS label
            FROM ops_factory_codes
            WHERE deleted = 0 AND factory_id = :owner AND article_no = :code
                AND (variant_id, spec) NOT IN used
    ), past AS (
        SELECT uid, variant_id, spec, other, label, max(effective_to) AS ended FROM own
            WHERE effective_to > effective_from AND effective_to <= :on
            GROUP BY variant_id, spec
    ), chain AS (
        SELECT uid, variant_id, spec FROM past
        UNION SELECT own.uid, own.variant_id, own.spec FROM chain
            JOIN own ON own.replaces_id = chain.uid
                AND own.variant_id = chain.variant_id AND own.spec = chain.spec
    ), corrected AS (
        SELECT chain.variant_id, chain.spec
            FROM chain JOIN ops_factory_codes c ON c.replaces_id = chain.uid
            WHERE c.deleted = 0 AND (c.uid, chain.variant_id, chain.spec)
                NOT IN (SELECT uid, variant_id, spec FROM chain)
    )
    SELECT 1 + 4 * other AS strength, 'sameFactoryArticlePast' AS reason,
        '同厂家的款号' || label || '曾关联此子款，' || ended || ' 起停用' AS text, variant_id, ended
        FROM past WHERE (variant_id, spec) NOT IN corrected
    UNION SELECT 2 + 4 * other, 'sameFactoryArticleCorrected',
        '同厂家的款号' || label || '曾关联此子款，' || ended || ' 起已更正', variant_id, ended
        FROM past WHERE (variant_id, spec) IN corrected
    UNION SELECT 3 + 4 * other, 'sameFactoryArticleLater',
        '同厂家的款号' || label || '从 ' || min(effective_from) || ' 起才关联此子款',
        variant_id, NULL
        FROM own WHERE effective_from > :on
            AND (effective_to IS NULL OR effective_to > effective_from)
        GROUP BY variant_id, spec
    UNION SELECT 4, 'sameFactoryArticle',
        '同厂家同款号，厂家规格是' || iif(spec = '', '空', '「' || spec || '」'), variant_id, NULL
        FROM used WHERE spec <> :spec
    UNION SELECT 8, 'otherFactoryArticle', '其他厂家有相同款号，不代表同一商品', variant_id, NULL
        FROM live WHERE factory_id <> :owner AND article_no = :code
    UNION SELECT 9, 'styleOrVariantCode', '款号与款式或子款编号相同', v.uid, NULL
        FROM ops_variants v JOIN ops_styles s ON s.uid = v.style_id
        WHERE v.code = :code OR s.code = :code";

/// 按固定规则找出可能的子款，每个子款列出全部依据。先按最强的依据排序，
/// 依据相同时刚结束的在前，再按编号和说明排序。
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
         ORDER BY r.strength, r.ended DESC, s.code, v.code, r.text"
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
