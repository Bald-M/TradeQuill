// 任务看板上把选品任务交给内置 Agent：开始的条件、进度、停止和再次开始、资料不足、
// 设置变化、恢复备份、第二个进程、锁定到期、退出后中断，以及发出和留下的内容。
// 加载数据库在 s70cload.js，换阶段时的焦点在 s70cfocus.js，额度和厂商错误在 s70climit.js。
// 断言名以 c 加两位数开头的，数字是 docs/validation/issue70.md「第三次交付待协调者实测」的条目。
// phases: 7
// prepare 1: s70c-base
// uses: agent.js
const MAIN = "类目节点：100:200:300";
const STOP = "类目节点：100:200:301";
const SECOND = "类目节点：100:200:302";
const QUIT = "类目节点：100:200:303";
const OTHER =
  "关键词：SAMPLE-OTHER 带盖可折叠收纳盒 大号三件套 客厅卧室办公室通用";
/** 四个任务里都是同一个商品。 */
const PRODUCT = "合成样品：轻便挂钩";
const DRAFT = "还没发送的一句话";
/** 说明书四个阶段的目标，由负责人维护。 */
const GOALS = {
  screening: "核对类目样品",
  pricing: "补录合成样品的采购价",
  shortlisted: "复核渠道成本",
  reporting: "按报告模板提交六段草稿，交到 reviewing 即停止",
};
const ALL_PENDING = Object.fromEntries(
  SECTIONS.map((name) => [name, "pending"]),
);

/** 看板的读屏提示。 */
const announced = (text) =>
  [...document.querySelectorAll('main [aria-live="polite"]')].some(
    (el) => clean(el.textContent) === text,
  );
const numbers = (which) => mark("seed-s70c-numbers-" + which);
/** 类目 number 这个任务的请求，先收到的在前。 */
const bodiesOf = async (number) =>
  (await jobBodies()).filter((entry) =>
    JSON.stringify(firstMessage(entry).input).includes("100:200:" + number),
  );

// —— 第 1 阶段：不能开始的各种情况 ——

const LACKS = {
  ai: "还没有启用 AI 模型服务。",
  key: "还没有保存厂商的 API Key。",
  price: "已保存密钥的厂商没有今天生效的单价。",
  cap: "还没有设置每月上限。",
};
const choice = (provider) => `${LABELS[provider]} · ${MODEL}`;
const lacks = (...missing) =>
  visible("还不能开始：" + missing.join(""), dialog()) && !canStart();

async function nothingSetUp() {
  await openBoard(MAIN);
  await openDialog(MAIN, "c04-nothing");
  await check(
    lacks(LACKS.ai, LACKS.key, LACKS.cap) &&
      visible("每月上限：未设置", dialog()) &&
      visible("将发送给 所选厂商：", dialog()) &&
      focused(button("取消", dialog())),
    "c04-dialog-lists-everything-missing",
  );
  await views("dialog-not-ready");
  await goFix("settings", "c04-fix-all");
}

async function noPriceNoCap() {
  await openBoard(MAIN);
  await openDialog(MAIN, "c04-no-price");
  await check(lacks(LACKS.price, LACKS.cap), "c04-price-and-cap-missing");
  await goFix("settings", "c04-fix-price");
  await openUsage("c04-one-price");
  await savePrices("deepseek");

  // 三家的密钥都已保存，只有 DeepSeek 有单价。
  await openBoard(MAIN);
  await openDialog(MAIN, "c04-one-price");
  await check(
    lacks(LACKS.cap) &&
      (await choices("c04-one-price-choices")).join() === choice("deepseek"),
    "c04-only-the-vendor-with-a-price-is-offered",
  );
  await closeDialog("c04-one-price");
  await openUsage("c04-prices");
  await savePrices("openai", "anthropic");

  await openBoard(MAIN);
  await openDialog(MAIN, "c04-no-cap");
  await check(
    lacks(LACKS.cap) &&
      clean(field("厂商与模型", dialog()).textContent) === choice("deepseek") &&
      (await choices("c04-choices")).sort().join() ===
        Object.keys(LABELS).map(choice).sort().join(),
    "c04-only-the-cap-missing",
  );
  await tight("dialog-no-cap");
  await goFix("settings", "c04-fix-cap");
  await openUsage("c04-cap");
  await saveCap("20", "c04-cap");
}

/** 模型和额度正在读取、读取失败时也不能开始。 */
async function dialogReads() {
  await openBoard(MAIN);
  await held(async () => {
    await press(button("交给内置 Agent", tile(MAIN)));
    await wait(
      () => visible("正在读取模型和额度…", dialog()),
      "dialog-loading",
      3000,
    );
    await check(!canStart(), "loading-dialog-cannot-start");
    await snap("dialog-loading", false);
  });
  await wait(loaded, "dialog-loaded");
  await check(canStart(), "loaded-dialog-can-start");
  await closeDialog("dialog-loaded");

  await breakReads("ops_params");
  await openDialog(MAIN, "dialog-failed");
  await wait(
    () => visible("读取模型和额度失败：", dialog()),
    "dialog-read-failed",
  );
  await check(!canStart(), "failed-dialog-cannot-start");
  await tight("dialog-read-failed");
  await healReads("ops_params");
  await click("重试", "dialog-retry", dialog());
  await wait(canStart, "dialog-read-again");
  await closeDialog("dialog-retried");
}

/** 小窗口里确认框要滚动才看得到补充资料和它下面的说明。 */
const toNotes = () => {
  const [hint] = notesField().getAttribute("aria-describedby").split(" ");
  document.getElementById(hint).scrollIntoView({ block: "end" });
};

