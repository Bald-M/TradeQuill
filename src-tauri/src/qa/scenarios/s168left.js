// phases: 3
// prepare 2: s168-after
// 强制结束之后的完整备份。#168 验收时发现的缺陷，产品修复之前不会通过。
// 写到一半被结束时，磁盘上留下 SQLite 的日志文件，开头是 0。SQLite 读取时忽略它，下一次写入才清掉。
// 产品见到这个文件就拒绝备份，并提示重启应用，但重启不会清掉它。
// 1：完成任务写到一半时强制结束。2：重启，数据完整。3：按提示再重启一次，然后创建备份。

const REVIEW = "核对厂家批次";
const seed = (step) => mark("seed-s168-" + step);

async function openFlows() {
  await nav("ops-board");
  await click("流程任务", "flows-tab", region("任务类型"));
  await wait(() => button("刷新") && !visible("正在读取"), "flows-read");
}

async function killWhileWriting() {
  await openFlows();
  await click("合成样例", "samples");
  await click("回放样例", "replay");
  await wait(
    () => visible("已生成 1 个任务。") && button("标记完成"),
    "replayed",
  );
  await seed("slow-complete");
  await click("标记完成", "complete");
  await pause(1000);
  await snap("killed-while-completing");
  void mark("crash");
  await pause(15000);
  throw Error("still-running");
}

async function dataIsComplete() {
  await openFlows();
  const now = JSON.parse(await seed("state"));
  await check(
    now.integrity === "ok" &&
      now.pending === 0 &&
      now.repeated === 0 &&
      now.tasks === 1 &&
      now.done === 0,
    "half-done-completion-is-undone",
  );
}

/** 选文件由驱动代替，其余都走产品代码，界面上是产品自己的错误文字。 */
function chooseFile() {
  const send = window.fetch;
  window.fetch = async (url, options) => {
    if (!String(url).endsWith("/create_backup")) return send(url, options);
    const { Ok, Err } = JSON.parse(await seed("backup"));
    const headers = {
      "Content-Type": "application/json",
      "Tauri-Response": Err ? "error" : "ok",
    };
    return new Response(JSON.stringify(Err ?? Ok), { headers });
  };
}
/** 返回有没有备份成功。 */
async function backUp(name) {
  await nav("data");
  await click("创建备份", name);
  await wait(
    () => visible("备份已完成") || visible("备份未完成"),
    name + "-settled",
  );
  const created = visible("备份已完成");
  await mark(
    `outcome-${name}-${created ? "created" : "refused"}`,
    document.querySelector("main").innerText,
  );
  await snap(name);
  return created;
}

async function backUpAfterRestarts() {
  chooseFile();
  const created = await backUp("backup-after-two-restarts");
  await openFlows();
  await click("暂停", "pause");
  await wait(() => visible(`已暂停「${REVIEW}」。`), "paused");
  await check(await backUp("backup-after-a-write"), "backup-after-a-write");
  await check(created, "backup-after-a-kill");
}

run([killWhileWriting, dataIsComplete, backUpAfterRestarts][PHASE - 1]);
