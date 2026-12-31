// 任务运行时加载另一份数据库，清单选品任务第 10 条。命令、选文件窗口和确认框都是产品真正打开的，
// 由 qa/dialogs.rs 操作。窗口开着、在两个窗口里取消时任务照常运行；确认加载以后才停下，
// 换上的库和所选文件一致，没有这次运行的内容。
// 断言名以 c 加两位数开头的，数字是 docs/validation/issue70.md「第三次交付待协调者实测」的条目。
// prepare 1: s70c-base
// uses: agent.js
const TASK = "类目节点：100:200:301";

/** 操作系统窗口，把窗口上的文字或操作结果记下来。 */
async function system(action, tag) {
  const text = await mark("system-" + action);
  await mark(tag, text);
  return text;
}
/** 命令返回以后，按钮不再是忙的状态。 */
const idle = () => button("选择文件…")?.getAttribute("aria-busy") === "false";
/** 任务还在运行，放行一轮以后发出下一个请求。 */
async function goesOn(gate, count, tag) {
  await check((await jobOf(TASK)).status === "running", tag + "-keeps-running");
  await open(gate);
  await received(count, tag + "-sends-the-next-request");
  await check(
    (await jobOf(TASK)).status === "running" &&
      !visible("已加载所选数据库。") &&
      (await posts()) === count,
    tag + "-goes-on",
  );
}

async function setUp() {
  await enableAi();
  await openUsage("setup");
  await savePrices();
  await saveCap("20", "setup-cap");
}

async function loadedWhileRunning() {
  await mark("seed-s70b-export");
  await mark("keep-loaded");
  await jobScript(
    gated("picking", say(tool("rules_get"), lookup("301"))),
    gated("cancelled", say(SUBMIT)),
    gated("confirming", say(...RULES.map(evaluate), to("pricing"))),
    gated("declined", say(SNAPSHOTS)),
    gated("loaded", say(price())),
  );
  await openBoard(TASK);
  await start(TASK, "c10", { notes: NOTES });
  await received(1, "c10-first-request");

  // 选文件窗口开着时照常运行，在里面取消以后也是。
  await nav("settings");
  await click("选择文件…", "c10-open");
  await system("picker", "c10-picker-says");
  await system("shot-picker", "c10-picker-shot");
  await goesOn("picking", 2, "c10-picker-open");
  await system("cancel", "c10-picker-cancelled");
  await wait(idle, "c10-command-returns");
  await goesOn("cancelled", 3, "c10-after-cancelling-the-picker");

  // 选好文件，确认框开着时照常运行，点「取消」以后也是。
  await click("选择文件…", "c10-open-again");
  await system("choose", "c10-chosen");
  await system("confirm", "c10-confirmation-says");
  await system("shot-confirmation", "c10-confirmation-shot");
  await goesOn("confirming", 4, "c10-confirmation-open");
  await system("decline", "c10-confirmation-declined");
  await wait(idle, "c10-command-returns-again");
  await goesOn("declined", 5, "c10-after-declining");
  await openBoard(TASK);
  await wait(
    () => shows({ 阶段: "待补价", 轮数: "已完成 4 轮" }),
    "c10-card-shows-the-progress",
  );
  await cardShots(TASK, "running-after-declining", pair);
  await check(
    (await invoke("list_ops_candidates", { taskId: ids[TASK] })).length === 1,
    "c10-run-has-written-a-candidate",
  );

  // 点「加载」以后才停。
  await nav("settings");
  await click("选择文件…", "c10-open-last");
  await system("choose", "c10-chosen-last");
  await system("confirm", "c10-confirmation-last");
  await check(
    (await jobOf(TASK)).status === "running",
    "c10-runs-until-confirmed",
  );
  await system("load", "c10-confirmed");
  await wait(() => visible("已加载所选数据库。"), "c10-loaded", 60000);
  await unchangedSince("loaded", "c10-loaded-data-is-the-file");
  await open("loaded");
  await pause(3000);
  await unchangedSince("loaded", "c10-nothing-from-the-run-in-it");
  await openBoard(TASK);
  await wait(() => result(TASK), "c10-result");
  const job = await jobOf(TASK);
  await check(
    result(TASK).includes(GONE) &&
      job.status === "cancelled" &&
      job.errorCode === "SETTINGS_CHANGED" &&
      columnOf(TASK) === "待领取" &&
      !running() &&
      (await posts()) === 5,
    "c10-loading-stops-the-run",
  );
  await cardShots(TASK, "stopped-by-loading", pair);
}

run(async () => {
  await large();
  await readIds();
  await each(setUp, loadedWhileRunning);
});
