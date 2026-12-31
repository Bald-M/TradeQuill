// 接入记录库升级到 schema 5（#70 第三个 PR）。断言名里的 c01、c02 是 docs/validation/issue70.md
//「第三次交付待协调者实测」的条目。
// 1：v0.2.0 的数据目录（业务库 21、接入记录库 3），有两个外部 Agent、三条审计和卖家精灵预算。
// 2：重启不再升级，也不重复登记内置 Agent；录入单价，留给后两个阶段。
// 3：接入记录库换成前两次交付留下的 schema 4，有上限、调用记录和已停用的内置 Agent。
// 4：重启不再升级，内容不变。
// phases: 4
// prepare 1: s70cup-old3
// prepare 3: s70cup-old4
// uses: agent.js
const ACTIVE = "SAMPLE Claude Code";
const DISABLED = "SAMPLE Codex";

const seed = async (step) => JSON.parse(await mark("seed-" + step));
const agent = (name) =>
  find("button[aria-pressed]").find((el) => visible(name, el));
const builtins = async () =>
  (await invoke("agent_overview")).agents.filter(
    ({ client }) => client === "builtin",
  );
/** 表都在，没有少行、改行，只多出这些表。 */
const only = ({ version, lost, added }, expected, tables) =>
  version === expected && !lost.length && added.join() === tables;

/** 升级前就有的内容都显示在页面上。calls 是升级后新增的审计条数。 */
async function oldContent(tag, calls) {
  await nav("ops-agents");
  await wait(() => builtin() && part("source-budget"), tag + "-page");
  await check(
    find("button[aria-pressed]").length === 3 &&
      visible("只读 + 提交", agent(ACTIVE)) &&
      visible("已启用", agent(ACTIVE)) &&
      visible("只读", agent(DISABLED)) &&
      visible("已停用", agent(DISABLED)),
    tag + "-keeps-external-agents",
  );
  await check(
    visible("已启用", builtin()) && (await builtins()).length === 1,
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
      "本月预留 2，其中今日 2。",
      "已用 5 · 预留 2",
    ].every((text) => visible(text, budget)) && visible(ACTIVE, budget),
    tag + "-keeps-source-budget",
  );
}

async function fromVersion3() {
  await oldContent("c01-upgraded", 0);
  const { tables, backup, agentsLost, agentsAdded } =
    await seed("s70up-upgraded");
  await mark(
    "c01-compared",
    JSON.stringify({ tables, backup, agentsLost, agentsAdded }),
  );
  // 身份表放宽了一列的取值，表结构不同，所以另外逐列比较；其余旧表一行都没有变。
  await check(
    tables.version === 5 &&
      tables.lost.join() === "ops_agents" &&
      tables.added.join() ===
        "ops_agents,agent_jobs,model_policy,model_requests",
    "c01-upgrade-keeps-every-old-table",
  );
  await check(
    agentsLost === 0 && agentsAdded.join() === "builtin",
    "c01-upgrade-keeps-every-agent-column",
  );
  await check(
    only(backup, 3, ""),
    "c01-old-database-backed-up-before-the-upgrade",
  );
  await check(
    !(await seed("s70bup-missing")).length,
    "c01-business-data-is-complete",
  );
  await pair("upgraded-agents", () =>
    part("agents-heading").scrollIntoView({ block: "start" }),
  );
  await pair("upgraded-audit", () =>
    part("audit-heading").scrollIntoView({ block: "start" }),
  );
  await press(agent(ACTIVE));
  await click("测试连接", "c01-old-token");
  await wait(
    () => visible(`测试结果：whoami 返回「${ACTIVE}，只读 + 提交」`),
    "c01-old-token-works",
  );
  await mark("seed-s70up-keep");
}

async function restartedVersion3() {
  await oldContent("c01-restarted", 1);
  await check(
    only(await seed("s70up-restarted"), 5, ""),
    "c01-restart-changes-nothing",
  );
  await openUsage("prices");
  await savePrices();
}

/** 前两次交付留下的上限、单价、最近调用和内置 Agent 的停用状态。 */
async function version4Content(tag) {
  await openUsage(tag);
  const { policy, used, pending } = await invoke("model_usage");
  const calls = (await everyRequest()).map(
    ({ purpose, status, costUsd }) => `${purpose} ${status} ${costUsd}`,
  );
  await mark(
    tag + "-usage-is",
    [policy.monthlyCap, used, pending, ...calls].join("\n"),
  );
  await check(
    policy.monthlyCap === "7.5" &&
      used === "0.0048" &&
      pending === "0.066" &&
      says("估算已用 $0.0048", month()) &&
      document.getElementById("model-cap").value === "7.5",
    tag + "-keeps-the-cap-and-the-usage",
  );
  const shown = (await recentCalls(tag)).join("\n");
  await check(
    calls.length === 2 &&
      ["· 对话", "· 内容生成"].every((purpose) => shown.includes(purpose)) &&
      says(`DeepSeek · ${MODEL}`, region("当前单价")),
    tag + "-keeps-recent-calls-and-prices",
  );
  await pair(tag + "-usage", () => card().scrollIntoView({ block: "start" }));
  await nav("ops-agents");
  await wait(builtin, tag + "-agents");
  const [mine, ...others] = await builtins();
  await check(
    visible("已停用", builtin()) &&
      visible("已启用", agent("SAMPLE Codex")) &&
      mine.status === "disabled" &&
      !others.length,
    tag + "-builtin-agent-stays-disabled",
  );
  await tight(tag + "-agents", () =>
    part("agents-heading").scrollIntoView({ block: "start" }),
  );
}

async function fromVersion4() {
  await version4Content("c02-upgraded");
  const { tables, backups } = await seed("s70cup-upgraded4");
  await mark("c02-compared", JSON.stringify({ tables, backups }));
  await check(
    only(tables, 5, "agent_jobs"),
    "c02-upgrade-only-adds-the-job-table",
  );
  await check(
    backups.length === 1 && only(backups[0], 4, ""),
    "c02-old-database-backed-up-before-the-upgrade",
  );
  await mark("seed-s70cup-keep4");
}

async function restartedVersion4() {
  await version4Content("c02-restarted");
  await check(
    only(await seed("s70cup-restarted4"), 5, ""),
    "c02-restart-changes-nothing",
  );
}

run(async () => {
  await large();
  const root = await mark("dir");
  await check(
    (await invoke("workspace_status")).databasePath.startsWith(root),
    "data-in-temp-dir",
  );
  await each(
    [fromVersion3, restartedVersion3, fromVersion4, restartedVersion4][
      PHASE - 1
    ],
  );
});
