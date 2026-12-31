// phases: 3
// prepare 1: s68up-old
// prepare 3: s68up-newer
// 选品报告（#68）的升级。旧库是 v0.2.0 的 schema 21，各业务都有合成数据，另有一个等待评审的选品任务。
// 第一阶段：升级中途失败时还原，重试后先备份再升级，旧任务能生成报告。第二阶段：重启不再升级，
// 升级前备份可以恢复。第三阶段：更高版本的库被拒绝打开。

/** 旧库的结构版本，v0.2.0 发布时的。 */
const OLD = 21;
/** 当前应用的结构版本，由应用给出：其他分支先合并时会再高几级。 */
let CURRENT;
const REFUSED = "无法打开本地工作区：";
const FAILED =
  "业务数据升级失败。请保留原数据库和备份，若重试仍失败，请联系维护者。";
const NEWER = "数据由更新版本的 TradeQuill 创建，请升级应用后再打开。";
const ADDED = [
  "ops_finalizations",
  "ops_report_decisions",
  "ops_report_reviews",
  "ops_reports",
  "ops_vetting_items",
];
// 生成报告之前只有商品的英文标题，中文名写在 Agent 的分析里。
const TITLE = "Sample silicone baking mat";
const NAME = "示例硅胶烘焙垫";
const NO_REPORT =
  "这个候选产品还没有报告。平台可以按现有数据和 Agent 已提交的文字生成。";

const compare = async (name) => JSON.parse(await mark("compare-" + name));
/** 安全备份目录里的备份，文件名带时间，按先后排序。 */
const backups = async () => JSON.parse(await mark("seed-s68up-backups"));
const upgradeBackups = async () =>
  (await backups()).filter(({ name }) => name.startsWith("升级前-"));
const count = async (table) => Number(await mark("count-" + table));
/** 打不开库时，报告页不能露出任何任务或报告。 */
const reports = () => field("选品任务") ?? region("综合评分");
/**
 * 旧库的每一行、每一列都还在，报告的五张表已建好。dropped 是备份按设计不收的表。
 * 与旧库结构不同的表记在 notes.txt，其他升级重建的表也会列在里面。
 */
async function keepsOldRows(tag, dropped = []) {
  const { version, lost, added } = await compare("old");
  await mark("compared-" + tag, JSON.stringify({ version, lost, added }));
  const missing = JSON.parse(await mark("seed-s68up-missing"));
  await check(
    version === CURRENT &&
      missing.join() === dropped.join() &&
      ADDED.every((table) => added.includes(table)),
    tag,
  );
}

async function failedUpgrade() {
  await wait(() => visible(REFUSED + FAILED), "upgrade-failed");
  const untouched = async () => {
    const { identical, version } = await compare("blocked");
    return identical && version === OLD && !(await backups()).length;
  };
  await check(await untouched(), "failed-upgrade-rolls-back");
  await nav("ops-reports");
  await check(
    !reports() && visible(REFUSED + FAILED),
    "failed-upgrade-blocks-reports",
  );
  await shots("upgrade-failed");
  await click("重试", "upgrade-retry-fails");
  await wait(() => visible(REFUSED + FAILED), "upgrade-fails-again");
  await check(await untouched(), "failed-retry-rolls-back");
}

async function upgrade() {
  await mark("seed-s68up-unblock");
  await click("重试", "upgrade-retry");
  await wait(() => visible(NO_REPORT), "upgraded");
  await keepsOldRows("upgrade-keeps-every-old-row");
  const status = await invoke("workspace_status");
  await check(status.schemaVersion === CURRENT, "app-reports-new-version");
  const found = await backups();
  const [{ name, schemaVersion, content }] = found;
  await check(
    found.length === 1 && /^升级前-\d{8}-\d{6}\.tqbackup$/.test(name),
    "one-backup-before-upgrade",
  );
  // 待确认的导入预览按设计不进备份，其余内容与旧库逐列相同，也没有新表。
  await check(
    schemaVersion === OLD &&
      content.version === OLD &&
      content.lost.join() === "knowledge_import_previews" &&
      !content.added.length,
    "backup-holds-the-old-library",
  );
}

/** 旧任务已有证据、成本试算和六段文字，升级后由人点「生成报告」。 */
async function oldTaskReport(tag) {
  await check(
    field("选品任务").textContent.includes("类目节点：123:456（待评审）") &&
      field("候选产品").textContent.includes(TITLE) &&
      (await count("ops_reports")) === 0,
    "old-task-has-no-report-" + tag,
  );
  await snap("no-report-" + tag);
  await click("生成报告", "generate-open");
  await click(
    "生成",
    "generate-save",
    await wait(() => region("生成报告"), "generate-form"),
  );
  await wait(
    () => visible("已生成第 1 版。") && button("刷新"),
    "generate-saved",
  );
  const shown = (name) =>
    find("button[aria-label]").some(
      (el) => el.getAttribute("aria-label") === name + "：查看出处",
    );
  await check(
    clean(region(NAME).innerText).includes("第 1 版 · 手动生成 · 本机") &&
      shown("产品基本情况 售价 12.39 USD") &&
      shown("air 淡季 毛利率 39%") &&
      visible("差评集中在包装破损和尺寸说明不清") &&
      (await count("ops_reports")) === 1,
    "old-task-gets-a-report-" + tag,
  );
  await snap("report-" + tag);
}

