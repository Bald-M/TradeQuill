// phases: 4
// prepare 1: s168up-old
// prepare 3: s168up-blocked
// prepare 4: s168up-newer
// 事件与流程任务（#168）的升级。旧库是 v0.2.0 的 schema 21，有各种状态的选品任务和运行记录。
// 1：升级后看板和旧库一致，先留一份备份。2：重启不再升级，流程任务可用，升级前备份可以恢复。
// 3：换回同一份旧库，升级中途失败时还原，重试成功。4：更高版本的库被拒绝打开。

const REFUSED = "无法打开本地工作区：";
const FAILED =
  "业务数据升级失败。请保留原数据库和备份，若重试仍失败，请联系维护者。";
const NEWER = "数据由更新版本的 TradeQuill 创建，请升级应用后再打开。";
/** 旧库里的选品任务，以及卡片在看板上应当在的列和文字。 */
const CARDS = [
  ["初筛中", "文件夹", "候选 1", "Reviewer"],
  ["初筛中", "硅胶烘焙垫", "示例审核员", "示例 Agent"],
  ["已留", "折叠水杯", "示例审核员"],
  ["异常", "B0TEST0002", "次数不足", "合成的次数不足说明", "示例 Agent"],
  ["待领取", "Kitchen & Dining › Bakeware", "已暂停"],
  ["已取消", "桌面收纳盒", "原状态：待领取"],
  ["待领取", "露营灯", "未指派"],
];

const seed = (step) => mark("seed-s168up-" + step);
const compare = async (name) => JSON.parse(await mark("compare-" + name));
const backups = async () => JSON.parse(await seed("backups"));
const upgradeBackups = async () =>
  (await backups()).filter(({ name }) => name.startsWith("升级前-"));
const schema = async () => Number(await seed("schema"));
const board = () => region("任务看板");
/** 旧库里的客户。库打开后显示在客户管理里，打不开时不应出现。 */
const CUSTOMER = "Legacy Buyer";
const customers = () => region("客户工作区");

/** 连接完成前，升级可能还没结束。 */
const connected = () =>
  wait(() => !visible("正在连接本地工作区…"), "workspace-connected", 60000);

/** 选品任务表重建过，两张对话表加了列，这三张逐列另外比较；其余旧表都没有变化。 */
async function upgradedFrom(name, tag) {
  const compared = await compare(name);
  const { version, lost, added } = compared;
  await mark("compared-" + tag, JSON.stringify({ version, lost, added }));
  await check(
    version === (await schema()) &&
      gained(compared, 21) &&
      lost.join() === "chat_messages,chat_sessions,ops_tasks" &&
      (await seed("moved")) === "0",
    tag + "-keeps-every-old-row",
  );
}

/** 看板卡片和运行记录与升级前由产品函数读到的一致，卡片也都显示在界面上。 */
async function oldBoard(tag) {
  const old = JSON.parse(await seed("board"));
  const cards = await invoke("list_ops_board");
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  await check(
    cards.length === CARDS.length && same(cards, old.cards),
    tag + "-cards",
  );
  let runs = 0;
  for (const { id } of cards) {
    const list = await invoke("list_ops_task_runs", { taskId: id });
    runs += list.length;
    await check(same(list, old.runs[id]), tag + "-runs");
  }
  await check(runs === 5, tag + "-has-old-runs");

  // 停在流程任务时，再点一次导航不会换回选品任务。
  await nav("ops-board");
  await click("选品任务", tag + "-tab", region("任务类型"));
  await wait(board, tag + "-board");
  await check(
    find("h3", board()).length === CARDS.length &&
      CARDS.every(([column, value, ...texts]) => {
        const card = find("h3", board())
          .find((el) => clean(el.textContent) === value)
          ?.closest("li");
        const heading = card?.closest("section").querySelector("h2");
        return (
          heading?.firstChild.textContent === column &&
          texts.every((text) => visible(text, card))
        );
      }),
    tag + "-board-shows-old-tasks",
  );
}

async function openFlows() {
  await nav("ops-board");
  await click("流程任务", "flows-tab", region("任务类型"));
  await wait(() => button("刷新") && !visible("正在读取"), "flows-read");
}

