// 内置 Agent 后台任务的场景共用的页面函数，场景开头写 `// uses: agent.js`，接在 lib.js 后面。
// 「常量」到「隔离」几节与 s70b.js 相同，单价固定为输入 $2、输出 $8。

// —— 常量 ——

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

// —— 模型服务 ——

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

const isOpen = (page) =>
  navButton(page)?.getAttribute("aria-current") === "page";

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

/** 展开「最近调用」，返回第一页每一行的文字，新的在前。 */
async function recentCalls(tag) {
  const list = () => find('ul[aria-label="最近调用"] > li');
  await press(
    find("summary", card()).find((el) => clean(el.textContent) === "最近调用"),
  );
  await wait(() => list().length, tag + "-recent-calls");
  return list().map((row) => clean(row.innerText));
}

const capForm = () => region("每月上限");

async function saveCap(value, tag) {
  fill(document.getElementById("model-cap"), value);
  await click("保存上限", tag, capForm());
  await wait(() => says("每月上限已保存。", capForm()), tag + "-saved");
}

async function savePrices(...providers) {
  const form = () => region("填写模型单价");
  const priced = async (provider) =>
    (await invoke("model_usage")).prices.some(
      (price) => price.provider === provider && price.status === "active",
    );
  if (!providers.length) providers = ["deepseek", "openai", "anthropic"];
  for (const provider of providers) {
    const tag = "price-" + provider;
    if (clean(field("模型服务", form()).textContent) !== LABELS[provider])
      await selectOption(field("模型服务", form()), LABELS[provider]);
    const values = { model: MODEL, input: "2", output: "8" };
    for (const [name, value] of Object.entries(values))
      fill(document.getElementById("model-price-" + name), value);
    await click("保存单价", tag, form());
    await wait(
      async () =>
        says(`${LABELS[provider]} · ${MODEL}`, region("当前单价")) &&
        (await priced(provider)),
      tag + "-saved",
    );
  }
}

