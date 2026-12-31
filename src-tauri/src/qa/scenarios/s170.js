// phases: 5
// 商品档案（#170）。第一阶段从空库开始建档、关联、更正、停用和查询。
// 第二阶段核对重启后的内容，再逐个触发异常。
// 第三阶段核对历史、ASIN、不可见字符、候选依据、厂家款号和换款式的规则。
// 第四阶段只用键盘操作一遍，再完整备份与恢复，最后翻页。
// 第五阶段核对厂家规格的依据、更早历史作废、查找款式和几种拒绝，以及运营总览和功能导览的说明。

const STYLE = "SAMPLE-A";
const RED = "SAMPLE-A-RED";
const BLUE = "SAMPLE-A-BLUE";
const STORE = "示例一店";
const SECOND = "示例二店";
const FACTORY = "示例厂甲";
const SKU = "SAMPLE-SKU-1";
const OTHER = "SAMPLE-SKU-2";
const ASIN = "B0TEST0001";
const SOURCE = "合成样例";
const BROKEN = "商品档案读取或写入失败，请重试。";
const TODAY = day(0);
const YESTERDAY = day(-1);
const START = day(-5);

/** 本机日历上与今天相差 offset 天的日期。 */
function day(offset) {
  const date = new Date();
  date.setDate(date.getDate() + offset);
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((part) => String(part).padStart(2, "0"))
    .join("-");
}

const archive = () => region("商品档案");
const variant = (code) => region("子款 " + code);
const section = (name, tag) => click(name, tag, region("商品档案分区"));
const count = async (table) => Number(await mark("count-" + table));
/** 与副本相比有变化的表。 */
async function changed(name, wanted = () => true) {
  const { lost, added } = JSON.parse(await mark("compare-" + name));
  return [...new Set([...lost, ...added])].filter(wanted);
}
/** 平台保存的款式详情，用来核对页面和数据库是否一致。 */
async function saved(code = STYLE) {
  const query = { page: 1, filter: code };
  const { items } = await invoke("list_ops_products", { query });
  const styleId = items.find((item) => item.code === code).id;
  return invoke("get_ops_product", { styleId });
}

/** 超出视口，或内容比自己的框还宽的元素。单行输入框里的长文字本来就能左右滚动，只看框。 */
const overflowing = () =>
  find("*", dialog() ?? document.querySelector("main")).filter((el) => {
    const { left, right } = el.getBoundingClientRect();
    return (
      !el.closest(".sr-only") &&
      (left < -1 ||
        right > innerWidth + 1 ||
        (el.tagName !== "INPUT" &&
          el.clientWidth > 0 &&
          el.scrollWidth > el.clientWidth + 1))
    );
  });
/** 文字高出自己边框的按钮和选择框，会压到上下的内容。 */
const spilling = () =>
  find("button", dialog() ?? document.querySelector("main")).filter((el) => {
    const box = el.getBoundingClientRect();
    return [...el.children].some((child) => {
      const { top, bottom } = child.getBoundingClientRect();
      return top < box.top - 1 || bottom > box.bottom + 1;
    });
  });
/**
 * 四种窗口和主题各一张，并核对没有横向溢出，按钮里的文字也没有高出边框。target 是要滚到的位置。
 * known 为真时放过选择框高出边框，只记进 notes.txt，断言名字里写明；这是已经上报的缺陷。
 */
async function views(name, target, known = false) {
  const [wide, tall, reported] = [new Set(), new Set(), new Set()];
  await shots(name, async () => {
    window.scrollTo(0, 0);
    target?.().scrollIntoView({ block: "start" });
    for (const el of overflowing())
      wide.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
    for (const el of spilling())
      (known && el.dataset.slot === "select-trigger" ? reported : tall).add(
        `${innerWidth} ${el.offsetHeight} ${clean(el.innerText)}`,
      );
  });
  for (const [kind, found] of Object.entries({
    overflow: wide,
    tall,
    reported,
  }))
    if (found.size) await mark(`${kind}-${name}`, [...found].join("\n"));
  await check(
    !wide.size && !tall.size,
    `fits-${name}${known ? "-except-select-height" : ""}`,
  );
}

/** 按标签填写一个表单，下拉框按文字选，其余直接填。 */
async function enter(title, values) {
  const form = await wait(() => region(title), "form-open");
  for (const [label, value] of Object.entries(values)) {
    const control = await wait(() => field(label, form), "form-field");
    if (control.tagName === "BUTTON") await selectOption(control, value);
    else fill(control, value);
  }
  return form;
}
/** 提示就在这个字段下面，字段标为出错并得到焦点。 */
const blames = (control, message) =>
  control.getAttribute("aria-invalid") === "true" &&
  focused(control) &&
  control
    .getAttribute("aria-describedby")
    .split(" ")
    .some((id) => document.getElementById(id)?.innerText.includes(message));

const inView = (el) => {
  const { top, bottom } = el.getBoundingClientRect();
  return top >= 0 && bottom <= innerHeight;
};
/**
 * 平台每次拒绝，焦点都要在一秒内移到出错的位置，并且看得见。只看一次会漏掉时有时无的
 * 情况，所以同一份表单连续提交多次，点按钮和在 input 里按回车各一半，一次没有移到就算失败。
 */
async function errorFocus(name, form, submit, input) {
  const rounds = 12;
  const wrong = () => find('[aria-invalid="true"], [role="alert"]', form)[0];
  // 每次拒绝都会换上新的说明元素，用它确认这一次真的提交过。
  const notice = () => {
    const id = wrong()?.getAttribute("aria-describedby")?.split(" ")[0];
    return id ? document.getElementById(id) : wrong();
  };
  const right = () => focused(wrong()) && inView(wrong());
  let moved = 0;
  for (let round = 0; round < rounds; round++) {
    const last = notice();
    if (round % 2) {
      field(input, form).focus();
      await key("Enter");
    } else await click(submit, name + "-submit", form);
    await wait(() => notice() && notice() !== last, name + "-rejected");
    for (let tries = 0; tries < 10 && !right(); tries++) await pause(100);
    if (right()) moved++;
  }
  await mark(`focus-${name}-${moved}-of-${rounds}`);
  await check(moved === rounds, "error-focused-" + name);
  // 出错字段的样式会盖住焦点环，有没有焦点看起来一样。这个缺陷已经上报，只记录。
  const el = wrong();
  const look = lookOf(el);
  el.blur();
  const plain = lookOf(el);
  el.focus();
  await mark(
    `error-focus-${name}-${plain === look ? "looks-the-same" : "is-marked"}`,
    `${el.tagName} 有焦点 ${look}\n${el.tagName} 没有焦点 ${plain}`,
  );
}
/** 读取期间按钮不能丢掉焦点，否则键盘用户要从页面开头重新找过来。 */
async function staysFocused(name, tag, scope) {
  const target = () =>
    find("button", scope()).find((el) => clean(el.textContent) === name);
  target().focus();
  await held(async () => {
    await key("Enter");
    await wait(() => !button(name, scope()), tag + "-reading", 2000);
    await pause(300);
  });
  await wait(() => button(name, scope()), tag + "-read");
  await check(focused(target()), tag);
}

const dayButton = (date) =>
  dialog()?.querySelector(`button[data-date="${date}"]`);
/** 在打开的日历里点选一天，需要时翻到前面或后面的月份。 */
async function markDay(date) {
  const month = () => dialog()?.querySelector("button[data-date]");
  await wait(month, "calendar-month");
  while (!dayButton(date)) {
    const later = month().dataset.date < date;
    await click(later ? "下一月" : "上一月", "calendar-turn", dialog());
  }
  await press(dayButton(date));
  await wait(() => visible("已选：" + date, dialog()), "calendar-marked");
}
async function pickDay(label, date) {
  await click("选择" + label, "calendar-open");
  await markDay(date);
  await click("应用", "calendar-apply", dialog());
  await wait(() => field(label).value === date, "calendar-filled");
}

/** 展开编码历史，读出页面上列的每一条。 */
async function history(code) {
  const toggle = await wait(
    () =>
      find("button", variant(code)).find((el) =>
        clean(el.textContent).startsWith("编码历史"),
      ),
    "history-toggle",
  );
  if (toggle.getAttribute("aria-expanded") !== "true") await press(toggle);
  const list = await wait(() => find("ol", variant(code))[0], "history-open");
  return [...list.children].map((item) => ({
    text: clean(item.innerText),
    id: /映射编号 ([0-9a-f-]{36})/.exec(item.textContent)[1],
  }));
}

async function openStyle(code = STYLE) {
  await section("商品", "list-open");
  await click(code, "style-link");
  await wait(() => region("款式 " + code), "style-shown");
}

async function addOwner(kind, name) {
  const form = await enter("添加" + kind, { [kind + "名称"]: name });
  await click("添加" + kind, "owner-save", form);
  await wait(
    () => visible(`已添加${kind}。`) && button("改名 " + name),
    "owner-saved",
  );
}

/** 从子款打开关联表单并填好，不保存。 */
async function bindForm(code, kind, values) {
  await click(`为 ${code} 关联${kind}`, "bind-open");
  return enter("关联" + kind, { ...values, 来源: SOURCE });
}
async function bind(code, kind, values, from) {
  const form = await bindForm(code, kind, values);
  if (from) await pickDay("生效日期", from);
  await click("保存关联", "bind-save", form);
  await wait(() => visible("已保存关联。") && variant(code), "bind-saved");
}

/** 在编码查询里查一次，返回结果区的文字。 */
async function ask(values) {
  const form = await enter("编码查询", values);
  await click("查询", "ask", form);
  await wait(() => visible("查询结果"), "answered");
  return clean(form.innerText);
}
const unsavedDialog = () =>
  wait(() => dialog()?.innerText.includes("有未保存的内容"), "unsaved-dialog");
async function leave(choice, tag) {
  await unsavedDialog();
  await click(choice, tag, dialog());
  await wait(() => !dialog(), tag + "-closed");
}

async function emptyArchive() {
  await held(async () => {
    await nav("ops-products");
    await wait(() => visible("正在读取商品档案…"), "loading", 3000);
    await snap("loading");
  });
  await wait(() => visible("还没有款式"), "empty");
  await check((await count("ops_styles")) === 0, "empty-archive");
  await views("empty");
}

async function owners() {
  await section("店铺与厂家", "owners-open");
  await addOwner("店铺", STORE);
  await addOwner("店铺", SECOND);
  await addOwner("厂家", FACTORY);
  await check(
    visible("店铺（2）") && visible("厂家（1）"),
    "two-stores-and-a-factory",
  );
  const form = await enter("添加店铺", { 店铺名称: STORE });
  await click("添加店铺", "store-again", form);
  const name = field("店铺名称", form);
  await wait(() => blames(name, "店铺名称已存在。"), "store-duplicate");
  await check(
    name.value === STORE && (await count("ops_stores")) === 2,
    "duplicate-store-name-blamed",
  );
  await errorFocus("store", form, "添加店铺", "店铺名称");
  await views("owners");
  await section("商品", "owners-leave");
  await leave("放弃并离开", "owners-discard");
}

async function styleAndVariants() {
  await click("新建款式", "style-open");
  const form = await enter("新建款式", {
    款式编号: STYLE,
    款式名称: "示例款式",
    "备注（选填）": "合成数据",
  });
  await click("保存款式", "style-save", form);
  await wait(() => visible("已新建款式。") && visible("还没有子款"), "style");
  for (const [code, color] of [
    [RED, "红"],
    [BLUE, "蓝"],
  ]) {
    const variantForm = await newVariant(code, color);
    await click("保存子款", "variant-save", variantForm);
    await wait(() => visible("已新建子款。") && variant(code), "variant");
  }
  await check(
    visible("子款（2）") &&
      visible("颜色：红", variant(RED)) &&
      visible("颜色：蓝", variant(BLUE)),
    "style-with-red-and-blue",
  );
}
async function newVariant(code, color) {
  await click("新建子款", "variant-open");
  const form = await enter("新建子款", { 子款编号: code });
  await click("添加规格", "spec-add", form);
  return enter("新建子款", { 名称: "颜色", 内容: color });
}

/** 筛选出示例款式。先换成没有匹配的条件，避免把上一次的结果当成这一次的。 */
async function search(text, tag) {
  const filter = field("筛选款式");
  fill(filter, "SAMPLE-NOTHING");
  await wait(() => visible("没有匹配的款式。"), tag + "-cleared");
  fill(filter, text);
  await wait(() => visible("共 1 款") && button(STYLE), tag, 5000);
}

