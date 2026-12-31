// phases: 13
// prepare 4: s168-interrupted
// prepare 5: s168-stop
// prepare 6: s168-start
// prepare 7: s168-after
// prepare 8: s168-after
// prepare 8: s168-fast
// prepare 9: s168-after
// prepare 9: s168-fast
// prepare 10: s168-after
// prepare 11: s168-after
// prepare 12: s168-after
// prepare 13: s168-after
// 事件与流程任务（#168）。
// 1 到 3：正常路径、失败提示、未保存的输入、只用键盘操作。
// 4 到 6：用 docs/validation/issue168.md 的语句制造中断和处理失败，点「继续处理」或重启后补齐。
// 6 到 12：每个阶段都以强制结束进程收尾，下一阶段核对没有漏单、重复和写了一半的内容。
//   6 停在生成任务时，7 停在启动后的恢复中，8 停在完成任务时；9 到 12 不固定停在哪一步。
// 13：完整备份并恢复。

const STORE_A = "sample-store-a";
const STORE_B = "sample-store-b";
const SAMPLES = {
  schedule: "定时：厂家批次到期核对",
  message: "外部消息：收到厂家批次",
  manual: "人工操作：商品定款",
  upstream: "上游完成：图片和文案完成后汇总",
};
const REVIEW = "核对厂家批次";
const IMAGES = "图片准备";
const COPY = "文案准备";
const SUMMARY = "刊登资料汇总";
const KEYWORD = "硅胶烘焙垫";
const SAVED_ONLY = "事件已保存，任务尚未生成。请点「继续处理」。";
const REPEATED = "这个事件已经处理过，没有重复生成任务。";
const STUCK =
  "条未能处理，事件仍保存在本机。请稍后重试，或把应用升级到最新版本。";
const STALE = "下面是上次读取的内容。";
const EXPIRED = "现在显示的内容可能已过期，请先刷新。";
const REFRESH_FIRST = "内容可能已过期，请先刷新。";
const REFUSED_NOTE = "失败说明不能超过 500 字或包含凭据。";
/** 失败说明没有保存成功时，错误前面写明是哪条流程的哪个任务，写法与卡片标题一致。 */
const unsaved = (card, label) => {
  const title = present(card()).querySelector("h2");
  const scope = title.nextElementSibling;
  return `${clean(title.textContent)}（${clean(scope.textContent)}）的「${label}」失败说明没有保存：`;
};

/**
 * 锁屏或窗口被挡住时 WebKit 不触发 requestAnimationFrame，「保存后离开」会一直等它。
 * 半秒内没有触发才用定时器补上，并在日志里留下 frames-replaced；窗口可见时用的仍是浏览器自己的。
 */
const nativeFrame = window.requestAnimationFrame.bind(window);
const cancelNative = window.cancelAnimationFrame.bind(window);
const waitingFrames = new Map();
let framesReplaced = false;
window.requestAnimationFrame = (work) => {
  const finish = (time) => {
    if (!waitingFrames.has(id)) return;
    clearTimeout(waitingFrames.get(id));
    waitingFrames.delete(id);
    work(time);
  };
  const id = nativeFrame(finish);
  const late = () => {
    cancelNative(id);
    if (!framesReplaced) void mark("frames-replaced");
    framesReplaced = true;
    finish(performance.now());
  };
  waitingFrames.set(id, setTimeout(late, 500));
  return id;
};
window.cancelAnimationFrame = (id) => {
  clearTimeout(waitingFrames.get(id));
  waitingFrames.delete(id);
  cancelNative(id);
};

const seed = (step) => mark("seed-s168-" + step);
const state = async () => JSON.parse(await seed("state"));
const count = async (table) => Number(await mark("count-" + table));
/** 每次完成、每次报告失败各写一条运行记录，用来核对没有重复写入。 */
const runs = () => count("ops_task_runs");
/** 与副本相比有变化的表。 */
async function changed(name) {
  const { lost, added } = JSON.parse(await mark("compare-" + name));
  return [...new Set([...lost, ...added])];
}

const tab = (name) => button(name, region("任务类型"));
const current = (name) => tab(name).getAttribute("aria-current") === "page";
async function openFlows() {
  await nav("ops-board");
  await click("流程任务", "flows-tab");
  await wait(() => button("刷新") && !visible("正在读取"), "flows-read");
}

/** 一条流程的卡片，例如 flow("商品 SAMPLE-STYLE-1", 1, "店铺 sample-store-a")。 */
const flow = (object, version, scope) =>
  region(`${object} · 版本 ${version} ${scope}`);
const style = (number, version, store) => () =>
  flow("商品 SAMPLE-STYLE-" + number, version, "店铺 " + store);
const batch = (number, version) => () =>
  flow("厂家批次 SAMPLE-BATCH-" + number, version, "上新池 sample-pool");
const lotId = (number) => "SAMPLE-LOT-" + String(number).padStart(2, "0");
const lot = (number) => () =>
  flow("商品 " + lotId(number), 1, "店铺 sample-store-c");
const FIRST = style(1, 1, STORE_A);
const SECOND = style(1, 1, STORE_B);
const THIRD = style(1, 2, STORE_A);
const CRASHED = style(1, 2, STORE_B);
/** 留给启动时补齐的一条。 */
const LEFT = style(2, 2, STORE_A);

/** 不在当前页时报错，不会误用页面上的其他卡片和任务。 */
function present(el) {
  if (!el) throw Error("not-on-page");
  return el;
}
const tasks = (card, label) =>
  find("li", present(card())).filter(
    (el) => clean(el.querySelector("h4")?.textContent) === label,
  );
const task = (card, label) => present(tasks(card, label)[0]);
const status = (card, label) =>
  clean(task(card, label).querySelector("h4").nextElementSibling.textContent);
const says = (card, text) => visible(text, present(card()));
const blockers = (card) =>
  find('ul[aria-label$="的阻塞原因"] li', present(card()))
    .map((el) => clean(el.textContent))
    .join("|");
const events = (card) =>
  find("ol li", present(card())).map((el) =>
    clean(el.innerText).replace(/\s/g, ""),
  );

const notice = () => clean(document.getElementById("flow-notice")?.textContent);
/** 写入和重新读取都结束后，「刷新」才可用；焦点在这之后才移到结果上。 */
async function settled(text, tag) {
  await wait(
    () => (text ? notice() === text : notice()) && button("刷新"),
    tag,
  );
  await pause(100);
}
/** 结果先显示，焦点在下一拍才移过去：最多等 2 秒，到位后隔一会儿再由调用处核对它没被移走。 */
async function noticeFocus(tag) {
  const shown = Date.now();
  await wait(
    () => focused(document.getElementById("flow-notice")),
    tag + "-focus",
    2000,
  );
  await mark(`${tag}-focus-after-${Date.now() - shown}`);
  await pause(300);
}
async function act(card, label, action, text, tag) {
  const row = await wait(() => task(card, label), tag + "-row");
  await click(action, tag, row);
  await settled(text, tag + "-done");
}
const complete = (card, label, tag) =>
  act(card, label, "标记完成", `「${label}」已完成。`, tag);
const lastComplete = (card, label, tag) =>
  act(
    card,
    label,
    "标记完成",
    `「${label}」已完成，生成了 1 个后续任务。`,
    tag,
  );

async function choose(label, text, tag) {
  const target = await wait(() => field(label), tag);
  if (clean(target.textContent) !== text) await selectOption(target, text);
}
/** 选好样例但不回放。 */
async function pick(sample, version = 1, store) {
  const toggle = await wait(() => button("合成样例"), "samples-toggle");
  if (toggle.getAttribute("aria-expanded") !== "true") await press(toggle);
  await choose("样例", SAMPLES[sample], "sample-kind");
  if (store) await choose("店铺", store, "sample-store");
  await choose("对象版本", String(version), "sample-version");
}
async function replay(sample, version, store) {
  await pick(sample, version, store);
  await click("回放样例", "replay");
  await settled("", "replayed");
  return notice();
}

/** 用真实的鼠标点。焦点落在哪里由 WebView 决定，点击时的位置记在日志里。 */
async function mouse(el, tag) {
  el.scrollIntoView({ block: "center" });
  await pause(200);
  let at;
  const clicked = (event) => {
    if (event.isTrusted) at = document.activeElement.tagName;
  };
  el.addEventListener("click", clicked, { once: true });
  const { left, top, width, height } = el.getBoundingClientRect();
  const point = [left + width / 2, top + height / 2].map(Math.round);
  await mark("mouse-" + point.join("-"));
  await wait(() => at, tag + "-by-mouse", 5000);
  await mark(`${tag}-focus-on-${at}`);
  await pause(150);
}

