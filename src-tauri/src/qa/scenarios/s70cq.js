// 费率编辑页用模型识别报价：确认框和发出的全文、运行中的锁定、草稿和原件、负责人确认，
// 四种原件、原文里没有的数字、额度用完、厂商报错、途中停止和变化、与选品任务互斥、退出后中断。
// 断言名以 c 加两位数开头的，数字是 docs/validation/issue70.md「第三次交付待协调者实测」的条目。
// phases: 4
// prepare 1: s70cq-base
// uses: agent.js
const TASK = "类目节点：100:200:300";
const PRODUCT = "合成样品甲 折叠收纳盒";
/** 由合成报价的货代、渠道和目的地组成，候选的成本方案里有它。 */
const CHANNEL = "示例货代|空派|美西";
const QUOTE = [
  "SAMPLE-QUOTE 示例货代 张三 2099年1月15日前有效",
  "美西空派包税：21KG起，45元/KG；满45KG，43.5元/KG。体积重除6000，时效12天",
  "美东空派：21KG起，48元/KG。体积重除6000，时效15天",
].join("\n");
const WEST = "空派 · 美西 · 示例货代";
const EAST = "空派 · 美东 · 示例货代";
const NOT_SAVED = "没有写入草稿。";
const LOCKED = "内置 Agent 正在识别报价，结束前不能录入新的报价或费率。";

/** 照抄原文整理出的一条草稿。没有写生效日，由平台填当天。 */
const draft = (
  destination,
  bands,
  days,
  forwarder = "示例货代",
  channel = "空派",
) => ({
  forwarder,
  contact: "",
  channel,
  destination,
  effectiveTo: "2099-01-16",
  period: "both",
  quote: {
    billing: { kg: { divisor_cm3: "6000" } },
    minimum: "21",
    bands: Object.entries(bands).map(([from, rate]) => ({ from, rate })),
    currency: "CNY",
    extra_flat: "0",
    extra_per_carton: "0",
    extra_rate: "0",
    transit_days: days,
    tax_included: false,
  },
});
const west = draft("美西", { 21: "45", 45: "43.5" }, 12);
// 不包税的渠道还要有 HTS 编码才能试算，合成商品没有。
west.quote.tax_included = true;
const east = draft("美东", { 21: "48" }, 15);
/** 原文里没有 46。 */
const invented = draft("美西", { 21: "46" }, 12);
const submit = (...drafts) => say(tool("quote_draft_submit", { drafts }));

const source = () => document.getElementById("rate-source");
const recognizer = () =>
  find("button").find((el) => clean(el.textContent) === "用模型识别");
const hint = () =>
  clean(document.getElementById("rate-model-hint")?.textContent);
const original = () => region("原件文字");
const fullText = () => region("将发送给 DeepSeek 的全文");
const sectionButton = (name) =>
  find("button", region("费率分区")).find((el) =>
    clean(el.textContent).startsWith(name),
  );
/** 页面上写的最近一次识别的结果。 */
const quoteResult = () =>
  clean(
    find('p[tabindex="-1"]').find((el) =>
      clean(el.textContent).startsWith("报价识别 · "),
    )?.textContent,
  );
const rateRow = (name) =>
  find("tr", region("报价与费率明细")).find((row) =>
    clean(row.querySelector('th[scope="row"]')?.textContent).startsWith(name),
  );
/** 已写入的费率和原件各有多少。 */
const saved = async () =>
  [
    await mark("count-ops_rate_entries"),
    await mark("count-ops_rate_sources"),
  ].join("/");
const pendingCount = async () => (await invoke("list_ops_rates")).pendingCount;
const quoteJob = async () => {
  const { running, latest } = await invoke("list_agent_jobs", { taskIds: [] });
  return [running, ...latest].find((job) => job?.kind === "quote");
};

/** 附着的原件和 bytes 逐字节相同，详情里写的 SHA-256 就是它的。 */
async function sameOriginal(tag, bytes) {
  const heading = find("summary").find(
    (el) => clean(el.textContent) === "原件校验与版本记录",
  );
  await press(heading);
  const written = (name) =>
    find("p", heading.parentElement)
      .map((el) => clean(el.textContent))
      .find((text) => text.startsWith(name + " "))
      ?.slice(name.length + 1);
  await wait(() => written("SHA-256"), tag + "-record");
  const { content, recorded, computed } = JSON.parse(
    await mark("seed-s70cq-original-" + written("原件编号")),
  );
  await mark(tag + "-sha256", `${bytes.length} 字节，${written("SHA-256")}`);
  const binary = Array.from(bytes, (byte) => String.fromCharCode(byte));
  await check(
    bytes.length > 0 &&
      content === btoa(binary.join("")) &&
      [recorded, computed].every((hash) => hash === written("SHA-256")),
    tag + "-original-is-the-same-byte-for-byte",
  );
}

