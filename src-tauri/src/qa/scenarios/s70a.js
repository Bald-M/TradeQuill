// phases: 7
// prepare 6: s70a-overdue
// prepare 7: s70a-history
// 模型用量、每月上限、单价、最近调用和内置 Agent（#70 第一个 PR）。
// 模型请求都发到回环服务，怎样回答见 qa/model.rs。费用按填写的单价手工算好，写在断言里。
// 1：用量卡片的加载、空和失败；每月上限，包括另一个进程先保存的情况。
// 2：重启后上限仍在；单价的填错、保存失败、同日更正、过去和未来的日期。
// 3：重启后单价仍在；连接测试和三家厂商的对话计费；额度不够时不发送。
// 4：401、400、500、没有用量、断流和停止，恢复后再发送；停在 TLS 握手；请求进行中强制结束进程。
// 5：马上重启，那次请求仍算进行中。
// 6：把那次请求的开始时间改到 16 分钟前再启动，列为待核实；内置 Agent；备份与恢复。
// 7：补上个月的 45 次请求，「最近调用」的翻页和失败。

const MODEL = "qa-model";
const KEY = "qa-synthetic-key";
const LABELS = {
  deepseek: "DeepSeek",
  openai: "ChatGPT（OpenAI）",
  anthropic: "Claude（Anthropic）",
};
const REPLY = "这是验收用的合成回复。";
const UNSENT = "未发送任何请求。";
const FREE = "未计费：没有连上服务，或被服务商拒绝";
const UNPRICED = "费用未知（未填单价）";
const UNAVAILABLE = "模型用量记录暂不可用，请稍后重试";
const STALE = "以下为上次读取结果。";
const STOPPED = "已停止生成（手动停止，或 AI 设置、API Key、本地数据已更改）。";
/** 强制结束进程时还在等回应的那条消息。 */
const CRASHED = "SAMPLE crash";

const seed = (step) => mark("seed-s70a-" + step);
/** 回环模型服务之后怎样回答。 */
const answer = (behavior) => mark("model-" + behavior);
/** 服务收到的模型请求数。读取模型列表是 GET，不计费，不算在内。 */
const posts = async () =>
  (await mark("requests")).split("\n").filter((line) => line.startsWith("POST"))
    .length;

/** 本机日期，days 是与今天相差的天数。 */
function day(days = 0) {
  const at = new Date();
  at.setDate(at.getDate() + days);
  return [at.getFullYear(), at.getMonth() + 1, at.getDate()]
    .map((part) => String(part).padStart(2, "0"))
    .join("-");
}

// —— 金额：一律换成微美元整数再比较 ——

function micros(text) {
  const [whole, part = ""] = (text ?? "0").split(".");
  return Number(whole) * 1e6 + Number(part.padEnd(6, "0"));
}
const usd = (value) => (value / 1e6).toFixed(6).replace(/\.?0+$/, "");
/** DeepSeek 新会话发一条消息应当预留的金额：请求的字节数按输入单价，8192 个输出按输出单价。 */
const reservation = (content, input = 2, output = 8) =>
  new TextEncoder().encode(
    JSON.stringify({
      model: MODEL,
      max_tokens: 8192,
      stream: true,
      stream_options: { include_usage: true },
      messages: [{ role: "user", content }],
    }),
  ).length *
    input +
  8192 * output;

/** 平台记录的全部请求，新的在前。 */
async function everyRequest() {
  const entries = [];
  for (let page = 1; ; page++) {
    const data = await invoke("list_model_requests", { page });
    entries.push(...data.entries);
    if (page * data.pageSize >= data.total) return entries;
  }
}
/** 本月逐次记录相加，应当等于月度合计；上限减去它们等于剩余额度。 */
async function adds(tag) {
  const usage = await invoke("model_usage");
  const list = (await everyRequest()).filter(({ startedAt }) => {
    const at = new Date(startedAt);
    const month = String(at.getMonth() + 1).padStart(2, "0");
    return `${at.getFullYear()}-${month}` === usage.month;
  });
  const sum = (amount, ...kinds) =>
    list
      .filter(({ status }) => kinds.includes(status))
      .reduce((total, row) => total + micros(row[amount]), 0);
  const used = sum("costUsd", "settled");
  const pending = sum("estimatedUsd", "pending", "unknown");
  const cap = usage.policy.monthlyCap;
  await check(
    micros(usage.used) === used &&
      micros(usage.pending) === pending &&
      (cap === null
        ? usage.remaining === null
        : micros(usage.remaining) ===
          Math.max(0, micros(cap) - used - pending)),
    tag + "-adds-up",
  );
  return usage;
}

// —— 设置页 ——

const part = (id) => find(`[aria-labelledby="${id}"]`)[0];
const card = () => part("model-usage-heading");
const month = () => part("model-usage-month");
const prices = () => part("model-prices-heading");
const says = (text, scope = card()) => visible(text, scope);
const alerts = (scope) =>
  find('[role="alert"]', scope).map((el) => clean(el.textContent));
/** 先离开设置页再回来，数字一定是重新读取的，每 10 秒一次的自动刷新也重新计时。 */
async function openUsage(tag) {
  await nav("overview");
  await nav("settings");
  await wait(month, tag + "-usage");
}

const cap = () => document.getElementById("model-cap");
const capForm = () => region("每月上限");
async function saveCap(value, tag) {
  fill(cap(), value);
  await click("保存上限", tag, capForm());
  await wait(
    () => says(value ? "每月上限已保存。" : "已取消每月上限。", capForm()),
    tag + "-saved",
  );
}

const price = (name) => document.getElementById("model-price-" + name);
const priceForm = () => region("填写模型单价");
function fillPrice(input, output, from = day()) {
  fill(price("model"), MODEL);
  fill(price("input"), input);
  fill(price("output"), output);
  fill(price("effectiveFrom"), from);
}
async function savePrice(input, output, from, tag) {
  fillPrice(input, output, from);
  await click("保存单价", tag, priceForm());
  await wait(
    () => says(`${MODEL} 自 ${from ?? day()} 起的单价已保存。`, priceForm()),
    tag + "-saved",
  );
}
/** 单价表的每一行，依次是模型、输入、输出和生效期。 */
const table = (name) =>
  find("tbody tr", region(name)).map((row) =>
    [...row.children].map((el) => clean(el.textContent)).join("|"),
  );

