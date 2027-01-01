<div align="center">
  <img src="./docs/assets/tradequill-brand-mark.svg" width="132" alt="TradeQuill 图标">

  <h1>TradeQuill</h1>

  <p>
    本地优先的个人外贸桌面工作台，面向 Windows 和 macOS。<br>
    逐步整理客户资料、业务跟进和本地数据。
  </p>

  <p>
    <a href="#当前范围">当前范围</a> ·
    <a href="#开发环境">快速开始</a> ·
    <a href="#项目结构">项目结构</a> ·
    <a href="#本地数据">本地数据</a> ·
    <a href="#安全与扩展边界">安全</a> ·
    <a href="DESIGN.md">设计文档</a> ·
    <a href="CONTRIBUTING.md">参与贡献</a> ·
    <a href="CHANGELOG.md">更新日志</a> ·
    <a href="#许可证">许可证</a>
  </p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/LICENSE-APACHE%202.0-06b6d4?style=for-the-badge&amp;labelColor=525252" alt="许可证：Apache 2.0"></a>
    <img src="https://img.shields.io/badge/VERSION-0.3.0-0284c7?style=for-the-badge&amp;labelColor=525252" alt="版本：0.3.0">
    <img src="https://img.shields.io/badge/STATUS-IN%20DEVELOPMENT-16a34a?style=for-the-badge&amp;labelColor=525252" alt="状态：开发中">
  </p>
  <p>
    <img src="https://img.shields.io/badge/DESKTOP-macOS%20%7C%20Windows-a3aab8?style=for-the-badge&amp;labelColor=525252" alt="桌面平台：macOS 和 Windows">
    <img src="https://img.shields.io/badge/STACK-Tauri%20%7C%20React-06b6d4?style=for-the-badge&amp;labelColor=525252" alt="技术栈：Tauri 和 React">
    <img src="https://img.shields.io/badge/DATA-Local%20%7C%20SQLite-6366f1?style=for-the-badge&amp;labelColor=525252" alt="数据：本地 SQLite">
  </p>

  <p>
    <strong>简体中文</strong> · <a href="README.en.md"><code>English</code></a>
  </p>
</div>

## 当前范围