async function openLibrary(tag) {
  if (!isOpen("ops-rates")) await nav("ops-rates");
  await wait(() => region("费率分区"), tag + "-library");
}
async function openEditor(tag) {
  await openLibrary(tag);
  await click("录入报价", tag + "-new");
  await wait(() => visible("录入头程报价"), tag + "-editor");
}
/** 录入页有没保存的内容，离开时先问。 */
async function leave(page, tag) {
  await press(navButton(page));
  await wait(() => visible("有未保存的内容", dialog()), tag + "-unsaved");
  await click("放弃并离开", tag + "-discard", dialog());
  await wait(() => !dialog() && isOpen(page), tag + "-left");
}
/** 在录入页点「用模型识别」，确认后等第一个请求到达。 */
async function begin(tag, ...rounds) {
  const before = await posts();
  await jobScript(...rounds);
  await click("用模型识别", tag + "-ask");
  await wait(loaded, tag + "-dialog");
  await click("开始", tag + "-start", dialog());
  await wait(() => !dialog() && running(), tag + "-running");
  await received(before + 1, tag + "-first-request");
}
async function paste(text, tag, ...rounds) {
  if (!source()) await openEditor(tag);
  fill(source(), text);
  await begin(tag, ...rounds);
}
async function quoteEnded(tag) {
  await wait(() => !running() && quoteResult(), tag + "-ended", 60000);
  await mark("result-" + tag, quoteResult());
  return quoteResult();
}

// —— 第 1 阶段：粘贴报价，识别，由负责人确认 ——

/** 没有原文时按钮停用；还没设好模型时写明缺什么，去设置前先问要不要丢掉原文。 */
async function nothingSetUp() {
  await openEditor("start");
  await check(
    recognizer().disabled &&
      hint() ===
        "粘贴原文后可用。「提取报价」只在本机处理，「用模型识别」会把全文发给你选的模型厂商。",
    "recognizing-needs-a-text",
  );
  fill(source(), QUOTE);
  await click("用模型识别", "start-ask");
  await wait(loaded, "start-dialog");
  await check(
    visible(
      "还不能开始：还没有启用 AI 模型服务。还没有保存厂商的 API Key。还没有设置每月上限。",
      dialog(),
    ) && !canStart(),
    "quote-dialog-lists-what-is-missing",
  );
  await tight("quote-dialog-not-ready");
  await click("去设置", "start-settings", dialog());
  await wait(() => visible("有未保存的内容", dialog()), "start-unsaved");
  await click("继续编辑", "start-keep", dialog());
  await wait(() => !dialog() && focused(recognizer()), "start-kept");
  await check(source().value === QUOTE, "the-text-is-kept");
  await leave("settings", "start");
}

async function setUp() {
  await enableAi();
  await openUsage("setup");
  await savePrices();
  await saveCap("20", "setup-cap");
}

/** 确认框写明厂商、模型和全文，发出的就是这一份。 */
async function pasted() {
  await openEditor("c16");
  fill(field("货代"), "SAMPLE-FORM");
  fill(field("渠道"), "SAMPLE-FORM");
  fill(source(), QUOTE);
  await click("用模型识别", "c16-ask");
  await wait(loaded, "c16-dialog");
  await check(
    fullText().textContent === QUOTE &&
      clean(field("厂商与模型", dialog()).textContent) ===
        `DeepSeek · ${MODEL}` &&
      visible("本月剩余 $20 · 上限 $20 · 估算已用 $0", dialog()) &&
      visible(
        "不发送原件文件和图片，也不使用表单里已填的字段。请确认其中没有客户或订单资料。",
        dialog(),
      ) &&
      canStart() &&
      focused(button("取消", dialog())),
    "c16-dialog-shows-the-vendor-the-model-and-the-full-text",
  );
  await views("quote-dialog");
  await closeDialog("c16-look");
  await wait(() => focused(recognizer()), "c16-focus-returns-to-the-button");
  await begin("c16", gated("first", submit(west, east)));

  const [entry] = await jobBodies();
  const first = firstMessage(entry);
  const all = JSON.stringify(entry.body);
  const foreign = [
    ...["FORM", "OTHER", "CUSTOMER", "COMPANY", "INQUIRY", "GOODS"].map(
      (name) => "SAMPLE-" + name,
    ),
    "B0TEST0001",
    KEY,
  ];
  await check(
    entry.request === PATHS.deepseek &&
      Object.keys(first).sort().join() === "text,today" &&
      first.text.trust === "untrusted" &&
      first.text.data === QUOTE,
    "c16-exactly-the-shown-text-is-sent",
  );
  await check(
    !foreign.some((text) => all.includes(text)) &&
      entry.body.tools.map(({ function: { name } }) => name).join() ===
        "quote_draft_submit",
    "c16-nothing-else-is-sent",
  );
}

