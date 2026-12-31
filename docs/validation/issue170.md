# Issue #170 商品档案验收

验证范围为商品档案页面、编码映射和编码查询。全部使用合成数据，未连接亚马逊店铺、团队服务器或外部模型。操作与限制见[商品档案](../product-archive.md)，表结构见[运营本机存储](../amazon-ops-storage.md#商品档案schema-23170)。

原生桌面验收尚未完成，清单见[待协调者实测](#待协调者实测)。

## 验收条件与测试

界面测试使用模拟 IPC，编码规则测试使用内存 SQLite，迁移和备份测试使用临时目录里的数据库文件。

| 验收条件                                 | [界面测试](../../src/components/amazon/products/ProductArchive.test.tsx)                                                                                                                                                 | Rust 测试                                                                                                                                                                                                                                                                                                                                                                                            |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 首款没有 ASIN 也可建档，不同规格分别绑定 | `archives a first product without an ASIN and binds each variant separately`<br>`binds a factory article with its spec and lists it under the variant`                                                                   | [products.rs](../../src-tauri/amazon-ops/src/tests/products.rs)：`first_style_without_asin_binds_each_spec_separately`、`a_style_holds_each_spec_once`、`later_asin_keeps_the_period_without_asin`                                                                                                                                                                                                   |
| 同店同 SKU 冲突阻止自动归并              | `blocks a SKU already used in the same store and opens the existing mapping through the guard`                                                                                                                           | products.rs：`same_store_same_sku_is_blocked_and_other_store_is_isolated`、`open_index_blocks_a_direct_duplicate_insert`、`same_store_asin_or_fnsku_cannot_point_to_two_variants`、`skus_sharing_a_listing_move_one_by_one`、`codes_that_only_look_the_same_are_rejected`                                                                                                                            |
| 跨店同名保持隔离                         | `keeps the same SKU in another store as a separate mapping`                                                                                                                                                              | 同上                                                                                                                                                                                                                                                                                                                                                                                                 |
| 更正后可还原旧订单所用映射               | `corrects from today, requires a reason and keeps the old mapping in the history`<br>`lists the earlier history of the same code that a correction changes`<br>`looks up the mapping of a past date and opens its style` | products.rs：`correction_keeps_old_dates_and_old_row`、`corrections_can_start_on_or_before_the_old_start`、`correction_reaches_back_over_earlier_corrections`、`factory_correction_reaches_back_over_earlier_corrections`、`failed_correction_rolls_back_the_closed_row`<br>按映射编号在列表里找到款式：`styles_are_paged_and_searched_by_any_code`                                                  |
| 个人产品和供应商表不变                   | 无，页面只调用商品档案的九个接口                                                                                                                                                                                         | [commerce.rs](../../src-tauri/src/storage/tests/commerce.rs)：`product_archive_does_not_touch_private_products_or_suppliers`                                                                                                                                                                                                                                                                         |
| 迁移回滚、重启保留数据、拒绝高版本库     | 无                                                                                                                                                                                                                       | [schema_23.rs](../../src-tauri/src/storage/tests/schema_23.rs)：`product_tables_are_added_atomically_and_existing_data_is_kept`、`workflow_data_is_kept_and_continues_after_product_tables_are_added`、`every_starting_point_reaches_the_same_ops_schema`、`product_mappings_survive_restart_backup_and_restore`<br>[tests.rs](../../src-tauri/src/storage/tests.rs)：`refuses_to_open_newer_schema` |

## 已执行的检查

### 合并 #168 之后

2026-12-31 合并 #168 到提交 `7d72949`，商品档案的迁移由 schema 22 改为 23，排在事件与流程任务之后。代码为提交 `aa61d09`，之后只改了文档。环境与合并之前相同。

- `cargo test --manifest-path src-tauri/Cargo.toml --locked --workspace` 通过 674 项，包括上表列出的全部 Rust 用例。`amazon-ops` 有 166 项，其中商品档案 38 项、事件与流程任务 21 项。另有 3 项原本就默认跳过。
- `cargo fmt --manifest-path src-tauri/Cargo.toml --all --check` 通过，`cargo clippy --manifest-path src-tauri/Cargo.toml --locked --workspace --all-targets -- -D warnings` 没有警告。
- `pnpm typecheck`、`pnpm format:check` 通过。前端全量测试用 3 个 worker、按默认时限运行，41 个文件共 514 项全部通过，其中商品档案页面 40 项、流程任务 52 项。
- 升级测试从 v0.2.0 的 schema 21、schema 22 和全新安装三种起点得到相同的运营表结构。schema 22 的库由 #168 的迁移和业务函数生成，含已汇总的流程、失败的任务和未处理的事件。从 21 或 22 升级时让最后一张表创建失败，库文件逐字节不变，重试后旧数据保留，未处理的事件可以接着处理。
- 临时改坏迁移代码 4 处，每处都有测试失败：版本已是 22 时跳过 23，商品档案的关联提前到 22 检查，22 和 23 分两次提交，两级对调顺序。这一项在提交 `24f3154` 的代码上运行，没有重跑，此后迁移代码和用到的测试没有变化。

没有在本机重跑 `pnpm build`、界面检查和 Windows 测试。两个平台的完整检查以 PR 的检查为准。

### 合并 #168 之前

当时商品档案的迁移是 schema 22。下面的数量不含 #168 的测试，也不含上表 `schema_23.rs` 里新增的 `workflow_data_is_kept_and_continues_after_product_tables_are_added` 和 `every_starting_point_reaches_the_same_ops_schema`。

2026-12-31，macOS 15.2（Apple Silicon），Node.js 22.22.2，pnpm 11.19.0，Rust 1.98.0。代码为提交 `1457bfe`，之后只改了文档。

- `pnpm format:check`、`pnpm typecheck` 和 `cargo fmt --manifest-path src-tauri/Cargo.toml --all --check` 通过，`cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings` 没有警告。
- 本机前端全量测试 40 个文件共 447 项，其中商品档案页面 40 项。当时负载很高，有 5 项超过 5 秒时限，都不在商品档案。这 5 个文件单独重跑，86 项全部通过。
- GitHub Actions 的完整检查（[运行 52934663032](https://github.com/Bald-M/TradeQuill/actions/runs/52934663032)）在 macOS 和 Windows 上都通过，包括 `pnpm build`、前端测试、Clippy、Rust 测试和 `pnpm tauri build --no-bundle`。两个平台的前端测试都是 447 项。Rust 测试 macOS 633 项、Windows 624 项，差别是只在单个平台编译的用例，上表列出的 Rust 用例两边都执行了。其中 `amazon-ops` 145 项，包括商品档案 38 项，`json_matches_the_desktop_contract` 核对桌面接口的字段。另有 3 项原本就默认跳过，需要外部模型或系统钥匙串。
- `list_time_follows_every_change_under_a_style` 原来依赖毫秒时钟，偶尔失败。改为先写入固定的旧时间后，单独重复运行 300 次没有失败。
- 审查修复前，在临时副本里改坏 32 处界面代码，每处都有页面测试失败。审查修复后，逐一改回 20 处界面旧写法和 11 处 Rust 旧写法，每处都有对应的测试失败。厂家规格和焦点的修复后，又在独立副本里改坏 9 处查询语句和 9 处界面代码，每处都有测试失败。

下面三项用模拟数据检查界面，不代表桌面验收。前两项在提交 `f5482f8` 及之前进行，之后没有重做：

- 审查修复前，在浏览器里以 900 × 600（浅色、深色）和 1440 × 900（浅色）看过款式列表、详情和编码历史，关联、更正、停用表单，冲突和未保存提示，店铺与厂家，编码查询和候选，以及空档案、首次读取失败、保存成功但刷新失败，没有横向溢出。选择框和提交查询用键盘操作。
- 审查修复后，在 macOS 的 WKWebView 测试窗口（900 × 600）里用同一组脚本对比修复前后。编码冲突连续保存 160 次，接口延迟 1–30 毫秒：修复前有 8 次焦点落到页面开头，修复后每次都到 SKU 字段。修复后，翻页和刷新时焦点留在按钮上，改名进入输入框并在完成后回到按钮，另一张卡片未保存的输入保留，200 字的连续名称不再撑出卡片。更正影响、查询结果和刷新失败看过浅色和深色。
- 焦点修复后，在同样的 WKWebView 测试窗口里用同一组脚本对比提交 `b2e609a` 和 `1457bfe`。修复前，改名还在保存或刷新时把焦点移到另一张卡片，完成后焦点被拉回「改名」按钮，接着输入的内容进不了输入框；款式刷新和读取其他款式时，焦点同样会被移走。修复后，焦点和输入都留在用户所在的位置。没有移动焦点时，取消或保存改名、添加店铺、保存子款和选择其他款式之后，焦点去向与修复前相同。

### 依据顺序和焦点再次修复之后

上面的检查做完后又修了两处代码，下面是修复后的结果。2026-12-31，环境与上面相同。代码为提交 `69399c5`，之后只改了文档。

- 本机只运行受影响的检查，全部通过：商品档案的 Rust 测试 40 项、`product_commands` 1 项，上面列出的格式、类型和 Clippy 检查，以及前端全量测试 40 个文件共 450 项，其中商品档案页面 43 项。
- 没有在这个提交上跑完双平台的完整检查。合并 #168 之后的完整检查见 PR。
- 按[依据的排列规则](../product-archive.md#编码查询)另写一份模型，用随机的关联、更正和停用历史对比厂家款号的查询语句，167353 次查询全部一致。
- 在独立副本里改坏 17 处查询语句和 7 处界面代码，每处都有测试失败。
- 在同样的 WKWebView 测试窗口里，用真实按键和鼠标点击对比提交 `1457bfe` 和 `69399c5`。店铺改名或添加被拒绝前，已经到厂家卡片输入：修复前，接着输入的字符和回车进了店铺表单，存成错误的名称；修复后，都留在厂家卡片。两张卡片都有未保存的输入、选「保存后离开」被拒绝时，从左侧导航和另一张卡片的「取消」离开各试 9 次，焦点每次都到店铺名称，与修复前相同。没有用读屏软件听过错误播报。

## 待协调者实测

在 macOS（WKWebView）和 Windows（WebView2）的原生应用中各做一遍，使用独立的应用数据目录和合成数据。

正常路径：

- [ ] 空库显示「还没有款式」。添加两个店铺和一个厂家，新建一个款式和红、蓝两个子款。
- [ ] 不填 ASIN，为两个子款分别关联店铺 SKU 和带规格的厂家款号，生效日期选几天前。
- [ ] 在第二个店铺关联同名 SKU，两条映射都保留。
- [ ] 当天更正红色子款的 SKU，补上 ASIN。编码历史同时列出两条映射，映射编号不同。
- [ ] 查询更正前一天，得到原映射。查询更正当天，得到新映射。
- [ ] 再更正一次，选更早的生效日期。保存前列出会缩短或作废的历史，保存后按日期查到更正后的归属。
- [ ] 在商品列表用已结束映射的编号筛选，找到它所在的款式。
- [ ] 停用一个 SKU，再重新关联。
- [ ] 查询没有登记的编码，选择候选后只填入表单，保存后才关联。
- [ ] 同一厂家款号的两个规格都停用后，查询其中一个规格，规格相同的依据排在前面，另一个规格的依据写出它的规格。
- [ ] 其中一个规格重新关联后，再查另一个规格，重新关联的规格写成「厂家规格是…」，不写已停用。

异常路径：

- [ ] 在同一店铺重复关联同一个 SKU，保存被拒绝，输入保留，可打开现有映射。
- [ ] 款式编号、子款编号、店铺名称或同款规格重复时，提示显示在对应位置。
- [ ] 连续几次保存被拒绝，每次焦点都到出错的字段，且在窗口内。
- [ ] 查询时填写与登记不同的 ASIN，结果显示登记的 ASIN 并提示核对。
- [ ] 表单未保存时切换分区或页面，先询问是否离开。
- [ ] 店铺和厂家都有未保存的输入时，保存其中一张，另一张的输入保留。
- [ ] 改名保存后马上到另一张卡片输入，刷新完成时焦点和输入都留在那里。
- [ ] 店铺名称重复，保存返回前已经到厂家卡片输入，焦点和输入都留在那里，店铺卡片显示错误。开启 VoiceOver 或讲述人时能听到这个错误。
- [ ] 两张卡片都有未保存的输入，从左侧导航离开并选「保存后离开」，保存被拒绝时焦点到出错的名称。
- [ ] 首次读取失败、刷新失败、保存成功但刷新失败时都能重试，不重复保存。
- [ ] 操作前后，个人业务的产品和供应商内容不变。

升级与恢复：

- [ ] 用 v0.2.0 的库（schema 21）启动，先生成升级前备份，再升到 schema 23，原有数据保留。
- [ ] 用只含 #168 的构建生成 schema 22 的库，回放样例并让一个流程任务失败，再用本版本启动。同样先生成升级前备份再升到 schema 23，流程任务、失败原因和选品任务都保留。
- [ ] 重启后款式、映射和历史保留。完整备份恢复后，映射编号不变。
- [ ] 版本高于当前应用的库被拒绝打开，文件不变。

界面：

- [ ] 900 × 600 和 1280 × 820，浅色和深色，没有横向溢出。
- [ ] 只用键盘完成建档、关联和查询，包括选择框和日期选择。刷新、翻页和改名之后，焦点仍在原来的按钮上。

## 未覆盖范围

- SKU 的长度和大小写规则、FNSKU 的格式、ASIN 的归属规则未对照 Seller Central 核实。
- 订单、采购和退货尚未接入，没有验证它们保存和读回映射编号。