/** 都设好以后：发送范围、额度、联网选项和补充资料。 */
async function dialogReady() {
  await openDialog(MAIN, "ready");
  const scope = (vendor) =>
    `将发送给 ${vendor}：任务「${MAIN}」的候选、指标、证据原文、成本试算、报告草稿、用量记录、` +
    "已确认的货代报价和筛选规则，以及你填写的补充资料。不发送客户、询盘、客户报价、样品和订单。";
  await check(
    canStart() &&
      clean(field("厂商与模型", dialog()).textContent) ===
        `DeepSeek · ${MODEL}` &&
      visible("本月剩余 $20 · 上限 $20 · 估算已用 $0", dialog()) &&
      visible(scope("DeepSeek"), dialog()),
    "c03-dialog-says-what-is-sent-and-what-it-may-cost",
  );
  await check(
    !field("允许联网查询卖家精灵", dialog()).checked &&
      visible(
        "会消耗卖家精灵额度，查到的数据也会发给模型。不勾选时只用本机已有的数据。",
        dialog(),
      ),
    "source-is-off-by-default",
  );
  fill(notesField(), NOTES);
  await views("dialog-ready");
  await tight("dialog-ready-notes", toNotes);
  await selectOption(
    field("厂商与模型", dialog()),
    `${LABELS.anthropic} · ${MODEL}`,
  );
  await check(
    visible(scope(LABELS.anthropic), dialog()),
    "dialog-names-the-chosen-vendor",
  );

  // 误关不丢，换了任务才清空。
  await key("Escape");
  await wait(
    () => !dialog() && focused(button("交给内置 Agent", tile(MAIN))),
    "dialog-escape-returns-focus",
  );
  await openDialog(MAIN, "notes-kept");
  await check(notesField().value === NOTES, "closing-keeps-the-notes");
  await closeDialog("notes-kept");
  await openDialog(OTHER, "notes-other");
  await check(notesField().value === "", "another-task-starts-without-notes");
  await tight("dialog-long-title");
  await closeDialog("notes-other");
  await openDialog(MAIN, "notes-limit");
  await check(notesField().value === "", "notes-do-not-come-back");
  fill(notesField(), "字".repeat(20001));
  await wait(
    () => visible("补充资料最多 20,000 字，现在 20,001 字。", dialog()),
    "notes-too-long",
  );
  await check(
    !canStart() && notesField().getAttribute("aria-invalid") === "true",
    "too-many-notes-cannot-start",
  );
  await tight("dialog-notes-too-long", toNotes);
  fill(notesField(), "字".repeat(20000));
  await wait(canStart, "notes-at-the-limit");
  fill(notesField(), "");
  await closeDialog("notes-limit");
}

/** 打开确认框以后条件才变：平台拒绝开始，写明原因，能去改的给出入口。 */
async function refusedAtStart() {
  const { settings } = await invoke("ai_status");
  const usual = { enabled: true, provider: "deepseek", model: MODEL };
  await mark("ai-settings", JSON.stringify(settings));
  const policy = async (monthlyCap) => {
    const { policy } = await invoke("model_usage");
    const input = { monthlyCap, revision: policy.revision };
    await invoke("save_model_policy", { input });
  };
  const refused = async (tag, message, page) => {
    fill(notesField(), NOTES);
    await click("开始", tag + "-start", dialog());
    await wait(
      () => visible("没有开始：" + message, dialog()),
      tag + "-refused",
    );
    await check(
      Boolean(button("去设置", dialog())) === Boolean(page) &&
        notesField().value === NOTES &&
        !running(),
      tag + "-says-why",
    );
    await tight(tag);
    if (page) await goFix(page, tag);
    else await closeDialog(tag);
    await openBoard(MAIN);
  };

  await openBoard(MAIN);
  await openDialog(MAIN, "c04-key");
  await invoke("clear_ai_credential", { provider: "deepseek" });
  await refused(
    "c04-key-missing",
    "还没有保存所选厂商的 API Key，请先在设置里填写。",
    "settings",
  );
  await invoke("set_ai_credential", { provider: "deepseek", key: KEY });

  await openDialog(MAIN, "c04-off");
  await invoke("save_ai_settings", { input: { ...usual, enabled: false } });
  await refused(
    "c04-ai-disabled",
    "AI 服务未启用，请先在设置里启用。",
    "settings",
  );
  await invoke("save_ai_settings", { input: usual });

  await openDialog(MAIN, "c04-cap-gone");
  await policy(null);
  await refused(
    "c04-cap-required",
    "后台任务需要先设每月上限。请在设置页的「模型用量与费用」中填写。",
    "settings",
  );
  await policy("20");

  // 打开以后单价到期：直接把生效期改到今天为止。
  await openDialog(MAIN, "c04-price-ends");
  await check(
    (await mark("seed-s70c-lapse-deepseek")) === "1",
    "c04-price-is-made-to-end",
  );
  await refused(
    "c04-price-ended",
    `已设每月上限，但 ${MODEL} 没有今天生效的单价，无法估算费用。请在设置页填写单价。`,
    "settings",
  );
  await openDialog(MAIN, "c04-price-gone");
  await check(
    !(await choices("c04-price-gone-choices")).includes(choice("deepseek")) &&
      canStart(),
    "c04-vendor-without-a-price-today-is-not-offered",
  );
  await closeDialog("c04-price-gone");
  await openUsage("c04-price-again");
  await savePrices("deepseek");

  const { agents } = await invoke("agent_overview");
  const { id } = agents.find(({ client }) => client === "builtin");
  const disabled =
    "内置 Agent 已停用，不能运行后台任务。请在「Agent 与数据源」中启用。";
  await openBoard(MAIN);
  await openDialog(MAIN, "c04-agent");
  await invoke("set_agent_status", { id, status: "disabled" });
  await refused("c04-agent-disabled", disabled, "ops-agents");
  // 先停用再打开，确认框里没有提示，点「开始」时同样拒绝。
  await openDialog(MAIN, "c04-agent-before");
  await check(canStart(), "c04-disabled-agent-is-not-shown-beforehand");
  await refused("c04-agent-disabled-before", disabled, "ops-agents");
  await switchAgent("启用", "已启用", "c04-agent-on");

  // 卖家精灵没有授权时勾选联网。
  await openBoard(MAIN);
  await openDialog(MAIN, "c04-source");
  await press(field("允许联网查询卖家精灵", dialog()));
  await refused(
    "c04-source-not-enabled",
    "卖家精灵还没有启用联网，请先在「Agent 与数据源」保存授权并启用，或取消勾选。",
  );
  await check(
    (await posts()) === 0 && (await mark("count-agent_jobs")) === "0",
    "c04-nothing-was-started-or-sent",
  );
}