/** 识别期间：进度、锁住的录入页、选品任务和对话。 */
async function whileRecognizing() {
  await wait(
    () =>
      shows({
        最近操作: "还没有",
        轮数: "已完成 0 轮",
        费用: "还没有已结算的费用",
      }) && !rows().阶段,
    "c20-first-progress",
  );
  await check(
    focused(stopButton()) &&
      visible(LOCKED) &&
      source().matches(":disabled") &&
      source().value === QUOTE &&
      !button("保存到待确认"),
    "c22-editor-is-locked-while-recognizing",
  );
  await views("recognizing", () =>
    running().scrollIntoView({ block: "start" }),
  );

  // 离开再回来，进度接着显示；新开的报价和费率录入页都不能用。
  const current = async () =>
    (await invoke("list_agent_jobs", { taskIds: [] })).running?.id;
  const job = await current();
  await leave("ops-board", "c20");
  await openBoard(TASK);
  await openDialog(TASK, "c22-task");
  await check(
    visible(
      "内置 Agent 正在识别报价。一次只运行一个后台任务，结束后可以开始。",
      dialog(),
    ) && !canStart(),
    "c22-a-selection-task-cannot-start",
  );
  await tight("task-blocked-by-quote");
  await closeDialog("c22-task");
  const refused = await invoke("start_agent_task", {
    taskId: ids[TASK],
    choice: { provider: "deepseek", model: MODEL },
    allowSource: false,
    notes: "",
  }).catch((error) => error);
  await check(
    refused.code === "JOB_RUNNING",
    "c22-the-platform-refuses-a-task-too",
  );

  await newChat();
  const reply = await ask("识别期间的普通提问", "c22-chat");
  await check(
    !problem() && visible("这是验收用的合成回复。", reply),
    "c22-chat-works-while-recognizing",
  );
  await click("关闭对话", "c22-chat-close", chat());

  await openLibrary("c20-back");
  await wait(running, "c20-back-to-the-library");
  await check(
    rows().轮数 === "已完成 0 轮" && job && (await current()) === job,
    "c20-progress-goes-on-after-coming-back",
  );
  await openEditor("c22-new-quote");
  await check(
    visible(LOCKED) && source().matches(":disabled"),
    "c22-no-new-quote-while-recognizing",
  );
  await press(sectionButton("FBA 配送费"));
  await click("新增费率", "c22-new-rate");
  await wait(() => visible("录入FBA 配送费"), "c22-rate-editor");
  await check(
    visible(LOCKED) && !button("保存到待确认"),
    "c22-no-new-rate-while-recognizing",
  );
  await tight("rate-editor-locked");
  await press(sectionButton("头程报价"));
}

/** 生成的草稿附着原件，确认前不参与计算。 */
async function drafted() {
  await open("first");
  const text = await quoteEnded("c16");
  await check(
    text.endsWith(
      "：已生成 2 条待确认草稿。负责人对照原件逐条确认后才参与计算。",
    ),
    "c16-says-how-many-drafts",
  );
  await pair("quote-done");
  await click("打开待确认草稿", "c16-open-drafts");
  await wait(() => rateRow(WEST) && rateRow(EAST), "c16-drafts-listed");
  await check(
    [WEST, EAST].every((name) =>
      clean(rateRow(name).textContent).includes("报价原文.txt"),
    ) && (await saved()).split("/")[1] === "1",
    "c16-both-drafts-have-the-same-original",
  );
  const job = await quoteJob();
  await check(
    job.status === "succeeded" &&
      job.rounds === 1 &&
      micros(job.costUsd) === ROUND &&
      job.records.length === 2,
    "c16-one-round-is-enough",
  );
  await views("drafts");
  await press(button("核对报价", rateRow(WEST)));
  await wait(original, "c16-original");
  await check(
    original().textContent === QUOTE &&
      visible("原件 · 报价原文.txt") &&
      visible("仅绑定的负责人可确认。") &&
      !button("确认生效"),
    "c16-draft-shows-its-original",
  );
  await mark("draft-detail", document.querySelector("main").innerText);
  await pair("draft-detail");
  await sameOriginal("c16", new TextEncoder().encode(QUOTE));
  await click("返回费率库", "c16-back");
}

