// phases: 3
// prepare 1: s70up-old
// prepare 1: s70bup-old
// prepare 3: s70bup-old23
// 附带资料的对话（#70 第二个 PR）的升级。
// 1：v0.2.0 的数据目录（业务库 21、接入记录库 3），已启用 AI，有普通对话和关于客户资料的对话。
// 2：重启不再升级；恢复升级前的完整备份，结果相同；旧对话可以继续。
// 3：换成 schema 23 的业务库，有流程任务和商品档案，还有一个没处理完的事件。

/** 当前应用的结构版本，由应用给出。 */
let CURRENT;
const ORDINARY = "旧对话 · 价格条款";
const CUSTOMER = "旧对话 · Legacy Buyer";
/** 两段旧对话：标题、消息原文、回复下方的状态。 */
const CHATS = {
  [ORDINARY]: [
    [
      "FOB 报价 15.75 美元，加上 2.30 美元运费是多少？",
      "合计 18.05 美元。毛利率 32% 是按 2026-12-01 的汇率 7.12 估算的。",
    ],
    ["输入 321 · 输出 45 tokens"],
  ],
  [CUSTOMER]: [
    [
      "帮我给 Legacy Buyer（Example Ltd）写一封跟进邮件，报价单 QT-000081-R1。",
      "Dear Legacy Buyer, the total is 15.75 USD",
      "请写完整。",
      "Dear Legacy Buyer, the total is 15.75 USD for 3.000 pcs of SYN-71",
    ],
    [
      "已中断",
      "输入 未知 · 输出 未知 tokens",
      "已达输出上限",
      "输入 456 · 输出 8192 tokens",
    ],
  ],
};

const seed = (step) => mark("seed-s70bup-" + step);
const has = (scope, ...texts) => texts.every((text) => visible(text, scope));
const compare = async (name) => JSON.parse(await mark("compare-" + name));
/** 安全备份目录里的备份，文件名带时间，按先后排序。 */
const upgradeBackups = async () =>
  JSON.parse(await seed("backups")).filter(({ name }) =>
    name.startsWith("升级前-"),
  );
const chat = () => document.getElementById("chat-panel");
const replies = () => find('article[aria-label="模型回复"]', chat());
/** 会话列表里的一个会话。 */
const session = (title) =>
  find("button", chat()).find((el) => clean(el.textContent).startsWith(title));

/**
 * 旧库的每一行、每一列都还在，多出的正好是之后各版新增的表。dropped 是备份按设计不收的表。
 * schema 23 的库里有一个没处理完的事件，启动时接着处理，会写入 grown 这几张旧表。
 */
async function keepsOldRows(name, tag, dropped = []) {
  const compared = await compare(name);
  const { version, lost, added } = compared;
  const [old, grown] =
    name === "old"
      ? [21, []]
      : [23, ["ops_audit_log", "ops_task_origins", "ops_tasks"]];
  await mark("compared-" + tag, JSON.stringify({ version, lost, added }));
  const missing = JSON.parse(
    await seed(name === "old" ? "missing" : "missing23"),
  );
  await mark("missing-" + tag, missing.join());
  await check(
    version === CURRENT &&
      missing.join() === dropped.join() &&
      gained(compared, old, grown) &&
      (await invoke("workspace_status")).schemaVersion === CURRENT,
    tag + "-keeps-every-old-row",
  );
}
/** 升级前自动备份了一次，内容和旧库相同。待确认的导入预览按设计不进备份。 */
async function backedUp(version, tag) {
  const found = await upgradeBackups();
  const [{ name, schemaVersion, content }] = found;
  await check(
    found.length === 1 &&
      /^升级前-\d{8}-\d{6}\.tqbackup$/.test(name) &&
      schemaVersion === version &&
      content.version === version &&
      content.lost.join() === "knowledge_import_previews" &&
      !content.added.length,
    tag + "-is-backed-up-first",
  );
}

/** 两段旧对话照常打开，原文不变，数字没有任何标注。 */
async function oldChats(tag, picture) {
  await nav("chat");
  for (const [title, [texts, details]] of Object.entries(CHATS)) {
    const name = title === ORDINARY ? "ordinary" : "customer";
    await press(await wait(() => session(title), tag + "-" + name));
    await wait(() => visible(texts.at(-1), chat()), tag + "-messages");
    const log = region("对话消息");
    await check(
      texts.every((text) => visible(text, log)) &&
        details.every((text) => visible(text, log)) &&
        replies().length === texts.length / 2 &&
        !["查看出处", "未核实", "你输入的", "平台工具", "没有平台出处"].some(
          (text) => log.outerHTML.includes(text),
        ),
      `${tag}-${name}-chat-is-unchanged`,
    );
    await picture?.(`${tag}-${name}`);
  }
  await check(
    Boolean(session("Session")) &&
      visible("只发送你输入的内容和本会话历史", chat()),
    tag + "-chats-attach-nothing",
  );
}