/** 列表的数量只算当前有效的编码；筛选能按编码找到款式，没有匹配时可以清除。 */
async function list() {
  await section("商品", "list-open");
  const link = await wait(() => button(STYLE), "list-ready");
  const cells = [...link.closest("tr").querySelectorAll("td")];
  await check(
    cells
      .slice(0, 3)
      .map((cell) => cell.textContent)
      .join() === "2,4,1",
    "list-counts-current-codes",
  );
  const filter = field("筛选款式");
  await search(ASIN, "filter-by-asin");
  await check(filter.value === ASIN, "filter-finds-style-by-asin");
  const { variants } = await saved();
  const ended = variants
    .flatMap(({ codes }) => codes)
    .find((row) => row.effectiveTo);
  await search(ended.id, "filter-by-mapping-id");
  await check(
    filter.placeholder.includes("映射编号"),
    "filter-finds-style-by-mapping-id",
  );
  fill(filter, "SAMPLE-NOTHING");
  await wait(() => visible("没有匹配的款式。"), "filter-empty");
  await snap("filter-empty");
  await click("清除筛选", "filter-clear");
  await wait(() => button(STYLE) && focused(filter), "filter-cleared");
}

async function duplicates() {
  await openStyle();
  const form = await newVariant(RED.toLowerCase(), "黄");
  await click("保存子款", "variant-again", form);
  const code = field("子款编号", form);
  await wait(
    () => blames(code, "子款编号已被使用，请换一个。"),
    "variant-duplicate",
  );
  await check(
    code.value === RED.toLowerCase() && field("内容", form).value === "黄",
    "duplicate-variant-code-blamed",
  );
  await snap("duplicate-variant-code");

  fill(code, "SAMPLE-A-NEW");
  fill(field("内容", form), "红");
  await click("保存子款", "spec-again", form);
  const alert = await wait(() => find('[role="alert"]', form)[0], "spec-error");
  await wait(() => focused(alert), "spec-error-focused", 1000);
  const rows = alert.previousElementSibling;
  await check(
    clean(alert.textContent) === "该款式已有相同规格的子款。" &&
      rows.querySelector("legend").textContent === "规格" &&
      field("内容", rows).value === "红",
    "duplicate-spec-blamed",
  );
  await snap("duplicate-spec", false);
  await errorFocus("spec", form, "保存子款", "子款编号");
  await click("返回款式", "variant-back", form);
  await leave("放弃并离开", "variant-discard");

  // 规格多时出错的编号在窗口上方，焦点移过去才看得见。
  await size(true);
  const tall = await newVariant(RED.toLowerCase(), "黄");
  const last = (title) =>
    find("label", tall)
      .filter((label) => clean(label.textContent) === title)
      .at(-1).control;
  for (const name of ["尺寸", "材质", "数量"]) {
    await click("添加规格", "spec-more", tall);
    fill(last("名称"), name);
    fill(last("内容"), "示例");
  }
  await errorFocus("tall-form", tall, "保存子款", "内容");
  await click("返回款式", "tall-back", tall);
  await leave("放弃并离开", "tall-discard");
  await size(false);

  await section("商品", "list-open");
  await click("新建款式", "style-again");
  const styleForm = await enter("新建款式", {
    款式编号: STYLE.toLowerCase(),
    款式名称: "另一个示例",
  });
  await click("保存款式", "style-save-again", styleForm);
  const styleCode = field("款式编号", styleForm);
  await wait(
    () => blames(styleCode, "款式编号已被使用，请换一个。"),
    "style-duplicate",
  );
  await check(
    field("款式名称", styleForm).value === "另一个示例" &&
      (await count("ops_styles")) === 1 &&
      (await count("ops_variants")) === 2,
    "duplicate-style-code-blamed",
  );
  await snap("duplicate-style-code");
  await click("返回商品列表", "style-back", styleForm);
  await leave("放弃并离开", "style-discard");
}

/** 店铺和厂家各有一张表单：保存一张并刷新名单时，另一张没保存的输入要留着。 */
async function ownerDrafts() {
  const typed = "示例厂乙";
  const kept = () => field("厂家名称")?.value === typed;
  await section("店铺与厂家", "owners-again");
  await enter("添加厂家", { 厂家名称: typed });
  await addOwner("店铺", "示例甲店");
  await check(
    kept() && (await count("ops_factories")) === 1,
    "other-card-keeps-input",
  );
  await wait(() => focused(archive()), "owner-notice", 2000);
  await check(visible("已添加店铺。"), "add-moves-focus-to-the-notice");
  const form = await enter("添加店铺", { 店铺名称: "示例乙店" });
  await mark("break-ops_styles");
  await click("添加店铺", "owner-not-refreshed", form);
  await wait(
    () => visible("已添加店铺。刷新失败，请重试。") && !visible(BROKEN),
    "owner-refresh-failed",
  );
  await mark("heal-ops_styles");
  await click("重试", "owner-retry");
  await wait(() => button("改名 示例乙店"), "owner-refreshed");
  await check(
    kept() && (await count("ops_stores")) === 4,
    "other-card-keeps-input-after-failed-refresh",
  );

  // 两张都没保存时选“保存后离开”，两张都要保存。
  await enter("添加厂家", { 厂家名称: typed });
  await enter("添加店铺", { 店铺名称: "示例丙店" });
  await section("商品", "owners-both");
  await leave("保存后离开", "owners-save-both");
  await wait(() => region("款式列表"), "owners-left");
  await check(
    (await count("ops_stores")) === 5 && (await count("ops_factories")) === 2,
    "save-and-leave-saves-both-cards",
  );

  // 新店铺没保存时点改名：保存后接着打开改名。
  await size(true);
  await section("店铺与厂家", "owners-rename");
  await enter("添加店铺", { 店铺名称: "示例丁店" });
  await click("改名 " + STORE, "rename-dirty");
  await leave("保存后离开", "rename-save-first");
  const renaming = () => region("修改店铺 " + STORE);
  await wait(renaming, "rename-after-saving");
  await check(
    (await count("ops_stores")) === 6,
    "rename-opens-after-saving-other-draft",
  );
  await click("取消", "rename-first-cancel", renaming());

  // 放弃时两张卡片的输入都清掉，包括离开后还留在页面上的那一张。
  await enter("添加厂家", { 厂家名称: "示例厂丙" });
  await enter("添加店铺", { 店铺名称: "示例己店" });
  await click("改名 " + STORE, "rename-over-drafts");
  await leave("放弃并离开", "drafts-discard");
  const input = await wait(
    () => renaming() && field("店铺名称", renaming()),
    "rename-after-discard",
  );
  await check(
    field("厂家名称").value === "" &&
      (await count("ops_stores")) === 6 &&
      (await count("ops_factories")) === 2,
    "discard-clears-both-cards",
  );
  // 正在改名时再点一次同一个按钮，回到输入框，不丢输入，也不询问。
  fill(input, "改到一半");
  await click("改名 " + STORE, "rename-same-again");
  await check(
    !dialog() && focused(input) && input.value === "改到一半",
    "rename-again-returns-to-the-input",
  );
  await click("取消", "rename-second-cancel", renaming());
  await leave("放弃并离开", "rename-half-discard");
  const back = () => button("改名 " + STORE);
  await wait(() => focused(back()) && inView(back()), "rename-given-up", 2000);
  await check(!renaming(), "rename-discard-returns-focus");
  await size(false);
}

/** 名单较长时改名表单在窗口下方：打开后焦点进入输入框，取消或保存后回到原按钮。 */
async function renameFocus() {
  await size(true);
  await section("店铺与厂家", "rename-open");
  const renaming = () => region("修改店铺 " + STORE);
  const trigger = await wait(() => button("改名 " + STORE), "rename-ready");
  trigger.focus();
  await key("Enter");
  const input = () => renaming() && field("店铺名称", renaming());
  await wait(() => focused(input()) && inView(input()), "rename-focus", 2000);
  await check(input().value === STORE, "rename-focuses-visible-input");
  await snap("rename", false);
  await click("取消", "rename-cancel", renaming());
  const back = () => button("改名 " + STORE);
  await wait(() => focused(back()) && inView(back()), "rename-return", 2000);
  await check(!renaming(), "rename-cancel-returns-focus");
  await click("改名 示例甲店", "rename-again");
  const form2 = await enter("修改店铺 示例甲店", { 店铺名称: "示例甲店新名" });
  await click("保存名称", "rename-save", form2);
  await wait(
    () => visible("已保存店铺名称。") && focused(button("改名 示例甲店新名")),
    "rename-saved",
    5000,
  );
  await check((await count("ops_stores")) === 6, "rename-save-returns-focus");
  await size(false);
}

/** 编码查询被平台拒绝时，焦点同样要到出错的字段。 */
async function lookupErrors() {
  await section("编码查询", "lookup-errors");
  const form = await enter("编码查询", {
    店铺: STORE,
    SKU,
    "ASIN（选填）": "B0",
  });
  await errorFocus("lookup", form, "查询", "SKU");

  fill(field("ASIN（选填）", form), "");
  await mark("break-ops_variants");
  await click("查询", "lookup-read", form);
  const alert = await wait(
    () => find('[role="alert"]', form)[0],
    "lookup-alert",
  );
  await wait(() => focused(alert), "lookup-alert-focused", 1000);
  await check(
    clean(alert.textContent) === BROKEN &&
      field("SKU", form).value === SKU &&
      clean(field("店铺", form).textContent) === STORE,
    "failed-lookup-keeps-input",
  );
  await snap("lookup-failed", false);
  await mark("heal-ops_variants");
  await staysFocused("查询", "lookup-keeps-focus", () => form);
  await wait(
    () => visible(`${TODAY} 对应 ${STYLE} / ${RED}。`, form),
    "lookup-again-answered",
  );
  await check(!find('[role="alert"]', form).length, "lookup-retry-works");
}

async function refreshKeepsFocus() {
  await section("商品", "refresh-list");
  await wait(() => button(STYLE) && button("刷新"), "refresh-list-ready");
  const list = () => region("商品档案");
  await staysFocused("刷新", "list-refresh-keeps-focus", list);
  await openStyle();
  const detail = () => region("款式 " + STYLE);
  await staysFocused("刷新", "detail-refresh-keeps-focus", detail);
}

/** 表单里别处还留着错误时，焦点要去这次出错的字段，不是第一个有错误的字段。 */
async function blamedField() {
  await openStyle();
  await click(`更正 ${STORE} ${SKU}`, "blame-open");
  const form = await wait(() => region("更正店铺 SKU"), "blame-form");
  await click("改到其他款式", "blame-find", form);
  const search = await wait(() => field("查找款式", form), "blame-search");
  fill(search, STYLE);
  await mark("break-ops_styles");
  await click("查找", "blame-find-fails", form);
  await wait(
    () => search.getAttribute("aria-invalid") === "true",
    "blame-find-failed",
  );
  await mark("heal-ops_styles");
  await click("保存更正", "blame-save", form);
  const source = field("来源", form);
  await wait(() => blames(source, "请填写来源。"), "blame-source", 2000);
  await check(inView(source), "focus-goes-to-the-blamed-field");
  await click("返回款式", "blame-back", form);
  await wait(() => variant(RED), "blame-left");
}

async function bindings() {
  await openStyle();
  // 必填项没填时先指出店铺，不提交。
  await click(`为 ${RED} 关联店铺 SKU`, "bind-blank");
  const form = await wait(() => region("关联店铺 SKU"), "bind-form");
  await click("保存关联", "bind-blank-save", form);
  await wait(() => blames(field("店铺", form), "请选择店铺。"), "bind-missing");
  await enter("关联店铺 SKU", { 店铺: STORE, SKU, 来源: SOURCE });
  await click("选择生效日期", "calendar-shot");
  await wait(() => dayButton(TODAY), "calendar-shown");
  await views("calendar");
  await markDay(YESTERDAY);
  await click("取消选择", "calendar-cancel", dialog());
  await wait(() => !dialog(), "calendar-cancelled");
  await check(field("生效日期", form).value === TODAY, "cancel-keeps-date");
  await pickDay("生效日期", START);
  await views("bind", () => region("关联店铺 SKU"));
  await click("保存关联", "bind-save", form);
  await wait(() => visible("已保存关联。") && variant(RED), "bind-saved");

  await bind(BLUE, "店铺 SKU", { 店铺: STORE, SKU: OTHER }, START);
  for (const [code, color] of [
    [RED, "红"],
    [BLUE, "蓝"],
  ])
    await bind(
      code,
      "厂家款号",
      { 厂家: FACTORY, 厂家款号: "F-100", "厂家规格（选填）": color },
      START,
    );
  const row = (code, text) =>
    visible(text, variant(code)) &&
    visible(`${START} 起 · 来源：${SOURCE}`, variant(code));
  await check(
    row(RED, `${STORE} · ${SKU}`) &&
      row(RED, `${FACTORY} · F-100 / 红`) &&
      row(BLUE, `${STORE} · ${OTHER}`) &&
      row(BLUE, `${FACTORY} · F-100 / 蓝`) &&
      visible("未填 ASIN", variant(RED)) &&
      visible("未填 ASIN", variant(BLUE)),
    "each-variant-bound-without-asin",
  );

  await bind(BLUE, "店铺 SKU", { 店铺: SECOND, SKU }, START);
  const { variants } = await saved();
  const sameName = variants.flatMap(({ code, codes }) =>
    codes
      .filter((row) => row.code.sku === SKU && !row.effectiveTo)
      .map((row) => `${row.code.ownerName} ${code}`),
  );
  await check(
    visible(`${STORE} · ${SKU}`, variant(RED)) &&
      visible(`${SECOND} · ${SKU}`, variant(BLUE)) &&
      sameName.join() === [`${STORE} ${RED}`, `${SECOND} ${BLUE}`].join(),
    "same-sku-in-two-stores-kept",
  );
  await views("detail", () => variant(RED));
}

