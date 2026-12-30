# Issue #168 事件与流程任务验收

验证范围为四类事件的合成样例、去重、汇总与阻塞原因、写入中断后的恢复，以及任务看板里的「流程任务」。全部使用合成数据，未连接真实店铺、消息来源、团队服务器或外部模型。用法和限制见[事件与流程任务](../workflow-events.md)。

**macOS 与 Windows 原生桌面尚未验证**，步骤见[待协调者实测](#待协调者实测)。

## 2026-12-31 本机检查

环境为 macOS 15.2（Apple Silicon）、Node 22.22.2、pnpm 11.19.0、Rust 1.98.0。

### Rust 自动测试

`cargo test --manifest-path src-tauri/Cargo.toml --locked` 通过 615 项，另有 3 项原有的测试按设置跳过。其中 `amazon-ops` 127 项，应用库 370 项。`cargo fmt --all --check` 和 `cargo clippy --workspace --all-targets --locked -- -D warnings` 通过。

- [流程规则与去重](../../src-tauri/amazon-ops/src/tests/workflow.rs)：四类样例都能查到来源、归属、触发时间、规则版本和因果链，重复回放不写入任何内容。同一事件重放、不同店铺、同一批次的两个来源、新对象版本、新规则版本和内容冲突各有用例。
- 汇总：图片和文案先后完成、两个完成事件都已保存但还没处理、[两个连接同时完成](../../src-tauri/src/storage/tests/workflow.rs)，都只生成一个汇总任务。逐一核对缺少、未完成、暂停、取消和失败的原因。
- 中断与恢复：生成任务中途失败时整体回滚并保留事件，恢复后不漏不重。任务完成和它的事件一起保存或一起回滚。一个事件处理不了，不影响其他事件。启动时自动继续处理。
- [迁移](../../src-tauri/src/storage/tests/workflow.rs)：schema 21 升级失败时原库逐字节不变，重试成功后选品任务、运行记录等旧表逐列一致，重复启动不变，升级前备份可以恢复。已发出的任务编号不会重用，新关联拒绝孤儿数据。[更高版本的库](../../src-tauri/src/storage/tests/schema_20.rs)拒绝打开且文件不变。
- 流程任务不进入选品看板，不能由 Agent 领取，也不能直接新建或推进。

### 界面自动测试

`pnpm typecheck`、`pnpm format:check` 通过。`pnpm test --maxWorkers=4` 按默认时限完整运行，40 个文件、424 项全部通过。

此前两次完整运行时，同机有多个编译任务，分别有 23 项和 2 项超时或等待元素失败，都不在本单新增的测试里。第一次涉及的 6 个文件放宽时限后单独复测，87 项全部通过。

- [流程任务 17 项](../../src/components/amazon/WorkflowPanel.test.tsx)覆盖加载、首次失败与重试、空状态、刷新失败后只读、事件到任务的追溯、五种阻塞原因、继续处理、完成与版本过期、报告失败的校验和草稿、暂停与取消确认、样例首次与重复回放、分页，以及焦点和未保存保护。
- 用临时配置逐一引入 21 处错误，例如把未生成的后续任务显示为成功、刷新失败后仍可写入、重复点击写入两次，上述测试都能发现。
- [导航测试](../../src/AppAmazonNavigation.test.tsx)核对任务看板默认打开选品任务，切换到流程任务前先处理未保存的输入。

### 页面与 Rust 业务函数联调

临时程序把五个新命令和 `update_ops_task` 调用的同一组 Rust 函数接到页面，在 Chrome 159 无界面模式（1280 × 820，深色）中操作，48 项检查通过，控制台没有错误。临时程序不进入仓库。

- 四类样例各回放两次。首次分别生成 1、1、2、3 个任务，再次回放提示已处理过，事件、任务、任务来源、运行记录和审计的行数都不变。
- 同一编号换店铺或换对象版本后各自生成任务。只完成 A 店的图片时，A 店只列出文案原因，B 店仍列出两项。
- 文案报告失败后，「待汇总」显示原因和说明。点「已处理」再完成，只生成一个汇总任务。含凭据的说明被拒绝，草稿保留。
- 暂停和取消都列为阻塞原因，继续、重跑后回到待处理。任务已在别处修改时提示刷新，刷新后显示新状态。
- 用触发器阻止写入任务来源。完成任务和回放样例都提示事件已保存、任务尚未生成。撤掉触发器后点「继续处理」，两个事件都处理完，没有漏建或重复的任务。
- 把事件表改名后刷新，保留上次内容并停用写操作。重新进入页面显示读取失败，改回后重试成功。错误文字不含 SQL 或表名。
- 37 条流程分两页显示。选品任务看板仍只有原来的选品任务。`integrity_check` 返回 `ok`。

这项检查没有经过 Tauri IPC，也不是 WKWebView 或 WebView2，不能代替原生桌面验收。

### 布局与键盘

用内存中的假数据在同一浏览器查看。浅色 1280 × 820，深色 1280 × 820 和 900 × 600，页面宽度都等于窗口宽度，64 字符的店铺编号和 128 字符的来源编号会换行。标记完成后焦点落在该任务，打开报告失败后落在失败原因，打开取消确认后落在「保留」，重试失败后仍在「重试」。

## 待协调者实测

macOS 和 Windows 各做一遍，分别记录日期、提交、系统版本和截图。使用独立标识（例如 `com.tradequill.issue168.qa`）、独立数据目录和合成数据，不打开正式业务库。除另有说明外，改库前先退出应用。

### 升级

- [ ] 用含选品任务和运行记录的 schema 21 合成库首次启动。选品看板与升级前一致，`safety-backups/` 新增一份升级前备份。再次启动不再新增备份，数据不变。
- [ ] 在另一份 schema 21 副本中先执行 `CREATE TABLE ops_task_origins(blocker TEXT);` 再启动。应提示失败，`user_version` 仍为 21，原有数据不变。执行 `DROP TABLE ops_task_origins;` 后重试，升级成功。
- [ ] 把一份副本的 `user_version` 改为比当前版本大 1 再启动。应拒绝打开，数据库文件摘要不变。

### 正常路径

- [ ] 进入「任务看板」，默认显示选品任务。切到「流程任务」，空库显示空状态。
- [ ] 四类样例各回放两次。首次生成 1、1、2、3 个任务，第二次提示「这个事件已经处理过，没有重复生成任务。」，`ops_events`、`ops_tasks`、`ops_task_origins` 的行数不变。
- [ ] 用「人工操作」样例依次回放 `sample-store-a` 版本 1、`sample-store-b` 版本 1、`sample-store-a` 版本 2。三条流程互不影响。
- [ ] 只完成图片准备，「待汇总」列出文案原因。文案报告失败后显示原因和说明。点「已处理」再标记完成，只生成一个刊登资料汇总。
- [ ] 分别暂停和取消一个任务，核对阻塞原因。继续、重跑后可以完成。
- [ ] 创建完整备份并恢复，流程任务和选品任务都在。

### 中断与失败

- [ ] 退出应用后插入一个未完成的事件，再启动。「核对厂家批次」出现一次，再次启动数量不变。

  ```sql
  INSERT INTO ops_events
    (uid, team_id, scope_kind, scope_id, object_type, object_id, object_version, rule_version,
     source_kind, source_key, event_type, payload, occurred_at, received_at, updated_by, updated_at)
  VALUES
    ('019401ab-19ef-7249-8223-000000000168', 'local', 'launchPool', 'sample-pool', 'supplierBatch',
     'SAMPLE-BATCH-9', '1', 1, 'externalMessage', 'sample-message-9', 'supplier.batchReceived', '{}',
     '2027-01-05T02:00:00.000Z', '2027-01-05T02:00:01.000Z', 'human:local', '2027-01-05T02:00:01.000Z');
  ```

- [ ] 用下面的触发器阻止生成任务，启动后回放一条还没用过的样例。应提示事件已保存、任务尚未生成，点「继续处理」后说明还有 1 条未能处理。退出并删除触发器（`DROP TRIGGER qa_stop;`），再次启动后任务自动出现。

  ```sql
  CREATE TRIGGER qa_stop BEFORE INSERT ON ops_task_origins
  BEGIN SELECT RAISE(ABORT, 'qa'); END;
  ```

- [ ] 连续回放样例和完成任务时强制结束进程，重复几次。重启后下面两条查询都应为 0。

  ```sql
  SELECT count(*) FROM ops_events WHERE status = 'pending';
  SELECT count(*) FROM (
    SELECT 1 FROM ops_task_origins
    GROUP BY scope_kind, scope_id, object_type, object_id, object_version, rule_version, step
    HAVING count(*) > 1);
  ```

- [ ] 打开「流程任务」并保持应用运行，用外部工具把 `ops_events` 临时改名。点「刷新」后保留上次内容并停用操作。离开再进入时显示读取失败，把表名改回后点「重试」恢复。
- [ ] 全部结束后，`PRAGMA integrity_check` 返回 `ok`，`safety-backups/` 不超过 3 份。

### 界面

- [ ] 浅色和深色，1280 × 820 和 900 × 600，页面没有横向滚动。
- [ ] 在两个任务上各写一份失败说明，切换到其他页面并选「保存后离开」。两份都保存后才离开。
- [ ] 只用键盘完成回放、标记完成、报告失败和取消确认。处理中按钮不丢失焦点，按 Tab 不会回到页面开头。

## 未验证

- 上面的原生桌面步骤，以及安装包升级。
- 真实的定时与消息来源、团队同步和多台电脑合并，均不在本单范围。
