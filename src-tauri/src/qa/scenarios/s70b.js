// phases: 2
// prepare 1: s70b-base
// 附带任务资料的对话（#70 第二个 PR）。
// 模型请求都发到回环服务，按脚本调用平台工具，见 qa/model.rs。单价固定为输入 $2、输出 $8。
// 1：没有配置模型服务；在任务看板和选品简化表附带任务、改为候选、移除；保存失败；只用键盘。
// 2：问成本：工具状态逐条出现，出处与简化表一致，三家厂商，用量，发出的内容。

const MODEL = "qa-model";
const KEY = "qa-synthetic-key";
const LABELS = {
  deepseek: "DeepSeek",
  openai: "ChatGPT（OpenAI）",
  anthropic: "Claude（Anthropic）",
};
/** 带工具的请求发到的路径，三家的格式不同。 */
const PATHS = {
  deepseek: "POST /chat/completions",
  openai: "POST /responses",
  anthropic: "POST /v1/messages",
};
const TASK = "类目节点：100:200:300";
/** 没有候选的任务，名称较长。 */
const EMPTY = "关键词：带盖可折叠收纳盒 大号三件套 客厅卧室办公室通用 附收纳袋";
const FIRST = { asin: "B0TEST0001", title: "合成样品甲 折叠收纳盒" };
/** 与 FIRST 共用一条证据，名称较长。 */
const SECOND = {
  asin: "B0TEST0002",
  title: "合成样品乙 带盖可折叠收纳盒三件套 适合客厅卧室与办公室",
};
const SHIP_ON = "2026-05-01";
/** 上面的发货日，淡季空运的到岸成本，美元。 */
const LANDED = "1.3571428571428571428571428571";
const COST = { name: "cost_estimate", arguments: { shipOn: SHIP_ON } };
const COST_TEXT =
  "{{cost_estimate /data/output/rows/0/offPeak/landed/amount 2}}";
const QUESTION =
  "按 2026-05-01 发货，到岸成本是多少？我的目标价是 15.99 美元。";
/** 三个数字依次来自试算、提问和编造。 */
const ANSWER = [
  "按 2026-05-01 发货，",
  `淡季到岸成本是 ${COST_TEXT} 美元。`,
  "你的目标价 15.99 美元可以参考。广告每件大约要 88.88 美元。",
];
const DRAFT = "还没发送的一句话";

/** 回环模型服务之后怎样回答。 */
const answer = (behavior) => mark("model-" + behavior);
/** 服务收到的模型请求，每行是方法和路径。读取模型列表是 GET，不计费，不算在内。 */
const sent = async () =>
  (await mark("requests"))
    .split("\n")
    .filter((line) => line.startsWith("POST"));
const posts = async () => (await sent()).length;

// —— 金额：一律换成微美元整数再比较 ——

function micros(text) {
  const [whole, part = ""] = (text ?? "0").split(".");
  return Number(whole) * 1e6 + Number(part.padEnd(6, "0"));
}
const usd = (value) => (value / 1e6).toFixed(6).replace(/\.?0+$/, "");

/** 平台记录的全部请求，新的在前。 */
async function everyRequest() {
  const entries = [];
  for (let page = 1; ; page++) {
    const data = await invoke("list_model_requests", { page });
    entries.push(...data.entries);
    if (page * data.pageSize >= data.total) return entries;
  }
}
/** 每个 POST 都有一条记录，逐条相加等于月度合计，设置页显示的次数和费用与它们一致。 */
async function usageMatches(tag) {
  await openUsage(tag);
  const usage = await invoke("model_usage");
  const list = await everyRequest();
  const sum = (amount, ...kinds) =>
    list
      .filter(({ status }) => kinds.includes(status))
      .reduce((total, row) => total + micros(row[amount]), 0);
  const billed = list.filter(({ status }) => status !== "released");
  const counted = usage.byModel.reduce((total, row) => total + row.requests, 0);
  await mark(
    "usage-" + tag,
    `${await posts()} 个 POST，${list.length} 条记录，已用 $${usage.used}，预留 $${usage.pending}`,
  );
  await check(
    list.length === (await posts()) &&
      counted === billed.length &&
      micros(usage.used) === sum("costUsd", "settled") &&
      micros(usage.pending) === sum("estimatedUsd", "pending", "unknown") &&
      says(`估算已用 $${usage.used}`, month()) &&
      usage.byModel.every(({ provider, requests }) =>
        says(`${LABELS[provider]} · ${MODEL} ${requests} 次`, month(), true),
      ),
    tag + "-usage-matches-the-server",
  );
  return usage;
}