// —— 第 2 阶段：DeepSeek 一轮一个工具，从领取做到待评审 ——

const slowly = (round) => ({ ...round, delay: 500 });
const oneByOne = (number) => [
  gated("claimed", say(tool("rules_get"))),
  ...[
    lookup(number),
    SUBMIT,
    // 还在筛选就想写报告，平台拒绝。
    tool("report_section_submit", { section: "market" }),
    ...RULES.map(evaluate),
    SUMMARY,
  ].map((call) => slowly(say(call))),
  gated("to-pricing", say(to("pricing"))),
  gated("price", say(price())),
  say(to("shortlisted")),
  gated("estimate", say(estimate())),
  say(to("reporting")),
  ...SECTIONS.map((name) => say(section(name))),
  gated("to-review", say(to("reviewing"))),
];

async function startTheMain() {
  await mark("backup");
  await mark("keep-before");
  await jobScript(...oneByOne("300"));
  await openBoard(MAIN);
  await start(MAIN, "c03", { notes: NOTES });
  await focusMoves(stopButton, "c05-focus-moves-to-stop");
  await check(
    announced(`内置 Agent 已开始处理「${MAIN}」。`),
    "c03-start-is-announced",
  );
  await received(1, "c03-first-request");
  await wait(
    () =>
      shows({
        阶段: "初筛中",
        最近操作: "领取任务",
        轮数: "已完成 0 轮",
        费用: "还没有已结算的费用",
      }) && columnOf(MAIN) === "初筛中",
    "c03-first-progress",
  );
  await focusMoves(stopButton, "c05-focus-stays-after-the-card-moves");
  await cardShots(MAIN, "running", views);
}

/** 进度每 2 秒读一次，随运行更新。 */
async function progressFollows() {
  const seen = [];
  await open("claimed");
  await wait(
    () => {
      const now = Object.values(rows()).join(" | ");
      if (seen.at(-1) !== now) seen.push(now);
      return shows({
        阶段: "初筛中",
        最近操作: "汇总指标",
        轮数: "已完成 9 轮",
        费用: "估算 $0.0432",
      });
    },
    "c03-nine-rounds",
    60000,
  );
  await mark("c03-progress", seen.join("\n"));
  await check(seen.length >= 4, "c03-progress-changes-while-running");
}

/** 离开看板时任务继续，回来接着显示。 */
async function awayAndBack() {
  await nav("overview");
  await open("to-pricing");
  await received(11, "c07-goes-on-while-away");
  await openBoard(MAIN);
  await wait(() => shows({ 轮数: "已完成 10 轮" }), "c07-came-back");
  await check(
    shows({ 阶段: "待补价", 最近操作: "更新任务进度" }) &&
      columnOf(MAIN) === "待补价" &&
      Boolean(stopButton()),
    "c07-progress-goes-on-after-coming-back",
  );
}

async function filteredOut() {
  await selectOption(field("状态", region("筛选任务")), "待领取");
  await wait(
    () =>
      visible(`内置 Agent 正在处理「${MAIN}」，不在当前筛选结果里。`) &&
      !tile(MAIN),
    "c07-hidden-by-the-filter",
  );
  await tight("filtered-out");
  await click("显示全部任务", "c07-show-all");
  await wait(
    () => tile(MAIN) && focused(stopButton()),
    "c05-show-all-focuses-stop",
  );
}

/** 卡片里的表单开着时换阶段：进度更新，表单不动，关掉以后卡片才换列。 */
async function formStaysOpen() {
  const name = () => field("负责人", tile(MAIN));
  await click("指派", "c07-assign", tile(MAIN));
  fill(await wait(name, "c07-form"), "SAMPLE-负责人");
  await open("price");
  await wait(
    () =>
      shows({ 阶段: "简化表完成" }) && announced(`「${MAIN}」进入简化表完成。`),
    "c07-stage-changes-under-the-form",
  );
  await check(
    name()?.value === "SAMPLE-负责人" &&
      focused(name()) &&
      columnOf(MAIN) === "待补价",
    "c07-open-form-keeps-its-input",
  );
  await cardShots(MAIN, "running-with-form");
  await click("取消", "c07-form-cancel", tile(MAIN));
  await wait(
    () => columnOf(MAIN) === "简化表完成",
    "c07-card-moves-after-the-form",
  );
}

