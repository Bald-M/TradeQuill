// phases: 7
// prepare 1: s70b-base
// prepare 7: s70b-gone
// 附带任务资料的对话（#70 第二个 PR）。
// 模型请求都发到回环服务，按脚本调用平台工具，见 qa/model.rs。单价固定为输入 $2、输出 $8。
// 1：没有配置模型服务；在任务看板和选品简化表附带任务、改为候选、移除；保存失败；只用键盘。
// 2：问成本：工具状态逐条出现，出处与简化表一致。
// 3：重启后仍在；另外两家厂商；调用记录；只附带一个候选时发出的内容。
// 4：停止、断开、额度不够、停用内置 Agent、保存失败。
// 5：重启后仍能看到；读取失败；附到任务，在任务卡片查看和撤回。
// 6：后台仍在生成；生成途中恢复备份、加载数据库、改模型设置；窄窗口的焦点；流程任务。
// 7：附带的任务已删除；页面和对话栏并排时，一边保存完不打断另一边的输入。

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
const MARKS = "1.36:sourced,15.99:你输入的,88.88:未核实";
const CALCULATED = `平台计算（cost.estimate，${SHIP_ON}）`;
const DRAFT = "还没发送的一句话";
/** 先说一句话再试算成本，多数回复的第一轮都这样。 */
const TRY = { text: ["先试算成本。"], calls: [COST], end: "ok-2000-100" };
/** 花掉 0.132 美元的用量：10000 × 2 + 14000 × 8 微美元。 */
const BIG = "ok-10000-14000";
const NEVER = { text: ["不应该收到这一句。"] };
const LATE = "迟到的回复。";
const STOPPED = "已停止生成（手动停止，或 AI 设置、API Key、本地数据已更改）。";
const SWITCHED_OFF =
  "内置 Agent 已停用，不能使用任务资料。请在「Agent 与数据源」中启用，或移除附带的资料。";
/** 第 4 阶段各个会话的第一句话，会话就以它为名，重启后按它找。 */
const ASKED = {
  escape: "生成途中按 Esc 停止",
  silent: "第二次请求一直没有回应",
  dropped: "第二次请求断开",
  second: "上限不够第二次请求",
  empty: "第一轮没有文字就不够了",
  first: "上限不够第一次请求",
  unsaved: "提问没有保存成功",
  off: "生成途中停用内置 Agent",
  plain: "停用后的普通对话",
};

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
    `本次会附带${scope}、成本试算、首批方案、报告草稿、用量记录、已确认的货代报价和筛选规则，连同你输入的内容和本会话历史发往 ${vendor}。不附带客户、询盘、客户报价、样品和订单。`,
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
const beside = () => matchMedia("(min-width: 80rem)").matches;
/** 页面有没有滚动条都并排的宽度，见步骤 wide。 */
async function wide() {
  await mark("wide");
  await wait(beside, "wide-window");
  await pause(300);
}
/** 对话栏与页面并排的宽度。总是显示滚动条的 macOS 上，页面有滚动条时 1280 还不够。 */
async function large() {
  await size(false);
  if (!beside()) await wide();
}
const spill = new Set();
/** 每种窗口和主题各一张，[窄窗口, 深色]。before 在每张图之前滚动或核对。 */
async function capture(name, kinds, before) {
  for (const [small, dark] of kinds) {
    await (small ? size(true) : large());
    await theme(dark);
    await before?.();
    for (const el of overflowing())
      spill.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
    await snap(
      `${name}-${small ? "small" : "large"}-${dark ? "dark" : "light"}`,
      false,
    );
  }
  await large();
  await theme(false);
  if (spill.size) await mark("spill-" + name, [...spill].join("\n"));
  const fits = !spill.size;
  spill.clear();
  await check(fits, "fits-" + name);
}
const views = (name, before) =>
  capture(
    name,
    [
      [false, false],
      [false, true],
      [true, true],
      [true, false],
    ],
    before,
  );
const pair = (name, before) =>
  capture(
    name,
    [
      [true, true],
      [false, false],
    ],
    before,
  );
/** 最挤的一种：900×600，深色。 */
const tight = (name, before) => capture(name, [[true, true]], before);

/** 900×600 时消息区至少 128 像素高，内容更长也能滚到两头；输入区能滚到最后一行；都在对话栏以内。 */
async function panelFits(tag) {
  const composer = box().closest(".overflow-y-auto");
  const edge = panel().getBoundingClientRect();
  const inside = (el) => {
    const { top, bottom, left, right } = el.getBoundingClientRect();
    return (
      top >= edge.top &&
      left >= edge.left &&
      bottom <= Math.min(edge.bottom, innerHeight) &&
      right <= Math.min(edge.right, innerWidth)
    );
  };
  const reachesBothEnds = async (el) => {
    el.scrollTop = 0;
    await pause(80);
    const start = el.scrollTop;
    el.scrollTop = el.scrollHeight;
    await pause(80);
    return start === 0 && el.scrollHeight - el.clientHeight - el.scrollTop < 2;
  };
  await mark(
    "panel-" + tag,
    [area(), composer]
      .map((el) => `${el.clientHeight} / ${el.scrollHeight}`)
      .join("，"),
  );
  await check(
    innerHeight <= 601 &&
      area().clientHeight >= 128 &&
      area().scrollHeight > area().clientHeight &&
      (await reachesBothEnds(area())) &&
      (await reachesBothEnds(composer)) &&
      [area(), composer].every(inside),
    "panel-fits-" + tag,
  );
  composer.scrollTop = 0;
  // 停在回复开头，截图能看到消息。
  toReply(last)();
}
/** 小窗口的「AI 对话」页要滚动整页才看得到会话内容。 */
const onPage = (el, block) => () => el().scrollIntoView({ block });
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
  await large();
}