/** 打开设置页的厂商页签。页签要等 AI 设置读完才有。 */
async function aiTab(provider) {
  const tab = () => document.getElementById("ai-tab-" + provider);
  await press(await wait(tab, "ai-tab-" + provider));
}
async function enableAi() {
  await nav("settings");
  for (const provider of ["openai", "anthropic", "deepseek"]) {
    await aiTab(provider);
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

const taskNamed = (title) => `任务「${title}」`;

const attached = (name) => visible("已附带" + name, chat());

const offer = (name) => button("附带当前" + name, chat());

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

// —— 截图和键盘 ——

/**
 * 超出视口，或内容比自己的框还宽。可以横向滚动的和会省略的不算。
 * 看板的滚动区用负外边距向两侧各多出 4 像素，放焦点框，它外面的几层因此略宽，也不算。
 */
const overflowing = () =>
  find("*", dialog() ?? panel() ?? document.querySelector("main")).filter(
    (el) => {
      const { left, right } = el.getBoundingClientRect();
      const spare = el.querySelector(".overflow-x-auto.-mx-1") ? 4 : 1;
      return (
        !el.closest(".sr-only, .overflow-x-auto, .truncate") &&
        (left < -1 ||
          right > innerWidth + 1 ||
          (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + spare))
      );
    },
  );

const beside = () => matchMedia("(min-width: 80rem)").matches;

/** 对话栏与页面并排的宽度。总是显示滚动条的 macOS 上 1280 还不够，见步骤 wide。 */
async function large() {
  await size(false);
  if (beside()) return;
  await mark("wide");
  await wait(beside, "wide-window");
  await pause(300);
}

/** 布局核对没有通过时先记下，后面的步骤照常做，最后这个阶段仍算失败。 */
const misfits = [];
async function fits(ok, tag) {
  if (!ok) misfits.push(tag);
  await mark((ok ? "ok-" : "misfit-") + tag);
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
  await fits(!spill.size, "fits-" + name);
  spill.clear();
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

/**
 * 元素被哪几边截断。能看见的范围是窗口和外面每一层滚动区的交集。
 * 比这个范围还大的元素怎样都放不下，不算。
 */
function cutOff(el) {
  const own = el.getBoundingClientRect();
  const view = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
  for (let box = el.parentElement; box; box = box.parentElement) {
    if (box === document.body || box === document.documentElement) break;
    const { overflowX, overflowY } = getComputedStyle(box);
    const edge = box.getBoundingClientRect();
    if (overflowX !== "visible") {
      view.left = Math.max(view.left, edge.left);
      view.right = Math.min(view.right, edge.right);
    }
    if (overflowY !== "visible") {
      view.top = Math.max(view.top, edge.top);
      view.bottom = Math.min(view.bottom, edge.bottom);
    }
  }
  const wide = own.width > view.right - view.left;
  const tall = own.height > view.bottom - view.top;
  return [
    !wide && own.left < view.left - 1 && "左",
    !wide && own.right > view.right + 1 && "右",
    !tall && own.top < view.top - 1 && "上",
    !tall && own.bottom > view.bottom + 1 && "下",
  ].filter(Boolean);
}

/** 只按 Tab，直到焦点落在目标上；有焦点的控件每次都应当完整可见。 */
const unseen = new Set();

async function tabTo(target, tag, step = "Tab") {
  for (let presses = 0; presses < 80; presses++) {
    if (focused(target())) return;
    await mark("key-" + step);
    await pause(60);
    const el = document.activeElement;
    const sides = el === document.body ? [] : cutOff(el);
    if (sides.length)
      unseen.add(`${nameOf(el) || clean(el.textContent)}：${sides.join("")}`);
  }
  stage = tag;
  throw Error("unreachable");
}

/** 焦点应当到目标上。没有到就记下、把它放过去，后面的步骤照常。 */
async function focusMoves(target, tag) {
  const moved = await wait(() => focused(target()), tag, 2000).catch(() => 0);
  await fits(Boolean(moved), tag);
  if (!moved) target().focus();
}

async function focusStayedInView() {
  if (unseen.size) await mark("unseen-focus", [...unseen].join("\n"));
  await check(!unseen.size, "keyboard-focus-stays-in-view");
}

// —— 隔离、内置 Agent 和代替选备份的窗口 ——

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

/**
 * 恢复备份时只替换选文件这一步：由驱动固定选数据目录外的文件，其余都走产品代码。
 * 加载数据库不用它，见 qa/dialogs.rs。
 */
function chooseBackup() {
  const send = window.fetch;
  window.fetch = async (url, options) => {
    if (String(url).split("/").pop() !== "prepare_restore")
      return send(url, options);
    let [body, status] = [undefined, "ok"];
    try {
      body = await mark("restore");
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

// —— 后台任务 ——

const SHIP_ON = "2026-05-01";
/** 上面的发货日，淡季空运的到岸成本，美元。 */
const LANDED = "1.3571428571428571428571428571";
/** 每轮 2000 × 2 + 100 × 8 微美元，即 $0.0048。 */
const SPENT = "ok-2000-100";
const ROUND = 4800;
const NOTES =
  "SAMPLE-NOTES 合成样品 https://detail.1688.com/offer/123.html 起订 10 件，单价 7 元";
/** 模型说的话，数字都是编的，平台不应当采用，也不应当保存。 */
const WORDS = "SAMPLE-WORDS 到岸成本大约 88.88 美元，月销 99999 件。";

/** 停止和失败以后，卡片上接着写的一句。 */
const RELEASED = "任务已放回，可重新开始。";
const GONE = "已停止：设置、密钥或数据库有变化。";

const tool = (name, args = {}) => ({ name, arguments: args });
/** 一轮回答：说一句话，再调用这些工具。 */
const say = (...calls) => ({ text: [WORDS], calls, end: SPENT });
/** 这一轮等步骤 open-<name> 放行才回答，见 qa/model.rs 的 Round。 */
const gated = (gate, round) => ({ ...round, gate });
const open = (gate) => mark("open-" + gate);

const EVIDENCE = "{{cache_lookup /data/items/0/evidenceId}}";
const CANDIDATE = "{{candidates_submit /data/candidateIds/0}}";
/** 接着做的任务，候选已经提交过。 */
const EARLIER = "{{data_query /data/items/0/candidateId}}";
const RULES = ["market", "concentration", "cpc", "amazonRetail"];
const SECTIONS = [
  "product",
  "cost",
  "competition",
  "lifecycle",
  "ip",
  "reviews",
];
const CHECKED = [
  "essential",
  "lowPrice",
  "niche",
  "lightSmall",
  "singleFunction",
  "imagination",
];
const ANALYSIS = "合成资料，待人工核对";
const lookup = (number) =>
  tool("cache_lookup", { source: "category", value: "100:200:" + number });
const SNAPSHOTS = tool("data_query", { kind: "snapshots" });
const SUBMIT = tool("candidates_submit", {
  items: [{ asin: "B0TEST0001", evidenceId: EVIDENCE }],
});
const evaluate = (rule) =>
  tool("rules_evaluate", { candidateId: CANDIDATE, rule });
const SUMMARY = tool("metrics_summary", { metric: "price" });
const price = (candidateId = CANDIDATE) =>
  tool("price_1688_submit", {
    candidateId,
    evidenceId: EVIDENCE,
    url: "https://detail.1688.com/offer/123.html",
    moq: 10,
    priceCny: "7",
  });
const estimate = (candidateId = CANDIDATE) =>
  tool("cost_estimate", { candidateId, shipOn: SHIP_ON });
const to = (stage) => tool("task_progress", { to: stage });
const section = (name) =>
  tool("report_section_submit", {
    candidateId: CANDIDATE,
    section: name,
    analysis: ANALYSIS,
    evidenceIds: [EVIDENCE],
    ...(name === "product" && {
      checks: Object.fromEntries(
        CHECKED.map((key) => [key, { passed: false, reason: ANALYSIS }]),
      ),
    }),
    ...(name === "cost" && {
      calculationIds: ["{{cost_estimate /data/calculationId}}"],
    }),
  });
/** 一轮并行调用多个工具，五轮从领取做到待评审。 */
const batch = (number) => [
  say(tool("rules_get"), lookup(number)),
  say(SUBMIT),
  say(...RULES.map(evaluate), SUMMARY, to("pricing")),
  say(price(), to("shortlisted"), estimate(), to("reporting")),
  say(...SECTIONS.map(section), to("reviewing")),
];

/** 任务标题到编号，见 readIds。 */
const ids = {};
async function readIds() {
  for (const { id, title } of await invoke("list_ops_board")) ids[title] = id;
}
/** 看板上这个任务的卡片，和它所在的列。 */
const tile = (title) => find(`li[data-task="${ids[title]}"]`)[0];
const columnOf = (title) =>
  clean(
    tile(title).closest("section").querySelector("h2").firstChild.textContent,
  );
async function openBoard(title) {
  await nav("ops-board");
  await wait(() => tile(title), "board");
}
/** 运行中的进度，选品任务和识别报价各有一个名称。 */
const running = () =>
  region("内置 Agent 运行中") ?? region("内置 Agent 正在识别报价");
const rows = (scope = running()) =>
  Object.fromEntries(
    [...scope.querySelectorAll("dt")].map((dt) => [
      clean(dt.textContent),
      clean(dt.nextElementSibling.textContent),
    ]),
  );
const shows = (values) =>
  Boolean(running()) &&
  Object.entries(values).every(([name, value]) => rows()[name] === value);
const stopButton = () =>
  find("button", running() ?? document.head).find((el) =>
    ["停止", "正在停止…"].includes(clean(el.textContent)),
  );
/** 卡片上最近一次运行的结果。 */
const result = (title) =>
  clean(find('p[tabindex="-1"]', tile(title))[0]?.textContent);
const inView = (el) => () =>
  el().scrollIntoView({ block: "center", inline: "center" });
/** 看板可以横向滚动，overflowing 不查，所以另查卡片里有没有超出卡片或被截断的内容。 */
async function cardFits(title, tag) {
  const card = tile(title);
  const edge = card.getBoundingClientRect();
  const cut = find("*", card).filter((el) => {
    const { left, right, top, bottom } = el.getBoundingClientRect();
    return (
      left < edge.left - 1 ||
      right > edge.right + 1 ||
      top < edge.top - 1 ||
      bottom > edge.bottom + 1 ||
      (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1)
    );
  });
  if (cut.length)
    await mark("cut-" + tag, cut.map((el) => clean(el.innerText)).join("\n"));
  await fits(!cut.length, "card-fits-" + tag);
}

/** 任务卡片的截图，每张都核对内容没有超出卡片。 */
const cardShots = (title, name, kind = tight) =>
  kind(name, async () => {
    tile(title).scrollIntoView({ block: "center", inline: "center" });
    await cardFits(title, name);
  });

/** 确认框里的「开始」，不能开始时也在。 */
const startButton = () =>
  find("button", dialog()).find((el) => clean(el.textContent) === "开始");
const canStart = () => Boolean(button("开始", dialog()));
const notesField = () => field("补充资料（可选）", dialog());
const loaded = () => dialog() && !visible("正在读取模型和额度…", dialog());
/** 打开交给内置 Agent 的确认框，等模型和额度读完。 */
async function openDialog(title, tag) {
  const handOver = () => button("交给内置 Agent", tile(title));
  await press(await wait(handOver, tag + "-hand-over"));
  await wait(loaded, tag + "-dialog");
}
/** 「厂商与模型」里列出的全部选项，看完关掉下拉框。 */
async function choices(tag) {
  const options = () =>
    find('[role="option"]').map((el) => clean(el.textContent));
  field("厂商与模型", dialog()).focus();
  await pause(400);
  await key("Enter");
  const listed = await wait(() => options().length && options(), tag + "-open");
  await mark(tag, listed.join("\n"));
  await key("Escape");
  await wait(() => !options().length && dialog(), tag + "-closed");
  return listed;
}
async function closeDialog(tag) {
  await click("取消", tag + "-cancel", dialog());
  await wait(() => !dialog(), tag + "-closed");
}
/** 「去设置」关掉确认框，打开能改的那一页。 */
async function goFix(page, tag) {
  await click("去设置", tag, dialog());
  await wait(() => !dialog() && isOpen(page), tag + "-page");
}
/** 在看板上开始一个任务，等进度出现。 */
async function start(title, tag, { notes, provider = "deepseek" } = {}) {
  await openDialog(title, tag);
  if (provider !== "deepseek")
    await selectOption(
      field("厂商与模型", dialog()),
      `${LABELS[provider]} · ${MODEL}`,
    );
  if (notes) fill(notesField(), notes);
  await click("开始", tag + "-start", dialog());
  await wait(() => !dialog() && running(), tag + "-running");
}
/** 等运行结束，返回卡片上的结果。结果先显示，看板随后重读完，卡片才换列。 */
async function ended(title, tag, limit = 60000) {
  await wait(
    () => !running() && result(title) && button("刷新"),
    tag + "-ended",
    limit,
  );
  await mark("result-" + tag, result(title));
  return result(title);
}
/** 服务收到第 count 个请求。 */
const received = (count, tag) =>
  wait(async () => (await posts()) >= count, tag, 60000);
/** 平台记录的这个任务最近一次运行。 */
async function jobOf(title) {
  const { running, latest } = await invoke("list_agent_jobs", {
    taskIds: [ids[title]],
  });
  return [running, ...latest].find((job) => job?.taskId === ids[title]);
}
const isJob = ({ body }) =>
  (body.tools ?? []).some((declared) =>
    ["task_progress", "quote_draft_submit"].includes(
      declared.function?.name ?? declared.name,
    ),
  );
/** 服务收到的后台任务请求。 */
const jobBodies = async () => (await bodies(9999)).filter(isJob);
/** 后台任务的第一条用户消息，是一段 JSON。 */
function firstMessage({ request, body }) {
  const list = request.endsWith("/responses") ? body.input : body.messages;
  const { content } = list.find(({ role }) => role === "user");
  return JSON.parse(
    typeof content === "string" ? content : content.map((c) => c.text).join(""),
  );
}
/** 请求里已有的工具结果，按先后是 [工具名, 结果]。三家的格式不同。 */
function toolResults({ request, body }) {
  const names = {};
  const found = [];
  const add = (id, content) => found.push([names[id], JSON.parse(content)]);
  if (request.endsWith("/responses")) {
    for (const item of body.input) {
      if (item.type === "function_call") names[item.call_id] = item.name;
      if (item.type === "function_call_output") add(item.call_id, item.output);
    }
    return found;
  }
  for (const message of body.messages) {
    for (const { id, function: called } of message.tool_calls ?? [])
      names[id] = called.name;
    if (message.role === "tool") add(message.tool_call_id, message.content);
    if (!Array.isArray(message.content)) continue;
    for (const block of message.content) {
      if (block.type === "tool_use") names[block.id] = block.name;
      if (block.type === "tool_result") add(block.tool_use_id, block.content);
    }
  }
  return found;
}

/** 补充资料、模型写的文字和密钥只在验收自己的脚本和记录里，应用的数据和备份里都没有。 */
async function nothingLeftBehind(tag) {
  const found = JSON.parse(await mark("seed-s70c-leaks"));
  await mark("leaks-" + tag, JSON.stringify(found));
  const mine = [
    "model-script.json",
    "model-script-job.json",
    "model-bodies.jsonl",
    "qa-secrets.json",
    "notes.txt",
  ];
  const left = Object.values(found)
    .flat()
    .filter((file) => !mine.includes(file));
  // 请求记录和代替钥匙串的文件里一定有，说明查得到。
  await check(
    !left.length &&
      found.words.includes("model-bodies.jsonl") &&
      found.key.includes("qa-secrets.json"),
    tag + "-notes-words-and-keys-are-not-saved",
  );
  return found;
}

/** 业务库和 keep-<名> 留下的副本相比，没有增减和改动。 */
const unchangedSince = async (name, tag) => {
  const text = await mark("compare-" + name);
  await mark(tag + "-compared", text);
  const { lost, added } = JSON.parse(text);
  await check(!lost.length && !added.length, tag);
};

/** 让一张表读不出来，再恢复。中途失败时由 each 恢复，不影响后面的步骤。 */
const broken = new Set();
async function breakReads(table) {
  broken.add(table);
  await mark("break-" + table);
}
async function healReads(table) {
  broken.delete(table);
  await mark("heal-" + table);
}

// —— 各步骤 ——

/** 一步失败后先记下并截图，停掉还在运行的任务，再做后面的；这个阶段仍算失败。 */
async function each(...steps) {
  let first;
  for (const step of steps) {
    const began = Date.now();
    const name = step.name || "step";
    try {
      await step();
    } catch (error) {
      const at = stage;
      first ??= [at, error];
      const reason = String(error?.code ?? error?.message ?? error);
      await mark("shot-stopped-" + name);
      await mark(
        `stopped-${at}`.replace(/[^A-Za-z0-9_-]/g, "").slice(0, 90),
        [`${at} ${reason}`, document.body.innerText].join("\n"),
      );
      await mark("release");
      for (const table of [...broken]) await healReads(table);
      for (let i = 0; i < 3 && dialog(); i++) await key("Escape");
      const jobs = await invoke("list_agent_jobs", { taskIds: [] }).catch(
        () => ({}),
      );
      if (jobs.running)
        await invoke("stop_agent_job", { id: jobs.running.id }).catch(() => {});
      await size(false);
      await theme(false);
    }
    await mark(`took-${name}-${Math.round((Date.now() - began) / 1000)}s`);
  }
  if (misfits.length) first ??= [misfits[0], Error("misfit")];
  if (!first) return;
  stage = first[0];
  throw first[1];
}