/** 整个在视口内，中心和四边都没有被别的内容盖住，也没有被滚动区裁掉。 */
function seen(el) {
  if (!el) return false;
  const { left, top, right, bottom } = el.getBoundingClientRect();
  const [x, y] = [(left + right) / 2, (top + bottom) / 2];
  // 停用的按钮不接收鼠标，直接查会落到它下面的内容上。
  const { pointerEvents } = el.style;
  el.style.pointerEvents = "auto";
  const uncovered = [
    [x, y],
    [left + 2, y],
    [right - 2, y],
    [x, top + 2],
    [x, bottom - 2],
  ].every((point) => el.contains(document.elementFromPoint(...point)));
  el.style.pointerEvents = pointerEvents;
  return (
    uncovered &&
    left >= -1 &&
    top >= -1 &&
    right <= innerWidth + 1 &&
    bottom <= innerHeight + 1
  );
}
/** 超出视口，或内容比自己的框还宽的元素。 */
const overflowing = () =>
  find("*", dialog() ?? document.querySelector("main")).filter((el) => {
    const { left, right } = el.getBoundingClientRect();
    return (
      !el.closest(".sr-only") &&
      (left < -1 ||
        right > innerWidth + 1 ||
        (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1))
    );
  });
/** 小窗口的第一屏放不下结果提示，滚到它再截图；大窗口从页面顶部截。 */
const small = (read) => () => (innerWidth < 1000 ? read() : null);
/** 四种窗口和主题各一张，并核对没有横向溢出。target 是要滚到的位置。 */
async function views(name, target) {
  const wide = new Set();
  await shots(name, async () => {
    window.scrollTo(0, 0);
    target?.()?.scrollIntoView({ block: "start" });
    for (const el of overflowing())
      wide.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
  });
  if (wide.size) await mark("overflow-" + name, [...wide].join("\n"));
  await check(!wide.size, "fits-" + name);
}

/** 平台给界面的全部流程，用来核对页面和数据库是否一致。 */
async function allFlows() {
  const entries = [];
  for (let page = 1; ; page++) {
    const data = await invoke("list_ops_flows", { page });
    entries.push(...data.entries);
    if (page * data.pageSize >= data.total) return entries;
  }
}
/** 没有漏单、重复，也没有只写了一半的完成。 */
async function consistent(tag) {
  const now = await state();
  const whole = (await allFlows()).every(({ events, tasks, joins }) => {
    const steps = tasks.map((entry) => entry.step);
    const done = tasks.filter((entry) => entry.status === "done");
    return (
      events.every((entry) => entry.status === "processed") &&
      joins.every((join) => join.blockers.length > 0) &&
      new Set(steps).size === steps.length &&
      done.every(
        ({ id }) =>
          events.filter((entry) => entry.causeTaskId === id).length === 1,
      )
    );
  });
  await mark("state-" + tag, JSON.stringify(now));
  await check(now.integrity === "ok", tag + "-integrity");
  await check(now.pending === 0, tag + "-no-pending-events");
  await check(now.repeated === 0, tag + "-no-repeated-tasks");
  // 按规则从事件直接推出应有的任务，和真正存在的任务两边比较。
  await check(now.missing === 0, tag + "-no-missing-tasks");
  await check(now.extra === 0, tag + "-no-extra-tasks");
  await check(
    whole &&
      now.done === now.completions &&
      now.tasks === now.origins &&
      now.running === 0,
    tag + "-nothing-half-written",
  );
}

// —— 第 1、2 阶段：正常路径和失败提示 ——

async function selectionFirst() {
  await nav("ops-board");
  await wait(() => visible("还没有选品任务。"), "selection-empty");
  await check(
    current("选品任务") && !current("流程任务"),
    "board-opens-on-selection-tasks",
  );
  await click("新建任务", "selection-new");
  const form = await wait(() => region("新建选品任务"), "selection-form");
  await press(field("关键词", form));
  fill(find('input:not([type="radio"])', form)[0], KEYWORD);
  await click("创建任务", "selection-save", form);
  await wait(() => region("任务看板")?.innerText.includes(KEYWORD), "selected");
}

async function emptyFlows() {
  await held(async () => {
    await click("流程任务", "flows-tab");
    await wait(() => visible("正在读取流程任务…"), "flows-loading", 3000);
    await snap("flows-loading");
  });
  await wait(() => visible("还没有流程任务。"), "flows-empty");
  await check(
    current("流程任务") &&
      (await count("ops_events")) === 0 &&
      (await count("ops_tasks")) === 1,
    "empty-library-shows-empty-state",
  );
  await views("flows-empty");
}

async function fourSamples() {
  for (const [sample, created] of [
    ["schedule", 1],
    ["message", 1],
    ["manual", 2],
    ["upstream", 3],
  ]) {
    const before = await state();
    const first = await replay(sample);
    const after = await state();
    await check(
      first === `已生成 ${created} 个任务。` &&
        after.tasks - before.tasks === created &&
        after.origins - before.origins === created,
      `${sample}-creates-${created}`,
    );
    await mark("keep-replayed");
    const again = await replay(sample);
    await check(
      again === REPEATED && !(await changed("replayed")).length,
      sample + "-again-writes-nothing",
    );
  }
  await views("samples");
}

/** 每个任务都能查到来源、归属、触发时间、规则版本和因果链。 */
async function traceable() {
  const time = (value) => {
    const date = new Date(value);
    const pad = (n) => String(n).padStart(2, "0");
    return `触发${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}${pad(date.getHours())}:${pad(date.getMinutes())}·`;
  };
  // 机器的时区是 UTC 时，看不出界面显示的是本地时间还是 UTC。
  const offset = new Date("2027-01-04T01:00:00Z").getTimezoneOffset();
  await mark(
    "time-zone",
    `${Intl.DateTimeFormat().resolvedOptions().timeZone} ${offset} ${time("2027-01-04T01:00:00Z")}`,
  );
  await check(offset !== 0, "clock-is-not-utc");
  const told = (card, index, ...texts) =>
    texts.every((text) => events(card)[index]?.includes(text));
  await check(
    told(
      batch(1, 1),
      0,
      "定时·厂家批次到期核对",
      time("2027-01-04T01:00:00Z"),
      "来源编号2027-01-04",
      "生成" + REVIEW,
    ),
    "schedule-event-is-traceable",
  );
  await check(
    told(
      batch(2, 1),
      0,
      "外部消息·收到厂家批次",
      time("2027-01-04T02:00:00Z"),
      "来源编号sample-message-1",
      "生成" + REVIEW,
    ),
    "message-event-is-traceable",
  );
  await check(
    told(
      FIRST,
      0,
      "人工操作·商品定款",
      time("2027-01-04T03:00:00Z"),
      "来源编号sample-finalize-1",
      `生成${IMAGES}、${COPY}`,
    ),
    "manual-event-is-traceable",
  );
  const chain = style(2, 1, STORE_A);
  await check(
    events(chain).length === 3 &&
      told(chain, 0, "人工操作·商品定款", `生成${IMAGES}、${COPY}`) &&
      told(chain, 1, "上游完成·" + IMAGES, "未生成新任务") &&
      told(chain, 2, "上游完成·" + COPY, "生成" + SUMMARY) &&
      status(chain, IMAGES) === "已完成" &&
      status(chain, COPY) === "已完成" &&
      status(chain, SUMMARY) === "待处理",
    "upstream-chain-is-traceable",
  );
  for (const card of [batch(1, 1), batch(2, 1), FIRST, chain])
    await check(
      says(card, "规则第 1 版") && says(card, "合成样例"),
      "rule-version-and-synthetic-badge",
    );
  await views("upstream-chain", chain);
}

async function threeFlows() {
  // 保存事件失败时什么也没写，选好的内容还在，恢复后直接再点一次。
  await pick("manual", 1, STORE_B);
  await mark("keep-unsaved");
  await mark("failsave-ops_events");
  await click("回放样例", "replay-fails");
  const failure = await wait(
    () => find('#flow-notice[role="alert"]')[0],
    "replay-error",
  );
  await check(
    clean(field("店铺").textContent) === STORE_B &&
      !(await changed("unsaved")).length,
    "failed-replay-writes-nothing",
  );
  await mark("replay-error-text", clean(failure.textContent));
  await snap("replay-failed");
  await mark("savesok-ops_events");
  await check(
    (await replay("manual", 1, STORE_B)) === "已生成 2 个任务。" &&
      (await replay("manual", 2, STORE_A)) === "已生成 2 个任务。",
    "same-sample-for-another-store-and-version",
  );

  const both = `${IMAGES}尚未完成|${COPY}尚未完成`;
  await check(
    [FIRST, SECOND, THIRD].every((card) => blockers(card) === both),
    "three-separate-flows",
  );
  await complete(FIRST, IMAGES, "first-images");
  await check(
    focused(task(FIRST, IMAGES)) && status(FIRST, IMAGES) === "已完成",
    "focus-lands-on-completed-task",
  );
  await check(
    blockers(FIRST) === COPY + "尚未完成" &&
      blockers(SECOND) === both &&
      blockers(THIRD) === both &&
      status(SECOND, IMAGES) === "待处理" &&
      status(THIRD, IMAGES) === "待处理",
    "other-store-and-version-unaffected",
  );
}

