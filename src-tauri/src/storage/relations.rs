//! 备份和恢复共用的逻辑关联，按首次出现的 schema 版本分组。

use rusqlite::Connection;

// 子表、关联字段、父表、被引用字段。标识符只取自本清单，不读入外部 SQL。
type Relation = (&'static str, &'static str, &'static str, &'static str);

const RELATIONS: &[(i64, &[Relation])] = &[
    (
        2,
        &[
            ("inquiries", "customer_id", "customers", "id"),
            ("quote_records", "customer_id", "customers", "id"),
            ("quote_records", "inquiry_id", "inquiries", "id"),
            ("samples", "customer_id", "customers", "id"),
            ("samples", "inquiry_id", "inquiries", "id"),
            ("sample_progress", "sample_id", "samples", "id"),
            ("follow_up_tasks", "customer_id", "customers", "id"),
            ("follow_up_tasks", "inquiry_id", "inquiries", "id"),
        ],
    ),
    (
        3,
        &[
            ("knowledge_documents", "product_id", "products", "id"),
            (
                "knowledge_versions",
                "document_id",
                "knowledge_documents",
                "id",
            ),
        ],
    ),
    (
        4,
        &[
            ("supplier_offers", "product_id", "products", "id"),
            ("supplier_offers", "supplier_id", "suppliers", "id"),
            ("quote_versions", "quote_id", "quote_records", "id"),
            ("quote_versions", "series_id", "quote_series", "id"),
            ("quote_versions", "previous_quote_id", "quote_records", "id"),
            ("orders", "source_quote_id", "quote_versions", "quote_id"),
            ("orders", "series_id", "quote_series", "id"),
            ("orders", "customer_id", "customers", "id"),
            (
                "order_quote_sources",
                "quote_id",
                "quote_versions",
                "quote_id",
            ),
            ("order_quote_sources", "order_id", "orders", "id"),
            ("order_history", "order_id", "orders", "id"),
        ],
    ),
    (
        5,
        &[
            (
                "knowledge_versions",
                "content_id",
                "knowledge_contents",
                "id",
            ),
            (
                "knowledge_content_pages",
                "content_id",
                "knowledge_contents",
                "id",
            ),
        ],
    ),
    (
        9,
        &[
            ("lead_evaluations", "candidate_id", "lead_candidates", "id"),
            ("lead_reviews", "candidate_id", "lead_candidates", "id"),
            (
                "lead_customer_links",
                "candidate_id",
                "lead_candidates",
                "id",
            ),
            ("lead_customer_links", "customer_id", "customers", "id"),
        ],
    ),
    (
        10,
        &[("lead_briefs", "candidate_id", "lead_candidates", "id")],
    ),
    (12, amazon_ops::LOGICAL_RELATIONS),
    (
        15,
        &[("chat_messages", "session_id", "chat_sessions", "id")],
    ),
];

pub(super) fn for_version(version: i64) -> impl Iterator<Item = Relation> {
    RELATIONS
        .iter()
        .filter(move |(since, _)| *since <= version)
        .flat_map(|(_, group)| group.iter().copied())
}

pub(super) fn check(database: &Connection, version: i64) -> Result<(), Box<dyn std::error::Error>> {
    let reject_orphans = |sql: &str| -> Result<(), Box<dyn std::error::Error>> {
        let orphan = database
            .prepare(sql)
            .and_then(|mut query| query.exists([]))
            .map_err(|_| "关联记录检查失败，请确认数据库结构完整后重试。")?;
        if orphan {
            return Err("数据库存在无效的关联记录。".into());
        }
        Ok(())
    };
    for (child, column, parent, key) in for_version(version) {
        reject_orphans(&format!(
            "SELECT 1 FROM {child} c WHERE c.{column} IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM {parent} p WHERE p.{key} = c.{column})"
        ))?;
    }
    // schema 5 把旧页表换成了共享内容。此前必须用同一条版本记录匹配两个字段。
    if (3..5).contains(&version) {
        reject_orphans(
            "SELECT 1 FROM knowledge_pages p WHERE NOT EXISTS
             (SELECT 1 FROM knowledge_versions v
              WHERE v.document_id = p.document_id AND v.version = p.version)",
        )?;
    }
    // 费率原件使用逻辑编号。确认时写入的参数引用必须精确到版本，不能用同名新价代替。
    if version >= 17 {
        reject_orphans(
            "SELECT 1 FROM ops_rate_entries e WHERE NOT EXISTS (
               SELECT 1 FROM ops_rate_sources s WHERE s.uid=e.source_uid AND s.deleted=0
             ) OR json_type(e.param_refs)!='array'",
        )?;
        reject_orphans(
            "SELECT 1 FROM ops_rate_entries e, json_each(e.param_refs) r
             WHERE NOT EXISTS (
               SELECT 1 FROM ops_params p
               WHERE p.id=json_extract(r.value,'$.id') AND p.version=json_extract(r.value,'$.version')
                 AND p.table_name=e.rate_table AND p.deleted=0
             )",
        )?;
    }
    Ok(())
}
