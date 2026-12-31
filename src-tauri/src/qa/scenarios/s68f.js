// phases: 9
// 定款（#68 第二阶段）：接上首批备货方案（#61）之后，从评分走到定款。种子 seed/s68f.rs 准备任务、候选、
// 证据、参数，和已经走到某一步的任务；主流程全部在页面上操作。
// 1 评分、结论、清单；没有方案时不能定款；测算并保存方案，定款区的数字和出处。
// 2 重启后定款，再核对数据库、看板、简化表和补货计划。
// 3 重启后都在；推荐换走法、参数变化之后提交被拒；定款之后再改参数和证据。
// 4 逐条拒绝：超上限、清单没完成、产品被排除、报告过期、计划发货日已过。
// 5 两个候选一个定款、一个待定再砍；Agent 经 MCP 请求定款。
// 6 方案页读取中和读取失败，写入失败，写入后刷新失败，重算期间重复点击，未保存时打开补货计划。
// 7 只用键盘从结论走到定款，长商品名。
// 8 保存还没有返回，就到右侧对话栏里输入。
// 9 备份与恢复。

const product = (number, name, english) => ({
  asin: "B0TEST" + String(number).padStart(4, "0"),
  name,
  english,
});
const MAT = product(1, "示例硅胶烘焙垫", "Sample silicone baking mat");
const CLIP = product(2, "示例食品密封夹", "Sample food bag clip");
const RACK = product(11, "示例锅铲架", "Sample spatula rest");
const BOX = product(21, "示例桌面收纳盒", "Sample desk organizer");
const BRUSH = product(22, "示例杯刷", "Sample cup brush");
const CLOTH = product(31, "示例抹布晾架", "Sample dish cloth rack");
const PAD = product(41, "示例防滑垫", "Sample non-slip mat");
const TRAY = product(42, "示例冰格", "Sample ice tray");
const LID = product(51, "示例保鲜盖", "Sample reusable lid");
const POT = product(52, "示例锅具隔热垫", "Sample pot holder");
const STRAW = product(53, "示例吸管刷", "Sample straw brush");
const LONG = product(
  61,
  "示例可折叠加厚多用途台面沥水收纳隔热防滑垫".repeat(3),
  "SampleUnbrokenProductName".repeat(6),
);
const LAMP = product(71, "示例台面灯座", "Sample lamp base");
const node = (value) => "类目节点：" + value;
const MAIN = node("123:456");
const WALK = node("210:211");
const REFUSE = node("220:221");
const PAST = node("230:231");
const PAIR = node("240:241");
const BUSY = node("250:251");
const KEYS = node("260:261");
const CHAT = node("270:271");

const SCORE = "综合评分";
const TEAM = "团队评审";
const VERDICT = "负责人结论";
const VETTING = "定款前排雷清单";
const HANDOFF = "定款交接";
const DIMENSIONS = [
  ["市场与 Top5", 20],
  ["需求与关键词", 15],
  ["竞争与进入", 15],
  ["产品与差异化", 20],
  ["经济性与现金流", 20],
  ["执行与合规", 10],
];
const POINTS = [18, 13, 13, 17, 17, 9];
const CHECKLIST = [
  "试发布观察 2–3 天",
  "至少 3 家供应商拿样",
  "砍价",
  "按样品和谈定的采购价重算利润",
  "人工查询 USPTO 商标与专利",
];
const UNAVAILABLE = "运营数据暂不可用，请稍后重试。";
// 造故障的触发器产生的是约束错误，提示和读取失败不同。
const SAVE_ERROR = "关联的记录不存在，或内容不符合要求。";
const UNREAD =
  "已保存，但刷新失败。点「刷新」重新读取，不用再次提交。下面是上次读取的内容。";
const WAITING = "正在处理当前输入，完成后可切换页面。";

const NO_PLAN = "还没有人保存过首批方案。";
const NOT_READY = "还不能定款：";
const PLAN_STALE = "首批方案已过期，原因见下方。";
const PLAN_BLOCKED = "首批方案有阻止项，原因见下方。";
const SAFETY = "所用参数已更新或失效：replenish_rule/safety_days";
const CAP = "23,500.00 CNY";
/** 打开页面之后又另存过方案：没看过新数字，不能直接定款。 */
const RESAVED =
  "首批方案已另存一份，请核对最新的方案后再定款。已重新读取，填写的内容还在。";
const CLOSED_PRODUCT = "该产品已定款，不能再保存首批方案。";
/** 定款区和补货计划页都要有的五个数字。 */
const FIGURES = [
  "总件数",
  "批次",
  "资金占用最高点",
  "资金上限",
  "单件完整成本",
];

/** 种子记下的日期、任务、租约和候选编号，见 seed/s68f.rs。 */
let lab;
const seed = async (step) => {
  lab = JSON.parse(await mark("seed-s68f-" + step));
};
/** 种子里的任务和它的第几个候选。 */
const ids = (name, index = 0) => ({
  taskId: lab.tasks[name].task,
  candidateId: lab.tasks[name].candidates[index],
});
/** 每张运营表的行数和版本号之和。 */
const counts = () => mark("seed-s68f-counts");
/** 库里这个任务的状态、交接记录、审计和保存过的方案。 */
const facts = async (name) => JSON.parse(await mark("seed-s68f-facts-" + name));
/** 与种子写入那天相差 offset 天的日期。 */
function day(offset) {
  const date = new Date(lab.today + "T00:00:00Z");
  date.setUTCDate(date.getUTCDate() + offset);
  return date.toISOString().slice(0, 10);
}

const count = async (table) => Number(await mark("count-" + table));
/** 与副本相比有变化的表。 */
async function changed(name) {
  const { lost, added } = JSON.parse(await mark("compare-" + name));
  return [...new Set([...lost, ...added])];
}
const same = (left, right) => JSON.stringify(left) === JSON.stringify(right);

/**
 * 断言。不通过时先留下截图和页面文字，本阶段其余步骤照常走完，最后一起判失败，
 * 这样一次运行就能看到全部问题。
 */
const failed = [];
async function verify(ok, tag, note = "") {
  if (await ok) return mark("ok-" + tag);
  failed.push(tag);
  await mark("shot-failed-" + tag);
  await mark("failed-" + tag, [note, document.body.innerText].join("\n---\n"));
}

/**
 * 已经写进结果的产品缺陷。出现时留下截图和说明，不判失败，好让其余步骤跑完。两个平台都是
 * absent- 时说明已经修好，应改成 verify。
 */
async function defect(present, tag, note = "") {
  if (!present) return mark("absent-" + tag);
  await mark("shot-defect-" + tag);
  await mark("defect-" + tag, note);
}

/**
 * 锁屏或窗口被挡住时 WebKit 不触发 requestAnimationFrame。半秒内没有触发才用定时器补上，
 * 并在日志里留下 frames-replaced；窗口可见时用的仍是浏览器自己的。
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

const pointAt = (el) => {
  const { left, top, width, height } = el.getBoundingClientRect();
  const point = [left + width / 2, top + height / 2].map(Math.round);
  return "mouse-" + point.join("-");
};
/** 用真实的鼠标点。点击时焦点在哪里由 WebView 决定，记在日志里。 */
async function mouse(el, tag) {
  // 刚换过焦点时，WebKit 过几十毫秒才把它滚进窗口，等滚完再找按钮的位置。
  await pause(100);
  el.scrollIntoView({ block: "center" });
  await pause(200);
  let at;
  const clicked = (event) => {
    if (event.isTrusted) at = document.activeElement.tagName;
  };
  el.addEventListener("click", clicked, { once: true });
  await mark(pointAt(el));
  await wait(() => at, tag + "-by-mouse", 5000);
  await mark(`${tag}-focus-on-${at}`);
  await pause(150);
}
const inView = (el) => {
  const { top, bottom } = el.getBoundingClientRect();
  return top >= 0 && bottom <= innerHeight;
};

const MATRIX = "各渠道淡旺季成本与利润";
const SCROLLS = "（窗口较窄时可左右滚动）";
/** 超出视口，或内容比自己的框还宽的元素。sr-only 只给读屏用，表格另外核对。 */
const overflowing = () =>
  find("*", dialog() ?? document.querySelector("main")).filter((el) => {
    const table = el.closest(".overflow-x-auto");
    if (el.closest(".sr-only") || (table && table !== el)) return false;
    const { left, right } = el.getBoundingClientRect();
    return (
      left < -1 ||
      right > innerWidth + 1 ||
      (!table &&
        el.tagName !== "INPUT" &&
        el.clientWidth > 0 &&
        el.scrollWidth > el.clientWidth + 1)
    );
  });
/** 要左右滚动才能看全的表格。写明了可以左右滚动的不算。 */
const cutOff = () =>
  find("main .overflow-x-auto").filter(
    (el) =>
      el.scrollWidth > el.clientWidth + 1 &&
      !nameOf(el).includes("可左右滚动") &&
      !(nameOf(el) === MATRIX && visible(SCROLLS)),
  );
/** 小窗口里被截掉右边的表格，记下差多少像素；measured 是在小窗口里量过几次表格。 */
const narrow = new Map();
let measured = 0;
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
 * 大窗口浅色和小窗口深色各一张，full 为真时两种窗口、两种主题四张。两种尺寸都核对整页没有
 * 横向溢出，按钮里的文字没有高出边框，大窗口里表格不用左右滚动。target 是要滚到的位置。
 */
async function views(name, target, full = false) {
  const found = new Set();
  for (const small of [false, true]) {
    await size(small);
    for (const dark of full ? [small, !small] : [small]) {
      await theme(dark);
      window.scrollTo(0, 0);
      target?.().scrollIntoView({ block: "start" });
      for (const [kind, list] of [
        ["wide", overflowing()],
        ["tall", spilling()],
      ])
        for (const el of list)
          found.add(
            `${innerWidth} ${kind} ${el.tagName} ${clean(el.innerText).slice(0, 80)}`,
          );
      for (const el of cutOff()) {
        const line = `${el.scrollWidth} > ${el.clientWidth}`;
        if (small) narrow.set(nameOf(el), line);
        else found.add(`${innerWidth} 表格 ${nameOf(el)} ${line}`);
      }
      if (small) measured += find("main .overflow-x-auto").length;
      const look = `${small ? "small" : "large"}-${dark ? "dark" : "light"}`;
      await snap(`${name}-${look}`, !target);
    }
  }
  await theme(false);
  await size(false);
  await verify(!found.size, "fits-" + name, [...found].join("\n"));
}

const options = () => find('[role="option"]');
/** 页面读完、可以操作时的下拉框。 */
const picker = (label, tag) =>
  wait(() => {
    const el = field(label);
    return el && !el.disabled && button("刷新") && el;
  }, tag);