const freightBy = async (channel) => {
  const { today } = await invoke("list_ops_rates");
  const options = { channel, dailySales: null };
  const args = { taskId: ids[TASK], asOf: today, options };
  const { rows } = await invoke("get_ops_shortlist", args);
  return rows.find(({ asin }) => asin === "B0TEST0001").cost;
};

/** 负责人确认一条以后，它在头程报价里，选品试算可以选这个渠道。 */
async function confirmed() {
  const before = await freightBy(CHANNEL);
  await mark("c21-before", JSON.stringify(before.offPeak));
  await check(
    before.offPeak.status === "unavailable" && !before.offPeak.values,
    "c16-unconfirmed-draft-is-not-used-for-costs",
  );
  await click("绑定负责人", "c21-bind");
  await click("确认绑定本机", "c21-bind-confirm");
  await wait(() => visible("已绑定本机负责人。"), "c21-bound");
  await press(button("核对报价", await wait(() => rateRow(WEST), "c21-row")));
  await wait(original, "c21-original");
  await press(field("已对照原件核对金额、计费条件和生效期"));
  await click("确认生效", "c21-confirm");
  await wait(
    () => visible("已确认，按生效期参与计算。") && rateRow(WEST),
    "c21-confirmed",
  );
  await check(
    clean(rateRow(WEST).textContent).includes("生效中") &&
      !rateRow(EAST) &&
      (await pendingCount()) === 1,
    "c21-only-the-confirmed-one-is-a-freight-quote",
  );
  await pair("confirmed");

  const { offPeak, peak } = await freightBy(CHANNEL);
  await mark("c21-after", JSON.stringify({ offPeak, peak }));
  // 一箱 10 件，按最低计费 21 kg：21 × 45 ÷ 10 = 94.5 元。
  const { amount, equivalent } = offPeak.values?.freight ?? {};
  await check(
    offPeak.status === "ready" &&
      [amount, equivalent?.amount].some((value) => Number(value) === 94.5),
    "c21-costs-can-use-it",
  );
  await nav("ops-shortlist");
  await selectOption(
    await wait(() => field("选品任务"), "c21-task"),
    `${TASK}（2 个候选）`,
  );
  await selectOption(
    await wait(() => field("头程渠道"), "c21-channel"),
    CHANNEL,
  );
  const landed = Number(Number(offPeak.values.landed.amount).toFixed(4));
  const cell = await wait(
    () =>
      find("button").find(
        (el) =>
          nameOf(el).startsWith(`${PRODUCT} 淡季 到岸成本 `) &&
          nameOf(el).includes(`${landed} USD`),
      ),
    "c21-shortlist-shows-the-cost",
  );
  await pair("shortlist-with-the-quote", () =>
    cell.scrollIntoView({ block: "center", inline: "center" }),
  );
}

async function usageHasQuotes() {
  await usageMatches("c21");
  const quotes = (await everyRequest()).filter(
    ({ purpose }) => purpose === "quote",
  );
  const shown = await recentCalls("c21");
  await check(
    quotes.length === 1 &&
      quotes[0].costUsd === "0.0048" &&
      shown.some((row) => row.includes("· 报价识别")),
    "c21-usage-includes-recognizing",
  );
}

// —— 第 2 阶段：选择原件，原文里没有的数字 ——

/** 代替系统的选文件窗口，把合成文件交给输入框。 */
let file;
async function choose(name, type, content) {
  file = new File([content], name, { type });
  const files = new DataTransfer();
  files.items.add(file);
  const input = await wait(
    () => document.getElementById("rate-file"),
    "choose-file",
  );
  input.files = files.files;
  input.dispatchEvent(new Event("change", { bubbles: true }));
  await wait(
    () => visible("原件预览") && !visible("正在本机读取并识别原件…"),
    "file-read",
  );
  const heading = find("h3").find((el) => visible("原件预览", el));
  return clean(heading.textContent).split(" · ")[0];
}

/** 一页有文字的 PDF，只用标准字体。 */
function pdf(lines) {
  const content = [
    "BT /F1 14 Tf 20 TL 40 780 Td",
    ...lines.map((line) => `(${line}) Tj T*`),
    "ET",
  ].join("\n");
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R " +
      "/Resources << /Font << /F1 5 0 R >> >> >>",
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
  ];
  let text = "%PDF-1.4\n";
  const table = objects.map((object, index) => {
    const at = String(text.length).padStart(10, "0");
    text += `${index + 1} 0 obj\n${object}\nendobj\n`;
    return at + " 00000 n \n";
  });
  const start = text.length;
  return (
    `${text}xref\n0 6\n0000000000 65535 f \n${table.join("")}` +
    `trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`
  );
}

