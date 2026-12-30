# Issue #170 商品档案验收

验证范围为商品档案页面、编码映射和编码查询。全部使用合成数据，未连接亚马逊店铺、团队服务器或外部模型。操作与限制见[商品档案](../product-archive.md)，表结构见[运营本机存储](../amazon-ops-storage.md#商品档案schema-22170)。

原生桌面验收尚未进行，清单见[待协调者实测](#待协调者实测)。

## 验收条件与测试

界面测试使用模拟 IPC，编码规则测试使用内存 SQLite，迁移和备份测试使用临时目录里的数据库文件。

| 验收条件                                 | [界面测试](../../src/components/amazon/products/ProductArchive.test.tsx)                                                                               | Rust 测试                                                                                                                                                                                                                                                                  |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 首款没有 ASIN 也可建档，不同规格分别绑定 | `archives a first product without an ASIN and binds each variant separately`<br>`binds a factory article with its spec and lists it under the variant` | [products.rs](../../src-tauri/amazon-ops/src/tests/products.rs)：`first_style_without_asin_binds_each_spec_separately`、`a_style_holds_each_spec_once`、`later_asin_keeps_the_period_without_asin`                                                                         |
| 同店同 SKU 冲突阻止自动归并              | `blocks a SKU already used in the same store and opens the existing mapping through the guard`                                                         | products.rs：`same_store_same_sku_is_blocked_and_other_store_is_isolated`、`open_index_blocks_a_direct_duplicate_insert`                                                                                                                                                   |
| 跨店同名保持隔离                         | `keeps the same SKU in another store as a separate mapping`                                                                                            | 同上                                                                                                                                                                                                                                                                       |
| 更正后可还原旧订单所用映射               | `corrects from today, requires a reason and keeps the old mapping in the history`<br>`looks up the mapping of a past date and opens its style`         | products.rs：`correction_keeps_old_dates_and_old_row`、`corrections_can_start_on_or_before_the_old_start`、`failed_correction_rolls_back_the_closed_row`                                                                                                                   |
| 个人产品和供应商表不变                   | 无，页面只调用商品档案的九个接口                                                                                                                       | [commerce.rs](../../src-tauri/src/storage/tests/commerce.rs)：`product_archive_does_not_touch_private_products_or_suppliers`                                                                                                                                               |
| 迁移回滚、重启保留数据、拒绝高版本库     | 无                                                                                                                                                     | [schema_22.rs](../../src-tauri/src/storage/tests/schema_22.rs)：`product_tables_are_added_atomically_and_existing_data_is_kept`、`product_mappings_survive_restart_backup_and_restore`<br>[tests.rs](../../src-tauri/src/storage/tests.rs)：`refuses_to_open_newer_schema` |

## 已执行的检查

2026-12-31，macOS 15.2（Apple Silicon），Node.js 22.22.2，pnpm 11.19.0。

- `pnpm format:check`、`pnpm typecheck` 和 `pnpm build` 通过。Vite 提示主包大于 500 kB。
- `pnpm test --maxWorkers=4` 通过 40 个文件共 432 项，其中商品档案页面 25 项。
- `cargo test --manifest-path src-tauri/Cargo.toml --locked -p amazon-ops tests::products` 通过 25 项，其中 `json_matches_the_desktop_contract` 核对桌面接口的字段。
- 在临时副本里改坏 32 处界面代码，每处都有页面测试失败。
- 在浏览器中用模拟数据检查布局，不代表桌面验收。窗口为 900 × 600（浅色、深色）和 1440 × 900（浅色），页面没有横向溢出。看过款式列表、详情和编码历史，关联、更正、停用表单，冲突和未保存提示，店铺与厂家，编码查询和候选，以及空档案、首次读取失败、保存成功但刷新失败。选择框和提交查询用键盘操作。

上表中 commerce.rs、schema_22.rs 和 tests.rs 的用例，以及完整 Rust 测试、`cargo fmt` 和 Clippy，结果待最终提交后补记。

## 待协调者实测

在 macOS（WKWebView）和 Windows（WebView2）的原生应用中各做一遍，使用独立的应用数据目录和合成数据。

正常路径：

- [ ] 空库显示「还没有款式」。添加两个店铺和一个厂家，新建一个款式和红、蓝两个子款。
- [ ] 不填 ASIN，为两个子款分别关联店铺 SKU 和带规格的厂家款号，生效日期选几天前。
- [ ] 在第二个店铺关联同名 SKU，两条映射都保留。
- [ ] 当天更正红色子款的 SKU，补上 ASIN。编码历史同时列出两条映射，映射编号不同。
- [ ] 查询更正前一天，得到原映射。查询更正当天，得到新映射。
- [ ] 停用一个 SKU，再重新关联。
- [ ] 查询没有登记的编码，选择候选后只填入表单，保存后才关联。

异常路径：

- [ ] 在同一店铺重复关联同一个 SKU，保存被拒绝，输入保留，可打开现有映射。
- [ ] 款式编号、子款编号、店铺名称或同款规格重复时，提示显示在对应位置。
- [ ] 表单未保存时切换分区或页面，先询问是否离开。
- [ ] 首次读取失败、刷新失败、保存成功但刷新失败时都能重试，不重复保存。
- [ ] 操作前后，个人业务的产品和供应商内容不变。

升级与恢复：

- [ ] 用 schema 21 的库启动，先生成升级前备份，再升到 schema 22，原有数据保留。
- [ ] 重启后款式、映射和历史保留。完整备份恢复后，映射编号不变。
- [ ] 版本高于当前应用的库被拒绝打开，文件不变。

界面：

- [ ] 900 × 600 和 1280 × 820，浅色和深色，没有横向溢出。
- [ ] 只用键盘完成建档、关联和查询，包括选择框和日期选择。

## 未覆盖范围

- SKU 的长度和大小写规则、FNSKU 的格式、ASIN 的归属规则未对照 Seller Central 核实。
- 订单、采购和退货尚未接入，没有验证它们保存和读回映射编号。