async function openFailure(card, label) {
  const row = await wait(() => task(card, label), "fail-row");
  await click("报告失败", "fail-open", row);
  return wait(() => row.querySelector("form"), "fail-form");
}
const reason = (form) => field("失败原因", form);
const note = (form) => field("失败说明（必填，最多 500 字）", form);
const alertText = (form) => clean(find('[role="alert"]', form)[0]?.textContent);

/** 出错的字段有没有键盘焦点，外观是否不同。只记录和截图，不作为通过条件。 */
async function invalidFieldLooks(form) {
  const look = async (name) => {
    await snap(name, false);
    const { borderColor, boxShadow, outlineStyle } = getComputedStyle(
      reason(form),
    );
    return `${borderColor} ${boxShadow} ${outlineStyle}`;
  };
  await key("Tab");
  const without = await look("invalid-field-without-focus");
  await key("ShiftTab");
  const withFocus = await look("invalid-field-with-focus");
  const keyboard = reason(form).matches(":focus-visible");
  await mark(
    `invalid-field-${keyboard ? "focused" : "not-focused"}-looks-${without === withFocus ? "the-same" : "different"}`,
    [without, withFocus].join("\n"),
  );
}

async function failedCopy() {
  const form = await openFailure(FIRST, COPY);
  await check(focused(reason(form)), "failure-form-takes-focus");
  await click("确认失败", "fail-blank", form);
  await wait(() => alertText(form) === "请选择失败原因。", "fail-no-reason");
  await check(
    focused(reason(form)) &&
      reason(form).getAttribute("aria-invalid") === "true",
    "missing-reason-blamed",
  );
  await invalidFieldLooks(form);
  await selectOption(reason(form), "数据缺失");
  await click("确认失败", "fail-half", form);
  await wait(() => alertText(form) === "请填写失败说明。", "fail-no-note");
  await check(
    focused(note(form)) && note(form).getAttribute("aria-invalid") === "true",
    "missing-note-blamed",
  );

  // 平台拒绝含凭据的说明；写入失败时整体还原。两种情况都保留输入。
  await mark("keep-unfailed");
  fill(note(form), "Authorization: Bearer qa-synthetic-value");
  await click("确认失败", "fail-credential", form);
  await wait(
    () => alertText(form) === unsaved(FIRST, COPY) + REFUSED_NOTE,
    "fail-credential-refused",
  );
  await check(
    note(form).value.includes("qa-synthetic") &&
      clean(reason(form).textContent) === "数据缺失",
    "refused-note-keeps-input",
  );
  fill(note(form), "缺少卖点清单");
  await mark("failsave-ops_tasks");
  await click("确认失败", "fail-unsaved", form);
  await wait(
    () => alertText(form) && !alertText(form).includes("凭据"),
    "fail-save-error",
  );
  await check(
    note(form).value === "缺少卖点清单" &&
      clean(reason(form).textContent) === "数据缺失" &&
      !(await changed("unfailed")).length,
    "failed-save-keeps-input-and-writes-nothing",
  );
  await mark("unsaved-error-text", alertText(form));
  await views("failure-form", () => form);
  await mark("savesok-ops_tasks");
  await click("确认失败", "fail-save", form);
  await settled(`已记录「${COPY}」失败。`, "failed");
  await check(
    status(FIRST, COPY) === "失败：数据缺失" &&
      visible("缺少卖点清单", task(FIRST, COPY)) &&
      blockers(FIRST) === `${COPY}失败：数据缺失，缺少卖点清单` &&
      focused(task(FIRST, COPY)),
    "failure-is-listed-as-blocker",
  );
  await views("blocked-by-failure", FIRST);

  await act(FIRST, COPY, "已处理", `「${COPY}」已放回待处理。`, "resolve");
  await check(
    status(FIRST, COPY) === "待处理" &&
      blockers(FIRST) === COPY + "尚未完成" &&
      !tasks(FIRST, SUMMARY).length,
    "resolved-is-not-completed",
  );
  await lastComplete(FIRST, COPY, "first-copy");
  await check(
    tasks(FIRST, SUMMARY).length === 1 &&
      status(FIRST, SUMMARY) === "待处理" &&
      !says(FIRST, "待汇总"),
    "one-summary-after-both-done",
  );
}

async function cancel(card, label) {
  const row = () => task(card, label);
  await click("取消任务", "cancel-open", await wait(row, "cancel-row"));
  await wait(() => focused(button("保留", row())), "cancel-asks");
}
async function pausedAndCancelled() {
  await act(SECOND, IMAGES, "暂停", `已暂停「${IMAGES}」。`, "pause");
  await cancel(SECOND, COPY);
  await snap("cancel-confirm", false);
  await click("保留", "cancel-keep", task(SECOND, COPY));
  await check(
    focused(button("取消任务", task(SECOND, COPY))) &&
      status(SECOND, COPY) === "待处理",
    "keep-returns-to-the-button",
  );
  await cancel(SECOND, COPY);
  await click("确认取消", "cancel-confirm", task(SECOND, COPY));
  await settled(`已取消「${COPY}」。`, "cancelled");
  await check(
    status(SECOND, IMAGES) === "已暂停" &&
      status(SECOND, COPY) === "已取消" &&
      blockers(SECOND) === `${IMAGES}已暂停|${COPY}已取消` &&
      !button("标记完成", task(SECOND, IMAGES)) &&
      !button("标记完成", task(SECOND, COPY)),
    "paused-and-cancelled-block-the-summary",
  );
  await views("paused-and-cancelled", SECOND);
  await act(SECOND, IMAGES, "继续", `已继续「${IMAGES}」。`, "resume");
  await act(SECOND, COPY, "重跑", `「${COPY}」已放回待处理。`, "rerun");
  await complete(SECOND, COPY, "second-copy");
  await lastComplete(SECOND, IMAGES, "second-images");
  await check(
    tasks(SECOND, SUMMARY).length === 1 && !says(SECOND, "待汇总"),
    "summary-after-resume-and-rerun",
  );
}

/** 别处已经改过的任务，以及图片和文案同时完成。 */
async function changedElsewhere() {
  const entry = (await allFlows()).find(
    ({ scope, object }) =>
      scope.id === STORE_A &&
      object.id === "SAMPLE-STYLE-1" &&
      object.version === "2",
  );
  const [images, copy] = entry.tasks;
  await invoke("update_ops_task", {
    input: { id: images.id, version: images.version, action: "pause" },
  });
  await click("标记完成", "stale-complete", task(THIRD, IMAGES));
  await wait(() => alertText(task(THIRD, IMAGES)), "stale-error");
  await mark("stale-text", alertText(task(THIRD, IMAGES)));
  await check(
    status(THIRD, IMAGES) === "待处理" && status(THIRD, COPY) === "待处理",
    "stale-task-is-not-completed",
  );
  await snap("stale-task", false);
  await click("刷新", "stale-refresh");
  await wait(() => status(THIRD, IMAGES) === "已暂停", "stale-refreshed");
  await check(!alertText(task(THIRD, IMAGES)), "refresh-clears-stale-error");
  await act(THIRD, IMAGES, "继续", `已继续「${IMAGES}」。`, "stale-resume");

  const receipts = await Promise.all([
    invoke("complete_ops_flow_task", {
      id: images.id,
      version: images.version + 2,
    }),
    invoke("complete_ops_flow_task", { id: copy.id, version: copy.version }),
  ]);
  await click("刷新", "parallel-refresh");
  await wait(() => tasks(THIRD, SUMMARY).length, "parallel-shown");
  await check(
    receipts.flatMap((receipt) => receipt.created).length === 1 &&
      tasks(THIRD, SUMMARY).length === 1,
    "parallel-completions-create-one-summary",
  );
}

/** 完成和它的事件一起保存：事件写不进去时，任务仍是待处理。 */
async function completionRollsBack() {
  await mark("keep-uncompleted");
  await mark("failsave-ops_events");
  await click("标记完成", "complete-fails", task(FIRST, SUMMARY));
  await wait(() => alertText(task(FIRST, SUMMARY)), "complete-error");
  await check(
    status(FIRST, SUMMARY) === "待处理" &&
      !(await changed("uncompleted")).length,
    "failed-completion-rolls-back",
  );
  await snap("complete-failed", false);
  await mark("savesok-ops_events");
  await complete(FIRST, SUMMARY, "complete-again");
  await check(!alertText(present(FIRST())), "completed-after-failure");
}