async function png(lines) {
  const canvas = document.createElement("canvas");
  [canvas.width, canvas.height] = [1200, 110 * lines.length + 40];
  const context = canvas.getContext("2d");
  context.fillStyle = "white";
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.fillStyle = "black";
  context.font = "bold 56px sans-serif";
  lines.forEach((line, index) => context.fillText(line, 40, 100 + 110 * index));
  return new Promise((done) => canvas.toBlob(done, "image/png"));
}

/** 用这份原件识别出一条草稿：发出的是界面上那份提取的文字，草稿附着原件。 */
async function fromFile(tag, name, item) {
  const text = original().textContent;
  await mark(tag + "-text", text);
  await check(
    hint() === "会把上面的原件文字发给你选的模型厂商。" && !source(),
    tag + "-can-be-recognized",
  );
  await click("用模型识别", tag + "-look");
  await wait(loaded, tag + "-look-dialog");
  await check(fullText().textContent === text, tag + "-dialog-has-the-text");
  await tight(tag + "-dialog");
  await closeDialog(tag + "-look");
  const before = await posts();
  await begin(tag, submit(item));
  const done = await quoteEnded(tag);
  const { body, request } = (await jobBodies()).at(-1);
  const all = JSON.stringify(body);
  await check(
    (await posts()) === before + 1 &&
      firstMessage({ body, request }).text.data === text &&
      !all.includes(name) &&
      !/base64|image|%PDF/.test(all.replace(JSON.stringify(text), "")),
    tag + "-only-the-text-is-sent",
  );
  await click("打开待确认草稿", tag + "-drafts");
  const title = `${item.channel} · ${item.destination} · ${item.forwarder}`;
  const row = await wait(() => rateRow(title), tag + "-row");
  await check(
    done.includes("已生成 1 条待确认草稿。") &&
      clean(row.textContent).includes(name),
    tag + "-one-draft",
  );
  await press(button("核对报价", row));
  await wait(original, tag + "-saved-original");
  await check(
    visible("原件 · " + name) && original().textContent === text,
    tag + "-draft-has-the-chosen-file",
  );
  await tight(tag + "-detail");
  await sameOriginal(tag, new Uint8Array(await file.arrayBuffer()));
  await tight(tag + "-record", () =>
    find("details")[0].scrollIntoView({ block: "center" }),
  );
  await click("返回费率库", tag + "-back");
}

async function textFile() {
  await openEditor("c17-txt");
  const used = await choose(
    "sample-quote.txt",
    "text/plain",
    "示例货代 2099年1月15日前有效\n美中空派：21KG起，50元/KG。体积重除6000，时效13天\n",
  );
  await check(used === "文字", "c17-txt-is-read-as-text");
  await fromFile(
    "c17-txt",
    "sample-quote.txt",
    draft("美中", { 21: "50" }, 13),
  );
}

async function pdfFile() {
  await openEditor("c17-pdf");
  const used = await choose(
    "sample-quote.pdf",
    "application/pdf",
    pdf([
      "SAMPLE Forwarder quote valid until 2099-01-15",
      "Channel Air to US South from 21 KG 51 CNY/KG",
      "Divisor 6000 transit 14 days",
    ]),
  );
  await check(used === "PDF 文字提取", "c17-pdf-text-is-extracted");
  await fromFile(
    "c17-pdf",
    "sample-quote.pdf",
    draft("US South", { 21: "51" }, 14, "SAMPLE Forwarder", "Air"),
  );
}

/**
 * 图片由系统自带的识别提取文字。系统没有可用的识别时不能用模型识别，写明原因。
 * 图片里没有写货代和目的地，按规则填「未注明」。
 */
async function imageFile() {
  await openEditor("c17-png");
  const used = await choose(
    "sample-quote.png",
    "image/png",
    await png([
      "Air freight from 21 KG",
      "Price 52 CNY per KG",
      "Divisor 6000 transit 16 days",
      "Valid until 2099-01-15",
    ]),
  );
  await mark("c17-png-tool", used);
  if (used !== "图片本机识别") {
    await check(
      used === "对照原件手录" &&
        recognizer().disabled &&
        hint() === "没有从原件提取出文字，不能用模型识别。请对照原件填写。",
      "c17-png-without-ocr-says-why",
    );
    await tight("c17-png-without-ocr");
    await click("移除原件", "c17-png-remove");
    await leaveClean("c17-png");
    return;
  }
  await fromFile(
    "c17-png",
    "sample-quote.png",
    draft("未注明", { 21: "52" }, 16, "未注明", "Air freight"),
  );
}

