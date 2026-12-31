# 亚马逊运营本机存储

需求来源见 [#62](https://github.com/Bald-M/TRADEQUILL/issues/62)、[#66](https://github.com/Bald-M/TRADEQUILL/issues/66)、[#67](https://github.com/Bald-M/TradeQuill/issues/67)、[#68](https://github.com/Bald-M/TradeQuill/issues/68)、[#69](https://github.com/Bald-M/TradeQuill/issues/69) 与[技术方案](amazon-ops/技术方案.md)第 5.1 节。任务看板、物流费率库、简化表和选品报告通过业务 IPC 访问运营库，[选品工具](agent-tools.md)直接复用 Rust 存储层。Agent 身份与数据源设置见[接入说明](agent-access.md)。

## 范围

当前业务库有 21 张 `ops_` 表。下表列出 schema 12 引入的 10 张表。物流费率库和选品简化表各增加 3 张，选品报告增加 5 张，见下文。

| 表                              | 内容                                                                                 |
| ------------------------------- | ------------------------------------------------------------------------------------ |
| `ops_tasks`、`ops_task_runs`    | 任务与运行记录。看板状态与流转见下文「选品任务看板」                                 |
| `ops_evidence`                  | 数据源调用证据：参数、原始响应、SHA-256、时间、电脑、发起者、消耗次数                |
| `ops_usage`                     | 用量账本。保存证据时在同一事务里自动记账；命中缓存或失败的调用单独记一条             |
| `ops_candidates`、`ops_metrics` | 候选产品与指标值。每个指标恰好指向一条证据或一条计算记录，数值存十进制文本           |
| `ops_params`                    | 参数表。每次修改新增一行，旧版本保留；生效期与版本由 `amazon-core` 校验              |
| `ops_calculations`              | 计算记录含输入、参数业务编号和版本、输出与明细。引用的参数版本必须已在参数表里       |
| `ops_suggestions`               | 待处理建议。必须有依据，只能由人采纳、修改或驳回并写理由；7/14 天回看字段留给 #72 写 |
| `ops_audit_log`                 | 审计日志，触发器禁止修改、删除和替换                                                 |

Agent 身份与 MCP 调用审计不在这里，由 #76 写在独立的本机文件中；这些表只记录 Agent 的编号。

## 规则

- 从 [schema 20](../src-tauri/amazon-ops/src/schema_20.sql) 起，全部运营表都用 `id INTEGER PRIMARY KEY AUTOINCREMENT` 作本机主键。原 UUIDv7 保存在 `uid`，用于跨表关联和后续团队同步（#71）。例如 `ops_task_runs.task_id` 指向 `ops_tasks.uid`。IPC 和 JSON 中的字符串 `id` 仍是原业务编号。
- 除参数表外，业务编号均为 `uid TEXT NOT NULL UNIQUE`。`ops_params` 的多个版本共用一个非空 `uid`，以 `UNIQUE (uid, version)` 区分各版。每张表保留 `version`、`updated_by`、`updated_at`、`deleted`。
- Rust 在写事务中校验引用。备份、恢复和手动加载数据库文件时按[逻辑关联清单](../src-tauri/src/storage/relations.rs)检查孤儿数据。对 schema 20 之前的库，选品和简化表的关联仍按原文本 `id` 检查，费率库自 schema 17 起就用 `uid`。取舍见 [ADR 0001](adr/0001-sqlite-keys-and-relations.md)。
- 每次写入都在同一事务里追加一条审计，记录操作人（`human:` / `agent:` / `platform`）；修改会保留前后内容。写入失败则审计一并回滚。
- 任务修改和建议处理须带读取时的 `version`，不一致时拒绝，不静默覆盖。
- 参数的生效、作废，以及在已生效参数上新增版本（会让它退出计算）只能由人操作；Agent 只能为未生效的参数存草稿或待确认。计算记录只能引用参数的最新版本，且须已生效并覆盖计算日期；之后被作废或替换的旧版本不能再进入新的计算。本机操作人记为 `human:local`，物流费率另校验绑定的本机凭据。团队角色待 #71 接入。
- 运营表不引用客户、询盘、报价、样品、订单等个人业务表。
- 界面只能经明确的 IPC 读取，以及新建和修改任务、保存参数、处理建议、判定风险、放行门槛、导入核对物流报价、预览影响与重算、生成报告、评分、评审、给出结论、更新排雷清单和定款。证据、指标、计算记录、用量和审计只由 Rust 端写入。

## 选品任务看板（schema 16，#66）

schema 16 在一个迁移事务里给 `ops_tasks` 加 `agent`（指定领取的 Agent）、`hold`、`hold_reason`、`hold_note` 四列，并把 schema 12 里无法识别的状态改回 `pending`（之前没有界面写入任务）。

- 状态（`status`）：`pending` 待领取 → `screening` 初筛中 → `pricing` 待补价 → `shortlisted` 简化表完成 → `reporting` 报告生成中 → `reviewing` 待评审 → `kept` 已留 / `dropped` 已砍 / `undecided` 待定 → `vetting` 排雷中 → `finalized` 定款。初筛找齐 1688 价时可从初筛中直接到简化表完成；待定之后只能留或砍；已留和排雷中都可以改为砍，排雷中也可以改回待定。
- 留/砍/待定、排雷和定款只能由人推进；其余状态由 Agent 或平台推进（`tasks::advance`，界面不提供）。`tasks::advance` 拒绝进入定款，只有[选品报告](selection-report.md#定款)核对全部条件后才能写入。`dropped` 和 `finalized` 是结束状态。
- 挂起（`hold`）叠加在状态上，状态本身不变：`paused` 暂停、`cancelled` 取消、`exception` 异常。异常原因为 `sourceError` 数据源报错、`quotaExhausted` 次数不足、`dataMissing` 数据缺失、`rateExpired` 费率过期，任一未结束、未挂起的任务都可进入（`tasks::report_exception`），由人点「已处理」后回到原状态。挂起期间不能推进状态。
- 人在看板上的操作（`update_ops_task`）：指派负责人和 Agent、暂停、继续、取消、重跑、处理异常。取消和重跑只适用于还没有评审结论的任务（已有结论的放弃走评审改为砍）；重跑把任务放回待领取并清除挂起，已有证据、计算记录和运行记录保留。内容没有变化的操作不写入、不升版本。
- [本机选品工具](agent-tools.md)在同一事务中校验运行记录、权限与任务状态，推进到待评审或报告异常。领取返回运行记录编号，`ops_task_runs.updated_at` 记录续租时间。暂停、改派、重跑等操作会结束旧租约。留、砍、待定等评审结论由人决定。
- [schema 21](../src-tauri/amazon-ops/src/schema_21.sql) 为 `ops_usage` 增加可空的 `run_id` 和索引，指向 `ops_task_runs.uid`。新联网请求按发出时的运行结算。暂停或改派后才收到扣次时，在同一事务中补记原运行和审计，保留结束时间与结果。旧记录保持空值，仍按任务、身份和运行开始时间核对。
- #64 的业务工具复用选品表。每次缓存命中会写入 `ops_usage` 并关联原证据。采购摘录保留在 `ops_evidence`，成本试算及当时的指标和参数版本保留在 `ops_calculations`。报告各段以 `selection.reportSection` 建议保存，按进入报告阶段时的任务版本区分轮次。
- 新建任务一律进入待领取，选品任务的标题由平台按「来源：值」生成。选品任务的 `input` 为 `{ "source": "category" | "keyword" | "asin", "value": "…" }`，ASIN 须为 10 位字母或数字并转为大写。
- 看板卡片和报告工具按当天生效的风险分级检查。未判定、待补资料、无法确定级别的风险和未关联到风险的旧待判定单都会阻止进入报告。查看其他计划发货日的试算不会改变当天的检查依据。
- 新建前的次数预估读参数表 `selection.quotaEstimate`，键为 `category` / `keyword` / `asin`，取当天已生效的版本；缺失、过期或冲突时不估算并显示原因。参数由负责人维护，平台不内置默认值。
- 每次状态或挂起变化都在同一事务里写审计，记录前后内容。团队实时推送、谁在看哪一条由 #71 实现；本单只在操作后和点「刷新」时重新读取本机数据。

## 物流费率库（schema 17，#69）

迁移在同一事务中创建三张表。自增整数主键用于本库排序，跨表和 IPC 使用唯一 UUIDv7 字段 `uid`。业务关系由 Rust 事务校验。原件和费率记录不关联个人业务表。

| 表                 | 保存内容                                                                                                                                                                      |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ops_rate_sources` | 报价原件字节、SHA-256、文件名、提取工具、录入人和时间。Excel 保留当时的货代与列映射。多条报价可以共用一个原件。                                                               |
| `ops_rate_entries` | 头程、配送和仓储明细，使用含开始日、不含结束日的区间。仅 `pending` 可修订。确认事务同时写入 `confirmed`、对应的参数编号与版本、审计记录。到期等时间状态按本机日期读取时判断。 |
| `ops_rate_owner`   | 只允许一次绑定，保存本库凭据编号与校验引用。随机凭据留在系统钥匙串。                                                                                                          |

迁移只在没有期限参数时新增 `logistics_policy/quote_window` 的建议值与平台审计。未预置货代或 FBA 价格。生效费率写入 `ops_params`，重算追加到 `ops_calculations`。旧的 `save_ops_param` 入口拒绝直接写入这些费率与期限参数。升级前的旧参数由负责人通过 `retire_legacy_ops_rate` 追加缩短或作废的版本。详见[录入、权限和重算规则](logistics-rates.md)。

备份、恢复与手动加载会校验原件内容摘要，按已确认的报价重建应发布的参数，并逐项核对表名、参数键、值、生效期、状态、原件和版本引用。待确认记录不能引用已发布参数。缺失、重复、错配或孤立的发布记录都会阻止交接。通用参数保存 IPC 返回结构化业务错误，尝试直接修改受管费率会返回 `rate_review_required`。

`list_ops_rates` 返回本机日期、权限、期限、导入模板、旧版参数及总量和状态计数。不超过 30 条时同时返回当前记录。较大库通过 `list_ops_rate_page` 按分区或同键历史查询，`page` 从 1 开始，每页固定 30 条，返回 `entries`、`total`、`page`、`pageSize`。附件内容另按原件编号读取，列表不传文件字节。

## 选品简化表（schema 18，#67）

schema 18 在同一迁移事务中新增三张表。schema 20 将原自增键 `local_id` 存入 `id`，将原业务编号 `id` 存入 `uid`，两者的值都保留。写入时在事务内校验关联并记审计。备份与恢复从版本 18 开始检查下列五处逻辑关联。

- `ops_candidate_checks` 关联候选产品，每个候选每项一行。`candidates_submit` 可提交带理由的完整六项，未提交的项显示缺失，重复提交相同内容不重写。
- `ops_candidate_risks` 关联候选、同任务证据和可选的判定单。按标记日的 `screen_rule/risk_levels` 识别 P2，在同一事务生成 `selection.p2Review` 建议。风险后来变为 P2 时可在首次判定时建单。读取时同时核对任务、候选、风险代码、原始证据、处理人和最终判定归属。同一候选的其他代码失去分级时，保留已知风险的判定。
- `ops_rule_overrides` 关联候选。只能放行当前需人工判断或排除的门槛，每条门槛最多一条有效记录。写入时重新核对 `reviewKey`，保存依据、理由与操作人。一般门槛按发货日期、指标版本、明细和规则版本识别变动。风险放行只覆盖当时的 P0/P1 集合、分级及版本，P0 另需负责人勾选确认，P1 只允许经人工确认不带电且认证要求低的配件。两项条件分别写入放行记录和审计。#71 之前是本机用户声明，尚无团队身份校验。依据变化后显示失效，须先撤销再重新判断。撤销保留审计。

### 试算与来源

`get_ops_shortlist(taskId, asOf, options)` 在一个读取事务内返回所选任务的候选、可用渠道和门槛明细。`asOf` 是 `YYYY-MM-DD` 格式的计划发货日。`options.channel` 与 `options.dailySales` 可留空，默认用各产品已确认方案的首个渠道和目标日销。日销为正十进制字符串，整数最多 9 位，小数最多 3 位。指定渠道不可用时保留原因。切换参数仅重新试算，不修改原方案或写入报告计算记录。

- 由 `amazon-core` 按发货日生效的 `screen_rule`、`selection.costPlan` 和费率参数计算。生效区间含起始日、不含结束日。两季分别显示头程、FBA 配送费、月仓储费、关税、到岸成本、毛利率、ROI、压款和采购价上限。缺输入或费率时保留「未计算」和原因，报价过期单独标黄。美元与人民币换算沿用计算时的汇率版本。
- 微小市场按计划发货日所在季节计算。负责人还需按 `US/<ASIN>` 确认 `selection.microPlan`，字段为十进制字符串 `netSalesUsd`、`adCostUsd`、`returnRate`、`lossPerReturnUsd`、`paybackDays` 和 `investmentCny`。并列显示工作流与盈亏平衡口径，缺少假设时保持待处理。
- 简化表使用 `get_ops_evidence(evidenceId)` 和 `get_ops_calculation_source(calculationId)` 读取出处摘要，不接收原始响应、请求参数或整份试算。物流费率库的 `get_ops_calculation(calculationId)` 只允许读取 `cost.estimate` 的完整试算，供核对输入、引用参数、计算明细和结果矩阵。照片只显示本地内嵌缩略图，采购链接只提供经校验的 1688 商品地址。
- 简化表读取的 `ops_metrics` 指标名（Agent 按此写入；`price` 和 `core_keyword_cpc` 的单位须为 `USD` 或留空，其他单位视为数据有误；界面显示写入时记录的单位）：`purchase_price`、`monthly_units`、`price`、`weight`、`length` / `width` / `height`、`top100_monthly_units`、`rank5_monthly_units`、`listing_top3_units` / `listing_top100_units`、`brand_top3_units` / `brand_top100_units`、`seller_top3_units` / `seller_top100_units`、`core_keyword_cpc`、`amazon_retail_top5`、`amazon_basics_in_head`（0/1）、`vc_in_head`。

### 人工操作

- `decide_ops_p2(input, asOf)` 只接受当前计划发货日仍属 P2 的风险，按风险版本校验。排除、有条件继续、补资料均须填写理由。补资料后可再判，前一张单保留历史。最终判定不可覆盖。通用 `decide_ops_suggestion` 拒绝处理这类建议。未放行的 P0/P1 和判为排除的 P2 候选留在表内，不能写入报告，全部排除时无法推进。
- 升级前已有的独立 P2 单没有关联的风险行。简化表单独列出历史单与依据。`decide_ops_p2` 仅对这类旧单接受 `legacyCandidateId`，已有候选的不能改指其他商品。缺少编号、编号为空白或非文本时，须人工选择同任务的候选。导入库中已指定的候选不存在、终判归属冲突或缺少人审依据时，只提示核对原始数据，阻止进入报告。补资料保留历史并生成后续待判定单，排除和有条件继续为终判。关联风险行的单据不可借此入口绕过分级和版本检查。
- `override_ops_rule(input, asOf, options)` 依据同一组试算参数核验后放行。`revoke_ops_override(input)` 按放行编号和版本撤销。以上写操作均以本机用户身份执行。简化表 IPC 失败时返回 `{ code, message }`，保留上次可读结果，恢复后再允许提交。
- 「载入 V1.1 默认规则」（`load_ops_default_rules`）只能由人操作：把 `default_screen_rules` 的各键以「已生效」、自当天起长期有效写入参数表，确认人为本机用户，只补参数表里还没有（或都已作废）的键；之后按生效期修改。

## 选品报告与评审（schema 24，#68）

[schema 24](../src-tauri/amazon-ops/src/reports/schema.sql) 在一个迁移事务里新增五张表，不为已有任务补生成报告。写入时在事务内校验关联并记审计。备份与恢复从版本 24 开始检查这五张表的十处逻辑关联。生成条件、门禁依据、评审和定款规则见[选品报告](selection-report.md)。

| 表                     | 内容                                                                                                                                                |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ops_reports`          | 报告版本，同一候选从 1 起编号。`content` 是生成时的完整快照，`round` 是段落草稿所属的轮次。触发器禁止修改、删除和替换。关联候选、成本试算和情景计算 |
| `ops_report_reviews`   | 每个评审人在一版报告上的 1–5 分和意见。评审人是自填的名字，不代表已核实的身份。关联报告                                                             |
| `ops_report_decisions` | `keep` 留、`drop` 砍、`undecided` 待定及理由。改结论时旧行标记删除并另存一行，每个候选最多一条有效结论。关联候选和报告                              |
| `ops_vetting_items`    | 「留」同时生成的排雷清单，代码为 `trialListing`、`samples`、`negotiate`、`recalculate`、`ipCheck`。关联结论                                         |
| `ops_finalizations`    | 定款交接：对标竞品及入选理由、当时引用的首批备货方案。每个候选最多一条。关联候选、报告和方案的计算记录                                              |

### 写入与计算

- 进入待评审时生成的报告与状态推进在同一事务，操作人记为 `platform`。费率重算后的新版与重算在同一事务。任何一份存不下就整体回滚。
- `content_hash` 是内容去掉记录编号、证据编号、时间和操作人之后的 SHA-256，参数引用保留编号和版本。与最新版相同时不新增行。读取最新版时按当前数据重新排版一次，摘要不同就标为过期（`stale`）。计划发货日早于当天另记为 `shipPassed`，「当天」由调用方传入。选「留」和定款都按这两项拒绝。
- 成本表引用 `cost.estimate` 计算记录。人另填目标日销时记为 `selection.reportCost`，不当作该产品最新的试算。三档销售情景记为 `selection.scenarios`。输入、明细和结果都相同的记录直接引用，不重复保存。
- 综合评分记为 `selection.score`，`input.reportId` 指向所属版本。重新评分另存一条，读取最新一条。G1–G7 的状态和原因随报告保存，G8 在读取时按最新评分得出。按计划发货日取到的评分参数与评分时不是同一版时，G8 改为待处理，要求重新评分。
- 进入待评审之后，任务状态由 [`settle`](../src-tauri/amazon-ops/src/reports/verdict.rs) 一处推进，与触发它的写入在同一事务。触发时机是给出结论、定款、放行或撤销放行风险、判定 P2、保存 `screen_rule/risk_levels`，以及任务从暂停或异常中恢复。风险规则因生效期自然切换时没有写入，到下次触发时才核对。
- 已定款的产品先于排除判断，定款后被排除仍按已定款计。有报告的产品被排除、还能重新放行，又没有被选「砍」时，任务不进入 `dropped` 和 `finalized`，因为这两个状态不能撤回。评审前就被排除的产品没有报告，不等它。
- 选「留」和定款的阻止条件由同一处计算：读取报告时列出原因，提交时在写事务里重新核对，通过后才写入。
- **首批备货方案（#61）还没有接入**，[读取方案的函数](../src-tauri/amazon-ops/src/reports/handoff.rs)固定返回空，因此所有定款都会被拒绝。

### 报告接口

| 命令                      | 用途                                                                           | 专用错误码                                    |
| ------------------------- | ------------------------------------------------------------------------------ | --------------------------------------------- |
| `get_ops_report_overview` | 任务下各候选的报告版本、平均分、总分和当前结论                                 |                                               |
| `get_ops_report`          | 一版报告的内容、门禁、评分、评审、结论和清单，以及不能选「留」和不能定款的原因 |                                               |
| `compare_ops_reports`     | 同一候选两版之间有变化的数字、门禁及原因、文字和参数版本，以及内容是否相同     |                                               |
| `generate_ops_report`     | 手动生成一版，返回编号和是否新增                                               | `OPS_REPORT_GENERATE_FAILED`                  |
| `score_ops_report`        | 提交六个维度的得分                                                             | `OPS_INVALID_SCORE`                           |
| `review_ops_report`       | 新增或修改一个评审人的评分                                                     | `OPS_INVALID_REVIEW_INPUT`                    |
| `conclude_ops_report`     | 给出留、砍或待定                                                               | `OPS_DECISION_REJECTED`、`OPS_OWNER_REQUIRED` |
| `update_ops_vetting_item` | 更新一条排雷清单                                                               | `OPS_VETTING_REJECTED`                        |
| `finalize_ops_candidate`  | 定款                                                                           | `OPS_FINALIZE_BLOCKED`、`OPS_OWNER_REQUIRED`  |

失败时返回 `{ code, message }`。编号无效为 `OPS_INVALID_ID`，日期无效为 `OPS_INVALID_SHIP_DATE`。报告已有新版本、任务已锁定或版本号不一致为 `OPS_REPORT_CHANGED`，刷新后重试。读取失败为 `OPS_REPORT_UNAVAILABLE`。

## 备份与回退

团队同步（#71）上线前，运营数据随本机业务库纳入完整备份。「加载数据库文件」和恢复都会整体替换这些数据。升级已有业务库的 schema 前，应用自动在数据目录的 `safety-backups/` 创建并校验 `.tqbackup`，与恢复和加载前的安全备份合计保留最近 3 份。备份失败就不迁移。旧应用拒绝打开更高版本的库，回退时需用兼容版本恢复升级前的完整备份。

Agent 接入库单独升级，升级前的本机快照存放在 `agent-access-backups/`，不随业务库备份或恢复。详见[备份与恢复](backup-restore.md)。