async function readFailures() {
  await pick("schedule");
  const replayButton = button("回放样例");
  await mark("break-ops_events");
  await click("刷新", "refresh-fails");
  await wait(() => visible("刷新失败：") && visible(STALE), "refresh-failed");
  const actions = [...find("button", task(SECOND, SUMMARY)), replayButton];
  await check(
    status(SECOND, SUMMARY) === "待处理" &&
      actions.length === 5 &&
      actions.every((el) => el.getAttribute("aria-disabled") === "true") &&
      Boolean(button("刷新")),
    "failed-refresh-keeps-content-read-only",
  );
  await mark("keep-stale");
  for (const action of actions) await press(action);
  await check(
    !notice() && !(await changed("stale")).length,
    "stale-content-cannot-be-acted-on",
  );
  await views(
    "refresh-failed",
    small(() => find('[role="alert"]')[0]),
  );
  await nav("overview");
  await nav("ops-board");
  await click("流程任务", "flows-tab");
  await wait(() => visible("读取流程任务失败："), "first-read-failed");
  await check(
    !button("合成样例") && !button("刷新") && Boolean(button("重试")),
    "failed-read-offers-only-retry",
  );
  await views("read-failed");
  await click("重试", "retry-fails");
  await wait(
    () => visible("读取流程任务失败：") && button("重试"),
    "retry-failed",
  );
  await check(focused(button("重试")), "failed-retry-keeps-focus");
  await mark("heal-ops_events");
  await click("重试", "retry");
  await wait(() => SECOND() && button("刷新"), "retry-read");
  await check(
    !visible("读取流程任务失败：") &&
      document.activeElement !== document.body &&
      document.activeElement.contains(SECOND()),
    "retry-reads-and-keeps-focus-in-panel",
  );
}

/** 选品看板里只有人建的选品任务，流程任务不会混进来。 */
async function selectionUntouched(tag) {
  await click("选品任务", "selection-tab");
  await wait(() => region("任务看板"), "selection-board");
  const cards = await invoke("list_ops_board");
  await check(
    cards.length === 1 &&
      cards[0].input.value === KEYWORD &&
      cards[0].status === "pending" &&
      cards[0].hold === null &&
      find("h3", region("任务看板"))
        .map((el) => clean(el.textContent))
        .join() === KEYWORD,
    tag,
  );
}

// —— 第 3 阶段：分页、未保存的输入、键盘 ——

async function paging() {
  await seed("flows");
  await click("刷新", "flows-refresh");
  const total = (await allFlows()).length;
  await wait(() => visible(`第 1 页，共 ${total} 条流程。`), "first-page");
  await check(
    find('main li[id^="flow-task-"]').length === 60 &&
      !button("上一页") &&
      !batch(3, 1)(),
    "first-page-holds-30-flows",
  );
  await views("long-identifiers");
  await click("下一页", "next-page");
  await wait(
    () => visible(`第 2 页，共 ${total} 条流程。`) && button("刷新"),
    "second-page",
  );
  await pause(100);
  await check(
    focused(document.getElementById("flow-count")) &&
      !button("下一页") &&
      Boolean(button("上一页")),
    "second-page-takes-focus",
  );
  const [schedule, message] = events(batch(3, 1));
  await check(
    schedule.includes("定时·") &&
      schedule.endsWith("生成" + REVIEW) &&
      message.includes("外部消息·") &&
      message.endsWith("沿用已有任务" + REVIEW) &&
      tasks(batch(3, 1), REVIEW).length === 1,
    "two-sources-of-one-batch-share-a-task",
  );
  await views("two-sources", batch(3, 1));
  await click("上一页", "previous-page");
  await wait(() => visible(`第 1 页，共 ${total} 条流程。`), "back-to-first");
}

const DRAFT_REASON = "数据源报错";
async function draft(card, label, text) {
  const form = await openFailure(card, label);
  await selectOption(reason(form), DRAFT_REASON);
  fill(note(form), text);
}
/** 还没提交的失败说明仍在原来的任务里。 */
function drafted(card, label, text) {
  const form = present(task(card, label).querySelector("form"));
  return (
    note(form).value === text &&
    clean(reason(form).textContent) === DRAFT_REASON
  );
}
/** 数据库里这个任务的失败说明，没有失败时为 null。 */
async function failure(number, label) {
  const { tasks: saved } = (await allFlows()).find(
    ({ object }) => object.id === lotId(number),
  );
  const { hold, exception, holdNote } = saved.find((t) => t.label === label);
  return hold === "exception" && exception === "sourceError" ? holdNote : null;
}
const asks = (tag) =>
  wait(() => dialog()?.innerText.includes("有未保存的内容"), tag + "-asks");
async function answer(choice, tag) {
  await asks(tag);
  await click(choice, tag + "-answer", dialog());
  await wait(() => !dialog(), tag + "-closed");
}

async function unsavedDraft() {
  const card = lot(36);
  const kept = () => drafted(card, IMAGES, "合成的草稿");
  await mark("keep-draft");
  await draft(card, IMAGES, "合成的草稿");
  await click("刷新", "draft-refresh");
  await wait(() => button("刷新"), "draft-refreshed");
  await check(kept(), "draft-survives-refresh");

  await click("选品任务", "draft-tab");
  await asks("draft-tab");
  await views("unsaved");
  await answer("继续编辑", "draft-tab");
  await check(kept() && current("流程任务"), "tab-asks-before-leaving");
  await press(navButton("overview"));
  await asks("draft-page");
  await escapeKey();
  await wait(() => !dialog(), "draft-escape");
  await check(kept(), "page-asks-before-leaving");
  await click("下一页", "draft-next");
  await answer("继续编辑", "draft-next");
  await check(kept() && visible("第 1 页，"), "next-page-asks-before-leaving");
  await pick("schedule", 1);
  await click("回放样例", "draft-replay");
  await answer("继续编辑", "draft-replay");
  await check(kept(), "replay-asks-before-leaving");
  await click("回放样例", "draft-replay-again");
  await answer("放弃并离开", "draft-replay-again");
  await settled(REPEATED, "draft-replay-discarded");
  await check(
    !task(card, IMAGES).querySelector("form") && focused(button("回放样例")),
    "discard-returns-focus-to-the-trigger",
  );

  await draft(card, IMAGES, "合成的草稿");
  await press(navButton("overview"));
  await answer("放弃并离开", "draft-discard");
  await wait(
    () => navButton("overview").getAttribute("aria-current") === "page",
    "draft-left",
  );
  await check(
    !(await changed("draft")).length,
    "discarded-draft-writes-nothing",
  );
  await openFlows();
  await draft(card, IMAGES, "离开时保存");
  await click("选品任务", "draft-save");
  await answer("保存后离开", "draft-save");
  await wait(() => current("选品任务"), "draft-saved-and-left");
  await check(
    (await failure(36, IMAGES)) === "离开时保存",
    "save-then-leave-saves-the-draft",
  );
}

