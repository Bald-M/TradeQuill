# ADR 0001 使用自增主键，由应用维护 SQLite 表间关联

已采纳并实施，2026-12-29 记录。相关决定见 [#187](https://github.com/Bald-M/TradeQuill/issues/187)、[#188](https://github.com/Bald-M/TradeQuill/issues/188)、[#189](https://github.com/Bald-M/TradeQuill/issues/189) 和 [#190](https://github.com/Bald-M/TradeQuill/issues/190)。

## 背景

[数据库规范](../rules/database-rules.md)第 4 节要求统一使用自增主键，由应用校验逻辑关联。旧库混用了父表编号、自然键、复合键和 UUID 主键，部分写入和删除依赖 SQLite 外键。仅移除约束会留下孤儿记录，备份时也无法再从表定义获知要检查哪些关联。

[团队同步方案](../amazon-ops/技术方案.md)第 5 节要求离线生成 UUIDv7。两台电脑各自产生的自增编号可能相同，已有运营记录、计算快照和 Agent 钥匙串账户也都依赖原 UUID。需要同时保留本机行标识和跨设备稳定的业务编号。

## 决定

业务库和 Agent 接入库统一使用 `id INTEGER PRIMARY KEY AUTOINCREMENT`，避免自动分配时重用已删除记录的编号。业务键单独用 `NOT NULL` 和 `UNIQUE` 约束。移除物理外键后，Rust 在写事务中维护关联，校验结果不依赖各连接的外键开关。

- [业务库 schema 19](../../src-tauri/src/storage/schema_19.sql) 统一非运营表主键。保留已有整数编号，原一对一关系和业务键继续唯一，例如 `quote_versions.quote_id` 和 `knowledge_versions(document_id, version)`。
- [业务库 schema 20](../../src-tauri/amazon-ops/src/schema_20.sql) 将原 10 张运营表和 3 张简化表的 UUIDv7 原值存入 `uid`。[3 张费率表](../../src-tauri/amazon-ops/src/rates/schema.sql)已采用相同设计。跨表引用、IPC 和未来的团队同步沿用业务编号，计算记录的 `param_refs` JSON 和审计的 `entity_id` 无需改写。`ops_params` 按 `(uid, version)` 唯一，允许同一参数保留多个版本。其他运营表的 `uid` 均为 `TEXT NOT NULL UNIQUE`。
- [Agent 接入库版本 2](../../src-tauri/src/agents/schema_v2.sql) 的 `ops_agents` 和 `ops_audit_log` 同样保留唯一的 `uid`。审计中的 `agent_id` 和[钥匙串账户](../../src-tauri/src/agents/registry.rs) `agent-{uid}` 不变，已有 Agent 升级后无需重新登记。

## 原有外键职责的分工

| 职责         | 代码和行为                                                                                                                                                                                                                     |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 删除会话     | [`delete_session`](../../src-tauri/src/ai/chat.rs) 在同一事务中依次删除该会话的工具调用记录、消息和会话。附到任务的副本保留。                                                                                                  |
| 删除知识资料 | [`delete_knowledge_from`](../../src-tauri/src/catalog.rs) 在同一事务中删除资料版本，再依次删除无版本引用的解析页和内容。其他资料的历史版本仍可共用原件。                                                                       |
| 写入前校验   | 业务代码检查父记录及归属，例如 [`valid_inquiry_relation`](../../src-tauri/src/storage.rs) 核对客户和询盘。运营写入通过 [`require_reference`](../../src-tauri/amazon-ops/src/lib.rs) 按 `uid` 检查非空引用。                    |
| 检查孤儿数据 | [`relations::check`](../../src-tauri/src/storage/relations.rs) 按 schema 版本选择关联，拒绝找不到父记录的非空引用。[`check_clean`](../../src-tauri/src/storage/backup.rs) 同时检查这些关联和 `PRAGMA integrity_check` 的结果。 |

旧库还为[线索评估、复核和核实要点](../../src-tauri/src/leads/evaluation.rs)声明了级联删除。目前没有删除 `lead_candidates` 的业务操作，这些关联由清单检查。

运营模块有十处写入直接调用 `require_reference`。

- [候选与指标](../../src-tauri/amazon-ops/src/candidates.rs)的 `create_in` 检查任务，`set_metric_in` 检查候选和来源（证据或计算记录）。
- [证据与用量](../../src-tauri/amazon-ops/src/evidence.rs)的 `record_in` 检查任务，`insert_usage` 检查任务和证据。
- [任务运行](../../src-tauri/amazon-ops/src/tasks.rs)的 `start_run_in`、[计算记录](../../src-tauri/amazon-ops/src/params.rs)的 `record_calculation_in` 和[建议](../../src-tauri/amazon-ops/src/suggestions.rs)的 `insert` 检查任务。
- [事件](../../src-tauri/amazon-ops/src/workflow/mod.rs)的 `record_in` 检查上游任务。
- [选品报告](../../src-tauri/amazon-ops/src/reports/mod.rs)的 `save` 检查候选和两条计算记录，[定款](../../src-tauri/amazon-ops/src/reports/verdict.rs)的 `record_finalization` 检查备货方案的计算记录。评审、结论和清单在同一事务里先读到所属报告或结论再写入。

[商品档案](../../src-tauri/amazon-ops/src/products/codes.rs)需要指明出错的字段，因此不用 `require_reference`，在写事务内自行检查店铺、厂家、款式和子款存在且未软删除。

[附到任务的对话](../../src-tauri/amazon-ops/src/conversations.rs)和[会话附带的资料](../../src-tauri/src/ai/chat/context.rs)只接受未删除的任务与候选，各自在写事务中检查。

备份时按快照原版本检查。恢复归档的 [`validate_database`](../../src-tauri/src/storage/backup.rs) 和手动加载的 [`stage_database`](../../src-tauri/src/storage/restore.rs) 都先按旧副本的原版本检查，暂存迁移后按当前版本复查。替换完成后，[`replace_with`](../../src-tauri/src/storage/restore.rs) 再检查一次。例如旧版 `ops_task_runs.task_id` 匹配 `ops_tasks.id`，从 schema 20 起匹配 `ops_tasks.uid`。引用值不变。

## 未选方案及原因

- 保留物理外键，或允许运营表和 Agent 库继续用 UUID 作主键。这会让同一项目长期维护两套关联或主键规则，与统一执行第 4 节的决定冲突。
- 将运营表间引用也改成整数。同步时每台设备都要在本机编号和 UUID 之间双向转换，还要处理离线引用和历史快照，增加错配风险。
- 一次重建所有表。先补齐事务校验和自动备份，再分步重建业务表与运营表，便于逐步审查并定位迁移失败的原因。

## 影响与回退

- **新增关联必须登记进逻辑关联清单**，注明首次适用的版本。[`RELATIONS`](../../src-tauri/src/storage/relations.rs) 汇总各版本的关联，包括[运营模块](../../src-tauri/amazon-ops/src/lib.rs)的 `LOGICAL_RELATIONS`、`SHORTLIST_RELATIONS`、`WORKFLOW_RELATIONS`、`PRODUCT_RELATIONS`、`CONVERSATION_RELATIONS` 和 `REPORT_RELATIONS`。直接执行 SQL 可以绕过写入校验，业务代码必须在事务内检查引用并处理删除，变更关联时也要验证旧备份。
- [业务库升级](../../src-tauri/src/storage.rs)在 `IMMEDIATE` 事务首次写入前自动备份已有旧库和附件。升级、恢复和手动加载前的 `.tqbackup` 在 `safety-backups/` 合计保留最近 3 份。[Agent 接入库](../../src-tauri/src/agents/store.rs)从版本 1 升级前单独在 `agent-access-backups/` 保存并校验本机快照，不随业务备份迁移。
- 重建表和备份需要额外磁盘空间。两个库独立提交，各自备份失败就停止该库升级，迁移失败回滚该库事务。旧应用拒绝打开更高版本的库，回退时需分别使用兼容的升级前副本。详见[备份与恢复](../backup-restore.md)。