// —— 设置页 ——

const part = (id) => find(`[aria-labelledby="${id}"]`)[0];
const card = () => part("model-usage-heading");
const month = () => part("model-usage-month");
const says = (text, scope = card(), joined = false) =>
  joined ? clean(scope.innerText).includes(text) : visible(text, scope);
/** 先离开设置页再回来，数字一定是重新读取的。 */
async function openUsage(tag) {
  await nav("overview");
  await nav("settings");
  await wait(month, tag + "-usage");
}
const capForm = () => region("每月上限");
async function saveCap(value, tag) {
  fill(document.getElementById("model-cap"), value);
  await click("保存上限", tag, capForm());
  await wait(() => says("每月上限已保存。", capForm()), tag + "-saved");
}
async function savePrices() {
  const form = () => region("填写模型单价");
  for (const provider of ["deepseek", "openai", "anthropic"]) {
    const tag = "price-" + provider;
    if (provider !== "deepseek")
      await selectOption(field("模型服务", form()), LABELS[provider]);
    const values = { model: MODEL, input: "2", output: "8" };
    for (const [name, value] of Object.entries(values))
      fill(document.getElementById("model-price-" + name), value);
    await click("保存单价", tag, form());
    await wait(
      () => says(`${LABELS[provider]} · ${MODEL}`, region("当前单价")),
      tag + "-saved",
    );
  }
}
async function enableAi() {
  await nav("settings");
  for (const provider of ["openai", "anthropic", "deepseek"]) {
    await press(
      await wait(
        () => document.getElementById("ai-tab-" + provider),
        "ai-tab-" + provider,
      ),
    );
    fill(document.getElementById("ai-key"), KEY);
    await click("保存 API Key", "ai-key-" + provider);
    await wait(
      () =>
        visible("API Key 已保存到系统钥匙串。") && visible("共 1 个可用模型。"),
      "ai-key-saved-" + provider,
    );
  }
  const [enabled] = find("label")
    .filter((el) => clean(el.textContent).startsWith("启用 AI 服务"))
    .map((el) => el.control);
  await press(enabled);
  await click("保存并改用 DeepSeek", "ai-enable");
  await wait(
    () => visible(`设置已保存。正在使用 DeepSeek · ${MODEL}`),
    "ai-enabled",
  );
}

// —— 对话 ——

/** 右侧对话栏和「AI 对话」页是同一个元素。 */
const chat = () => document.getElementById("chat-panel");
const panel = () => region("对话");
const toggle = () =>
  find("header button").find((el) => clean(el.textContent) === "对话");
const box = () => field("消息", chat());
const area = () => region("对话消息").parentElement;
const replies = () => find('article[aria-label="模型回复"]', chat());
const last = () => replies().at(-1);
const answering = () => visible("正在生成…按 Esc 停止", chat());
/** 这个会话的错误，和「附带的资料已失效」不同。 */
const reason = () => find('[role="alert"] > span', chat())[0];
const problem = () => clean(reason()?.textContent) || undefined;
/** 生成途中逐条列出的工具状态。 */
const working = () =>
  find('ul[aria-label="工具执行状态"] > li', chat()).map((el) =>
    clean(el.textContent),
  );
/** 发送前写明这次会发出什么、发给谁。 */
const disclosure = () =>
  clean(
    document.getElementById(box().getAttribute("aria-describedby")).textContent,
  );
const named = ({ asin, title }) => `候选 ${asin}「${title}」`;
const taskNamed = (title) => `任务「${title}」`;
const attached = (name) => visible("已附带" + name, chat());
const offer = (name) => button("附带当前" + name, chat());
const offers = () =>
  find("button", chat()).filter((el) =>
    clean(el.textContent).startsWith("附带当前"),
  );
const TOLD = {
  plain: (vendor) =>
    `只发送你输入的内容和本会话历史，不附带客户、报价等业务数据；发往 ${vendor}。`,
  data: (scope, vendor) =>
    `本次会附带${scope}、成本试算、报告草稿、用量记录、已确认的货代报价和筛选规则，连同你输入的内容和本会话历史发往 ${vendor}。不附带客户、询盘、客户报价、样品和订单。`,
  task: (title, vendor) =>
    TOLD.data(`任务「${title}」的资料：候选、指标、证据原文`, vendor),
  candidate: ({ asin }, vendor) =>
    TOLD.data(
      `任务「${TASK}」中候选 ${asin} 的资料：指标、证据原文（还包含其他商品的只附编号、来源、工具和时间）`,
      vendor,
    ),
};