/** 更正红色子款的 SKU，返回更正前后的映射编号。 */
async function correction() {
  const [before] = (await history(RED)).filter((row) => row.text.includes(SKU));
  await click(`更正 ${STORE} ${SKU}`, "correct-open");
  const form = await wait(() => region("更正店铺 SKU"), "correct-form");
  await check(
    field("SKU", form).value === SKU &&
      clean(field("店铺", form).textContent) === STORE &&
      field("生效日期", form).value === TODAY &&
      clean(field("对应子款", form).textContent) === `${RED}（颜色：红）` &&
      visible(START, form),
    "correct-form-starts-from-mapping",
  );
  await enter("更正店铺 SKU", {
    "ASIN（选填）": ASIN,
    来源: SOURCE,
    更正原因: "补录 ASIN",
  });
  await views("correct", () => region("更正店铺 SKU"));
  await size(true);
  button("保存更正", form).scrollIntoView({ block: "end" });
  await snap("correct-bottom", false);
  await size(false);
  await click("保存更正", "correct-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "corrected");
  const rows = (await history(RED)).filter((row) => row.text.includes(SKU));
  const old = rows.find((row) => row.text.includes("已结束"));
  const current = rows.find((row) => row.text.includes("当前有效"));
  await check(
    rows.length === 2 &&
      old.id === before.id &&
      old.id !== current.id &&
      old.text.includes(`${START} 至 ${TODAY}（不含结束日）`) &&
      old.text.includes("未填 ASIN") &&
      old.text.includes("结束原因：补录 ASIN") &&
      current.text.includes(`${TODAY} 起`) &&
      current.text.includes(`ASIN ${ASIN}`),
    "history-lists-both-mappings",
  );
  const { variants } = await saved();
  const { codes } = variants.find(({ code }) => code === RED);
  await check(
    codes.find((row) => row.id === current.id).replacesId === old.id,
    "new-mapping-points-to-old",
  );
  await views("history", () => variant(RED));
  return { old: old.id, current: current.id };
}

async function lookups(ids) {
  await mark("keep-lookup");
  await section("编码查询", "lookup-open");
  const question = { 店铺: STORE, SKU };
  const answer = (date) => `${date} 对应 ${STYLE} / ${RED}。`;
  const past = await ask({ ...question, 日期: YESTERDAY });
  await check(
    past.includes(answer(YESTERDAY)) &&
      past.includes(`${STORE} · ${SKU} · 未填 ASIN，${START} 至 ${TODAY}`) &&
      past.includes("映射编号 " + ids.old),
    "day-before-gives-old-mapping",
  );
  await views("lookup", () => region("编码查询").querySelector("h2"));
  const present = await ask({ ...question, 日期: TODAY });
  await check(
    present.includes(answer(TODAY)) &&
      present.includes(`${STORE} · ${SKU} · ASIN ${ASIN}，${TODAY} 起`) &&
      present.includes("映射编号 " + ids.current),
    "same-day-gives-new-mapping",
  );
  await check(!(await changed("lookup")).length, "lookup-writes-nothing");
}

async function endAndRebind() {
  await openStyle();
  await click(`停用 ${STORE} ${OTHER}`, "end-open");
  const form = await enter("停用店铺 SKU", { 停用原因: "合成停用" });
  await check(field("停用日期", form).value === TODAY, "end-defaults-to-today");
  await views("end", () => region("停用店铺 SKU"));
  await click("确认停用", "end-save", form);
  await wait(() => visible("已停用映射。") && variant(BLUE), "ended");
  const [ended] = (await history(BLUE)).filter((r) => r.text.includes(OTHER));
  await check(
    !button(`停用 ${STORE} ${OTHER}`) &&
      ended.text.includes("已结束") &&
      ended.text.includes("结束原因：合成停用"),
    "sku-ended",
  );

  // 起始日早于停用日会和旧映射重叠，改成停用当天即可。
  const again = await bindForm(BLUE, "店铺 SKU", { 店铺: STORE, SKU: OTHER });
  await pickDay("生效日期", START);
  await click("保存关联", "rebind-overlap", again);
  await wait(() => blames(field("生效日期", again), TODAY), "rebind-overlaps");
  await check(field("SKU", again).value === OTHER, "overlap-keeps-input");
  await snap("overlap", false);
  await pickDay("生效日期", TODAY);
  await click("保存关联", "rebind-save", again);
  await wait(() => visible("已保存关联。") && variant(BLUE), "rebound");
  const rows = (await history(BLUE)).filter((r) => r.text.includes(OTHER));
  const live = rows.filter((row) => row.text.includes("当前有效"));
  await check(
    rows.length === 2 &&
      live.length === 1 &&
      live[0].id !== ended.id &&
      rows.some((row) => row.id === ended.id),
    "sku-bound-again",
  );
}

async function candidates() {
  await section("编码查询", "lookup-again");
  const answer = await ask({
    店铺: SECOND,
    SKU: OTHER,
    "ASIN（选填）": ASIN,
  });
  await check(
    answer.includes(`${TODAY} 没有映射。下面的子款只供核对，不会自动关联。`) &&
      answer.includes("其他店铺的 ASIN 相同") &&
      answer.includes("其他店铺有同名 SKU，不代表同一商品") &&
      button("选择此子款 " + RED) &&
      button("选择此子款 " + BLUE),
    "unknown-code-lists-candidates",
  );
  await views("candidates", () => region("编码查询").querySelector("h2"));
  const before = await count("ops_store_skus");
  await click("选择此子款 " + RED, "candidate-pick");
  const form = await wait(() => region("关联店铺 SKU"), "candidate-form");
  await check(
    visible(`关联到 ${STYLE} / ${RED}（颜色：红）。`, form) &&
      clean(field("店铺", form).textContent) === SECOND &&
      field("SKU", form).value === OTHER &&
      field("ASIN（选填）", form).value === ASIN &&
      (await count("ops_store_skus")) === before &&
      !(await lookup(SECOND, OTHER)),
    "candidate-only-fills-the-form",
  );
  await snap("candidate-form");
  fill(field("来源", form), SOURCE);
  await click("保存关联", "candidate-save", form);
  await wait(() => visible("已保存关联。") && variant(RED), "candidate-saved");
  const found = await lookup(SECOND, OTHER);
  await check(
    (await count("ops_store_skus")) === before + 1 &&
      found.variantCode === RED &&
      visible(`${SECOND} · ${OTHER}`, variant(RED)),
    "candidate-bound-after-saving",
  );
}
/** 今天这个店铺的 SKU 对应哪条映射，没有时返回 null。 */
async function lookup(store, sku) {
  const { stores } = await saved();
  const storeId = stores.find(({ name }) => name === store).id;
  const code = { kind: "storeSku", storeId, sku, asin: null, fnsku: null };
  const answer = await invoke("lookup_ops_product_code", { code, on: TODAY });
  return answer.resolved;
}

async function conflict() {
  await openStyle();
  const before = await count("ops_store_skus");
  const form = await bindForm(BLUE, "店铺 SKU", {
    店铺: STORE,
    SKU,
    "FNSKU（选填）": "X0TEST0009",
  });
  await click("保存关联", "conflict-save", form);
  const message = "该店铺的 SKU 已关联其他记录，请核对后更正原映射。";
  await wait(() => blames(field("SKU", form), message), "conflict");
  const kept = () =>
    clean(field("店铺", form).textContent) === STORE &&
    field("SKU", form).value === SKU &&
    field("FNSKU（选填）", form).value === "X0TEST0009" &&
    field("来源", form).value === SOURCE;
  await check(
    kept() && (await count("ops_store_skus")) === before,
    "same-store-duplicate-rejected",
  );
  await views("conflict", () => region("关联店铺 SKU"));
  await errorFocus("conflict", form, "保存关联", "来源");
  await click("查看现有映射", "conflict-open");
  await leave("继续编辑", "conflict-stay");
  await check(form.isConnected && kept(), "conflict-stay-keeps-input");
  await click("查看现有映射", "conflict-open-again");
  await leave("放弃并离开", "conflict-discard");
  await wait(
    () => region("款式 " + STYLE) && button(`更正 ${STORE} ${SKU}`),
    "conflict-existing",
  );
  await check(
    visible(`${STORE} · ${SKU}`, variant(RED)),
    "conflict-opens-existing-mapping",
  );
}

async function unsaved() {
  const before = await count("ops_store_skus");
  const values = { 店铺: SECOND, SKU: "SAMPLE-SKU-3" };
  let form = await bindForm(BLUE, "店铺 SKU", values);
  const kept = () =>
    form.isConnected &&
    field("SKU", form).value === values.SKU &&
    clean(field("店铺", form).textContent) === SECOND;
  await press(navButton("overview"));
  await unsavedDialog();
  await views("unsaved");
  await leave("继续编辑", "page-stay");
  await check(
    kept() && navButton("ops-products").getAttribute("aria-current") === "page",
    "page-switch-asks-first",
  );
  await section("编码查询", "section-switch");
  await unsavedDialog();
  await escapeKey();
  await wait(() => !dialog(), "section-stay");
  await check(kept(), "section-switch-asks-first");
  await section("编码查询", "section-switch-again");
  await leave("放弃并离开", "section-discard");
  await wait(() => region("编码查询"), "section-left");
  await check(
    (await count("ops_store_skus")) === before,
    "discard-writes-nothing",
  );

  await openStyle();
  form = await bindForm(BLUE, "店铺 SKU", values);
  await press(navButton("overview"));
  await leave("保存后离开", "page-save");
  await wait(
    () => navButton("overview")?.getAttribute("aria-current") === "page",
    "page-left",
  );
  await check(
    (await count("ops_store_skus")) === before + 1 &&
      (await lookup(SECOND, values.SKU)).variantCode === BLUE,
    "save-then-leave-saves-once",
  );
}

async function readFailures() {
  await mark("break-ops_styles");
  await nav("ops-products");
  await wait(() => visible(BROKEN), "first-read-failed");
  await views("first-read-failed");
  await click("重试", "first-read-retry-fails");
  await wait(() => visible(BROKEN) && button("重试"), "first-read-fails-again");
  await mark("heal-ops_styles");
  await click("重试", "first-read-retry");
  await wait(() => region("款式列表") && !visible(BROKEN), "first-read-healed");
  await check(Boolean(button(STYLE)), "first-read-retry-works");

  await mark("break-ops_styles");
  await click("刷新", "list-refresh");
  const stale = "以下是上次读取的记录，刷新成功后可继续操作。";
  await wait(() => visible(BROKEN) && visible(stale), "list-stale");
  await check(
    visible(STYLE, region("款式列表")) &&
      !button(STYLE) &&
      !button("新建款式") &&
      Boolean(button("重试")),
    "failed-refresh-keeps-list",
  );
  await views("refresh-failed");
  await mark("heal-ops_styles");
  await click("重试", "list-retry");
  await wait(() => button(STYLE) && !visible(stale), "list-healed");
  await check(!visible(BROKEN), "list-refresh-retry-works");

  await section("店铺与厂家", "owners-stale-open");
  await mark("break-ops_styles");
  await click("刷新", "owners-refresh");
  await wait(() => visible(BROKEN), "owners-stale");
  await check(
    visible(stale) && visible(STORE) && !button("改名 " + STORE),
    "failed-refresh-keeps-owners",
  );
  await snap("owners-refresh-failed");
  await mark("heal-ops_styles");
  await click("重试", "owners-refresh-retry");
  await wait(
    () => button("改名 " + STORE) && !visible(BROKEN),
    "owners-refreshed",
  );
  await section("商品", "owners-stale-leave");
  await wait(() => button(STYLE), "list-again");

  await mark("break-ops_factory_codes");
  await click(STYLE, "detail-open");
  // 款式列表也要读厂家款号，这里只看详情自己的首次读取。
  await wait(() => visible(BROKEN, region("款式")), "detail-read-failed");
  await snap("detail-first-read-failed");
  await mark("heal-ops_factory_codes");
  await click("重试", "detail-retry", region("款式"));
  await wait(() => variant(RED), "detail-healed");
  await mark("break-ops_factory_codes");
  await click("刷新", "detail-refresh", region("款式 " + STYLE));
  await wait(() => visible(BROKEN), "detail-stale");
  await check(
    visible(stale) &&
      visible(`${STORE} · ${SKU}`, variant(RED)) &&
      !button("新建子款") &&
      !button(`更正 ${STORE} ${SKU}`),
    "failed-refresh-keeps-detail",
  );
  await snap("detail-refresh-failed");
  await mark("heal-ops_factory_codes");
  await click("重试", "detail-refresh-retry");
  await wait(
    () => button(`更正 ${STORE} ${SKU}`) && !visible(BROKEN),
    "detail-refreshed",
  );
  await check(Boolean(button("新建子款")), "detail-retry-works");
}

async function saveFailures() {
  // 写入成功，但刷新时读不到厂家款号。
  const before = await count("ops_store_skus");
  const sku = "SAMPLE-SKU-4";
  let form = await bindForm(BLUE, "店铺 SKU", { 店铺: SECOND, SKU: sku });
  await mark("break-ops_factory_codes");
  await click("保存关联", "saved-not-refreshed", form);
  const partial = "已保存关联。刷新失败，请重试。";
  await wait(() => visible(partial), "refresh-after-save-failed");
  await check(
    (await count("ops_store_skus")) === before + 1 &&
      !region("关联店铺 SKU") &&
      !button("保存关联"),
    "saved-once-and-cannot-save-again",
  );
  await views("saved-refresh-failed");
  await click("重试", "saved-retry-fails");
  await wait(() => visible(partial) && button("重试"), "saved-still-failing");
  await mark("heal-ops_factory_codes");
  await click("重试", "saved-retry");
  await wait(
    () => variant(BLUE) && visible("已保存关联。") && !visible("刷新失败"),
    "saved-refreshed",
  );
  const { variants } = await saved();
  const { codes } = variants.find(({ code }) => code === BLUE);
  await check(
    (await count("ops_store_skus")) === before + 1 &&
      codes.filter((row) => row.code.sku === sku).length === 1 &&
      Boolean(button(`更正 ${SECOND} ${sku}`)),
    "retry-reads-without-saving-again",
  );

  // 写入失败：输入留在表单里，恢复后同一份表单可以保存。
  const other = "SAMPLE-SKU-5";
  form = await bindForm(BLUE, "店铺 SKU", { 店铺: SECOND, SKU: other });
  await mark("failsave-ops_store_skus");
  await click("保存关联", "save-fails", form);
  const alert = await wait(() => find('[role="alert"]', form)[0], "save-error");
  await wait(() => focused(alert), "save-error-focused", 1000);
  await check(
    clean(alert.textContent) === BROKEN &&
      field("SKU", form).value === other &&
      clean(field("店铺", form).textContent) === SECOND &&
      field("来源", form).value === SOURCE &&
      (await count("ops_store_skus")) === before + 1,
    "failed-save-keeps-input",
  );
  await snap("save-failed", false);
  await errorFocus("storage", form, "保存关联", "来源");
  await mark("savesok-ops_store_skus");

  // 保存进行中再点一次、再按一次回车，都不会重复写入。
  await held(async () => {
    await press(button("保存关联", form));
    await wait(() => visible("正在保存…", form), "saving", 2000);
    await press(find('button[type="submit"]', form)[0]);
    await key("Enter");
    await snap("saving", false);
  });
  await wait(
    () => visible("已保存关联。") && button(`更正 ${SECOND} ${other}`),
    "saved-after-failure",
  );
  await check(
    (await count("ops_store_skus")) === before + 2,
    "repeated-submit-saves-once",
  );

  // 更正分两步写入：审计写不进去时，已关闭的旧映射也要还原。
  const detail = JSON.stringify(await saved());
  await click(`更正 ${SECOND} ${SKU}`, "rollback-open");
  form = await enter("更正店铺 SKU", {
    "FNSKU（选填）": "X0TEST0001",
    来源: SOURCE,
    更正原因: "合成更正",
  });
  await mark("failsave-ops_audit_log");
  await click("保存更正", "rollback-save", form);
  await wait(() => find('[role="alert"]', form).length, "rollback-error");
  await check(
    JSON.stringify(await saved()) === detail &&
      field("FNSKU（选填）", form).value === "X0TEST0001" &&
      field("更正原因", form).value === "合成更正",
    "failed-correction-rolls-back",
  );
  await mark("savesok-ops_audit_log");
  await click("保存更正", "rollback-retry", form);
  await wait(() => visible("已保存更正。") && variant(BLUE), "rollback-done");
  const rows = (await history(BLUE)).filter((row) =>
    row.text.startsWith(`${START} 至`),
  );
  await check(
    rows.some((row) => row.text.includes(`${SECOND} · 店铺 SKU ${SKU}`)),
    "correction-saved-after-failure",
  );
}

/** 编号、名称、规格和来源都写到上限，看换行。界面流程前面已经走过，这里直接写入。 */
async function longContent() {
  const long = (text, length) => text.repeat(length).slice(0, length);
  const code = long("SAMPLE-LONG-", 40);
  const revision = null;
  const style = await invoke("save_ops_style", {
    input: {
      revision,
      code,
      // 前一半没有可以断行的位置。
      name: long("LONG_NAME_", 100) + long("很长的款式名称", 100),
      notes: "",
    },
  });
  const { id: variantId } = await invoke("save_ops_variant", {
    input: {
      revision,
      styleId: style.id,
      code: long("SAMPLE-WIDE-", 40),
      attributes: [{ name: "尺寸", value: long("LONGSPEC", 80) }],
    },
  });
  // 店铺名称最多 80 字，厂家名称最多 160 字，前一半同样不能断行。
  const names = {
    store: long("LONG_STORE_", 40) + long("很长的店铺名称", 40),
    factory: long("LONG_FACTORY_", 80) + long("很长的厂家名称", 80),
  };
  const owners = {};
  for (const [kind, name] of Object.entries(names))
    owners[kind] = await invoke("save_ops_product_owner", {
      input: { kind, revision, name },
    });
  const mapping = {
    variantId,
    effectiveFrom: START,
    source: long("很长的来源", 200),
  };
  const storeSku = {
    kind: "storeSku",
    storeId: owners.store.id,
    sku: long("WIDE-SKU-", 40),
    asin: "B0TEST0002",
    fnsku: "X0TEST0002",
  };
  const factory = {
    kind: "factory",
    factoryId: owners.factory.id,
    articleNo: long("WIDE-ARTICLE-", 80),
    spec: long("很长的厂家规格", 120),
  };
  for (const entry of [storeSku, factory])
    await invoke("bind_ops_product_code", {
      input: { ...mapping, code: entry },
    });
  await section("商品", "long-list");
  await wait(() => button(code), "long-listed");
  await views("list");
  await section("店铺与厂家", "long-owners");
  await views("long-store", () => button("改名 " + names.store));
  await views("long-factory", () => button("改名 " + names.factory));
  await openStyle(code);
  await history(long("SAMPLE-WIDE-", 40));
  await views("long-content");
  await views("long-history", () => find("ol", archive())[0]);
  await click(`更正 ${names.store} ${storeSku.sku}`, "long-correct-open");
  await wait(() => region("更正店铺 SKU"), "long-correct-form");
  // macOS 上打开表单后把窗口变窄，选择框不会跟着变高。
  const known = QA.os === "macos";
  await views("long-correct", () => region("更正店铺 SKU"), known);
  await click("返回款式", "long-correct-back");

  // 同一份表单直接在小窗口里打开，和先打开再缩窗口分开核对。
  await size(true);
  await click(`更正 ${names.store} ${storeSku.sku}`, "long-small-open");
  const form = await wait(() => region("更正店铺 SKU"), "long-small-form");
  form.scrollIntoView({ block: "start" });
  await mark(
    "selects-in-small-form",
    find('[data-slot="select-trigger"]', form)
      .map((el) => `${el.offsetHeight} ${clean(el.innerText)}`)
      .join("\n"),
  );
  await check(!spilling().length, "selects-fit-when-opened-small");
  await snap("long-small-form", false);
  field("店铺", form).focus();
  await key("Enter");
  await wait(() => find('[role="option"]').length > 6, "long-options");
  await snap("long-options", false);
  await escapeKey();
  await wait(() => !find('[role="option"]').length, "long-options-closed");
  await click("返回款式", "long-small-back");
  await size(false);
}

/** 打开更正表单并填好，不保存。 */
async function correctForm(sku, values = {}) {
  await click(`更正 ${STORE} ${sku}`, "fix-open");
  return enter("更正店铺 SKU", {
    来源: SOURCE,
    更正原因: "合成更正",
    ...values,
  });
}
async function correct(sku, values, from) {
  const form = await correctForm(sku, values);
  if (from) await pickDay("生效日期", from);
  await click("保存更正", "fix-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "fixed");
}
/** 平台保存的某个 SKU 或厂家款号在 owner 名下的全部映射，先录入的在前。 */
async function mappings(wanted, owner = STORE) {
  const { variants } = await saved();
  return variants
    .flatMap(({ code, codes }) => codes.map((row) => ({ ...row, on: code })))
    .filter(
      ({ code }) =>
        (code.sku ?? code.articleNo) === wanted && code.ownerName === owner,
    )
    .sort((a, b) => (a.enteredAt < b.enteredAt ? -1 : 1));
}
const TO_BLUE = { 对应子款: `${BLUE}（颜色：蓝）` };

/** 更正可以改到更早：同一编码的旧历史缩短或作废，编号仍能读回。 */
async function correctEarlier() {
  const sku = "SAMPLE-SKU-6";
  await openStyle();
  await bind(RED, "店铺 SKU", { 店铺: STORE, SKU: sku }, START);
  await correct(sku, { "ASIN（选填）": "B0TEST0006" }, day(-2));
  const ids = (await mappings(sku)).map(({ id }) => id);

  const form = await correctForm(sku, TO_BLUE);
  await pickDay("生效日期", day(-4));
  await check(
    visible("原映射会作废，以后按日期查不到它。", form) &&
      visible(
        `${START} 至 ${day(-2)} 对应 ${STYLE} / ${RED}，改为只用到 ${day(-4)}（不含当天）。`,
        form,
      ),
    "correction-names-affected-history",
  );
  await views("correct-earlier", () => region("更正店铺 SKU"));
  await click("保存更正", "earlier-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "earlier-saved");
  const [first, second, third] = await mappings(sku);
  await check(
    [first.id, second.id].join() === ids.join() &&
      first.on === RED &&
      first.effectiveFrom === START &&
      first.effectiveTo === day(-4) &&
      second.on === RED &&
      second.effectiveTo === second.effectiveFrom &&
      third.on === BLUE &&
      third.effectiveFrom === day(-4) &&
      third.effectiveTo === null,
    "earlier-correction-shortens-and-voids",
  );
  const shown = await history(RED);
  const text = (id) => shown.find((row) => row.id === id).text;
  await check(
    text(first.id).includes(`${START} 至 ${day(-4)}（不含结束日）`) &&
      text(second.id).includes("已作废") &&
      text(second.id).includes("按日期查不到这条映射，只能用映射编号找回。"),
    "shortened-and-voided-rows-stay-in-history",
  );
  await views("voided", () => variant(RED).querySelector("ol"));
  await section("商品", "voided-list");
  await wait(() => button(STYLE), "voided-list-ready");
  await search(second.id, "filter-by-voided-id");
  await check(
    field("筛选款式").value === second.id,
    "voided-mapping-found-by-its-id",
  );
  fill(field("筛选款式"), "");

  await section("编码查询", "earlier-lookup");
  const ask1 = (date) => ask({ 店铺: STORE, SKU: sku, 日期: date });
  const before = await ask1(START);
  const after = await ask1(day(-4));
  await check(
    before.includes(`对应 ${STYLE} / ${RED}。`) &&
      before.includes(first.id) &&
      after.includes(`对应 ${STYLE} / ${BLUE}。`) &&
      after.includes(third.id),
    "earlier-days-follow-the-correction",
  );

  // 这个 SKU 停用后又重新关联过，那段历史不是更正留下的，仍然不能覆盖。
  await openStyle();
  const kept = JSON.stringify(await mappings(OTHER));
  const other = await correctForm(OTHER);
  await pickDay("生效日期", START);
  await click("保存更正", "separate-save", other);
  await wait(
    () => blames(field("生效日期", other), `请选择 ${TODAY} 或之后`),
    "separate-blamed",
  );
  await check(
    JSON.stringify(await mappings(OTHER)) === kept,
    "separately-ended-history-is-protected",
  );
  await snap("separate-history", false);
  await click("返回款式", "separate-back", other);
  await leave("放弃并离开", "separate-discard");
}

/** 两个 SKU 共用 ASIN 时不能只改走一个；按提示先清空另一条就能改完。 */
async function sharedAsin() {
  const [one, two, asin] = ["SAMPLE-SKU-7", "SAMPLE-SKU-8", "B0TEST0007"];
  await openStyle();
  for (const SKU of [one, two])
    await bind(
      RED,
      "店铺 SKU",
      { 店铺: STORE, SKU, "ASIN（选填）": asin },
      START,
    );
  const form = await correctForm(one, TO_BLUE);
  await click("保存更正", "shared-save", form);
  const blamed = field("ASIN（选填）", form);
  const used = `该店铺的 ASIN 已登记在 SKU「${two}」，对应 ${STYLE} / ${RED}，请核对。`;
  await wait(() => blames(blamed, used), "shared-blamed");
  await check(
    blames(blamed, "先更正那条、清空 ASIN，保存这条后再补上。") &&
      (await mappings(one)).length === 1,
    "shared-asin-names-the-other-sku",
  );
  await views("shared-asin", () => region("更正店铺 SKU"));
  await click("返回款式", "shared-back", form);
  await leave("放弃并离开", "shared-discard");

  await correct(two, { "ASIN（选填）": "" });
  await correct(one, TO_BLUE);
  await correct(two, { ...TO_BLUE, "ASIN（选填）": asin });
  const moved = [...(await mappings(one)), ...(await mappings(two))].filter(
    (row) => !row.effectiveTo,
  );
  await check(
    moved.length === 2 &&
      moved.every((row) => row.on === BLUE && row.code.asin === asin),
    "shared-asin-moves-in-steps",
  );
}

/** ASIN 只和已结束的历史重叠时，指出最早可用日期，而不是说它属于其他子款。 */
async function endedAsin() {
  const [old, next, asin] = ["SAMPLE-SKU-9", "SAMPLE-SKU-10", "B0TEST0009"];
  await openStyle();
  const listed = { 店铺: STORE, "ASIN（选填）": asin };
  await bind(RED, "店铺 SKU", { ...listed, SKU: old }, START);
  await click(`停用 ${STORE} ${old}`, "asin-end-open");
  const end = await enter("停用店铺 SKU", { 停用原因: "合成停用" });
  await pickDay("停用日期", day(-2));
  await click("确认停用", "asin-end", end);
  await wait(() => visible("已停用映射。") && variant(RED), "asin-ended");

  const form = await bindForm(BLUE, "店铺 SKU", { ...listed, SKU: next });
  await pickDay("生效日期", START);
  await click("保存关联", "asin-overlap", form);
  const until = `该店铺的 ASIN 曾登记在 SKU「${old}」，对应 ${STYLE} / ${RED}，请选择 ${day(-2)} 或之后。`;
  await wait(() => blames(field("生效日期", form), until), "asin-overlaps");
  await check(
    field("ASIN（选填）", form).value === asin &&
      !(await mappings(next)).length,
    "ended-asin-gives-earliest-date",
  );
  await snap("ended-asin", false);
  await pickDay("生效日期", day(-2));
  await click("保存关联", "asin-again", form);
  await wait(() => visible("已保存关联。") && variant(BLUE), "asin-bound");
  await check(
    (await mappings(next))[0].effectiveFrom === day(-2),
    "earliest-date-is-accepted",
  );
}

/** 编码里的特殊空格和不可见字符拒绝，查询也一样；名称里的特殊空格换成普通空格，表情保留。 */
async function specialSpaces() {
  const [NBSP, WIDE, HIDDEN] = ["\u00a0", "\u3000", "\u200b"];
  const spaced = "店铺 SKU 编码不能包含特殊空格，请改成普通空格。";
  await openStyle();
  const before = await count("ops_store_skus");
  const form = await bindForm(BLUE, "店铺 SKU", {
    店铺: STORE,
    SKU: `SAMPLE${NBSP}SKU`,
  });
  const sku = field("SKU", form);
  await click("保存关联", "space-save", form);
  await wait(() => blames(sku, spaced), "space-blamed");
  await snap("special-space", false);
  fill(sku, `SAMPLE${HIDDEN}SKU`);
  await click("保存关联", "hidden-save", form);
  await wait(
    () => blames(sku, "店铺 SKU 编码不能包含换行或不可见字符。"),
    "hidden-blamed",
  );
  await check(
    sku.value === `SAMPLE${HIDDEN}SKU` &&
      (await count("ops_store_skus")) === before,
    "look-alike-skus-rejected",
  );
  await click("返回款式", "space-back", form);
  await leave("放弃并离开", "space-discard");

  await section("编码查询", "space-lookup");
  const question = await enter("编码查询", {
    店铺: STORE,
    SKU: `SAMPLE${WIDE}SKU`,
  });
  await click("查询", "space-ask", question);
  await wait(
    () => blames(field("SKU", question), spaced),
    "space-lookup-blamed",
  );
  await check(!visible("查询结果"), "special-space-in-lookup-rejected");

  await section("店铺与厂家", "space-owners");
  const family = "示例\u{1F469}\u200D\u{1F467}厂";
  for (const [kind, typed] of [
    ["店铺", `示例${NBSP}戊店`],
    ["厂家", family],
  ]) {
    const name = await enter("添加" + kind, { [kind + "名称"]: typed });
    await click("添加" + kind, "space-owner", name);
    await wait(() => visible(`已添加${kind}。`), "space-owner-saved");
  }
  const { stores, factories } = await saved();
  await check(
    stores.some((store) => store.name === "示例 戊店") &&
      factories.some((factory) => factory.name === family) &&
      Boolean(button("改名 示例 戊店")) &&
      Boolean(button("改名 " + family)),
    "names-get-plain-spaces-and-keep-emoji",
  );
}

/** 填写的 ASIN、FNSKU 与登记的不同时，结果要写出登记值并提示核对。 */
async function lookupMismatch() {
  await section("编码查询", "mismatch-open");
  const question = { 店铺: STORE, SKU, 日期: TODAY };
  const same = await ask({ ...question, "ASIN（选填）": ASIN });
  const other = await ask({
    ...question,
    "ASIN（选填）": "B0TEST0008",
    "FNSKU（选填）": "X0TEST0008",
  });
  await check(
    [same, other].every(
      (text) =>
        text.includes(`${TODAY} 对应 ${STYLE} / ${RED}。`) &&
        text.includes(`${STORE} · ${SKU} · ASIN ${ASIN}，`),
    ) &&
      !same.includes("请核对") &&
      other.includes(
        `填写的 ASIN B0TEST0008 与登记的 ${ASIN} 不同，请核对。`,
      ) &&
      other.includes("填写的 FNSKU X0TEST0008 没有登记在这条映射上，请核对。"),
    "lookup-points-out-different-codes",
  );
  await views("mismatch", () => region("编码查询").querySelector("h2"));
}

/** 查询结果列出的候选子款，按页面上的顺序。 */
const offered = () =>
  find("button", region("编码查询"))
    .filter((el) => el.getAttribute("aria-label")?.startsWith("选择此子款 "))
    .map((el) => clean(el.closest("li").innerText));

/** 停用留下的历史排在更正留下的前面，两种依据写法不同。 */
async function candidateOrder() {
  const [code, typo] = ["SAMPLE-SKU-11", "SAMPLE-SKU-12"];
  await openStyle();
  // 蓝色先录成这个编码，后来更正成另一个；红色用过之后停用。
  await bind(BLUE, "店铺 SKU", { 店铺: STORE, SKU: code }, START);
  await correct(code, { SKU: typo }, day(-3));
  await bind(RED, "店铺 SKU", { 店铺: STORE, SKU: code }, day(-3));
  await click(`停用 ${STORE} ${code}`, "order-end-open");
  const end = await enter("停用店铺 SKU", { 停用原因: "合成停用" });
  await click("确认停用", "order-end", end);
  await wait(() => visible("已停用映射。") && variant(RED), "order-ended");
  await section("编码查询", "order-lookup");
  await ask({ 店铺: STORE, SKU: code });
  const listed = offered();
  const past = "同店铺的 SKU 曾关联此子款，";
  await check(
    listed.length === 2 &&
      listed[0].startsWith(`${STYLE} / ${RED}`) &&
      listed[0].includes(`${past}${TODAY} 起停用`) &&
      listed[1].startsWith(`${STYLE} / ${BLUE}`) &&
      listed[1].includes(`${past}${day(-3)} 起已更正`),
    "ended-before-corrected",
  );
  await views("candidate-order", () => region("编码查询").querySelector("h2"));
}

/** 厂家款号按款号加规格判断：完全相同的拒绝，规格不同互不影响，查询时列出同款号的其他规格。 */
async function factoryCodes() {
  const article = { 厂家: FACTORY, 厂家款号: "F-100" };
  const spec = "厂家规格（选填）";
  await openStyle();
  const before = await count("ops_factory_codes");
  const form = await bindForm(BLUE, "厂家款号", { ...article, [spec]: "红" });
  await click("保存关联", "factory-save", form);
  const used = "该厂家的款号和规格已关联其他记录，请核对后更正原映射。";
  await wait(() => blames(field("厂家款号", form), used), "factory-blamed");
  await check(
    field(spec, form).value === "红" &&
      (await count("ops_factory_codes")) === before,
    "same-factory-spec-rejected",
  );
  await click("返回款式", "factory-back", form);
  await leave("放弃并离开", "factory-discard");

  await section("编码查询", "factory-lookup");
  const question = { 编码类型: "厂家款号", ...article };
  const blue = await ask({ ...question, [spec]: "蓝" });
  await check(
    blue.includes(`${TODAY} 对应 ${STYLE} / ${BLUE}。`) &&
      blue.includes(`${FACTORY} · F-100 / 蓝，${START} 起`),
    "factory-spec-finds-its-variant",
  );
  const yellow = await ask({ ...question, [spec]: "黄" });
  await check(
    yellow.includes(`${TODAY} 没有映射。`) &&
      yellow.includes("同厂家同款号，厂家规格是「红」") &&
      yellow.includes("同厂家同款号，厂家规格是「蓝」"),
    "other-factory-specs-listed",
  );
  await views("factory-lookup", () => region("编码查询").querySelector("h2"));
}

/** 厂家款号也能更正和停用：旧映射留在历史里，按日期各查各的，今天查不到时列为候选。 */
async function factoryHistory() {
  const [number, color] = ["F-200", "红"];
  const code = {
    厂家: FACTORY,
    厂家款号: number,
    "厂家规格（选填）": color,
  };
  const name = `${FACTORY} ${number} / ${color}`;
  await openStyle();
  await bind(RED, "厂家款号", code, START);
  await click("更正 " + name, "factory-fix");
  const fix = await enter("更正厂家款号", {
    ...TO_BLUE,
    来源: SOURCE,
    更正原因: "合成更正",
  });
  await pickDay("生效日期", day(-3));
  await views("factory-correct", () => region("更正厂家款号"));
  await click("保存更正", "factory-fix-save", fix);
  await wait(() => visible("已保存更正。") && variant(BLUE), "factory-fixed");
  await click("停用 " + name, "factory-end");
  const end = await enter("停用厂家款号", { 停用原因: "合成停用" });
  await views("factory-end", () => region("停用厂家款号"));
  await click("确认停用", "factory-end-save", end);
  await wait(() => visible("已停用映射。") && variant(BLUE), "factory-ended");

  const [first, last, ...more] = await mappings(number, FACTORY);
  await check(
    !more.length &&
      first.on === RED &&
      first.effectiveFrom === START &&
      first.effectiveTo === day(-3) &&
      last.on === BLUE &&
      last.code.spec === color &&
      last.effectiveFrom === day(-3) &&
      last.effectiveTo === TODAY &&
      last.replacesId === first.id,
    "factory-code-corrected-then-ended",
  );
  const red = (await history(RED)).find((row) => row.id === first.id).text;
  const blue = (await history(BLUE)).find((row) => row.id === last.id).text;
  await check(
    red.includes(`${START} 至 ${day(-3)}（不含结束日）`) &&
      red.includes("结束原因：合成更正") &&
      blue.includes(`${day(-3)} 至 ${TODAY}（不含结束日）`) &&
      blue.includes("结束原因：合成停用"),
    "factory-history-keeps-both",
  );

  await section("编码查询", "factory-days");
  const on = (date) => ask({ 编码类型: "厂家款号", ...code, 日期: date });
  const before = await on(day(-4));
  const after = await on(day(-3));
  await check(
    before.includes(`${day(-4)} 对应 ${STYLE} / ${RED}。`) &&
      before.includes(first.id) &&
      after.includes(`${day(-3)} 对应 ${STYLE} / ${BLUE}。`) &&
      after.includes(last.id),
    "factory-days-follow-the-correction",
  );
  const none = await on(TODAY);
  const listed = offered();
  const past = "同厂家的款号曾关联此子款，";
  await check(
    none.includes(`${TODAY} 没有映射。`) &&
      listed.length === 2 &&
      listed[0].startsWith(`${STYLE} / ${BLUE}`) &&
      listed[0].includes(`${past}${TODAY} 起停用`) &&
      listed[1].startsWith(`${STYLE} / ${RED}`) &&
      listed[1].includes(`${past}${day(-3)} 起已更正`),
    "past-factory-codes-are-candidates",
  );
  await views("factory-past", () => region("编码查询").querySelector("h2"));
}

/** 厂家规格也是编码的一部分：只改规格也算更正，历史按规格分开，规格与查询不同时写明规格。 */
async function factorySpecs() {
  const spec = "厂家规格（选填）";
  const article = (number) => ({ 厂家: FACTORY, 厂家款号: number });
  const name = (color, number = "F-300") => `${FACTORY} ${number} / ${color}`;
  /** 今天查一种规格，按页面顺序列出每个候选子款的每条依据。 */
  const reasons = async (number, color) => {
    await section("编码查询", "specs-lookup");
    const code = { ...article(number), [spec]: color };
    const text = await ask({ 编码类型: "厂家款号", ...code });
    if (!text.includes(TODAY + " 没有映射。")) throw Error("mapped");
    return find("li li", region("编码查询"))
      .map((el) =>
        [el.parentElement.closest("li").querySelector("strong"), el]
          .map((part) => clean(part.innerText))
          .join(" "),
      )
      .join("\n");
  };
  const end = async (...code) => {
    await click("停用 " + name(...code), "specs-end");
    const form = await enter("停用厂家款号", { 停用原因: "合成停用" });
    await click("确认停用", "specs-end-save", form);
    await wait(() => visible("已停用映射。") && variant(RED), "specs-ended");
  };
  const [red, blue] = [RED, BLUE].map((code) => `${STYLE} / ${code} `);
  const past = (color, date, how) =>
    `同厂家的款号${color && `（厂家规格「${color}」）`}曾关联此子款，${date} 起${how}`;
  await check(
    (await reasons("F-200", "蓝")) ===
      [
        blue + past("红", TODAY, "停用"),
        red + past("红", day(-3), "已更正"),
      ].join("\n"),
    "history-of-another-spec-is-named",
  );

  // 子款不变，只把规格从「红」改成「大红」。
  await openStyle();
  await bind(RED, "厂家款号", { ...article("F-300"), [spec]: "红" }, START);
  await click("更正 " + name("红"), "specs-fix");
  const fix = await enter("更正厂家款号", {
    [spec]: "大红",
    来源: SOURCE,
    更正原因: "合成更正",
  });
  await pickDay("生效日期", day(-3));
  await click("保存更正", "specs-fix-save", fix);
  await wait(() => visible("已保存更正。") && variant(RED), "specs-fixed");
  await check(
    (await reasons("F-300", "红")) ===
      [
        red + past("", day(-3), "已更正"),
        red + "同厂家同款号，厂家规格是「大红」",
      ].join("\n"),
    "changing-only-the-spec-is-a-correction",
  );

  // 再用过一种规格，两种都停用后各列一条。
  await openStyle();
  await bind(RED, "厂家款号", { ...article("F-300"), [spec]: "蓝" }, START);
  await end("大红");
  await end("蓝");
  await check(
    (await reasons("F-300", "红")) ===
      [
        red + past("", day(-3), "已更正"),
        red + past("大红", TODAY, "停用"),
        red + past("蓝", TODAY, "停用"),
      ].join("\n"),
    "each-spec-lists-its-own-history",
  );
  await views("factory-specs", () => region("编码查询").querySelector("h2"));
  const [bright, plain] = [
    await reasons("F-300", "大红"),
    await reasons("F-300", "蓝"),
  ];
  await check(
    bright ===
      [
        red + past("", TODAY, "停用"),
        red + past("蓝", TODAY, "停用"),
        red + past("红", day(-3), "已更正"),
      ].join("\n") &&
      plain ===
        [
          red + past("", TODAY, "停用"),
          red + past("大红", TODAY, "停用"),
          red + past("红", day(-3), "已更正"),
        ].join("\n"),
    "ended-spec-comes-before-other-specs",
  );

  // 停用后又重新关联的规格只写它在用，不再写它停用过。
  await openStyle();
  await bind(RED, "厂家款号", { ...article("F-300"), [spec]: "大红" });
  await check(
    (await reasons("F-300", "红")) ===
      [
        red + past("", day(-3), "已更正"),
        red + "同厂家同款号，厂家规格是「大红」",
        red + past("蓝", TODAY, "停用"),
      ].join("\n"),
    "spec-in-use-is-not-listed-as-ended",
  );
  await snap("spec-in-use");

  // 两个子款各用一种规格，都停用后查哪种规格，用过它的子款就排在前面。
  await openStyle();
  await bind(RED, "厂家款号", { ...article("F-400"), [spec]: "红" }, START);
  await bind(BLUE, "厂家款号", { ...article("F-400"), [spec]: "蓝" }, START);
  await end("红", "F-400");
  await end("蓝", "F-400");
  await check(
    (await reasons("F-400", "蓝")) ===
      [blue + past("", TODAY, "停用"), red + past("红", TODAY, "停用")].join(
        "\n",
      ),
    "ended-specs-asked-for-blue",
  );
  await check(
    (await reasons("F-400", "红")) ===
      [red + past("", TODAY, "停用"), blue + past("蓝", TODAY, "停用")].join(
        "\n",
      ),
    "ended-specs-asked-for-red",
  );
  await views("ended-specs", () => region("编码查询").querySelector("h2"));
}

/**
 * 更正到更早时，更早的历史有的缩短、有的作废，保存前逐条写明。再更正到第一条映射的起始日，
 * 那一条也作废，已经作废的不再列出。
 */
async function voidedHistory() {
  const sku = "SAMPLE-SKU-14";
  const listed = (form) =>
    find("li", form)
      .map((el) => clean(el.innerText))
      .join("\n");
  const line = (from, to, code, effect) =>
    `${from} 至 ${to} 对应 ${STYLE} / ${code}，${effect}`;
  const periods = async () =>
    (await mappings(sku))
      .map((row) => [row.on, row.effectiveFrom, row.effectiveTo].join(" "))
      .join("\n");
  /** 这几天各查一次，返回每天对应的映射编号。 */
  const answers = async (...dates) => {
    await section("编码查询", "voids-lookup");
    await enter("编码查询", { 店铺: STORE, SKU: sku });
    const ids = [];
    for (const date of dates) {
      const text = await ask({ 日期: date });
      ids.push(/映射编号 ([0-9a-f-]{36})/.exec(text)[1]);
    }
    return ids.join();
  };
  await openStyle();
  await bind(RED, "店铺 SKU", { 店铺: STORE, SKU: sku }, START);
  await correct(sku, { "ASIN（选填）": "B0TEST0014" }, day(-3));
  await correct(sku, { "FNSKU（选填）": "X0TEST0014" }, day(-1));

  let form = await correctForm(sku, TO_BLUE);
  await pickDay("生效日期", day(-4));
  await check(
    visible("原映射会作废，以后按日期查不到它。", form) &&
      listed(form) ===
        [
          line(day(-3), day(-1), RED, "会作废。"),
          line(START, day(-3), RED, `改为只用到 ${day(-4)}（不含当天）。`),
        ].join("\n"),
    "correction-names-history-to-be-voided",
  );
  const area = () => field("生效日期", form).closest("[data-field]");
  await views("correct-voids", area);
  await click("保存更正", "voids-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "voids-saved");
  let rows = await mappings(sku);
  await check(
    (await periods()) ===
      [
        `${RED} ${START} ${day(-4)}`,
        `${RED} ${day(-3)} ${day(-3)}`,
        `${RED} ${day(-1)} ${day(-1)}`,
        `${BLUE} ${day(-4)} `,
      ].join("\n") &&
      (await answers(START, day(-4), day(-2), TODAY)) ===
        [rows[0].id, rows[3].id, rows[3].id, rows[3].id].join(),
    "voided-history-is-skipped-by-date",
  );

  await openStyle();
  const TO_RED = { 对应子款: `${RED}（颜色：暗红）` };
  form = await correctForm(sku, TO_RED);
  await pickDay("生效日期", START);
  await check(
    listed(form) === line(START, day(-4), RED, "会作废。"),
    "first-mapping-to-be-voided",
  );
  await views("correct-voids-first", area);
  await click("保存更正", "voids-first-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "voids-first-done");
  const shown = (await history(RED)).filter((row) => row.text.includes(sku));
  variant(RED).querySelector("ol").scrollIntoView({ block: "start" });
  await snap("voids-history", false);
  rows = await mappings(sku);
  await check(
    (await periods()) ===
      [
        `${RED} ${START} ${START}`,
        `${RED} ${day(-3)} ${day(-3)}`,
        `${RED} ${day(-1)} ${day(-1)}`,
        `${BLUE} ${day(-4)} ${day(-4)}`,
        `${RED} ${START} `,
      ].join("\n") &&
      shown.length === 4 &&
      shown.filter((row) => row.text.includes("已作废")).length === 3 &&
      (await answers(START, day(-4), TODAY)) ===
        [rows[4].id, rows[4].id, rows[4].id].join(),
    "every-day-follows-the-last-correction",
  );
}

/** 更正时查找其他款式：没有匹配、匹配太多和读取失败各有说明，焦点留在查找框。 */
async function findOtherStyle() {
  await openStyle();
  const form = await correctForm(OTHER);
  await click("改到其他款式", "find-open", form);
  const input = await wait(() => field("查找款式", form), "find-input");
  await check(focused(input), "find-style-takes-focus");
  const results = () => find("li button", form);
  const look = async (text, answer, tag) => {
    fill(input, text);
    await key("Enter");
    await wait(() => visible(answer, form), tag);
  };
  const area = () => field("对应子款", form).closest("[data-field]");
  await look("SAMPLE-NOTHING", "没有匹配的款式。", "find-none");
  await check(!results().length, "find-style-without-match");
  await views("find-none", area);
  await look(
    "SAMPLE-P",
    "共 60 款，只列出前 30 款，请输入更完整的内容。",
    "find-many",
  );
  await check(results().length === 30, "find-style-with-too-many-matches");
  await views("find-many", area);
  await mark("break-ops_styles");
  await key("Enter");
  await wait(() => blames(input, BROKEN), "find-failed");
  await check(
    results().length === 30 && input.value === "SAMPLE-P",
    "failed-find-keeps-input-and-results",
  );
  await views("find-failed", area);
  await mark("heal-ops_styles");
  await look("SAMPLE-B", "找到 1 款，选择后列出它的子款。", "find-one");
  await check(
    results().length === 1 &&
      !visible(BROKEN, form) &&
      input.getAttribute("aria-invalid") === "false" &&
      focused(input),
    "find-style-works-again",
  );
  await click("返回款式", "find-back", form);
  await leave("放弃并离开", "find-discard");
}

/** 四种平台拒绝：每次都写明原因，焦点到出错的地方，输入留着，数据不变。 */
async function refusals() {
  const sku = "SAMPLE-SKU-15";
  const stored = async (code) => JSON.stringify(await mappings(code));
  await openStyle();
  let form = await bindForm(BLUE, "店铺 SKU", { 店铺: STORE, SKU: sku });
  await pickDay("生效日期", day(1));
  await click("保存关联", "future-save", form);
  const from = field("生效日期", form);
  await wait(() => blames(from, "生效日期不能晚于今天。"), "future-blamed");
  await check(
    inView(from) &&
      from.value === day(1) &&
      field("SKU", form).value === sku &&
      (await stored(sku)) === "[]",
    "future-start-rejected",
  );
  await snap("future-start", false);
  await pickDay("生效日期", TODAY);
  await click("保存关联", "future-fixed", form);
  await wait(() => visible("已保存关联。") && variant(BLUE), "future-bound");

  /** 没有对应字段的原因写在表单底部，焦点移到这条说明。 */
  const refused = async (message, tag) => {
    const alert = () => find('[role="alert"]', form)[0];
    await wait(() => clean(alert()?.textContent) === message, tag);
    await wait(() => focused(alert()) && inView(alert()), tag + "-focus", 1000);
  };
  const before = await stored(sku);
  form = await correctForm(sku);
  await click("保存更正", "same-save", form);
  await refused("内容没有变化。", "same-refused");
  await check(
    field("来源", form).value === SOURCE &&
      field("更正原因", form).value === "合成更正" &&
      (await stored(sku)) === before,
    "unchanged-correction-rejected",
  );
  await snap("unchanged-correction", false);

  // 表单打开期间，同一条映射在别处停用了。
  const [{ id, version }] = await mappings(sku);
  const revision = { id, version };
  const elsewhere = { effectiveTo: TODAY, reason: "在别处停用" };
  await invoke("end_ops_product_code", {
    input: { kind: "store", revision, ...elsewhere },
  });
  const ended = await stored(sku);
  fill(field("FNSKU（选填）", form), "X0TEST0015");
  await click("保存更正", "stale-save", form);
  await refused("档案已变更，请刷新后重试。", "stale-refused");
  await check(
    field("FNSKU（选填）", form).value === "X0TEST0015" &&
      field("更正原因", form).value === "合成更正" &&
      ended !== before &&
      (await stored(sku)) === ended,
    "stale-correction-rejected",
  );
  await snap("stale-correction", false);
  await click("返回款式", "stale-back", form);
  await leave("放弃并离开", "stale-discard");
  const current = () => button(`更正 ${STORE} ${sku}`);
  await wait(current, "stale-detail");
  await click("刷新", "stale-refresh", region("款式 " + STYLE));
  await wait(() => button("新建子款") && !current(), "stale-refreshed");
  await check(
    (await history(BLUE)).some(
      (row) => row.id === id && row.text.includes("结束原因：在别处停用"),
    ),
    "refresh-shows-the-other-change",
  );

  await click(`停用 ${STORE} ${OTHER}`, "early-open");
  form = await enter("停用店铺 SKU", { 停用原因: "合成停用" });
  await pickDay("停用日期", YESTERDAY);
  const kept = await stored(OTHER);
  await click("确认停用", "early-save", form);
  const to = field("停用日期", form);
  const early = `停用日期不能早于生效日期 ${TODAY}。`;
  await wait(() => blames(to, early), "early-blamed");
  await check(
    inView(to) &&
      to.value === YESTERDAY &&
      field("停用原因", form).value === "合成停用" &&
      (await stored(OTHER)) === kept,
    "end-before-start-rejected",
  );
  await snap("end-before-start", false);
  await click("返回款式", "early-back", form);
  await leave("放弃并离开", "early-discard");
}

/**
 * 保存还没返回时左侧导航不可用，焦点移不过去。先移到顶栏按钮的，保存后会到刚才的子款：
 * DESIGN.md 只要求刷新和读取完成时不移动，这里只记录。
 */
async function leaveWhileSaving() {
  await openStyle();
  const values = { 店铺: STORE, SKU: "SAMPLE-SKU-16" };
  const form = await bindForm(BLUE, "店铺 SKU", values);
  const header = button("功能导览");
  let locked;
  await held(async () => {
    await press(button("保存关联", form));
    await wait(() => visible("正在保存…", form), "away-saving", 2000);
    locked = !navButton("overview") && !navButton("ops-board");
    header.focus();
    await pause(300);
  });
  await wait(() => visible("已保存关联。") && variant(BLUE), "away-saved");
  await pause(300);
  await check(locked, "navigation-waits-for-the-save");
  await mark(`focus-after-save-${focused(header) ? "stays" : "moves"}`);
}

/** 商品档案上线时改过的两处说明：运营总览和功能导览。总览的表格本来就要左右滚动，只看整页。 */
async function introductions() {
  await nav("ops-overview");
  await check(
    visible(
      "可在本机使用任务看板、选品简化表、选品报告、商品档案、物流费率库、补货计划（仅首批方案）和",
    ),
    "overview-names-the-archive",
  );
  await shots("ops-overview");
  await click("功能导览", "tour-open");
  await wait(dialog, "tour-opened");
  while (!visible("亚马逊运营 · 团队", dialog()))
    await click("下一步", "tour-next", dialog());
  await check(
    visible("在商品档案关联款式、厂家款号和店铺 SKU", dialog()),
    "tour-explains-the-archive",
  );
  await views("tour");
  await click("跳过", "tour-leave", dialog());
  await wait(() => !dialog(), "tour-left");
}

/** 更正表单里查找另一个款式，返回结果里的这一项。 */
async function findStyle(form, style) {
  await click("改到其他款式", "move-open", form);
  fill(await wait(() => field("查找款式", form), "move-search"), style);
  // 回车只查找，不提交更正。
  await key("Enter");
  const found = () =>
    find("li button", form).find((el) =>
      clean(el.textContent).startsWith(style + " "),
    );
  return wait(found, "move-found");
}
/** 更正表单里改到另一个款式，选定它的子款。 */
async function moveTo(form, style, option) {
  await press(await findStyle(form, style));
  const target = () => field("对应子款", form);
  await wait(
    () => visible("正在列出 " + style, form) && focused(target()),
    "move-picked",
    5000,
  );
  await selectOption(target(), option);
}

/** 关联错了款式时可以改到其他款式，旧映射留在原款式；从那边再更正，也会列出原款式的历史。 */
async function otherStyle() {
  const [style, only, sku] = ["SAMPLE-B", "SAMPLE-B-ONE", "SAMPLE-SKU-13"];
  const revision = null;
  const { id: styleId } = await invoke("save_ops_style", {
    input: { revision, code: style, name: "另一个示例款式", notes: "" },
  });
  await invoke("save_ops_variant", {
    input: { revision, styleId, code: only, attributes: [] },
  });
  await openStyle();
  await bind(RED, "店铺 SKU", { 店铺: STORE, SKU: sku }, START);
  let form = await correctForm(sku);
  await moveTo(form, style, only + "（单一规格）");
  await pickDay("生效日期", day(-2));
  await views("other-style", () => region("更正店铺 SKU"));
  await click("保存更正", "other-save", form);
  await wait(() => visible("已保存更正。") && variant(RED), "other-saved");
  const [left] = await mappings(sku);
  await openStyle(style);
  await check(
    left.on === RED &&
      left.effectiveTo === day(-2) &&
      visible(`${STORE} · ${sku}`, variant(only)) &&
      visible(`${day(-2)} 起`, variant(only)),
    "mapping-moves-to-another-style",
  );

  form = await correctForm(sku);
  await moveTo(form, STYLE, `${BLUE}（颜色：蓝）`);
  await pickDay("生效日期", day(-4));
  await check(
    visible(
      `${START} 至 ${day(-2)} 对应 ${STYLE} / ${RED}，改为只用到 ${day(-4)}（不含当天）。`,
      form,
    ),
    "history-in-another-style-is-named",
  );
  await click("保存更正", "return-save", form);
  await wait(() => visible("已保存更正。") && variant(only), "return-saved");
  const { variants } = await saved(style);
  const [voided] = variants[0].codes;
  const [first, last] = await mappings(sku);
  await check(
    voided.effectiveFrom === voided.effectiveTo &&
      first.id === left.id &&
      first.effectiveTo === day(-4) &&
      last.on === BLUE &&
      last.effectiveFrom === day(-4) &&
      last.replacesId === voided.id,
    "correction-crosses-styles",
  );
}

/** 保存、刷新或读取完成时，用户已经在别处操作的，焦点和输入都留在那里。 */
async function focusLeftAlone() {
  // 改名还在保存，就到另一张卡片里输入。
  await section("店铺与厂家", "away-owners");
  await click("改名 示例乙店", "away-rename");
  const rename = await enter("修改店铺 示例乙店", { 店铺名称: "示例乙店新名" });
  const other = field("厂家名称");
  await held(async () => {
    await press(button("保存名称", rename));
    await wait(() => visible("正在保存…", rename), "away-renaming", 2000);
    fill(other, "示例厂");
  });
  await wait(
    () => visible("已保存店铺名称。") && button("改名 示例乙店新名"),
    "away-renamed",
  );
  await pause(300);
  await type("12");
  await check(
    focused(other) && other.value === "示例厂12",
    "rename-leaves-the-other-card-alone",
  );
  await snap("focus-other-card", false);

  // 新店铺还在保存，就到另一张卡片里输入。名称重复被拒绝时只提示，焦点和输入都留在那里。
  const duplicate = "店铺名称已存在。";
  const add = await enter("添加店铺", { 店铺名称: STORE });
  const store = field("店铺名称", add);
  const saving = () => visible("正在保存…", add);
  await held(async () => {
    await press(button("添加店铺", add));
    await wait(saving, "away-adding", 2000);
    fill(other, "示例厂");
  });
  await wait(() => visible(duplicate, add), "away-rejected");
  await pause(300);
  await type("34");
  await check(
    focused(other) &&
      other.value === "示例厂34" &&
      store.value === STORE &&
      clean(find('[role="alert"]', add)[0]?.textContent) === duplicate,
    "rejected-save-leaves-the-other-card-alone",
  );
  await snap("focus-other-card-rejected", false);

  // 选“保存后离开”时，对话框会把焦点放回另一张卡片；被拒绝后仍要移到出错的名称。
  // macOS 上点按钮不会带走焦点，这里两个平台都这样点。
  fill(other, "");
  button("商品", region("商品档案分区")).click();
  await unsavedDialog();
  await held(async () => {
    await press(button("保存后离开", dialog()));
    await wait(() => saving() && focused(other), "away-leaving", 2000);
  });
  await wait(() => blames(store, duplicate), "away-leave-rejected");
  await check(
    inView(store) && store.value === STORE,
    "rejected-leave-focuses-the-blamed-field",
  );
  await snap("focus-rejected-leave", false);
  await section("商品", "away-leave");
  await leave("放弃并离开", "away-owners-discard");

  // 子款已保存，还在重新读取款式，焦点先到左侧导航。
  await click(STYLE, "away-style");
  await click("编辑子款 " + RED, "away-variant");
  const edit = await enter("编辑子款 " + RED, { 内容: "大红" });
  await mark("break-ops_factory_codes");
  await click("保存子款", "away-variant-save", edit);
  await wait(
    () => visible("已保存子款。刷新失败，请重试。") && !visible(BROKEN),
    "away-variant-saved",
  );
  await mark("heal-ops_factory_codes");
  const away = navButton("overview");
  await held(async () => {
    await press(button("重试"));
    away.focus();
    await pause(300);
  });
  await wait(() => variant(RED) && !visible("刷新失败"), "away-variant-read");
  await pause(300);
  await check(focused(away), "reread-leaves-the-navigation-alone");
  await snap("focus-navigation", false);

  // 更正时还在读取其他款式，先去填更正原因。
  const form = await correctForm("SAMPLE-SKU-13");
  const found = await findStyle(form, "SAMPLE-B");
  const reason = field("更正原因", form);
  await held(async () => {
    await press(found);
    fill(reason, "先填原因");
    await pause(300);
  });
  await wait(() => visible("正在列出 SAMPLE-B", form), "away-picked");
  await pause(300);
  await type("12");
  await check(
    focused(reason) && reason.value === "先填原因12",
    "reading-a-style-leaves-other-input-alone",
  );
  await snap("focus-reason", false);
  await click("返回款式", "away-back", form);
  await leave("放弃并离开", "away-discard");
}

/** 改款式和子款的文字，已有的映射和编号都不变。 */
async function editText() {
  await openStyle();
  const codes = async () =>
    JSON.stringify((await saved()).variants.map((row) => row.codes));
  const before = await codes();
  await click("编辑款式", "style-edit");
  let form = await enter("编辑款式 " + STYLE, { 款式名称: "示例款式新名" });
  await click("保存款式", "style-edited", form);
  await wait(
    () => visible("已保存款式。") && visible(`${STYLE} 示例款式新名`),
    "style-renamed",
  );
  await click("编辑子款 " + RED, "variant-edit");
  form = await enter("编辑子款 " + RED, { 内容: "暗红" });
  await click("保存子款", "variant-edited", form);
  await wait(
    () => visible("已保存子款。") && visible("颜色：暗红", variant(RED)),
    "variant-renamed",
  );
  await wait(() => focused(variant(RED)), "variant-focused", 2000);
  // 子款可能比窗口还高，看得见开头就行。
  const { top } = variant(RED).getBoundingClientRect();
  await check(top > -1 && top <= innerHeight / 2, "saved-variant-gets-focus");
  await check((await codes()) === before, "editing-text-keeps-mappings");
}

/** 个人业务的所有表与操作前的副本逐行逐列相同。 */
const personalSame = async () =>
  !(await changed("personal", (table) => !table.startsWith("ops_"))).length;
async function personalUntouched(name) {
  await check(await personalSame(), "personal-tables-unchanged-" + name);
  await nav("business");
  await click("产品、报价与订单", "personal-open");
  await click("产品档案", "personal-products");
  await press(
    await wait(
      () =>
        find("main button").find((el) =>
          el.textContent.includes("SAMPLE-A · 个人示例产品"),
        ),
      "personal-product",
    ),
  );
  await wait(() => visible("内部备注：个人业务的内部备注"), "personal-detail");
  await check(
    find("main button").filter((el) => el.textContent.includes("SAMPLE-A"))
      .length === 1 && visible(FACTORY),
    "personal-product-shown-" + name,
  );
  await snap("personal-product-" + name);
  await click("供应商", "personal-suppliers");
  await press(
    await wait(
      () => find("main button").find((el) => el.textContent.includes(FACTORY)),
      "personal-supplier",
    ),
  );
  await wait(() => visible("个人业务的供应商备注"), "personal-supplier-detail");
  // 团队名单里也有「示例厂甲」，另有「示例厂乙」；这里只能看到个人的那一个。
  const team = (await saved()).factories.map((factory) => factory.name);
  const listed = find("main button").filter((el) =>
    el.textContent.includes("示例厂"),
  );
  await check(
    team.includes(FACTORY) &&
      team.includes("示例厂乙") &&
      listed.length === 1 &&
      listed[0].textContent.includes(FACTORY) &&
      !visible("示例厂乙"),
    "personal-supplier-shown-" + name,
  );
  await snap("personal-supplier-" + name);
}

async function afterRestart() {
  await nav("ops-products");
  const link = await wait(() => button(STYLE), "restart-list");
  await check(!(await changed("archive")).length, "archive-kept-after-restart");
  await held(async () => {
    await press(link);
    await wait(() => visible("正在读取款式…"), "detail-loading", 2000);
    await snap("detail-loading");
  });
  await wait(() => variant(BLUE), "restart-detail");
  const { variants } = await saved();
  for (const { code, codes } of variants) {
    const shown = await history(code);
    await check(
      codes.length > 2 &&
        shown.map((row) => row.id).join() === codes.map((r) => r.id).join(),
      "history-kept-" + code,
    );
  }
  variant(RED).querySelector("ol").scrollIntoView({ block: "start" });
  await snap("restart-history", false);
}

/** 整个元素都在窗口和每层滚动框里，中间没有被盖住。比窗口还高的，露出的部分占满半个窗口即可。 */
function wholeInView(el) {
  let [top, left, bottom, right] = [0, 0, innerHeight, innerWidth];
  for (let node = el.parentElement; node; node = node.parentElement) {
    const { overflowX, overflowY } = getComputedStyle(node);
    if (node === document.body || overflowX + overflowY === "visiblevisible")
      continue;
    const box = node.getBoundingClientRect();
    [top, left] = [Math.max(top, box.top), Math.max(left, box.left)];
    bottom = Math.min(bottom, box.bottom);
    right = Math.min(right, box.right);
  }
  const box = el.getBoundingClientRect();
  if (box.height > bottom - top)
    return (
      Math.min(bottom, box.bottom) - Math.max(top, box.top) >=
      (bottom - top) / 2
    );
  const middle = document.elementFromPoint(
    box.left + box.width / 2,
    box.top + box.height / 2,
  );
  return (
    box.top >= top - 1 &&
    box.left >= left - 1 &&
    box.bottom <= bottom + 1 &&
    box.right <= right + 1 &&
    Boolean(middle) &&
    (el.contains(middle) || middle.contains(el))
  );
}
/** 焦点标识会改到的样式。没有画出来的外框，聚焦时宽度也会变，不能算标识。 */
function lookOf(el) {
  settle();
  const style = getComputedStyle(el);
  const drawn = (side) => style[side + "Style"] !== "none";
  return [
    drawn("outline") && `${style.outlineWidth} ${style.outlineColor}`,
    drawn("borderTop") && `${style.borderTopWidth} ${style.borderTopColor}`,
    style.boxShadow,
    style.backgroundColor,
  ].join(" | ");
}
/** 只按 Tab，直到焦点落在目标上。经过的每个控件都要整个看得见，并且和没有焦点时的样子不同。 */
const [stops, unseen, unmarked] = [new Set(), new Set(), new Set()];
async function tabTo(target, tag, step = "Tab") {
  const title = (el) =>
    nameOf(el) ||
    clean(el.labels?.[0]?.textContent) ||
    clean(el.textContent).slice(0, 60);
  await wait(target, tag);
  for (let presses = 0; presses < 60; presses++) {
    if (focused(target())) return;
    const last = document.activeElement;
    const look = lookOf(last);
    await mark("key-" + step);
    await pause(60);
    const el = document.activeElement;
    // 保存后焦点会由脚本移到容器上，容器不是 Tab 能到的控件，没有焦点标识。
    const left = el !== last && last.tabIndex >= 0 && last.isConnected;
    if (left && lookOf(last) === look) unmarked.add(title(last));
    if (el === document.body) continue;
    stops.add(title(el));
    if (!wholeInView(el)) unseen.add(title(el));
  }
  stage = tag;
  throw Error("unreachable");
}
async function type(digits) {
  for (const digit of digits) await mark("key-" + digit);
  await pause(100);
}
/** 打开下拉框，按几次下方向键，回车选中。 */
async function choose(target, downs, text, tag) {
  await tabTo(target, tag);
  await key("Enter");
  await wait(() => find('[role="option"]').length, tag + "-open");
  await pause(300);
  for (let presses = 0; presses < downs; presses++) await key("Down");
  await snap(tag.replace("kb", "keyboard") + "-options", false);
  await key("Enter");
  await wait(() => clean(target()?.textContent) === text, tag + "-chosen");
}

async function keyboardOnly() {
  await nav("overview");
  await size(true);
  await theme(true);
  navButton("overview").focus();
  await tabTo(() => navButton("ops-products"), "kb-nav");
  await key("Enter");
  await tabTo(() => button("新建款式"), "kb-style-new");
  await key("Enter");
  let form = await wait(() => region("新建款式"), "kb-style-form");
  await tabTo(() => field("款式编号", form), "kb-style-code");
  await type("1701");
  await tabTo(() => field("款式名称", form), "kb-style-name");
  await type("1702");
  await snap("keyboard-style", false);
  await tabTo(() => button("保存款式", form), "kb-style-save");
  await key("Enter");
  await wait(() => visible("已新建款式。"), "kb-style-saved");

  await tabTo(() => button("新建子款"), "kb-variant-new");
  await key("Enter");
  form = await wait(() => region("新建子款"), "kb-variant-form");
  await tabTo(() => field("子款编号", form), "kb-variant-code");
  await type("1703");
  await tabTo(() => button("添加规格", form), "kb-spec-add");
  await key("Space");
  await tabTo(() => field("名称", form), "kb-spec-name", "ShiftTab");
  await type("1");
  await tabTo(() => field("内容", form), "kb-spec-value");
  await type("2");
  await snap("keyboard-variant", false);
  await tabTo(() => button("保存子款", form), "kb-variant-save");
  await key("Enter");
  await wait(() => visible("已新建子款。") && variant("1703"), "kb-variant");
  await check(visible("1：2", variant("1703")), "keyboard-creates-variant");

  await tabTo(() => button("为 1703 关联店铺 SKU"), "kb-bind-new");
  await key("Enter");
  form = await wait(() => region("关联店铺 SKU"), "kb-bind-form");
  await choose(() => field("店铺", form), 2, SECOND, "kb-store");
  await check(focused(field("店铺", form)), "keyboard-select-returns-focus");
  await tabTo(() => field("SKU", form), "kb-sku");
  await type("1704");
  await tabTo(() => button("选择生效日期", form), "kb-calendar");
  await key("Enter");
  await wait(() => focused(dayButton(TODAY)), "kb-calendar-open");
  for (let presses = 0; presses < 3; presses++) await key("Left");
  await wait(() => focused(dayButton(day(-3))), "kb-calendar-moved");
  await key("Enter");
  await wait(() => visible("已选：" + day(-3), dialog()), "kb-calendar-day");
  await snap("keyboard-calendar", false);
  await tabTo(() => button("应用", dialog()), "kb-calendar-apply");
  await key("Enter");
  await wait(() => !dialog(), "kb-calendar-closed");
  await check(
    field("生效日期", form).value === day(-3) &&
      focused(button("选择生效日期", form)),
    "keyboard-picks-date",
  );
  await tabTo(() => field("来源", form), "kb-source");
  await type("1");
  await snap("keyboard-bind", false);
  await tabTo(() => button("保存关联", form), "kb-bind-save");
  await key("Enter");
  await wait(() => visible("已保存关联。") && variant("1703"), "kb-bound");
  await check(
    visible(`${SECOND} · 1704`, variant("1703")) &&
      visible(`${day(-3)} 起 · 来源：1`, variant("1703")),
    "keyboard-binds-sku",
  );

  await tabTo(() => button("编码查询"), "kb-lookup", "ShiftTab");
  await key("Enter");
  form = await wait(() => region("编码查询"), "kb-lookup-form");
  await choose(() => field("店铺", form), 2, SECOND, "kb-lookup-store");
  await tabTo(() => field("SKU", form), "kb-lookup-sku");
  await type("1704");
  await key("Enter");
  await wait(() => visible(`${TODAY} 对应 1701 / 1703。`), "kb-answer");
  await check(
    (await lookup(SECOND, "1704")).styleCode === "1701",
    "keyboard-lookup-works",
  );
  await snap("keyboard-lookup", false);
  await mark("tab-stops", [...stops].join("\n"));
  if (unseen.size) await mark("unseen-focus", [...unseen].join("\n"));
  await check(!unseen.size, "keyboard-focus-stays-in-view");
  if (unmarked.size) await mark("unmarked-focus", [...unmarked].join("\n"));
  await check(!unmarked.size, "keyboard-focus-is-marked");
  await theme(false);
  await size(false);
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
  const before = JSON.stringify(await saved());
  await mark("keep-backup");
  await nav("data");
  await click("创建备份", "backup-create");
  await wait(() => visible("备份已完成"), "backup-created");
  await snap("backup-created");

  // 备份之后再改一条映射和一个店铺名，恢复后应当都回到备份时的样子。
  await nav("ops-products");
  await openStyle();
  await click(`停用 ${STORE} ${SKU}`, "later-end");
  const end = await enter("停用店铺 SKU", { 停用原因: "备份之后的改动" });
  await click("确认停用", "later-end-save", end);
  await wait(() => visible("已停用映射。"), "later-ended");
  await section("店铺与厂家", "later-owners");
  await click("改名 " + STORE, "later-rename");
  const rename = await enter("修改店铺 " + STORE, { 店铺名称: "改过的店名" });
  await click("保存名称", "later-rename-save", rename);
  await wait(() => visible("已保存店铺名称。"), "later-renamed");
  const later = await changed("backup");
  await check(
    ["ops_store_skus", "ops_stores"].every((table) => later.includes(table)) &&
      JSON.stringify(await saved()) !== before,
    "changed-after-backup",
  );

  await nav("data");
  await click("从备份恢复", "restore-open");
  await wait(
    () => dialog()?.innerText.includes("确认恢复备份"),
    "restore-confirm",
  );
  await snap("restore-confirm");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await snap("restored");
  await check(
    !(await changed("backup")).length,
    "restore-brings-back-all-rows",
  );
  await nav("ops-products");
  await wait(() => button(STYLE), "restored-list");
  await openStyle();
  const detail = await saved();
  const shown = (await history(RED)).map((row) => row.id);
  await check(
    JSON.stringify(detail) === before &&
      shown.join() ===
        detail.variants
          .find(({ code }) => code === RED)
          .codes.map((row) => row.id)
          .join(),
    "mapping-ids-same-after-restore",
  );
  variant(RED).querySelector("ol").scrollIntoView({ block: "start" });
  await snap("restored-history", false);
}

/** 连续翻页：读取后焦点仍在“下一页”，再按回车就能继续。 */
async function paging() {
  for (let n = 1; n <= 60; n++)
    await invoke("save_ops_style", {
      input: {
        revision: null,
        code: "SAMPLE-P" + n,
        name: "翻页示例",
        notes: "",
      },
    });
  await nav("ops-products");
  await wait(() => visible("第 1 页") && button("下一页"), "paging");
  await staysFocused("下一页", "next-page-keeps-focus", archive);
  await wait(() => visible("第 2 页"), "page-two");
  await key("Enter");
  await wait(() => visible("第 3 页"), "page-three", 5000);
  const next = find("button").find((el) => clean(el.textContent) === "下一页");
  await check(
    Boolean(button(STYLE)) && !button("下一页") && focused(next),
    "pages-turn-without-refocusing",
  );
  await staysFocused("上一页", "previous-page-keeps-focus", archive);
  await check(visible("第 2 页"), "previous-page-works");
}

run(async () => {
  inspect = measureText;
  if (PHASE === 1) {
    await mark("seed-s170");
    await mark("keep-personal");
    await emptyArchive();
    await owners();
    await styleAndVariants();
    await bindings();
    const ids = await correction();
    await lookups(ids);
    await endAndRebind();
    await candidates();
    await mark("keep-archive");
  } else if (PHASE === 2) {
    await afterRestart();
    await list();
    await duplicates();
    await ownerDrafts();
    await renameFocus();
    await lookupErrors();
    await refreshKeepsFocus();
    await conflict();
    await blamedField();
    await unsaved();
    await readFailures();
    await saveFailures();
    await longContent();
    await personalUntouched("after-edits");
  } else if (PHASE === 3) {
    await nav("ops-products");
    await correctEarlier();
    await sharedAsin();
    await endedAsin();
    await specialSpaces();
    await lookupMismatch();
    await candidateOrder();
    await factoryCodes();
    await factoryHistory();
    await otherStyle();
    await focusLeftAlone();
    await editText();
  } else if (PHASE === 4) {
    await keyboardOnly();
    await backupAndRestore();
    await personalUntouched("after-restore");
    await paging();
  } else {
    await nav("ops-products");
    await wait(() => region("款式列表"), "last-list");
    // 翻页用的款式排在前面，先筛选出示例款式，后面每次回到列表都只有它。
    await search(STYLE, "last-filter");
    await factorySpecs();
    await voidedHistory();
    await findOtherStyle();
    await refusals();
    await leaveWhileSaving();
    await introductions();
    await check(await personalSame(), "personal-tables-unchanged-at-the-end");
  }
  await textContrast("ops-products");
});