/** 没有填过内容的录入页可以直接离开。 */
async function leaveClean(tag) {
  await click("返回费率库", tag + "-leave");
  if (dialog()) await click("放弃并离开", tag + "-discard", dialog());
  await wait(() => button("录入报价"), tag + "-list");
}

async function excelFile() {
  await openEditor("c17-xlsx");
  const bytes = atob(await mark("seed-s70cq-workbook"));
  const used = await choose(
    "sample-quote.xlsx",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    Uint8Array.from(bytes, (c) => c.charCodeAt(0)),
  );
  await check(
    used === "Excel 列映射" &&
      recognizer().disabled &&
      hint() === "表格请按列生成草稿，没有可发送给模型的文字。",
    "c17-xlsx-cannot-be-recognized-and-says-why",
  );
  await pair("c17-xlsx", () =>
    recognizer().scrollIntoView({ block: "center" }),
  );
  await click("移除原件", "c17-xlsx-remove");
  await leaveClean("c17-xlsx");
}

/** 写不进数据库：写明原因，没有只写一半，原文还在，接着就能再识别一次。 */
async function saveFails() {
  const [count, before] = [await saved(), await posts()];
  await mark("failsave-ops_rate_entries");
  await paste(QUOTE, "save-fails", submit(west));
  const text = await quoteEnded("save-fails");
  await mark("savesok-ops_rate_entries");
  await check(
    text.endsWith(
      "：失败：同一个平台工具连续三轮因同一原因失败。" + NOT_SAVED,
    ) &&
      (await posts()) === before + 3 &&
      (await saved()) === count &&
      source().value === QUOTE &&
      !source().matches(":disabled"),
    "failed-save-writes-nothing-and-keeps-the-text",
  );
  await tight("save-failed");
}

/** 原文里没有的单价：第一次改正后写入，两次都没有改正就一条都不写。 */
async function inventedNumbers() {
  let count = await saved();
  let before = await posts();
  await paste(QUOTE, "c18-fixed", submit(invented), submit(west));
  let text = await quoteEnded("c18-fixed");
  const refused = toolResults((await jobBodies()).at(-1));
  await mark("c18-refused", JSON.stringify(refused));
  await check(
    text.includes("已生成 1 条待确认草稿。") &&
      (await posts()) === before + 2 &&
      JSON.stringify(refused).includes("value_not_in_text") &&
      (await saved()) !== count,
    "c18-corrected-number-is-saved",
  );
  await click("打开待确认草稿", "c18-fixed-drafts");
  await wait(() => rateRow(WEST), "c18-fixed-row");
  await check(
    clean(rateRow(WEST).textContent).includes("45 CNY/kg · 2 档"),
    "c18-saved-price-is-the-one-in-the-text",
  );

  count = await saved();
  before = await posts();
  await paste(QUOTE, "c18-twice", submit(invented), submit(invented));
  text = await quoteEnded("c18-twice");
  await check(
    text.includes("：失败：模型两次给出原文没有的数字或日期。" + NOT_SAVED) &&
      (await posts()) === before + 2 &&
      (await saved()) === count &&
      source().value === QUOTE &&
      !source().matches(":disabled"),
    "c18-nothing-is-saved-and-the-text-stays",
  );
  await pair("c18-not-in-the-text");
  await leave("overview", "c18");
}

/** 额度在识别途中用完就停下，不写草稿；剩下的不够时不能再开始，写明金额。 */
async function overBudget() {
  const { used } = await invoke("model_usage");
  await openUsage("cap-low");
  await saveCap(usd(micros(used) + 200000), "cap-low");
  const [count, before] = [await saved(), await posts()];
  // 这一轮花掉 $0.1908，剩 $0.0092，不够再改正一次。
  const costly = { ...submit(invented), end: "ok-95000-100" };
  await paste(QUOTE, "quote-cap", costly, submit(west));
  const text = await quoteEnded("quote-cap");
  await check(
    text.endsWith("：失败：每月费用上限不够下一次请求。" + NOT_SAVED) &&
      source().value === QUOTE &&
      Boolean(button("用模型识别")),
    "quote-stops-when-the-cap-is-used-up",
  );
  await click("用模型识别", "quote-cap-again");
  await wait(loaded, "quote-cap-dialog");
  await check(
    visible("本月剩余 $0.0092 · ", dialog()) && canStart(),
    "quote-dialog-shows-what-is-left",
  );
  await click("开始", "quote-cap-start", dialog());
  await wait(
    () =>
      /没有开始：这次请求最多可能花费 \$0\.\d+，每月上限只剩 \$0\.0092。请在设置页核对用量或调高上限。/.test(
        clean(dialog().innerText),
      ),
    "quote-cap-refused",
  );
  await check(
    Boolean(button("去设置", dialog())) &&
      (await posts()) === before + 1 &&
      (await saved()) === count,
    "quote-cannot-start-without-enough-budget",
  );
  await tight("quote-cap-refused");
  await closeDialog("quote-cap");
  await leave("settings", "quote-cap");
  await openUsage("cap-back");
  await saveCap("20", "cap-back");
}