async function openPanel(tag) {
  if (!panel()) await press(toggle());
  await wait(panel, tag + "-panel");
}
/** 在对话栏里新建一个会话。 */
async function newChat(provider = "deepseek") {
  await openPanel("new");
  await click("新建对话", "chat-new", chat());
  await wait(() => visible("在下方输入第一条消息。", chat()), "chat-new-empty");
  if (provider === "deepseek") return;
  await selectOption(field("模型服务", chat()), LABELS[provider]);
  await wait(
    () => clean(field("模型服务", chat()).textContent) === LABELS[provider],
    "chat-provider",
  );
}
/** 任务看板上这个任务的操作按钮。 */
const onCard = (title) =>
  find('[role="group"]').find((el) =>
    nameOf(el).startsWith(`操作：${title}（`),
  );
/** 简化表里这个候选的「在对话里问」。 */
const onRow = ({ title }) => button(`在对话里问「${title}」`);
/** 在简化表里点候选的「在对话里问」，再附带它。 */
async function attachCandidate(candidate) {
  if (navButton("ops-shortlist").getAttribute("aria-current") !== "page")
    await nav("ops-shortlist");
  await press(await wait(() => onRow(candidate), "row"));
  await press(await wait(() => offer(named(candidate)), "candidate-offered"));
  await wait(() => attached(named(candidate)), "candidate-attached");
}
async function send(content, tag) {
  fill(box(), content);
  await click("发送", tag + "-send", chat());
}
/** 发送后等这一次结束，返回新的回复。 */
async function ask(content, tag) {
  const before = replies().length;
  await send(content, tag);
  await wait(
    () => !answering() && (replies().length > before || problem()),
    tag + "-ended",
  );
  return replies()[before];
}

/** 回复正文里标注过的数字：[文字, 标注]，能点开出处的标注是 sourced。 */
const marks = (reply) =>
  [...reply.querySelector(".whitespace-pre-wrap").children].map((el) =>
    el.tagName === "BUTTON"
      ? [clean(el.textContent), "sourced"]
      : [clean(el.firstChild.textContent), clean(el.lastChild.textContent)],
  );
const marked = (reply) =>
  marks(reply)
    .map(([text, label]) => `${parseFloat(text)}:${label}`)
    .join();

// —— 截图和键盘 ——

/** 超出视口，或内容比自己的框还宽。可以横向滚动的和会省略的不算。 */
const overflowing = () =>
  find("*", dialog() ?? panel() ?? document.querySelector("main")).filter(
    (el) => {
      const { left, right } = el.getBoundingClientRect();
      return (
        !el.closest(".sr-only, .overflow-x-auto, .truncate") &&
        (left < -1 ||
          right > innerWidth + 1 ||
          (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1))
      );
    },
  );
const wide = new Set();
const measure = () => {
  for (const el of overflowing())
    wide.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
};
async function fits(name) {
  if (wide.size) await mark("wide-" + name, [...wide].join("\n"));
  await check(!wide.size, "fits-" + name);
}
/** 两种窗口、两种主题各一张。 */
async function views(name, before) {
  await shots(name, async () => {
    await before?.();
    measure();
  });
  await fits(name);
}
/** 900×600 深色和大窗口浅色各一张。 */
async function pair(name, before) {
  for (const small of [true, false]) {
    await size(small);
    await theme(small);
    await before?.();
    measure();
    await snap(`${name}-${small ? "small-dark" : "large-light"}`, false);
  }
  await theme(false);
  await fits(name);
}
/** 消息区滚到这条回复的开头。 */
const toReply = (reply) => () => {
  area().scrollTop +=
    reply().getBoundingClientRect().top - area().getBoundingClientRect().top;
};

/** 只按 Tab，直到焦点落在目标上；焦点每次都应当在窗口里看得见。 */
const unseen = new Set();
async function tabTo(target, tag, step = "Tab") {
  for (let presses = 0; presses < 80; presses++) {
    if (focused(target())) return;
    await mark("key-" + step);
    await pause(60);
    const el = document.activeElement;
    const { top, bottom, height } = el.getBoundingClientRect();
    if (el !== document.body && height && (bottom < 1 || top > innerHeight - 1))
      unseen.add(nameOf(el) || clean(el.textContent));
  }
  stage = tag;
  throw Error("unreachable");
}
async function focusStayedInView() {
  if (unseen.size) await mark("unseen-focus", [...unseen].join("\n"));
  await check(!unseen.size, "keyboard-focus-stays-in-view");
}

