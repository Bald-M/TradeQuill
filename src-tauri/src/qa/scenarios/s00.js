// phases: 2
// 探测场景：证明驱动可用，且应用只在隔离目录里运行。

const PROVIDERS = ["deepseek", "openai", "anthropic"];
const KEYWORD = "硅胶烘焙垫";

/** 数据目录、MCP 端口和凭据都来自隔离目录；saved 是此时应当已保存凭据的模型服务。 */
async function isolation(saved) {
  const root = await mark("dir");
  const workspace = await invoke("workspace_status");
  await check(
    [
      workspace.databasePath,
      workspace.attachmentsPath,
      workspace.safetyBackupsPath,
    ].every((path) => path.startsWith(root)),
    "data-in-temp-dir",
  );
  const overview = await wait(async () => {
    const value = await invoke("agent_overview");
    return value.service.kind !== "stopped" && value;
  }, "mcp-started");
  await check(
    overview.service.kind === "running" &&
      overview.service.port === QA.port &&
      overview.port === QA.port &&
      QA.port !== 47823,
    "mcp-on-reserved-port",
  );
  await check(
    overview.agents.every(({ client }) => client === "builtin"),
    "no-real-agents",
  );
  const { credentials } = await invoke("ai_status");
  await check(
    PROVIDERS.every((provider) => {
      const entry = credentials.find((c) => c.provider === provider);
      return entry.stored === saved.includes(provider) && !entry.error;
    }),
    "only-expected-model-keys",
  );
  for (const command of ["search_status", "source_status"]) {
    const status = await invoke(command);
    await check(
      !status.credentialStored && !status.credentialError,
      "no-real-key-" + command,
    );
  }
  await check(
    (await mark("seed-probe")) === String(workspace.schemaVersion),
    "seed-entry",
  );
}

/** 三种模型服务都只连到本机回环地址。 */
async function modelOnLoopback() {
  for (const provider of PROVIDERS) {
    await invoke("save_ai_settings", {
      input: { enabled: true, provider, model: "qa-model" },
    });
    await invoke("set_ai_credential", { provider, key: "qa-synthetic-key" });
    const report = await invoke("test_ai_connection");
    await check(
      /^http:\/\/127\.0\.0\.1:\d+$/.test(report.endpoint) &&
        report.reportedModel === "qa-model" &&
        report.inputTokens === 12,
      "model-loopback-" + provider,
    );
  }
  await check(
    (await mark("requests")).trim().split("\n").join() ===
      "POST /chat/completions,POST /chat/completions,POST /v1/messages",
    "model-requests-received",
  );
}

async function keyboard() {
  const pages = find('nav[aria-label="主要导航"] button');
  pages[0].focus();
  await key("Tab");
  await check(focused(pages[1]), "tab-moves-focus");
  await key("ShiftTab");
  await check(focused(pages[0]), "shift-tab-moves-back");
  await key("Tab");
  await key("Enter");
  await check(
    pages[1].getAttribute("aria-current") === "page",
    "enter-activates",
  );
  const guide = button("功能导览");
  guide.focus();
  await key("Space");
  await wait(() => dialog(), "tour-replay");
  await check(dialog().contains(document.activeElement), "dialog-takes-focus");
  await shots("tour");
  await check(Boolean(dialog()), "dialog-survives-theme-and-size");
  await escapeKey();
  await wait(() => !dialog(), "escape-closes-dialog");
  await check(focused(guide), "focus-returns");
  await nav("overview");
}

async function board() {
  // 单选项和输入框的标签文字相同，按类型区分。
  const value = () => find('form input:not([type="radio"])')[0];
  await held(async () => {
    await nav("ops-board");
    await wait(() => visible("正在读取任务看板…"), "board-loading", 3000);
    await snap("board-loading");
  });
  await wait(() => visible("还没有选品任务。"), "board-empty");
  await snap("board-empty");

  await click("新建任务", "create-open");
  await wait(() => focused(value()), "create-autofocus");
  await press(field("关键词"));
  await click("创建任务", "create-invalid");
  await wait(() => visible("请填写关键词。"), "create-validation");
  fill(value(), KEYWORD);
  await mark("failsave-ops_tasks");
  await click("创建任务", "create-fails");
  await wait(() => find('form [role="alert"]').length, "create-error");
  await check(value().value === KEYWORD, "failed-save-keeps-input");
  await snap("create-error");
  await mark("savesok-ops_tasks");
  await click("创建任务", "create");
  await wait(() => region("任务看板")?.innerText.includes(KEYWORD), "created");
  await check((await mark("count-ops_tasks")) === "1", "one-task-saved");

  await selectOption(field("状态"), "已暂停");
  await wait(() => visible("没有符合筛选条件的任务。"), "filter-no-match");
  await click("清除筛选", "filter-clear");
  await wait(() => region("任务看板"), "filter-cleared");

  await mark("break-ops_tasks");
  await click("刷新", "refresh-fails");
  await wait(() => visible("下面是上次读取的内容。"), "stale-notice");
  await check(visible(KEYWORD), "failed-refresh-keeps-data");
  await snap("board-stale");
  await nav("overview");
  await nav("ops-board");
  await wait(() => visible("读取任务看板失败："), "read-failure");
  await snap("board-failure");
  await mark("heal-ops_tasks");
  await click("重试", "retry");
  await wait(() => region("任务看板")?.innerText.includes(KEYWORD), "healed");
  await check((await mark("count-ops_tasks")) === "1", "data-after-heal");
}

run(async () => {
  if (PHASE === 1) {
    await isolation([]);
    await shots("overview");
    await keyboard();
    await board();
    await modelOnLoopback();
  } else {
    await isolation(PROVIDERS);
    await nav("ops-board");
    await wait(() => region("任务看板")?.innerText.includes(KEYWORD), "kept");
    await check((await mark("count-ops_tasks")) === "1", "task-after-restart");
    await snap("restart-board");
  }
});