async function expand(target, tag) {
  for (let attempt = 0; attempt < 2 && !options().length; attempt++) {
    target.focus();
    await pause(400);
    await key("Enter");
    await pause(400);
  }
  await wait(() => options().length, tag + "-options");
}
/** 在下拉框里选文字含有 part 的一项，已经选中时不动。 */
async function pick(label, part, tag) {
  const target = await picker(label, tag);
  if (target.textContent.includes(part)) return;
  await expand(target, tag);
  const option = await wait(
    () => options().find((el) => el.textContent.includes(part)),
    tag + "-option",
  );
  option.focus();
  await key("Enter");
  await wait(() => !options().length, tag + "-chosen");
}

/** 报告标题所在的一块：品名、阶段、结论、第几版、生成条件和提醒。 */
const head = () =>
  clean(document.getElementById("report-title")?.closest("section").innerText);
/** 页面已经读完，显示的是这个产品的第 no 版。 */
const showing = (item, no) =>
  Boolean(button("刷新")) &&
  head().startsWith(item.name) &&
  head().includes(item.asin) &&
  head().includes(`第 ${no} 版 ·`);
async function choose(task, item, tag) {
  // 已经在这一页时重新读，才有种子刚建的任务。
  if (navButton("ops-reports")?.getAttribute("aria-current") === "page")
    await refresh(tag + "-list");
  else await nav("ops-reports");
  await pick("选品任务", task + "（", tag + "-task");
  await pick("候选产品", item.asin, tag + "-item");
}
async function open(task, item, no, tag) {
  await choose(task, item, tag);
  await pick("版本", `第 ${no} 版 ·`, tag + "-version");
  await wait(() => showing(item, no), tag + "-shown");
}
async function refresh(tag) {
  await click("刷新", tag);
  await wait(() => button("刷新"), tag + "-read");
}
const card = (task, stage) => region(`操作：${task}（${stage}）`);
/** 看板上这张卡片现在的阶段。 */
async function boardShows(task, stage, tag) {
  await nav("ops-board");
  await wait(() => card(task, stage), tag);
  card(task, stage).scrollIntoView({ block: "center", inline: "center" });
  await verify(
    find('[role="group"]').filter((el) => nameOf(el).includes(task)).length ===
      1,
    tag,
  );
}

/** 一个数字的按钮。读屏名称是「name 显示的值：查看出处」，证据和计算没有值。 */
const figure = (name, scope) =>
  find("button[aria-label]", scope).find((el) => {
    const [label, rest] = el.getAttribute("aria-label").split("：查看出处");
    return rest === "" && (label === name || label.startsWith(name + " "));
  });
const shown = (name, scope) => clean(figure(name, scope)?.textContent);
/** 点开出处，核对里面写了 parts 的每一项，关上后焦点回到原来的数字。返回弹窗文字。 */
async function source(opener, tag, parts, picture = false) {
  const el = await wait(opener, tag + "-number");
  await press(el);
  await wait(
    () =>
      visible("出处：", dialog()) &&
      !visible("正在读取出处…", dialog()) &&
      !visible("读取出处失败", dialog()),
    tag + "-source",
  );
  const text = clean(dialog().innerText);
  if (picture) await views(tag);
  await click("关闭", tag + "-source-close", dialog());
  await wait(() => !dialog(), tag + "-source-closed");
  const missing = parts.filter((part) =>
    part instanceof RegExp ? !part.test(text) : !text.includes(part),
  );
  await verify(!missing.length, "source-" + tag, [...missing, text].join("\n"));
  await verify(focused(el), "focus-back-" + tag);
  return text;
}

const alertIn = (scope) => find('[role="alert"]', scope)[0];
/** 表单里的原因是这一句，而且焦点就在它上面，看得见。 */
const refused = (form, message) =>
  clean(alertIn(form)?.textContent) === message &&
  focused(alertIn(form)) &&
  inView(alertIn(form));

const scoreForm = () => region("给六个维度打分");
const scoreField = (index) => {
  const [name, full] = DIMENSIONS[index];
  return field(`${name} 得分（0–${full}）`, scoreForm());
};
const reasonField = (index) =>
  field(DIMENSIONS[index][0] + " 理由", scoreForm());
async function fillScores(scores, reason) {
  await wait(scoreForm, "score-form");
  for (const [index, score] of scores.entries()) {
    fill(scoreField(index), String(score));
    fill(reasonField(index), `${reason}：${DIMENSIONS[index][0]}`);
  }
}
async function score(scores, tag, reason = "按报告数字判断") {
  await press(
    await wait(() => button("评分") ?? button("重新评分"), tag + "-open"),
  );
  await fillScores(scores, reason);
  await click("保存评分", tag + "-save", scoreForm());
  const total = scores.reduce((sum, value) => sum + value, 0);
  await wait(
    () =>
      !scoreForm() &&
      button("刷新") &&
      button(`综合评分 ${total} 分：查看出处`, region(SCORE)),
    tag + "-saved",
  );
}

const reviewForm = () => region("给本版报告评分");
async function fillReview(name, rating, comment, tag) {
  await click("添加评分", tag + "-open", region(TEAM));
  await wait(reviewForm, tag + "-form");
  fill(field("评审人姓名（自填）", reviewForm()), name);
  await press(field(String(rating), reviewForm()));
  fill(field("意见（选填）", reviewForm()), comment);
}
const verdictForm = (item) => region(`「${item.name}」的结论`);
const OWNER = "我是负责人（本机还没有绑定负责人）";
async function openVerdict(item, tag) {
  await press(
    await wait(() => button("给出结论") ?? button("修改结论"), tag + "-open"),
  );
  return wait(() => verdictForm(item), tag + "-form");
}
const concluded = (item, choice, no) =>
  !verdictForm(item) &&
  Boolean(button("刷新")) &&
  visible(`${choice} · 针对第 ${no} 版 · 本机 · `, region(VERDICT));
/** 选结论、写理由并保存。confirm 为真时勾选「我是负责人」，选「砍」时在确认框里确认。 */
async function conclude(item, no, choice, reason, tag, confirm = false) {
  const form = await openVerdict(item, tag);
  await press(field(choice, form));
  fill(field("理由（必填）", form), reason);
  if (confirm) await press(field(OWNER, form));
  await click("保存结论", tag + "-save", form);
  if (choice === "砍") {
    await wait(
      () => visible(`确认砍掉「${item.name}」？`, dialog()),
      tag + "-ask",
    );
    await click("确认砍掉", tag + "-confirm", dialog());
  }
  await wait(() => concluded(item, choice, no), tag + "-saved");
}

const listed = (label, done) =>
  visible(`${done ? "✓ 已完成" : "○ 未完成"} · ${label}`, region(VETTING));
async function openItem(label, tag) {
  await click(`更新「${label}」`, tag + "-open", region(VETTING));
  return wait(() => region(label), tag + "-form");
}
async function complete(label, note, tag) {
  const form = await openItem(label, tag);
  await press(field("已完成", form));
  fill(field("备注", form), note);
  await click("保存", tag + "-save", form);
  await wait(
    () => !region(label) && button("刷新") && listed(label, true),
    tag + "-saved",
  );
}

/** 命令成功之后、页面收到之前先做一件事，只做一次。 */
function afterCommand(command, work) {
  const send = window.fetch;
  window.fetch = async (url, options) => {
    const reply = await send(url, options);
    if (String(url).split("/").pop() !== command) return reply;
    window.fetch = send;
    await work();
    return reply;
  };
}

/** 过渡动画没有结束时读到的样式不准，先结束它们。 */
function settle() {
  for (const animation of document.getAnimations())
    if (animation.effect?.getComputedTiming().endTime !== Infinity)
      animation.finish();
}
/** 焦点标识会改到的样式。 */
function lookOf(el) {
  settle();
  const style = getComputedStyle(el);
  return [
    style.outlineStyle,
    style.outlineWidth,
    style.boxShadow,
    style.borderTopColor,
    style.backgroundColor,
  ].join();
}
/** 元素所在的窗口和每层滚动框一起留给它的区域。 */
function areaOf(el) {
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
  return { top, left, bottom, right };
}
/** 元素露出来的比例，正中间被别的东西盖住时是 0。比窗口高的，占满半个窗口就算全露出来。 */
function shareInSight(el) {
  const { top, left, bottom, right } = areaOf(el);
  let box = el.getBoundingClientRect();
  // 浏览器按光标滚动，不按整个多行输入框，这里只看空输入框里光标所在的第一行。
  if (el.matches("textarea")) {
    const { paddingTop, lineHeight } = getComputedStyle(el);
    const line = parseFloat(paddingTop) + parseFloat(lineHeight);
    box = new DOMRect(box.left, box.top, box.width, Math.min(line, box.height));
  }
  const tall = Math.min(bottom, box.bottom) - Math.max(top, box.top);
  const wide = Math.min(right, box.right) - Math.max(left, box.left);
  if (tall <= 0 || wide <= 0) return 0;
  if (box.height > bottom - top)
    return Math.min(1, (2 * tall) / (bottom - top));
  const middle = document.elementFromPoint(
    box.left + box.width / 2,
    box.top + box.height / 2,
  );
  if (!middle || !(el.contains(middle) || middle.contains(el))) return 0;
  return (tall * wide) / (box.width * box.height);
}
/**
 * 只按 Tab，直到焦点落在目标上。经过的每个控件都要露出九成以上，并且和没有焦点时的样子不同。
 * 没有全露出来的另外记下比例。
 */