// —— 第 1 阶段：附带、改选、移除 ——

async function isolation() {
  const root = await mark("dir");
  const paths = await invoke("workspace_status");
  await check(
    [paths.databasePath, paths.attachmentsPath, paths.safetyBackupsPath].every(
      (path) => path.startsWith(root),
    ),
    "data-in-temp-dir",
  );
  const { credentials } = await invoke("ai_status");
  await check(
    credentials.every(({ stored, error }) => !stored && !error),
    "no-real-model-keys",
  );
}

async function withoutAi() {
  await nav("ops-board");
  await wait(() => onCard(TASK), "board");
  await press(toggle());
  await wait(
    () => panel() && visible("还不能开始对话", panel()),
    "panel-without-ai",
  );
  await check(
    visible("AI 服务未启用。请先在设置页启用 AI", panel()) &&
      visible("在此之前这里不会发出任何请求。", panel()) &&
      !(await posts()),
    "panel-says-ai-is-off",
  );
  await pair("panel-no-ai");
}

async function attachTask() {
  await nav("ops-board");
  await wait(() => onCard(TASK), "board-again");
  await openPanel("board");
  await wait(() => button("新建对话", chat()), "panel-ready");
  await check(
    visible("新建一个对话，就可以向模型提问", chat()),
    "panel-has-no-session-yet",
  );
  await pair("panel-no-session");
  await newChat();
  await mark(
    "first-chat-focus",
    document.activeElement.outerHTML.slice(0, 200),
  );
  await check(
    !offers().length && disclosure() === TOLD.plain("DeepSeek"),
    "nothing-offered-before-asking",
  );

  await click("在对话里问", "ask-task", onCard(TASK));
  await wait(() => offer(taskNamed(TASK)), "task-offered");
  await check(
    focused(box()) &&
      !visible("已附带", chat()) &&
      disclosure() === TOLD.plain("DeepSeek"),
    "task-is-only-offered",
  );

  // 附带没有保存成功：说明原因，写到一半的消息还在。
  fill(box(), DRAFT);
  await mark("failsave-chat_sessions");
  await press(offer(taskNamed(TASK)));
  const failure = () =>
    find('p[role="alert"]', chat()).map((el) => clean(el.textContent))[0];
  await wait(failure, "attach-failed");
  await mark("attach-failure", failure());
  await check(
    !visible("已附带", chat()) &&
      Boolean(offer(taskNamed(TASK))) &&
      box().value === DRAFT,
    "failed-attach-keeps-the-draft",
  );
  await pair("attach-failed");
  await mark("savesok-chat_sessions");
  await press(offer(taskNamed(TASK)));
  await wait(() => attached(taskNamed(TASK)), "task-attached");
  await check(
    !failure() &&
      !offers().length &&
      focused(box()) &&
      box().value === DRAFT &&
      disclosure() === TOLD.task(TASK, "DeepSeek"),
    "attached-task-says-what-is-sent",
  );
  await views("attached-task");
}

async function attachCandidates() {
  await nav("ops-shortlist");
  await wait(() => onRow(FIRST), "shortlist");
  await check(
    Boolean(panel()) && attached(taskNamed(TASK)) && !offers().length,
    "panel-stays-open-on-the-shortlist",
  );
  await press(onRow(FIRST));
  await wait(() => offer(named(FIRST)), "first-offered");
  await check(attached(taskNamed(TASK)), "candidate-is-only-offered");
  await press(offer(named(FIRST)));
  await wait(() => attached(named(FIRST)), "first-attached");
  await check(
    disclosure() === TOLD.candidate(FIRST, "DeepSeek") &&
      Boolean(offer(taskNamed(TASK))) &&
      box().value === DRAFT,
    "attached-candidate-says-what-is-sent",
  );
  await views("attached-candidate");

  await press(onRow(SECOND));
  await press(await wait(() => offer(named(SECOND)), "second-offered"));
  await wait(() => attached(named(SECOND)), "second-attached");
  await check(
    disclosure() === TOLD.candidate(SECOND, "DeepSeek"),
    "candidate-can-be-changed",
  );
  await pair("attached-long-name");

  await click("移除附带的资料", "remove", chat());
  await wait(() => !visible("已附带", chat()), "removed");
  await check(
    focused(box()) &&
      box().value === DRAFT &&
      disclosure() === TOLD.plain("DeepSeek"),
    "removed-says-only-text-is-sent",
  );
  await pair("removed");

  // 没有候选的任务也能附带，名称较长。
  await nav("ops-board");
  await click("在对话里问", "ask-empty-task", onCard(EMPTY));
  await press(await wait(() => offer(taskNamed(EMPTY)), "empty-offered"));
  await wait(() => attached(taskNamed(EMPTY)), "empty-attached");
  await pair("attached-long-task");
  await click("移除附带的资料", "remove-empty", chat());
  await wait(() => !visible("已附带", chat()), "empty-removed");
  await click("关闭对话", "panel-close", chat());
  await wait(() => !panel(), "panel-closed");
}