/**
 * 厂商在第二轮返回 401 或 500：停下并写明，不重试，不写草稿，原文还在。
 * 500 那次的第一轮没有用量，识别期间费用写「未知」和原因。
 */
async function providerFails() {
  const count = await saved();
  for (const [end, first, status, cost] of [
    ["401", submit(invented), "released", "0.0048"],
    ["500", { ...submit(invented), end: "nousage" }, "unknown", null],
  ]) {
    const tag = "quote-" + end;
    const before = await posts();
    await paste(QUOTE, tag, first, gated(tag, { end }));
    await received(before + 2, tag + "-second-request");
    if (!cost) {
      await wait(
        () =>
          shows({
            轮数: "已完成 1 轮",
            费用: "未知（有请求没有单价或用量待核实）",
          }),
        "quote-progress-says-the-cost-is-unknown",
      );
      await views("quote-cost-unknown", () =>
        running().scrollIntoView({ block: "start" }),
      );
    }
    await open(tag);
    const text = await quoteEnded(tag);
    const job = await quoteJob();
    const [last] = await everyRequest();
    await mark(tag + "-records", JSON.stringify({ job, last }));
    await check(
      text.endsWith("：失败：模型厂商返回错误。" + NOT_SAVED) &&
        job.status === "failed" &&
        job.errorCode === "PROVIDER_ERROR" &&
        job.rounds === 1 &&
        job.costUsd === cost &&
        last.status === status &&
        (await posts()) === before + 2 &&
        (await saved()) === count &&
        source().value === QUOTE &&
        !source().matches(":disabled"),
      tag + "-ends-and-says-why",
    );
    await tight(tag);
  }
}

// —— 第 3 阶段：识别途中停止和变化，与选品任务互斥 ——

/** 识别途中改变一项：停下，不写草稿，放行后也不再写。 */
async function changedMidway(tag, change, reason, notices) {
  const [count, before] = [await saved(), await posts()];
  await paste(QUOTE, tag, gated(tag, submit(west, east)));
  await change();
  // 停用要到模型调用工具时才知道，其余马上停。
  if (notices) await open(tag);
  await wait(
    async () => (await quoteJob()).status !== "running",
    tag + "-stops",
  );
  await openLibrary(tag + "-back");
  const text = await quoteEnded(tag);
  await open(tag);
  await pause(1500);
  await check(
    text.endsWith(`：${reason}。${NOT_SAVED}`) &&
      (await saved()) === count &&
      (await posts()) === before + 1,
    tag + "-writes-no-draft",
  );
}

async function interruptions() {
  await changedMidway(
    "c19-stop",
    async () => {
      await focusMoves(stopButton, "c19-focus-moves-to-stop");
      await key("Enter");
      await wait(
        () => !running() && focused(find('p[tabindex="-1"]')[0]),
        "c19-focus-moves-to-the-result",
      );
      await check(
        source().value === QUOTE && Boolean(button("用模型识别")),
        "c19-stopping-keeps-the-text",
      );
      await tight("c19-stopped");
      await leave("overview", "c19-stop");
    },
    "已停止",
  );
  const changed = "已停止：设置、密钥或数据库有变化";
  await changedMidway(
    "c19-settings",
    async () => {
      await leave("settings", "c19-settings");
      await press(document.getElementById("ai-tab-anthropic"));
      await click("保存并改用 " + LABELS.anthropic, "c19-switch");
      await wait(
        () => visible(`正在使用 ${LABELS.anthropic} · ${MODEL}`),
        "c19-switched",
      );
    },
    changed,
  );
  await nav("settings");
  await press(document.getElementById("ai-tab-deepseek"));
  await click("保存并改用 DeepSeek", "c19-switch-back");
  await wait(
    () => visible(`正在使用 DeepSeek · ${MODEL}`),
    "c19-switched-back",
  );
  await changedMidway(
    "c19-key",
    async () => {
      await leave("settings", "c19-key");
      await press(document.getElementById("ai-tab-deepseek"));
      fill(document.getElementById("ai-key"), KEY + "-2");
      await click("保存 API Key", "c19-key-save");
      await wait(
        () => visible("API Key 已保存到系统钥匙串。"),
        "c19-key-saved",
      );
    },
    changed,
  );
  await changedMidway(
    "c19-agent",
    async () => {
      await leave("ops-agents", "c19-agent");
      await switchAgent("停用", "已停用", "c19-agent-off");
    },
    "已停止：内置 Agent 已停用",
    true,
  );
  await switchAgent("启用", "已启用", "c19-agent-on");

  await mark("seed-s70b-export");
  await changedMidway(
    "c19-import",
    async () => {
      await leave("settings", "c19-import");
      // 真正的选文件窗口和确认框，见 qa/dialogs.rs。
      await click("选择文件…", "c19-import-open");
      await mark("system-choose");
      await mark("system-load");
      await wait(() => visible("已加载所选数据库。"), "c19-imported", 60000);
    },
    changed,
  );
  await tight("c19-after-import");
}