const toggle = () =>
  find("summary", card()).find((el) => clean(el.textContent) === "最近调用");
/** 「最近调用」当前页的每一行，依次是时间和用途、模型、用量、费用。 */
const rows = () =>
  find('ul[aria-label="最近调用"] > li').map((row) =>
    find("p", row).map((el) => clean(el.textContent)),
  );
async function openRequests(tag) {
  await openUsage(tag);
  await press(toggle());
  await wait(() => rows().length, tag + "-requests");
}

// —— 对话页 ——

const box = () => field("消息");
const replies = () => find('article[aria-label="模型回复"]');
const answering = () => visible("正在生成…按 Esc 停止");
/** 输入框上方的错误。 */
const reason = () => find('main [role="alert"] > span')[0];
const problem = () => clean(reason()?.textContent) || undefined;
async function newChat(provider = "deepseek") {
  await nav("chat");
  await click("新建对话", "chat-new");
  await wait(() => visible("在下方输入第一条消息。"), "chat-new-empty");
  if (provider === "deepseek") return;
  await selectOption(field("模型服务"), LABELS[provider]);
  await wait(
    () => clean(field("模型服务").textContent) === LABELS[provider],
    "chat-provider",
  );
}
/** 发送后等这一次结束，返回新的回复；没有收到内容时没有回复。 */
async function say(content, tag) {
  const before = replies().length;
  fill(box(), content);
  await click("发送", tag + "-send");
  await wait(
    () => !answering() && (replies().length > before || problem()),
    tag + "-ended",
  );
  return replies()[before];
}

/** 一次计费的对话：回复下方、「最近调用」和月度合计三处都等于手工算出的数。 */
async function billed(provider, content, tokens, cost, used, tag) {
  const sent = await posts();
  await answer(`ok-${tokens.join("-")}`);
  await newChat(provider);
  const reply = await say(content, tag);
  await check(
    visible(REPLY, reply) &&
      visible(`输入 ${tokens[0]} · 输出 ${tokens[1]} tokens`, reply) &&
      visible(`估算 $${cost}`, reply) &&
      !problem() &&
      (await posts()) === sent + 1,
    tag + "-cost-under-reply",
  );
  await openRequests(tag);
  const [input, output] = tokens.map((n) => n.toLocaleString("en-US"));
  const [purpose, name, usage, amount] = rows()[0];
  await check(
    purpose.endsWith("· 对话") &&
      name === `${LABELS[provider]} · ${MODEL}` &&
      usage === `输入 ${input} · 输出 ${output} tokens` &&
      amount === `估算 $${cost}`,
    tag + "-cost-in-requests",
  );
  await check(
    (await adds(tag)).used === used && says(`估算已用 $${used}`, month()),
    tag + "-cost-in-month",
  );
}

// —— 截图和键盘 ——

/** 超出视口，或内容比自己的框还宽。单价表可以横向滚动，会话名称会省略，都不算。 */
const overflowing = () =>
  find("*", dialog() ?? document.querySelector("main")).filter((el) => {
    const { left, right } = el.getBoundingClientRect();
    return (
      !el.closest(".sr-only, .overflow-x-auto, .truncate") &&
      (left < -1 ||
        right > innerWidth + 1 ||
        (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1))
    );
  });
const wide = new Set();
function measure(target) {
  target().scrollIntoView({ block: "start" });
  for (const el of overflowing())
    wide.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
}
async function fits(name) {
  if (wide.size) await mark("overflow-" + name, [...wide].join("\n"));
  await check(!wide.size, "fits-" + name);
}
/** 两种窗口、两种主题各一张。 */
async function views(name, target) {
  await shots(name, () => measure(target));
  await fits(name);
}
/** 900×600 的浅色和深色各一张，之后仍是小窗口、浅色，焦点不动。 */
async function small(name, target) {
  await size(true);
  for (const dark of [false, true]) {
    await theme(dark);
    measure(target);
    await snap(`${name}-${dark ? "dark" : "light"}`, false);
  }
  await theme(false);
  await fits(name);
}

