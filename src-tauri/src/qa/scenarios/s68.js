// phases: 9
// 选品报告、综合评分与团队评审（#68）。种子只准备任务、候选、证据、参数和已确认的费率，
// 报告由任务进入待评审时自动生成，或在页面点「生成新版本」。
// 1 加载与空状态，自动生成报告，从看板打开，六部分、出处和另算的数字，内容相同不加版本。
// 2 评分填错和结论被拒时的焦点，六项评分、门禁、多人评分，没有绑定负责人时选「留」。
// 3 其余产品待定和砍，任务进入排雷中，逐条更新清单。
// 4 重启后都在；绑定负责人，确认新费率并一键重算，旧版逐字不变，两版对比，最晚发货日三种情形。
// 5 绑定的是别人、读不到钥匙串；评审中撤销放行、P2 判为「排除」时的阶段联动。
// 6 读取中，读取、刷新、保存失败与重试，保存期间重复点击，不抢焦点，数据变化和发货日已过。
// 7 没有报告、没有候选、缺数据、未计算、数据有误、门禁未通过、旺季没有报价、长名称、多版本和多候选。
// 8 只用键盘评审。
// 9 备份与恢复，恢复后把六部分的每个数字都点开看出处。

const product = (number, name) => ({
  asin: "B0TEST" + String(number).padStart(4, "0"),
  name,
});
const MAT = product(1, "示例硅胶烘焙垫");
const CLIP = product(2, "示例食品密封夹");
const RACK = product(3, "示例抹布晾架");
const PAD = product(11, "示例防滑垫");
const BOX = product(12, "示例桌面收纳盒");
const BRUSH = product(21, "示例杯刷");
const TRAY = product(22, "示例冰格");
const LAMP = product(31, "示例台面灯座");
const SPARSE = product(41, "示例缺数据样品");
const WAITING = product(42, "示例未放行样品");
const HUGE = product(43, "示例大市场样品");
const LONG = product(
  61,
  "示例可折叠加厚多用途台面沥水收纳隔热防滑垫".repeat(3),
);
const STRAW = product(81, "示例吸管刷");
const LID = product(91, "示例保鲜盖");
const POT = product(92, "示例锅具隔热垫");
const node = (value) => "类目节点：" + value;
const MAIN = node("123:456");
const RELEASE = node("200:201");
const JUDGE = node("300:301");
const ONLY = node("400:401");
const EARLY = node("500:501");
const EMPTY = node("510:511");
const STATES = node("600:601");
const WIDE = node("700:701");
const KEYS = node("800:801");
const FAIL = node("900:901");

const [PRODUCT, COST, COMPETITION, LIFECYCLE, IP, REVIEWS] = [
  "1. 产品基本情况",
  "2. 成本结构",
  "3. 需求与竞争",
  "4. 生命周期",
  "5. 专利与商标",
  "6. 评论分析",
];
const SCORE = "综合评分";
const GATES = "门禁 G1–G9";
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
const CHECKLIST = [
  "试发布观察 2–3 天",
  "至少 3 家供应商拿样",
  "砍价",
  "按样品和谈定的采购价重算利润",
  "人工查询 USPTO 商标与专利",
];
const RELEASED_RISK = "风险分级（P0/P1）";
const DB_ERROR = "运营数据操作失败，请重试。";
// 造故障的触发器产生的是约束错误，提示和读取失败不同。
const SAVE_ERROR = "关联的记录不存在，或内容不符合要求。";
const MEMBER = "本机不是绑定的负责人，不能给结论和定款。";
const LOCKED = "读不到负责人身份，请检查系统钥匙串后刷新。";
const NOT_LATEST = "这不是最新版，请在最新版上操作。";
const NO_BATCH = "尚未保存首批备货方案。";
const OLD_CONTENT = "下面是上次读取的内容。";
const EVIDENCE =
  /来源 sellersprite · asin_list 取数时间 \d{4}-\d{2}-\d{2} \d{2}:\d{2} 执行 Agent sample-agent · 电脑 sample-device · 消耗 1 次/;
const OFFER =
  /来源 1688 · price_1688_submit 取数时间 \d{4}-\d{2}-\d{2} \d{2}:\d{2} 执行 Agent sample-agent · 电脑 local · 消耗 0 次/;
const PARAM = /[a-z_A-Z.]+\/\S+ 第 \d+ 版（\d{4}-\d{2}-\d{2} 起/;
/** 出处里要有来源、工具、取数时间和 Agent，或者参数版本和生效日期。 */
const CITED = new RegExp(
  [EVIDENCE, OFFER, PARAM].map(({ source }) => source).join("|"),
);

/** 种子记下的日期、任务、租约和候选编号，见 seed/s68.rs。 */
let lab;
const seed = async (step) => {
  lab = JSON.parse(await mark("seed-s68-" + step));
};
const identity = (who) => mark("seed-s68-identity-" + who);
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
/**
 * 同一份填错的表单连续提交多次，真实鼠标和回车各一半。每次提交前焦点都在别处，提交后一秒内
 * 都要回到 wrong，而且整个看得见。只看一次会漏掉时有时无的情况。from 是按回车的位置。
 */
async function errorFocus(name, form, submit, from, wrong) {
  const rounds = 12;
  const right = () => focused(wrong()) && inView(wrong());
  let moved = 0;
  for (let round = 0; round < rounds; round++) {
    from().focus();
    await pause(100);
    if (round % 2) await key("Enter");
    else await mouse(button(submit, form()), name + "-submit");
    for (let tries = 0; tries < 10 && !right(); tries++) await pause(100);
    if (right()) moved++;
  }
  await mark(`focus-${name}-${moved}-of-${rounds}`);
  await verify(moved === rounds, "error-focused-" + name);
}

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
/** 要左右滚动才能看全的表格。渠道多于两个时，成本表写明了可以左右滚动，不算。 */
const cutOff = () =>
  find("main .overflow-x-auto").filter(
    (el) =>
      el.scrollWidth > el.clientWidth + 1 &&
      !(nameOf(el) === MATRIX && visible(SCROLLS)),
  );
/** 小窗口里被截掉右边的表格，记下最多差多少像素。 */
const narrow = new Map();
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
  if (navButton("ops-reports")?.getAttribute("aria-current") !== "page")
    await nav("ops-reports");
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