/** 界面审查报告过的几处，修复后在真实窗口里核对。 */
async function reviewedDrafts() {
  await openFlows();
  let written = await runs();
  await draft(lot(35), IMAGES, "第一份草稿");
  await draft(lot(34), COPY, "第二份草稿");
  await press(navButton("overview"));
  await answer("保存后离开", "two-drafts");
  await wait(
    () => navButton("overview")?.getAttribute("aria-current") === "page",
    "two-drafts-left",
    10000,
  );
  await check(
    (await failure(35, IMAGES)) === "第一份草稿" &&
      (await failure(34, COPY)) === "第二份草稿" &&
      (await runs()) === written + 2,
    "both-drafts-saved-before-leaving",
  );

  // 其中一份保存不了：停在原页，指出是哪一份，另一份已经保存。
  await openFlows();
  written = await runs();
  await draft(lot(31), IMAGES, "可以保存的草稿");
  await draft(lot(29), COPY, "api_key: x-api-key qa-synthetic");
  await click("选品任务", "refused-draft");
  await answer("保存后离开", "refused-draft");
  await wait(
    () => alertText(task(lot(29), COPY)) && tab("流程任务") && button("刷新"),
    "refused-draft-error",
  );
  await check(
    current("流程任务") &&
      alertText(task(lot(29), COPY)) ===
        unsaved(lot(29), COPY) + REFUSED_NOTE &&
      drafted(lot(29), COPY, "api_key: x-api-key qa-synthetic") &&
      task(lot(29), COPY).contains(document.activeElement) &&
      (await failure(29, COPY)) === null &&
      (await failure(31, IMAGES)) === "可以保存的草稿" &&
      (await runs()) === written + 1,
    "refused-draft-stays-and-is-named",
  );
  await check(
    seen(find('[role="alert"]', task(lot(29), COPY))[0]),
    "refused-draft-error-is-in-view",
  );
  await snap("refused-draft", false);
  await click(
    "取消",
    "refused-close",
    task(lot(29), COPY).querySelector("form"),
  );

  // 已经保存，但随后读取失败：留在原页说明情况。
  await openFlows();
  written = await runs();
  await draft(lot(33), IMAGES, "保存后读取失败");
  const send = window.fetch;
  window.fetch = async (url, options) => {
    const reply = await send(url, options);
    if (String(url).endsWith("/fail_ops_flow_task")) {
      window.fetch = send;
      await mark("break-ops_events");
    }
    return reply;
  };
  await click("选品任务", "unread");
  await answer("保存后离开", "unread");
  await wait(
    () => current("选品任务") || (tab("流程任务") && visible("刷新失败：")),
    "unread-settled",
  );
  await check(
    current("流程任务") && visible("刷新失败：") && visible(STALE),
    "saved-but-unread-stays-on-the-page",
  );
  await noticeFocus("unread");
  await check(
    notice() === `已记录「${IMAGES}」失败。` &&
      focused(document.getElementById("flow-notice")),
    "saved-but-unread-moves-focus-to-the-result",
  );
  await snap("saved-but-unread");
  await mark("heal-ops_events");
  await click("刷新", "unread-refresh");
  await wait(() => !visible("刷新失败："), "unread-refreshed");
  await check(
    status(lot(33), IMAGES) === "失败：" + DRAFT_REASON &&
      (await failure(33, IMAGES)) === "保存后读取失败" &&
      (await runs()) === written + 1,
    "saved-but-unread-is-saved-once",
  );

  // 内容过期时不能保存；刷新成功后，过期的提示也要消失。
  await draft(lot(32), IMAGES, "过期时填写");
  await mark("break-ops_events");
  await click("刷新", "expired-refresh");
  await wait(() => visible("刷新失败："), "expired");
  // 刷新失败的提示在页面顶部，表单里也要写明为什么不能保存。
  await check(
    visible(REFRESH_FIRST, task(lot(32), IMAGES)),
    "form-says-refresh-first",
  );
  await click("选品任务", "expired-leave");
  await answer("保存后离开", "expired-leave");
  await wait(() => visible(EXPIRED) && tab("流程任务"), "expired-message");
  await noticeFocus("expired");
  await check(
    current("流程任务") &&
      notice() === unsaved(lot(32), IMAGES) + EXPIRED &&
      focused(document.getElementById("flow-notice")) &&
      drafted(lot(32), IMAGES, "过期时填写"),
    "expired-content-cannot-be-saved",
  );
  await snap("expired-draft", false);
  await mark("heal-ops_events");
  await click("刷新", "expired-recover");
  await wait(() => !visible("刷新失败：") && button("刷新"), "expired-read");
  await check(
    !visible(EXPIRED) && drafted(lot(32), IMAGES, "过期时填写"),
    "refresh-clears-the-expired-message",
  );
  await click("确认失败", "expired-save", task(lot(32), IMAGES));
  await settled(`已记录「${IMAGES}」失败。`, "expired-saved");

  // 第 2 页：完成任务后流程排到第 1 页，同一条流程里没保存的草稿要先处理。
  const far = lot(5);
  const secondPage = "第二页的草稿";
  await click("下一页", "far-page");
  await wait(() => visible("第 2 页，"), "far-page-open");
  await draft(far, COPY, secondPage);
  await click("标记完成", "far-complete", task(far, IMAGES));
  await answer("继续编辑", "far-complete");
  await check(
    visible("第 2 页，") &&
      drafted(far, COPY, secondPage) &&
      status(far, IMAGES) === "待处理",
    "second-page-asks-before-moving-the-flow",
  );
  await snap("second-page-draft", false);
  await click("标记完成", "far-complete-again", task(far, IMAGES));
  await answer("保存后离开", "far-complete-again");
  await settled(`「${IMAGES}」已完成。`, "far-completed");
  await check(
    visible("第 1 页，") &&
      status(far, IMAGES) === "已完成" &&
      status(far, COPY) === "失败：" + DRAFT_REASON &&
      (await failure(5, COPY)) === secondPage,
    "second-page-draft-saved-then-completed",
  );
  await check(
    focused(task(far, IMAGES)) && seen(task(far, IMAGES)),
    "page-follows-a-task-from-the-second-page",
  );

  // 用鼠标完成最下面一条流程的任务：流程排到最前，页面跟过去，焦点在这个任务上。
  const low = lot(9);
  const rows = () => find('main li[id^="flow-task-"]');
  await check(low().contains(rows().at(-1)), "last-flow-is-at-the-bottom");
  await mouse(button("标记完成", task(low, IMAGES)), "low-complete");
  // 上一次的结果提示文字相同，先等这个任务自己变成已完成。
  await wait(() => status(low, IMAGES) === "已完成", "low-completed");
  await settled(`「${IMAGES}」已完成。`, "low-read");
  await check(low().contains(rows()[0]), "completed-flow-moves-to-the-top");
  await check(
    focused(task(low, IMAGES)) && seen(task(low, IMAGES)),
    "page-follows-the-completed-task",
  );
  await snap("completed-last-flow", false);
}

/**
 * 第一份没写入，第二份还没轮到保存。用鼠标离开时，WebKit 会把焦点还给第二份的说明框，
 * 这不代表用户在填写，页面仍要停在第一份上。
 */
async function refusedFirst() {
  const [refused, waiting] = [lot(28), lot(26)];
  const [bad, good] = ["api_key: x-api-key qa-synthetic", "还没轮到的草稿"];
  const written = await runs();
  await draft(refused, COPY, bad);
  await draft(waiting, IMAGES, good);
  await mouse(navButton("overview"), "refused-first-leave");
  await asks("refused-first");
  await mouse(button("保存后离开", dialog()), "refused-first-save");
  await wait(
    () => !dialog() && alertText(task(refused, COPY)) && button("刷新"),
    "refused-first-error",
  );
  await pause(500);
  await check(
    current("流程任务") &&
      alertText(task(refused, COPY)) ===
        unsaved(refused, COPY) + REFUSED_NOTE &&
      focused(task(refused, COPY)),
    "refused-first-draft-takes-focus",
  );
  await check(
    seen(find('[role="alert"]', task(refused, COPY))[0]),
    "refused-first-error-is-in-view",
  );
  await check(
    drafted(refused, COPY, bad) &&
      drafted(waiting, IMAGES, good) &&
      (await failure(28, COPY)) === null &&
      (await failure(26, IMAGES)) === null &&
      (await runs()) === written,
    "refused-first-keeps-both-drafts",
  );
  await snap("refused-first-draft", false);
  for (const [card, label] of [
    [refused, COPY],
    [waiting, IMAGES],
  ])
    await click("取消", "refused-first-close", task(card, label));
}

/** 64 字符的商品和店铺编号写进错误后也要换行，不能被卡片裁掉。 */
async function longNames() {
  const card = () =>
    find("main section").find((el) => visible("SAMPLE-LONG-STYLE-", el));
  const written = await runs();
  await draft(card, COPY, "api_key: x-api-key qa-synthetic");
  await click("确认失败", "long-name-save", task(card, COPY));
  await wait(
    () => alertText(task(card, COPY)) && button("刷新"),
    "long-name-error",
  );
  await check(
    alertText(task(card, COPY)) === unsaved(card, COPY) + REFUSED_NOTE &&
      (await runs()) === written,
    "long-name-error-says-which-flow",
  );
  await views("long-name-error", () => task(card, COPY));
  await click("取消", "long-name-close", task(card, COPY));
}

/**
 * 在最下面的任务写说明时，最上面的「标记完成」等不到写锁，约 5 秒后失败：
 * 错误留在最上面的任务里，说明框还在原处，焦点和输入都在，可以接着写。
 */