/** 900×600，从导航开始只用键盘：附带任务、改为候选、移除、收起。 */
async function byKeyboard() {
  await size(true);
  navButton("ops-board").focus();
  await key("Enter");
  const askTask = () => button("在对话里问", onCard(TASK));
  await wait(askTask, "kb-board");
  await tabTo(askTask, "kb-ask-task");
  await key("Enter");
  await wait(() => panel() && focused(box()), "kb-panel");
  await tabTo(() => offer(taskNamed(TASK)), "kb-task-offer", "ShiftTab");
  await key("Enter");
  await wait(
    () => attached(taskNamed(TASK)) && focused(box()),
    "kb-task-attached",
  );
  await key("Escape");
  await wait(() => !panel() && focused(askTask()), "kb-panel-closed");
  await check(true, "escape-returns-to-the-board-button");

  navButton("ops-shortlist").focus();
  await key("Enter");
  await wait(() => onRow(FIRST), "kb-shortlist");
  await tabTo(() => onRow(FIRST), "kb-ask-candidate");
  await key("Space");
  await wait(() => panel() && focused(box()), "kb-panel-again");
  await tabTo(() => offer(named(FIRST)), "kb-candidate-offer", "ShiftTab");
  await key("Enter");
  await wait(
    () => attached(named(FIRST)) && focused(box()),
    "kb-candidate-attached",
  );
  await snap("kb-candidate-attached", false);
  await tabTo(() => button("移除附带的资料", chat()), "kb-remove", "ShiftTab");
  await key("Enter");
  await wait(() => !visible("已附带", chat()) && focused(box()), "kb-removed");
  await key("Escape");
  await wait(() => !panel() && focused(onRow(FIRST)), "kb-closed-again");
  await check(!(await posts()), "attaching-by-keyboard-sends-nothing");
  await focusStayedInView();
  await size(false);
}

// —— 第 2 阶段：问成本 ——

/** 重启后第一次打开对话栏。 */
async function firstOpen() {
  await nav("ops-shortlist");
  await wait(() => onRow(FIRST), "shortlist");
  await held(async () => {
    await press(toggle());
    await wait(
      () => visible("正在读取会话…", panel()),
      "sessions-loading",
      3000,
    );
    await snap("sessions-loading", false);
  });
  await wait(box, "sessions-read");
}

/** 工具状态按执行顺序逐条出现：占住业务库，正在执行的那一条就停在画面上。 */
async function toolsOneByOne() {
  await newChat();
  await attachCandidate(FIRST);
  const before = await posts();
  await script(
    { delay: 1500, text: ["先试算成本。"], calls: [COST], end: "ok-2000-100" },
    {
      delay: 3000,
      calls: [{ name: "data_query", arguments: { kind: "metrics" } }],
      end: "ok-3000-50",
    },
    { delay: 1500, text: ANSWER, end: "ok-4000-200" },
  );
  await send(QUESTION, "cost");
  const arrived = (count) =>
    wait(async () => (await posts()) === before + count, "round-" + count);
  await arrived(1);
  await held(async () => {
    await wait(
      () => working().join() === "正在试算成本…",
      "cost-running",
      3500,
    );
    await snap("tool-running-1", false);
  });
  await arrived(2);
  await check(
    working().join() === "试算成本完成" &&
      visible("先试算成本。", chat()) &&
      visible("数字在生成完成后核对出处", chat()),
    "first-tool-is-listed-when-done",
  );
  await held(async () => {
    await wait(
      () => working().join() === "试算成本完成,正在查询任务数据…",
      "query-running",
      4000,
    );
    await snap("tool-running-2", false);
  });
  await arrived(3);
  await check(
    working().join() === "试算成本完成,查询任务数据完成",
    "tools-are-listed-in-order",
  );
  await wait(() => !answering() && last(), "cost-answered");
  await check(
    (await posts()) === before + 3 && !problem(),
    "one-reply-three-requests",
  );
}