/** 对话附带同一个任务，和后台任务同时进行；正在输入的字不被打断。 */
async function chatMeanwhile() {
  const before = await posts();
  await script(
    {
      text: ["先查候选。"],
      calls: [tool("data_query", { kind: "snapshots" })],
      end: SPENT,
    },
    { text: ["对话已回答：有一个候选。"], end: "ok-3000-50" },
  );
  await newChat();
  await click("在对话里问", "c08-ask", onCard(MAIN));
  await press(await wait(() => offer(taskNamed(MAIN)), "c08-offered"));
  await wait(() => attached(taskNamed(MAIN)), "c08-attached");
  const reply = await ask("这个任务有几个候选？", "c08-chat");
  await check(
    !problem() &&
      visible("对话已回答：有一个候选。", reply) &&
      visible("查询任务数据完成", reply) &&
      (await posts()) === before + 2 &&
      (await jobOf(MAIN)).status === "running",
    "c08-chat-answers-while-the-task-runs",
  );
  await pair("running-beside-chat", () =>
    tile(MAIN).scrollIntoView({ block: "center", inline: "center" }),
  );

  fill(box(), DRAFT);
  box().setSelectionRange(3, 3);
  await open("estimate");
  await wait(
    () =>
      shows({ 阶段: "报告生成中", 轮数: "已完成 20 轮" }) &&
      columnOf(MAIN) === "报告生成中",
    "c08-stage-changes-while-typing",
    60000,
  );
  await key("7");
  await check(
    focused(box()) && box().value === DRAFT.slice(0, 3) + "7" + DRAFT.slice(3),
    "c08-typing-is-not-interrupted",
  );
}

/** 最后一次请求还没有回答时，卡片、账本和服务收到的请求对得上。 */
async function costsAgree() {
  const entries = (await everyRequest()).filter(
    ({ purpose }) => purpose === "task",
  );
  const settled = entries.filter(({ status }) => status === "settled");
  const total = settled.reduce((sum, row) => sum + micros(row.costUsd), 0);
  const requests = (await jobBodies()).length;
  await mark(
    "c03-costs",
    `${rows().费用}，账本 ${settled.length} 次 $${usd(total)}，服务收到 ${requests} 次`,
  );
  await check(
    settled.length === 20 &&
      total === 20 * ROUND &&
      rows().费用 === `估算 $${usd(total)}` &&
      entries.length === 21 &&
      requests === 21,
    "c03-card-cost-equals-the-ledger-and-the-requests",
  );
}

async function handedToReview() {
  await open("to-review");
  const text = await ended(MAIN, "c03-finished");
  await check(
    /^内置 Agent · .+：已提交报告草稿，待评审。$/.test(text) &&
      columnOf(MAIN) === "待评审" &&
      announced(`「${MAIN}」：已提交报告草稿，待评审。`) &&
      !button("交给内置 Agent", tile(MAIN)),
    "c03-task-waits-for-review",
  );
  await check(
    focused(box()) && box().value.includes(DRAFT.slice(3)),
    "c08-the-end-does-not-take-the-focus",
  );
  const job = await jobOf(MAIN);
  await check(
    job.status === "succeeded" &&
      job.rounds === 21 &&
      micros(job.costUsd) === 21 * ROUND,
    "c03-every-round-is-counted-and-billed",
  );
  await mark("keep-deepseek");
  await cardShots(MAIN, "reviewing", pair);
}

/** 候选、指标、规则结论和成本：数据库、发给模型的结果和选品简化表一致。 */
async function numbersAgree() {
  const text = await numbers("300");
  await mark("numbers-300", text);
  const { candidates, cost, drafts } = JSON.parse(text);
  const [{ asin, metrics }] = candidates;
  await check(
    candidates.length === 1 &&
      asin === "B0TEST0001" &&
      metrics.price.join(" ") === "12.39 USD" &&
      metrics.monthly_units[0] === "800" &&
      metrics.purchase_price.join(" ") === "7 CNY",
    "c03-candidate-and-metrics-come-from-the-evidence",
  );
  await check(
    JSON.stringify(drafts) ===
      JSON.stringify(Object.fromEntries(Object.entries(ALL_PENDING).sort())),
    "c03-six-drafts-wait-for-confirmation",
  );
  const results = toolResults((await bodiesOf("300")).at(-1));
  const data = (name) =>
    results.filter(([called]) => called === name).map(([, { data }]) => data);
  const refused = results.filter(([, { ok }]) => !ok);
  await mark("c03-refused", JSON.stringify(refused));
  await check(
    refused.length === 1 &&
      refused[0][0] === "report_section_submit" &&
      JSON.stringify(refused[0][1]).includes("stage_invalid"),
    "c03-only-the-early-report-was-refused",
  );
  // 六段草稿的正文是模型提交的原样，证据和试算的编号是平台给它的那几个。
  const [{ items }] = data("cache_lookup");
  const [{ candidateIds }] = data("candidates_submit");
  const [{ calculationId }] = data("cost_estimate");
  const written = (await invoke("list_ops_suggestions")).filter(
    ({ taskId }) => taskId === ids[MAIN],
  );
  await mark(
    "c03-drafts",
    JSON.stringify(
      written.map(({ params, basis, status }) => ({ status, params, basis })),
    ),
  );
  const draftOf = (name) =>
    written.find(({ params }) => params.section === name);
  await check(
    written.length === SECTIONS.length &&
      SECTIONS.every((name) => {
        const { params, basis, status } = draftOf(name);
        return (
          status === "pending" &&
          params.candidateId === candidateIds[0] &&
          params.analysis === ANALYSIS &&
          basis.evidence.join() === items[0].evidenceId &&
          basis.calculations.join() === (name === "cost" ? calculationId : "")
        );
      }),
    "c03-drafts-keep-the-text-and-their-sources",
  );
  const { checks } = draftOf("product").params;
  await check(
    Object.keys(checks).sort().join() === [...CHECKED].sort().join() &&
      Object.values(checks).every(
        ({ passed, reason }) => passed === false && reason === ANALYSIS,
      ),
    "c03-product-draft-keeps-its-six-checks",
  );
  const view = await invoke("get_ops_shortlist", {
    taskId: ids[MAIN],
    asOf: SHIP_ON,
    options: { channel: null, dailySales: null },
  });
  const [row] = view.rows;
  const rules = data("rules_evaluate").map(({ rule, output }) => [
    rule,
    output.status,
    row.rules[rule].status,
  ]);
  await mark("c03-rules", JSON.stringify(rules));
  await check(
    rules.length === 4 && rules.every(([, mine, shown]) => mine === shown),
    "c03-rule-results-equal-the-shortlist",
  );
  const landed = [
    cost.output.rows[0].offPeak.landed,
    data("cost_estimate")[0].output.rows[0].offPeak.landed,
    row.cost.offPeak.values.landed,
  ];
  await check(
    landed.every(
      ({ amount, currency }) => amount === LANDED && currency === "USD",
    ) && data("metrics_summary")[0].mean === "12.39",
    "c03-cost-is-the-same-everywhere",
  );
  const saved = JSON.stringify(await invoke("list_ops_suggestions"));
  await check(
    !/88\.88|99999/.test(text + saved),
    "c03-numbers-written-by-the-model-are-not-used",
  );

  await nav("ops-shortlist");
  await selectOption(
    await wait(() => field("选品任务"), "shortlist-task"),
    `${MAIN}（1 个候选）`,
  );
  fill(field("计划发货日期"), SHIP_ON);
  const cell = await wait(
    () =>
      find("button").find((el) =>
        nameOf(el).startsWith(`${PRODUCT} 淡季 到岸成本 ≈1.3571 USD`),
      ),
    "c03-shortlist-shows-the-cost",
  );
  await pair("shortlist", () =>
    cell.scrollIntoView({ block: "center", inline: "center" }),
  );
  await nav("ops-reports");
  await mark("reports-page", document.querySelector("main").innerText);
  await tight("reports-page");
}