async function writingElsewhere() {
  const [top, low] = [lot(9), lot(10)];
  const open = find('main li[id^="flow-task-"]').filter((el) =>
    button("标记完成", el),
  );
  await check(
    open[0] === task(top, COPY) && open.at(-1) === task(low, COPY),
    "writing-tasks-are-at-both-ends",
  );
  const text = note(await openFailure(low, COPY));
  await mouse(text, "writing-note");
  await key("1");
  await key("6");
  await mark("keep-writing");
  await mark("hold-writes");
  await mouse(button("标记完成", task(top, COPY)), "writing-complete");
  await mouse(text, "writing-back");
  await key("8");
  await check(
    focused(text) &&
      text.value === "168" &&
      !button("标记完成", task(top, COPY)) &&
      !alertText(task(top, COPY)),
    "writing-while-the-completion-waits",
  );
  const place = () => text.getBoundingClientRect().top;
  const [before, scrolled] = [place(), scrollY];
  await wait(() => alertText(task(top, COPY)), "writing-error", 12000);
  await pause(500);
  const moved = Math.round(Math.abs(place() - before));
  await mark(
    `writing-note-moved-${moved}-page-scrolled-${Math.round(Math.abs(scrollY - scrolled))}`,
  );
  // 上方多出一行错误，WebKit 不会因此调整滚动位置，说明框最多下移这一行。
  await check(moved <= 40 && seen(text), "writing-note-stays-in-place");
  await key("0");
  await check(
    focused(text) && text.value === "1680",
    "writing-keeps-focus-and-text",
  );
  await snap("writing-elsewhere", false);
  await mark("release");
  await check(
    alertText(task(top, COPY)) === "暂时无法读写本机数据，请稍后重试。" &&
      status(top, COPY) === "待处理" &&
      !(await changed("writing")).length,
    "failed-completion-is-shown-on-its-own-task",
  );
  task(top, COPY).scrollIntoView({ block: "center" });
  await snap("writing-elsewhere-error", false);
  await click("取消", "writing-close", task(low, COPY));
}

/**
 * 两份草稿，第一份完整，第二份缺原因或说明，选「保存后离开」。第一份照常保存；
 * 页面停下来，焦点在第二份缺的那一项上，字段和错误都看得见。
 * 缺原因时，两份分别在页面最上面和最下面的任务里，用鼠标切换到其他页面。
 */
async function unfinishedDraft(first, label, second, missing) {
  const tag = "missing-" + missing;
  const saved = "先写好的草稿";
  const written = await runs();
  await openFlows();
  await draft(lot(first), label, saved);
  await openFailure(lot(second), COPY);
  const form = () => present(task(lot(second), COPY)).querySelector("form");
  if (missing === "reason") {
    fill(note(form()), "没有选原因的草稿");
    const open = find('main li[id^="flow-task-"]').filter((el) =>
      el.querySelector("form, button"),
    );
    await check(
      open[0] === task(lot(first), label) &&
        open.at(-1) === task(lot(second), COPY),
      tag + "-drafts-are-at-both-ends",
    );
    await mouse(navButton("overview"), tag + "-leave");
    await asks(tag);
    await mouse(button("保存后离开", dialog()), tag + "-save");
    await wait(() => !dialog(), tag + "-closed");
  } else {
    await selectOption(reason(form()), DRAFT_REASON);
    await click("选品任务", tag);
    await answer("保存后离开", tag);
  }
  const [blamed, message] =
    missing === "reason"
      ? [reason, "请选择失败原因。"]
      : [note, "请填写失败说明。"];
  await wait(
    () => form() && alertText(form()) === message && button("刷新"),
    tag + "-error",
  );
  await pause(500);
  await check(
    current("流程任务") &&
      focused(blamed(form())) &&
      blamed(form()).getAttribute("aria-invalid") === "true",
    tag + "-keeps-focus-on-the-unsaved-draft",
  );
  await check(
    seen(blamed(form())) && seen(find('[role="alert"]', form())[0]),
    tag + "-field-and-error-are-in-view",
  );
  await check(
    (await failure(first, label)) === saved &&
      status(lot(first), label) === "失败：" + DRAFT_REASON &&
      (await failure(second, COPY)) === null &&
      status(lot(second), COPY) === "待处理" &&
      (await runs()) === written + 1,
    tag + "-saves-only-the-complete-draft",
  );
  await snap(tag + "-draft", false);
  await click("取消", tag + "-close", form());
}

/** 只按 Tab，直到焦点落在目标上；每次停留的控件都应当完整地看得见。 */
let stops = 0;
const unseen = new Set();
async function tabTo(target, tag, step = "Tab") {
  for (let presses = 0; presses < 60; presses++) {
    if (focused(target())) return;
    await mark("key-" + step);
    await pause(60);
    const el = document.activeElement;
    if (el === document.body) continue;
    stops++;
    // 滚动到新的焦点可能还没结束。
    if (!seen(el)) await pause(300);
    if (seen(el)) continue;
    const { top, bottom } = el.getBoundingClientRect();
    unseen.add(
      `${nameOf(el) || clean(el.textContent)} ${Math.round(top)} ${Math.round(bottom)}`,
    );
  }
  stage = tag;
  throw Error("unreachable");
}
/** 用键盘打开下拉框，移到选项上，回车选中。 */
async function keySelect(target, text, tag) {
  await tabTo(target, tag);
  await key("Enter");
  await wait(() => find('[role="option"]').length, tag + "-open");
  await pause(300);
  const at = () => clean(document.activeElement.textContent);
  for (let presses = 0; presses < 8 && at() !== text; presses++)
    await key("Down");
  await key("Enter");
  await wait(() => clean(target()?.textContent) === text, tag + "-chosen");
}
/** 占住业务库，让焦点所在按钮的这次写入停在处理中：焦点不丢，再按回车没有作用，Tab 去后面的控件。 */
async function busyByKeyboard(tag) {
  const target = document.activeElement;
  await held(async () => {
    await key("Enter");
    await wait(
      () => target.getAttribute("aria-disabled") === "true",
      tag + "-busy",
      2000,
    );
    const kept = focused(target);
    await key("Enter");
    await key("Tab");
    const next = document.activeElement;
    await check(
      kept &&
        next !== document.body &&
        Boolean(
          target.compareDocumentPosition(next) &
          Node.DOCUMENT_POSITION_FOLLOWING,
        ),
      tag + "-keeps-focus-while-busy",
    );
    await key("ShiftTab");
  });
}

async function keyboardOnly() {
  await nav("overview");
  await size(true);
  await theme(true);
  navButton("overview").focus();
  await tabTo(() => navButton("ops-board"), "kb-nav");
  await key("Enter");
  await wait(() => region("任务类型"), "kb-board");
  await tabTo(() => tab("流程任务"), "kb-tab");
  await key("Enter");
  await wait(() => button("合成样例") && button("刷新"), "kb-flows");
  await check(focused(tab("流程任务")), "keyboard-switches-section");

  await tabTo(() => button("合成样例"), "kb-samples");
  await key("Enter");
  await wait(() => button("回放样例"), "kb-samples-open");
  await keySelect(() => field("样例"), SAMPLES.message, "kb-sample");
  await keySelect(() => field("对象版本"), "2", "kb-version");
  await tabTo(() => button("回放样例"), "kb-replay");
  const before = await state();
  await busyByKeyboard("replay");
  await settled("已生成 1 个任务。", "kb-replayed");
  const after = await state();
  await check(
    clean(document.activeElement.textContent) === "回放样例" &&
      after.events === before.events + 1 &&
      after.tasks === before.tasks + 1,
    "keyboard-replays-once",
  );
  await snap("keyboard-replay", false);

  const card = batch(2, 2);
  await tabTo(() => button("标记完成", task(card, REVIEW)), "kb-complete");
  await busyByKeyboard("complete");
  await settled(`「${REVIEW}」已完成。`, "kb-completed");
  await check(
    status(card, REVIEW) === "已完成" && focused(task(card, REVIEW)),
    "keyboard-completes-a-task",
  );

  // 往下第一个可以报告失败的任务，和它后面第一个可以取消的任务。
  const rows = find('main li[id^="flow-task-"]');
  const failing = rows.findIndex((el) => button("报告失败", el));
  const [failId, cancelId] = [
    rows[failing].id,
    rows.slice(failing + 1).find((el) => button("取消任务", el)).id,
  ];
  const title = (id) =>
    clean(document.getElementById(id).querySelector("h4").textContent);
  const failRow = () => document.getElementById(failId);
  const label = title(failId);
  await tabTo(() => button("报告失败", failRow()), "kb-fail");
  await key("Enter");
  const form = await wait(
    () => failRow().querySelector("form"),
    "kb-fail-form",
  );
  await check(focused(reason(form)), "keyboard-opens-failure-form");
  await keySelect(() => reason(form), "次数不足", "kb-reason");
  await tabTo(() => note(form), "kb-note");
  for (const digit of "168") await key(digit);
  await tabTo(() => button("确认失败", form), "kb-fail-save");
  await busyByKeyboard("fail");
  await settled(`已记录「${label}」失败。`, "kb-failed");
  await check(
    clean(failRow().innerText).includes("失败：次数不足 168") &&
      focused(failRow()),
    "keyboard-reports-a-failure",
  );
  await snap("keyboard-failure", false);

  const cancelRow = () => document.getElementById(cancelId);
  const cancelled = title(cancelId);
  const keep = () => button("保留", cancelRow());
  await tabTo(() => button("取消任务", cancelRow()), "kb-cancel");
  await key("Enter");
  await wait(() => focused(keep()), "kb-cancel-asks");
  await key("Enter");
  await check(
    focused(button("取消任务", cancelRow())),
    "keyboard-keeps-the-task",
  );
  await key("Enter");
  await wait(() => focused(keep()), "kb-cancel-asks-again");
  await tabTo(
    () => button("确认取消", cancelRow()),
    "kb-cancel-confirm",
    "ShiftTab",
  );
  await snap("keyboard-cancel", false);
  await busyByKeyboard("cancel");
  await settled(`已取消「${cancelled}」。`, "kb-cancelled");
  await check(
    clean(cancelRow().innerText).startsWith(cancelled + " 已取消") &&
      focused(cancelRow()),
    "keyboard-cancels-a-task",
  );
  await mark("tab-stops-" + stops, [...unseen].join("\n"));
  await check(!unseen.size, "focused-control-is-always-visible");
  await theme(false);
  await size(false);
}