async function upgraded() {
  await keepsOldRows("old", "upgraded");
  await backedUp(21, "old-library");
  await oldChats("upgraded", (name) => shots(name, () => {}));
  await nav("customers");
  await wait(() => visible("Legacy Buyer"), "old-customer");
  await nav("ops-board");
  await wait(() => visible("文件夹", region("任务看板")), "old-task");
  await check(true, "old-customer-and-task-are-shown");
  await mark("keep-upgraded");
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
  await check(visible("schema 21", dialog()), "restore-shows-old-version");
  await snap("restore-confirm");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await keepsOldRows("old", "restored", ["knowledge_import_previews"]);
}

/** 旧对话可以接着聊，之前的消息一起发出，没有工具。 */
async function continued() {
  await press(session(ORDINARY));
  await wait(() => replies().length === 1, "old-chat-again");
  await mark("model-ok");
  fill(field("消息", chat()), "谢谢");
  await click("发送", "old-chat-send", chat());
  await wait(() => replies().length === 2, "old-chat-answered");
  const [{ body }] = await bodies(1);
  await check(
    visible("这是验收用的合成回复。", replies()[1]) &&
      body.messages.map(({ content }) => content).join("|") ===
        [...CHATS[ORDINARY][0], "谢谢"].join("|") &&
      !body.tools,
    "old-chat-goes-on-as-before",
  );
  await snap("old-chat-continued");
}

/** 流程任务和商品档案的内容不变，没处理完的事件在启动时接着处理。 */
async function fromSchema23() {
  await keepsOldRows("old23", "schema-23");
  await backedUp(23, "schema-23");
  await nav("ops-board");
  await click("流程任务", "flows-tab", region("任务类型"));
  const flow = (name) =>
    find("section").find((el) => visible(name, el.querySelector("h2")));
  await wait(() => flow("SAMPLE-BATCH-1"), "flows-read");
  await check(
    visible("生成 核对厂家批次", flow("SAMPLE-BATCH-1")) &&
      Boolean(button("标记完成", flow("SAMPLE-BATCH-1"))) &&
      !visible("事件已保存，尚未处理。") &&
      !visible("条未完成事件"),
    "pending-event-is-processed",
  );
  const [failed] = find("li", flow("SAMPLE-STYLE-1")).filter((el) =>
    visible("失败：", el),
  );
  await check(
    has(failed, "图片准备", "缺少白底主图") &&
      visible("上游完成", flow("SAMPLE-STYLE-2")) &&
      visible("刊登资料汇总", flow("SAMPLE-STYLE-2")),
    "flows-are-unchanged",
  );
  await shots("schema-23-flows", () => window.scrollTo(0, 0));

  await nav("ops-products");
  await click("SAMPLE-A", "archive-style");
  await wait(() => region("子款 SAMPLE-A-RED"), "archive-variant");
  await check(
    visible("示例一店 · SAMPLE-1", region("子款 SAMPLE-A-RED")) &&
      visible("B0TEST0001", region("子款 SAMPLE-A-RED")),
    "archive-is-unchanged",
  );
  await snap("schema-23-archive");
  await oldChats("schema-23");
  await snap("schema-23-chat");
}

run(async () => {
  CURRENT = Number(await seed("schema"));
  await wait(
    () => !visible("正在连接本地工作区…"),
    "workspace-connected",
    60000,
  );
  if (PHASE === 1) {
    const { databasePath } = await invoke("workspace_status");
    await check(databasePath.startsWith(await mark("dir")), "data-in-temp-dir");
    await upgraded();
  } else if (PHASE === 2) {
    const { version, lost, added } = await compare("upgraded");
    await check(
      version === CURRENT && !lost.length && !added.length,
      "restart-changes-nothing",
    );
    await check(
      (await upgradeBackups()).length === 1,
      "restart-makes-no-backup",
    );
    await oldChats("restarted");
    await restoreUpgradeBackup();
    await oldChats("restored", (name) => snap(name));
    await continued();
  } else {
    await fromSchema23();
  }
});