/** 发出的只有这个任务的输入、说明书和补充资料。 */
async function onlyThisTaskIsSent() {
  const mine = await jobBodies();
  const [entry] = mine;
  const first = firstMessage(entry);
  await mark("c03-first-message", JSON.stringify(Object.keys(first)));
  await check(
    mine.length === 21 &&
      entry.request === PATHS.deepseek &&
      first.stage === "screening" &&
      first.input.trust === "untrusted" &&
      JSON.stringify(first.input.data).includes("100:200:300") &&
      first.notes.trust === "untrusted" &&
      first.notes.data === NOTES &&
      JSON.stringify(first.playbook).includes(GOALS.screening),
    "c03-first-request-has-the-task-the-playbook-and-the-notes",
  );
  const all = JSON.stringify(mine.map(({ body }) => body));
  await check(
    Object.values(GOALS).every((goal) => all.includes(goal)),
    "c03-each-stage-brings-its-playbook",
  );
  const foreign = [
    ...["OTHER", "CUSTOMER", "COMPANY", "INQUIRY", "QUOTE", "GOODS"].map(
      (name) => "SAMPLE-" + name,
    ),
    ...["301", "302", "303"].map((number) => "100:200:" + number),
    ...[STOP, SECOND, QUIT, OTHER].map((title) => ids[title]),
    KEY,
  ];
  const found = foreign.filter((text) => all.includes(text));
  await mark("c03-foreign", found.join("\n"));
  await check(!found.length, "c03-nothing-else-is-sent");
  const declared = mine.map(({ body }) =>
    body.tools.map(({ function: { name } }) => name),
  );
  await mark("c03-tools", declared[0].join("\n"));
  await check(
    declared.every(
      (names) => names.length === 12 && !names.includes("source_query"),
    ),
    "source-tool-is-not-offered",
  );
}

async function usageOfBoth() {
  await usageMatches("c08");
  const purposes = (await everyRequest()).map(({ purpose }) => purpose);
  const shown = (await recentCalls("c08")).join("\n");
  await check(
    purposes.filter((purpose) => purpose === "task").length === 21 &&
      purposes.filter((purpose) => purpose === "chat").length === 2 &&
      ["· 后台任务", "· 对话"].every((purpose) => shown.includes(purpose)),
    "c08-both-count-towards-this-month",
  );
  await pair("usage", () => card().scrollIntoView({ block: "start" }));
}

// —— 第 3 阶段：重启后仍在，运行中恢复备份，换一家模型做同一个任务 ——

async function resultIsKept() {
  await openBoard(MAIN);
  await wait(() => result(MAIN), "c03-result-after-restart");
  await check(
    result(MAIN).includes("已提交报告草稿，待评审。") && !running(),
    "c03-result-survives-a-restart",
  );
}

const writes = (number, gate) => [
  say(tool("rules_get"), lookup(number)),
  say(SUBMIT),
  gated(gate, say(...RULES.map(evaluate), to("pricing"))),
];

