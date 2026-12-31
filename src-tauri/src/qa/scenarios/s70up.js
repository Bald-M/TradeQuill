// phases: 2
// prepare 1: s70up-old
// 从 v0.2.0 的接入记录库（schema 3）升级（#70）：两个外部 Agent、三条审计和卖家精灵预算。
// 1：升级后与旧库逐列比较，页面照常显示，原来的令牌仍可用。
// 2：重启不再升级，也不重复登记内置 Agent。

const ACTIVE = "SAMPLE Claude Code";
const DISABLED = "SAMPLE Codex";
const BUILTIN = "内置 Agent";

const seed = async (step) => JSON.parse(await mark("seed-s70up-" + step));
const part = (id) => find(`[aria-labelledby="${id}"]`)[0];
/** 列表里的一个 Agent。 */
const agent = (name) =>
  find("button[aria-pressed]").find((el) => visible(name, el));

/** 升级前就有的内容都显示在页面上。calls 是升级后新增的审计条数。 */
async function oldContent(tag, calls) {
  await nav("ops-agents");
  await wait(() => agent(BUILTIN) && part("source-budget"), tag + "-page");
  await check(
    find("button[aria-pressed]").length === 3 &&
      visible("只读 + 提交", agent(ACTIVE)) &&
      visible("已启用", agent(ACTIVE)) &&
      visible("只读", agent(DISABLED)) &&
      visible("已停用", agent(DISABLED)),
    tag + "-keeps-external-agents",
  );
  await check(
    !visible("已停用", agent(BUILTIN)) &&
      (await invoke("agent_overview")).agents.filter(
        ({ client }) => client === "builtin",
      ).length === 1,
    tag + "-one-builtin-agent",
  );

  const audit = find("tbody tr", part("audit-heading")).map((row) =>
    [...row.children].slice(1).map((el) => clean(el.textContent)),
  );
  await mark("audit-" + tag, audit.map((row) => row.join(" | ")).join("\n"));
  await check(
    audit.length === calls + 3 &&
      audit.slice(calls).join(";") ===
        [
          ["未识别", "rules_get", "拒绝（令牌无效）", "1 ms"],
          [ACTIVE, "rules_get", "成功", "27 ms"],
          [ACTIVE, "whoami", "成功", "12 ms"],
        ].join(";"),
    tag + "-keeps-audit",
  );

  // 每月 200 次：已用 2 + 3，预留 2。今天是一号时，已用的 5 次也算今天的。
  const budget = part("source-budget");
  const today = new Date().getDate() === 1 ? 5 : 0;
  await check(
    [
      "本月已用 5 · 剩余 193",
      `今日已用 ${today} · 上限 30 · 联网已启用`,
      "显示账号剩余 900 次",
      "本月预留 2，其中今日 2。",
      "其中 3 次未收到扣次回执，按返回条数推算。",
      "已用 5 · 预留 2",
    ].every((text) => visible(text, budget)) && visible(ACTIVE, budget),
    tag + "-keeps-source-budget",
  );
}

run(async () => {
  const root = await mark("dir");
  await check(
    (await invoke("workspace_status")).databasePath.startsWith(root),
    "data-in-temp-dir",
  );
  if (PHASE === 1) {
    await oldContent("upgraded", 0);
    const { tables, backup, agentsLost, agentsAdded } = await seed("upgraded");
    await mark(
      "compared",
      JSON.stringify({ tables, backup, agentsLost, agentsAdded }),
    );
    // 身份表放宽了一列的取值，表结构不同，所以另外逐列比较；其余旧表一行都没有变。
    await check(
      tables.version === 5 &&
        tables.lost.join() === "ops_agents" &&
        tables.added.join() ===
          "ops_agents,agent_jobs,model_policy,model_requests",
      "upgrade-keeps-every-old-table",
    );
    await check(
      agentsLost === 0 && agentsAdded.join() === "builtin",
      "upgrade-keeps-every-agent-column",
    );
    await check(
      backup.version === 3 && !backup.lost.length && !backup.added.length,
      "old-database-backed-up-before-upgrade",
    );
    await shots("upgraded-agents", () =>
      part("agents-heading").scrollIntoView({ block: "start" }),
    );
    await shots("upgraded-budget", () =>
      part("source-budget").scrollIntoView({ block: "start" }),
    );
    await shots("upgraded-audit", () =>
      part("audit-heading").scrollIntoView({ block: "start" }),
    );

    await press(agent(ACTIVE));
    await click("测试连接", "old-token");
    await wait(
      () => visible(`测试结果：whoami 返回「${ACTIVE}，只读 + 提交」`),
      "old-token-works",
    );
    await mark("seed-s70up-keep");
  } else {
    await oldContent("restarted", 1);
    const { version, lost, added } = await seed("restarted");
    await check(
      version === 5 && !lost.length && !added.length,
      "restart-changes-nothing",
    );
    await snap("restarted");
  }
});