const gates = () =>
  find("li button", region(GATES)).map((el) =>
    el.getAttribute("aria-label").replace("：查看依据", ""),
  );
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
async function review(name, rating, comment, tag) {
  await fillReview(name, rating, comment, tag);
  await click("保存", tag + "-save", reviewForm());
  await wait(
    () => !reviewForm() && button("刷新") && visible(name, region(TEAM)),
    tag + "-saved",
  );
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

/** 打开生成表单。values 的键是字段名，不写的保持页面带出的值。 */
async function generateForm(values, tag) {
  await click("生成新版本", tag + "-open");
  const form = await wait(() => region("生成新版本"), tag + "-form");
  for (const [label, value] of Object.entries(values))
    fill(field(label, form), value);
  return form;
}
async function generate(item, no, values, tag) {
  const form = await generateForm(values, tag);
  await click("生成", tag + "-save", form);
  await wait(
    () => visible(`已生成第 ${no} 版。`) && showing(item, no),
    tag + "-saved",
  );
}
const SHIP = "计划发货日期";
const PEAK = "旺季开始日期";

/** 平台保存的各版，从第 1 版排起。name 和 index 指种子里的任务和第几个候选。 */
async function versions(name, index = 0) {
  const { task, candidates } = lab.tasks[name];
  const overview = await invoke("get_ops_report_overview", { taskId: task });
  const { versions: list } = overview.candidates.find(
    (row) => row.candidateId === candidates[index],
  );
  const reports = await Promise.all(
    list.map(({ id }) => invoke("get_ops_report", { reportId: id })),
  );
  return reports.reverse();
}
const sections = () =>
  document.querySelector('[data-testid="report-sections"]').innerText;

/** 本轮不定款，只核对页面写明的原因。#61 接入后从这里接着写。 */
const blockers = () =>
  find("li", region(HANDOFF)).map((el) => clean(el.textContent));
async function notReady(reasons, tag) {
  await verify(
    same(blockers(), reasons) &&
      visible("还不能定款：", region(HANDOFF)) &&
      !button("定款", region(HANDOFF)),
    tag,
    blockers().join("\n"),
  );
}

// 以下按 docs/selection-report.md 的口径另算一遍，只用种子里的原始数据，不用平台返回的数字。

/** 界面上的数和另算的相差不超过显示精度的一半。 */
const near = (text, wanted, digits) =>
  Math.abs(parseFloat(text.replace(/[≈,+]/g, "")) - wanted) <=
  0.5 * 10 ** -digits + 1e-9;
/**
 * 单件费用。售价 12.39 USD，采购价 7.99 CNY 加装箱贴标 0.70 CNY，每件头程按箱重 2 kg 除以
 * 10 件乘单价，佣金 15%，汇率 7。
 */
function unit({ rate, fee, price = 12.39, buy = 8.69, fx = 7 }) {
  const freight = (2 / 10) * rate;
  const landed = (buy + freight) / fx;
  const commission = price * 0.15;
  const breakEven = landed + fee + commission;
  const gross = price - breakEven;
  return { freight, landed, breakEven, gross, margin: gross / price, price };
}
/** 到仓后在库 10 天的仓储费和资金占用。月费 1–9 月 0.78、10–12 月 2.40 USD/ft³。 */
function holding(arrival, landed) {
  const volume = (18 * 12 * 2) / (2.54 ** 3 * 1728);
  let [months, storage] = [0, 0];
  for (let offset = arrival; offset < arrival + 10; offset++) {
    const [year, month] = day(offset).split("-").map(Number);
    const share = 1 / new Date(Date.UTC(year, month, 0)).getUTCDate();
    months += share;
    storage += share * (month < 10 ? 0.78 : 2.4);
  }
  return volume * storage + landed * 0.02 * months;
}
/** 三档情景：进入 Top5 的目标月销量乘 0.7、1.05、1.3，基准和七项同时冲击。 */
function scenarios(ship, rate, fee) {
  const base = unit({ rate, fee });
  const extra = holding(ship + 2, base.landed);
  const hit = unit({
    rate: rate * 1.2,
    fee,
    price: 12.39 * 0.95,
    buy: 8.69 * 1.1,
    fx: 7 * 0.97,
  });
  const rows = [
    ["基准", base, base.gross - 1 - 0.01 - extra, 1],
    ["七项同时冲击", hit, hit.gross - 1.2 - 0.03 - extra, 0.7],
  ];
  // 第 5 名的月销量。
  const fifth = 1000 - 9 * 4;
  return [
    ["保守", 0.7],
    ["目标", 1.05],
    ["上行", 1.3],
  ].flatMap(([tier, factor]) => {
    const units = fifth * factor;
    return [
      [`${tier} 月销量`, units, 1],
      ...rows.flatMap(([name, { price }, profit, kept]) => [
        [`${tier} ${name} 单件利润`, profit, 4],
        [`${tier} ${name} 净利率`, (profit / price) * 100, 1],
        [`${tier} ${name} 月利润`, profit * units * kept, 4],
      ]),
    ];
  });
}
/** 从旺季开始日往前逐日找。海运淡季报价到 T+60，T+90 起是旺季；ship 是计划发货日。 */
function latestShip(channel, ship, start) {
  for (let offset = start; offset > start - 200; offset--) {
    const peak = offset >= 90;
    const quoted = (on) => peak || channel === "air" || on < 60;
    if (!quoted(offset) && !quoted(ship)) continue;
    const transit = channel === "air" ? 2 : peak ? 30 : 23;
    if (offset + transit <= start) return day(offset);
  }
}
async function numbersMatch(expected, tag) {
  const wrong = expected.filter(
    ([name, value, digits]) => !near(shown(name), value, digits),
  );
  await verify(
    expected.length && !wrong.length,
    tag,
    wrong.map(([name, value]) => `${name} ${shown(name)} ${value}`).join("\n"),
  );
}
/** 四格成本，费率是头程每公斤单价和配送费。 */
const matrix = (offPeakFee) =>
  [
    ["air 淡季", 9, offPeakFee],
    ["air 旺季", 12, 4.4],
    ["sea 淡季", 4, offPeakFee],
    ["sea 旺季", 7, 4.4],
  ].flatMap(([column, rate, fee]) => {
    const cell = unit({ rate, fee });
    return [
      [column + " 单件头程", cell.freight, 4],
      [column + " 到岸成本", cell.landed, 4],
      [column + " FBA 配送费", fee, 4],
      [column + " 佣金", 12.39 * 0.15, 4],
      [column + " 盈亏平衡点", cell.breakEven, 4],
      [column + " 毛利", cell.gross, 4],
      [column + " 毛利率", cell.margin * 100, 1],
      [column + " ROI", (cell.gross / cell.landed) * 100, 1],
    ];
  });

const params = (key, from, to) =>
  `${key} 第 1 版（${day(from)} 起${to === undefined ? "" : `，至 ${day(to)} 前`}）`;
const FEE = "fba_fulfillment_fee/general/standard/off_peak_usd";

async function firstReport() {
  await held(async () => {
    await nav("ops-reports");
    await wait(() => visible("正在读取选品任务…"), "tasks-loading", 3000);
    await snap("loading");
  });
  await wait(
    () =>
      visible(
        "还没有带候选产品的选品任务。任务进入「待评审」后，平台为每个候选产品生成一份报告。",
      ),
    "no-tasks",
  );
  await verify((await count("ops_tasks")) === 0, "state-no-task");
  await views("no-tasks");

  await seed("params");
  await seed("main");
  await click("刷新", "tasks-refresh");
  await wait(
    () =>
      visible(
        "任务还在「报告生成中」。Agent 提交六段分析并推进到「待评审」后，平台自动生成报告。",
      ),
    "still-writing",
  );
  await verify(
    !button("生成报告") && (await count("ops_reports")) === 0,
    "no-report-before-review",
  );
  await snap("still-writing");
  await seed("main-review");
  await verify(
    (await count("ops_reports")) === 3,
    "one-report-each-when-review-starts",
  );

  await nav("ops-board");
  const listedCard = await wait(() => card(MAIN, "待评审"), "board-card");
  await click("打开报告", "board-open-report", listedCard);
  await wait(() => showing(MAT, 1), "report-from-board");
  await verify(
    field("选品任务").textContent.includes(MAIN) &&
      head().includes("第 1 版 · 进入待评审时生成 · 平台 · ") &&
      head().includes(
        `计划 ${day(30)} 发货（淡季） · 渠道 air · 目标日销 2 件`,
      ) &&
      visible("还没有结论。", region(VERDICT)),
    "report-opens-from-board",
  );
  await views("report", undefined, true);
}

/** 六部分逐段核对：标题顺序、平台的数字、缺数据的原因、Agent 的文字和依据。 */
async function sixSections() {
  const facts = {
    [PRODUCT]: [
      "中文名 示例硅胶烘焙垫",
      "英文名 Sample silicone baking mat",
      "类目 家居厨房",
      "备注 未填写",
      ..."刚需 低价 偏冷门 轻小 功能单一 想象空间"
        .split(" ")
        .map((name) => "✓ " + name),
      "售价 12.39 USD",
      "1688 采购价 7.99 CNY",
      "重量 120.5 g",
      "长 18 cm",
      "宽 12 cm",
      "高 2 cm",
      "近 30 天销量 800 件",
      "BSR 排名 123 名",
      "单一功能的台面用品",
    ],
    [COST]: [
      "淡季（计划）",
      "到仓日",
      "首批分批方案的单件完整成本 缺数据：",
      "Top100 最低售价 10.5 USD",
      "售价中位数 12.5 USD",
      "最高售价 14.5 USD",
      "搜索结果前几页的售价区间 缺数据",
      "售价 -5%",
      "广告 +20%",
      "头程 +20%",
      "采购 +10%",
      "汇率 -3%",
      "销量 -30%",
      "空运时效稳定",
    ],
    [COMPETITION]: [
      "Top100 月销量 55,450 件",
      "小市场",
      // 第 5 名 964 件乘 1.05。
      "进入 Top5 的目标月销量 1,012.2 件",
      "垄断系数（Listing） 30%",
      "核心词建议竞价 0.61 USD",
      "自营份额 缺数据",
      "核心词月搜索量 缺数据",
      "关键词集中度 缺数据",
      "搜索结果数 缺数据",
      "头部没有明显垄断",
    ],
    [LIFECYCLE]: [
      "生命周期类型 缺数据",
      "搜索趋势数据还没有接入",
      "air 时效 2 天",
      `air 到仓日 ${day(32)}`,
      "sea 时效 23 天",
      `sea 到仓日 ${day(53)}`,
      "最晚发货日 缺数据 未设置旺季开始日期。",
      "日常消耗",
    ],
    [IP]: [
      "Agent 没有报告风险项。",
      "第一期须人工查询 USPTO 商标与专利。",
      "名称是通用词",
    ],
    [REVIEWS]: ["评分 4.6 星", "差评集中在包装破损"],
  };
  const titles = find('[data-testid="report-sections"] h2').map((el) =>
    clean(el.textContent),
  );
  await verify(same(titles, Object.keys(facts)), "six-sections-in-order");
  for (const [index, [title, parts]] of Object.entries(facts).entries()) {
    const text = clean(region(title).innerText);
    const missing = parts.filter((part) => !text.includes(part));
    await verify(
      !missing.length &&
        /Agent sample-agent · \d{4}-\d{2}-\d{2} \d{2}:\d{2} · 依据/.test(text),
      `section-${index + 1}-content`,
      [...missing, text].join("\n"),
    );
  }
  // 竞品抽样：第 n 名的销量是 1000-9(n-1)，售价是 10+n%5 再加 0.5。
  const sample = find("tbody tr", region("头、腰、尾竞品抽样")).map((row) =>
    [...row.children].map((cell) => clean(cell.innerText)).join(" "),
  );
  const wanted = [
    [1, "头部"],
    [2, "头部"],
    [5, "头部"],
    [20, "腰部"],
    [30, "腰部"],
    [70, "尾部"],
    [90, "尾部"],
  ].map(
    ([rank, tier]) =>
      `${rank} · ${tier} 样本 ${rank} B0TEST${String(rank).padStart(4, "0")} ${10 + (rank % 5)}.5 USD ${(1000 - 9 * (rank - 1)).toLocaleString("en-US")} 件`,
  );
  await verify(
    sample.length === wanted.length &&
      wanted.every((row, index) => sample[index].startsWith(row)),
    "sample-of-competitors",
    [...sample, ...wanted].join("\n"),
  );
  await views("section-product", () => region(PRODUCT));
  await views("section-cost", () => region(COST), true);
  await views("section-scenarios", () => region("三档销售情景"));
  await views("section-competition", () => region(COMPETITION));
  await views("section-lifecycle", () => region(LIFECYCLE));
}

async function numbers() {
  await numbersMatch(matrix(4.2), "unit-costs-recalculated");
  await numbersMatch(scenarios(30, 9, 4.2), "scenarios-recalculated");
}

/** 每一部分先核对两处指定的出处，再随机各抽两个数字。 */
async function sources() {
  const agent = "写入：Agent sample-agent · ";
  const number = (name) => () => figure(name);
  // 第一个用真实鼠标点开，按 Esc 关上。
  const price = figure("产品基本情况 售价");
  await mouse(price, "source-price");
  await wait(() => visible("取数时间", dialog()), "source-by-mouse");
  await escapeKey();
  await wait(() => !dialog(), "source-escaped");
  await verify(focused(price), "escape-returns-to-the-number");

  await source(
    number("产品基本情况 售价"),
    "price",
    ["数值：12.39 USD", agent, EVIDENCE],
    true,
  );
  await source(number("产品基本情况 1688 采购价"), "purchase-price", [
    "数值：7.99 CNY",
    agent,
    OFFER,
  ]);
  await source(
    number("air 淡季 毛利率"),
    "gross-margin",
    [
      "原始比率 0.390",
      "平台计算明细",
      params(FEE, -400, 45),
      params("freight_quote/air/off_peak", -400),
      params("referral_rate/sample", -400),
    ],
    true,
  );
  await source(number("sea 旺季 到岸成本"), "landed-cost", [
    "USD",
    params("freight_quote/sea/peak", -400),
    params("exchange_rate/USD_CNY", -400),
  ]);
  const profit = await source(number("目标 基准 单件利润"), "scenario-profit", [
    /平台计算（selection\.scenarios，\d{4}-\d{2}-\d{2}）/,
    "目标/基准单件成本：8.58",
    params("exchange_rate/USD_CNY", -400),
    params("selection.microPlan/US/B0TEST0001", -400),
  ]);
  await defect(
    !profit.includes(FEE) || !profit.includes("freight_quote/air/off_peak"),
    "scenario-profit-hides-its-rates",
    profit,
  );
  await source(number("需求与竞争 垄断系数（Listing）"), "concentration", [
    PARAM,
    EVIDENCE,
  ]);
  await source(number("需求与竞争 核心词建议竞价"), "keyword-cpc", [
    "数值：0.61 USD",
    agent,
    EVIDENCE,
  ]);
  await source(number("B0TEST0002 近 30 天销量"), "sample-sales", [EVIDENCE]);
  await source(number("生命周期 sea 时效"), "transit", [
    params("freight_quote/sea/off_peak", -400, 60),
  ]);
  await source(number("生命周期 sea 到仓日"), "arrival", [
    params("freight_quote/sea/off_peak", -400, 60),
  ]);
  await source(number("专利与商标 证据 1"), "ip-evidence", [EVIDENCE]);
  await source(number("评论分析 评分"), "rating", [
    "数值：4.6 星",
    agent,
    EVIDENCE,
  ]);
  await source(number("评论分析 证据 1"), "reviews-evidence", [EVIDENCE]);
  await source(number("成本结构 计算 1"), "cost-trial", [
    /平台计算（cost\.estimate，\d{4}-\d{2}-\d{2}）· Agent sample-agent/,
    params(FEE, -400, 45),
  ]);
  await source(() => figure("刚需"), "check", [
    "✓ 符合：依据样品资料核对",
    "判断：Agent sample-agent · ",
  ]);

  await behindDialog();

  const drawn = [];
  for (const title of [PRODUCT, COST, COMPETITION, LIFECYCLE, REVIEWS]) {
    const numbered = find("[data-figure] button", region(title));
    for (let left = 2; left && numbered.length; left--) {
      const at = Math.floor(Math.random() * numbered.length);
      const [el] = numbered.splice(at, 1);
      drawn.push(el.getAttribute("aria-label"));
      await source(() => el, "random-" + drawn.length, [CITED]);
    }
  }
  await mark("random-numbers", drawn.join("\n"));
}

/** 六部分里的每个数字、证据和计算逐个点开，出处说的是它自己，关上后焦点回到原处。 */
async function everyNumber() {
  const opened = find(
    'button[aria-label$="：查看出处"]',
    document.querySelector('[data-testid="report-sections"]'),
  ).filter((el) => !/ (不)?符合：/.test(el.getAttribute("aria-label")));
  const wrong = [];
  for (const el of opened) {
    const name = el.getAttribute("aria-label").replace("：查看出处", "");
    el.focus();
    el.click();
    const text = await wait(() => {
      const now = clean(dialog()?.innerText);
      return now.startsWith("出处：") && !now.includes("正在读取出处…") && now;
    }, "every-number-opens");
    const title = clean(find("h2", dialog())[0].textContent)
      .slice("出处：".length)
      .replace(" · ", " ");
    button("关闭", dialog()).click();
    await wait(() => !dialog() && focused(el), "every-number-closes", 3000);
    if (!(name + " ").startsWith(title + " ") || !CITED.test(text))
      wrong.push(name + " | " + text);
  }
  await mark("numbers-opened-" + opened.length);
  await verify(
    opened.length > 100 && !wrong.length,
    "every-number-has-a-source",
    wrong.join("\n"),
  );
}

/** 弹窗打开时页面不能滚动，滚动条占宽度的系统上断点会跟着变，后面的版面不该改变。 */
async function behindDialog() {
  // 弹窗打开时其余内容对读屏隐藏，find 找不到，直接取门禁那一排。
  const strip = find("li button", region(GATES))[0].closest("ol");
  const columns = () =>
    getComputedStyle(strip).gridTemplateColumns.split(" ").length;
  const height = () => document.documentElement.scrollHeight;
  const before = [columns(), height()];
  await press(figure("产品基本情况 售价"));
  await wait(() => visible("取数时间", dialog()), "behind-dialog");
  // 滚动条消失后要过一帧才按新宽度排版，截完图再量。
  await snap("behind-dialog");
  const behind = [columns(), height()];
  await escapeKey();
  await wait(() => !dialog(), "behind-dialog-closed");
  await pause(300);
  const note = `门禁列数和页面高度：关着 ${before}，开着 ${behind}，再关上 ${[columns(), height()]}`;
  await mark("behind-dialog-layout", note);
  await defect(before[0] !== behind[0], "layout-changes-behind-a-dialog", note);
}

/** 填旺季开始日期生成第 2 版，核对最晚发货日；条件不变时不加版本。 */
async function secondVersion() {
  await click("生成新版本", "second-open");
  await wait(() => region("生成新版本"), "second-form");
  await views("generate-form", () => region("生成新版本"));
  await click("取消", "second-cancel", region("生成新版本"));
  await generate(MAT, 2, { [PEAK]: day(80) }, "second");
  await wait(
    () => focused(document.getElementById("report-title")),
    "second-focus",
    2000,
  );
  await verify(
    head().includes("手动生成 · 本机") &&
      head().includes(`旺季 ${day(80)} 开始`) &&
      (await count("ops_reports")) === 4,
    "new-version-on-request",
  );
  await verify(
    shown("生命周期 sea 最晚发货日") === latestShip("sea", 30, 80) &&
      shown("生命周期 air 最晚发货日") === latestShip("air", 30, 80) &&
      latestShip("sea", 30, 80) === day(57) &&
      latestShip("air", 30, 80) === day(78),
    "latest-ship-date-recalculated",
  );
  await source(() => figure("生命周期 sea 最晚发货日"), "latest-ship", [
    `最晚发货日 ${day(57)} 属于淡季，按淡季报价时效 ${day(80)} 到仓：23 天`,
    `${day(57)} 是否为旺季：0 是=1`,
    params("freight_quote/sea/off_peak", -400, 60),
    params("cost_rule/season", -400, 90),
  ]);

  const form = await generateForm({}, "same");
  await verify(
    field(SHIP, form).value === day(30) && field(PEAK, form).value === day(80),
    "form-keeps-the-last-conditions",
  );
  await click("生成", "same-save", form);
  await wait(
    () => visible("内容与第 2 版相同，没有新增版本。") && !region("生成新版本"),
    "same-answer",
  );
  await verify(
    (await count("ops_reports")) === 4 && showing(MAT, 2),
    "same-content-adds-no-version",
  );
  await snap("same-content");
}

async function scoring() {
  await open(MAIN, MAT, 2, "score");
  const panel = () => region(SCORE);
  await verify(
    visible("未评分", panel()) &&
      visible(
        "六个维度由人打分并写理由，平台计算总分、档位和 G8。未评分不能定款。",
        panel(),
      ) &&
      gates()[7] === "G8 综合评分 待处理",
    "unscored-report",
  );
  const calculations = await count("ops_calculations");
  await mouse(button("评分"), "score-open");
  await wait(scoreForm, "score-opened");
  await verify(focused(scoreField(0)), "score-form-takes-focus");
  const scores = [18, 13, 13, 17, 17, 9];
  await fillScores([21, ...scores.slice(1)], "按报告数字判断");
  await size(true);
  await errorFocus(
    "score",
    scoreForm,
    "保存评分",
    () => scoreField(3),
    () => scoreField(0),
  );
  const blamed = (el, message) =>
    el.getAttribute("aria-invalid") === "true" &&
    clean(
      document.getElementById(el.getAttribute("aria-describedby"))?.innerText,
    ) === message;
  await verify(
    blamed(
      scoreField(0),
      "「市场与 Top5」的得分须在 0–20 之间，最多两位小数。",
    ) &&
      scoreField(0).value === "21" &&
      scoreField(5).value === "9" &&
      (await count("ops_calculations")) === calculations,
    "wrong-score-blamed-and-kept",
  );
  await views("score-rejected", scoreForm);
  fill(scoreField(0), "18");
  fill(reasonField(4), " ");
  await size(true);
  await errorFocus(
    "score-reason",
    scoreForm,
    "保存评分",
    () => scoreField(1),
    () => reasonField(4),
  );
  await size(false);
  await verify(
    blamed(reasonField(4), "请填写「经济性与现金流」的理由。"),
    "missing-reason-blamed",
  );
  fill(reasonField(4), "按报告数字判断：经济性与现金流");
  await mouse(button("保存评分", scoreForm()), "score-save");
  await wait(
    () => !scoreForm() && button("重新评分") && visible("强推荐", panel()),
    "score-saved",
  );
  await wait(() => focused(button("重新评分")), "score-focus", 2000);
  const rows = find("tbody tr", panel())
    .map((row) => clean(row.innerText))
    .join("\n");
  const total = scores.reduce((sum, value) => sum + value, 0);
  await verify(
    total === 87 &&
      Boolean(button("综合评分 87 分：查看出处")) &&
      visible("G8 通过 · 本机 · ", panel()) &&
      DIMENSIONS.every(
        ([name, full], index) =>
          rows.includes(`${name} ${scores[index]} / ${full}`) &&
          rows.includes("按报告数字判断：" + name),
      ) &&
      rows.match(/达标/g)?.length === 6,
    "score-total-band-and-minimums",
    rows,
  );
  await source(() => figure("综合评分"), "score-total", [
    "87 分",
    /平台计算（selection\.score，\d{4}-\d{2}-\d{2}）· 本机/,
    /score_dimensions 第 1 版（\d{4}-\d{2}-\d{2} 起/,
  ]);
  await source(() => figure("市场与 Top5 最低分"), "score-minimum", [
    "满分 20 分，最低 12 分",
    PARAM,
  ]);
  await views("scored", () => region(GATES), true);
}

async function gateStrip() {
  await verify(
    same(gates(), [
      "G1 市场与站点 通过",
      "G2 场景与类目 通过",
      "G3 需求与关键词 通过",
      "G4 竞品 通过",
      "G5 产品定义 通过",
      "G6 准入与实现 通过",
      "G7 经济性 通过",
      "G8 综合评分 通过",
      "G9 测品 未开始",
    ]),
    "nine-gates",
    gates().join("\n"),
  );
  const parts = [
    ["结论：通过", "市场分层", "Top100 月销量：55450 件", PARAM, EVIDENCE],
    ["结论：通过", "风险分级"],
    ["结论：通过", "CPC", PARAM, EVIDENCE],
    ["结论：通过", "垄断系数", "Amazon 自营", PARAM, EVIDENCE],
    ["结论：通过", "未记录首发 SKU 方案，须人工核对。"],
    ["结论：通过", "风险分级"],
    ["结论：通过", "微小市场财务"],
    ["结论：通过"],
    ["结论：未开始"],
  ];
  for (const [index, expected] of parts.entries()) {
    const el = () => find("li button", region(GATES))[index];
    await source(el, "gate-" + (index + 1), expected, index === 3);
  }
}

async function teamReviews() {
  const team = () => region(TEAM);
  await verify(visible("本版还没有人评分。", team()), "no-review-yet");
  await click("添加评分", "review-empty-open", team());
  await wait(reviewForm, "review-empty-form");
  await verify(
    focused(field("评审人姓名（自填）", reviewForm())),
    "review-form-takes-focus",
  );
  const rejected = async (message, tag) => {
    await mouse(button("保存", reviewForm()), tag);
    await wait(() => refused(reviewForm(), message), tag, 1000);
    await verify(true, tag);
  };
  await rejected("请填写评审人姓名。", "review-needs-a-name");
  fill(field("评审人姓名（自填）", reviewForm()), "示例评审甲");
  await rejected("请选择 1 到 5 分。", "review-needs-a-rating");
  await press(field("4", reviewForm()));
  fill(field("意见（选填）", reviewForm()), "包装要加厚，先打样再定。");
  await click("保存", "review-first", reviewForm());
  await wait(
    () => !reviewForm() && visible("平均 4 分（1 人）", team()),
    "review-first-saved",
  );
  await wait(() => focused(button("添加评分")), "review-focus", 2000);
  await review(
    "示例评审乙",
    5,
    "尺寸说明补全后可以推进。\n建议先发空运。",
    "review-second",
  );
  await verify(
    visible("平均 4.5 分（2 人）", team()) &&
      visible("尺寸说明补全后可以推进。\n建议先发空运。", team()),
    "average-of-two-reviewers",
  );
  await fillReview("示例评审甲", 2, "", "review-again");
  await rejected(
    "「示例评审甲」在本版已有评分，请在列表里修改。",
    "one-review-per-name",
  );
  await snap("review-rejected", false);
  await click("取消", "review-cancel", reviewForm());
  await wait(() => !reviewForm(), "review-cancelled");
  await click("修改示例评审甲的评分", "review-edit");
  const edit = () => region("修改「示例评审甲」的评分");
  await wait(edit, "review-edit-form");
  await verify(
    field("评审人姓名（自填）", edit()).readOnly &&
      focused(field("4", edit())) &&
      field("意见（选填）", edit()).value === "包装要加厚，先打样再定。",
    "edit-keeps-the-reviewer",
  );
  await press(field("3", edit()));
  await click("保存", "review-edit-save", edit());
  await wait(
    () => !edit() && visible("平均 4 分（2 人）", team()),
    "review-edited",
  );
  await verify((await count("ops_report_reviews")) === 2, "two-review-rows");
  await views("reviews", team);
}

/** 还没有绑定负责人：要勾选「我是负责人」。选「留」后自动出现清单。 */
async function keepWithoutOwner() {
  const reason = "先留下，按清单拿样后再核一次利润。";
  await mouse(button("给出结论"), "verdict-open");
  const form = () => verdictForm(MAT);
  await wait(form, "verdict-opened");
  await verify(focused(field("留", form())), "verdict-form-takes-focus");
  await mouse(button("保存结论", form()), "verdict-empty");
  await wait(
    () => refused(form(), "请选择留、待定或砍。"),
    "verdict-choice",
    1000,
  );
  await mouse(field("留", form()), "verdict-keep");
  await mouse(button("保存结论", form()), "verdict-bare");
  await wait(() => refused(form(), "请填写理由。"), "verdict-reason", 1000);
  await verify(true, "incomplete-verdict-rejected");
  fill(field("理由（必填）", form()), reason);
  await size(true);
  await errorFocus(
    "verdict",
    form,
    "保存结论",
    () => button("保存结论", form()),
    () => alertIn(form()),
  );
  await verify(
    refused(form(), "请确认你是负责人，再保存结论。") &&
      field("留", form()).checked &&
      field("理由（必填）", form()).value === reason &&
      (await count("ops_report_decisions")) === 0,
    "unconfirmed-owner-rejected-and-input-kept",
  );
  await views("verdict-rejected", form);
  const { version, task } = (await versions("main")).at(-1);
  const input = {
    reportId: version.id,
    decision: "keep",
    reason,
    taskVersion: task.version,
    ownerConfirmed: false,
  };
  const error = await invoke("conclude_ops_report", { input }).catch((e) => e);
  await verify(
    error.code === "OPS_OWNER_REQUIRED" &&
      (await count("ops_report_decisions")) === 0,
    "platform-rejects-unconfirmed-owner",
  );
  await mouse(field(OWNER, form()), "verdict-owner");
  await mouse(button("保存结论", form()), "verdict-save");
  await wait(() => concluded(MAT, "留", 2), "verdict-saved");
  await wait(() => focused(button("修改结论")), "verdict-focus", 2000);
  await verify(
    head().includes("结论：留") &&
      head().includes("待评审") &&
      field("候选产品").textContent.includes("（留）") &&
      visible(reason, region(VERDICT)) &&
      (await count("ops_report_decisions")) === 1,
    "keep-is-recorded-for-version-2",
  );
  await verify(
    visible("已完成 0 / 5", region(VETTING)) &&
      CHECKLIST.every((label) => listed(label, false)) &&
      (await count("ops_vetting_items")) === 5,
    "keep-creates-the-checklist",
  );
  await notReady(
    [
      "任务还没有进入排雷，请先给其余产品的最新版给出结论。",
      "排雷清单还有 5 项未完成。",
      NO_BATCH,
    ],
    "handoff-reasons-while-reviewing",
  );
  await views("kept", () => region(VERDICT));
  await views("checklist", () => region(VETTING));
}

async function otherVerdicts() {
  await open(MAIN, CLIP, 1, "clip");
  await conclude(CLIP, 1, "待定", "等第二家供应商报价。", "undecided", true);
  await verify(head().includes("待评审"), "task-waits-for-every-product");
  await open(MAIN, RACK, 1, "rack");
  const form = await openVerdict(RACK, "drop");
  await press(field("砍", form));
  fill(field("理由（必填）", form), "同类太多，没有差异。");
  await press(field(OWNER, form));
  const asked = () => visible(`确认砍掉「${RACK.name}」？`, dialog());
  await mouse(button("保存结论", form), "drop-save");
  await wait(asked, "drop-question");
  // 页面在底部附近，弹窗关上后不该跳到别处。
  const { top } = form.getBoundingClientRect();
  await escapeKey();
  await wait(() => !dialog(), "drop-closed");
  await pause(300);
  const moved = Math.round(form.getBoundingClientRect().top - top);
  await mark("drop-form-moved", String(moved));
  await press(button("保存结论", form));
  await wait(asked, "drop-question-again");
  await verify(focused(button("取消", dialog())), "drop-defaults-to-cancel");
  await views("drop-question");
  await escapeKey();
  await wait(() => !dialog(), "drop-escaped");
  await verify(
    focused(button("保存结论", form)) &&
      (await count("ops_report_decisions")) === 2,
    "drop-needs-a-second-confirmation",
  );
  await press(button("保存结论", form));
  await click("确认砍掉", "drop-confirm", dialog());
  await wait(() => concluded(RACK, "砍", 1), "drop-saved");
  await verify(
    head().includes("排雷中") && (await count("ops_report_decisions")) === 3,
    "any-keep-moves-the-task-to-vetting",
  );
  await boardShows(MAIN, "排雷中", "board-shows-vetting");
  await snap("board-vetting", false);
}

async function checklist() {
  await open(MAIN, MAT, 2, "vet");
  const recalculate = CHECKLIST[3];
  const form = await openItem(recalculate, "vet-recalculate");
  await verify(focused(field("已完成", form)), "checklist-form-takes-focus");
  await mouse(field("已完成", form), "vet-recalculate-done");
  await mouse(button("保存", form), "vet-recalculate-save");
  await wait(
    () => refused(form, "请填写备注，写明按哪一版报告核对了利润。"),
    "vet-recalculate-refused",
    1000,
  );
  await verify(listed(recalculate, false), "profit-check-needs-a-version");
  await snap("checklist-rejected", false);
  fill(field("备注", form), "按第 2 版核对，单件毛利不变。");
  await mouse(button("保存", form), "vet-recalculate-again");
  await wait(
    () => !region(recalculate) && listed(recalculate, true),
    "vet-recalculate-saved",
  );
  await wait(
    () => focused(button(`更新「${recalculate}」`)),
    "vet-focus",
    2000,
  );
  for (const [index, label] of CHECKLIST.entries())
    if (label !== recalculate)
      await complete(label, `合成记录 ${index + 1}`, "vet-" + index);
  await verify(
    visible("已完成 5 / 5", region(VETTING)) &&
      (await count("ops_vetting_items")) === 5,
    "every-item-updated",
  );
  await notReady([NO_BATCH], "handoff-waits-for-the-first-batch");
  await views("checklist-done", () => region(VETTING));
  await mark("keep-archive");
}

async function afterRestart() {
  await open(MAIN, MAT, 2, "restart");
  await verify(!(await changed("archive")).length, "restart-keeps-every-row");
  const page = document.querySelector("main").innerText;
  const kept = [
    "强推荐",
    "87 分",
    "平均 4 分（2 人）",
    "示例评审甲",
    "尺寸说明补全后可以推进。",
    "先留下，按清单拿样后再核一次利润。",
    "已完成 5 / 5",
    "按第 2 版核对，单件毛利不变。",
  ].filter((part) => !page.includes(part));
  await verify(
    !kept.length && head().includes("排雷中") && concluded(MAT, "留", 2),
    "restart-shows-score-reviews-verdict-and-checklist",
    kept.join("\n"),
  );
  await snap("after-restart");
}

/** 在物流费率库录入并确认一段新的淡季配送费，再一键重算。 */
async function newRate() {
  await nav("ops-rates");
  const library = () => region("物流费率库");
  await click("绑定负责人", "bind-open");
  await click("确认绑定本机", "bind-confirm");
  await wait(
    () => visible("已绑定本机负责人。") && visible("本机负责人", library()),
    "owner-bound",
  );
  const tab = (name) =>
    find("button:not(:disabled)", region("费率分区")).find((el) =>
      clean(el.textContent).startsWith(name),
    );
  await press(await wait(() => tab("FBA 配送费"), "fee-tab"));
  await click("新增费率", "fee-new");
  await wait(() => visible("录入FBA 配送费"), "fee-form");
  const values = {
    费率原文与出处: "合成样例：淡季每件 5.20 美元",
    生效日: day(45),
    "结束日（不含当天）": day(400),
    配送费组: "general",
    尺寸档: "standard",
    "上限（lb）": "20",
    "低价档（USD）": "3.90",
    "常规档（USD）": "5.20",
    "高价档（USD）": "6.00",
  };
  for (const [label, value] of Object.entries(values))
    fill(await wait(() => field(label, library()), "fee-field"), value);
  await selectOption(field("适用时段", library()), "淡季");
  await click("保存到待确认", "fee-save");
  await wait(() => visible("已保存到待确认。"), "fee-saved");
  await click("核对报价", "fee-review");
  await press(
    await wait(
      () => field("已对照原件核对金额、计费条件和生效期"),
      "fee-original",
    ),
  );
  await click("确认生效", "fee-confirm");
  await wait(
    () =>
      visible("已确认，按生效期参与计算。可在变动影响中查看引用旧版本的产品。"),
    "fee-confirmed",
  );
  await snap("rate-confirmed");
  await verify(
    (await count("ops_reports")) === 4,
    "confirming-a-rate-makes-no-report",
  );
  await click("查看详情", "fee-detail");
  await click("查看变动影响", "fee-impact");
  await wait(
    () => visible("共 3 个产品，3 个可重算。缺少证据的产品将跳过。"),
    "fee-preview",
  );
  await verify(
    field("计划发货日").value === day(45),
    "recalculation-ship-date",
  );
  await snap("rate-impact");
  await click("一键重算 3 个产品", "fee-recalculate");
  await wait(
    () => visible("已重算 3 个产品，可展开新旧试算记录核对。"),
    "fee-recalculated",
  );
  await verify(
    (await count("ops_reports")) === 6 &&
      (await versions("main", 0)).length === 3 &&
      (await versions("main", 1)).length === 2 &&
      (await versions("main", 2)).length === 1,
    "recalculation-adds-one-version-except-dropped",
  );
}

const differences = () =>
  find("tbody tr", region("有变化的数字")).map((row) =>
    [...row.children].map((cell) => clean(cell.innerText)),
  );
async function compareWith(no, latest, tag) {
  if (button("与其他版本对比")) await click("与其他版本对比", tag + "-compare");
  const other = await wait(() => field("与哪一版对比"), tag + "-other");
  const wanted = `第 ${no} 版 ·`;
  if (!other.textContent.includes(wanted))
    await selectOption(
      other,
      `第 ${no} 版 · ${(await versions("main"))[no - 1].version.shipOn} 发货`,
    );
  await wait(
    () =>
      visible(`第 ${no} 版 → 第 ${latest} 版`, region("版本对比")) &&
      !visible("正在", region("版本对比")),
    tag + "-compared",
  );
}

/** 换费率后的第 3 版：旧版逐字不变，对比列出费率的生效日期，结论要重新确认。 */
async function versionsAfterRate(before, texts) {
  await open(MAIN, MAT, 3, "third");
  await verify(
    head().includes("第 3 版 · 费率重算后生成 · 本机") &&
      head().includes(`计划 ${day(45)} 发货（淡季）`) &&
      head().includes(`旺季 ${day(80)} 开始`) &&
      head().includes("结论：留（针对第 2 版）") &&
      field("候选产品").textContent.includes("（留，待重新确认）") &&
      visible(
        "这个结论不是针对本版给出的。数字有变化，请重新确认。",
        region(VERDICT),
      ) &&
      visible("未评分", region(SCORE)) &&
      visible("本版还没有人评分。", region(TEAM)),
    "third-version-after-the-new-rate",
  );
  await numbersMatch(matrix(5.2), "unit-costs-with-the-new-fee");
  await numbersMatch(scenarios(45, 9, 5.2), "scenarios-with-the-new-fee");
  await source(() => figure("air 淡季 FBA 配送费"), "new-fee", [
    "5.2",
    params(FEE, 45, 400),
  ]);

  await compareWith(2, 3, "diff");
  const rows = differences();
  await mark("differences", rows.map((row) => row.join(" | ")).join("\n"));
  const dated = [`（${day(-400)} 起）`, `（${day(45)} 起）`];
  const fees = rows.filter(([name]) => name.startsWith("FBA 配送费 "));
  await verify(
    same(
      fees.map(([name, old, now]) => [name, old, now]),
      ["air", "sea"].map((channel) => [
        `FBA 配送费 成本结构 · ${channel} · 淡季`,
        "4.2 USD",
        "5.2 USD",
      ]),
    ) &&
      fees.every(
        ([, , , param]) =>
          param.includes(FEE) && dated.every((part) => param.includes(part)),
      ) &&
      rows.some(([name]) => name.startsWith("毛利率 成本结构 · air · 淡季")) &&
      !rows.some(([name]) => name.startsWith("单件头程 ")) &&
      /另有 \d+ 个数字没有变化。/.test(region("版本对比").innerText),
    "comparison-lists-fee-and-effective-dates",
    rows.map((row) => row.join(" | ")).join("\n"),
  );
  await views("comparison", () => region("版本对比"), true);
  const profits = rows.filter(([name]) => name.includes(" 三档情景 · "));
  find("tbody tr", region("有变化的数字"))
    .find((row) => row.innerText.includes("三档情景"))
    .scrollIntoView({ block: "center" });
  await defect(
    profits.some(([, , , param]) => param === "参数版本没有变化"),
    "comparison-says-the-rates-did-not-change",
    profits.map((row) => row.join(" | ")).join("\n"),
  );
  const side = (no) => () =>
    figure(`第 ${no} 版 成本结构 · air · 淡季 FBA 配送费`);
  await source(side(2), "old-side", [params(FEE, -400, 45)]);
  await source(side(3), "new-side", [params(FEE, 45, 400)]);

  const now = await versions("main");
  await verify(
    [0, 1].every((index) => same(before[index].content, now[index].content)),
    "old-versions-saved-unchanged",
  );
  for (const no of [2, 1]) {
    await open(MAIN, MAT, no, "old-" + no);
    await verify(sections() === texts[no - 1], "old-version-shown-same-" + no);
  }
}

/** 旧版只读：说明看的不是最新版，按旧版的条件可以再生成一版。 */
async function fromOldVersion(texts) {
  await verify(
    head().includes(
      "正在看第 1 版，最新是第 3 版。评分、评审和结论只能写在最新版。",
    ) &&
      !button("评分") &&
      !button("添加评分") &&
      !button("给出结论") &&
      !button("修改结论"),
    "old-version-is-read-only",
  );
  await notReady([NOT_LATEST], "old-version-has-one-handoff-reason");
  await snap("old-version");
  await click("看最新版", "to-latest");
  await wait(
    () => showing(MAT, 3) && focused(document.getElementById("report-title")),
    "latest-again",
  );
  await verify(true, "back-to-latest-moves-focus-to-title");
  await open(MAIN, MAT, 1, "from-old");
  const form = await generateForm({}, "from-old");
  await verify(
    field(SHIP, form).value === day(30) && field(PEAK, form).value === "",
    "old-conditions-carried-over",
  );
  await click("生成", "from-old-save", form);
  await wait(
    () => visible("已生成第 4 版。") && showing(MAT, 4),
    "from-old-saved",
  );
  await verify(
    sections() === texts[0] && (await count("ops_reports")) === 7,
    "new-version-from-old-conditions",
  );
}

/** 在第 3 版重新确认：评分带入上一版，负责人不用再勾选，清单带回已完成的项。 */
async function confirmAgain() {
  await open(MAIN, MAT, 3, "again");
  await click("评分", "again-score");
  await wait(scoreForm, "again-form");
  await verify(
    visible("已带入第 2 版的评分，核对后保存才算本版评分。", scoreForm()) &&
      [18, 13, 13, 17, 17, 9].every(
        (value, index) => scoreField(index).value === String(value),
      ),
    "last-scores-carried-over",
  );
  await click("保存评分", "again-score-save", scoreForm());
  await wait(
    () => !scoreForm() && button("综合评分 87 分：查看出处"),
    "again-scored",
  );
  const form = await openVerdict(MAT, "again-verdict");
  await verify(!field(OWNER, form), "bound-owner-needs-no-checkbox");
  await press(field("留", form));
  fill(field("理由（必填）", form), "配送费上涨后仍有毛利，继续。");
  await click("保存结论", "again-verdict-save", form);
  await wait(() => concluded(MAT, "留", 3), "again-kept");
  await press(await wait(() => find("summary", region(VERDICT))[0], "history"));
  await verify(
    visible("历史结论（1）", region(VERDICT)) &&
      visible("先留下，按清单拿样后再核一次利润。", region(VERDICT)) &&
      visible("已完成 4 / 5", region(VETTING)) &&
      listed(CHECKLIST[3], false) &&
      listed(CHECKLIST[0], true),
    "keeping-again-reopens-only-the-profit-check",
  );
  await views("kept-again", () => region(VERDICT));
}

/** 旺季开始日在换季之后：报价失效要提醒，没有报价的日子跳过并写明。 */
async function latestShipDates() {
  const says = (parts) => {
    const text = clean(region(LIFECYCLE).innerText);
    return parts.filter((part) => !text.includes(part));
  };
  await generate(MAT, 5, { [SHIP]: day(45), [PEAK]: day(118) }, "requote");
  let missing = says([
    `sea 最晚发货日：${day(89)} 按淡季报价估算；该报价 ${day(60)} 失效，发货前要重新询价。`,
  ]);
  await verify(
    !missing.length &&
      shown("生命周期 sea 最晚发货日") === latestShip("sea", 45, 118) &&
      shown("生命周期 air 最晚发货日") === latestShip("air", 45, 118) &&
      latestShip("sea", 45, 118) === day(89) &&
      latestShip("air", 45, 118) === day(116),
    "latest-ship-date-on-an-expiring-quote",
    missing.join("\n"),
  );
  await source(
    () => figure("生命周期 sea 最晚发货日"),
    "requote",
    [
      `最晚发货日 ${day(89)} 属于淡季，按淡季报价时效 ${day(112)} 到仓；该报价 ${day(60)} 失效，发货前要重新询价：23 天`,
      params("freight_quote/sea/off_peak", -400, 60),
      `再晚一天（${day(90)}）属于旺季，按旺季报价时效赶不上旺季开始日 ${day(118)}：30 天`,
    ],
    true,
  );
  await views("latest-ship", () => region(LIFECYCLE));

  await generate(MAT, 6, { [SHIP]: day(70), [PEAK]: day(118) }, "gap");
  missing = says([
    `sea 最晚发货日：${day(60)} 至 ${day(89)} 属于淡季，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚。`,
  ]);
  await verify(
    !missing.length &&
      shown("生命周期 sea 最晚发货日") === latestShip("sea", 70, 118) &&
      latestShip("sea", 70, 118) === day(59),
    "latest-ship-date-skips-days-without-a-quote",
    missing.join("\n"),
  );
  await views("latest-ship-gap", () => region(LIFECYCLE));
}

/** 三种负责人状态。绑定的是别人、或读不到钥匙串时，仍可评分和评审，不能给结论。 */
async function permissions() {
  await seed("link");
  await open(RELEASE, PAD, 1, "identity");
  const denied = () => [MEMBER, LOCKED].some((text) => visible(text));
  await verify(
    Boolean(button("给出结论", region(VERDICT))) && !denied(),
    "bound-owner-can-conclude",
  );
  // 表单打开之后身份才变：平台拒绝，焦点回到原因上，填的内容还在。
  const form = () => verdictForm(PAD);
  await openVerdict(PAD, "taken-over");
  await press(field("待定", form()));
  fill(field("理由（必填）", form()), "等样品到了再定。");
  await identity("member");
  const kept = await count("ops_report_decisions");
  await size(true);
  await errorFocus(
    "rejected-verdict",
    form,
    "保存结论",
    () => button("保存结论", form()),
    () => alertIn(form()),
  );
  await verify(
    refused(form(), MEMBER) &&
      field("待定", form()).checked &&
      field("理由（必填）", form()).value === "等样品到了再定。" &&
      (await count("ops_report_decisions")) === kept,
    "rejected-verdict-keeps-input",
  );
  await snap("rejected-verdict", false);
  await size(false);
  await click("取消", "taken-over-cancel", form());

  const { version, task } = (await versions("release"))[0];
  const input = {
    reportId: version.id,
    decision: "keep",
    reason: "合成",
    taskVersion: task.version,
    ownerConfirmed: true,
  };
  for (const [who, text] of [
    ["member", MEMBER],
    ["locked", LOCKED],
  ]) {
    await identity(who);
    await refresh(who + "-refresh");
    await verify(
      visible(text, region(VERDICT)) &&
        visible(text, region(HANDOFF)) &&
        !button("给出结论") &&
        Boolean(button("评分")) &&
        Boolean(button("添加评分")),
      who + "-cannot-conclude-but-can-review",
    );
    const error = await invoke("conclude_ops_report", { input }).catch(
      (e) => e,
    );
    await verify(
      error.code === "OPS_OWNER_REQUIRED" &&
        (await count("ops_report_decisions")) === kept,
      who + "-rejected-by-the-platform",
      JSON.stringify(error),
    );
    await views("identity-" + who, () => region(VERDICT));
  }
  await identity("owner");
  await refresh("owner-refresh");
  await verify(
    Boolean(button("给出结论")) && !denied(),
    "owner-can-conclude-again",
  );
}

async function openShortlist(tag) {
  await click("打开选品简化表", tag);
  await wait(
    () => visible("市场与竞争硬门槛") && button("刷新"),
    tag + "-shortlist",
  );
}
/** 选品简化表里这个产品那一行的按钮。 */
const inRow = (item, name) =>
  find("tr")
    .filter((el) => el.innerText.includes(item.asin))
    .map((el) => button(name, el))
    .find(Boolean);
async function revoke(item, tag) {
  await openShortlist(tag);
  const undo = "撤销放行" + RELEASED_RISK;
  await press(await wait(() => inRow(item, undo), tag + "-revoke"));
  await wait(() => inRow(item, "放行") && button("刷新"), tag + "-revoked");
}
async function release(item, tag) {
  await press(await wait(() => inRow(item, "放行"), tag + "-release"));
  const form = await wait(
    () => region(`放行「${item.name}」的标红门槛`),
    tag + "-release-form",
  );
  await press(field("已核实上述 P1 项均为不带电的低认证配件", form));
  fill(
    field("放行理由（必填，写入审计日志）", form),
    "重新核实过，不含充电底座。",
  );
  await click("确认放行", tag + "-release-save", form);
  await wait(
    () => inRow(item, "撤销放行" + RELEASED_RISK) && button("刷新"),
    tag + "-released",
  );
}
const ONE_OUT =
  "这个产品已被风险规则排除，不能选「留」，也不再生成新版本，原因见选品简化表。能放行的，重新放行后继续评审；确定不做就选「砍」，任务不用再等它。";

/** 评审中撤销放行：其余产品都有结论时任务当时就往下走，重新放行后继续评审。 */
async function revokeAndRelease() {
  await conclude(PAD, 1, "留", "数字都达标。", "pad");
  await verify(head().includes("待评审"), "waits-for-the-other-product");
  await open(RELEASE, BOX, 1, "box");
  await source(() => figure("风险 P1"), "released-risk", [
    "P1 · electronics；备注：说明里提到配套充电底座",
    EVIDENCE,
  ]);
  await revoke(BOX, "box");
  await boardShows(RELEASE, "排雷中", "revoking-moves-the-task-on");
  await snap("board-after-revoke", false);
  await click("打开报告", "revoked-from-board", card(RELEASE, "排雷中"));
  await wait(() => button("刷新") && head(), "revoked-report");
  await open(RELEASE, BOX, 1, "revoked");
  await verify(
    head().includes(ONE_OUT) &&
      !button("生成新版本") &&
      field("候选产品").textContent.includes("（已排除）"),
    "report-explains-the-exclusion",
  );
  await views("excluded");
  const form = await openVerdict(BOX, "excluded-verdict");
  await verify(
    field("留", form).disabled &&
      !field("砍", form).disabled &&
      visible("该产品已被风险规则排除，不能选「留」。", form),
    "excluded-product-cannot-be-kept",
  );
  await snap("excluded-verdict", false);
  await click("取消", "excluded-verdict-cancel", form);

  await openShortlist("again");
  await release(BOX, "again");
  await open(RELEASE, BOX, 1, "released");
  await verify(
    !head().includes("已被风险规则排除") &&
      head().includes("排雷中") &&
      Boolean(button("评分")) &&
      Boolean(button("添加评分")) &&
      Boolean(button("给出结论")) &&
      Boolean(button("生成新版本")),
    "review-goes-on-after-release",
  );
  await snap("released-again");
  // 放行换了一条记录，本版是否算过期由平台判断；过期就先生成新版本。
  const outdated = head().includes("数据或参数有变化");
  await mark("released-again-" + (outdated ? "outdated" : "current"));
  const no = outdated ? 2 : 1;
  if (outdated) await generate(BOX, 2, {}, "box-second");
  await score([15, 11, 11, 15, 15, 8], "box-score");
  await review("示例评审甲", 4, "放行理由看过了。", "box-review");
  await conclude(BOX, no, "留", "重新放行后数字达标。", "box");
  await verify(
    visible("已完成 0 / 5", region(VETTING)) && head().includes("排雷中"),
    "released-product-can-be-kept",
  );
}

/** P2 判为「排除」：剩下的产品是待定，任务进入待定。 */
async function excludeByP2() {
  await open(JUDGE, BRUSH, 1, "brush");
  await conclude(BRUSH, 1, "待定", "等样品。", "brush");
  await seed("flag");
  await open(JUDGE, TRAY, 1, "tray");
  await refresh("tray-refresh");
  await verify(
    head().includes("待评审") && !head().includes("已被风险规则排除"),
    "pending-p2-does-not-exclude",
  );
  await openShortlist("judge");
  await press(
    await wait(
      () =>
        find("button:not(:disabled)").find((el) =>
          clean(el.textContent).startsWith("去判定"),
        ),
      "judge-open",
    ),
  );
  const form = await wait(
    () =>
      find("form").find((el) => nameOf(el).startsWith(`判定「${TRAY.name}」`)),
    "judge-form",
  );
  await press(field("排除", form));
  fill(field("判定理由（必填）", form), "凝胶不能按普货发。");
  await click("保存判定", "judge-save", form);
  await wait(
    () => !visible("保存判定") && button("刷新") && visible("· 排除"),
    "judge-saved",
  );
  await boardShows(JUDGE, "待定", "p2-exclusion-moves-the-task-on");
  await open(JUDGE, TRAY, 1, "tray-out");
  await verify(
    head().includes("待定") &&
      head().includes("这个产品已被风险规则排除，不能选「留」") &&
      !button("生成新版本"),
    "report-explains-the-p2-exclusion",
  );
  await views("excluded-by-p2");
}

/** 唯一的产品被排除：任务不会自动结束，重新放行后可以继续，也可以砍。 */
async function onlyProduct() {
  await open(ONLY, LAMP, 1, "lamp");
  await revoke(LAMP, "lamp");
  await boardShows(ONLY, "待评审", "only-product-out-keeps-the-stage");
  await open(ONLY, LAMP, 1, "lamp-out");
  await verify(
    head().includes(
      "所有产品都已被风险规则排除，不能选「留」，也不再生成新版本，原因见选品简化表。任务不会自动结束。能放行的，重新放行后继续评审；确定不做就选「砍」，或在任务看板取消任务。",
    ),
    "every-product-out-is-explained",
  );
  await snap("every-product-out");
  await openShortlist("lamp-again");
  await release(LAMP, "lamp-again");
  await open(ONLY, LAMP, 1, "lamp-back");
  await verify(
    !head().includes("已被风险规则排除") && Boolean(button("给出结论")),
    "only-product-can-be-reviewed-again",
  );
  await conclude(LAMP, 1, "砍", "还是不做。", "lamp");
  await verify(
    head().includes("已砍") &&
      head().includes("现在不能评分、评审和给结论：任务已砍，结论不能再改。") &&
      !button("修改结论"),
    "dropping-every-product-ends-the-task",
  );
  await boardShows(ONLY, "已砍", "board-shows-dropped");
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

/**
 * 保存失败：原因得到焦点，填的内容还在，库里没有变；恢复后再点一次就成功。
 * rows 是这张表成功后多出的行数，rest 核对填的内容。
 */
async function failedSave(name, table, form, submit, rest, saved, rows = 1) {
  const before = await count(table);
  await mark("failsave-" + table);
  await mouse(button(submit, form()), name + "-fails");
  await wait(() => alertIn(form()) && button(submit, form()), name + "-failed");
  await pause(200);
  await verify(
    refused(form(), SAVE_ERROR) && rest() && (await count(table)) === before,
    name + "-failure-keeps-input",
  );
  await snap(name + "-failure", false);
  await mark("savesok-" + table);
  await click(submit, name + "-retry", form());
  await wait(saved, name + "-saved");
  await verify(
    (await count(table)) === before + rows,
    name + "-retry-writes-once",
  );
}

async function readFailures() {
  await seed("fail");
  await mark("break-ops_tasks");
  await nav("ops-reports");
  await wait(() => visible("读取选品任务失败：" + DB_ERROR), "tasks-failed");
  await verify(Boolean(alertIn(document)), "first-task-read-failure-is-shown");
  await snap("tasks-failed");
  // 任务列表恢复，报告还读不到。
  await mark("break-ops_reports");
  await mark("heal-ops_tasks");
  await click("重试", "tasks-retry");
  await wait(() => visible("读取选品报告失败：" + DB_ERROR), "report-failed");
  await verify(!head(), "first-report-read-failure-is-shown");
  await snap("report-failed");
  await mark("heal-ops_reports");
  await click("重试", "report-retry");
  await wait(() => button("刷新") && head(), "report-read");
  await verify(!visible("失败"), "first-read-retry-works");
  await open(FAIL, LID, 1, "lid");

  // 刷新时内容还在，编辑按钮停用，刷新按钮不丢焦点。
  const edits = ["生成新版本", "评分", "添加评分", "给出结论"];
  const enabled = () => edits.filter((name) => button(name));
  const before = sections();
  const opener = button("刷新");
  opener.focus();
  await held(async () => {
    await key("Enter");
    await wait(
      () => visible("正在刷新，" + OLD_CONTENT),
      "report-refreshing",
      2000,
    );
    await check(
      sections() === before && !enabled().length,
      "refreshing-keeps-content-and-disables-edits",
    );
    await snap("refreshing");
  });
  await wait(() => button("刷新"), "report-refreshed");
  await verify(
    focused(opener) && same(enabled(), edits),
    "refresh-button-keeps-focus",
  );
  // 读取期间把焦点移到别处，读完后不能抢走。
  await held(async () => {
    await press(opener);
    await wait(
      () => visible("正在刷新，" + OLD_CONTENT),
      "report-refreshing-again",
      2000,
    );
    figure("产品基本情况 售价").focus();
  });
  await wait(() => button("刷新"), "report-refreshed-again");
  await pause(500);
  await verify(
    focused(figure("产品基本情况 售价")),
    "refresh-does-not-steal-focus",
  );

  await mark("break-ops_reports");
  await click("刷新", "refresh-fails");
  await wait(
    () =>
      visible(`刷新失败：${DB_ERROR}${OLD_CONTENT}`) ||
      visible(`刷新失败：${DB_ERROR} ${OLD_CONTENT}`),
    "refresh-failed",
  );
  await verify(
    sections() === before && !enabled().length,
    "refresh-failure-keeps-content-and-disables-edits",
  );
  await views("refresh-failed");
  await mark("heal-ops_reports");
  await refresh("refresh-retry");
  await verify(
    !visible("刷新失败") && same(enabled(), edits),
    "refresh-retry-works",
  );

  // 换任务后先写明正在读取，不留着上一个任务的数字。
  await expand(await picker("选品任务", "switch"), "switch");
  await held(async () => {
    options()
      .find((el) => el.textContent.includes(MAIN + "（"))
      .focus();
    await key("Enter");
    await wait(() => visible("正在读取报告…"), "report-loading", 2000);
    await check(
      !head() && !document.querySelector('[data-testid="report-sections"]'),
      "loading-hides-the-last-report",
    );
    await snap("report-loading");
  });
  await open(FAIL, LID, 1, "switch-back");
  const rating = figure("评论分析 评分");
  await held(async () => {
    await press(rating);
    await wait(
      () => visible("正在读取出处…", dialog()),
      "source-loading",
      2000,
    );
    await snap("source-loading", false);
  });
  await wait(() => EVIDENCE.test(clean(dialog().innerText)), "source-loaded");
  await escapeKey();
  await wait(() => !dialog(), "source-loaded-closed");
  await verify(focused(rating), "source-says-it-is-loading");

  await mark("break-ops_evidence");
  await press(rating);
  await wait(() => visible("读取出处失败：", dialog()), "source-failed");
  await snap("source-failed", false);
  await mark("heal-ops_evidence");
  await click("重试", "source-retry", dialog());
  await wait(() => EVIDENCE.test(clean(dialog().innerText)), "source-read");
  await escapeKey();
  await wait(() => !dialog(), "source-retry-closed");
  await verify(focused(rating), "source-retry-works");
}

async function saveFailures() {
  const scores = [16, 12, 12, 16, 16, 8];
  await click("评分", "fail-score");
  await fillScores(scores, "合成理由");
  await failedSave(
    "score",
    "ops_calculations",
    scoreForm,
    "保存评分",
    () =>
      scores.every((value, i) => scoreField(i).value === String(value)) &&
      reasonField(5).value === "合成理由：执行与合规",
    () => !scoreForm() && button("综合评分 80 分：查看出处"),
  );
  await verify(visible("有条件通过", region(SCORE)), "band-of-80");

  await fillReview("示例评审甲", 4, "保存失败也要留着。", "fail-review");
  await failedSave(
    "review",
    "ops_report_reviews",
    reviewForm,
    "保存",
    () =>
      field("4", reviewForm()).checked &&
      field("意见（选填）", reviewForm()).value === "保存失败也要留着。",
    () => !reviewForm() && visible("平均 4 分（1 人）"),
  );

  // 写入成功，重新读取时失败：说明不用再提交。
  await fillReview("示例评审乙", 5, "已经写进去了。", "unread");
  afterCommand("review_ops_report", () => mark("break-ops_reports"));
  await click("保存", "unread-save", reviewForm());
  await wait(
    () => visible("已保存，但刷新失败。点「刷新」重新读取，不用再次提交。"),
    "unread-notice",
  );
  await verify(
    visible(OLD_CONTENT) &&
      !reviewForm() &&
      !button("添加评分") &&
      visible("平均 4 分（1 人）", region(TEAM)),
    "saved-but-not-read-back",
  );
  await snap("saved-but-not-read-back");
  await mark("heal-ops_reports");
  await refresh("unread-refresh");
  await verify(
    visible("平均 4.5 分（2 人）", region(TEAM)) &&
      !visible("已保存，但刷新失败") &&
      (await count("ops_report_reviews")) >= 2 &&
      (await versions("fail"))[0].reviews.length === 2,
    "refresh-shows-what-was-saved-once",
  );

  // 保存成功后重新读取期间，焦点移到别处，读完后不能抢走。
  await fillReview("示例评审丙", 3, "", "away");
  let reading = false;
  afterCommand("review_ops_report", async () => {
    await mark("hold");
    reading = true;
  });
  await click("保存", "away-save", reviewForm());
  await wait(() => reading && !reviewForm(), "away-reading", 3000);
  figure("产品基本情况 售价").focus();
  await pause(300);
  await mark("release");
  await wait(
    () => button("刷新") && visible("平均 4 分（3 人）", region(TEAM)),
    "away-read",
  );
  await pause(500);
  await verify(
    focused(figure("产品基本情况 售价")),
    "saving-does-not-steal-focus",
  );

  // 保存期间再点同一个按钮两次，也只写一份。
  await fillReview("示例评审丁", 4, "", "twice");
  const save = button("保存", reviewForm());
  const rows = await count("ops_report_reviews");
  await held(async () => {
    await mouse(save, "twice-save");
    await wait(
      () => clean(save.textContent) === "正在处理…",
      "twice-busy",
      2000,
    );
    await mark(pointAt(save));
    await mark(pointAt(save));
    await snap("saving", false);
  });
  await wait(
    () =>
      !reviewForm() &&
      button("刷新") &&
      visible("平均 4 分（4 人）", region(TEAM)),
    "twice-saved",
  );
  await verify(
    (await count("ops_report_reviews")) === rows + 1,
    "clicking-again-while-saving-writes-once",
  );

  const form = () => region("生成新版本");
  await generateForm({ 目标日销: "3" }, "fail-generate");
  await failedSave(
    "generate",
    "ops_reports",
    form,
    "生成",
    () => field("目标日销", form()).value === "3",
    () => visible("已生成第 2 版。") && showing(LID, 2),
  );

  const verdict = () => verdictForm(LID);
  await openVerdict(LID, "fail-verdict");
  await press(field("留", verdict()));
  fill(field("理由（必填）", verdict()), "先留。");
  await failedSave(
    "verdict",
    "ops_report_decisions",
    verdict,
    "保存结论",
    () =>
      field("留", verdict()).checked &&
      field("理由（必填）", verdict()).value === "先留。" &&
      visible("结论为「留」之后，平台按清单参数自动生成。", region(VETTING)),
    () => concluded(LID, "留", 2),
  );
  const label = CHECKLIST[2];
  await openItem(label, "fail-vetting");
  await press(field("已完成", region(label)));
  fill(field("备注", region(label)), "谈到九折。");
  await failedSave(
    "checklist",
    "ops_vetting_items",
    () => region(label),
    "保存",
    () =>
      field("已完成", region(label)).checked &&
      field("备注", region(label)).value === "谈到九折。" &&
      listed(label, false),
    () => !region(label) && listed(label, true),
    0,
  );
}

/** 数据变化和发货日已过：先说明，再要求生成新版本；从旧版生成不带过去的发货日。 */
async function outdatedVersions() {
  await open(FAIL, POT, 1, "pot");
  const form = () => verdictForm(POT);
  await openVerdict(POT, "stale");
  await press(field("留", form()));
  fill(field("理由（必填）", form()), "评分不错。");
  const before = await count("ops_report_decisions");
  await seed("stale");
  await errorFocus(
    "stale-verdict",
    form,
    "保存结论",
    () => button("保存结论", form()),
    () => alertIn(form()),
  );
  await verify(
    refused(form(), "数据或参数已变化，请先生成新版本。") &&
      field("留", form()).checked &&
      (await count("ops_report_decisions")) === before,
    "keep-rejected-after-data-changed",
    clean(form().innerText),
  );
  await snap("stale-verdict", false);
  await click("取消", "stale-cancel", form());
  await refresh("stale-refresh");
  await verify(
    head().includes(
      "第 1 版生成之后，数据或参数有变化。下面仍是生成时的数字，选「留」和定款之前要生成新版本。",
    ) && shown("评论分析 评分") === "4.6 星",
    "stale-version-keeps-its-numbers",
  );
  await openVerdict(POT, "stale-again");
  await verify(
    field("留", form()).disabled &&
      visible("数据或参数已变化，请先生成新版本。", form()) &&
      !field("待定", form()).disabled,
    "stale-version-cannot-be-kept",
  );
  await views("stale", () => form());
  await click("取消", "stale-again-cancel", form());
  await generate(POT, 2, {}, "fresh");
  await verify(
    shown("评论分析 评分") === "4.5 星" && !head().includes("数据或参数有变化"),
    "new-version-reads-the-new-data",
  );

  await generate(POT, 3, { [SHIP]: day(-1) }, "past");
  await verify(
    head().includes(
      `计划发货日 ${day(-1)} 已过。选「留」和定款之前，要按新的发货日生成新版本。`,
    ),
    "passed-ship-date-is-explained",
  );
  await openVerdict(POT, "past-verdict");
  await verify(
    field("留", form()).disabled &&
      visible("计划发货日已过，请按新的发货日生成新版本。", form()),
    "passed-ship-date-cannot-be-kept",
  );
  await snap("passed-ship-date", false);
  await click("取消", "past-verdict-cancel", form());
  let next = await generateForm({}, "today");
  await verify(field(SHIP, next).value === day(0), "past-date-becomes-today");
  await click("取消", "today-cancel", next);
  await generate(POT, 4, { [SHIP]: day(30) }, "ahead");
  await open(FAIL, POT, 3, "old-past");
  next = await generateForm({}, "old-past");
  await verify(
    field(SHIP, next).value === day(0),
    "past-date-of-an-old-version-is-not-carried-over",
  );
  await snap("old-version-with-past-date");
  await click("取消", "old-past-cancel", next);
}

/** 三种算不出的状态各写原因，不显示成 0。 */
async function missingStates() {
  await seed("states");
  await nav("ops-reports");
  await pick("选品任务", EARLY + "（", "early");
  await wait(
    () => visible("任务还在「报告生成中」。") && button("刷新"),
    "early-shown",
  );
  // 页面读过任务列表之后，候选才被删掉。
  await seed("vanish");
  await pick("选品任务", EMPTY + "（", "vanished");
  await wait(
    () => visible("这个任务已没有候选产品。") && button("刷新"),
    "vanished-shown",
  );
  await verify(!button("生成报告"), "state-no-candidate");
  await views("no-candidate");

  await open(STATES, SPARSE, 1, "sparse");
  const state = (title, label) => {
    const row = find("dl > div", region(title)).find(
      (el) => clean(el.querySelector("dt").textContent) === label,
    );
    return clean(row?.querySelector("dd").innerText);
  };
  const states = {
    "missing-rating": [REVIEWS, "评分", /^缺数据 \S+/],
    "missing-bsr": [PRODUCT, "BSR 排名", /^缺数据 \S+/],
    "missing-type": [LIFECYCLE, "生命周期类型", /^缺数据 搜索趋势数据/],
    "missing-search": [COMPETITION, "核心词月搜索量", /^缺数据 \S+/],
    "unavailable-transit": [LIFECYCLE, "sea 时效", /^未计算 \S+/],
    "wrong-cpc": [COMPETITION, "CPC × 倍数", /^数据有误 .*USD/],
  };
  for (const [tag, [title, label, wanted]] of Object.entries(states))
    await verify(
      wanted.test(state(title, label)),
      "state-" + tag,
      state(title, label),
    );
  const cell = find("td", region(MATRIX)).find((el) =>
    clean(el.innerText).startsWith("未计算 "),
  );
  await verify(
    Boolean(cell) && !figure("sea 淡季 毛利率") && !!figure("air 淡季 毛利率"),
    "state-unavailable-cost",
    clean(cell?.innerText),
  );
  await mark(
    "state-texts",
    find("main [data-figure]")
      .map((el) => clean(el.innerText))
      .filter((text) => /^(缺数据|未计算|数据有误)/.test(text))
      .join("\n"),
  );
  await verify(
    find("main [data-figure]").every(
      (el) => !/^(缺数据|未计算|数据有误)$/.test(clean(el.innerText)),
    ),
    "every-missing-number-has-a-reason",
  );
  await views("states-cost", () => region(COST));
  await views("states-competition", () => region(COMPETITION));
  await views("states-lifecycle", () => region(LIFECYCLE));

  // 总分够高但有一项低于最低分：G8 需人工判断。
  await score([20, 15, 9, 20, 20, 10], "low-item");
  await verify(
    gates()[7] === "G8 综合评分 需人工判断" &&
      visible("低于最低分", region(SCORE)),
    "one-dimension-below-minimum",
    gates().join("\n"),
  );
}

/** 没有放行的产品没有报告；放行后可以在页面生成。 */
async function reportAfterRelease() {
  await choose(STATES, WAITING, "waiting");
  await wait(
    () =>
      visible("这个候选产品被风险规则排除，不生成报告。原因见选品简化表。") &&
      button("刷新"),
    "excluded-without-report",
  );
  await verify(!button("生成报告"), "state-excluded-without-report");
  await snap("excluded-without-report");
  await nav("ops-shortlist");
  await pick("选品任务", STATES + "（", "waiting-shortlist");
  await release(WAITING, "waiting");
  await choose(STATES, WAITING, "waiting-back");
  await wait(
    () =>
      visible(
        "这个候选产品还没有报告。平台可以按现有数据和 Agent 已提交的文字生成。",
      ) && button("生成报告"),
    "can-generate",
  );
  await verify(
    (await versions("states", 1)).length === 0,
    "state-no-report-yet",
  );
  await views("no-report-yet");
  await click("生成报告", "first-open");
  const first = await wait(() => region("生成报告"), "first-form");
  await verify(field(SHIP, first).value === day(0), "first-report-from-today");
  await snap("first-report-form");
  await click("生成", "first-save", first);
  await wait(
    () => visible("已生成第 1 版。") && showing(WAITING, 1),
    "first-saved",
  );
  await verify(
    /^缺数据 \S+/.test(
      clean(
        find("dl > div", region(PRODUCT))
          .find((el) => el.textContent.startsWith("1688 采购价"))
          ?.querySelector("dd").innerText,
      ),
    ) && visible("Agent 没有提交这一段文字。", region(REVIEWS)),
    "report-without-analysis-or-price",
  );
  await snap("report-without-analysis");
}

/** 硬门槛未通过：满分也是淘汰，不能选「留」。 */
async function failedGate() {
  await open(STATES, HUGE, 1, "huge");
  await score([20, 15, 15, 20, 20, 10], "full-score");
  await verify(
    gates()[0] === "G1 市场与站点 未通过" &&
      visible("淘汰", region(SCORE)) &&
      visible("未通过：G1 市场与站点。", region(SCORE)) &&
      visible("硬门槛未通过，综合评分不能抵消。", region(SCORE)),
    "failed-gate-beats-a-full-score",
    [...gates(), region(SCORE).innerText].join("\n"),
  );
  const form = await openVerdict(HUGE, "huge");
  await verify(
    field("留", form).disabled &&
      focused(field("待定", form)) &&
      visible("门禁未通过，不能选「留」：G1 市场与站点。", form) &&
      visible("硬门槛可在选品简化表写理由放行，再生成新版本。", form),
    "failed-gate-cannot-be-kept",
    clean(form.innerText),
  );
  await snap("failed-gate-verdict", false);
  await click("取消", "huge-cancel", form);
  await views("failed-gate", () => region(GATES), true);
}

/** 铁路只有淡季报价：旺季那一格写明算不出，最晚发货日跳过没有报价的旺季并提醒。 */
async function withoutPeakQuote() {
  await generate(HUGE, 2, { [PEAK]: day(118) }, "rail");
  const skipped = `${day(90)} 至 ${day(100)} 属于旺季，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚`;
  const text = clean(region(LIFECYCLE).innerText);
  await verify(
    shown("生命周期 rail 最晚发货日") === day(89) &&
      text.includes(`rail 最晚发货日：${skipped}。`) &&
      Boolean(figure("rail 淡季 毛利率")) &&
      !figure("rail 旺季 毛利率") &&
      visible(MATRIX + SCROLLS),
    "latest-ship-date-without-a-peak-quote",
    text,
  );
  await source(() => figure("生命周期 rail 最晚发货日"), "rail", [
    `最晚发货日 ${day(89)} 属于淡季，按淡季报价时效 ${day(107)} 到仓：18 天`,
    params("freight_quote/rail/off_peak", -400),
    `${skipped}：11 天`,
    params("cost_rule/season", 90),
  ]);
  await views("three-channels", () => region(MATRIX));
  await views("without-peak-quote", () => region(LIFECYCLE));
}

/** 名称很长、十二个候选、十五个版本。 */
async function longNames() {
  await seed("wide");
  await refresh("wide-refresh");
  await open(WIDE, LONG, 15, "long");
  await verify(
    (await versions("wide")).length === 15 && Boolean(button("与其他版本对比")),
    "fifteen-versions",
  );
  await views("long-names", undefined, true);
  await views("long-analysis", () => region(REVIEWS));
  await size(true);
  for (const [label, tag, total] of [
    ["候选产品", "candidates", 12],
    ["版本", "versions", 15],
  ]) {
    await expand(await picker(label, tag), tag);
    await verify(
      options().length === total &&
        options().every((el) => el.scrollWidth <= el.clientWidth + 1),
      `all-${tag}-listed`,
    );
    await snap(tag + "-listed", false);
    await escapeKey();
    await wait(() => !options().length, tag + "-closed");
  }
  await size(false);
  await click("与其他版本对比", "long-compare");
  await wait(
    () => visible("第 14 版 → 第 15 版", region("版本对比")),
    "long-compared",
  );
  await views("long-comparison", () => region("版本对比"));
  await click("收起对比", "long-compare-close");
  const form = await openVerdict(LONG, "long");
  await views("long-verdict", () => form);
  await click("取消", "long-cancel", form);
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
  const box = el.getBoundingClientRect();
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

/** 只用键盘评分、给意见、选结论、更新一条清单。页内跳转按钮让键盘不用走完整页。 */
async function keyboardOnly() {
  await seed("keys");
  await open(KEYS, STRAW, 1, "keys");
  await size(true);
  await theme(true);
  field("选品任务").focus();
  const jump = () => region("跳转到");

  await enter("综合评分", "kb-jump-score", jump);
  await verify(
    focused(document.getElementById("report-score")),
    "keyboard-jumps-to-a-section",
  );
  await enter("评分", "kb-score");
  await wait(() => focused(scoreField(0)), "kb-score-form", 2000);
  for (const [index, value] of [18, 13, 13, 17, 17, 9].entries()) {
    await tabTo(() => scoreField(index), "kb-score-" + index);
    await type(String(value));
    await tabTo(() => reasonField(index), "kb-reason-" + index);
    await type("68");
  }
  await snap("keyboard-score", false);
  await enter("保存评分", "kb-score-save", scoreForm);
  await wait(
    () =>
      !scoreForm() &&
      button("综合评分 87 分：查看出处") &&
      focused(button("重新评分")),
    "kb-scored",
  );
  await verify(true, "keyboard-saves-the-score");

  await enter("添加评分", "kb-review");
  const name = () => field("评审人姓名（自填）", reviewForm());
  await wait(() => focused(name()), "kb-review-form", 2000);
  await type("68");
  await tabTo(() => field("1", reviewForm()), "kb-review-rating");
  const outline = (value) => {
    settle();
    const { outlineStyle, outlineWidth } = getComputedStyle(
      field(value, reviewForm()),
    );
    return `${value} 分的焦点框：${outlineStyle} ${outlineWidth}`;
  };
  const byTab = outline("1");
  await verify(
    !byTab.includes("none"),
    "rating-reached-by-tab-is-marked",
    byTab,
  );
  await snap("keyboard-rating-tab", false);
  await key("Space");
  for (let step = 0; step < 3; step++) await key("Right");
  await verify(
    field("4", reviewForm()).checked && focused(field("4", reviewForm())),
    "arrow-keys-pick-a-rating",
  );
  const byArrow = outline("4");
  await snap("keyboard-rating-arrows", false);
  if (byArrow.includes("none")) ringless = document.activeElement;
  await defect(
    Boolean(ringless),
    "no-focus-ring-after-arrow-keys",
    [byTab, byArrow].join("\n"),
  );
  await tabTo(() => field("意见（选填）", reviewForm()), "kb-review-comment");
  await type("2026");
  await snap("keyboard-review", false);
  await enter("保存", "kb-review-save", reviewForm);
  await wait(
    () =>
      !reviewForm() &&
      visible("平均 4 分（1 人）") &&
      focused(button("添加评分")),
    "kb-reviewed",
  );
  await verify(true, "keyboard-saves-a-review");

  await enter("给出结论", "kb-verdict");
  const form = () => verdictForm(STRAW);
  await wait(() => focused(field("留", form())), "kb-verdict-form", 2000);
  await key("Space");
  await tabTo(() => field("理由（必填）", form()), "kb-verdict-reason");
  await type("68");
  await snap("keyboard-verdict", false);
  await enter("保存结论", "kb-verdict-save", form);
  await wait(
    () => concluded(STRAW, "留", 1) && focused(button("修改结论")),
    "kb-concluded",
  );
  await verify(head().includes("排雷中"), "keyboard-saves-the-verdict");

  await enter(`更新「${CHECKLIST[0]}」`, "kb-vetting");
  const item = () => region(CHECKLIST[0]);
  await wait(() => focused(field("已完成", item())), "kb-vetting-form", 2000);
  await key("Space");
  await tabTo(() => field("备注", item()), "kb-vetting-note");
  await type("3");
  await snap("keyboard-checklist", false);
  await enter("保存", "kb-vetting-save", item);
  await wait(
    () =>
      !item() &&
      listed(CHECKLIST[0], true) &&
      focused(button(`更新「${CHECKLIST[0]}」`)),
    "kb-vetted",
  );
  await verify(
    visible("已完成 1 / 5", region(VETTING)),
    "keyboard-updates-the-checklist",
  );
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
  await open(KEYS, STRAW, 1, "backup");
  const before = document.querySelector("main").innerText;
  const reports = await count("ops_reports");
  await mark("keep-backup");
  await nav("data");
  await click("创建备份", "backup-create");
  await wait(() => visible("备份已完成"), "backup-created");

  // 备份之后再改结论、加评分、加版本，恢复后都回到备份时的样子。
  await open(KEYS, STRAW, 1, "later");
  await review("示例评审乙", 1, "备份之后写的。", "later-review");
  await conclude(STRAW, 1, "待定", "备份之后改的。", "later");
  await generate(STRAW, 2, { 目标日销: "5" }, "later-version");
  const later = await changed("backup");
  await verify(
    ["ops_report_reviews", "ops_report_decisions", "ops_reports"].every(
      (table) => later.includes(table),
    ),
    "changed-after-the-backup",
    later.join("\n"),
  );

  await nav("data");
  await click("从备份恢复", "restore-open");
  await wait(() => visible("确认恢复备份", dialog()), "restore-question");
  await snap("restore-question");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  const left = await changed("backup");
  await verify(!left.length, "restore-brings-back-every-row", left.join("\n"));
  await open(KEYS, STRAW, 1, "restored");
  await verify(
    document.querySelector("main").innerText === before &&
      (await count("ops_reports")) === reports,
    "restored-report-reads-the-same",
  );
  await snap("restored-report");
  await open(MAIN, MAT, 3, "restored-main");
  await verify(
    concluded(MAT, "留", 3) &&
      Boolean(button("综合评分 87 分：查看出处")) &&
      visible("已完成 4 / 5", region(VETTING)),
    "restored-score-verdict-and-checklist",
  );
  await snap("restored-verdict", false);
  await everyNumber();
}

const phases = [
  async () => {
    await firstReport();
    await sixSections();
    await numbers();
    await sources();
    await secondVersion();
  },
  async () => {
    await scoring();
    await gateStrip();
    await teamReviews();
    await keepWithoutOwner();
  },
  async () => {
    await otherVerdicts();
    await checklist();
  },
  async () => {
    await afterRestart();
    const before = await versions("main");
    const texts = [];
    for (const no of [1, 2]) {
      await open(MAIN, MAT, no, "before-" + no);
      texts.push(sections());
    }
    await newRate();
    await versionsAfterRate(before, texts);
    await confirmAgain();
    await open(MAIN, MAT, 1, "read-only");
    await fromOldVersion(texts);
    await latestShipDates();
  },
  async () => {
    await permissions();
    await revokeAndRelease();
    await excludeByP2();
    await onlyProduct();
  },
  async () => {
    await readFailures();
    await saveFailures();
    await outdatedVersions();
  },
  async () => {
    await missingStates();
    await reportAfterRelease();
    await failedGate();
    await withoutPeakQuote();
    await longNames();
  },
  keyboardOnly,
  backupAndRestore,
];

run(async () => {
  if (PHASE > 1) await seed("state");
  await phases[PHASE - 1]();
  if (narrow.size)
    await mark(
      "defect-tables-cut-off-at-900x600",
      [...narrow].map((line) => line.join(" ")).join("\n"),
    );
  stage = "failed-" + failed.length;
  if (failed.length) throw Error(failed[0]);
});