async function restoredWhileRunning() {
  const before = await posts();
  await jobScript(...writes("301", "restored"));
  await openBoard(STOP);
  await start(STOP, "c11", { notes: NOTES });
  await received(before + 3, "c11-third-request");
  await check(
    (await invoke("list_ops_candidates", { taskId: ids[STOP] })).length === 1,
    "c11-run-has-written-a-candidate",
  );
  await nav("data");
  await click("从备份恢复", "c11-restore");
  await wait(() => visible("确认恢复备份", dialog()), "c11-restore-dialog");
  await click("替换为此备份", "c11-restore-confirm");
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "c11-restored",
    60000,
  );
  await unchangedSince("before", "c11-restored-data-is-the-backup");
  await open("restored");
  await pause(3000);
  await unchangedSince("before", "c11-the-run-writes-nothing-afterwards");
  const job = await jobOf(STOP);
  await check(
    job.status === "cancelled" &&
      job.errorCode === "SETTINGS_CHANGED" &&
      (await posts()) === before + 3,
    "c11-restore-stops-the-run",
  );
  await openBoard(STOP);
  await wait(() => result(STOP), "c11-result");
  await check(
    result(STOP).includes(GONE) && columnOf(STOP) === "待领取",
    "c11-card-says-why",
  );
  await cardShots(STOP, "stopped-by-restore");
}

/** 模型收到的规则结论、指标汇总和成本，去掉每次运行各自的编号和时间。 */
async function conclusions(provider, number) {
  const own =
    /^(id|taskId|candidateId|evidenceId|metricId|calculationId|calculatedAt|calculatedBy|fetchedAt)$/;
  const used = ["rules_evaluate", "metrics_summary", "cost_estimate"];
  const last = (await bodiesOf(number))
    .filter(({ request }) => request === PATHS[provider])
    .at(-1);
  return toolResults(last)
    .filter(([name]) => used.includes(name))
    .map(([name, { data }]) =>
      JSON.stringify([name, data], (key, value) =>
        own.test(key) ? undefined : value,
      ),
    )
    .sort();
}

/** 用另一家做完一个任务，五轮，每轮并行调用多个工具。 */
async function byVendor(title, number, provider) {
  const tag = "vendor-" + provider;
  const before = await posts();
  await jobScript(...batch(number));
  await openBoard(title);
  await start(title, tag, { notes: NOTES, provider });
  const text = await ended(title, tag);
  const job = await jobOf(title);
  await check(
    text.includes("已提交报告草稿，待评审。") &&
      columnOf(title) === "待评审" &&
      job.provider === provider &&
      job.rounds === 5 &&
      micros(job.costUsd) === 5 * ROUND &&
      (await posts()) === before + 5,
    tag + "-finishes-in-five-rounds",
  );
  const last = (await jobBodies()).at(-1);
  await check(
    last.request === PATHS[provider] &&
      !toolResults(last).some(([, r]) => !r.ok),
    tag + "-every-call-is-accepted",
  );
}

async function sameNumbers(provider, number, earlier) {
  const [mine, theirs] = [await numbers(number), await numbers(earlier)];
  await mark("numbers-" + provider, mine);
  await check(mine === theirs, provider + "-has-the-same-platform-numbers");
  const seen = await conclusions(provider, number);
  const reference = await conclusions("deepseek", "300");
  // 不一样时写下每一条第一处不同的前后文。
  const differs = seen.flatMap((text, index) => {
    const other = reference[index] ?? "";
    if (text === other) return [];
    let at = 0;
    while (text[at] === other[at]) at++;
    return [text, other].map((one) => one.slice(Math.max(0, at - 80), at + 80));
  });
  await mark("conclusions-" + provider, [seen.length, ...differs].join("\n"));
  await check(
    seen.length === 6 && seen.join() === reference.join(),
    provider + "-is-told-the-same-results",
  );
}

async function anotherVendor() {
  await openBoard(MAIN);
  await check(columnOf(MAIN) === "待领取", "restored-task-can-run-again");
  await byVendor(MAIN, "300", "anthropic");
  await sameNumbers("anthropic", "300", "300-deepseek");
}

// —— 第 4 阶段：900×600，只用键盘；停止、资料不足、再次开始 ——

async function tabStart(tag, notes) {
  await tabTo(() => button("交给内置 Agent", tile(STOP)), tag + "-reach");
  await key("Enter");
  await wait(loaded, tag + "-dialog");
  await check(focused(button("取消", dialog())), tag + "-focus-on-cancel");
  if (notes) {
    await tabTo(notesField, tag + "-notes", "ShiftTab");
    await key("7");
    await check(notesField().value === "7", tag + "-types-into-the-notes");
    fill(notesField(), notes);
  }
  await tabTo(startButton, tag + "-start");
  await key("Enter");
  await wait(() => !dialog() && running(), tag + "-running");
  await focusMoves(stopButton, tag + "-focus-moves-to-stop");
}

async function keyboardStop() {
  const before = await posts();
  await jobScript(
    ...writes("301", "keyboard-pricing"),
    gated("keyboard-stop", say(SUMMARY)),
  );
  await openBoard(STOP);
  await size(true);
  await tabStart("c05-first", NOTES);
  await received(before + 3, "c05-third-request");
  await open("keyboard-pricing");
  await wait(
    () => shows({ 阶段: "待补价" }) && columnOf(STOP) === "待补价",
    "c05-stage-changes",
  );
  await focusMoves(stopButton, "c05-focus-follows-the-card");
  await snap("keyboard-running", false);
  await received(before + 4, "c06-fourth-request");
  await key("Enter");
  const text = await ended(STOP, "c06");
  await wait(
    () => focused(button("交给内置 Agent", tile(STOP))),
    "c05-focus-returns-to-hand-over",
  );
  await check(
    text.includes(`已停止。${RELEASED}`) && columnOf(STOP) === "待补价",
    "c06-stopped-task-goes-back-to-the-board",
  );
  await snap("keyboard-stopped", false);
  const [run] = (
    await invoke("list_ops_task_runs", { taskId: ids[STOP] })
  ).sort((a, b) => (a.startedAt < b.startedAt ? 1 : -1));
  await mark("c06-run", JSON.stringify(run));
  await check(
    run.endedAt && run.error === "内置 Agent 后台任务已停止：STOPPED",
    "c06-run-record-says-why",
  );
  await check(
    (await mark("seed-s70c-claim-301")) === "pricing",
    "c06-another-agent-can-claim-it-at-once",
  );
  await open("keyboard-stop");
}

