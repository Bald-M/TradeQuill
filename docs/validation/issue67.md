# Issue #67 选品简化表验收

验证范围为选品简化表、市场与竞争硬门槛、风险判定和报告入口。使用合成数据。费率和报价只用于验证计算及显示，两款真实产品的人工对账仍在 [#59](issue59.md) 跟进。

## 2026-12-29 桌面验收

产品代码为 [`04c7b88`](https://github.com/Bald-M/TradeQuill/commit/04c7b88e2c6d29f7fc6b7ca5b8dd84ac77720bab)。在 schema 18 的空库中，保留物流费率库初始化的 1 个报价期限参数，另加入 3 个虚构商品、43 条指标、34 个门槛参数、20 个成本参数和两份合成证据。样本经运营模块测试工具写入，故障与历史单场景在隔离库内构造。验收通过桌面页面调用 Rust 业务 IPC，未连接真实店铺、团队服务器或外部模型。

### 成本与门槛

- 计划发货日为 2026-12-29，第一件商品的空运淡季和旺季头程分别为 1.8 和 2.4 CNY，FBA 配送费分别为 4.2 和 4.4 USD。切到 2026-12-30 后，旺季报价到期标黄，淡季仍有结果。另两件商品没有方案，成本列显示「未计算」。
- 空运日销从 2 改为 3，淡季压款估算从 839.2 变为 1258.8 CNY。改用海运后为 1138.8 CNY，日销改为 3.5 后为 1328.6 CNY。输入 0 时提示错误并禁用放行。
- 用 Enter 打开淡季头程出处，核对 `sellersprite · asin_list`、`1688 · price_1688_submit`、取数时间、执行者和 `air/off_peak` 参数。没有混入旺季参数。Escape 关闭后焦点返回原数字。用 Home、End 和 Enter 切换渠道。
- 在应用窗口调用出处摘要和物流试算详情两个 IPC。摘要中的参数引用只含编号、版本、表名、键和有效期起止 6 个字段，额外字段被过滤。构造 `{}`、`[null]` 和缺字段的引用，均返回 `OPS_CALCULATION_UNAVAILABLE`。物流详情仅接受 `cost.estimate`，包含原始输入、引用参数、明细和矩阵。
- P2 空提交显示错误，补资料后可继续判定。按审计记录核对有条件继续、带理由放行和撤销。新增 P1 后原 P0 放行失效，重新放行要同时确认负责人身份和不带电低认证配件条件。负责人身份为本机用户声明，账号权限验证仍属 [#71](https://github.com/Bald-M/TradeQuill/issues/71)。
- 旧 P2 的编号和分类是数字时，必须人工指定同任务候选。保存后重读，候选与人工选择一致。模拟原始编号与终判冲突，界面只提示核对并保留依据入口。报告阻断、已排除候选过滤和分级变化由 [Rust 用例](../../src-tauri/amazon-ops/src/tests/tool_contracts/reports.rs)和[简化表流程测试](../../src-tauri/amazon-ops/src/tests/tool_contracts/shortlist_flow.rs)核对。
- 用独占锁观察加载状态。临时改名隔离库的检查表后，首次读取失败可重试，刷新失败保留上次结果并禁用写操作。恢复表名后成功重试，`foreign_key_check` 无异常，`integrity_check` 返回 `ok`。

### macOS

macOS 15.2（Apple Silicon），Tauri 调试应用与 WKWebView，19 项检查通过。临时应用使用独立标识、数据目录和原生窗口驱动，启动时以测试驱动替代外部 MCP 监听。产品页面、命令、数据库及计算代码与上述版本一致。900 × 600 窗口中网页可视区为 900 × 572，两张表的滚动区各宽 595，横向滚动不撑宽页面。另测 [1280 × 820 的布局](issue67/mac-cost-wide-light.jpg)。

在隔离库中把售价对应的参数引用改为 `[null]`。点开数字，弹窗[显示错误和重试按钮](issue67/mac-trace-failure-light.jpg)。修复引用后，在同一弹窗[重试成功](issue67/mac-trace-retry-light.jpg)，显示 `screen_rule/cpc_price_multiple` 第 1 版，额外字段没有出现在页面中。

另用[物流重算样本](../../src-tauri/amazon-ops/src/tests/tool_contracts/cost.rs)检查「物流费率库 → 变动影响」。两个候选的淡季配送费原为 2.2 和 4.2 USD，选用 2026-05-20 生效的费率后均为 5.2 USD。重算前后分别展开原试算和新试算，核对输入与证据、引用参数、计算明细和完整矩阵，四组内容均与各自的存档一致。原试算保留，记录数从 2 增至 4。

在另一个空库中，默认规则确认框的初始焦点在「取消」。[确认载入](issue67/mac-rules-saved-light.jpg)后生成 34 条互不重复的生效规则和 34 条创建审计。重启后再次确认，界面提示「已有规则，未重复写入」，两项计数均为 34。

[同库重启](issue67/mac-restart-light.jpg)后，页面保留 3 个候选、历史单的有条件继续和 P0/P1 放行。数据库仍有 3 张已处理建议单、1 条有效放行及 134 条审计记录，完整性检查通过。

另用三个隔离副本检查启动兼容性。

- 从先前保留的 schema 16 合成库备份启动，连续执行费率库与简化表两次迁移。再从带有合成报价原件的 schema 17 副本单独升级，旧库按[迁移测试](../../src-tauri/src/storage/tests.rs)移除简化表的三张表构造。[升级后的页面](issue67/mac-migrated-light.jpg)仍能处理历史单。
- 两个旧库各启动两次，均升至 schema 18，各自只生成一份对应原版本的升级前备份。解包核对备份和当前库，两边均有 1 个任务、3 个候选、43 条指标和 1 张待判定历史 P2，附件内容相同。版本 17 的报价原件也逐字节一致。升级后的报价期限参数各有一条。检查两份备份和两个当前库，完整性和外键检查全部通过。
- 将另一份合成库的版本标为 19。首次打开和重试均[提示升级应用](issue67/mac-newer-light.jpg)，数据库文件摘要保持不变，没有生成迁移备份。

| 场景       | macOS 截图                                                                                                                                                                                                       |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 首次打开   | [空状态](issue67/mac-empty-light.jpg)、[加载](issue67/mac-loading-light.jpg)                                                                                                                                     |
| 主表与成本 | [基本信息](issue67/mac-products-light.jpg)、[淡旺季](issue67/mac-cost-light.jpg)、[报价过期](issue67/mac-expired-dark.jpg)、[出处](issue67/mac-source-light.jpg)、[参数版本](issue67/mac-trace-params-light.jpg) |
| 门槛与人审 | [判定入口](issue67/mac-review-dark.jpg)、[空理由拦截](issue67/mac-reason-dark.jpg)、[带理由放行](issue67/mac-released-dark.jpg)、[P0 和 P1 确认](issue67/mac-accessory-dark.jpg)                                 |
| 历史单     | [补选候选](issue67/mac-legacy-light.jpg)、[错链提示](issue67/mac-legacy-conflict-light.jpg)                                                                                                                      |
| 读取失败   | [首次失败](issue67/mac-read-failure-light.jpg)、[刷新失败](issue67/mac-refresh-failure-dark.jpg)                                                                                                                 |

### Windows

[GitHub 托管的 Windows x64 运行记录](https://github.com/Bald-M/TradeQuill/actions/runs/52465529640)使用系统版本 10.0.26100、Tauri 调试应用和 WebView2（Edge 158）。18 项检查通过。构建前比对产品前后端源码及依赖清单，随后在临时副本里用原生窗口驱动替代 MCP 监听。驱动通过测试进程的标准输入输出操作应用内的 WebView2 控件，使用独立应用标识和隔离库。驱动及其调试接口不进入交付版本。

900 × 600 可视区中，主表和门槛表的滚动区均宽 595，内容分别宽 4079 和 1550，页面没有额外横向滚动。核对了两季头程、配送费、换算与报价失效边界，以及键盘操作、人工判定、放行撤销、旧单处理和两种失败后的重试。

| 场景       | Windows 截图                                                                                                                                                                                                                                                               |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 首次打开   | [空状态](issue67/win-empty-light.jpg)、[加载](issue67/win-loading-light.jpg)                                                                                                                                                                                               |
| 主表与成本 | [基本信息](issue67/win-products-light.jpg)、[淡旺季](issue67/win-cost-light.jpg)、[报价过期](issue67/win-expired-dark.jpg)、[出处](issue67/win-source-light.jpg)                                                                                                           |
| 门槛与人审 | [分层和目标](issue67/win-gates-dark.jpg)、[垄断和竞价](issue67/win-competition-dark.jpg)、[判定入口](issue67/win-review-dark.jpg)、[空理由拦截](issue67/win-reason-dark.jpg)、[带理由放行](issue67/win-released-dark.jpg)、[P0 和 P1 确认](issue67/win-accessory-dark.jpg) |
| 历史单     | [补选候选](issue67/win-legacy-light.jpg)、[错链提示](issue67/win-legacy-conflict-light.jpg)                                                                                                                                                                                |
| 读取失败   | [首次失败](issue67/win-read-failure-light.jpg)、[刷新失败](issue67/win-refresh-failure-dark.jpg)                                                                                                                                                                           |

### 本地检查

- Node 22.22.2、pnpm 11.19.0、Rust 1.98.0。`pnpm format:check`、`pnpm build` 通过，Vite 提示主包大于 500 kB。`pnpm test --maxWorkers=1 --reporter=verbose` 通过全部 39 个文件、403 项测试，其中简化表 23 项。较早两轮有报价和知识库用例超时或等待元素失败，降低并发后按原时限复测通过。
- `cargo fmt --manifest-path src-tauri/Cargo.toml --all --check`、`pnpm check:rust` 通过。`cargo test --manifest-path src-tauri/Cargo.toml --locked` 通过 536 项，按项目设置跳过 3 项（Claude Code、真实模型对话、系统钥匙串）。本机开发配置关闭调试符号。
- `pnpm tauri build --no-bundle` 完成 macOS arm64 正式版原生编译，核对可执行文件为 arm64 Mach-O。桌面交互验收使用上述隔离调试版。
- [迁移测试](../../src-tauri/src/storage/tests.rs)覆盖 schema 16 → 17 和 17 → 18 冲突回滚、重试建表、重复启动保留原任务、较高版本拒绝打开，以及升级前备份失败不改原库、并发升级只生成一份备份。回退需使用升级前的完整备份，见[存储说明](../amazon-ops-storage.md#备份与回退)。
- 本次未验证真实商品对账、安装包安装和签名。腾讯文档同步与报告编辑页不在 #67 范围内。

## 复核步骤

1. 用隔离的空库启动客户端，进入「亚马逊运营 → 选品简化表」。没有候选时确认有空状态、刷新和载入默认规则的入口。首次提交含风险的样本前由人确认规则。
2. 从 [Agent 工具测试](../../src-tauri/amazon-ops/src/tests/tool_contracts/shortlist_flow.rs) 使用的提交路径写入合成证据、手册六项、风险标记与采购摘录。确认主表和门槛表能各自横向滚动，窗口没有额外横向滚动。
   - 首件样本 `B0TEST0001` 原始标题为「烘焙工具」，中文名为「硅胶烘焙垫」。主表、数字的无障碍名称、出处与放行确认均使用中文名。其售价为 12.39 USD，采购价为 7.99 CNY，重量为 120.5 g，尺寸为 18 × 12 × 2 cm。
   - 沿用[成本样本](../../src-tauri/amazon-ops/src/tests/fixtures/agent_cost.json)中的数值，成本参数自 2026-01-01 生效。`air/peak` 截至 2026-12-30，其余成本参数截至 2027-03-01，均不含截止日。将 `storage_monthly.standard` 中的两个月份改为 2026-12 和 2027-01，对应每立方英尺 0.70 和 0.75 USD。
3. 检查淡旺两季的九项结果。切换渠道、日销和发货日，核对过期边界以及缺少方案的候选。用 Enter 打开数字出处，核对两种来源、取数时间、Agent、公式与参数版本。按 Escape 检查焦点。
4. 在「判定与放行」尝试空提交，将 P2 判为补资料，再补判有条件继续。核对看板计数和报告工具的拒绝结果。尝试空理由放行、填写理由放行和撤销，再检查 P0 的负责人确认、P1 的不带电低认证配件确认与审计。
5. 在隔离库模拟读取失败。首次失败应提供重试，刷新失败应保留旧表并禁用判定和放行。恢复后重试并检查数据库完整性。

## 2026-12-14 的早期构建

早期 macOS 验证发现并修正日期栏过窄及长结论不折行。以下截图仅记录当时的规则载入和布局，不能证明之后接入的成本与风险流程。

早期截图包括[规则参数不可用](issue67/desktop-rules-unavailable-light-1280.jpg)、[载入确认](issue67/desktop-load-defaults-confirm-light.jpg)、[主表](issue67/desktop-main-table-light-1280.jpg)、[硬门槛表（折行修复前）](issue67/desktop-gates-light-1280-before-wrap-fix.jpg)。