[下载 v0.3.0](https://github.com/Bald-M/TradeQuill/releases/tag/v0.3.0) · [变更记录](CHANGELOG.md) · [验收记录](docs/validation.md)

### 本地业务

TradeQuill 支持客户档案、询盘归档与四维组合筛选、报价和样品进度历史，以及跟进日历、今日和逾期待办。应用运行时每天检查到期提醒，系统通知关闭或权限不明确时会在待办旁提示。完全退出后不在后台发送提醒。详见[客户与跟进工作流](docs/customer-workflow.md)。

[产品档案与知识库](docs/catalog-workflow.md)可维护产品参数、MOQ 和交期，录入文本与 FAQ，预览导入 TXT、Markdown 和含文本的 PDF，并在本机检索和管理版本。供应商、结构化报价与 PDF、订单、成本利润和期间统计共用产品档案。详见[交易业务工作流](docs/commerce-workflow.md)。

数据管理支持创建、校验完整备份和整体恢复。升级前请先创建并校验备份。业务数据保存在本机，无需数据库服务器，个人业务数据不自动同步。应用无遥测，不加载远程字体。客户、订单等业务表格的 CSV / Excel 导入导出尚未实现。

### 可选的 AI 与公开搜索

在[设置](docs/ai-settings.md)中分别配置 DeepSeek、ChatGPT（OpenAI）、Claude（Anthropic），选择模型并测试连接。Brave Search 单独启用，连接测试只发送固定的公开查询。服务默认关闭，密钥由系统凭据存储保管。连接远端服务可能产生费用。设置页按模型统计本月用量，按你填写的单价估算费用，以厂商账单为准。可设每月上限，剩余额度不够时不发送新请求。

- [线索智搜](docs/lead-search.md)按产品、国家、买家类型生成可编辑的查询，也可让模型先整理条件。确认查询后，公开搜索结果按网站归组并与客户查重。确认企业名称后，可加入本地线索池。
- [线索评估](docs/lead-evaluation.md)依据人工核实并补充的来源，分别显示匹配度和证据充分度。模型可列出带原文摘录的核实要点，由人复核、确定优先级并确认是否转为客户。
- [知识问答](docs/knowledge-answers.md)支持本地取材和人工编辑。可审阅并发送选定片段，生成模型预览，再编辑并保存。事实摘录逐项引用所选原文，模型解释和差异提示需人工核对。
- [竞品对比](docs/competitor-analysis.md)逐格记录来源，由平台判断价格口径是否可比。可让模型基于已保存的单元格起草带引用的差异建议。线索和竞品搜索结果均不保存，不能用作证据。可单独启用[网页读取](docs/validation/issue25-page-reading.md)，按用户指定的网址读取一个公开 HTTPS 网页并引用原文。读取请求不携带报告、客户资料、Cookie 或凭据。
- [沟通分析](docs/conversation-analysis.md)可发送用户确认的对话、补充背景和选定的询盘。客户诉求和已确认条件逐项引用对话或已发送的询盘原文，待澄清问题另列。分析内容不另存到本机。[AI 对话](docs/ai-settings.md#ai-对话的数据流)支持多轮提问、流式显示、停止、重新生成和复制。默认只发送输入内容和本会话历史，会话记录保存在本机。[附带选定的任务或候选](docs/ai-settings.md#附带任务或候选)后，由平台工具取数和试算，回复里的数字可查出处，对不上的标「未核实」。

真实 Brave 智搜转客户流程、部分服务故障与离线场景，以及 Windows 知识问答和竞品分析界面仍待专项验收（#128、#129、#130）。

### 选品任务与外部 Agent

亚马逊运营侧栏的[任务看板](docs/amazon-ops-storage.md)支持新建、指派、筛选、暂停和重跑任务，查看状态、异常和最近更新。状态变化写入本机审计日志。新任务从「待领取」开始，接入的 Agent 可按说明书推进到待评审。团队实时同步尚未接入。

同一页的[流程任务](docs/workflow-events.md)按规则把事件变成任务，每个任务都能查到来自哪个事件。图片和文案都完成后自动生成一个汇总任务，没完成时列出原因。同一事件重复投递不会多建任务，写入中断的事件在下次打开应用时继续处理。目前只能回放合成样例，真实的定时和消息来源尚未接入。

在[选品简化表](docs/validation/issue67.md)选择已有候选的任务，按计划发货日比较淡旺季成本，也可以临时改头程渠道和目标日销。点数字查看采集记录和参数版本。报价过期会标黄，缺少方案、费率或原始数据时可点「未计算」查看原因。硬门槛表支持逐项判定 P2 和填写理由放行标红项。待判定或待补资料的 P2 会阻止任务进入报告。

任务进入待评审后，平台为每个未被风险规则排除的候选产品生成一版[选品报告](docs/selection-report.md)，包含产品、成本、需求与竞争、生命周期、专利和评论六部分。数字由平台计算，可点开查看出处，也可以对比两个版本。参与评审的人各自打分和写意见，姓名自填且只存本机。负责人给出留、砍或待定，选「留」后自动生成定款前排雷清单。清单完成后，在报告里选 3–7 个对标竞品定款，平台同时核对「补货计划」页保存的首批方案。没有方案、方案已过期或超过资金上限时不能定款。

[物流费率库](docs/logistics-rates.md)支持导入货代 Excel、图片、PDF 或粘贴报价原文，也可维护 FBA 配送和月度仓储费。原件随待确认记录保存在本机，绑定的负责人核对后才参与计算。提取出的文字也可以[交给模型识别](docs/logistics-rates.md#用模型识别报价)，数字和日期都要能在原文里找到才会写成待确认草稿。可按发货日预览受影响的选品并重算，原试算保留。团队账号接入前，确认权限绑定当前系统账户的钥匙串。

[商品档案](docs/product-archive.md)按款式和子款登记团队的商品，把厂家款号、店铺 SKU 和可选的 ASIN、FNSKU 关联到子款，保留来源和生效历史。首款产品没有 ASIN 也可以建档。同一店铺重复的 SKU 会被拒绝，不同店铺的同名 SKU 互不影响。可按日期查一个编码当时对应的子款，查不到时列出候选和依据，由人选定。数据只存本机，不读写个人业务的产品和供应商，也不连接亚马逊店铺。

[补货计划](docs/first-batch-plan.md)页目前只测算首批备货方案，动态补货尚未实现。选一个还没定款的候选，平台按证据、已确认的报价和参数比较分 1–4 批发货的方案，列出每批件数、渠道、最晚发出日、单件完整成本和不能定款的原因，画出资金占用曲线，并与一次全部发出对比。件数、起订量、生产天数、定金比例、广告费和日销可以改，留空用默认值。试算不写入记录，保存后可查看所用证据和参数版本。资金上限等规则存为带生效期的参数，应用内暂无编辑页面。上限默认 5 万元，它与公司 7 万元风险上限的关系仍待确认。结果还没有用真实报价验证。

「Agent 与数据源」页可登记 Claude Code、Codex 和 DeepSeek Harness，提供可复制的配置片段。本机 MCP 服务仅监听 `127.0.0.1`。用 `whoami` 核对身份后，可按权限领取选品任务、查询证据、汇总指标、试算成本、提交报价与报告草稿。卖家精灵默认只查缓存。同页保存授权、填写每日和每月上限并明确启用联网后，持有任务租约的 Agent 才能在缓存未命中时通过平台查询美国站数据。启用后，持有效租约的只读 Agent 也能消耗额度。页面按 Agent 显示用量和本机剩余预算。详见 [Agent 接入](docs/agent-access.md)、[工具与任务说明书](docs/agent-tools.md)和[真实类目验收](docs/validation/issue63.md)。列表中的「内置 Agent」是应用自己的身份（#70）。对话附带任务或候选时用它只读调用平台工具，也可以让它在后台[把选品任务做到待评审](docs/agent-tools.md#内置-agent-的后台任务)或识别货代报价，两种后台任务都要先设每月费用上限。

成本和选品规则已用[公开费率与模拟成本](docs/validation/issue59.md)和[两款选品样例](docs/validation/issue60.md)复核。真实产品的采购、物流成本与选品结论仍待人工核对（#208、#209）。请按实际报价和适用日期复核试算结果。

## 开发环境

- Node.js 22.12+（推荐 Node.js 22 LTS）、pnpm 11.19.0。
- Rust stable，包含 rustfmt 和 clippy。
- macOS：Xcode Command Line Tools (`xcode-select --install`)。
- Windows：Microsoft C++ Build Tools（Desktop development with C++）、WebView2。
- 各平台原生构建；在 Windows 上构建 Windows 安装包，在 macOS 上构建 macOS 包。
- 跨平台远端打包需要已登录的 [GitHub CLI](https://cli.github.com/) (`gh auth login`)。

详细依赖见 [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)。

```sh
pnpm install --frozen-lockfile
pnpm desktop:dev
```

`pnpm dev` 仅用于开发时预览界面，会明确提示无法连接桌面数据库。正式产品是 Tauri 桌面应用，不部署网站。

## 常用命令

```sh
pnpm typecheck
pnpm format:check
pnpm build
cargo fmt --manifest-path src-tauri/Cargo.toml --check
pnpm check:rust
pnpm desktop:build
pnpm desktop:build:all
```

`pnpm desktop:build` 在当前平台构建，默认将产物写入 `src-tauri/target/release/bundle/`；显式传入 `--target <目标>` 时，产物位于 `src-tauri/target/<目标>/release/bundle/`。`pnpm desktop:build:all` 会触发 [GitHub Actions 打包工作流](.github/workflows/package.yml)，并行构建 Windows x64、macOS Apple Silicon 和 macOS Intel 安装包；命令会等待工作流完成，再将全部产物下载到 `release/<run-id>/`。当前分支必须已推送到 GitHub。

Windows x64 提供 MSI 和 NSIS 安装包，均未签名。macOS 提供 Apple Silicon 和 Intel 两种 DMG，仅使用临时签名，未经 Developer ID 签名或 Apple 公证。macOS 最低版本配置为 10.14，Apple Silicon 最低为 11.0，未在 10.14 实机上验证。请使用发布页的 `SHA256SUMS.txt` 核对下载文件。应用不提供自动更新。

Tauri 的 Rust 核心与前端 API 固定在 2.11 系列，间接依赖以 `Cargo.lock` 为准。升级时一并验证 Tauri core/runtime/macros/build/codegen/utils，不要单独删除锁文件或只升级其中一个包。

添加 shadcn 组件：

```sh
pnpm exec shadcn add input dialog table
```

## 项目结构

- `src/App.tsx`：桌面导航、首页、业务状态加载与设置。
- `src/components/business/`：客户卡片、询盘/报价/样品表单、跟进待办与日历界面。
- `src/components/catalog/`：产品档案、知识录入预览、版本、本地检索、人工问答草稿与竞品对比界面。
- `src-tauri/src/catalog.rs`：产品和资料校验、受控 PDF 解析、原件副本与版本管理。
- `src/components/ui/`：shadcn 组件源代码，可以按项目需要维护。
- `src/hooks/`：界面状态逻辑。
- `src/lib/workspace.ts` 与 `src/lib/business.ts`：类型明确的 Tauri IPC 边界，浏览器预览不伪造数据库状态。
- `src-tauri/src/storage.rs`：应用目录、SQLite 事务迁移、业务校验和持久化。
- `src-tauri/src/storage/commerce/`：产品、报价、订单、定点计算与统计。
- `src-tauri/src/quote_pdf.rs`：从交易快照生成离线中文/英文 PDF。
- `src-tauri/amazon-ops/`：亚马逊运营的本机存储、审计和 Agent 业务工具。
- `src-tauri/src/lib.rs`：异步桌面命令，磁盘操作在阻塞任务池执行。
- `.github/workflows/package.yml`：Windows/macOS 安装包矩阵构建与产物上传。
- `.github/workflows/release.yml`：推送版本标签后构建安装包、生成校验文件并创建 Release 草稿。
- `scripts/build-desktop-all.mjs`：触发远端打包、等待结果并下载全部产物。
- `docs/bootstrap.md`：本次框架范围与验收方式。

## 本地数据

Tauri 按 `com.tradequill.desktop` 标识确定应用数据目录，设置页显示实际路径：

- macOS：`~/Library/Application Support/com.tradequill.desktop/`。
- Windows：`%APPDATA%/com.tradequill.desktop/`。

目录内包含 `tradequill.sqlite3`、`attachments/`，以及 `safety-backups/`。升级已有数据库、加载数据库文件或从备份恢复前，应用会自动创建安全备份（`.tqbackup` 格式的未加密完整副本，保留最近 3 份）。

**从 v0.2.0 或更早版本升级**前，请先在「数据管理」创建并校验完整备份，预留足够的磁盘空间。首次打开时，业务库升到 schema 25（v0.2.0 为 21，v0.1.0 为 16），Agent 接入库升到版本 5（v0.2.0 为 3，v0.1.0 为 1）。接入库的升级前副本单独保存在 `agent-access-backups/`，不包含在业务备份中。旧版无法直接打开升级后的库。回退前请退出应用并另存当前数据目录，再分别使用兼容的升级前副本。旧副本不含升级后的新增记录。请勿手动调低数据库版本号。详见[备份与恢复](docs/backup-restore.md)。

业务库保留客户、询盘、报价、样品进度、跟进任务和每日提醒去重记录，包含产品档案、轻量知识库、供应商、报价版本、订单及成本历史，并追加独立保存的问答与引用快照、竞品对比报告，以及线索池、线索评估、人工复核、模型核实要点与客户关联；读取的网页正文快照也保存在本机；线索和竞品的公开搜索结果不保存（schema 14 删除了之前保存的搜索结果并覆写其占用的空间；升级前已有的备份文件仍含旧结果，需要时自行删除）。AI 对话的会话与消息（schema 15 新增）也保存在本机。schema 16 为选品任务增加挂起与指定 Agent 字段。schema 17 增加物流费率、原件与负责人凭据引用。schema 18 新增候选产品的手册六项、风险标记和门槛放行记录。[schema 19 和 20](docs/adr/0001-sqlite-keys-and-relations.md) 统一本机自增主键，保留原有业务编号，由应用在事务中检查关联。schema 21 将新联网查询的用量记到发起请求的那次运行。schema 22 新增运营事件和任务来源两张表。schema 23 新增商品档案的店铺、厂家、款式、子款和编码映射。schema 24 为 AI 对话增加附带的任务资料、数字核对结果和工具调用记录，并保存附到任务的消息副本。schema 25 新增选品报告版本、评审、结论、排雷清单与定款记录。任务看板、物流费率库、选品简化表、选品报告、商品档案和补货计划使用[运营本机存储](docs/amazon-ops-storage.md)。

知识资料原件、解析文本与版本保存在 SQLite 中，未改变的内容由版本共享引用，元数据修订不重复占用内容容量；资料删除只清除无引用内容。存储、迁移与回退规则见 [内容复用方案](docs/knowledge-content-storage.md)。迁移通过事务和 `PRAGMA user_version` 控制；高于当前支持版本的数据会被拒绝，不做降级覆盖。再次启动不会清空数据。当前数据库没有应用层加密。

主题偏好存于本机 WebView localStorage，不纳入备份；业务数据只经 Rust 访问 SQLite。完整备份使用 `.tqbackup`，包含数据库和 `attachments/`，覆盖客户、交易、资料原件、版本与提醒去重记录，不包含系统钥匙串中的密钥。CSV / Excel 导出不能替代完整备份。

在「数据管理」中：

- **创建备份**：通过系统保存对话框选择应用数据目录之外的位置，完成写入和校验后显示文件名、大小、schema 与创建时间。备份不加密，包含全部客户与业务资料，请存放在可信位置。
- **校验备份文件**：选择 `.tqbackup`，检查完整性、清单与数据库版本；只读校验，不替换本机数据。
- **从备份恢复**：先查看创建时间、来源平台、版本及备份与当前数据数量。确认「替换为此备份」后，先生成并校验安全备份，再整体替换本机数据库与附件；不合并数据。低版本在暂存副本升级，高版本拒绝并提示升级应用。取消选择或确认不会替换数据。

备份操作期间暂停业务导航与编辑入口；恢复成功后重新连接并刷新各工作区，无需重启。若恢复成功但读取失败，只重试连接，无需再次恢复。失败原因与 Rust 返回的安全备份文件名会保留在界面。设置页显示实际安全备份目录、上次中断提示与 `.restore-previous/` 遗留副本；遗留副本只在明确确认后清理。安全备份保留最近 3 份，不提供定时备份或加密。操作边界见 [实施规格](docs/backup-restore.md)，实际平台证据与未完成项见 [验收记录](docs/validation.md)。

交出数据的一方先完全退出 TradeQuill，再把 `tradequill.sqlite3` 复制到项目根目录或 NAS，避免复制到写了一半的文件。接收方在设置页「加载数据库文件」选择这个文件。应用先把所选文件按字节复制到本机暂存目录（旁边有未完成的 `-journal`/`-wal` 写入记录时拒绝），只在本机副本上校验完整性、TradeQuill 标识和 schema 版本并迁移，然后先为本机数据生成并校验安全备份，再用带恢复日志的改名替换本机数据库和附件目录；替换失败时回滚到原数据；若回滚未完成，会停止数据访问并提示重启恢复。替换中途退出的话下次启动自动回滚并提示。加载和重新连接期间暂停业务导航，并发业务命令会提示稍后重试。请选择应用数据目录之外的数据库副本。所选文件不会被修改，也不会自动同步；对方之后的改动需要重新加载。

## 安全与扩展边界

生产 CSP 只允许本地资源和 Tauri IPC，未授予前端任意文件访问或 SQL 执行权限。后续增加业务模块时，用明确的 Rust 命令暴露能力，不向界面暴露任意 SQL 或任意路径读写。

项目托管于 [Bald-M/TRADEQUILL](https://github.com/Bald-M/TRADEQUILL)，配置了双平台检查与安装包构建工作流。Windows 仍待专项验收知识库导入与 PDF 处理（#134）、客户与报价订单及统一控件（#135）、低空间下的恢复与替换中断回滚（#136）。

## 参与贡献

开发流程、检查要求和问题反馈方式见 [贡献指南](CONTRIBUTING.md)。

## 许可证

本项目基于 [Apache License 2.0](LICENSE) 许可。