const [stops, unseen, unmarked] = [new Set(), new Set(), new Set()];
const partly = new Map();
/** 已记为缺陷、没有焦点框的单选按钮。 */
let ringless;
async function tabTo(target, tag, step = "Tab") {
  const title = (el) =>
    nameOf(el) ||
    clean(el.labels?.[0]?.textContent) ||
    clean(el.textContent).slice(0, 60);
  await wait(target, tag);
  for (let presses = 0; presses < 250; presses++) {
    if (focused(target())) return;
    const last = document.activeElement;
    const look = lookOf(last);
    await mark("key-" + step);
    await pause(60);
    const el = document.activeElement;
    // 保存后焦点会由脚本移到标题上，标题不是 Tab 能到的控件，不在这里比较。
    const left = el !== last && last.tabIndex >= 0 && last.isConnected;
    if (left && last !== ringless && lookOf(last) === look)
      unmarked.add(title(last));
    if (el === document.body) continue;
    stops.add(title(el));
    const share = shareInSight(el);
    if (share < 0.99) partly.set(title(el), `${(share * 100).toFixed(1)}%`);
    if (share < 0.9) unseen.add(title(el));
  }
  stage = tag;
  throw Error("unreachable");
}
/** 按 Tab 走到按钮再按回车。 */
async function enter(name, tag, scope) {
  await tabTo(() => button(name, scope?.()), tag);
  await key("Enter");
}
async function type(digits) {
  for (const digit of digits) await mark("key-" + digit);
  await pause(100);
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

/** 标题下面写的任务阶段。锁定说明里也有「定款」两个字，不能只找这个词。 */
const atStage = (item, stage) =>
  head().startsWith(`${item.name} US · ${item.asin} ${stage} `);
const handoff = () => region(HANDOFF);
/** 「定款」按钮。停用时用 aria-disabled，仍能获得焦点，所以不用 button() 找。 */
const finalizeButton = () =>
  find("button", handoff()).find((el) => clean(el.textContent) === "定款");
/** 定款区里 text 这句话下面的逐条说明。 */
const linesAfter = (text) => {
  const title = find("p", handoff()).find(
    (el) => clean(el.textContent) === text,
  );
  return title
    ? find("li", title.nextElementSibling).map((el) => clean(el.textContent))
    : [];
};
/** 还不能定款的原因。 */
const blockers = () => linesAfter(NOT_READY);
/** 首批方案自己的原因：过期的参数，或阻止项。 */
const planReasons = () => [
  ...linesAfter("方案已过期，需要重新测算："),
  ...linesAfter("方案不可定款："),
];

// —— 补货计划页 ——

const PLAN_PAGE = "ops-replenishment";
const pane = () => region("首批备货方案");
const planForm = () => region("首批方案输入");
const current = (id) => navButton(id)?.getAttribute("aria-current") === "page";
/** 已经打开这个产品的方案页，并且读完了。 */
const planTitle = () => clean(find("h2", pane())[0]?.textContent);
const planOpened = (item) =>
  current(PLAN_PAGE) &&
  Boolean(button("刷新", pane())) &&
  [item.name, item.english].includes(planTitle()) &&
  visible(item.asin + " · ", pane());
/** 指标卡里的数值和说明。 */
function planFigure(label) {
  const title = find("dt", pane()).find(
    (el) => clean(el.textContent) === label,
  );
  return title
    ? find("dd", title.parentElement).map((el) => clean(el.innerText))
    : [];
}
/** 「2026-01-01 08:00 · 本机保存」这一行。 */
const savedLine = (scope) =>
  find("p", scope)
    .map((el) => clean(el.innerText))
    .find((text) => /^\d{4}-\d{2}-\d{2} \d{2}:\d{2} · 本机保存$/.test(text));
/** 补货计划页上最近保存的方案。 */
function planOnPage() {
  const [peak, note = ""] = planFigure("资金占用最高点");
  const values = [
    planFigure("总件数")[0],
    planFigure("批次")[0],
    peak,
    note.match(/上限 ([\d,.]+ CNY)/)?.[1],
    planFigure("单件完整成本")[0],
  ];
  return [...values, savedLine(pane())];
}
/** 选品报告定款区里的同一组内容。 */
const planInReport = () => [
  ...FIGURES.map((name) => shown(name, handoff())),
  savedLine(handoff()),
];
const planNotice = () =>
  clean(find('[role="status"]', planForm())[0]?.innerText);
/** 点「试算」或「保存方案」，等到给出结论。 */
async function calculate(action, tag) {
  await click(action, tag, planForm());
  const start = action === "试算" ? "试算完成，" : "方案已保存，";
  await wait(() => planNotice().startsWith(start), tag + "-done");
  const end = action === "试算" ? "，尚未保存。" : "。";
  await verify(
    planNotice() === `${start}可定款。结果在下方${end}`,
    tag + "-verdict",
    planNotice(),
  );
}

// —— 页面外的改动，都走产品自己的命令 ——

/** 最新版报告，和页面读到的一样。 */
async function latest(name, index = 0) {
  const { taskId, candidateId } = ids(name, index);
  const board = await invoke("get_ops_report_overview", { taskId });
  const own = board.candidates.find((row) => row.candidateId === candidateId);
  return invoke("get_ops_report", { reportId: own.versions[0].id });
}
/** 参数换一个新版本，生效期不变。 */
async function setParam(table, key, value) {
  const [old] = (await invoke("list_ops_params"))
    .filter((param) => param.table === table && param.key === key)
    .sort((a, b) => b.version - a.version);
  const { id, version, effectiveFrom, effectiveTo, document } = old;
  const content = { kind: "number", value };
  const input = { id, version: version + 1, table, key, content };
  Object.assign(input, { effectiveFrom, effectiveTo, document });
  await invoke("save_ops_param", { input: { ...input, status: "active" } });
}
const BLANK = {
  orderUnits: null,
  productionDays: null,
  minimumOrder: null,
  depositShare: null,
  adCostUsd: null,
  sales: null,
};
/** 在页面外保存一份首批方案。 */
const savePlan = (name, index, options = {}) =>
  invoke("save_ops_first_batch", {
    candidateId: ids(name, index).candidateId,
    options: { ...BLANK, ...options },
  });
/** 在页面外勾上或取消清单的第一项。 */
async function tick(name, index, done) {
  const [item] = (await latest(name, index)).vetting;
  const { id, version, note } = item;
  await invoke("update_ops_vetting_item", {
    input: { id, version, done, note },
  });
}

// —— 定款 ——

const finalizeForm = (item) => region(`定款「${item.name}」`);
/** 对标竞品的勾选框，按样本排名。 */
const rivals = (item) =>
  find('input[type="checkbox"]', finalizeForm(item)).filter((el) =>
    /^第 \d+ 名 · B0TEST\d{4} · /.test(clean(el.labels[0]?.textContent)),
  );
const rivalAsin = (el) => clean(el.labels[0].textContent).split(" · ")[1];
const rivalReason = (item, asin) =>
  field(asin + " 入选理由", finalizeForm(item));
const reasonBox = (item) => field("定款理由（必填）", finalizeForm(item));
async function openFinalize(item, tag) {
  await click("定款", tag + "-open", handoff());
  await wait(() => finalizeForm(item) && rivals(item).length, tag + "-form");
}
const REASON = "六个维度都达标，首批资金在上限以内。";
async function fillFinalize(item, reason = REASON) {
  for (const el of rivals(item).slice(0, 3)) {
    if (!el.checked) await press(el);
    const asin = rivalAsin(el);
    fill(
      await wait(() => rivalReason(item, asin), "rival-reason"),
      `${asin} 的售价和销量接近`,
    );
  }
  fill(reasonBox(item), reason);
  const owner = field(OWNER, finalizeForm(item));
  if (!owner.checked) await press(owner);
}
/** 表单里勾了什么、填了什么。 */
const typed = (item) =>
  find("input, textarea", finalizeForm(item)).map((el) =>
    el.type === "checkbox" ? el.checked : el.value,
  );
const asking = (item) => visible(`确认定款「${item.name}」？`, dialog());
async function askFinalize(item, tag) {
  await click("提交定款", tag + "-submit", finalizeForm(item));
  await wait(() => asking(item), tag + "-ask");
}
async function submitFinalize(item, tag) {
  await askFinalize(item, tag);
  await click("确认定款", tag + "-confirm", dialog());
}
/** 已保存交接内容，表单收起，页面也重新读过。 */
const finalized = (item, no = 1) =>
  !finalizeForm(item) &&
  Boolean(button("刷新")) &&
  visible(`已定款 · 按第 ${no} 版 · 本机 · `, handoff());
async function finalizeNow(item, tag, reason) {
  await openFinalize(item, tag);
  await fillFinalize(item, reason);
  await submitFinalize(item, tag);
  await wait(() => finalized(item), tag + "-finalized");
}

/** 已填好的表单提交后被平台拒绝：写明原因，焦点在原因上，填的内容都在，库里什么都没有变。 */
async function refusedBy(item, message, tag) {
  const form = () => finalizeForm(item);
  const [before, rows] = [typed(item), await counts()];
  await mark("keep-" + tag);
  await submitFinalize(item, tag);
  await wait(
    () => alertIn(form()) && button("提交定款", form()),
    tag + "-answered",
  );
  await pause(200);
  await verify(
    refused(form(), message),
    tag + "-is-explained-and-focused",
    `${clean(alertIn(form()).textContent)}\n应为\n${message}`,
  );
  await verify(
    same(typed(item), before) && before.filter((value) => value).length === 8,
    tag + "-keeps-the-input",
  );
  const tables = await changed(tag);
  await verify(
    !tables.length && rows === (await counts()),
    tag + "-writes-nothing",
    tables.join("\n"),
  );
  await snap(tag, false);
}
/** 不经过页面时提交的定款内容，和页面按最新报告提交的一样。 */
async function finalizeInput(name, index) {
  const report = await latest(name, index);
  return {
    reportId: report.version.id,
    taskVersion: report.task.version,
    planCalculationId: report.handoff.plan?.calculationId ?? "",
    competitors: report.content.sample.competitors
      .slice(0, 3)
      .map(({ asin }) => ({ asin, reason: "售价接近" })),
    reason: "绕过页面提交。",
    ownerConfirmed: true,
  };
}
/** 绕过页面直接提交，平台也拒绝，什么都不写入。 */
async function refusedDirectly(name, index, message, tag) {
  const input = await finalizeInput(name, index);
  const rows = await counts();
  await mark("keep-direct-" + tag);
  const error = await invoke("finalize_ops_candidate", { input }).then(
    () => ({ message: "没有拒绝" }),
    (reason) => reason,
  );
  const tables = await changed("direct-" + tag);
  await verify(
    error.message === NOT_READY + message &&
      !tables.length &&
      rows === (await counts()),
    tag + "-is-refused-by-the-platform",
    [error.code, error.message, ...tables].join("\n"),
  );
}
/** 页面写明原因，「定款」停用：用鼠标点、按回车都不打开表单，焦点留在按钮上。 */
async function finalizeOff(item, reasons, tag) {
  const el = finalizeButton();
  await verify(
    same(blockers(), reasons) && el.getAttribute("aria-disabled") === "true",
    tag + "-is-listed",
    blockers().join("\n"),
  );
  await mouse(el, tag + "-off");
  el.focus();
  await key("Enter");
  await verify(
    !finalizeForm(item) && !dialog() && focused(el),
    tag + "-button-does-nothing",
  );
}
/** 提交被拒后点「刷新」：先确认放弃输入，重新读到的页面写明同一条原因。 */
async function refreshAfterRefusal(tag) {
  await click("刷新", tag + "-refresh");
  await wait(() => visible("有未保存的内容", dialog()), tag + "-unsaved");
  await click("放弃并离开", tag + "-discard", dialog());
  await wait(
    () => !dialog() && button("刷新") && !alertIn(handoff()),
    tag + "-read",
  );
}
/** 从现在起数 command 被调用了几次。 */
function countCalls(command) {
  const send = window.fetch;
  const calls = { total: 0 };
  window.fetch = (url, options) => {
    if (String(url).split("/").pop() === command) calls.total++;
    return send(url, options);
  };
  return calls;
}

// —— 第 1、2 阶段：从评分走到定款 ——

async function scoreToChecklist() {
  await seed("params");
  await seed("main");
  await open(MAIN, MAT, 1, "mat");
  await verify(
    same(blockers(), [
      "还没有给出「留」的结论。",
      "综合评分未通过：尚未综合评分。",
      NO_PLAN,
    ]),
    "handoff-lists-what-is-missing",
    blockers().join("\n"),
  );
  await score(POINTS, "mat-score");
  await conclude(MAT, 1, "留", "数字都达标，先按清单核对。", "mat-keep", true);
  await verify(
    same(blockers(), [
      "任务还没有进入排雷，请先给其余产品的最新版给出结论。",
      "排雷清单还有 5 项未完成。",
      NO_PLAN,
    ]),
    "handoff-waits-for-the-other-product",
    blockers().join("\n"),
  );
  await open(MAIN, CLIP, 1, "clip");
  await conclude(CLIP, 1, "砍", "同类太多，没有差异。", "clip-drop", true);
  await open(MAIN, MAT, 1, "vet");
  await verify(
    atStage(MAT, "排雷中") &&
      same(blockers(), ["排雷清单还有 5 项未完成。", NO_PLAN]),
    "handoff-counts-the-checklist",
    blockers().join("\n"),
  );
  for (const [index, label] of CHECKLIST.entries())
    await complete(
      label,
      `按第 1 版核对，合成记录 ${index + 1}`,
      "vet-" + index,
    );
  await verify(
    visible("已完成 5 / 5", region(VETTING)),
    "checklist-is-complete",
  );
}

/** 没有方案：页面写明，「定款」停用，平台也拒绝。再从这里去测算。 */
async function withoutPlan() {
  await verify(
    visible("还没有保存首批方案，请到「补货计划」测算并保存。", handoff()) &&
      visible("缺数据：" + NO_PLAN),
    "both-parts-say-there-is-no-plan",
  );
  await views("no-plan", handoff, true);
  await finalizeOff(MAT, [NO_PLAN], "no-plan");
  await refusedDirectly("main", 0, NO_PLAN, "no-plan");

  await mouse(button("去补货计划测算", handoff()), "go-plan");
  await wait(() => planOpened(MAT), "plan-open");
  await verify(
    focused(pane()) &&
      visible(`${MAT.asin} · ${MAIN} · 排雷中`, pane()) &&
      visible("还没有保存过方案。", pane()),
    "the-button-opens-this-product",
  );
  await snap("plan-empty");
}

/** 试算不写入，保存只多一条计算。返回页面上的方案。 */
async function tryAndSave() {
  const before = await count("ops_calculations");
  await calculate("试算", "trial");
  await verify(
    (await count("ops_calculations")) === before && !savedLine(pane()),
    "a-trial-is-not-saved",
  );
  await snap("plan-trial");
  await calculate("保存方案", "plan-save");
  const plan = planOnPage();
  await mark("plan-values", plan.join("\n"));
  await verify(
    (await count("ops_calculations")) === before + 1 &&
      plan.every(Boolean) &&
      plan[3] === CAP,
    "the-plan-is-saved-once",
    plan.join("\n"),
  );
  await views("plan-saved");
  return plan;
}

/** 定款区的数字与补货计划页一致，每个都点开看出处。 */
async function planInTheReport(plan) {
  await open(MAIN, MAT, 1, "back");
  await verify(
    same(planInReport(), plan),
    "the-report-shows-the-same-plan",
    [...planInReport(), "应为", ...plan].join("\n"),
  );
  await verify(
    !blockers().length &&
      !planReasons().length &&
      Boolean(button("定款", handoff())) &&
      Boolean(button("打开补货计划", handoff())),
    "the-product-can-be-finalized",
  );
  await verify(
    shown("首批方案单件完整成本") === plan[4],
    "the-cost-section-shows-the-same-cost",
    shown("首批方案单件完整成本"),
  );
  await views("plan-in-report", handoff, true);
  const { plan: raw } = (await latest("main")).handoff;
  const exact = [
    plan[0],
    plan[1],
    ...["peak", "cap", "completePerUnit"].map(
      (key) => `${raw[key].value} ${raw[key].unit}`,
    ),
  ];
  for (const [index, name] of FIGURES.entries())
    await source(
      () => figure(name, handoff()),
      "plan-figure-" + index,
      [
        `出处：首批备货方案 · ${name}`,
        exact[index],
        "平台计算（replenish.firstBatch，",
        `本机 · ${plan[5].split(" · ")[0]}`,
        "replenish_rule/funding_cap_cny 第 1 版",
        "replenish_rule/safety_days 第 1 版",
      ],
      index === 2,
    );
}

/**
 * 填错时焦点在出错的输入框上，只有这一项标为出错，原因写在它下面，读屏时一并读出。
 * 多选按一组标出，焦点在第一个选项。返回焦点所在的输入框。
 */
function wrongField(item, message) {
  const form = finalizeForm(item);
  const el = document.activeElement;
  const marked = [...(form?.querySelectorAll('[aria-invalid="true"]') ?? [])];
  const [blamed] = marked;
  if (marked.length !== 1 || !blamed.contains(el)) return null;
  if (!el.matches("input, textarea")) return null;
  const note = (blamed.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => id && document.getElementById(id))
    .find((found) => found && clean(found.textContent) === message);
  const below =
    note &&
    note.getBoundingClientRect().top >= blamed.getBoundingClientRect().top;
  return below && inView(el) && inView(note) ? el : null;
}

/** 逐项填写，每次都先提交一次没填完的表单，再在确认框里取消一次，最后定款。 */
async function finalizeByMouse(plan) {
  const form = () => finalizeForm(MAT);
  const rows = await counts();
  await mark("keep-form");
  await mouse(finalizeButton(), "finalize-open");
  await wait(() => form() && rivals(MAT).length, "finalize-form");
  await pause(200);
  await verify(focused(rivals(MAT)[0]), "the-form-takes-focus");
  const picked = rivals(MAT).slice(0, 3);
  const asins = picked.map(rivalAsin);
  const refusedAt = async (message, target, tag) => {
    await mouse(button("提交定款", form()), tag);
    await wait(() => wrongField(MAT, message), tag + "-wrong", 2000).catch(
      () => {},
    );
    const at = wrongField(MAT, message);
    await verify(
      Boolean(at) && !dialog() && (!target || at === target()),
      tag + "-is-explained-at-the-field",
      `${nameOf(document.activeElement)}\n应为\n${message}`,
    );
  };
  await refusedAt(
    "请选 3 到 7 个对标竞品，现在是 0 个。",
    () => rivals(MAT)[0],
    "finalize-empty",
  );
  await snap("finalize-empty", false);
  for (const [index, el] of picked.entries())
    await mouse(el, "finalize-rival-" + index);
  await refusedAt(
    `请填写 ${asins[0]} 的入选理由。`,
    () => rivalReason(MAT, asins[0]),
    "finalize-no-reason",
  );
  await snap("finalize-no-reason", false);
  for (const asin of asins)
    fill(rivalReason(MAT, asin), `${asin} 的售价和销量接近`);
  await refusedAt(
    "请填写定款理由。",
    () => reasonBox(MAT),
    "finalize-no-summary",
  );
  fill(reasonBox(MAT), REASON);
  await refusedAt(
    "请确认你是负责人，再提交定款。",
    () => field(OWNER, form()),
    "finalize-no-owner",
  );
  await mouse(field(OWNER, form()), "finalize-owner");
  await views("finalize-form", form, true);

  const filled = typed(MAT);
  await mouse(button("提交定款", form()), "finalize-submit");
  await wait(() => asking(MAT), "finalize-ask");
  await verify(
    focused(button("取消", dialog())) &&
      visible(
        `定款后，结论、清单和竞品名单都不能再改。首批方案的资金占用最高点是 ${plan[2]}，上限 ${plan[3]}。`,
        dialog(),
      ),
    "the-question-shows-the-peak-and-the-cap",
    clean(dialog().innerText),
  );
  await views("finalize-question", undefined, true);
  await escapeKey();
  await wait(() => !dialog(), "finalize-cancelled");
  await pause(200);
  const tables = await changed("form");
  await verify(
    focused(button("提交定款", form())) &&
      same(typed(MAT), filled) &&
      !tables.length &&
      rows === (await counts()),
    "cancelling-keeps-the-form-and-writes-nothing",
    tables.join("\n"),
  );
  await mouse(button("提交定款", form()), "finalize-again");
  await wait(() => asking(MAT), "finalize-ask-again");
  await mouse(button("确认定款", dialog()), "finalize-confirm");
  await wait(() => finalized(MAT), "finalize-done");
  return asins;
}

/** 页面、数据库、看板、简化表和补货计划在定款之后的样子。 */
async function afterFinalizing(plan, calculation, asins) {
  await wait(
    () => focused(document.getElementById("report-title")),
    "finalize-focus",
    2000,
  );
  await verify(
    atStage(MAT, "定款") &&
      visible("现在不能评分、评审和给结论：该产品已定款，不能再改。") &&
      visible(REASON, handoff()) &&
      asins.every((asin) =>
        visible(`入选理由：${asin} 的售价和销量接近`, handoff()),
      ) &&
      same(planInReport(), plan) &&
      !finalizeButton() &&
      !visible(NOT_READY, handoff()) &&
      !button("修改结论") &&
      !button("重新评分") &&
      !button("生成新版本") &&
      CHECKLIST.every((label) => !button(`更新「${label}」`)),
    "the-handoff-is-stored-and-the-report-is-locked",
  );
  await views("finalized", handoff, true);

  const { task, finalizations, audits, plans } = await facts("main");
  const [done, ...others] = finalizations;
  await verify(
    task.status === "finalized" &&
      task.by === "human:local" &&
      !others.length &&
      done.candidate === ids("main").candidateId &&
      done.report === (await latest("main")).version.id &&
      done.by === "human:local" &&
      done.reason === REASON &&
      same(
        done.competitors.map(({ asin, reason }) => [asin, reason]),
        asins.map((asin) => [asin, `${asin} 的售价和销量接近`]),
      ),
    "the-database-holds-one-finalization",
    JSON.stringify({ task, finalizations }, null, 1),
  );
  await verify(
    done.plan === calculation &&
      done.snapshot.calculationId === calculation &&
      plans.some(({ id, by }) => id === calculation && by === "human:local"),
    "the-finalization-refers-to-the-saved-plan",
    JSON.stringify({ calculation, plans }),
  );
  const move = audits.filter(
    ({ entity, detail }) =>
      entity === "ops_tasks" && detail?.after?.status === "finalized",
  );
  const made = audits.filter(({ entity }) => entity === "ops_finalizations");
  await verify(
    move.length === 1 &&
      move[0].by === "human:local" &&
      move[0].detail.before.status === "vetting" &&
      made.length === 1 &&
      made[0].by === "human:local" &&
      made[0].detail.planCalculationId === calculation,
    "both-audit-rows-name-the-local-operator",
    JSON.stringify([...move, ...made], null, 1),
  );

  await boardShows(MAIN, "定款", "the-board-shows-finalized");
  await snap("board-finalized", false);
  await open(MAIN, MAT, 1, "closed");
  await closedCost(plan, "cost-closed", true);

  // 列表不再有这个产品，从报告仍能打开它的方案，但不能再保存。
  await nav(PLAN_PAGE);
  await wait(() => button("刷新", pane()), "plan-list");
  await verify(
    visible("只列未淘汰、未定款的候选。", pane()) &&
      [MAT, CLIP].every(({ asin }) => !visible(asin, pane())),
    "finalized-products-leave-the-plan-list",
  );
  await snap("plan-list-finalized");
  await open(MAIN, MAT, 1, "closed-again");
  await planIsClosed(MAT, "main", "closed-plan");
  await views("closed-plan", pane);
}

/** 简化表里到岸成本的出处写明：任务已结束，这是最后保存的方案。 */
async function closedCost(plan, tag, picture = false) {
  await click("打开选品简化表", tag + "-shortlist");
  await wait(
    () => visible("市场与竞争硬门槛") && button("刷新"),
    tag + "-table",
  );
  const cell = () =>
    find("button[aria-label]").find((el) =>
      el.getAttribute("aria-label").startsWith(`${MAT.name} 淡季 到岸成本 `),
    );
  const text = await source(
    cell,
    tag,
    [
      "首批方案单件完整成本（含预计在库仓储费）",
      `${plan[0]}，分 ${plan[1]} · ${plan[5].split(" · ")[0]} 保存`,
      "任务已结束，这是最后保存的方案。",
      "查看方案出处",
    ],
    picture,
  );
  await verify(!text.includes("已过期"), tag + "-is-not-called-outdated", text);
}

/**
 * 从报告打开已定款产品的方案页：写明原因，只显示最后保存的方案，没有试算和保存。
 * 绕过页面直接保存也被拒，什么都不写入。
 */
async function planIsClosed(item, name, tag) {
  const plan = planInReport();
  await click("打开补货计划", tag + "-open", handoff());
  await wait(() => planOpened(item), tag + "-opened");
  await verify(
    !planForm() &&
      !button("试算", pane()) &&
      !button("保存方案", pane()) &&
      find("p", pane()).some(
        (el) => clean(el.textContent) === CLOSED_PRODUCT,
      ) &&
      visible("这是最后保存的方案，保存时没有阻止定款的问题。", pane()) &&
      same(planOnPage(), plan),
    tag + "-only-shows-the-last-plan",
    [...planOnPage(), "应为", ...plan].join("\n"),
  );
  const rows = await counts();
  await mark("keep-" + tag);
  const error = await savePlan(name, 0).then(
    () => ({ message: "没有拒绝" }),
    (reason) => reason,
  );
  const tables = await changed(tag);
  await verify(
    error.message === CLOSED_PRODUCT &&
      !tables.length &&
      rows === (await counts()),
    tag + "-cannot-be-saved",
    [error.code, error.message, ...tables].join("\n"),
  );
}

// —— 第 3 阶段：重启，走法和参数变化，定款之后再改 ——

/** 库里的交接内容和页面上的一致。 */
async function storedMatches(name, index, item, tag) {
  const candidate = ids(name, index).candidateId;
  const { finalizations } = await facts(name);
  const [done] = finalizations.filter((row) => row.candidate === candidate);
  const { snapshot, competitors, reason } = done;
  const digits = (text) => Number(text.replace(/[^\d.]/g, ""));
  const wanted = [
    snapshot.units,
    snapshot.batches,
    ...["peak", "cap", "completePerUnit"].map((key) =>
      Number(snapshot[key].value),
    ),
  ];
  const page = planInReport();
  await verify(
    finalized(item) &&
      // 小数超过四位时，页面只显示两位。
      wanted.every(
        (value, index) => Math.abs(digits(page[index]) - value) < 0.0051,
      ) &&
      visible(reason, handoff()) &&
      competitors.every(
        (row) =>
          visible(row.asin, handoff()) &&
          visible("入选理由：" + row.reason, handoff()),
      ) &&
      !visible("过期", handoff()),
    tag,
    [...page, "应为", ...wanted].join("\n"),
  );
}

async function afterRestart() {
  const tables = await changed("finalized");
  await verify(!tables.length, "restart-keeps-every-row", tables.join("\n"));
  await open(MAIN, MAT, 1, "restart");
  await verify(atStage(MAT, "定款"), "restart-keeps-the-stage", head());
  await storedMatches("main", 0, MAT, "restart-keeps-the-handoff");
  await snap("restarted", false);
}

const grouped = (value) => value.toLocaleString("en-US");
const routeOf = ({ units, batches }) =>
  `${grouped(units)} 件分 ${batches.length} 批（${batches
    .map(({ channel, units: part }) => `${channel} ${grouped(part)} 件`)
    .join("、")}）`;

/** 页面显示可以定款，但今天的推荐已经换了走法；同一张表单上再在页面外改参数。 */
async function routeAndParameterChange() {
  await seed("walk");
  await open(WALK, RACK, 1, "walk");
  const saved = planInReport();
  await verify(
    !blockers().length && Boolean(button("定款", handoff())),
    "the-page-allows-finalizing-before-the-recheck",
    blockers().join("\n"),
  );
  await openFinalize(RACK, "walk");
  await fillFinalize(RACK);
  const { candidateId } = ids("walk");
  const { plan, finalizable } = await invoke("preview_ops_first_batch", {
    candidateId,
    options: { ...BLANK, adCostUsd: "2.478" },
  });
  const route = routeOf(plan);
  await mark("walk-route", `${saved.join("\n")}\n今天的推荐\n${route}`);
  await verify(finalizable, "todays-recommendation-is-finalizable");
  await refusedBy(
    RACK,
    `${NOT_READY}首批方案按今天（${lab.today}）重新测算：推荐方案已变为 ${route}，请重新测算并保存。`,
    "route-changed",
  );
  await verify(
    same(planInReport(), saved),
    "the-saved-plan-is-still-shown",
    planInReport().join("\n"),
  );

  await setParam("replenish_rule", "safety_days", "6");
  await refusedBy(
    RACK,
    `${NOT_READY}首批方案已过期（${SAFETY}）。`,
    "parameter-changed",
  );
  await refreshAfterRefusal("parameter-changed");
  await verify(
    same(planReasons(), [SAFETY]),
    "the-plan-says-why-it-is-outdated",
    planReasons().join("\n"),
  );
  await finalizeOff(RACK, [PLAN_STALE], "outdated-plan");
  await refusedDirectly(
    "walk",
    0,
    `首批方案已过期（${SAFETY}）。`,
    "outdated-plan",
  );
  await views("outdated-plan", handoff, true);

  // 重新测算并保存之后可以定款。上次人工填的广告费要重新填。
  await click("打开补货计划", "walk-plan", handoff());
  await wait(() => planOpened(RACK), "walk-plan-open");
  await verify(
    visible("已过期，需要重新测算", pane()) && visible(SAFETY + "。", pane()),
    "the-plan-page-gives-the-same-reason",
  );
  await snap("outdated-plan-page");
  fill(field("单件广告费（USD）", planForm()), "2.478");
  await calculate("保存方案", "walk-save");
  const fresh = planOnPage();
  await open(WALK, RACK, 1, "walk-again");
  await verify(
    same(planInReport(), fresh) && !blockers().length,
    "the-report-follows-the-new-plan",
    [...planInReport(), ...blockers()].join("\n"),
  );
  await finalizeNow(RACK, "walk-again");
  await verify(
    (await facts("walk")).task.status === "finalized",
    "the-new-plan-can-be-finalized",
  );
}

/** 定款之后参数和证据都变了，交接记录、页面和简化表的说法不变。 */
async function changesAfterFinalizing() {
  const before = await facts("main");
  await seed("price");
  const { finalizations, task } = await facts("main");
  await verify(
    same([finalizations, task], [before.finalizations, before.task]),
    "later-changes-leave-the-record-alone",
  );
  await open(MAIN, MAT, 1, "later");
  await storedMatches("main", 0, MAT, "later-changes-leave-the-page-alone");
  await verify(
    !visible("数据或参数有变化") && !visible("已过期"),
    "a-finalized-report-is-not-called-outdated",
  );
  await views("finalized-after-changes", handoff);
  await closedCost(planInReport(), "cost-after-changes", true);
}

// —— 第 4 阶段：逐条拒绝 ——

/** 填好表单之后在页面外改动，再提交；被拒后刷新，页面写明原因并停用「定款」。 */
async function changedOutside(name, index, item, tag, change, wanted) {
  await open(REFUSE, item, 1, tag);
  // 上一条改回去的内容要重新读才看得到。
  await refresh(tag + "-reread");
  await verify(
    !blockers().length && Boolean(button("定款", handoff())),
    tag + "-starts-ready",
    blockers().join("\n"),
  );
  await openFinalize(item, tag);
  await fillFinalize(item);
  const text = (await change()) ?? wanted.full;
  await wanted.first?.();
  await refusedBy(item, NOT_READY + text, tag);
  await refreshAfterRefusal(tag);
  await finalizeOff(item, [wanted.shown ?? text], tag);
  await verify(
    same(planReasons(), wanted.plan?.(text) ?? []),
    tag + "-plan-reasons",
    planReasons().join("\n"),
  );
  await refusedDirectly(name, index, text, tag);
}

/** 资金超上限：在页面外另存一份 6,000 件的方案。 */
async function overCap() {
  await seed("refuse");
  let issues;
  await changedOutside(
    "refuse",
    0,
    BOX,
    "over-cap",
    async () => {
      const { plan } = await savePlan("refuse", 0, { orderUnits: 6000 });
      issues = plan.issues
        .filter(({ blocking }) => blocking)
        .map(({ message }) => message);
      await mark("over-cap-reasons", issues.join("\n"));
      return `首批方案有阻止项：${issues.join("；")}。`;
    },
    {
      shown: PLAN_BLOCKED,
      plan: () => issues,
      first: async () => {
        await refusedBy(BOX, RESAVED, "over-cap-resaved");
        await verify(
          shown("总件数", handoff()) === "6,000 件" &&
            same(blockers(), [PLAN_BLOCKED]) &&
            same(planReasons(), issues),
          "the-page-shows-the-plan-saved-elsewhere",
          [shown("总件数", handoff()), ...blockers()].join("\n"),
        );
      },
    },
  );
  await verify(
    issues.some((text) =>
      /^资金占用最高 [\d,.]+ 元，超过上限 23,500 元，超出 [\d,.]+ 元$/.test(
        text,
      ),
    ) && shown("总件数", handoff()) === "6,000 件",
    "over-cap-names-the-peak-the-cap-and-the-excess",
    issues.join("\n"),
  );
  await views("over-cap-listed", handoff, true);
  await savePlan("refuse", 0);
}
/** 清单没完成：第一项改回未完成。 */
async function unticked() {
  await changedOutside(
    "refuse",
    0,
    BOX,
    "unticked",
    () => tick("refuse", 0, false),
    { full: "排雷清单还有 1 项未完成。" },
  );
  await verify(
    listed(CHECKLIST[0], false) && visible("已完成 4 / 5", region(VETTING)),
    "the-checklist-shows-the-open-item",
  );
  await views("unticked-listed", handoff);
  await tick("refuse", 0, true);
}
/** 产品被排除：撤销 P1 风险的放行。 */
async function excluded() {
  await changedOutside(
    "refuse",
    0,
    BOX,
    "excluded",
    async () => {
      const { taskId, candidateId } = ids("refuse");
      const { rows } = await invoke("get_ops_shortlist", {
        taskId,
        asOf: lab.today,
        options: { channel: null, dailySales: null },
      });
      const row = rows.find(({ id }) => id === candidateId);
      const { id, version } = row.rules.risk.override;
      await invoke("revoke_ops_override", { input: { id, version } });
    },
    { full: "该产品已被风险规则排除，不能定款。" },
  );
  await verify(
    field("候选产品").textContent.includes("（已排除）") &&
      visible("这个产品已被风险规则排除，不能选「留」") &&
      find("main li").some((el) =>
        /^P1 .+：没有放行/.test(clean(el.innerText)),
      ),
    "the-page-says-which-risk-excludes-the-product",
    head(),
  );
  await snap("excluded-why");
  await views("excluded-listed", handoff);
}
/** 报告过期：同一任务另一个产品的评分证据变了，方案没有用到这项证据。 */
async function outdatedReport() {
  await changedOutside(
    "refuse",
    1,
    BRUSH,
    "outdated-report",
    async () => {
      await seed("rating");
    },
    { full: "数据或参数已变化，请先生成新版本。" },
  );
  await verify(
    visible("第 1 版生成之后，数据或参数有变化。"),
    "the-page-says-the-report-is-outdated",
  );
  await views("outdated-report-listed", handoff);
  const { task, finalizations } = await facts("refuse");
  await verify(
    task.status === "vetting" && !finalizations.length,
    "nothing-was-finalized-after-the-refusals",
    JSON.stringify({ task, finalizations }),
  );
}

/** 计划昨天发货，前天给的「留」，清单和方案都齐了。 */
async function shipDatePassed() {
  await seed("past");
  await open(PAST, CLOTH, 1, "past");
  const reason = "计划发货日已过，请按新的发货日生成新版本。";
  await finalizeOff(CLOTH, [reason], "past");
  await verify(
    head().includes(
      `计划发货日 ${day(-1)} 已过。选「留」和定款之前，要按新的发货日生成新版本。`,
    ) && !planReasons().length,
    "the-page-asks-for-a-new-ship-date",
    head(),
  );
  await refusedDirectly("past", 0, reason, "past");
  await snap("past-notice");
  await views("past-listed", handoff, true);
}

// —— 第 5 阶段：两个候选，Agent ——

async function finalizeOneOfTwo() {
  await seed("pair");
  await open(PAIR, TRAY, 1, "tray");
  await conclude(TRAY, 1, "待定", "等第二家供应商报价。", "tray-later", true);
  await open(PAIR, PAD, 1, "pad");
  await verify(
    atStage(PAD, "排雷中") && !blockers().length,
    "an-undecided-product-does-not-block",
    blockers().join("\n"),
  );
  const { version } = (await facts("pair")).task;
  await finalizeNow(PAD, "pad");
  const { task, finalizations, audits } = await facts("pair");
  await verify(
    atStage(PAD, "排雷中") &&
      task.status === "vetting" &&
      task.version === version &&
      finalizations.length === 1 &&
      !audits.some(({ detail }) => detail?.after?.status === "finalized"),
    "the-task-goes-on-while-one-product-is-undecided",
    JSON.stringify({ task, audits }, null, 1),
  );
  await storedMatches("pair", 0, PAD, "the-first-product-is-finalized");
  await verify(
    field("候选产品").textContent.includes("（已定款）"),
    "the-picker-marks-the-finalized-product",
  );
  await snap("pair-one-finalized", false);
  await boardShows(PAIR, "排雷中", "the-board-still-shows-vetting");
  await snap("pair-board-vetting", false);

  await nav(PLAN_PAGE);
  await wait(() => visible(TRAY.asin, pane()), "pair-list");
  await verify(
    !visible(PAD.asin, pane()),
    "the-plan-list-keeps-only-the-open-product",
  );
  await snap("pair-plan-list");
  await open(PAIR, PAD, 1, "pad-closed");
  await planIsClosed(PAD, "pair", "finalized-plan");
}

/** 本机 MCP 服务随应用启动，稍后才就绪。 */
const agentReady = () =>
  wait(
    async () => (await invoke("agent_overview")).service.kind === "running",
    "mcp-running",
  );
/** 登记过的 Agent 用真实的 MCP 请求把任务推进到定款，都要被拒绝。 */
async function agentCannotFinalize() {
  await agentReady();
  // 返回值里有令牌，不能写进备注或日志。
  await invoke("create_agent", {
    input: { name: "示例 Agent", client: "codex", permission: "read-submit" },
  });
  const tools = JSON.parse(await mark("seed-s68f-mcp-tools"));
  await mark("mcp-tool-names", tools.join("\n"));
  await verify(
    tools.includes("task_progress") &&
      !tools.some((name) => /final|定款/i.test(name)),
    "no-tool-can-finalize",
    tools.join("\n"),
  );

  // 排雷中的任务：Agent 领取不到，沿用原来的领取记录推进。
  const before = await facts("pair");
  const rows = await counts();
  const push = async (task) =>
    JSON.parse(await mark("seed-s68f-mcp-finalize-" + task));
  const vetting = await push(ids("pair").taskId);
  await verify(
    !vetting.claimed &&
      vetting.reply.ok === false &&
      same(await facts("pair"), before) &&
      rows === (await counts()),
    "an-agent-cannot-finalize-a-vetting-task",
    JSON.stringify(vetting, null, 1),
  );

  // 刚由这个 Agent 领取的新任务。
  const { id } = await invoke("create_ops_task", {
    input: {
      module: "selection",
      title: "",
      input: { source: "category", value: "245:246" },
      assignee: null,
      agent: null,
    },
  });
  const own = await push(id);
  const [card] = (await invoke("list_ops_board")).filter(
    (row) => row.id === id,
  );
  await verify(
    own.claimed &&
      own.reply.ok === false &&
      card.status === "screening" &&
      card.hold === null,
    "an-agent-cannot-finalize-its-own-task",
    JSON.stringify({ own, status: card.status }, null, 1),
  );

  const audit = (await invoke("agent_overview")).audit.filter(
    ({ tool }) => tool === "task_progress",
  );
  await mark("mcp-audit", JSON.stringify(audit, null, 1));
  await verify(
    audit.length === 2 &&
      audit.every(
        ({ agentName, result, reason }) =>
          agentName === "示例 Agent" && result !== "ok" && reason,
      ),
    "both-attempts-are-audited-with-the-caller",
  );
  await nav("ops-agents");
  const log = await wait(
    () => region("最近调用（最近 20 条）"),
    "mcp-audit-open",
  );
  await verify(
    find("tbody tr", log).filter((el) =>
      /示例 Agent task_progress (出错|拒绝)（/.test(clean(el.innerText)),
    ).length === 2,
    "the-agent-page-lists-both-attempts",
    clean(log.innerText),
  );
  log.scrollIntoView({ block: "start" });
  await snap("mcp-audit", false);
}

/** 剩下的待定产品改成「砍」，任务随之结束。 */
async function dropTheOther() {
  await open(PAIR, TRAY, 1, "tray-again");
  await conclude(TRAY, 1, "砍", "报价没有优势。", "tray-drop", true);
  const { task, finalizations, audits } = await facts("pair");
  await verify(
    atStage(TRAY, "定款") &&
      task.status === "finalized" &&
      task.by === "human:local" &&
      finalizations.length === 1 &&
      audits.filter(({ detail }) => detail?.after?.status === "finalized")
        .length === 1,
    "dropping-the-last-open-product-ends-the-task",
    JSON.stringify({ task, finalizations }, null, 1),
  );
  await verify(
    visible("任务已结束，没有保存首批方案。", handoff()) &&
      !button("去补货计划测算", handoff()) &&
      !visible(NO_PLAN),
    "an-ended-task-asks-for-no-new-plan",
    clean(handoff().innerText),
  );
  await snap("pair-ended");
  await boardShows(PAIR, "定款", "the-board-shows-the-ended-task");
  await snap("pair-board-ended", false);
}

// —— 第 6 阶段：读取中、失败、重复点击、未保存 ——

async function planPageStates() {
  await seed("busy");
  await open(BUSY, LID, 1, "lid");
  let early;
  await held(async () => {
    await click("打开补货计划", "plan-loading", handoff());
    await wait(
      () => visible("正在读取首批方案…", pane()),
      "plan-loading-shown",
      3000,
    );
    early = planTitle();
    await check(
      focused(pane()) && [LID.name, LID.english].includes(early),
      "the-title-is-there-while-the-plan-loads",
    );
    await snap("plan-loading");
  });
  await wait(() => planOpened(LID), "plan-loaded");
  await verify(
    planTitle() === early,
    "the-title-stays-the-same-once-the-plan-is-read",
    `${early}\n${planTitle()}`,
  );
  await open(BUSY, LID, 1, "lid-again");
  await mark("break-ops_candidates");
  await click("打开补货计划", "plan-failing", handoff());
  await wait(
    () => visible("读取首批方案失败：" + UNAVAILABLE, pane()),
    "plan-failed",
  );
  await verify(
    Boolean(alertIn(pane())) && !planForm(),
    "a-failed-read-is-explained",
  );
  await snap("plan-failed");
  await mark("heal-ops_candidates");
  await click("重试", "plan-retry", pane());
  await wait(() => planOpened(LID), "plan-read-again");
  await verify(focused(pane()), "retry-keeps-the-focus-in-the-page");
}

async function writeAndRefreshFailures() {
  const form = () => finalizeForm(LID);
  await open(BUSY, LID, 1, "lid-form");
  await openFinalize(LID, "lid");
  await fillFinalize(LID);
  const before = typed(LID);
  const rows = await count("ops_finalizations");
  await mark("failsave-ops_finalizations");
  await submitFinalize(LID, "lid-fails");
  await wait(
    () => alertIn(form()) && button("提交定款", form()),
    "lid-write-failed",
  );
  await pause(200);
  await verify(
    refused(form(), SAVE_ERROR) &&
      same(typed(LID), before) &&
      (await count("ops_finalizations")) === rows &&
      (await facts("busy")).task.status === "vetting",
    "a-failed-write-keeps-the-input",
    clean(alertIn(form()).textContent),
  );
  await views("write-failed", form);
  await mark("savesok-ops_finalizations");

  const calls = countCalls("finalize_ops_candidate");
  afterCommand("finalize_ops_candidate", () => mark("break-ops_reports"));
  await submitFinalize(LID, "lid-saves");
  await wait(() => visible(UNREAD), "lid-unread");
  await pause(200);
  const [alert] = find('main [role="alert"]');
  await verify(
    clean(alert.textContent) === UNREAD && focused(alert) && inView(alert),
    "a-failed-refresh-says-not-to-submit-again",
    clean(alert.textContent),
  );
  const el = finalizeButton();
  await verify(
    !form() && el.getAttribute("aria-disabled") === "true",
    "the-old-content-is-read-only",
  );
  await views("saved-but-unread");
  await mouse(el, "unread-finalize");
  el.focus();
  await key("Enter");
  await verify(
    !form() &&
      !dialog() &&
      calls.total === 1 &&
      (await count("ops_finalizations")) === rows + 1,
    "nothing-is-submitted-again",
    `${calls.total} 次提交`,
  );
  await mark("heal-ops_reports");
  await click("刷新", "lid-refresh");
  await wait(() => finalized(LID), "lid-read");
  await storedMatches("busy", 0, LID, "the-refresh-shows-the-finalization");
  await verify(
    calls.total === 1 && (await count("ops_finalizations")) === rows + 1,
    "one-submission-writes-one-row",
    `${calls.total} 次提交`,
  );
}

/** 平台重算要几秒。先占住业务库让它停在这一步，再放开，期间一直点。 */
async function repeatedClicks() {
  const form = () => finalizeForm(POT);
  await open(BUSY, POT, 1, "pot");
  await openFinalize(POT, "pot");
  await fillFinalize(POT);
  const rows = await count("ops_finalizations");
  const calls = countCalls("finalize_ops_candidate");
  const working = () =>
    find("button", form()).find((el) => clean(el.textContent) === "正在处理…");
  const pages = () => [
    ...document.querySelectorAll('button[data-tour^="nav-"]'),
  ];
  await askFinalize(POT, "pot");
  let [clicks, reopened] = [0, 0];
  const again = async () => {
    if (dialog()) {
      reopened++;
      button("确认定款", dialog())?.click();
    } else working()?.click();
    clicks++;
    await pause(60);
  };
  await held(async () => {
    // 双击是两个事件，中间页面有机会更新。
    const confirm = button("确认定款", dialog());
    confirm.click();
    await pause(0);
    confirm.click();
    await wait(() => working() && !dialog(), "pot-working", 2000);
    await check(
      pages().length > 5 &&
        pages().every((el) => el.disabled) &&
        find("button", handoff()).find(
          (el) => clean(el.textContent) === "打开补货计划",
        ).disabled &&
        find("button", form()).find((el) => clean(el.textContent) === "取消")
          .disabled &&
        visible(WAITING),
      "no-way-to-leave-while-the-platform-recomputes",
    );
    await snap("finalize-working", false);
    for (let round = 0; round < 5; round++) await again();
  });
  while (!finalized(POT) && clicks < 400) await again();
  await wait(() => finalized(POT), "pot-finalized");
  await mark("pot-clicks", `点了 ${clicks} 次，确认框又出现 ${reopened} 次`);
  await verify(
    clicks > 5 &&
      calls.total === 1 &&
      (await count("ops_finalizations")) === rows + 1,
    "repeated-clicks-submit-once",
    `${calls.total} 次提交`,
  );
  await defect(
    reopened > 0,
    "the-question-comes-back-while-working",
    `提交还没有返回时再点「正在处理…」，确认框又出现 ${reopened} 次`,
  );
  await storedMatches("busy", 1, POT, "repeated-clicks-store-one-handoff");
}

/** 有没保存的意见或评分时点「打开补货计划」：先问，取消后内容还在，保存后离开能到达。 */
async function leavingWithInput() {
  const asked = async (tag) => {
    await mouse(button("打开补货计划", handoff()), tag);
    await wait(
      () =>
        visible("有未保存的内容", dialog()) &&
        focused(button("继续编辑", dialog())),
      tag + "-asked",
    );
  };
  const stay = async (kept, table, tag) => {
    const rows = await count(table);
    await asked(tag);
    await views(tag);
    await click("继续编辑", tag + "-stay", dialog());
    await wait(() => !dialog(), tag + "-stayed");
    await verify(
      current("ops-reports") && kept() && (await count(table)) === rows,
      tag + "-cancel-keeps-the-input",
    );
    await asked(tag + "-again");
    await click("保存后离开", tag + "-save", dialog());
    await wait(() => planOpened(STRAW), tag + "-left");
    await verify(
      (await count(table)) === rows + 1,
      tag + "-saves-before-leaving",
    );
  };
  await open(BUSY, STRAW, 1, "straw");
  const comment = "写到一半的意见，先去看首批方案。";
  await fillReview("示例评审丙", 4, comment, "straw-review");
  await stay(
    () =>
      field("评审人姓名（自填）", reviewForm()).value === "示例评审丙" &&
      field("4", reviewForm()).checked &&
      field("意见（选填）", reviewForm()).value === comment,
    "ops_report_reviews",
    "leave-review",
  );
  await snap("left-for-the-plan");
  await open(BUSY, STRAW, 1, "straw-again");
  await verify(visible(comment, region(TEAM)), "the-review-was-saved");
  await click("重新评分", "straw-score");
  await wait(scoreForm, "straw-score-form");
  fill(scoreField(0), "19");
  await stay(
    () => scoreField(0).value === "19",
    "ops_calculations",
    "leave-score",
  );
  await open(BUSY, STRAW, 1, "straw-scored");
  await verify(
    Boolean(button("综合评分 88 分：查看出处", region(SCORE))),
    "the-score-was-saved",
  );
}

// —— 第 7 阶段：只用键盘，长商品名 ——

/** 只用键盘在下拉框里选文字含有 part 的一项。 */
async function pickByKeys(label, part, tag) {
  await picker(label, tag + "-ready");
  await tabTo(() => field(label), tag);
  await key("Enter");
  await wait(() => options().length, tag + "-options");
  await key("Home");
  for (let step = 0; step < options().length; step++) {
    if (document.activeElement.textContent.includes(part)) break;
    await key("Down");
  }
  await key("Enter");
  await wait(
    () => !options().length && picker(label, tag + "-chosen"),
    tag + "-closed",
  );
  await verify(field(label).textContent.includes(part), tag + "-is-chosen");
}

/** 从结论走到定款，只按键盘。评分只用键盘的操作见 s68.js。 */
async function keyboardOnly() {
  await seed("keys");
  await open(KEYS, LONG, 1, "keys");
  await score(POINTS, "keys-score");
  await size(true);
  await theme(true);
  field("选品任务").focus();
  await enter("结论", "kb-jump-verdict", () => region("跳转到"));
  await enter("给出结论", "kb-verdict");
  const verdict = () => verdictForm(LONG);
  await wait(() => focused(field("留", verdict())), "kb-verdict-form", 3000);
  await key("Space");
  await tabTo(() => field("理由（必填）", verdict()), "kb-verdict-reason");
  await mark("shot-kb-verdict-reason");
  await type("68");
  await tabTo(() => field(OWNER, verdict()), "kb-verdict-owner");
  await key("Space");
  await enter("保存结论", "kb-verdict-save", verdict);
  await wait(
    () => concluded(LONG, "留", 1) && focused(button("修改结论")),
    "kb-concluded",
  );
  await verify(atStage(LONG, "排雷中"), "keyboard-saves-the-verdict", head());
  await checklistByKeys();
  await views("long-no-plan", handoff);
  await size(true);
  await theme(true);

  await enter("去补货计划测算", "kb-plan", handoff);
  await wait(() => planOpened(LONG) && focused(pane()), "kb-plan-open");
  await enter("试算", "kb-trial", planForm);
  await wait(
    () => planNotice() === "试算完成，可定款。结果在下方，尚未保存。",
    "kb-tried",
  );
  await enter("保存方案", "kb-plan-save", planForm);
  await wait(
    () => planNotice() === "方案已保存，可定款。结果在下方。",
    "kb-plan-saved",
  );
  const plan = planOnPage();
  await verify(plan.every(Boolean), "keyboard-saves-the-plan");
  await views("long-plan");
  await size(true);
  await theme(true);

  // 页面不记得上次看的产品，回到选品报告要重新选。
  await tabTo(() => navButton("ops-reports"), "kb-back", "ShiftTab");
  await key("Enter");
  await wait(() => current("ops-reports"), "kb-reports");
  await pickByKeys("选品任务", KEYS + "（", "kb-task");
  await wait(() => showing(LONG, 1), "kb-shown");
  await verify(
    same(planInReport(), plan) && !blockers().length,
    "keyboard-returns-to-the-same-plan",
    [...planInReport(), ...blockers()].join("\n"),
  );
  await enter("定款交接", "kb-jump-handoff", () => region("跳转到"));
  await finalizeByKeys();
  await mark("tab-stops", [...stops].join("\n"));
  await mark(
    "partly-in-view",
    [...partly].map((line) => line.join(" ")).join("\n"),
  );
  await verify(
    !unseen.size,
    "keyboard-focus-stays-in-view",
    [...unseen].join("\n"),
  );
  await verify(
    !unmarked.size,
    "keyboard-focus-is-marked",
    [...unmarked].join("\n"),
  );
  await theme(false);
  await size(false);
}
/** 逐条勾完清单。 */
async function checklistByKeys() {
  for (const [index, label] of CHECKLIST.entries()) {
    await enter(`更新「${label}」`, "kb-vet-" + index);
    const item = () => region(label);
    await wait(() => focused(field("已完成", item())), "kb-vet-form", 3000);
    await key("Space");
    await tabTo(() => field("备注", item()), "kb-vet-note");
    await type("1");
    await enter("保存", "kb-vet-save", item);
    await wait(
      () =>
        !item() && listed(label, true) && focused(button(`更新「${label}」`)),
      "kb-vetted-" + index,
    );
  }
  await verify(
    visible("已完成 5 / 5", region(VETTING)) && same(blockers(), [NO_PLAN]),
    "keyboard-completes-the-checklist",
    blockers().join("\n"),
  );
}
async function finalizeByKeys() {
  const form = () => finalizeForm(LONG);
  await enter("定款", "kb-finalize", handoff);
  await wait(() => form() && focused(rivals(LONG)[0]), "kb-form", 3000);
  for (let index = 0; index < 3; index++) {
    await tabTo(() => rivals(LONG)[index], "kb-rival-" + index);
    await key("Space");
    const asin = rivalAsin(rivals(LONG)[index]);
    await tabTo(() => rivalReason(LONG, asin), "kb-rival-reason-" + index);
    await type("10" + index);
  }
  await tabTo(() => reasonBox(LONG), "kb-finalize-reason");
  await type("68");
  await tabTo(() => field(OWNER, form()), "kb-finalize-owner");
  await key("Space");
  await views("long-form", form, true);
  await size(true);
  await theme(true);
  await enter("提交定款", "kb-finalize-submit", form);
  await wait(
    () => asking(LONG) && focused(button("取消", dialog())),
    "kb-finalize-ask",
    3000,
  );
  await views("long-question");
  await size(true);
  await theme(true);
  await tabTo(() => button("确认定款", dialog()), "kb-finalize-confirm");
  await key("Enter");
  await wait(() => finalized(LONG), "kb-finalized");
  await wait(
    () => focused(document.getElementById("report-title")),
    "kb-finalized-focus",
    2000,
  );
  const { task, finalizations } = await facts("keys");
  await verify(
    task.status === "finalized" &&
      finalizations.length === 1 &&
      finalizations[0].reason === "68" &&
      same(
        finalizations[0].competitors.map(({ reason }) => reason),
        ["100", "101", "102"],
      ),
    "keyboard-finalizes",
    JSON.stringify({ task, finalizations }, null, 1),
  );
  await views("long-finalized", handoff, true);
}

// —— 第 8 阶段：右侧对话栏 ——

/** 填的是假密钥，模型服务是本机的回环程序，不联网。 */
const KEY = "qa-synthetic-key";
async function enableAi() {
  await nav("settings");
  await press(
    await wait(() => document.getElementById("ai-tab-deepseek"), "ai-tab"),
  );
  fill(document.getElementById("ai-key"), KEY);
  await click("保存 API Key", "ai-key");
  await wait(
    () =>
      visible("API Key 已保存到系统钥匙串。") && visible("共 1 个可用模型。"),
    "ai-key-saved",
  );
  const [enabled] = find("label")
    .filter((el) => clean(el.textContent).startsWith("启用 AI 服务"))
    .map((el) => el.control);
  if (!enabled.checked) await press(enabled);
  await press(
    await wait(
      () => button("保存并改用 DeepSeek") ?? button("保存设置"),
      "ai-enable",
    ),
  );
  await wait(
    () => visible("设置已保存。正在使用 DeepSeek · qa-model"),
    "ai-enabled",
  );
}
const chat = () => document.getElementById("chat-panel");
const panel = () => region("对话");
const box = () => field("消息", chat());
/** 页面和对话栏并排，不是盖在页面上。 */
const beside = () => matchMedia("(min-width: 80rem)").matches;
async function openChat() {
  // 总是显示滚动条的 macOS 上，1280 宽还不够并排。
  if (!beside()) {
    await mark("wide");
    await wait(beside, "wide-window");
    await pause(300);
  }
  await press(
    find("header button").find((el) => clean(el.textContent) === "对话"),
  );
  await wait(panel, "chat-panel-open");
  await click("新建对话", "chat-new", chat());
  await wait(() => visible("在下方输入第一条消息。", chat()), "chat-empty");
}
const DRAFT = "保存返回之前已经在这里输入";
/** begin 提交后不等返回，马上到对话栏里输入；ended 为真表示已经返回并重新读过。 */
async function chatKeepsFocus(tag, begin, ended) {
  await held(async () => {
    await begin();
    await wait(() => !dialog(), tag + "-sent", 2000);
    await pause(100);
    fill(box(), DRAFT);
    await check(!ended(), tag + "-has-not-returned");
  });
  await wait(ended, tag + "-returned");
  // 焦点最晚在返回后的下一帧移动，多等一会儿再看。
  await pause(500);
  await verify(
    beside() && focused(box()) && box().value === DRAFT,
    tag + "-leaves-the-chat-alone",
    `${nameOf(document.activeElement)} ${box().value}`,
  );
  fill(box(), "");
}
async function chatSide() {
  await enableAi();
  await seed("chat");
  await open(CHAT, LAMP, 1, "chat");
  await openChat();

  await press(await wait(() => button("评分"), "chat-score-open"));
  await fillScores(POINTS, "按报告数字判断");
  await chatKeepsFocus(
    "chat-score",
    () => click("保存评分", "chat-score-save", scoreForm()),
    () =>
      !scoreForm() &&
      button("刷新") &&
      button("综合评分 87 分：查看出处", region(SCORE)),
  );
  const verdict = await openVerdict(LAMP, "chat-verdict");
  await press(field("留", verdict));
  fill(field("理由（必填）", verdict), "数字都达标。");
  await press(field(OWNER, verdict));
  await chatKeepsFocus(
    "chat-verdict",
    () => click("保存结论", "chat-verdict-save", verdict),
    () => concluded(LAMP, "留", 1),
  );
  const item = await openItem(CHECKLIST[0], "chat-item");
  await press(field("已完成", item));
  fill(field("备注", item), "按第 1 版核对");
  await chatKeepsFocus(
    "chat-checklist",
    () => click("保存", "chat-item-save", item),
    () => !region(CHECKLIST[0]) && button("刷新") && listed(CHECKLIST[0], true),
  );
  await snap("chat-checklist", false);
  for (const [index, label] of CHECKLIST.entries())
    if (index) await complete(label, "按第 1 版核对", "chat-vet-" + index);
  await savePlan("chat", 0);
  await refresh("chat-plan");
  await verify(!blockers().length, "chat-ready", blockers().join("\n"));

  // 被拒绝时原因写在表单里，也不打断对话栏。
  await openFinalize(LAMP, "chat-finalize");
  await fillFinalize(LAMP);
  const before = typed(LAMP);
  await tick("chat", 0, false);
  const form = () => finalizeForm(LAMP);
  const submit = async () => {
    await askFinalize(LAMP, "chat-finalize");
    return () => click("确认定款", "chat-finalize-confirm", dialog());
  };
  const reason = NOT_READY + "排雷清单还有 1 项未完成。";
  await chatKeepsFocus(
    "chat-refused",
    await submit(),
    () => alertIn(form()) && button("提交定款", form()),
  );
  await verify(
    clean(alertIn(form()).textContent) === reason && same(typed(LAMP), before),
    "chat-refusal-is-written-in-the-form",
    clean(alertIn(form()).textContent),
  );
  await snap("chat-refused", false);
  await tick("chat", 0, true);
  await chatKeepsFocus("chat-finalize", await submit(), () => finalized(LAMP));
  await verify(
    (await facts("chat")).finalizations.length === 1,
    "chat-finalized-once",
  );
  await snap("chat-finalized", false);
  await theme(true);
  await snap("chat-finalized-dark", false);
  await theme(false);
}

// —— 第 9 阶段：备份与恢复 ——

async function backupAndRestore() {
  chooseFiles();
  await open(MAIN, MAT, 1, "backup");
  const page = document.querySelector("main").innerText;
  const [before, kept] = [await facts("main"), await facts("busy")];
  await mark("keep-backup");
  await nav("data");
  await click("创建备份", "backup-create");
  await wait(() => visible("备份已完成"), "backup-created");

  // 备份之后再给另一个产品定款，恢复后回到备份时的样子。
  await open(BUSY, STRAW, 1, "later");
  await finalizeNow(STRAW, "later");
  const later = await changed("backup");
  await verify(
    later.includes("ops_finalizations") &&
      (await facts("busy")).finalizations.length ===
        kept.finalizations.length + 1,
    "finalized-after-the-backup",
    later.join("\n"),
  );
  await nav("data");
  await click("从备份恢复", "restore-open");
  await wait(() => visible("确认恢复备份", dialog()), "restore-question");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await snap("restored");
  const left = await changed("backup");
  await verify(!left.length, "restore-brings-back-every-row", left.join("\n"));
  await open(MAIN, MAT, 1, "restored");
  await verify(
    document.querySelector("main").innerText === page &&
      same(await facts("main"), before),
    "the-restored-report-reads-the-same",
  );
  await storedMatches("main", 0, MAT, "restore-keeps-the-handoff");
  await views("restored-finalized", handoff);
  await open(BUSY, STRAW, 1, "restored-other");
  await verify(
    same(await facts("busy"), kept) &&
      !blockers().length &&
      Boolean(button("定款", handoff())),
    "the-later-finalization-is-gone",
    blockers().join("\n"),
  );
  await planPageLeftOpen();
}

/**
 * 方案页开着时，产品在别处定了款：保存被拒并写明原因，填的内容还在，什么都不写入。
 * 刷新后只供查看。
 */
async function planPageLeftOpen() {
  await click("打开补货计划", "left-open", handoff());
  await wait(() => planOpened(STRAW), "left-open-read");
  const plan = planOnPage();
  const cost = () => field("单件广告费（USD）", planForm());
  fill(cost(), "1.25");
  await invoke("finalize_ops_candidate", {
    input: await finalizeInput("busy", 2),
  });
  const rows = await counts();
  await mark("keep-left-open");
  await click("保存方案", "left-open-save", planForm());
  await wait(() => alertIn(planForm()), "left-open-answered");
  const tables = await changed("left-open");
  const reason = clean(alertIn(planForm()).textContent);
  await verify(
    reason === `保存失败：${CLOSED_PRODUCT}输入已保留。` &&
      cost().value === "1.25" &&
      !tables.length &&
      rows === (await counts()),
    "a-plan-page-left-open-cannot-save-after-finalizing",
    [reason, cost().value, ...tables].join("\n"),
  );
  alertIn(planForm()).scrollIntoView({ block: "center" });
  await snap("left-open", false);
  await click("刷新", "left-open-refresh", pane());
  await wait(() => planOpened(STRAW) && !planForm(), "left-open-closed");
  await verify(
    visible(CLOSED_PRODUCT, pane()) && same(planOnPage(), plan),
    "refreshing-it-leaves-only-the-last-plan",
    planOnPage().join("\n"),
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
      // 收起没做完的表单，后面的步骤才能离开这一页。
      const open = find("form button").find(
        (el) => clean(el.textContent) === "取消" && !el.disabled,
      );
      if (open) await press(open);
      await size(false);
      await theme(false);
    }
  }
  if (!first) return;
  stage = first[0];
  throw first[1];
}