async function reviewAfterUpgrade() {
  await click("添加评分", "review-open");
  const form = await wait(() => region("给本版报告评分"), "review-form");
  fill(field("评审人姓名（自填）", form), "示例评审甲");
  await press(field("4", form));
  await click("保存", "review-save", form);
  await wait(
    () =>
      visible("平均 4 分（1 人）") &&
      button("刷新") &&
      !region("给本版报告评分"),
    "review-saved",
  );
  await check(
    (await count("ops_report_reviews")) === 1,
    "old-task-can-be-reviewed",
  );
}

/** 旧数据在各自的页面里仍能看到。 */
async function oldDataShown(name) {
  await nav("customers");
  await wait(() => visible("Legacy Buyer"), "old-customer");
  await nav("business");
  await click("产品、报价与订单", "old-commerce");
  await click("产品档案", "old-products");
  await wait(() => visible("SYN-71 · Widget"), "old-product");
  await snap("old-product-" + name);
  await click("供应商", "old-suppliers");
  await wait(
    () => find("main button").some((el) => el.textContent.includes("Factory")),
    "old-supplier",
  );
  await click("订单与成本", "old-orders");
  await wait(() => visible("SO-000083"), "old-order");
  await nav("ops-board");
  await wait(() => visible("文件夹", region("任务看板")), "old-task");
  await check(
    Boolean(region("操作：类目节点：123:456（待评审）")),
    "old-data-shown-" + name,
  );
  await snap("old-tasks-" + name);
}

async function restart() {
  await nav("ops-reports");
  await wait(() => visible("平均 4 分（1 人）") && button("刷新"), "kept");
  const { version, lost, added } = await compare("upgraded");
  await check(
    version === CURRENT && !lost.length && !added.length,
    "restart-keeps-everything",
  );
  await check((await upgradeBackups()).length === 1, "restart-makes-no-backup");
}

/** 选文件由驱动代替，选中的是升级前备份的副本。其余都走产品代码。 */
async function restoreUpgradeBackup() {
  await mark("seed-s68up-choose");
  const send = window.fetch;
  window.fetch = async (url, options) => {
    if (!String(url).endsWith("/prepare_restore")) return send(url, options);
    const headers = {
      "Content-Type": "application/json",
      "Tauri-Response": "ok",
    };
    return new Response(await mark("restore"), { headers });
  };
  await nav("data");
  await click("从备份恢复", "restore-open");
  await wait(
    () => dialog()?.innerText.includes("将升级到 schema " + CURRENT),
    "restore-confirm",
  );
  await check(visible("schema " + OLD, dialog()), "restore-shows-old-version");
  await snap("restore-confirm");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await keepsOldRows("upgrade-backup-restores-old-data", [
    "knowledge_import_previews",
  ]);
  await nav("ops-reports");
  await wait(() => visible(NO_REPORT), "restored-without-report");
}

async function newerLibrary() {
  const refused = () => visible(REFUSED + NEWER);
  // 应用启动之前记下的份数，见 seed/s68up.rs。
  const kept = Number(await mark("seed-s68up-kept"));
  await wait(refused, "newer-refused");
  await check(
    kept > 0 && (await backups()).length === kept,
    "newer-makes-no-backup-on-start",
  );
  for (const id of ["ops-reports", "ops-board", "customers", "business"]) {
    await nav(id);
    await check(
      refused() &&
        !reports() &&
        !["Legacy Buyer", "SYN-71", "类目节点", "文件夹"].some((text) =>
          visible(text),
        ),
      "newer-blocks-" + id,
    );
  }
  await nav("ops-reports");
  await shots("newer-refused");
  await click("重试", "newer-retry");
  await wait(refused, "newer-refused-again");
  await check(!reports(), "newer-retry-shows-nothing");
  const { identical, version } = await compare("newer");
  await check(identical && version === CURRENT + 1, "newer-library-unchanged");
  await check((await backups()).length === kept, "newer-makes-no-backup");
}

run(async () => {
  CURRENT = Number(await mark("seed-s68up-schema"));
  await mark(`schema-${OLD}-to-${CURRENT}`);
  if (PHASE === 1) {
    await failedUpgrade();
    await upgrade();
    await oldTaskReport("after-upgrade");
    await reviewAfterUpgrade();
    await oldDataShown("after-upgrade");
    await mark("keep-upgraded");
  } else if (PHASE === 2) {
    await restart();
    await restoreUpgradeBackup();
    await oldTaskReport("after-restore");
    await oldDataShown("after-restore");
  } else {
    await newerLibrary();
  }
});
