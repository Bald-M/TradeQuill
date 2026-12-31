// phases: 3
// prepare 1: s68fup-old
// prepare 3: s68fup-newer
// 定款（#68）最终版本的升级，从已合入流程任务、商品档案和对话的 schema 24 开始。从 schema 21 开始的见 s68up.js。
// 第一阶段：升级中途失败时还原，重试后先备份再升级，旧任务能生成报告，流程、档案和对话照常显示。
// 第二阶段：重启不再升级，升级前备份可以恢复。第三阶段：更高版本的库被拒绝打开。

const OLD = 24;
/** 当前应用的结构版本，由应用给出。 */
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
/** 备份按设计不收还没确认的导入预览。 */
const PREVIEWS = ["knowledge_import_previews"];
const NAME = "示例硅胶烘焙垫";
const NO_REPORT =
  "这个候选产品还没有报告。平台可以按现有数据和 Agent 已提交的文字生成。";
const QUESTION = "合成对话：这款烘焙垫现在卖多少钱？";
/** 回复正文里没有出处的数字后面、正文下方的说明，以及用量。 */
const ANSWER = [
  "按附带的资料，售价是 12.39",
  "未核实",
  "有 1 个数字没有平台出处，请勿直接采用。",
  "平台工具：",
  "输入 321 · 输出 45 tokens",
];

const seed = (step) => mark("seed-s68fup-" + step);
const compare = async (name) => JSON.parse(await mark("compare-" + name));
const count = async (table) => Number(await mark("count-" + table));
const backups = async () => JSON.parse(await seed("backups"));
/** 打不开库时，报告页不能露出任何任务或报告。 */
const reports = () => field("选品任务") ?? region("综合评分");
const has = (scope, ...texts) => texts.every((text) => visible(text, scope));

/** 24 之后的升级只加五张空表：其余每张表的结构、每一行、每一列都和旧库相同。 */
async function keepsOldRows(tag, dropped = []) {
  const { version, lost, added } = await compare("old");
  await mark("compared-" + tag, JSON.stringify({ version, lost, added }));
  await check(
    version === CURRENT &&
      lost.join() === dropped.join() &&
      added.sort().join() === ADDED.join(),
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
  await seed("unblock");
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
  await check(
    schemaVersion === OLD &&
      content.version === OLD &&
      content.lost.join() === PREVIEWS.join() &&
      !content.added.length,
    "backup-holds-the-old-library",
  );
}

/** 旧任务已有证据、成本试算和六段文字，升级后由人点「生成报告」。 */
async function oldTaskReport(tag) {
  await check(
    field("选品任务").textContent.includes("类目节点：123:456（待评审）") &&
      (await count("ops_reports")) === 0,
    "old-task-has-no-report-" + tag,
  );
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
  await check(
    clean(region(NAME).innerText).includes("第 1 版 · 手动生成 · 本机") &&
      visible("差评集中在包装破损和尺寸说明不清") &&
      (await count("ops_reports")) === 1,
    "old-task-gets-a-report-" + tag,
  );
  await snap("report-" + tag);
}

/** 流程任务、商品档案和对话在各自的页面里仍能看到。 */
async function oldDataShown(tag) {
  await nav("ops-board");
  await wait(
    () => region("操作：类目节点：123:456（待评审）"),
    "old-task-" + tag,
  );
  await click("流程任务", "flows-" + tag, region("任务类型"));
  const flow = (name) =>
    find("section").find((el) => visible(name, el.querySelector("h2")));
  await wait(() => flow("SAMPLE-STYLE-1"), "flows-read-" + tag);
  const [stopped] = find("li", flow("SAMPLE-STYLE-1")).filter((el) =>
    visible("失败：", el),
  );
  await check(
    Boolean(stopped) &&
      has(stopped, "图片准备", "缺少白底主图") &&
      has(flow("SAMPLE-STYLE-2"), "上游完成", "刊登资料汇总"),
    "flows-are-shown-" + tag,
  );
  await snap("flows-" + tag);

  await nav("ops-products");
  await click("SAMPLE-A", "archive-" + tag);
  const variant = await wait(
    () => region("子款 SAMPLE-A-RED"),
    "variant-" + tag,
  );
  await check(
    has(variant, "示例一店 · SAMPLE-1", "B0TEST0001"),
    "the-archive-is-shown-" + tag,
  );
  await snap("archive-" + tag);

  await nav("chat");
  const chat = () => document.getElementById("chat-panel");
  await press(
    await wait(
      () =>
        find("button", chat()).find((el) =>
          clean(el.textContent).startsWith("合成对话"),
        ),
      "chat-" + tag,
    ),
  );
  await wait(() => visible(ANSWER[0], region("对话消息")), "answer-" + tag);
  await check(
    has(region("对话消息"), QUESTION, ...ANSWER) &&
      find("[title]", chat()).some(
        (el) => has(el, "已附带", "B0TEST0001") && !visible("已失效", el),
      ),
    "the-chat-keeps-its-context-" + tag,
  );
  await snap("chat-" + tag);
}

async function restart() {
  await nav("ops-reports");
  await wait(() => region(NAME) && button("刷新"), "kept");
  const { version, lost, added } = await compare("upgraded");
  await check(
    version === CURRENT && !lost.length && !added.length,
    "restart-keeps-everything",
  );
  await check((await backups()).length === 1, "restart-makes-no-backup");
}

/** 选文件由驱动代替，选中的是升级前备份的副本。其余都走产品代码。 */
async function restoreUpgradeBackup() {
  await seed("choose");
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
  await keepsOldRows("upgrade-backup-restores-old-data", PREVIEWS);
  await nav("ops-reports");
  await wait(() => visible(NO_REPORT), "restored-without-report");
}

async function newerLibrary() {
  const refused = () => visible(REFUSED + NEWER);
  const kept = (await backups()).length;
  await wait(refused, "newer-refused");
  for (const id of ["ops-reports", "ops-board", "ops-products"]) {
    await nav(id);
    await check(
      refused() &&
        !reports() &&
        !["SAMPLE-A", "类目节点", "合成对话"].some((text) => visible(text)),
      "newer-blocks-" + id,
    );
  }
  await snap("newer-refused");
  await click("重试", "newer-retry");
  await wait(refused, "newer-refused-again");
  const { identical, version } = await compare("newer");
  await check(identical && version === CURRENT + 1, "newer-library-unchanged");
  await check((await backups()).length === kept, "newer-makes-no-backup");
}

run(async () => {
  CURRENT = Number(await seed("schema"));
  await mark(`schema-${OLD}-to-${CURRENT}`);
  if (PHASE === 1) {
    await failedUpgrade();
    await upgrade();
    await oldTaskReport("after-upgrade");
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