const phases = [
  async () => {
    await scoreToChecklist();
    await withoutPlan();
    await planInTheReport(await tryAndSave());
    await mark("keep-ready");
  },
  async () => {
    await verify(!(await changed("ready")).length, "restart-keeps-the-plan");
    await open(MAIN, MAT, 1, "vetted");
    const plan = planInReport();
    const { calculationId } = (await latest("main")).handoff.plan;
    const asins = await finalizeByMouse(plan);
    await afterFinalizing(plan, calculationId, asins);
    await mark("keep-finalized");
  },
  () => each(afterRestart, routeAndParameterChange, changesAfterFinalizing),
  () => each(overCap, unticked, excluded, outdatedReport, shipDatePassed),
  () => each(finalizeOneOfTwo, agentCannotFinalize, dropTheOther),
  () =>
    each(
      planPageStates,
      writeAndRefreshFailures,
      repeatedClicks,
      leavingWithInput,
    ),
  keyboardOnly,
  chatSide,
  backupAndRestore,
];
run(async () => {
  if (PHASE > 1) await seed("state");
  await phases[PHASE - 1]();
  if (measured)
    await verify(
      !narrow.size,
      "tables-fit-at-900x600",
      [...narrow].map((line) => line.join(" ")).join("\n"),
    );
  stage = "failed-" + failed.length;
  if (failed.length) throw Error(failed[0]);
});