/** 再次开始时从待补价继续。没有资料时不能补价，停下并说明。 */
async function priceMissing() {
  let before = await posts();
  await jobScript(say(SNAPSHOTS, lookup("301")), say(price(EARLIER)), say());
  // 外部 Agent 领取过，先刷新看板再操作。
  await click("刷新", "c14-refresh");
  await wait(
    () => button("交给内置 Agent", tile(STOP)) && button("刷新"),
    "c14-refreshed",
  );
  await tabStart("c14-again");
  let text = await ended(STOP, "c14-missing");
  await check(
    text.includes(
      "失败：缺少采购价。任务已放回。请补充资料后再开始，或由外部 Agent 补录。",
    ) && columnOf(STOP) === "待补价",
    "c14-stays-in-pricing-and-says-what-is-missing",
  );
  const mine = (await bodiesOf("301")).slice(-3);
  const first = firstMessage(mine[0]);
  await check(
    (await posts()) === before + 3 &&
      first.stage === "pricing" &&
      !first.notes?.data &&
      JSON.stringify(first.playbook).includes(GOALS.pricing) &&
      JSON.stringify(toolResults(mine[2])).includes("price_not_in_notes"),
    "c06-starts-again-from-where-it-stopped",
  );
  await cardShots(STOP, "price-missing", pair);

  // 填上资料再开始，可以继续。
  before = await posts();
  await jobScript(
    say(SNAPSHOTS, lookup("301")),
    say(price(EARLIER), to("shortlisted")),
    say(),
  );
  await size(true);
  await tabStart("c14-with-notes", NOTES);
  text = await ended(STOP, "c14-continued");
  await check(
    text.includes(`失败：模型停下来，但没有提交结果。${RELEASED}`) &&
      columnOf(STOP) === "简化表完成" &&
      (await posts()) === before + 3,
    "c14-goes-on-with-the-notes",
  );
  await cardShots(STOP, "no-submission");
}

// —— 第 5 阶段：运行中改设置、读取失败 ——

/** 运行中改变一项：停下，写明原因，放回任务，不再发请求。 */
async function changedWhileRunning(tag, change, reason, notices) {
  const before = await posts();
  await jobScript(gated(tag, say(tool("rules_get"))), say(tool("rules_get")));
  await openBoard(STOP);
  await start(STOP, tag);
  await received(before + 1, tag + "-first-request");
  await change();
  // 停用要到下一次调用工具时才知道，其余马上停。
  if (notices) await open(tag);
  await wait(
    async () => (await jobOf(STOP)).status !== "running",
    tag + "-stops",
  );
  await openBoard(STOP);
  const text = await ended(STOP, tag);
  await open(tag);
  await check(
    text.includes(`已停止：${reason}。${RELEASED}`) &&
      columnOf(STOP) === "简化表完成" &&
      (await posts()) === before + 1,
    tag + "-stops-and-says-why",
  );
}

const aiTab = (provider) =>
  press(document.getElementById("ai-tab-" + provider));
async function saveAiSettings(provider) {
  await nav("settings");
  await aiTab(provider);
  await click("保存并改用 " + LABELS[provider], "settings-" + provider);
  await wait(
    () => visible(`正在使用 ${LABELS[provider]} · ${MODEL}`),
    "settings-saved-" + provider,
  );
}
async function saveKey(value) {
  await nav("settings");
  await aiTab("deepseek");
  fill(document.getElementById("ai-key"), value);
  await click("保存 API Key", "key-save");
  await wait(() => visible("API Key 已保存到系统钥匙串。"), "key-saved");
}

async function settingsChange() {
  const changed = "设置、密钥或数据库有变化";
  await changedWhileRunning(
    "c09-settings",
    () => saveAiSettings("anthropic"),
    changed,
  );
  await saveAiSettings("deepseek");
  await changedWhileRunning("c09-key", () => saveKey(KEY + "-2"), changed);
  await cardShots(STOP, "stopped-by-key");
  await changedWhileRunning(
    "c09-key-gone",
    async () => {
      await nav("settings");
      await aiTab("deepseek");
      await click("清除 API Key", "key-clear");
      await wait(() => visible("已从系统钥匙串清除 API Key。"), "key-cleared");
    },
    changed,
  );
  await saveKey(KEY);
  await changedWhileRunning(
    "c09-agent",
    () => switchAgent("停用", "已停用", "c09-agent-off"),
    "内置 Agent 已停用",
    true,
  );
  await cardShots(STOP, "stopped-by-agent-off");
  await switchAgent("启用", "已启用", "c09-agent-on");
}

