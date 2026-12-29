# Issue #67 选品简化表验收

验证范围为选品简化表、市场与竞争硬门槛、风险判定和报告入口。使用合成数据。费率和报价只用于验证计算及显示，生产对账见 [#59](issue59.md)。

## 复核步骤

1. 用隔离的空库启动客户端，进入「亚马逊运营 → 选品简化表」。没有候选时确认有空状态和刷新入口。
2. 从 [Agent 工具测试](../../src-tauri/amazon-ops/src/tests/tool_contracts/shortlist_flow.rs) 使用的提交路径写入合成证据、手册六项、风险标记与采购摘录。按[成本样本](../../src-tauri/amazon-ops/src/tests/fixtures/agent_cost.json)配置生效参数。确认主表和门槛表能各自横向滚动，窗口没有额外横向滚动。
3. 检查淡旺两季的九项结果。切换渠道、日销和发货日，核对过期边界以及缺少方案的候选。用 Enter 打开数字出处，核对两种来源、取数时间、Agent、公式与参数版本。按 Escape 检查焦点。
4. 在「判定与放行」尝试空提交，将 P2 判为补资料，再补判有条件继续。核对看板计数和报告工具的拒绝结果。尝试空理由放行、填写理由放行和撤销，再检查 P0 的负责人确认与审计。
5. 在隔离库模拟读取失败。首次失败应提供重试，刷新失败应保留旧表并禁用判定和放行。恢复后重试并检查数据库完整性。

## 2026-12-14 的早期构建

早期 macOS 验证发现并修正日期栏过窄及长结论不折行。以下截图仅记录当时的规则载入和布局，不能证明之后接入的成本与风险流程。

截图：[规则参数不可用](issue67/desktop-rules-unavailable-light-1280.jpg)、[载入确认](issue67/desktop-load-defaults-confirm-light.jpg)、[主表](issue67/desktop-main-table-light-1280.jpg)、[硬门槛表（折行修复前）](issue67/desktop-gates-light-1280-before-wrap-fix.jpg)。\n