// —— 第 4 到 6 阶段：未完成的事件 ——

async function interruptedEvent() {
  await openFlows();
  const card = batch(9, 1);
  await check(
    tasks(card, REVIEW).length === 1 &&
      status(card, REVIEW) === "待处理" &&
      events(card).length === 1 &&
      !visible("条未完成事件"),
    "interrupted-event-resumed-at-startup",
  );
  await consistent("interrupted");
  await snap("interrupted-event");
  await mark("keep-interrupted");
}

/** 任务写不进去：事件照样保存并说明原因，不会丢，也不会当成已完成。 */
async function blockedEvents() {
  await openFlows();
  await check(
    !(await changed("interrupted")).length &&
      tasks(batch(9, 1), REVIEW).length === 1,
    "second-restart-adds-nothing",
  );
  const before = await state();
  await check((await replay("schedule", 2)) === SAVED_ONLY, "event-saved-only");
  const card = batch(1, 2);
  const now = await state();
  await check(
    now.events === before.events + 1 &&
      now.tasks === before.tasks &&
      now.pending === 1 &&
      now.missing === 1 &&
      says(card, "未完成") &&
      says(card, "事件已保存，尚未处理。") &&
      says(card, "还没有生成任务。") &&
      focused(button("回放样例")),
    "saved-event-is-shown-as-unfinished",
  );
  await views(
    "unfinished-event",
    small(() => document.getElementById("flow-notice")),
  );
  await click("继续处理 1 条未完成事件", "resume-fails");
  await settled("还有 1 " + STUCK, "resume-failed");
  await check(
    focused(document.getElementById("flow-notice")) &&
      (await state()).pending === 1,
    "resume-says-what-is-left",
  );
  await snap("resume-failed");

  // 两个上游都完成，汇总写不进去：完成不撤销，等继续处理。
  const chain = lot(30);
  await complete(chain, IMAGES, "blocked-images");
  await act(
    chain,
    COPY,
    "标记完成",
    `「${COPY}」已完成，但后续任务还没有处理。请点「继续处理」。`,
    "blocked-copy",
  );
  await check(
    status(chain, COPY) === "已完成" &&
      !tasks(chain, SUMMARY).length &&
      says(chain, "上游任务已全部完成，这个任务尚未生成。") &&
      Boolean(button("继续处理 2 条未完成事件")),
    "completed-task-waits-for-its-summary",
  );
  await views("unfinished-summary", chain);

  // 未完成事件都在第 1 页，第 2 页也能看到总数并继续处理。
  await click("下一页", "pending-next");
  await wait(() => visible("第 2 页，"), "pending-second-page");
  await click("继续处理 2 条未完成事件", "pending-resume");
  await settled("还有 2 " + STUCK, "pending-resumed");
  const stuck = await state();
  await check(
    visible("第 1 页，") && stuck.pending === 2 && stuck.missing === 2,
    "every-page-counts-unfinished-events",
  );

  // 去掉触发器后点「继续处理」：不用重启，两个任务都补上，事件不变。
  await seed("start");
  await click("继续处理 2 条未完成事件", "resume");
  await settled("已处理 2 条未完成事件。", "resumed");
  const resumed = await state();
  await check(
    resumed.tasks === stuck.tasks + 2 &&
      resumed.events === stuck.events &&
      tasks(card, REVIEW).length === 1 &&
      status(card, REVIEW) === "待处理" &&
      !says(card, "未完成") &&
      tasks(chain, SUMMARY).length === 1 &&
      status(chain, SUMMARY) === "待处理" &&
      !says(chain, "未完成"),
    "resume-creates-the-waiting-tasks",
  );
  await check(
    focused(document.getElementById("flow-notice")) &&
      !find("main button").some((el) =>
        clean(el.textContent).startsWith("继续处理"),
      ),
    "resume-moves-focus-to-the-result",
  );
  await consistent("resumed");
  await views(
    "resumed",
    small(() => document.getElementById("flow-notice")),
  );
  chain().scrollIntoView({ block: "start" });
  await snap("resumed-tasks", false);

  // 再留一条未完成的事件，触发器在下次启动前删掉，由启动时补齐。
  await seed("stop");
  await check(
    (await replay("upstream", 2)) === SAVED_ONLY &&
      says(LEFT, "还没有生成任务。") &&
      (await state()).pending === 1,
    "event-saved-only-before-restart",
  );
}

async function unblockedEvents() {
  await openFlows();
  await check(
    tasks(LEFT, IMAGES).length === 1 &&
      tasks(LEFT, COPY).length === 1 &&
      tasks(batch(1, 2), REVIEW).length === 1 &&
      tasks(lot(30), SUMMARY).length === 1 &&
      !visible("条未完成事件"),
    "blocked-events-resumed-at-startup",
  );
  await consistent("unblocked");
  await snap("unblocked");
}

// —— 第 6 到 12 阶段：强制结束 ——

/** 由测试程序直接结束进程。 */
async function crash() {
  void mark("crash");
  await pause(15000);
  throw Error("still-running");
}

/** 强制结束后的第一次启动。返回结束之前、结束之后和现在的数据。 */
async function recovered(tag) {
  const [before, killed] = JSON.parse(await seed("killed"));
  await openFlows();
  await consistent(tag);
  const now = await state();
  await mark("killed-" + tag, JSON.stringify({ before, killed, now }));
  await check(
    !visible("条未完成事件") &&
      now.events === killed.events &&
      now.done === killed.done &&
      now.tasks >= killed.tasks,
    tag + "-keeps-everything-already-saved",
  );
  return { before, killed, now };
}

async function killWhileGenerating() {
  await pick("manual", 2, STORE_B);
  await seed("slow-dispatch");
  await seed("before");
  await click("回放样例", "slow-replay");
  await wait(async () => (await state()).pending === 1, "slow-event-saved");
  await snap("killed-while-generating");
  await crash();
}

async function killWhileRecovering() {
  const [before, killed] = JSON.parse(await seed("killed"));
  await mark("killed-while-generating", JSON.stringify({ before, killed }));
  await check(
    killed.pending === 1 &&
      killed.missing === 2 &&
      killed.events === before.events + 1 &&
      killed.tasks === before.tasks,
    "kill-left-an-event-without-tasks",
  );
  await wait(() => visible("正在连接本地工作区…"), "slow-recovery");
  await check((await state()).pending === 1, "recovery-is-still-running");
  await snap("killed-while-recovering");
  await seed("before");
  await crash();
}

async function killWhileCompleting() {
  const { killed, now } = await recovered("recovery-killed");
  await check(
    killed.pending === 1 &&
      now.tasks === killed.tasks + 2 &&
      tasks(CRASHED, IMAGES).length === 1 &&
      tasks(CRASHED, COPY).length === 1,
    "event-survives-two-kills",
  );
  await seed("slow-complete");
  await seed("before");
  const target = button("标记完成", task(CRASHED, IMAGES));
  await press(target);
  await wait(
    () => target.getAttribute("aria-disabled") === "true",
    "slow-complete",
  );
  await pause(500);
  await snap("killed-while-completing", false);
  await crash();
}

async function completionUndone() {
  const { before, killed, now } = await recovered("completion-killed");
  await check(
    [killed, now].every((state) =>
      ["events", "tasks", "done", "runs"].every(
        (name) => state[name] === before[name],
      ),
    ) && status(CRASHED, IMAGES) === "待处理",
    "half-done-completion-is-undone",
  );
  await complete(CRASHED, IMAGES, "crashed-images");
  await lastComplete(CRASHED, COPY, "crashed-copy");
  await check(
    tasks(CRASHED, SUMMARY).length === 1,
    "one-summary-after-three-kills",
  );
}