/** 选品任务运行时不能开始识别，写明是哪一种在运行；录入页其他功能照常。 */
async function blockedByTask() {
  await jobScript(gated("task", say(tool("rules_get"))), say());
  const before = await posts();
  await openBoard(TASK);
  await start(TASK, "c22-running-task");
  await received(before + 1, "c22-task-request");
  await openEditor("c22-quote");
  fill(source(), QUOTE);
  await check(
    !visible(LOCKED) && Boolean(button("保存到待确认")),
    "c22-editor-is-usable-during-a-task",
  );
  await click("用模型识别", "c22-quote-ask");
  await wait(loaded, "c22-quote-dialog");
  await check(
    visible(
      "内置 Agent 正在处理选品任务。一次只运行一个后台任务，结束后可以开始。",
      dialog(),
    ) && !canStart(),
    "c22-recognizing-cannot-start-during-a-task",
  );
  await tight("quote-blocked-by-task");
  await closeDialog("c22-quote");
  const refused = await invoke("start_agent_quote", {
    original: { kind: "text", text: QUOTE },
    choice: { provider: "deepseek", model: MODEL },
  }).catch((error) => error);
  await check(
    refused.code === "JOB_RUNNING" && (await posts()) === before + 1,
    "c22-the-platform-refuses-a-quote-too",
  );
  await leave("ops-board", "c22-quote");
  await press(await wait(stopButton, "c22-stop-task"));
  await ended(TASK, "c22-task-stopped");
  await open("task");
}

async function quitMidway() {
  await mark("quit-saved", await saved());
  await mark("keep-quit");
  await paste(QUOTE, "c20-quit", { end: "silent" });
  await check(
    (await quoteJob()).status === "running",
    "c20-quits-while-recognizing",
  );
}

// —— 第 4 阶段：退出后中断 ——

async function interruptedQuote() {
  await openLibrary("c20-restarted");
  await wait(quoteResult, "c20-result");
  await mark("c20-result-text", quoteResult());
  await check(
    / 开始：应用退出，运行中断。重新识别前，先看「待确认」里有没有新草稿。$/.test(
      quoteResult(),
    ) && !running(),
    "c20-page-says-interrupted",
  );
  const { lost, added } = JSON.parse(await mark("compare-quit"));
  await mark("c20-compared", JSON.stringify({ lost, added }));
  await check(
    !lost.length && !added.length,
    "c20-interrupted-run-wrote-nothing",
  );
  await views("interrupted-quote");
  await openEditor("c20-again");
  await check(
    !visible(LOCKED) && !source().matches(":disabled"),
    "c20-editor-is-usable-again",
  );
  fill(source(), QUOTE);
  await begin("c20-again", submit(west));
  await check(
    (await quoteEnded("c20-again")).includes("已生成 1 条待确认草稿。"),
    "c20-can-be-recognized-again",
  );
}

run(async () => {
  await large();
  await readIds();
  if (PHASE === 1)
    await each(
      isolation,
      nothingSetUp,
      setUp,
      pasted,
      whileRecognizing,
      drafted,
      confirmed,
      usageHasQuotes,
    );
  else if (PHASE === 2)
    await each(
      textFile,
      pdfFile,
      imageFile,
      excelFile,
      saveFails,
      inventedNumbers,
      overBudget,
      providerFails,
    );
  else if (PHASE === 3) await each(interruptions, blockedByTask, quitMidway);
  else
    await each(
      interruptedQuote,
      () => nothingLeftBehind("end"),
      () => usageMatches("end"),
    );
});
