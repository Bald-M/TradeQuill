# 亚马逊运营本机存储

需求来源见 [#62](https://github.com/Bald-M/TRADEQUILL/issues/62)、[#66](https://github.com/Bald-M/TRADEQUILL/issues/66) 与[技术方案](amazon-ops/技术方案.md)第 5.1 节。任务看板通过业务 IPC 访问运营库，[选品工具](agent-tools.md)直接复用 Rust 存储层。Agent 身份与数据源设置见[接入说明](agent-access.md)。

## 范围

schema 12 在一个迁移事务里追加 10 张 `ops_` 表，不改动已有表：

| 表                              | 内容                                                                                 |
| ------------------------------- | ------------------------------------------------------------------------------------ |
| `ops_tasks`、`ops_task_runs`    | 任务与运行记录。看板状态与流转见下文「选品任务看板」                                 |
| `ops_evidence`                  | 数据源调用证据：参数、原始响应、SHA-256、时间、电脑、发起者、消耗次数                |
| `ops_usage`                     | 用量账本。保存证据时在同一事务里自动记账；命中缓存或失败的调用单独记一条             |
| `ops_candidates`、`ops_metrics` | 候选产品与指标值。每个指标恰好指向一条证据或一条计算记录，数值存十进制文本           |
| `ops_params`                    | 参数表。每次修改新增一行，旧版本保留；生效期与版本由 `amazon-core` 校验              |
| `ops_calculations`              | 计算记录：输入、参数引用（id 与版本）、输出、明细。引用的参数版本必须已在参数表里    |
| `ops_suggestions`               | 待处理建议。必须有依据，只能由人采纳、修改或驳回并写理由；7/14 天回看字段留给 #72 写 |
| `ops_audit_log`                 | 审计日志，触发器禁止修改、删除和替换                                                 |

Agent 身份与 MCP 调用审计不在这里，由 #76 写在独立的本机文件中；这些表只记录 Agent 的编号。

## 规则

- 主键为 UUIDv7；每行带 `version`、`updated_by`、`updated_at`、`deleted`，供 #71 同步使用。参数表的主键是编号加版本。
- 每次写入都在同一事务里追加一条审计，记录操作人（`human:` / `agent:` / `platform`）；修改会保留前后内容。写入失败则审计一并回滚。
- 任务修改和建议处理须带读取时的 `version`，不一致时拒绝，不静默覆盖。
- 参数的生效、作废，以及在已生效参数上新增版本（会让它退出计算）只能由人操作；Agent 只能为未生效的参数存草稿或待确认。计算记录只能引用参数的最新版本，且须已生效并覆盖计算日期；之后被作废或替换的旧版本不能再进入新的计算。负责人角色由 #71 区分，之前本机操作人一律记为 `human:local`。
- 运营表不引用客户、询盘、报价、样品、订单等个人业务表。
- 界面只能经明确的 IPC 读取，以及新建和修改任务、保存参数、处理建议；证据、指标、计算记录、用量和审计只由 Rust 端写入。

## 选品任务看板（schema 16，#66）

schema 16 在一个迁移事务里给 `ops_tasks` 加 `agent`（指定领取的 Agent）、`hold`、`hold_reason`、`hold_note` 四列，并把 schema 12 里无法识别的状态改回 `pending`（之前没有界面写入任务）。

- 状态（`status`）：`pending` 待领取 → `screening` 初筛中 → `pricing` 待补价 → `shortlisted` 简化表完成 → `reporting` 报告生成中 → `reviewing` 待评审 → `kept` 已留 / `dropped` 已砍 / `undecided` 待定 → `vetting` 排雷中 → `finalized` 定款。初筛找齐 1688 价时可从初筛中直接到简化表完成；待定之后只能留或砍；排雷不通过可砍。
- 留/砍/待定、排雷和定款只能由人推进；其余状态由 Agent 或平台推进（`tasks::advance`，界面不提供）。`dropped` 和 `finalized` 是结束状态。
- 挂起（`hold`）叠加在状态上，状态本身不变：`paused` 暂停、`cancelled` 取消、`exception` 异常。异常原因为 `sourceError` 数据源报错、`quotaExhausted` 次数不足、`dataMissing` 数据缺失、`rateExpired` 费率过期，任一未结束、未挂起的任务都可进入（`tasks::report_exception`），由人点「已处理」后回到原状态。挂起期间不能推进状态。
- 人在看板上的操作（`update_ops_task`）：指派负责人和 Agent、暂停、继续、取消、重跑、处理异常。取消和重跑只适用于还没有评审结论的任务（已有结论的放弃走评审改为砍）；重跑把任务放回待领取并清除挂起，已有证据、计算记录和运行记录保留。内容没有变化的操作不写入、不升版本。
- [本机选品工具](agent-tools.md)在同一事务中校验运行记录、权限与任务状态，推进到待评审或报告异常。领取返回运行记录编号，`ops_task_runs.updated_at` 记录续租时间。暂停、改派、重跑等操作会结束旧租约。留、砍、待定等评审结论由人决定。
- #64 复用现有表，未增加迁移。每次缓存命中会写入 `ops_usage` 并关联原证据。采购摘录保留在 `ops_evidence`，成本试算及当时的指标和参数版本保留在 `ops_calculations`。报告各段以 `selection.reportSection` 建议保存，按进入报告阶段时的任务版本区分轮次。
- 新建任务一律进入待领取，选品任务的标题由平台按「来源：值」生成。选品任务的 `input` 为 `{ "source": "category" | "keyword" | "asin", "value": "…" }`，ASIN 须为 10 位字母或数字并转为大写。
- 看板卡片的「P2 待判定」统计该任务下 `kind = 'selection.p2Review'` 且未处理的建议，由 #60 / #67 写入。
- 新建前的次数预估读参数表 `selection.quotaEstimate`，键为 `category` / `keyword` / `asin`，取当天已生效的版本；缺失、过期或冲突时不估算并显示原因。参数由负责人维护，平台不内置默认值。
- 每次状态或挂起变化都在同一事务里写审计，记录前后内容。团队实时推送、谁在看哪一条由 #71 实现；本单只在操作后和点「刷新」时重新读取本机数据。

## 选品简化表（schema 17，#67）

schema 17 在一个迁移事务里新增三张表，都带同步列（版本、更新人、更新时间、软删除），每次写入在同一事务里写审计。

- `ops_candidate_checks`：手册六项打勾（`essential` 刚需、`lowPrice` 低价、`niche` 偏冷门、`lightSmall` 轻小、`singleFunction` 功能单一、`imagination` 想象空间），每个候选每项一行，必须有一句理由；由 Agent 写入（`shortlist::set_check`，工具由 #64 接入），内容不变时不写入。
- `ops_candidate_risks`：风险标记，必须引用同一选品任务下的一条证据。级别按标记日当天生效的 `screen_rule/risk_levels` 判断；P2 风险在同一事务里生成一条 `selection.p2Review` 建议（判定单），看板的「P2 待判定」由此计数。
- `ops_rule_overrides`：人对一条当前标红（排除或需人工判断）门槛的放行，必须写理由，理由和放行内容写进审计。`released` 记下放行时看到的门槛明细；之后指标、规则版本或计划发货日期变化使明细不同，放行即失效、门槛重新标红，须撤销后重新判断。风险门槛的放行只覆盖放行时已排除的那几条 P0/P1 风险（记风险行 id），之后新标记的 P0/P1 仍然排除，P2 仍须逐条判定。同一候选同一门槛同时只有一条放行，撤销是软删除并保留审计。
- P2 判定（`decide_ops_p2`）按风险标记的版本加锁，只能由人操作，理由必填：风险须在计划发货日期的参数下为 P2；处理该风险待处理的判定单，最终参数的 `decision` 为 `exclude` / `continueWithConditions` / `needMoreInfo`。没有待处理的判定单时（标记后级别才变成 P2，或上次判为「补资料」）新开一张再处理，风险标记指向最新一张。通用的建议处理（`decide_ops_suggestion`）不接受 P2 判定单。「补资料」后看板不再计入待判定，结论仍是待处理。
- 门槛结论不存表：读取简化表时按「计划发货日期」当天生效的 `screen_rule` 参数，用 `amazon-core` 的选品规则现算，每条明细带参数 ID、版本和生效期。缺指标显示「缺数据」，结论按待处理计。微小市场的财务门槛和成本列要等成本引擎（#59），在此之前显示待处理和「未计算」。
- 简化表读取的 `ops_metrics` 指标名（Agent 按此写入；`price` 和 `core_keyword_cpc` 的单位须为 `USD` 或留空，其他单位视为数据有误；界面显示写入时记录的单位）：`purchase_price`、`monthly_units`、`price`、`weight`、`length` / `width` / `height`、`top100_monthly_units`、`rank5_monthly_units`、`listing_top3_units` / `listing_top100_units`、`brand_top3_units` / `brand_top100_units`、`seller_top3_units` / `seller_top100_units`、`core_keyword_cpc`、`amazon_retail_top5`、`amazon_basics_in_head`（0/1）、`vc_in_head`。
- 「载入 V1.1 默认规则」（`load_ops_default_rules`）只能由人操作：把 `default_screen_rules` 的各键以「已生效」、自当天起长期有效写入参数表，确认人为本机用户，只补参数表里还没有（或都已作废）的键；之后按生效期修改。

## 备份与回退

在 #71 团队同步上线之前，本机是这些数据唯一的一份，因此随数据库纳入完整备份；「加载数据库文件」和恢复也会整体替换它们。旧版本应用会拒绝打开更高的 schema（12、16、17），回退需恢复升级前的完整备份。