/** 强制结束之前已经确认保存的内容，都是任务编号：完成了的，和新生成的。 */
const done = new Set();
const created = new Set();
const noteConfirmed = () =>
  mark(
    "confirmed",
    JSON.stringify({ phase: PHASE, done: [...done], created: [...created] }),
  );
/** 投递一个样例以外的新事件，由产品函数处理。 */
const deliver = async (number) =>
  JSON.parse(await seed(`deliver-${PHASE}-${number}`)).created;

/**
 * 在界面上不停地回放样例和完成任务，做到第 turns 次时强制结束。同时不断有新的定款事件投递进来。
 * 每次把页面上新显示为已完成的任务和新出现的任务记下来，重启后核对。
 */
async function workUntilKilled(sample, version, turns, delay) {
  await pick(sample, version);
  const known = new Map(
    (await allFlows())
      .flatMap((entry) => entry.tasks)
      .map((entry) => [entry.id, entry.status]),
  );
  const noteShown = () => {
    for (const row of find('main li[id^="flow-task-"]')) {
      const id = row.id.slice("flow-task-".length);
      const shown = clean(
        row.querySelector("h4").nextElementSibling.textContent,
      );
      if (!known.has(id)) created.add(id);
      if (known.get(id) !== "done" && shown === "已完成") done.add(id);
    }
    return noteConfirmed();
  };
  await seed("before");
  for (let turn = 0; turn < turns + 20; turn++) {
    const open = find("main button").filter(
      (el) =>
        clean(el.textContent) === "标记完成" &&
        el.getAttribute("aria-disabled") !== "true",
    );
    if (turn === turns) setTimeout(() => mark("crash"), delay);
    (turn % 3 ? open.at(-1) : button("回放样例")).click();
    void deliver(turn);
    await pause(20);
    await wait(() => notice() && button("刷新"), "working");
    await noteShown();
  }
  throw Error("still-running");
}

/** 几十个完成、回放和新事件同时提交，接口确认保存了几个之后强制结束。 */
async function burstUntilKilled(saved) {
  const open = (await allFlows())
    .flatMap((entry) => entry.tasks)
    .filter((entry) => entry.status === "pending" && !entry.hold)
    .slice(0, 20);
  await seed("before");
  let killing = false;
  const confirmed = async (tasks) => {
    for (const id of tasks) created.add(id);
    if (killing || done.size < saved || !created.size) return;
    killing = true;
    await noteConfirmed();
    await mark("crash");
  };
  for (const [number, { id, version }] of open.entries()) {
    void invoke("complete_ops_flow_task", { id, version }).then((receipt) => {
      done.add(id);
      return confirmed(receipt.created);
    });
    void invoke("replay_ops_event_sample", {
      input: { sample: "schedule", storeId: null, objectVersion: "1" },
    });
    void deliver(number).then(confirmed);
  }
  await pause(20000);
  throw Error("still-running");
}

async function killedAtWork(tag) {
  const { before, killed } = await recovered(tag);
  await check(killed.done > before.done, tag + "-was-interrupted-at-work");
  // 结束之前界面或接口已经确认的，一个也不能少。
  const sure = JSON.parse(await seed("confirmed"));
  const saved = new Map(
    (await allFlows())
      .flatMap((entry) => entry.tasks)
      .map((entry) => [entry.id, entry.status]),
  );
  const lost = [
    ...sure.done.filter((id) => saved.get(id) !== "done"),
    ...sure.created.filter((id) => !saved.has(id)),
  ];
  await mark(
    "confirmed-" + tag,
    `done ${sure.done.length} of ${killed.done - before.done}, created ${sure.created.length} of ${killed.tasks - before.tasks}, lost ${lost.length}`,
  );
  await check(
    sure.phase === PHASE - 1 &&
      sure.done.length > 0 &&
      sure.created.length > 0 &&
      !lost.length &&
      killed.done - before.done >= sure.done.length &&
      killed.tasks - before.tasks >= sure.created.length,
    tag + "-keeps-everything-confirmed",
  );
}

// —— 第 13 阶段：备份与恢复 ——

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
async function backUp(tag) {
  await nav("data");
  await click("创建备份", tag);
  await wait(() => visible("备份已完成"), tag + "-done");
}
async function restore(tag) {
  await nav("data");
  await click("从备份恢复", tag);
  await wait(() => dialog()?.innerText.includes("确认恢复备份"), tag + "-asks");
  await snap(tag + "-confirm");
  await click("替换为此备份", tag + "-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    tag + "-done",
  );
}

async function backupAndRestore() {
  // 强制结束后直接备份由 s168left 单独核对，这里先完成一个任务，确认之后仍能写入。
  await press(button("标记完成", document.querySelector("main")));
  await settled("", "written-after-the-last-kill");
  chooseFiles();
  const content = async () =>
    JSON.stringify([await allFlows(), await invoke("list_ops_board")]);
  const saved = await content();
  await mark("keep-backup");
  await backUp("backup");
  await snap("backup-created");

  // 备份之后再改：完成一个流程任务，取消选品任务。
  await openFlows();
  const before = await state();
  await press(button("标记完成", document.querySelector("main")));
  await settled("", "changed-flow");
  const [{ id, version }] = await invoke("list_ops_board");
  await invoke("update_ops_task", { input: { id, version, action: "cancel" } });
  await check(
    (await state()).done === before.done + 1 && (await content()) !== saved,
    "changed-after-backup",
  );

  await restore("restore");
  await check(
    !(await changed("backup")).length && (await content()) === saved,
    "restore-brings-back-flow-and-selection-tasks",
  );
  await openFlows();
  await consistent("restored");
  await snap("restored-flows");
  await selectionUntouched("selection-task-kept-after-restore");
  await snap("restored-selection");

  // 备份里有一条没处理完的事件，恢复后自动接着处理。
  await seed("interrupted-again");
  await backUp("backup-pending");
  await check((await state()).pending === 1, "backup-holds-a-pending-event");
  await restore("restore-pending");
  await openFlows();
  await check(
    tasks(batch(10, 1), REVIEW).length === 1 && !visible("条未完成事件"),
    "pending-event-resumed-after-restore",
  );
  await consistent("restored-pending");

  // 每次恢复前都有一份安全备份，只留最近 3 份。
  await restore("restore-third");
  await restore("restore-fourth");
  await check((await seed("backups")) === "3", "three-safety-backups-kept");
  await openFlows();
  await consistent("end");
  await selectionUntouched("selection-task-kept-at-the-end");
}

const phases = {
  async 1() {
    await selectionFirst();
    await emptyFlows();
    await fourSamples();
    await traceable();
    await threeFlows();
    await consistent("first");
    await selectionUntouched("selection-board-has-no-flow-tasks");
    await snap("selection-board");
    await mark("keep-first");
  },
  async 2() {
    await openFlows();
    await check(
      !(await changed("first")).length &&
        [FIRST, SECOND, THIRD, batch(1, 1), batch(2, 1)].every((card) =>
          card(),
        ) &&
        status(FIRST, IMAGES) === "已完成",
      "restart-keeps-everything",
    );
    await failedCopy();
    await pausedAndCancelled();
    await changedElsewhere();
    await completionRollsBack();
    await readFailures();
    await consistent("failures");
  },
  async 3() {
    await openFlows();
    await paging();
    await unsavedDraft();
    await reviewedDrafts();
    await refusedFirst();
    await longNames();
    await writingElsewhere();
    await unfinishedDraft(9, COPY, 10, "reason");
    await size(true);
    await theme(true);
    await unfinishedDraft(27, IMAGES, 18, "note");
    await keyboardOnly();
    await consistent("drafts");
  },
  4: interruptedEvent,
  5: blockedEvents,
  async 6() {
    await unblockedEvents();
    await killWhileGenerating();
  },
  7: killWhileRecovering,
  8: killWhileCompleting,
  async 9() {
    await completionUndone();
    await workUntilKilled("upstream", 2, 7, 0);
  },
  async 10() {
    await killedAtWork("work-killed");
    await workUntilKilled("message", 1, 10, 8);
  },
  async 11() {
    await killedAtWork("work-killed-again");
    await burstUntilKilled(3);
  },
  async 12() {
    await killedAtWork("burst-killed");
    await burstUntilKilled(8);
  },
  async 13() {
    await killedAtWork("burst-killed-again");
    await snap("after-seven-kills");
    await backupAndRestore();
  },
};
run(phases[PHASE]);