async function readsThatFail() {
  await jobScript(gated("reads", say(tool("rules_get"))), say());
  const before = await posts();
  await openBoard(STOP);
  await start(STOP, "reads");
  await received(before + 1, "reads-first-request");
  await breakReads("agent_jobs");
  await wait(
    () => visible("正在重试，下面是上次读到的进度。", running()),
    "progress-read-failed",
  );
  await cardShots(STOP, "progress-read-failed", pair);
  await healReads("agent_jobs");
  await wait(
    () => running() && !visible("正在重试", running()),
    "progress-read-again",
  );
  await open("reads");
  await ended(STOP, "reads");

  await breakReads("agent_jobs");
  await nav("overview");
  await openBoard(STOP);
  await wait(
    () => visible("读取内置 Agent 运行状态失败："),
    "state-read-failed",
  );
  await tight("state-read-failed");
  await healReads("agent_jobs");
  await click("重试", "state-retry");
  await wait(
    () => result(STOP) && !visible("读取内置 Agent 运行状态失败："),
    "state-read-again",
  );

  await breakReads("ops_tasks");
  await click("刷新", "board-refresh");
  await wait(
    () => visible("刷新失败：") && visible("下面是上次读取的内容。"),
    "board-refresh-failed",
  );
  await check(Boolean(tile(STOP)), "failed-refresh-keeps-the-board");
  await tight("board-refresh-failed");
  await healReads("ops_tasks");
  await click("刷新", "board-refresh-again");
  await wait(() => !visible("刷新失败："), "board-refreshed");
}

async function thirdVendor() {
  await byVendor(SECOND, "302", "openai");
  await sameNumbers("openai", "302", "300-deepseek");
}

// —— 第 6 阶段：第二个进程，锁定到期，运行中退出 ——

async function secondProcess() {
  const before = await posts();
  await jobScript(
    say(tool("rules_get"), lookup("303")),
    gated("other", say(SUBMIT)),
    gated("expired", say(to("pricing"))),
  );
  await openBoard(QUIT);
  await start(QUIT, "c13", { notes: NOTES });
  await received(before + 2, "c13-second-request");
  const outcome = await mark("other-s70cother");
  // 第二个窗口关掉以后，让这个窗口回到最前。
  await mark("start");
  await check(outcome === "finish", "c13-other-process-can-only-look");
  await check(
    (await jobOf(QUIT)).status === "running" &&
      Boolean(running()) &&
      (await posts()) === before + 2,
    "c13-this-run-is-not-disturbed",
  );
  await open("other");
  await received(before + 3, "c13-goes-on");
  await wait(() => shows({ 轮数: "已完成 2 轮" }), "c13-progress-goes-on");
}

/** 休眠期间没有续租，超过十五分钟。这里直接把续租时间改到很久以前。 */
async function leaseExpired() {
  await check(
    (await mark("seed-s70c-expire")) === "1",
    "c15-lease-is-made-to-expire",
  );
  await open("expired");
  const text = await ended(QUIT, "c15");
  await check(
    text.includes(
      "已结束：任务被暂停、改派、重跑或取消，或锁定到期。以卡片现在的状态为准。",
    ),
    "c15-says-the-task-is-no-longer-its-own",
  );
  await cardShots(QUIT, "lease-lost", pair);
  await check(
    (await mark("seed-s70c-claim-303")) === "screening",
    "c15-can-be-claimed-again",
  );
}

async function quitWhileRunning() {
  const before = await posts();
  await jobScript({ end: "silent" });
  await openBoard(QUIT);
  await click("刷新", "c12-refresh");
  await start(QUIT, "c12", { notes: NOTES });
  await received(before + 1, "c12-first-request");
  await check(
    (await jobOf(QUIT)).status === "running",
    "c12-quits-while-running",
  );
}

// —— 第 7 阶段：退出后中断，到期后重新开始 ——

async function interrupted() {
  await openBoard(QUIT);
  await wait(() => result(QUIT), "c12-result");
  await mark("c12-result-text", result(QUIT));
  await check(
    / 开始：应用退出，运行中断。任务最多锁定 15 分钟，到期后可重新开始。$/.test(
      result(QUIT),
    ) && !running(),
    "c12-card-says-interrupted",
  );
  await cardShots(QUIT, "interrupted", views);
  await openDialog(QUIT, "c12-locked");
  await click("开始", "c12-locked-start", dialog());
  await wait(
    () =>
      visible(
        "没有开始：暂无可领取的选品任务。任务可能已被其他 Agent 领取、改派或暂停。领取最长锁定 15 分钟，到期后可再试。",
        dialog(),
      ),
    "c12-locked-until-the-lease-ends",
  );
  await tight("start-refused-locked");
  await closeDialog("c12-locked");

  await check(
    (await mark("seed-s70c-expire")) === "1",
    "c12-lease-is-made-to-expire",
  );
  await jobScript(...batch("303"));
  await start(QUIT, "c12-again", { notes: NOTES });
  const text = await ended(QUIT, "c12-again");
  await check(
    text.includes("已提交报告草稿，待评审。") &&
      columnOf(QUIT) === "待评审" &&
      (await numbers("303")) === (await numbers("300-deepseek")),
    "c12-can-be-finished-after-the-lease-ends",
  );
}

run(async () => {
  await large();
  chooseBackup();
  await readIds();
  if (PHASE === 1)
    await each(
      isolation,
      nothingSetUp,
      enableAi,
      noPriceNoCap,
      dialogReads,
      dialogReady,
      refusedAtStart,
    );
  else if (PHASE === 2)
    await each(
      startTheMain,
      progressFollows,
      awayAndBack,
      filteredOut,
      formStaysOpen,
      chatMeanwhile,
      costsAgree,
      handedToReview,
      numbersAgree,
      onlyThisTaskIsSent,
      () => nothingLeftBehind("c03"),
      usageOfBoth,
    );
  else if (PHASE === 3)
    await each(resultIsKept, restoredWhileRunning, anotherVendor);
  else if (PHASE === 4)
    await each(keyboardStop, priceMissing, focusStayedInView);
  else if (PHASE === 5) await each(settingsChange, readsThatFail, thirdVendor);
  else if (PHASE === 6)
    await each(secondProcess, leaseExpired, quitWhileRunning);
  else
    await each(
      interrupted,
      () => nothingLeftBehind("end"),
      () => usageMatches("end"),
    );
});