async function upgraded() {
  await connected();
  await upgradedFrom("old", "upgrade");
  await oldBoard("upgraded");
  await shots("board-upgraded", () => board().scrollIntoView());
  // 「已留」「异常」「已取消」三列要横向滚动才看得到。
  board().scrollIntoView();
  for (const [name, value] of [
    ["kept", "折叠水杯"],
    ["last", "桌面收纳盒"],
  ]) {
    find("h3", board())
      .find((el) => clean(el.textContent) === value)
      .scrollIntoView({ block: "nearest", inline: "center" });
    await snap("board-upgraded-" + name, false);
  }
  const found = await backups();
  const [{ name, schemaVersion, content }] = found;
  await check(
    found.length === 1 && /^升级前-\d{8}-\d{6}\.tqbackup$/.test(name),
    "one-backup-before-upgrade",
  );
  // 待确认的导入预览按设计不进备份，其余内容与旧库逐列相同，也没有新表。
  await check(
    schemaVersion === 21 &&
      content.version === 21 &&
      content.lost.every((table) => table === "knowledge_import_previews") &&
      !content.added.length,
    "backup-holds-the-old-library",
  );
  await nav("customers");
  await wait(() => customers() && visible(CUSTOMER), "upgraded-customers");
  await snap("customers-after-upgrade");
  await openFlows();
  await check(visible("还没有流程任务。"), "upgraded-library-has-no-flows");
  await snap("flows-after-upgrade");
  await mark("keep-upgraded");
}

async function restarted() {
  await connected();
  const { version, lost, added } = await compare("upgraded");
  await check(
    version === (await schema()) && !lost.length && !added.length,
    "restart-changes-nothing",
  );
  await check((await backups()).length === 1, "restart-makes-no-backup");
  await oldBoard("restarted");
  await snap("board-restarted");

  // 升级后的库可以生成流程任务，选品看板不受影响。
  await openFlows();
  await click("合成样例", "samples-open");
  await click("回放样例", "sample-replay");
  await wait(() => visible("已生成 1 个任务。"), "sample-replayed");
  await check(
    Boolean(region("厂家批次 SAMPLE-BATCH-1 · 版本 1 上新池 sample-pool")),
    "flows-work-after-upgrade",
  );
  await snap("flow-after-upgrade");
  await oldBoard("with-flows");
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
  const target = "将升级到 schema " + (await schema());
  await wait(() => dialog()?.innerText.includes(target), "restore-confirm");
  await check(visible("schema 21", dialog()), "restore-shows-old-version");
  await snap("restore-confirm");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await check(
    (await seed("moved")) === "0" &&
      (await mark("count-ops_events")) === "0" &&
      (await compare("old")).lost.every((table) =>
        [
          "chat_messages",
          "chat_sessions",
          "knowledge_import_previews",
          "ops_tasks",
        ].includes(table),
      ),
    "upgrade-backup-restores-old-data",
  );
  await oldBoard("restored");
  await snap("board-restored");
}

async function failedUpgrade() {
  const refused = () => visible(REFUSED + FAILED);
  const untouched = async () => {
    const { identical, version } = await compare("blocked");
    return identical && version === 21 && !(await backups()).length;
  };
  await wait(refused, "upgrade-failed");
  await check(await untouched(), "failed-upgrade-rolls-back");
  await shots("upgrade-failed");
  await nav("ops-board");
  await check(
    refused() && !region("任务类型") && !board(),
    "failed-upgrade-blocks-the-board",
  );
  await click("重试", "upgrade-retry-fails");
  await wait(refused, "upgrade-fails-again");
  await check(await untouched(), "failed-retry-rolls-back");

  await seed("unblock");
  await click("重试", "upgrade-retry");
  await wait(board, "upgrade-retried");
  await upgradedFrom("old", "retry");
  await check((await upgradeBackups()).length === 1, "retry-leaves-one-backup");
  await oldBoard("retried");
  await snap("board-after-retry");
}

async function newerLibrary() {
  const refused = () => visible(REFUSED + NEWER);
  const kept = (await backups()).length;
  await wait(refused, "newer-refused");
  await shots("newer-refused");
  await click("重试", "newer-retry");
  await wait(refused, "newer-refused-again");
  for (const id of ["ops-board", "customers"]) {
    await nav(id);
    await pause(500);
    await check(
      refused() &&
        !region("任务类型") &&
        !board() &&
        !customers() &&
        !visible(CUSTOMER),
      "newer-blocks-" + id,
    );
    await snap("newer-" + id);
  }
  const { identical, version } = await compare("newer");
  await check(
    identical && version === (await schema()) + 1,
    "newer-library-unchanged",
  );
  await check((await backups()).length === kept, "newer-makes-no-backup");
}

run(async () => {
  if (PHASE === 1) {
    await upgraded();
  } else if (PHASE === 2) {
    await restarted();
    await restoreUpgradeBackup();
  } else if (PHASE === 3) {
    await failedUpgrade();
  } else {
    await newerLibrary();
  }
});