/** 整个在视口内，也没有被别的内容盖住。 */
function seen(el) {
  const { left, top, right, bottom } = el.getBoundingClientRect();
  return (
    top >= 0 &&
    bottom <= innerHeight &&
    el.contains(
      document.elementFromPoint((left + right) / 2, (top + bottom) / 2),
    )
  );
}
/** 只按 Tab，直到焦点落在目标上；焦点每次都应当在窗口里看得见。 */
const unseen = new Set();
async function tabTo(target, tag, step = "Tab") {
  for (let presses = 0; presses < 60; presses++) {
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

// —— 第 1 阶段：用量卡片和每月上限 ——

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

async function cardStates() {
  await size(true);
  await held(async () => {
    await nav("settings");
    await wait(() => says("正在读取模型用量…"), "usage-loading", 3000);
    card().scrollIntoView({ block: "center" });
    await snap("usage-loading-light", false);
    await theme(true);
    await snap("usage-loading-dark", false);
  });
  await theme(false);
  await wait(month, "usage-first-read");
  await check(
    says("本月用量 · " + day().slice(0, 7)) &&
      says("估算已用 $0 · 未设上限") &&
      says("本月还没有计费的模型请求。") &&
      says("还没有填写单价，费用会显示为未知。"),
    "empty-month",
  );
  await small("usage-empty", card);

  // 从导航开始只用键盘：展开「最近调用」，刷新失败，填好的上限不能保存。
  navButton("settings").focus();
  await tabTo(toggle, "kb-requests");
  await seed("busy");
  await key("Enter");
  await wait(() => says("正在读取最近调用…"), "requests-loading", 2000);
  toggle().scrollIntoView({ block: "start" });
  await snap("requests-loading-light", false);
  await theme(true);
  await snap("requests-loading-dark", false);
  await wait(() => says("还没有模型请求。"), "requests-empty");
  await small("requests-empty", toggle);

  await tabTo(() => button("刷新用量", card()), "kb-refresh", "ShiftTab");
  await mark("break-model_policy");
  await key("Enter");
  await wait(() => alerts(card()).length, "usage-refresh-failed");
  await check(
    alerts(card())[0].startsWith("刷新失败：") &&
      alerts(card())[0].endsWith("。" + STALE) &&
      says("估算已用 $0 · 未设上限"),
    "failed-refresh-keeps-old-numbers",
  );
  await small("usage-refresh-failed", card);
  await tabTo(cap, "kb-cap");
  await key("5");
  await key("Enter");
  await check(
    cap().value === "5" &&
      !button("保存上限", capForm()) &&
      !says("每月上限已保存。"),
    "stale-numbers-block-saving",
  );
  await mark("heal-model_policy");
  await tabTo(() => button("刷新用量", card()), "kb-refresh-back", "ShiftTab");
  await key("Enter");
  await wait(() => !alerts(card()).length, "usage-refreshed");

  // 失败期间填的上限还在，回车就能保存。
  await tabTo(cap, "kb-cap-again");
  await check(cap().value === "5", "failed-refresh-keeps-draft");
  await key("Enter");
  await wait(() => says("每月上限已保存。"), "kb-cap-saved");
  await check(
    says("估算已用 $0 · 上限 $5 · 剩余 $5", month()) && focused(cap()),
    "cap-saved-by-keyboard",
  );
  await small("cap-saved", card);

  // 首次读取就失败。
  await mark("break-model_policy");
  await nav("overview");
  await nav("settings");
  await wait(() => button("重试", card()), "usage-failed");
  await check(
    !month() && alerts(card()).length === 1,
    "first-failure-shows-only-the-reason",
  );
  await small("usage-failed", card);
  await tabTo(() => button("重试", card()), "kb-retry");
  await mark("heal-model_policy");
  await key("Enter");
  await wait(month, "usage-retried");
  await check(says("上限 $5 · 剩余 $5"), "retry-reads-the-saved-cap");
}

async function monthlyCap() {
  for (const wrong of ["0", "-1", "1.1234567", "abc"]) {
    fill(cap(), wrong);
    await click("保存上限", "cap-wrong", capForm());
    await check(
      alerts(capForm()).join() ===
        "每月上限须大于 0，最多 6 位小数；不设上限请留空。" &&
        cap().value === wrong &&
        cap().getAttribute("aria-invalid") === "true",
      "wrong-cap-refused",
    );
  }
  await small("cap-wrong", capForm);

  await mark("failsave-model_policy");
  fill(cap(), "2.5");
  await click("保存上限", "cap-fails", capForm());
  await wait(() => alerts(capForm()).length, "cap-save-failed");
  await check(
    cap().value === "2.5" && says("上限 $5 · 剩余 $5", month()),
    "failed-cap-save-keeps-input",
  );
  await small("cap-save-failed", capForm);
  await mark("savesok-model_policy");
  await click("保存上限", "cap-again", capForm());
  await wait(() => says("上限 $2.5 · 剩余 $2.5", month()), "cap-changed");
  await saveCap("", "cap-cleared");
  await check(
    says("估算已用 $0 · 未设上限", month()) &&
      (await invoke("model_usage")).policy.monthlyCap === null,
    "empty-cap-means-no-cap",
  );

  // 另一个进程先保存了 7，这里再保存 9。
  await openUsage("conflict");
  fill(cap(), "9");
  await seed("another-process");
  await click("保存上限", "cap-conflict", capForm());
  await wait(() => alerts(capForm()).length, "cap-conflict-shown");
  await check(
    alerts(capForm()).join() === "上限已在其他窗口变更，请刷新后重试。" &&
      cap().value === "9" &&
      (await invoke("model_usage")).policy.monthlyCap === "7",
    "second-writer-is-refused-and-keeps-input",
  );
  await small("cap-conflict", capForm);
  await click("刷新用量", "cap-conflict-refresh", card());
  await wait(
    () => says("上限已在别处变更，请取消修改后按最新上限重填。", capForm()),
    "cap-conflict-refreshed",
  );
  await check(
    cap().value === "9" &&
      says("上限 $7 · 剩余 $7", month()) &&
      !button("保存上限", capForm()),
    "refresh-shows-latest-cap-and-keeps-draft",
  );
  await small("cap-changed-elsewhere", capForm);
  await click("取消修改", "cap-discard", capForm());
  await check(
    cap().value === "7" && focused(cap()),
    "discard-returns-to-latest-cap",
  );

  // 没保存的上限离开时会先问。
  fill(cap(), "5");
  await press(navButton("overview"));
  await wait(() => dialog() && visible("有未保存的内容"), "cap-leave-asks");
  await click("继续编辑", "cap-stay");
  await wait(() => !dialog(), "cap-stayed");
  await check(cap().value === "5", "leaving-does-not-lose-the-draft");
  await click("保存上限", "cap-final", capForm());
  await wait(() => says("上限 $5 · 剩余 $5", month()), "cap-final-saved");
}

// —— 第 2 阶段：单价 ——

const PRICE_ERRORS = {
  model: "请填写模型 ID。",
  input: "输入单价须为大于 0 的数字，最多 6 位小数。",
  output: "输出单价须为大于 0 的数字，最多 6 位小数。",
  effectiveFrom: "请填写有效的生效日期（YYYY-MM-DD）。",
};
/** 只有这些项标成填错并写明原因，焦点在第一处，而且看得见。 */
const wrongFields = (...names) =>
  Object.entries(PRICE_ERRORS).every(
    ([name, text]) =>
      says(text, priceForm()) === names.includes(name) &&
      (price(name).getAttribute("aria-invalid") === "true") ===
        names.includes(name),
  ) &&
  focused(price(names[0])) &&
  seen(price(names[0]));

/** 从导航开始只用键盘填一条单价，先全部填错，再逐项改对。模型 ID 只能用数字键输入。 */
async function priceByKeyboard() {
  await size(true);
  navButton("settings").focus();
  await tabTo(() => price("input"), "kb-price-input");
  await key("0");
  await tabTo(() => price("effectiveFrom"), "kb-price-date");
  await key("1");
  await tabTo(() => button("保存单价", priceForm()), "kb-price-save");
  await key("Enter");
  await check(
    wrongFields("model", "input", "output", "effectiveFrom"),
    "every-wrong-field-is-explained",
  );
  await small("price-wrong", priceForm);

  await key("7");
  await key("0");
  await key("Enter");
  await check(
    wrongFields("input", "output", "effectiveFrom"),
    "focus-moves-to-the-next-wrong-field",
  );
  // 离开再回来会选中原来的内容，直接输入就是替换。
  await key("Tab");
  await key("ShiftTab");
  await key("2");
  await key("Enter");
  await check(wrongFields("output", "effectiveFrom"), "input-price-fixed");
  await key("8");
  await key("Enter");
  await check(wrongFields("effectiveFrom"), "output-price-fixed");
  await small("price-one-wrong", priceForm);

  await tabTo(() => button("选择生效日期"), "kb-calendar");
  await key("Enter");
  await wait(() => focused(button(day())), "kb-calendar-open");
  await key("Enter");
  await tabTo(() => button("应用"), "kb-calendar-apply");
  await key("Enter");
  await wait(() => !dialog(), "kb-calendar-closed");
  await check(price("effectiveFrom").value === day(), "calendar-fills-today");
  await tabTo(() => button("保存单价", priceForm()), "kb-price-save-again");
  await key("Enter");
  await wait(() => says(`70 自 ${day()} 起的单价已保存。`), "kb-price-saved");
  await check(
    table("当前单价").join() === `DeepSeek · 70|$2|$8|${day()} 起`,
    "price-saved-by-keyboard",
  );
  await small("price-saved", prices);
}

async function priceHistory() {
  await size(false);
  await mark("failsave-ops_params");
  fillPrice("1", "4");
  await click("保存单价", "price-fails", priceForm());
  await wait(() => alerts(priceForm()).length, "price-save-failed");
  await check(
    price("model").value === MODEL &&
      price("input").value === "1" &&
      price("output").value === "4" &&
      price("effectiveFrom").value === day() &&
      !says(MODEL, region("当前单价")),
    "failed-price-save-keeps-input",
  );
  await small("price-save-failed", priceForm);
  await mark("savesok-ops_params");
  await click("保存单价", "price-again", priceForm());
  await wait(() => says(MODEL, region("当前单价")), "price-listed");

  // 同一天再填一次是更正，不会多出一行。
  await savePrice("2", "8", undefined, "price-corrected");
  const [corrected] = (await invoke("model_usage")).prices.filter(
    (row) => row.model === MODEL,
  );
  await check(
    table("当前单价").join(";") ===
      `DeepSeek · 70|$2|$8|${day()} 起;DeepSeek · ${MODEL}|$2|$8|${day()} 起` &&
      corrected.version === 2 &&
      !says("历史与未生效单价", prices()),
    "same-day-price-is-corrected",
  );
  await savePrice("1.5", "6", day(-1), "price-yesterday");
  await savePrice("5", "20", day(30), "price-later");
  await press(
    find("summary", prices()).find(
      (el) => clean(el.textContent) === "历史与未生效单价（2）",
    ),
  );
  await priceTables("saved");
  await views("prices", prices);
}
/** 当前单价和历史、未生效的单价分开列。 */
const priceTables = (tag) =>
  check(
    table("当前单价").join(";") ===
      [
        `DeepSeek · 70|$2|$8|${day()} 起`,
        `DeepSeek · ${MODEL}|$2|$8|${day()} 至 ${day(30)}（不含结束日）`,
      ].join(";") &&
      table("历史与未生效单价").join(";") ===
        [
          `DeepSeek · ${MODEL}|$5|$20|${day(30)} 起 · 未生效`,
          `DeepSeek · ${MODEL}|$1.5|$6|${day(-1)} 至 ${day()}（不含结束日） · 已结束`,
        ].join(";"),
    tag + "-prices-listed-by-period",
  );

// —— 第 3 阶段：计费和额度 ——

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

async function billing() {
  // 连接测试：12 × 2 + 1 × 8 = 32 微美元。
  await answer("ok");
  await click("测试连接", "test");
  await wait(() => visible("连接成功"), "test-ok");
  await openRequests("test");
  await check(
    rows().length === 1 &&
      rows()[0][0].endsWith("· 连接测试") &&
      rows()[0].slice(1).join("|") ===
        `DeepSeek · ${MODEL}|输入 12 · 输出 1 tokens|估算 $0.000032` &&
      (await adds("test")).used === "0.000032" &&
      says("估算已用 $0.000032 · 上限 $5 · 剩余 $4.999968", month()),
    "connection-test-is-billed",
  );

  // 1234 × 2 + 56 × 8 = 2916 微美元。
  await billed(
    "deepseek",
    "SAMPLE first",
    [1234, 56],
    "0.002916",
    "0.002948",
    "deepseek",
  );
  await nav("chat");
  await views("chat-cost", () => document.querySelector("main"));

  // 设了上限而没有单价：不发送。取消上限后可以发送，费用写未知，不写 0。
  let sent = await posts();
  await answer("ok-1000-200");
  await newChat("openai");
  await say("SAMPLE no price", "no-price");
  await check(
    problem() ===
      `已设每月上限，但 ${MODEL} 没有今天生效的单价，无法估算费用。请在设置页填写单价。${UNSENT}` &&
      (await posts()) === sent,
    "missing-price-refused-without-a-request",
  );
  await small("chat-no-price", box);
  await size(false);
  await openUsage("uncap");
  await saveCap("", "uncap");
  await nav("chat");
  await click("重试", "unpriced");
  await wait(() => replies().length && !answering(), "unpriced-reply");
  await check(
    visible(REPLY, replies()[0]) &&
      visible("输入 1000 · 输出 200 tokens", replies()[0]) &&
      visible(UNPRICED, replies()[0]) &&
      (await posts()) === sent + 1,
    "unpriced-reply-says-unknown",
  );
  await openRequests("unpriced");
  await check(
    rows()[0].slice(1).join("|") ===
      `${LABELS.openai} · ${MODEL}|输入 1,000 · 输出 200 tokens|${UNPRICED}` &&
      says("估算已用 $0.002948 · 未设上限", month()) &&
      says(`1 次请求${UNPRICED}，不在已用金额里。`, month()) &&
      (await adds("unpriced")).unpricedCount === 1,
    "unpriced-request-says-unknown",
  );
  await views("month-unpriced", month);

  // 按提示补上单价：1000 × 1 + 200 × 2 = 1400 微美元。之前那次仍是未知。
  await click(`为 ${MODEL} 填写单价`, "price-prefill", prices());
  await check(
    clean(field("模型服务", priceForm()).textContent) === LABELS.openai &&
      price("model").value === MODEL &&
      focused(price("input")),
    "missing-price-form-is-prefilled",
  );
  fill(price("input"), "1");
  fill(price("output"), "2");
  await click("保存单价", "price-openai", priceForm());
  await wait(
    () => says(`${LABELS.openai} · ${MODEL}`, region("当前单价")),
    "price-openai-saved",
  );
  await billed(
    "openai",
    "SAMPLE priced",
    [1000, 200],
    "0.0014",
    "0.004348",
    "openai",
  );

  // 有小数的单价向上取整：20 × 3 + 5 × 15.5 = 137.5，记 138 微美元。
  await selectOption(field("模型服务", priceForm()), LABELS.anthropic);
  await savePrice("3", "15.5", undefined, "price-anthropic");
  await billed(
    "anthropic",
    "SAMPLE rounded",
    [20, 5],
    "0.000138",
    "0.004486",
    "anthropic",
  );
  await views("month-billed", month);
  await views("requests-billed", toggle);
  await saveCap("5", "recap");
}

/** 连接测试和对话都被拦下，服务没有收到请求。 */
async function budget() {
  let sent = await posts();
  await answer("ok");
  // 剩 0.06 − 0.004486 = 0.055514，不够 8192 × 8 = 65536 微美元。
  await openUsage("low");
  await saveCap("0.06", "low");
  await check(
    says("上限 $0.06 · 剩余 $0.055514", month()) &&
      alerts(month()).join() ===
        `剩余额度不够用 DeepSeek · ${MODEL} 再发一次对话或 AI 生成，发送前至少要预留 $0.065536。请核对用量，或调高上限。`,
    "low-budget-is-announced",
  );
  await views("month-low", month);
  await newChat();
  await say("SAMPLE low budget", "low-chat");
  await check(
    problem() ===
      `这次请求最多可能花费 $${usd(reservation("SAMPLE low budget"))}，每月上限只剩 $0.055514。请在设置页核对用量或调高上限。${UNSENT}` &&
      !replies().length &&
      (await posts()) === sent,
    "low-budget-chat-not-sent",
  );
  await views("chat-low-budget", box);

  // 调高上限后重试同一条消息：又花 32 微美元，共 0.004518。
  await openUsage("raise");
  await saveCap("0.1", "raise");
  await nav("chat");
  await click("重试", "raised");
  await wait(() => replies().length && !answering(), "raised-reply");
  await check(
    visible("估算 $0.000032", replies()[0]) && (await posts()) === sent + 1,
    "raised-cap-sends-the-same-message",
  );

  // 剩 0.095482，只算输出够用，加上一万个汉字就不够：提示可以新建会话。
  sent = await posts();
  const long = "验收".repeat(5000);
  await newChat();
  await say(long, "long-chat");
  await check(
    problem() ===
      `这次请求最多可能花费 $${usd(reservation(long))}，每月上限只剩 $0.095482。请在设置页核对用量或调高上限，也可以新建会话发送更短的内容。${UNSENT}` &&
      (await posts()) === sent,
    "long-message-not-sent",
  );
  await newChat();
  await say("SAMPLE short", "short-chat");
  await check(
    visible("估算 $0.000032", replies()[0]) && (await posts()) === sent + 1,
    "short-message-in-new-chat-is-sent",
  );

  // 上限用完：连接测试也不发送。
  sent = await posts();
  await openUsage("spent");
  await saveCap("0.000001", "spent");
  await check(
    says("估算已用 $0.00455 · 上限 $0.000001 · 剩余 $0", month()) &&
      alerts(month()).join() ===
        "已达每月上限，不再发送新的模型请求。请核对用量，或调高上限。",
    "spent-budget-is-announced",
  );
  await views("month-spent", month);
  await click("测试连接", "spent-test");
  await wait(() => visible("连接失败："), "spent-test-refused");
  await check(
    visible("，每月上限只剩 $0。请在设置页核对用量或调高上限。" + UNSENT) &&
      (await posts()) === sent,
    "spent-budget-test-not-sent",
  );
  await small("test-spent", () => part("ai-test-heading"));
  // 还在小窗口里。新建对话后焦点在输入框，按 Enter 发送：原因就在输入框上方，不滚动也看得到。
  await newChat();
  await check(focused(box()) && seen(box()), "new-chat-focuses-the-message");
  fill(box(), "SAMPLE spent");
  await key("Enter");
  await wait(problem, "spent-chat-refused");
  await snap("chat-spent", false);
  await check(
    problem().endsWith(UNSENT) &&
      seen(reason()) &&
      !replies().length &&
      (await posts()) === sent,
    "spent-budget-chat-not-sent",
  );
  await size(false);
  await openUsage("restore-cap");
  await saveCap("5", "restore-cap");
  await check(
    (await adds("budget")).used === "0.00455",
    "refusals-cost-nothing",
  );
}

// —— 第 4 阶段：失败、停止和强制结束 ——

async function failures() {
  await openUsage("failures");
  const start = await adds("failures-start");
  let [used, pending, unknown] = [
    micros(start.used),
    micros(start.pending),
    start.unknownCount,
  ];
  /** 已用、预留和待核实次数等于手工累计的数；还没有结束的请求已计入预留。 */
  const totals = async (tag) => {
    const usage = await adds(tag);
    await check(
      micros(usage.used) === used &&
        micros(usage.pending) === pending &&
        usage.unknownCount === unknown,
      tag + "-totals",
    );
  };
  const latest = async () =>
    (await invoke("list_model_requests", { page: 1 })).entries[0];

  // 连续 401：对话 3 次、连接测试 1 次，都不计费。
  const REFUSED =
    "凭据无效或已过期，请更换 API Key（HTTP 401：synthetic invalid key）。";
  let sent = await posts();
  await answer("401");
  await newChat();
  await say("SAMPLE refused", "refused");
  await check(problem() === REFUSED, "refused-key-is-explained");
  await views("chat-refused", box);
  for (const turn of [2, 3]) {
    await click("重试", "refused-again");
    await wait(
      async () =>
        !answering() &&
        problem() === REFUSED &&
        (await posts()) === sent + turn,
      "refused-again-ended",
    );
  }
  await openUsage("refused");
  await click("测试连接", "refused-test");
  await wait(() => visible("连接失败：" + REFUSED), "refused-test-ended");
  await check((await posts()) === sent + 4, "four-requests-were-refused");
  await totals("refused");
  await openRequests("refused");
  await check(
    rows()
      .slice(0, 4)
      .every(([, , tokens, cost]) => tokens === "用量未知" && cost === FREE),
    "refused-requests-are-not-billed",
  );
  await views("requests-refused", toggle);

  // 只有普通的 400 不计费；已经开始生成才返回的 400 和 500 都留作待核实。
  const BAD = "请求被服务拒绝，请检查模型名称或账户额度（HTTP 400：";
  for (const [behavior, text, billable] of [
    ["400", BAD + "synthetic qa error）。", false],
    ["400-limit", BAD + "Could not finish the message", true],
    ["400-filter", BAD + "Output blocked by content filtering policy", true],
    [
      "500",
      "服务暂时不可用，请稍后再试（HTTP 500：synthetic qa error）。",
      true,
    ],
  ]) {
    const tag = "status-" + behavior;
    const content = "SAMPLE " + behavior;
    await answer(behavior);
    await newChat();
    await say(content, tag);
    if (billable) {
      pending += reservation(content);
      unknown++;
    }
    await check(
      problem().startsWith(text) &&
        (await latest()).status === (billable ? "unknown" : "released"),
      tag + "-explained",
    );
    await totals(tag);
  }

  // 正常回复但没有用量，回复到一半断开，回复到一半由用户停止。
  await answer("nousage");
  await newChat();
  let reply = await say("SAMPLE nousage", "nousage");
  pending += reservation("SAMPLE nousage");
  unknown++;
  await check(
    visible(REPLY, reply) &&
      visible("输入 未知 · 输出 未知 tokens", reply) &&
      visible("费用未知（没有收到用量）", reply),
    "reply-without-usage-says-unknown",
  );
  await totals("nousage");
  await answer("cut");
  await newChat();
  reply = await say("SAMPLE cut", "cut");
  pending += reservation("SAMPLE cut");
  unknown++;
  await check(
    visible("已中断", reply) &&
      visible("费用未知（没有收到用量）", reply) &&
      problem() === "连接中断，回复不完整。",
    "cut-reply-is-kept",
  );
  await small("chat-cut", box);
  await totals("cut");
  await answer("hang");
  await newChat("anthropic");
  fill(box(), "SAMPLE hang");
  await key("Enter");
  await wait(() => answering() && visible("这是验收用的"), "hang-streaming");
  await escapeKey();
  await wait(() => !answering() && replies().length, "hang-stopped");
  const stopped = await latest();
  pending += micros(stopped.estimatedUsd);
  unknown++;
  await check(
    visible("已中断", replies()[0]) &&
      visible("输入 12 · 输出 未知 tokens", replies()[0]) &&
      problem() === STOPPED &&
      stopped.status === "unknown" &&
      micros(stopped.estimatedUsd) > 0,
    "stopped-reply-is-kept",
  );
  await totals("hang");
  await openRequests("unknown");
  await check(
    says(
      `${unknown} 次请求待核实：没有收到完整用量，按预留金额计入，不会自动退回。`,
      month(),
    ) &&
      says(
        `预留 $${usd(pending)}：请求进行中或用量待核实，已从剩余额度扣除。`,
        month(),
      ) &&
      rows()[0].slice(2).join("|") ===
        `输入 12 tokens · 输出未知|待核实，暂按 $${stopped.estimatedUsd} 计入`,
    "unknown-requests-keep-their-reservation",
  );
  await views("month-unknown", month);
  await views("requests-unknown", toggle);

  // 服务恢复：100 × 2 + 20 × 8 = 360 微美元。
  used += 360;
  await billed(
    "deepseek",
    "SAMPLE recovered",
    [100, 20],
    "0.00036",
    usd(used),
    "recovered",
  );
  await totals("recovered");

  // 停在 TLS 握手：内容没有发出，停止后不计费。
  sent = await posts();
  await answer("tls");
  await newChat();
  fill(box(), "SAMPLE tls");
  await click("发送", "tls-send");
  await wait(
    async () => (await mark("requests")).includes("TLS"),
    "tls-connected",
    8000,
  );
  await check(
    answering() && (await latest()).status === "pending",
    "tls-request-is-reserved",
  );
  await small("chat-tls", box);
  await click("停止", "tls-stop");
  await wait(() => !answering() && problem() === STOPPED, "tls-stopped");
  await check(
    (await posts()) === sent && (await latest()).status === "released",
    "tls-request-was-never-sent",
  );
  await totals("tls");
  await openRequests("tls");
  await check(
    rows()[0].slice(2).join("|") === `用量未知|${FREE}`,
    "tls-request-is-not-billed",
  );
  await small("requests-tls", toggle);
  await size(false);

  // 服务收下请求但一直不回应，这时强制结束进程。
  await answer("silent");
  await newChat();
  fill(box(), CRASHED);
  await click("发送", "crash-send");
  await wait(async () => (await posts()) === sent + 1, "crash-request-arrived");
  pending += reservation(CRASHED);
  await totals("crash");
  await openRequests("crash");
  await check(rows()[0][3] === "进行中", "running-request-is-listed");
  await views("requests-running", toggle);
  void mark("crash");
  await pause(15000);
  throw Error("still-running");
}

// —— 第 5、6 阶段：强制结束以后 ——

/** 被中断的那次请求：预留金额不变，status 是现在应当列成的状态。 */
async function interrupted(status, shown, tag) {
  const usage = await adds(tag);
  const list = await everyRequest();
  const unknown = list.filter((row) => row.status === "unknown").length;
  // 开始时间改早以后，它按时间排在别的请求后面。
  const index = list.findIndex(
    (row) =>
      row.costUsd === null && micros(row.estimatedUsd) === reservation(CRASHED),
  );
  await check(
    list[index]?.status === status &&
      list.every((row) => row.status !== "pending" || row === list[index]) &&
      usage.unknownCount === unknown,
    tag + "-keeps-the-reservation",
  );
  await openRequests(tag);
  for (let page = 1; page <= Math.floor(index / 20); page++) {
    await click("下一页", tag + "-next", card());
    await wait(() => says(`第 ${page + 1} 页，共`), tag + "-page");
  }
  await check(
    rows()[index % 20].slice(1).join("|") ===
      `DeepSeek · ${MODEL}|用量未知|${shown(list[index].estimatedUsd)}` &&
      says(
        `${unknown} 次请求待核实：没有收到完整用量，按预留金额计入，不会自动退回。`,
        month(),
      ) &&
      says(
        `预留 $${usage.pending}：请求进行中或用量待核实，已从剩余额度扣除。`,
        month(),
      ),
    tag + "-shown-in-both-places",
  );
}

const BUILTIN = "内置 Agent";
const EXTERNAL = "SAMPLE Claude Code";
const agent = (name) =>
  find("button[aria-pressed]").find((el) => visible(name, el));
/** 外部 Agent 的令牌仍能通过本机 MCP 服务。 */
async function tokenWorks(tag) {
  await press(agent(EXTERNAL));
  await click("测试连接", tag);
  await wait(
    () => visible(`测试结果：whoami 返回「${EXTERNAL}，只读」`),
    tag + "-ok",
  );
}
/** 普通对话照常发送和计费，每次 32 微美元。 */
async function chatWorks(tag) {
  await answer("ok");
  await newChat();
  const reply = await say("SAMPLE " + tag, tag);
  await check(visible("估算 $0.000032", reply) && !problem(), tag + "-works");
  await nav("ops-agents");
  await wait(() => agent(BUILTIN), tag + "-back");
}

async function builtinAgent() {
  await nav("ops-agents");
  await wait(() => agent(BUILTIN), "agents");
  await click("新建 Agent", "agent-new");
  const form = await wait(dialog, "agent-form");
  fill(field("名称", form), EXTERNAL);
  await click("创建", "agent-create", form);
  // 令牌只显示这一次，不截图。
  await click("我已保存，关闭", "agent-token-closed");
  await wait(() => !dialog() && agent(EXTERNAL), "agent-created");
  await tokenWorks("token-before");

  await press(agent(BUILTIN));
  await wait(() => button("停用"), "builtin-selected");
  // 徽标只写启用状态，身份写在名称下面一行。
  const badge = () => clean(agent(BUILTIN).lastElementChild.textContent);
  await check(
    !button("测试连接") &&
      !button("重置令牌") &&
      visible("应用自带 · 对话中只读，后台任务可提交", agent(BUILTIN)) &&
      badge() === "已启用",
    "builtin-has-no-token",
  );
  await views("builtin-active", () => part("agents-heading"));
  await click("停用", "builtin-disable");
  await wait(() => badge() === "已停用", "builtin-disabled");
  await views("builtin-disabled", () => part("agents-heading"));
  await chatWorks("chat-while-disabled");
  await tokenWorks("token-while-disabled");
  await press(agent(BUILTIN));
  await click("启用", "builtin-enable");
  await wait(() => badge() === "已启用", "builtin-enabled");
  await chatWorks("chat-after-enabling");
  await tokenWorks("token-after-enabling");
}

/** 只替换选文件这一步：由驱动固定选数据目录外的同一个文件，其余都走产品代码。 */
function chooseFiles() {
  const send = window.fetch;
  const steps = { create_backup: "backup", prepare_restore: "restore" };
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

async function backupAndRestore() {
  chooseFiles();
  const current = () =>
    table("当前单价").find((row) => row.startsWith(`DeepSeek · ${MODEL}|`));
  await openUsage("backup");
  await check(current().includes("|$2|$8|"), "price-before-backup");
  await nav("data");
  await click("创建备份", "backup-create");
  await wait(() => visible("备份已完成"), "backup-created");

  // 备份之后更正单价、改上限，再按新单价发一次：1000 × 4 + 100 × 16 = 5600 微美元。
  await openUsage("later");
  await savePrice("4", "16", undefined, "price-after-backup");
  await saveCap("6", "cap-after-backup");
  await check(current().includes("|$4|$16|"), "price-changed-after-backup");
  await answer("ok-1000-100");
  await newChat();
  const later = await say("SAMPLE after backup", "chat-after-backup");
  await check(visible("估算 $0.0056", later), "billed-at-the-new-price");
  const state = async (tag) => {
    const { prices: ignored, ...usage } = await adds(tag);
    return JSON.stringify([usage, await everyRequest()]);
  };
  const before = await state("before-restore");
  await openUsage("before-restore");
  await views("before-restore", month);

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
  await check((await state("after-restore")) === before, "ledger-not-restored");
  await openUsage("restored");
  await check(
    current().includes("|$2|$8|") && says("· 上限 $6 ·", month()),
    "price-restored-and-cap-kept",
  );
  await views("restored-month", month);
  await views("restored-prices", prices);

  // 之后按恢复的单价计费：1000 × 2 + 100 × 8 = 2800 微美元。
  await newChat();
  const reply = await say("SAMPLE after restore", "chat-after-restore");
  await check(visible("估算 $0.0028", reply), "billed-at-the-restored-price");
}

// —— 第 7 阶段：「最近调用」的翻页和失败，只用键盘 ——

async function paging() {
  const list = await everyRequest();
  const pages = Math.ceil(list.length / 20);
  const turn = (name) =>
    find("button", card()).find((el) => clean(el.textContent) === name);
  const off = (name) => turn(name).getAttribute("aria-disabled") === "true";
  const at = (page) => says(`第 ${page} 页，共 ${pages} 页`);
  const listed = (page) =>
    rows().length === list.slice((page - 1) * 20, page * 20).length;

  await size(true);
  await openUsage("paging");
  const usage = await adds("paging");
  await check(
    says("估算已用 $" + usage.used, month()) &&
      !says("sample-long-model", month()),
    "last-month-is-not-in-this-month",
  );
  navButton("settings").focus();
  await tabTo(toggle, "kb-expand");
  await key("Enter");
  await wait(() => at(1) && listed(1), "page-1");
  await check(off("上一页") && !off("下一页"), "first-page-has-no-previous");
  await views("requests-first-page", toggle);
  await size(true);

  await tabTo(() => turn("下一页"), "kb-next");
  for (let page = 2; page <= pages; page++) {
    await key("Enter");
    await wait(() => at(page) && listed(page), "page-" + page);
    await check(
      focused(turn("下一页")) && seen(turn("下一页")),
      "turning-keeps-focus-in-view",
    );
  }
  await check(
    off("下一页") && says("sample-long-model-sample-long-model-"),
    "last-page-lists-the-oldest",
  );
  await key("Enter");
  await check(at(pages) && focused(turn("下一页")), "last-page-stays");
  await small("requests-last-page", toggle);
  await small("requests-long-name", () =>
    find('ul[aria-label="最近调用"] > li').at(-1),
  );

  // 翻页较慢：先写明正在读取哪一页，旧内容还在。
  await tabTo(() => turn("上一页"), "kb-previous", "ShiftTab");
  await seed("busy");
  await key("Space");
  await wait(() => says(`正在读取第 ${pages - 1} 页…`), "turning", 2000);
  await check(listed(pages) && off("上一页"), "turning-keeps-the-old-page");
  toggle().scrollIntoView({ block: "start" });
  await snap("requests-turning-light", false);
  await theme(true);
  await snap("requests-turning-dark", false);
  await theme(false);
  await wait(() => at(pages - 1) && listed(pages - 1), "turned");

  // 翻页失败、重试；刷新失败、再刷新；首次读取失败、重试。月度合计一直读得到。
  await seed("hide-list");
  await key("Enter");
  await wait(
    () =>
      alerts(card()).join() ===
      `第 ${pages - 2} 页读取失败：${UNAVAILABLE}。${STALE}`,
    "turn-failed",
  );
  await check(
    listed(pages - 1) && at(pages - 1),
    "failed-turn-keeps-the-old-page",
  );
  await small("requests-turn-failed", toggle);
  await tabTo(() => button("重试", card()), "kb-turn-retry", "ShiftTab");
  await seed("show-list");
  await key("Enter");
  await wait(() => at(pages - 2) && listed(pages - 2), "turn-retried");

  await tabTo(() => button("刷新用量", card()), "kb-list-refresh", "ShiftTab");
  await seed("hide-list");
  await key("Enter");
  await wait(
    () => alerts(card()).join() === `刷新失败：${UNAVAILABLE}。${STALE}`,
    "list-refresh-failed",
  );
  await check(
    listed(pages - 2) && says("估算已用 $" + usage.used, month()),
    "failed-list-refresh-keeps-rows-and-totals",
  );
  await small("requests-refresh-failed", toggle);
  await tabTo(toggle, "kb-collapse");
  await key("Enter");
  await wait(() => !rows().length && !alerts(card()).length, "collapsed");
  await key("Enter");
  await wait(
    () => alerts(card()).join() === UNAVAILABLE + "。",
    "list-first-read-failed",
  );
  await check(
    !rows().length && says("估算已用 $" + usage.used, month()),
    "failed-list-leaves-totals-readable",
  );
  await small("requests-failed", toggle);
  await tabTo(() => button("重试", card()), "kb-list-retry");
  await seed("show-list");
  await key("Enter");
  await wait(() => at(1) && listed(1), "list-retried");
}

run(async () => {
  if (PHASE === 1) {
    await isolation();
    await cardStates();
    await monthlyCap();
    await focusStayedInView();
  } else if (PHASE === 2) {
    await openUsage("restart");
    await check(says("上限 $5 · 剩余 $5"), "cap-kept-after-restart");
    await priceByKeyboard();
    await priceHistory();
    await focusStayedInView();
  } else if (PHASE === 3) {
    await openUsage("restart");
    await press(
      find("summary", prices()).find(
        (el) => clean(el.textContent) === "历史与未生效单价（2）",
      ),
    );
    await priceTables("restarted");
    await enableAi();
    await billing();
    await budget();
  } else if (PHASE === 4) {
    await failures();
  } else if (PHASE === 5) {
    await interrupted("pending", () => "进行中", "after-crash");
    await views("after-crash", month);
  } else if (PHASE === 6) {
    await interrupted(
      "unknown",
      (amount) => `待核实，暂按 $${amount} 计入`,
      "overdue",
    );
    await views("overdue", month);
    await views("overdue-requests", toggle);
    await builtinAgent();
    await backupAndRestore();
  } else {
    await paging();
    await focusStayedInView();
  }
});