/** 默认窗口的宽度是 1280，记下这时是不是并排。 */
async function defaultWindow() {
  await size(false);
  await nav("ops-shortlist");
  await wait(() => onRow(FIRST), "default-window");
  await openPanel("default");
  await mark(
    "default-width",
    `窗口 ${innerWidth}，去掉滚动条 ${document.documentElement.clientWidth}，${beside() ? "并排" : "盖住页面"}`,
  );
  await snap("default-window", false);
  await click("关闭对话", "default-close", chat());
  await large();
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
    marked(reply) === MARKS &&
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
  await wait(() => visible(CALCULATED, dialog()), "source-read");
  await mark("cost-source", dialog().innerText);
  await check(
    visible("出处：1.36 美元（试算成本）", dialog()) &&
      visible("freight_quote/air/off_peak 第 1 版（2026-01-01 起）", dialog()),
    "cost-shows-its-calculation-and-parameters",
  );
  await pair("source");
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
  await wait(() => visible(CALCULATED, dialog()), "source-read-again");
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

// —— 会话 ——

/** 会话名称是第一条消息的前 30 个字。 */
const titled = (text) =>
  [...text].length > 30 ? [...text].slice(0, 30).join("") + "…" : text;
const log = () => region("对话消息");
/** 「AI 对话」页左侧列表里的会话。 */
const listed = (title) =>
  find("button", chat()).find(
    (el) => clean(el.firstElementChild?.textContent) === title,
  );
async function openSession(question) {
  if (navButton("chat").getAttribute("aria-current") !== "page")
    await nav("chat");
  await press(await wait(() => listed(titled(question)), "session-listed"));
  await wait(() => visible(question, log()), "session-read");
}
const chosenIn = (label, scope) => clean(field(label, scope).textContent);
/** 在对话栏里换到另一个会话。 */
async function switchTo(question) {
  await selectOption(field("会话", chat()), titled(question));
  await wait(() => visible(question, log()), "session-switched");
}
/** 附带第一个候选，按脚本回答，把问题发出去。 */
async function askFirst(question, tag, ...rounds) {
  if (navButton("ops-shortlist").getAttribute("aria-current") !== "page")
    await nav("ops-shortlist");
  await newChat();
  await attachCandidate(FIRST);
  await script(...rounds);
  await send(question, tag);
}
const received = (count, tag) =>
  wait(async () => (await posts()) === count, tag);
/** 这一次以错误结束。 */
async function ended(tag) {
  await wait(() => !answering() && problem(), tag);
  await mark("reason-" + tag, problem());
}
const has = (scope, ...texts) => texts.every((text) => visible(text, scope));

// —— 第 3 阶段：重启后仍在，另外两家厂商，发出的内容 ——

async function replyIsKept() {
  await openSession(QUESTION);
  await wait(() => last(), "kept-reply");
  await check(
    marked(last()) === MARKS &&
      has(last(), "平台工具：试算成本完成、查询任务数据完成") &&
      has(last(), "估算 $0.0208") &&
      attached(named(FIRST)),
    "reply-is-kept-after-restart",
  );
  await pair("kept-on-the-page", onPage(last, "start"));
  await press(find("button[aria-label^='1.36']", last())[0]);
  await wait(() => visible(CALCULATED, dialog()), "kept-source");
  await check(true, "source-is-kept-after-restart");
  await click("关闭", "kept-source-close", dialog());
}

/** 三家的请求格式不同，成本数字、标注和费用都一样。DeepSeek 见上一阶段。 */
async function otherVendors() {
  await nav("ops-shortlist");
  await wait(() => onRow(FIRST), "vendors");
  for (const provider of ["openai", "anthropic"]) {
    const tag = "ask-" + provider;
    await newChat(provider);
    await attachCandidate(FIRST);
    await check(
      disclosure() === TOLD.candidate(FIRST, LABELS[provider]),
      tag + "-says-who-gets-it",
    );
    const before = await posts();
    await script(TRY, { text: ANSWER, end: "ok-4000-200" });
    const reply = await ask(`${LABELS[provider]}：${QUESTION}`, tag);
    const [, { body }] = await bodies(2);
    await check(
      !problem() &&
        marked(reply) === MARKS &&
        has(reply, "平台工具：试算成本完成", "估算 $0.0144") &&
        has(reply, `${LABELS[provider]} · ${MODEL}`) &&
        (await sent()).slice(before).join() ===
          [PATHS[provider], PATHS[provider]].join() &&
        JSON.stringify(body).includes(LANDED),
      tag + "-has-the-same-cost",
    );
    await tight(tag, toReply(last));
  }
}

async function auditNamesTheAgent() {
  await nav("ops-agents");
  const rows = () =>
    find("tbody tr", part("audit-heading")).map((row) =>
      [...row.children].slice(1).map((el) => clean(el.textContent)),
    );
  await wait(() => rows().length, "audit");
  await mark("audit", rows().join("\n"));
  await check(
    rows().some(
      ([name, tool, result]) =>
        name === "内置 Agent" && tool === "cost_estimate" && result === "成功",
    ),
    "audit-lists-the-builtin-agent",
  );
  await click("关闭对话", "audit-panel-close", chat());
  await pair("audit", () =>
    part("audit-heading").scrollIntoView({ block: "start" }),
  );
}

/** 把每种资料都读一遍，发出的请求里没有同一任务的另一个商品，也没有个人业务数据和密钥。 */
async function oneCandidateOnly() {
  const query = (kind, more) => ({
    name: "data_query",
    arguments: { kind, ...more },
  });
  const note = "这条证据还包含其他商品，原文没有提供。";
  const question = "把这个候选的资料都读一遍";
  await askFirst(
    question,
    "one-candidate",
    {
      calls: [
        COST,
        ...["snapshots", "metrics", "evidence"].map((kind) => query(kind)),
        ...["costs", "reports", "usage"].map((kind) => query(kind)),
        { name: "metrics_summary", arguments: { metric: "price" } },
      ],
    },
    {
      calls: [
        query("costLines", {
          calculationId: "{{cost_estimate /data/calculationId}}",
        }),
        { name: "rules_get" },
        { name: "rules_evaluate", arguments: { rule: "market" } },
        { name: "cache_lookup", arguments: { tool: "asin_list" } },
      ],
    },
    { text: ["已经读完。"] },
  );
  await wait(() => !answering() && last(), "one-candidate-ended");
  await mark("one-candidate-tools", last().innerText);
  const text = JSON.stringify(await bodies(3));
  await mark(
    "one-candidate-sizes",
    (await bodies(3)).map(({ body }) => JSON.stringify(body).length).join(),
  );
  await check(
    !problem() &&
      has(last(), "已经读完。") &&
      text.includes(FIRST.asin) &&
      text.includes(FIRST.title) &&
      text.includes(note),
    "one-candidate-is-read-in-full",
  );
  await check(
    ![SECOND.asin, SECOND.title, "SAMPLE-", KEY].some((other) =>
      text.includes(other),
    ),
    "nothing-else-is-sent",
  );
  await tight("one-candidate", toReply(last));

  // 对照：附带整个任务时，同样的查询里有两个商品。
  await newChat();
  await press(onRow(FIRST));
  await press(await wait(() => offer(taskNamed(TASK)), "whole-task-offered"));
  await wait(() => attached(taskNamed(TASK)), "whole-task-attached");
  await script(
    { calls: [query("snapshots"), query("evidence")] },
    { text: ["已经读完。"] },
  );
  await ask("把整个任务的资料读一遍", "whole-task");
  const whole = JSON.stringify(await bodies(2));
  await check(
    whole.includes(SECOND.asin) &&
      whole.includes(SECOND.title) &&
      !whole.includes(note) &&
      !whole.includes("SAMPLE-"),
    "whole-task-has-both-products",
  );
}

// —— 第 4 阶段：停止、断开、额度不够、停用 ——

/** 已收到的内容保留，工具和费用照样列出，原因写在下面。 */
async function stopped() {
  let before = await posts();
  await askFirst(ASKED.escape, "escape", TRY, {
    text: [`淡季到岸成本是 ${COST_TEXT} 美元，`, "后面的没有收到。"],
    end: "hang",
  });
  await wait(() => visible("淡季到岸成本是 1.36 美元，", chat()), "streaming");
  await tight("streaming");
  box().focus();
  await key("Escape");
  await ended("escape");
  await check(
    Boolean(panel()) &&
      problem() === STOPPED &&
      marked(last()) === "1.36:sourced" &&
      has(last(), "已中断", "平台工具：试算成本完成") &&
      !visible("后面的没有收到", chat()) &&
      (await posts()) === before + 2,
    "escape-stops-and-keeps-what-arrived",
  );
  await pair("stopped");

  before = await posts();
  await askFirst(ASKED.silent, "silent", TRY, { end: "silent" });
  await received(before + 2, "silent-second");
  await click("停止", "silent-stop", chat());
  await ended("silent");
  await check(
    problem() === STOPPED && has(last(), "先试算成本。", "已中断"),
    "stop-button-ends-a-silent-request",
  );
}

/** 第二次请求断开后重新生成，换掉中断的那条。 */
async function dropped() {
  await askFirst(ASKED.dropped, "dropped", TRY, { end: "drop" });
  await ended("dropped");
  await check(
    has(last(), "先试算成本。", "已中断", "平台工具：试算成本完成"),
    "dropped-request-keeps-what-arrived",
  );
  await tight("dropped");
  await script(TRY, { text: [`到岸成本是 ${COST_TEXT} 美元。`] });
  await click("重新生成", "regenerate", reason().parentElement);
  await wait(
    () => !answering() && !problem() && last() && !has(last(), "已中断"),
    "regenerated",
  );
  await check(
    replies().length === 1 && marked(last()) === "1.36:sourced",
    "regenerating-replaces-the-broken-reply",
  );
}

/** 让每月上限只剩 left 微美元，再回到简化表。 */
async function leaveOnly(left, tag) {
  await openUsage(tag);
  const { used, pending } = await invoke("model_usage");
  await saveCap(usd(micros(used) + micros(pending) + left), tag);
}
const COSTS_TOO_MUCH =
  /^这次请求最多可能花费 \$[\d.]+，每月上限只剩 \$[\d.]+。/;

async function overTheCap() {
  // 第一次请求放得下，用掉 0.132 后第二次放不下。
  await leaveOnly(250000, "cap-second");
  let before = await posts();
  await askFirst(ASKED.second, "cap-second", { ...TRY, end: BIG }, NEVER);
  await ended("cap-second");
  await check(
    (await posts()) === before + 1 &&
      COSTS_TOO_MUCH.test(problem()) &&
      problem().includes("每月上限只剩 $0.118。") &&
      problem().endsWith("已停在这里，后续请求没有发送。") &&
      has(last(), "先试算成本。", "已中断", "平台工具：试算成本完成") &&
      has(last(), "估算 $0.132"),
    "second-request-over-the-cap-is-not-sent",
  );
  await pair("cap-second");
  await tight("cap-second-scrolled", () => panelFits("error"));

  await leaveOnly(250000, "cap-empty");
  before = await posts();
  await askFirst(ASKED.empty, "cap-empty", { calls: [COST], end: BIG }, NEVER);
  await ended("cap-empty");
  await check(
    (await posts()) === before + 1 &&
      problem().endsWith("已停在这里，后续请求没有发送。") &&
      has(last(), "没有收到正文", "已中断", "平台工具：试算成本完成") &&
      has(last(), "估算 $0.132") &&
      !button("附到任务", last()) &&
      !button("复制回复", last()),
    "no-text-still-lists-tools-and-cost",
  );
  await views("no-text", toReply(last));

  // 第一次就放不下：什么都不发，移除资料后普通对话放得下。
  await leaveOnly(125000, "cap-first");
  before = await posts();
  await askFirst(ASKED.first, "cap-first", NEVER);
  await ended("cap-first");
  await check(
    (await posts()) === before &&
      COSTS_TOO_MUCH.test(problem()) &&
      problem().endsWith(
        "附带资料的对话要预留更多，可以调高上限，或移除附带的资料后发送。未发送任何请求。",
      ) &&
      !replies().length &&
      visible(ASKED.first, log()),
    "first-request-over-the-cap-is-not-sent",
  );
  await pair("cap-first");
  await click("移除附带的资料", "cap-first-remove", chat());
  await wait(() => !visible("已附带", chat()), "cap-first-removed");
  await click("重试", "cap-first-retry", chat());
  await wait(() => !answering() && last(), "cap-first-answered");
  const [{ body }] = await bodies(1);
  await check(
    !problem() &&
      has(last(), "这是验收用的合成回复。") &&
      !body.tools &&
      (await posts()) === before + 1,
    "plain-chat-fits-the-same-cap",
  );
  await openUsage("cap-back");
  await saveCap("5", "cap-back");
}

/** 提问没有保存成功：不发送，文字回到输入框。 */
async function unsavedQuestion() {
  await nav("ops-shortlist");
  await newChat();
  await attachCandidate(FIRST);
  const before = await posts();
  await mark("failsave-chat_messages");
  await send(ASKED.unsaved, "unsaved");
  await ended("unsaved");
  await check(
    box().value === ASKED.unsaved &&
      !replies().length &&
      !visible(ASKED.unsaved, log()) &&
      (await posts()) === before,
    "unsaved-question-goes-back-to-the-input",
  );
  await tight("unsaved");
  await mark("savesok-chat_messages");
  await script({ text: ["保存好了。"] });
  await click("发送", "unsaved-again", chat());
  await wait(() => !answering() && last(), "unsaved-answered");
  await check(
    !problem() && has(last(), "保存好了。"),
    "saved-question-is-answered",
  );
}

const builtin = () =>
  find("button[aria-pressed]").find((el) => visible("内置 Agent", el));
async function switchAgent(action, state, tag) {
  await nav("ops-agents");
  await press(await wait(builtin, tag + "-agent"));
  await click(action, tag);
  await wait(
    () => clean(builtin().lastElementChild.textContent) === state,
    tag + "-done",
  );
}

/** 生成途中停用：停在下一次调用工具时。停用期间附带资料的不能发，普通对话照常。 */
async function agentOff() {
  let before = await posts();
  await askFirst(ASKED.off, "off", TRY, { delay: 9000, calls: [COST] }, NEVER);
  await received(before + 2, "off-second");
  await switchAgent("停用", "已停用", "agent-off");
  await check(answering(), "still-answering-when-switched-off");
  await nav("ops-shortlist");
  await ended("off");
  await check(
    (await posts()) === before + 2 &&
      problem() === SWITCHED_OFF &&
      has(last(), "先试算成本。", "已中断") &&
      has(last(), "平台工具：试算成本完成、试算成本失败：内置 Agent 已停用"),
    "switching-off-stops-at-the-next-tool",
  );
  await tight("off");

  before = await posts();
  await send(DRAFT, "off-again");
  await wait(() => !answering() && box().value === DRAFT, "off-refused");
  await check(
    problem() === SWITCHED_OFF &&
      !visible(DRAFT, log()) &&
      (await posts()) === before,
    "attached-chat-is-refused-while-off",
  );
  await pair("off-refused");

  await newChat();
  await check(!visible("已附带", chat()), "new-chat-has-nothing-attached");
  const plain = await ask(ASKED.plain, "off-plain");
  await check(
    !problem() &&
      has(plain, "这是验收用的合成回复。") &&
      (await posts()) === before + 1,
    "plain-chat-works-while-off",
  );

  await switchAgent("启用", "已启用", "agent-on");
  await nav("ops-shortlist");
  await switchTo(ASKED.off);
  await wait(() => box().value === DRAFT, "off-draft");
  await script(TRY, { text: [`到岸成本是 ${COST_TEXT} 美元。`] });
  await click("发送", "on-again", chat());
  await wait(() => !answering() && replies().length === 2, "on-answered");
  await check(
    !problem() && marked(last()) === "1.36:sourced",
    "attached-chat-works-after-switching-on",
  );
}

// —— 第 5 阶段：重启后仍能看到，附到任务 ——

async function readsThatFail() {
  await mark("break-chat_sessions");
  await nav("chat");
  await wait(() => visible("读取会话失败：", chat()), "sessions-failed");
  await tight("sessions-failed");
  await mark("heal-chat_sessions");
  await click("重试", "sessions-retry", chat());
  await wait(() => listed(ASKED.second), "sessions-read");
  await mark("break-chat_messages");
  await press(listed(ASKED.second));
  await wait(() => visible("读取消息失败：", chat()), "messages-failed");
  await tight(
    "messages-failed",
    onPage(() => button("重试", chat()), "center"),
  );
  await mark("heal-chat_messages");
  await click("重试", "messages-retry", chat());
  await wait(() => visible(ASKED.second, log()), "messages-read");
  await held(async () => {
    await press(listed(ASKED.escape));
    await wait(
      () => visible("正在读取消息…", chat()),
      "messages-loading",
      3000,
    );
    await snap("messages-loading", false);
  });
  await wait(() => visible(ASKED.escape, log()), "messages-loaded");
  await check(true, "failed-reads-can-be-retried");
}

/** 第 4 阶段停下的回复，重启后正文、标记、工具和费用都在。 */
async function stoppedRepliesAreKept() {
  const kept = {
    escape: ["淡季到岸成本是", "平台工具：试算成本完成"],
    second: ["先试算成本。", "平台工具：试算成本完成", "估算 $0.132"],
    empty: ["没有收到正文", "平台工具：试算成本完成", "估算 $0.132"],
    off: ["先试算成本。", "试算成本失败：内置 Agent 已停用"],
  };
  for (const [name, texts] of Object.entries(kept)) {
    await openSession(ASKED[name]);
    const reply = await wait(() => replies()[0], "kept-" + name);
    await mark("kept-" + name, log().parentElement.innerText);
    await check(
      has(reply, "已中断", ...texts),
      "stopped-reply-is-kept-" + name,
    );
    await tight(
      "kept-" + name,
      onPage(() => replies()[0], "end"),
    );
  }
}

const copy = (question) =>
  find("article", dialog()).find((el) => nameOf(el) === titled(question));
const copiesOf = (title) => button("已附对话", onCard(title));
const ANSWERED = [
  QUESTION,
  "淡季到岸成本是 1.36 美元",
  "15.99 美元 你输入的",
  "88.88 美元 未核实",
];
/** 副本里的提问、回复和数字标注与附上时相同。 */
const unchanged = () => {
  const [details] = find("details", copy(QUESTION));
  const text = clean(details.innerText).replace(/ /g, "");
  return (
    details.open &&
    ANSWERED.every((part) => text.includes(part.replace(/ /g, ""))) &&
    find("button[aria-label^='1.36']", details).length === 1
  );
};
async function openCopies(tag) {
  await press(await wait(() => copiesOf(TASK), tag));
  await wait(() => copy(QUESTION), tag + "-read");
  find("summary", copy(QUESTION))[0].click();
  await wait(() => find("details", copy(QUESTION))[0].open, tag + "-open");
  await pause(200);
}

async function attachToTask() {
  await nav("ops-board");
  await wait(() => onCard(TASK), "attach-board");
  await openPanel("attach");
  await switchTo(QUESTION);
  await wait(() => last() && marked(last()) === MARKS, "attach-session");
  const opener = () => button("附到任务", last());
  await held(async () => {
    await press(opener());
    await wait(
      () => visible("正在读取任务…", dialog()),
      "attach-loading",
      3000,
    );
    await snap("attach-loading", false);
  });
  await wait(() => field("附到哪个任务", dialog()), "attach-ready");
  await check(
    focused(button("取消", dialog())) &&
      chosenIn("附到哪个任务", dialog()) === TASK &&
      has(
        dialog(),
        "将写入团队运营数据，请勿包含客户资料、报价对象或密钥。",
        "已选 2 / 2 条",
        `标题：${titled(QUESTION)}`,
        QUESTION,
        "未核实",
      ),
    "attach-dialog-previews-the-copy",
  );
  await views("attach");
  await key("Escape");
  await wait(() => !dialog() && focused(opener()), "attach-cancelled");
  await check(
    (await mark("count-ops_task_conversations")) === "0",
    "cancelling-attaches-nothing",
  );

  await mark("break-ops_tasks");
  await press(opener());
  await wait(() => visible("读取任务失败：", dialog()), "attach-tasks-failed");
  await tight("attach-tasks-failed");
  await mark("heal-ops_tasks");
  await click("重试", "attach-tasks-retry", dialog());
  await wait(() => field("附到哪个任务", dialog()), "attach-tasks-read");

  // 一条都不选时不能附上。保存失败后选好的内容还在。
  for (const n of [1, 2]) await press(field(`附上第 ${n} 条`, dialog()));
  await check(
    has(dialog(), "已选 0 / 2 条") && !button("附到任务", dialog()),
    "nothing-chosen-cannot-be-attached",
  );
  await click("全选", "attach-all", dialog());
  await mark("failsave-ops_task_conversations");
  await click("附到任务", "attach-save", dialog());
  await wait(() => visible("没有附上：", dialog()), "attach-save-failed");
  await check(
    has(dialog(), "已选 2 / 2 条") &&
      chosenIn("附到哪个任务", dialog()) === TASK,
    "failed-attach-keeps-the-selection",
  );
  await tight("attach-save-failed");
  await mark("savesok-ops_task_conversations");
  await click("附到任务", "attach-save-again", dialog());
  await wait(() => !dialog(), "attached");
  await check(
    has(chat(), `已附到任务「${TASK}」。`) &&
      focused(button("已附到任务", last())),
    "attached-reply-says-so",
  );
  await pair("attached-notice");
  await tight("attached-scrolled", () => panelFits("attached"));
}

/** 任务卡片上的副本；原会话改名、删除后都不变。 */
async function copyStaysTheSame() {
  await click("关闭对话", "copies-panel-close", chat());
  await held(async () => {
    await press(copiesOf(TASK));
    await wait(
      () => visible("正在读取已附对话…", dialog()),
      "copies-loading",
      3000,
    );
    await snap("copies-loading", false);
  });
  await wait(() => copy(QUESTION), "copies-read");
  await key("Escape");
  await wait(() => !dialog() && focused(copiesOf(TASK)), "copies-closed");
  await openCopies("copies");
  await check(
    unchanged() && has(copy(QUESTION), "2 条消息"),
    "card-shows-the-attached-copy",
  );
  await views("copies");
  await press(find("button[aria-label^='1.36']", copy(QUESTION))[0]);
  await wait(() => visible(CALCULATED, dialog()), "copy-source");
  await check(true, "copy-opens-its-source");
  await click("关闭", "copy-source-close", dialog());
  await click("关闭", "copies-close", dialog());

  const renamed = "改过的名字";
  await openSession(QUESTION);
  await click(`重命名「${titled(QUESTION)}」`, "rename", chat());
  fill(field("会话名称", chat()), renamed);
  await click("保存名称", "rename-save", chat());
  await wait(() => listed(renamed), "renamed");
  await nav("ops-board");
  await openCopies("after-rename");
  await check(unchanged(), "renaming-leaves-the-copy");
  await click("关闭", "after-rename-close", dialog());
  await nav("chat");
  await click(`删除「${renamed}」`, "delete", chat());
  await click(
    "删除",
    "delete-confirm",
    await wait(() => region(`删除「${renamed}」`), "delete-asked"),
  );
  await wait(() => !listed(renamed), "deleted");
  await nav("ops-board");
  await openCopies("after-delete");
  await check(unchanged(), "deleting-leaves-the-copy");
  await click("关闭", "after-delete-close", dialog());
}

/** 900×600 只用键盘：附上第二段，再到任务卡片撤回它。 */
async function withdrawByKeyboard() {
  await openPanel("kb");
  await switchTo(ASKED.second);
  await size(true);
  box().focus();
  await tabTo(() => button("附到任务", last()), "kb-attach", "ShiftTab");
  await key("Enter");
  await wait(
    () => field("附到哪个任务", dialog()) && focused(button("取消", dialog())),
    "kb-attach-open",
  );
  await tabTo(() => button("附到任务", dialog()), "kb-attach-submit");
  await key("Enter");
  await wait(
    () => !dialog() && focused(button("已附到任务", last())),
    "kb-attached",
  );
  await key("Escape");
  await wait(() => !panel(), "kb-attach-panel-closed");
  await tabTo(() => copiesOf(TASK), "kb-copies");
  await key("Enter");
  await wait(() => copy(ASKED.second), "kb-copies-read");
  const withdraw = () => button("撤回", copy(ASKED.second));
  await tabTo(withdraw, "kb-withdraw");
  await key("Enter");
  await wait(() => focused(button("保留", dialog())), "kb-withdraw-asked");
  await check(
    has(dialog(), "撤回后，这个任务里不再显示这段对话。") &&
      has(dialog(), "你自己的「AI 对话」不受影响。"),
    "withdrawing-says-what-happens",
  );
  await snap("withdraw", false);
  await key("Enter");
  await wait(() => focused(withdraw()), "kb-kept");
  await key("Enter");
  await wait(() => focused(button("保留", dialog())), "kb-withdraw-again");
  await key("Tab");
  await check(focused(button("确认撤回", dialog())), "kb-withdraw-confirm");
  await key("Enter");
  await wait(() => !copy(ASKED.second), "kb-withdrawn");
  await check(
    Boolean(copy(QUESTION)) && !has(dialog(), "失败"),
    "withdrawing-removes-only-that-copy",
  );
  await key("Escape");
  await wait(() => !dialog() && focused(copiesOf(TASK)), "kb-copies-closed");
  await focusStayedInView();
  await large();
  await nav("chat");
  await wait(() => listed(ASKED.second), "withdrawn-session");
  await check(true, "withdrawing-keeps-the-session");
}

async function copiesThatFail() {
  await nav("ops-board");
  await mark("break-ops_task_conversations");
  await press(await wait(() => copiesOf(TASK), "copies-fail"));
  await wait(() => visible("读取已附对话失败：", dialog()), "copies-failed");
  await tight("copies-failed");
  await mark("heal-ops_task_conversations");
  await click("重试", "copies-retry", dialog());
  await wait(() => copy(QUESTION), "copies-healed");

  await mark("break-ops_task_conversations");
  await click("刷新", "copies-refresh", dialog());
  await wait(() => visible("刷新失败：", dialog()), "copies-refresh-failed");
  await check(
    has(dialog(), "下面是上次读取的内容。") &&
      Boolean(copy(QUESTION)) &&
      !button("撤回", dialog()),
    "failed-refresh-keeps-the-list",
  );
  await tight("copies-refresh-failed");
  await mark("heal-ops_task_conversations");
  await click("刷新", "copies-refresh-again", dialog());
  await wait(() => button("撤回", dialog()), "copies-refreshed");

  await mark("failsave-ops_task_conversations");
  await click("撤回", "withdraw-fails", dialog());
  await click("确认撤回", "withdraw-fails-confirm", dialog());
  await wait(() => visible("撤回失败：", dialog()), "withdraw-failed");
  await tight("withdraw-failed");
  await mark("savesok-ops_task_conversations");
  await click("保留", "withdraw-keep", dialog());
  await check(Boolean(copy(QUESTION)), "failed-withdrawal-keeps-the-copy");
  await click("关闭", "copies-fail-close", dialog());

  await press(copiesOf(EMPTY));
  await wait(() => visible("还没有附上对话。", dialog()), "copies-empty");
  await tight("copies-empty");
  await click("关闭", "copies-empty-close", dialog());
}

// —— 第 6 阶段：后台仍在生成，生成途中替换数据，窄窗口，流程任务 ——

/** 界面在生成途中重新加载时才会出现。这里先用同一个命令发出去，再第一次打开对话。 */
async function inTheBackground() {
  const { id, provider } = (await invoke("list_chat_sessions")).find(
    ({ title }) => title === ASKED.second,
  );
  const before = await posts();
  await script(TRY, { end: "silent" });
  const reply = invoke("send_chat_message", {
    input: {
      sessionId: id,
      content: "在后台继续生成",
      choice: { provider, model: MODEL },
    },
    onEvent:
      "__CHANNEL__:" + window.__TAURI_INTERNALS__.transformCallback(() => {}),
  });
  await received(before + 2, "background-second");
  await nav("ops-board");
  await openPanel("background");
  const waiting = () =>
    visible("之前的一条回复仍在后台生成，完成后才能发送新消息。", chat());
  await wait(waiting, "background-shown");
  if (chosenIn("会话", chat()) !== ASKED.second) await switchTo(ASKED.second);
  fill(box(), DRAFT);
  box().focus();
  await key("Enter");
  await check(
    waiting() &&
      !button("发送", chat()) &&
      box().value === DRAFT &&
      (await posts()) === before + 2,
    "background-reply-blocks-sending",
  );
  await tight("background", () => panelFits("background"));
  await click("停止", "background-stop", chat());
  await reply;
  await wait(() => button("发送", chat()), "background-stopped");
  // 产品在停止后马上重读，这时中断的回复可能还没写完。先记下看到几条，再重新打开会话核对。
  await pause(1000);
  await mark(
    "background-after-stop",
    `停止 1 秒后显示 ${replies().length} 条回复，应当是 2 条`,
  );
  await snap("background-stopped", false);
  fill(box(), "");
  await switchTo(ASKED.escape);
  await switchTo(ASKED.second);
  await wait(() => replies().length === 2, "background-reopened");
  await check(
    !waiting() &&
      has(last(), "先试算成本。", "已中断", "平台工具：试算成本完成"),
    "stopped-background-reply-is-kept",
  );
}

async function copyAfterRestart() {
  await nav("ops-board");
  await openCopies("restarted-copies");
  await check(
    unchanged() && !copy(ASKED.second),
    "attached-copy-is-kept-after-restart",
  );
  await click("关闭", "restarted-copies-close", dialog());
}

/** 只替换选文件这一步：由驱动固定选数据目录外的文件，其余都走产品代码。 */
function chooseFiles() {
  const send = window.fetch;
  const steps = { prepare_restore: "restore", import_database: "import" };
  window.fetch = async (url, options) => {
    const step = steps[String(url).split("/").pop()];
    if (!step) return send(url, options);
    let [body, status] = [undefined, "ok"];
    try {
      body = await mark(step);
    } catch (error) {
      [body, status] = [JSON.stringify(error.message), "error"];
    }
    const headers = {
      "Content-Type": "application/json",
      "Tauri-Response": status,
    };
    return new Response(body, { headers });
  };
}
const stored = async () => Number(await mark("count-chat_messages"));
async function everyMessage() {
  const sessions = await invoke("list_chat_sessions");
  const lists = await Promise.all(
    sessions.map(({ id }) => invoke("list_chat_messages", { sessionId: id })),
  );
  return lists.flat().map(({ content }) => content);
}
/** 生成到第二轮时做 change，等迟到的回复本该写完，消息只有 count 条。 */
async function changedMidReply(tag, change, count) {
  const before = await posts();
  const slow = { delay: 14000, text: [LATE] };
  await askFirst("途中变更：" + tag, tag, TRY, slow);
  await received(before + 2, tag + "-second");
  const due = Date.now() + 15000;
  await change();
  await check(Date.now() < due - 1000, tag + "-is-before-the-late-reply");
  await tight(tag);
  await pause(Math.max(0, due - Date.now()));
  await check(
    (await stored()) === count &&
      !(await everyMessage()).some((text) => text.includes(LATE)) &&
      !(await invoke("chat_reply_running")) &&
      (await posts()) === before + 2,
    tag + "-late-reply-is-not-stored",
  );
}

async function replacedMidReply() {
  chooseFiles();
  await mark("backup");
  const kept = await stored();
  await changedMidReply(
    "restore",
    async () => {
      await nav("data");
      await click("从备份恢复", "restore-open");
      await wait(
        () => dialog()?.innerText.includes("确认恢复备份"),
        "restore-dialog",
      );
      await click("替换为此备份", "restore-confirm");
      await wait(
        () => visible("备份恢复成功") && visible("工作空间已重新连接"),
        "restored",
        60000,
      );
    },
    kept,
  );

  await mark("seed-s70b-export");
  await changedMidReply(
    "import",
    async () => {
      await nav("settings");
      await click("选择文件…", "import-open");
      await wait(() => visible("已加载所选数据库。"), "imported", 60000);
    },
    kept,
  );

  // 改设置不替换数据：提问和已收到的部分都在，原因写在下面。
  await changedMidReply(
    "settings",
    async () => {
      await nav("settings");
      await press(document.getElementById("ai-tab-anthropic"));
      const switchTo = "保存并改用 " + LABELS.anthropic;
      await click(switchTo, "settings-switch");
      await wait(
        () => visible(`正在使用 ${LABELS.anthropic} · ${MODEL}`),
        "settings-switched",
      );
    },
    kept + 2,
  );
  await nav("ops-shortlist");
  await wait(() => problem(), "settings-reason");
  await check(
    problem() === STOPPED && has(last(), "先试算成本。", "已中断"),
    "changing-settings-stops-and-keeps-what-arrived",
  );
  await nav("settings");
  await press(document.getElementById("ai-tab-deepseek"));
  await click("保存并改用 DeepSeek", "settings-back");
  await wait(
    () => visible(`正在使用 DeepSeek · ${MODEL}`),
    "settings-restored",
  );
}

/** 900×600，用 Tab 走到被对话栏盖住的控件，对话栏收起，焦点留在它上面。 */
async function coveredControl() {
  await nav("ops-shortlist");
  await wait(() => onRow(FIRST), "covered-page");
  await size(true);
  await openPanel("covered");
  const edge = panel().getBoundingClientRect().left;
  navButton("ops-shortlist").focus();
  for (let presses = 0; panel() && presses < 60; presses++) {
    await key("Tab");
    await pause(100);
  }
  const el = document.activeElement;
  const { left, right, top, bottom } = el.getBoundingClientRect();
  await mark("covered-control", nameOf(el) || clean(el.textContent));
  await check(
    !panel() &&
      el !== document.body &&
      Boolean(el.closest("main, header")) &&
      left >= edge &&
      right <= innerWidth &&
      top >= 0 &&
      bottom <= innerHeight,
    "tab-to-a-covered-control-closes-the-panel",
  );
  await theme(true);
  await snap("covered-control", false);
  await theme(false);
  await large();
}

/** 流程任务没有附带和「已附对话」的入口，对话栏开合不影响没提交的失败说明。 */
async function flowsStayApart() {
  const note = () => field("失败说明（必填，最多 500 字）");
  const kept = () => note()?.value === "合成的失败说明，还没有提交";
  await nav("ops-board");
  await click("流程任务", "flows-tab", region("任务类型"));
  await click("合成样例", "samples-open");
  await click("回放样例", "sample-replay");
  await wait(() => visible("已生成 1 个任务。"), "sample-replayed");
  await check(
    Boolean(button("报告失败")) && !button("在对话里问") && !button("已附对话"),
    "flows-cannot-be-attached",
  );
  await click("报告失败", "flow-fail");
  fill(await wait(note, "flow-note"), "合成的失败说明，还没有提交");
  await openPanel("flows");
  await check(kept(), "opening-the-panel-keeps-the-note");
  // 这里没有可附带的内容，记下对话栏仍提示了什么。
  await newChat();
  const names = offers().map((el) => clean(el.textContent));
  await mark("flows-offers", names.join("\n"));
  await pair("flows", () => note().scrollIntoView({ block: "center" }));
  await click("关闭对话", "flows-panel-close", chat());
  await wait(() => !panel(), "flows-panel-closed");
  await check(kept(), "closing-the-panel-keeps-the-note");
  for (const [tag, go] of [
    ["section", () => button("选品任务", region("任务类型"))],
    ["page", () => navButton("ops-shortlist")],
  ]) {
    await press(go());
    await wait(
      () => dialog() && visible("有未保存的内容", dialog()),
      tag + "-asked",
    );
    if (tag === "section") await tight("flow-unsaved");
    await click("继续编辑", tag + "-stay", dialog());
    await wait(() => !dialog(), tag + "-stayed");
    await check(kept(), "leaving-the-" + tag + "-asks-first");
  }
  await press(navButton("ops-shortlist"));
  await click("放弃并离开", "flow-discard", await wait(dialog, "flow-leave"));
  await wait(() => onRow(FIRST), "flow-left");
}

// —— 第 7 阶段：附带的任务已删除 ——

async function deletedTask() {
  const missing = "附带的资料已失效，请重新选择或移除";
  const before = await posts();
  await openSession(ASKED.second);
  await wait(() => visible(missing, chat()), "missing");
  fill(box(), DRAFT);
  box().focus();
  await key("Enter");
  await check(
    !button("发送", chat()) &&
      disclosure() === "重新选择或移除附带的资料之前，不会发送任何内容。" &&
      box().value === DRAFT &&
      !button("重新生成", chat()) &&
      (await posts()) === before,
    "deleted-task-cannot-be-sent",
  );
  await tight("missing-on-the-page", onPage(box, "center"));

  await nav("ops-board");
  await wait(() => onCard(EMPTY), "missing-board");
  await check(!onCard(TASK), "deleted-task-is-off-the-board");
  await openPanel("missing");
  await views("missing");
  await click("在对话里问", "missing-choose", onCard(EMPTY));
  await press(await wait(() => offer(taskNamed(EMPTY)), "missing-offer"));
  await wait(() => attached(taskNamed(EMPTY)), "missing-replaced");
  await check(
    box().value === DRAFT &&
      !visible(missing, chat()) &&
      disclosure() === TOLD.task(EMPTY, "DeepSeek"),
    "another-task-can-be-chosen",
  );
  await script(
    { calls: [{ name: "data_query", arguments: { kind: "metrics" } }] },
    { text: ["这个任务还没有指标。"] },
  );
  await click("发送", "missing-send", chat());
  await wait(() => has(last(), "这个任务还没有指标。"), "missing-answered");
  await check(
    !problem() && (await posts()) === before + 2,
    "chat-goes-on-after-choosing-again",
  );

  await switchTo(ASKED.empty);
  await wait(() => visible(missing, chat()), "missing-again");
  await click("移除附带的资料", "missing-remove", chat());
  await wait(() => !visible(missing, chat()), "missing-removed");
  await check(
    disclosure() ===
      "已不附带任务资料，但之前的回复会随本会话历史一起发往 DeepSeek。不附带客户、询盘、客户报价、样品和订单。",
    "removing-says-the-history-is-still-sent",
  );
  await tight("missing-removed");
  await mark("model-ok");
  await send("移除之后继续", "missing-plain");
  await wait(
    () => !answering() && replies().length === 2,
    "missing-plain-ended",
  );
  await check(
    !problem() && has(last(), "这是验收用的合成回复。"),
    "chat-goes-on-after-removing",
  );
}

/** 并排时，一边的保存还没返回就到另一边输入：返回后焦点和输入都不动。 */
async function neitherSideInterrupts() {
  const typed = "保存返回前已经在输入";
  /** 点 name 后不等返回，马上到 other 里输入。ended 为真表示已经返回。 */
  const during = async (tag, name, scope, other, ended) => {
    // 换页和保存后页面高度会变，出现滚动条时也要并排。
    await wide();
    await held(async () => {
      await click(name, tag, scope);
      fill(other(), typed);
      await check(!ended(), tag + "-has-not-returned");
    });
    await wait(ended, tag + "-returned");
    // 焦点最晚在返回后的下一帧移动，多等一会儿再看。
    await pause(500);
    await check(
      beside() && focused(other()) && other().value === typed,
      tag + "-leaves-the-other-side-alone",
    );
  };

  const style = () => region("新建款式");
  const code = () => field("款式编号", style());
  const create = async (tag) => {
    await click("新建款式", tag + "-open");
    fill(await wait(() => style() && code(), tag + "-form"), "SAMPLE-A");
    fill(field("款式名称", style()), "合成样品");
  };
  await nav("ops-products");
  await create("style");
  await click("保存款式", "style-save", style());
  await wait(() => visible("已新建款式。"), "style-saved");
  await click("返回商品列表", "style-back");
  await create("duplicate");
  await newChat();
  const refused = "款式编号已被使用，请换一个。";
  await during("duplicate-style", "保存款式", style(), box, () =>
    visible(refused, style()),
  );
  // 焦点没有移过去，错误要另外播报，而且只播报一次。
  const alerts = find('[role="alert"]').filter(
    (el) => clean(el.textContent) === refused,
  );
  await check(
    code().value === "SAMPLE-A" &&
      alerts.length === 1 &&
      code().getAttribute("aria-describedby").split(" ").includes(alerts[0].id),
    "duplicate-style-is-refused-under-the-code",
  );
  await capture(
    "duplicate-style",
    [
      [false, false],
      [false, true],
    ],
    () => code().scrollIntoView({ block: "center" }),
  );
  await during(
    "slow-chat",
    "新建对话",
    chat(),
    () => field("款式名称", style()),
    () => !box().value && visible("在下方输入第一条消息。", chat()),
  );

  await press(navButton("ops-board"));
  await click("放弃并离开", "style-discard", await wait(dialog, "style-leave"));
  await click("新建任务", "task-open");
  const task = () => region("新建选品任务");
  // 单选项和输入框的标签都是「类目节点」，这里要的是输入框。
  const node = () => task() && find('input:not([type="radio"])', task())[0];
  fill(await wait(node, "task-form"), "合成类目");
  await during(
    "slow-task",
    "创建任务",
    task(),
    box,
    () => !task() && onCard("类目节点：合成类目"),
  );
}

// —— 各阶段 ——

/** 一步失败后先记下并截图，再做后面的，一次运行能看到更多问题；这个阶段仍算失败。 */
async function each(...steps) {
  let first;
  for (const step of steps) {
    try {
      await step();
    } catch (error) {
      const at = stage;
      first ??= [at, error];
      const reason = String(error?.code ?? error?.message ?? error);
      await mark("shot-stopped-" + (step.name || "step"));
      await mark(
        `stopped-${at}`.replace(/[^A-Za-z0-9_-]/g, "").slice(0, 90),
        [`${at} ${reason}`, document.body.innerText].join("\n"),
      );
      await mark("release");
      for (let i = 0; i < 3 && dialog(); i++) await key("Escape");
      await size(false);
      await theme(false);
    }
  }
  if (!first) return;
  stage = first[0];
  throw first[1];
}

run(async () => {
  await large();
  if (PHASE === 1)
    await each(
      isolation,
      withoutAi,
      enableAi,
      () => openUsage("setup"),
      () => saveCap("5", "cap"),
      savePrices,
      attachTask,
      attachCandidates,
      byKeyboard,
      defaultWindow,
    );
  else if (PHASE === 2)
    await each(
      firstOpen,
      toolsOneByOne,
      numbersAreChecked,
      sourceOfTheCost,
      () => usageMatches("asked"),
    );
  else if (PHASE === 3)
    await each(
      replyIsKept,
      otherVendors,
      auditNamesTheAgent,
      oneCandidateOnly,
      () => usageMatches("vendors"),
    );
  else if (PHASE === 4)
    await each(stopped, dropped, overTheCap, unsavedQuestion, agentOff, () =>
      usageMatches("stopped"),
    );
  else if (PHASE === 5)
    await each(
      readsThatFail,
      stoppedRepliesAreKept,
      attachToTask,
      copyStaysTheSame,
      withdrawByKeyboard,
      copiesThatFail,
    );
  else if (PHASE === 6)
    await each(
      inTheBackground,
      copyAfterRestart,
      replacedMidReply,
      coveredControl,
      flowsStayApart,
      () => usageMatches("replaced"),
    );
  else
    await each(deletedTask, neitherSideInterrupts, () =>
      usageMatches("deleted"),
    );
});
