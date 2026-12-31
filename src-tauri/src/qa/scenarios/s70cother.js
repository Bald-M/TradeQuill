// 由 s70c 的步骤 other-s70cother 启动：同一个数据目录的第二个进程，前一个进程里有任务在运行。
// 看得到进度，不能开始第二个任务，也不能停止那一个。单独运行时没有任务在运行，只看一眼看板。
// uses: agent.js
run(async () => {
  await large();
  await readIds();
  await nav("ops-board");
  const { running: job } = await invoke("list_agent_jobs", { taskIds: [] });
  if (!job) {
    await snap("nothing-running");
    return;
  }
  const RUNNING = "类目节点：100:200:303";
  const IDLE = "类目节点：100:200:301";
  await wait(() => tile(RUNNING) && running(), "c13-other-sees-the-run");
  await check(
    shows({ 轮数: "已完成 1 轮" }) &&
      tile(RUNNING).contains(running()) &&
      job.taskId === ids[RUNNING],
    "c13-other-sees-the-progress",
  );
  await openDialog(IDLE, "c13-other");
  await check(
    !canStart() &&
      visible(
        `内置 Agent 正在处理「${RUNNING}」。一次只运行一个后台任务，结束后可以开始。`,
        dialog(),
      ),
    "c13-other-cannot-start-another",
  );
  await tight("other-process-blocked");
  await closeDialog("c13-other");
  // 绕过界面直接请求，平台同样拒绝。
  const refused = await invoke("start_agent_task", {
    taskId: ids[IDLE],
    choice: { provider: "deepseek", model: MODEL },
    allowSource: false,
    notes: "",
  }).catch((error) => error);
  await mark("c13-other-refused", JSON.stringify(refused));
  await check(
    refused.code === "JOB_RUNNING" &&
      refused.message === "已有一个后台任务在运行，请等它结束或先停止。",
    "c13-platform-refuses-a-second-task",
  );
  await press(stopButton());
  await wait(
    () =>
      visible(
        "没有停止：这次运行在另一个 TradeQuill 进程里，请在那里停止。",
        running(),
      ),
    "c13-other-cannot-stop-it",
  );
  await tight("other-process-stop-refused", () =>
    tile(RUNNING).scrollIntoView({ block: "center", inline: "center" }),
  );
  await check(
    (await jobOf(RUNNING)).status === "running",
    "c13-run-goes-on-in-the-first-process",
  );
});