/** 平台给出的、用户写过的和编造的数字分开标注；费用是三次请求之和。 */
async function numbersAreChecked() {
  const reply = last();
  await mark("cost-reply", reply.innerText);
  await check(
    marked(reply) === "1.36:sourced,15.99:你输入的,88.88:未核实" &&
      visible("有 1 个数字没有平台出处，请勿直接采用。", reply) &&
      visible("带下划线的数字与平台给出的一致", reply),
    "every-number-says-where-it-is-from",
  );
  // (2000 + 3000 + 4000) × 2 + (100 + 50 + 200) × 8 = 20800 微美元。
  await check(
    visible("平台工具：试算成本完成、查询任务数据完成", reply) &&
      visible("输入 9000 · 输出 350 tokens", reply) &&
      visible("估算 $0.0208", reply),
    "reply-adds-up-its-requests",
  );
  await views("reply", toReply(last));
}

/** 回复里的成本、出处窗口、简化表同一发货日的结果和发给模型的工具结果一致。 */
async function sourceOfTheCost() {
  const number = () => find("button[aria-label^='1.36']", last())[0];
  await mark("break-ops_calculations");
  await press(number());
  await wait(() => visible("读取出处失败：", dialog()), "source-failed");
  await pair("source-failed");
  await mark("heal-ops_calculations");
  await click("重试", "source-retry", dialog());
  const calculated = `平台计算（cost.estimate，${SHIP_ON}）`;
  await wait(() => visible(calculated, dialog()), "source-read");
  await mark("cost-source", dialog().innerText);
  await check(
    visible("出处：1.36（试算成本）", dialog()) &&
      visible("freight_quote/air/off_peak 第 1 版（2026-01-01 起）", dialog()),
    "cost-shows-its-calculation-and-parameters",
  );
  await views("source");
  await key("Escape");
  await wait(() => !dialog() && focused(number()), "source-closed");
  await held(async () => {
    await press(number());
    await wait(
      () => visible("正在读取出处…", dialog()),
      "source-loading",
      3000,
    );
    await snap("source-loading", false);
  });
  await wait(() => visible(calculated, dialog()), "source-read-again");
  await click("关闭", "source-close", dialog());

  fill(field("计划发货日期"), SHIP_ON);
  const cell = await wait(
    () =>
      find("button").find((el) =>
        el
          .getAttribute("aria-label")
          ?.startsWith(`${FIRST.title} 淡季 到岸成本 ≈1.3571 USD`),
      ),
    "shortlist-cost",
  );
  await pair("beside-the-shortlist", () => {
    cell.scrollIntoView({ block: "center", inline: "center" });
    toReply(last)();
  });
  await press(cell);
  await wait(() => dialog(), "shortlist-source");
  await check(
    visible(`计划发货日 ${SHIP_ON} · air · 平台按生效参数试算`, dialog()) &&
      visible(`${LANDED} USD`, dialog()),
    "shortlist-has-the-same-cost",
  );
  await snap("shortlist-source", false);
  await click("关闭", "shortlist-source-close", dialog());

  const [, , { body }] = await bodies(3);
  const results = body.messages
    .filter(({ role }) => role === "tool")
    .map(({ content }) => JSON.parse(content));
  const { id } = (await invoke("list_ops_board")).find(
    ({ title }) => title === TASK,
  );
  const view = await invoke("get_ops_shortlist", {
    taskId: id,
    asOf: SHIP_ON,
    options: { channel: null, dailySales: null },
  });
  const row = view.rows.find(({ asin }) => asin === FIRST.asin);
  await check(
    results[0].data.output.rows[0].offPeak.landed.amount === LANDED &&
      row.cost.offPeak.values.landed.amount === LANDED &&
      Number(LANDED).toFixed(2) === "1.36",
    "tool-reply-and-shortlist-agree",
  );
}

run(async () => {
  if (PHASE === 1) {
    await isolation();
    await withoutAi();
    await enableAi();
    await openUsage("setup");
    await saveCap("5", "cap");
    await savePrices();
    await attachTask();
    await attachCandidates();
    await byKeyboard();
  } else {
    await firstOpen();
    await toolsOneByOne();
    await numbersAreChecked();
    await sourceOfTheCost();
    await usageMatches("asked");
  }
});
