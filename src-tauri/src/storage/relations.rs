//! 备份和恢复共用的逻辑关联，按首次出现的 schema 版本分组。

use rusqlite::Connection;

// 子表、关联字段、父表、被引用字段。标识符只取自本清单，不读入外部 SQL。
type Relation = (&'static str, &'static str, &'static str, &'static str);

// Agent 接入库使用独立版本号和快照，不参与业务库备份检查。
pub(crate) const AGENT_RELATIONS: &[(i64, Relation)] = &[
    (2, ("ops_audit_log", "agent_id", "ops_agents", "uid")),
    (3, ("source_requests", "agent_id", "ops_agents", "uid")),
    (5, ("agent_jobs", "agent_id", "ops_agents", "uid")),
];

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
    (
        17,
        &[("ops_rate_entries", "source_uid", "ops_rate_sources", "uid")],
    ),
    (18, amazon_ops::SHORTLIST_RELATIONS),
    (21, &[("ops_usage", "run_id", "ops_task_runs", "uid")]),
    (22, amazon_ops::WORKFLOW_RELATIONS),
    (23, amazon_ops::PRODUCT_RELATIONS),
    (
        24,
        &[
            ("chat_sessions", "task_id", "ops_tasks", "uid"),
            ("chat_sessions", "candidate_id", "ops_candidates", "uid"),
            ("chat_tool_calls", "message_id", "chat_messages", "id"),
        ],
    ),
    (24, amazon_ops::CONVERSATION_RELATIONS),
    (25, amazon_ops::REPORT_RELATIONS),
];

pub(super) fn for_version(version: i64) -> impl Iterator<Item = Relation> {
    RELATIONS
        .iter()
        .filter(move |(since, _)| *since <= version)
        .flat_map(move |(since, group)| {
            group.iter().map(move |&(child, column, parent, key)| {
                // 费率库自 schema 17 起一直使用 uid。只有选品与简化表的父键改过名。
                let legacy = version < amazon_ops::UID_SCHEMA && matches!(*since, 12 | 18);
                (child, column, parent, if legacy { "id" } else { key })
            })
        })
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
    if version >= 17 {
        amazon_ops::rates::check_integrity(database, version)
            .map_err(|_| "物流费率关联或原件完整性检查失败，请核对数据库或备份。")?;
    }
    Ok(())
}
