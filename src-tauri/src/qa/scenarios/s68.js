// phases: 10
// 选品报告、综合评分与团队评审（#68）。种子只准备任务、候选、证据、参数和已确认的费率，
// 报告由任务进入待评审时自动生成，或在页面点「生成新版本」。
// 1 加载与空状态，自动生成报告，从看板打开，六部分、出处和另算的数字，内容相同不加版本。
// 2 评分填错和结论被拒时的焦点，六项评分、门禁、多人评分，没有绑定负责人时选「留」。
// 3 其余产品待定和砍，任务进入排雷中，逐条更新清单。
// 4 重启后都在；绑定负责人，确认新费率并一键重算，旧版逐字不变，两版对比，最晚发货日三种情形。
// 5 绑定的是别人、读不到钥匙串；评审中撤销放行、P2 判为「排除」时的阶段联动，排除着直接选「砍」。
// 6 离开没保存的表单：继续编辑、放弃并离开、保存后离开；评分的边界和四个档位。
// 7 读取中，读取、刷新、对比、保存失败与重试，重复点击，不抢焦点，数据变化和发货日已过。
// 8 没有报告、没有候选、缺数据、未计算、数据有误、门禁未通过、旺季没有报价、长名称、多版本和多候选。
// 9 只用键盘评审、跳转、看依据、对比和「砍」。
// 10 备份与恢复，恢复后把两份报告的每个数字都点开，核对出处里的数和页面上的一致。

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
const OVEN = product(45, "示例隔热手套");
const SPOON = product(46, "示例量勺");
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
const DRAFT = node("450:451");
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
const NO_BATCH = "还没有人保存过首批方案。";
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
 * 本次才发现、已经写进结果的产品缺陷。出现时留下截图和说明，不判失败，好让其余步骤跑完。
 * 两个平台都是 absent- 时说明已经修好，应改成 verify。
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
/** 用真实的鼠标点。点击时焦点在哪里由 WebView 决定，记在日志里，也返回给调用的人。 */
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
  return at;
}
const inView = (el) => {
  const { top, bottom } = el.getBoundingClientRect();
  return top >= 0 && bottom <= innerHeight;
};
/** 标为填错，而且说明里写着原因。单选按钮的标记可能在整组上，日期框另有格式提示。 */
const blamed = (el, message) =>
  [el, el?.closest("fieldset, [role='radiogroup']")].some(
    (owner) =>
      owner?.getAttribute("aria-invalid") === "true" &&
      (owner.getAttribute("aria-describedby") ?? "")
        .split(" ")
        .some(
          (id) => clean(document.getElementById(id)?.innerText) === message,
        ),
  );
/** 最多等两秒。到时还不成立也往下走，由断言判断。 */
async function soon(ok) {
  for (let tries = 0; tries < 20 && !ok(); tries++) await pause(100);
  return Boolean(ok());
}
/** 提交之后两秒内，焦点要移到出错的输入框，整个看得见，原因写在它下面。 */
async function blames(at, message, tag) {
  const right = await soon(
    () => blamed(at(), message) && focused(at()) && inView(at()),
  );
  const { activeElement: el } = document;
  const now = ["aria-invalid", "aria-describedby"].map((name) =>
    el.getAttribute(name),
  );
  const reasons = find('[role="alert"]').map((line) => clean(line.innerText));
  await verify(
    right,
    tag,
    [message, el.tagName, nameOf(el), ...now, ...reasons].join("\n"),
  );
}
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
const CHANGES = "有变化的数字";
/** 放不下的表格要写明可以左右滚动，系统可能不显示滚动条。没有名称的表格不写，必须放得下。 */
const scrolls = (name) =>
  Boolean(name) &&
  visible(
    name === CHANGES
      ? "下面的表格可左右滚动。"
      : name + "（窗口较窄时可左右滚动）",
  );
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
/** 右边被截掉又没有说明的表格，和放得下却写着可以滚动的表格。 */
const cutOff = () =>
  find("main .overflow-x-auto").filter((el) =>
    scrolls(nameOf(el))
      ? el.scrollWidth <= el.clientWidth
      : el.scrollWidth > el.clientWidth + 1,
  );
/** 写明了可以左右滚动的表格，记下差多少像素。 */
const wider = new Map();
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
 * 横向溢出，按钮里的文字没有高出边框，表格放得下或写明了可以滚动。target 是要滚到的位置。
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
      for (const el of find("main .overflow-x-auto")) {
        const line = `${innerWidth} 表格 ${nameOf(el)} ${el.scrollWidth} : ${el.clientWidth}`;
        if (cutOff().includes(el)) found.add(line);
        else if (scrolls(nameOf(el))) wider.set(line, name);
      }
      const look = `${small ? "small" : "large"}-${dark ? "dark" : "light"}`;
      await snap(`${name}-${look}`, !target);
    }
  }
  await theme(false);
  await size(false);
  await verify(!found.size, "fits-" + name, [...found].join("\n"));
}

/** 过渡动画没有结束时读到的样式不准，先结束它们。 */
function settle() {
  for (const animation of document.getAnimations())
    if (animation.effect?.getComputedTiming().endTime !== Infinity)
      animation.finish();
}
let canvas;
/** 在 1×1 的画布上叠一层颜色，返回叠加后的 [r, g, b]。 */
function paint(color, alpha = 1) {
  canvas ??= document
    .createElement("canvas")
    .getContext("2d", { willReadFrequently: true });
  // 浏览器不认识的颜色会被忽略，仍是前一个颜色，这里要能发现。
  canvas.fillStyle = "#010203";
  canvas.fillStyle = color;
  if (canvas.fillStyle === "#010203") throw Error("unknown-color");
  canvas.globalAlpha = alpha;
  canvas.fillRect(0, 0, 1, 1);
  return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
}
/** WCAG 2 的对比度，从 1 到 21。 */
function contrast(...colors) {
  const [low, high] = colors
    .map((rgb) => {
      const [r, g, b] = rgb.map((value) => {
        const part = value / 255;
        return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    })
    .sort((a, b) => a - b);
  return (high + 0.05) / (low + 0.05);
}
/** 门禁条每段文字与背景的对比度，两种主题都不低于 4.5。背景按层叠加，包括半透明的。 */
async function gateContrast(tag) {
  const rows = [];
  for (const dark of [false, true]) {
    await theme(dark);
    settle();
    for (const el of find("li button *", region(GATES))) {
      const text = clean(
        [...el.childNodes].map((node) => node.data ?? "").join(""),
      );
      if (!text) continue;
      const layers = [];
      for (let node = el; node; node = node.parentElement) layers.unshift(node);
      let back = paint("#fff");
      for (const layer of layers)
        back = paint(getComputedStyle(layer).backgroundColor);
      const front = paint(getComputedStyle(el).color);
      const line = `${dark ? "深色" : "浅色"} ${text} 文字 ${front} 背景 ${back}`;
      rows.push([contrast(front, back), line]);
    }
  }
  await theme(false);
  rows.sort(([left], [right]) => left - right);
  const lines = rows.map(([ratio, line]) => `${ratio.toFixed(2)} ${line}`);
  await mark("contrast-" + tag, [...new Set(lines)].join("\n"));
  await verify(
    rows.length >= 54 && rows[0][0] >= 4.5,
    "gate-text-contrast-" + tag,
    lines.slice(0, 5).join("\n"),
  );
}

/** 能点的按钮用正文的颜色，不能像停用的那样是灰字。 */
async function usable(name, tag) {
  settle();
  const ink = (el) => el && paint(getComputedStyle(el).color).join();
  const [now, normal] = [button(name), document.querySelector("main")].map(ink);
  await verify(now === normal, "usable-button-" + tag, `${now} ${normal}`);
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
async function pick(label, part, tag, by = "Enter") {
  const target = await picker(label, tag);
  if (target.textContent.includes(part)) return;
  await expand(target, tag);
  const option = await wait(
    () => options().find((el) => el.textContent.includes(part)),
    tag + "-option",
  );
  option.focus();
  await key(by);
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
/** 点开第 no 项门禁，核对结论和依据。 */
const gateSource = (no, tag, parts, picture) =>
  source(() => find("li button", region(GATES))[no - 1], tag, parts, picture);
const alertIn = (scope) => find('[role="alert"]', scope)[0];
/** 平台没有接受：原因写在表单底部，焦点就在它上面，看得见。填错时见 blames。 */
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
/**
 * 到仓后在库 10 天的单件仓储费和资金占用。月费 1–9 月 0.78、10–12 月 2.40 USD/ft³，月利率 2%。
 */
function holding(arrival, landed) {
  const volume = (18 * 12 * 2) / (2.54 ** 3 * 1728);
  let [months, storage] = [0, 0];
  for (let offset = arrival; offset < arrival + 10; offset++) {
    const [year, month] = day(offset).split("-").map(Number);
    const share = 1 / new Date(Date.UTC(year, month, 0)).getUTCDate();
    months += share;
    storage += share * (month < 10 ? 0.78 : 2.4);
  }
  return { storage: volume * storage, capital: landed * 0.02 * months };
}
/** 三档情景：进入 Top5 的目标月销量乘 0.7、1.05、1.3，各有基准和压力（七项冲击同时发生）。 */
function scenarios(ship, rate, fee) {
  const base = unit({ rate, fee });
  const { storage, capital } = holding(ship + 2, base.landed);
  const extra = storage + capital;
  const hit = unit({
    rate: rate * 1.2,
    fee,
    price: 12.39 * 0.95,
    buy: 8.69 * 1.1,
    fx: 7 * 0.97,
  });
  const rows = [
    ["基准", base, base.gross - 1 - 0.01 - extra, 1],
    ["压力", hit, hit.gross - 1.2 - 0.03 - extra, 0.7],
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
      [`${tier} 月销量`, units, 1, "件"],
      ...rows.flatMap(([name, { price }, profit, kept]) => [
        [`${tier} ${name} 单件利润`, profit, 4, "USD"],
        [`${tier} ${name} 净利率`, (profit / price) * 100, 1, "%"],
        [`${tier} ${name} 月利润`, profit * units * kept, 4, "USD"],
      ]),
    ];
  });
}
/** 到仓后几天上架：平时 7 天，10–12 月到仓 14 天。 */
const receive = (arrival) => (Number(day(arrival).slice(5, 7)) >= 10 ? 14 : 7);
/**
 * 从旺季开始日往前逐日找，取能在这天或之前上架的最晚一天。T+90 起是旺季。海运淡季报价到
 * T+60，之后用计划发货日 ship 那天有效的报价估算；铁路没有旺季报价。
 */
function latestShip(channel, ship, start) {
  for (let offset = start; offset > start - 200; offset--) {
    const peak = offset >= 90;
    const quoted = (on) =>
      channel === "rail" ? !peak : peak || channel === "air" || on < 60;
    if (!quoted(offset) && !quoted(ship)) continue;
    const arrival =
      offset + ({ air: 2, rail: 18 }[channel] ?? (peak ? 30 : 23));
    if (arrival + receive(arrival) <= start) return day(offset);
  }
}
/** expected 每项是名称、另算的数、显示几位小数和单位。 */
async function numbersMatch(expected, tag) {
  const wrong = expected.filter(
    ([name, value, digits, suffix]) =>
      !near(shown(name), value, digits) || !shown(name).endsWith(suffix),
  );
  await verify(
    expected.length && !wrong.length,
    tag,
    wrong.map(([name, value]) => `${name} ${shown(name)} ${value}`).join("\n"),
  );
}
/** 一格成本的全部费用项。ship 是发货日，rate 是头程每公斤单价，fee 是配送费。 */
function costCell(column, ship, transit, rate, fee) {
  const cell = unit({ rate, fee });
  const { storage, capital } = holding(ship + transit, cell.landed);
  return [
    ["单件头程", cell.freight, 4, "CNY"],
    ["时效", transit, 0, "天"],
    ["关税", 0, 4, "USD"],
    ["到岸成本", cell.landed, 4, "USD"],
    ["FBA 配送费", fee, 4, "USD"],
    ["佣金", 12.39 * 0.15, 4, "USD"],
    ["盈亏平衡点", cell.breakEven, 4, "USD"],
    ["毛利", cell.gross, 4, "USD"],
    ["毛利率", cell.margin * 100, 1, "%"],
    ["ROI", (cell.gross / cell.landed) * 100, 1, "%"],
    ["单件在库仓储费", storage, 4, "USD"],
    ["入库配置费", 0, 4, "USD"],
    ["资金占用成本", capital, 4, "USD"],
    ["单件完整成本", cell.breakEven + storage + capital, 4, "USD"],
    // 每天卖 2 件，周转 40 天。
    ["压款", cell.landed * 7 * 2 * 40, 4, "CNY"],
    // 售价的 55% 扣掉配送费和头程，折成人民币。
    ["采购价上限", (12.39 * 0.55 - fee) * 7 - cell.freight, 4, "CNY"],
  ].map(([name, ...rest]) => [`${column} ${name}`, ...rest]);
}
/** 两个渠道淡旺季的四格。 */
const matrix = (ship, offPeakFee) => [
  ...costCell("air 淡季", ship, 2, 9, offPeakFee),
  ...costCell("air 旺季", ship, 2, 12, 4.4),
  ...costCell("sea 淡季", ship, 23, 4, offPeakFee),
  ...costCell("sea 旺季", ship, 30, 7, 4.4),
];

const params = (key, from, to) =>
  `${key} 第 1 版（${day(from)} 起${to === undefined ? "" : `，至 ${day(to)} 前`}）`;
const FEE = "fba_fulfillment_fee/general/standard/off_peak_usd";

async function firstReport() {
  await held(async () => {
    await nav("ops-reports");
    await wait(() => visible("正在读取选品任务…"), "tasks-loading", 3000);
    await snap("loading");
  });
  await wait(() => visible("还没有带候选产品的选品任务。"), "no-tasks");
  await verify(
    (await count("ops_tasks")) === 0 &&
      visible(
        "还没有带候选产品的选品任务。在任务看板新建任务，Agent 提交候选产品并推进到「待评审」后，平台为每个候选产品生成一份报告。",
      ),
    "state-no-task",
    clean(document.querySelector("main").innerText),
  );
  await views("no-tasks");
  await usable("刷新", "no-tasks");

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
  await numbersMatch(matrix(30, 4.2), "unit-costs-recalculated");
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
  // 单件成本取自哪次试算，配送费、头程、佣金率用的是哪一版，都要写在这里。
  const rates = [
    /平台计算（selection\.scenarios，\d{4}-\d{2}-\d{2}）/,
    /单件成本取自成本试算 \S+/,
    params(FEE, -400, 45),
    params("freight_quote/air/off_peak", -400),
    params("referral_rate/sample", -400),
    params("exchange_rate/USD_CNY", -400),
    params("selection.costPlan/US/B0TEST0001", -400),
    params("selection.microPlan/US/B0TEST0001", -400),
  ];
  await source(
    number("目标 基准 单件利润"),
    "scenario-profit",
    ["目标/基准单件成本：8.58", ...rates],
    true,
  );
  await source(number("目标 压力 月利润"), "stressed-monthly-profit", [
    ...rates,
    params("screen_rule/top5_target_factor", -400),
    params("screen_rule/sensitivity_first_leg_change", -400),
    params("screen_rule/sensitivity_volume_change", -400),
  ]);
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

/**
 * 出处里有没有页面上的这个数：相差不超过页面显示精度的一半，百分数对应原始比率，日期逐字相同。
 */
function sameNumber(page, origin) {
  const date = page.match(/\d{4}-\d{2}-\d{2}/);
  if (date) return origin.includes(date[0]);
  const [, sign, digits, percent] = page.match(
    /([-+]?)(\d[\d,]*(?:\.\d+)?)(%)?/,
  );
  const wanted = Number(sign.replace("+", "") + digits.replace(/,/g, ""));
  const half = 0.5 * 10 ** -(digits.split(".")[1] ?? "").length + 1e-9;
  return (origin.match(/-?\d+(\.\d+)?/g) ?? []).some(
    (value) => Math.abs(value * (percent ? 100 : 1) - wanted) <= half,
  );
}
/**
 * 六部分里的每个数字、六项判断、证据和计算逐个点开：出处说的是它自己，写着的数和页面上的
 * 一致，关上后焦点回到原处。
 */
async function everyNumber(tag, least) {
  const opened = find(
    'button[aria-label$="：查看出处"]',
    document.querySelector('[data-testid="report-sections"]'),
  );
  const [wrong, evidenceOnly, words] = [[], [], []];
  let [compared, checks] = [0, 0];
  for (const el of opened) {
    const name = el.getAttribute("aria-label").replace("：查看出处", "");
    const page = clean(el.textContent);
    el.focus();
    el.click();
    const text = await wait(() => {
      const now = clean(dialog()?.innerText);
      return now.startsWith("出处：") && !now.includes("正在读取出处…") && now;
    }, "every-number-opens");
    const heading = clean(find("h2", dialog())[0].textContent);
    const title = heading.slice("出处：".length).replace(" · ", " ");
    // 指标写在「数值」一行，算出来的单独一行，门槛里的数写在明细里。
    const own = text.match(/数值：(\S+)/)?.[1];
    const bold = clean(
      find("p.font-medium.tabular-nums", dialog())[0]?.innerText,
    );
    // 明细多于 12 项时是折叠的，所以不用只找看得见的元素的 find。
    const listed = [...dialog().querySelectorAll("details li")].map((line) =>
      clean(line.textContent).split("：").at(-1),
    );
    button("关闭", dialog()).click();
    await wait(() => !dialog() && focused(el), "every-number-closes", 3000);
    let right = (name + " ").startsWith(title + " ");
    if (/ 不?符合$/.test(name)) {
      checks++;
      right &&=
        page === `${name.endsWith(" 不符合") ? "✗" : "✓"} ${title}` &&
        text.includes(page.startsWith("✓") ? "✓ 符合：" : "✗ 不符合：") &&
        /判断：\S.* · \d{4}-\d{2}-\d{2} \d{2}:\d{2}/.test(text);
    } else {
      right &&= CITED.test(text);
      const origin = own ?? (bold || listed.join(" "));
      if (/ (证据|计算) \d+$/.test(name)) {
        // 只是证据或计算的入口，页面上没有数。
      } else if (!origin) evidenceOnly.push(name);
      else if (!/\d/.test(page)) words.push(`${name} | ${page} | ${origin}`);
      else {
        compared++;
        right &&= sameNumber(page, origin);
      }
    }
    if (!right) wrong.push([name, page, text].join(" | "));
  }
  await mark(`numbers-in-${tag}-${opened.length}-compared-${compared}`);
  // 市场样本只引用原始记录，出处里没有单独的数；抽样表和价格段另外逐个核对过。
  await mark("without-own-number-" + tag, evidenceOnly.join("\n"));
  if (words.length) await mark("words-in-" + tag, words.join("\n"));
  await verify(
    compared >= least &&
      checks === 6 &&
      !wrong.length &&
      evidenceOnly.every((name) => /^B0TEST\d{4} |售价/.test(name)),
    "every-number-has-a-source-" + tag,
    [...wrong, ...evidenceOnly].join("\n"),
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
  await verify(before[0] === behind[0], "layout-stays-behind-a-dialog", note);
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
      latestShip("sea", 30, 80) === day(50) &&
      latestShip("air", 30, 80) === day(71),
    "latest-ship-date-recalculated",
  );
  const detail = await source(
    () => figure("生命周期 sea 最晚发货日"),
    "latest-ship",
    [
      `最晚发货日 ${day(50)} 属于淡季，按淡季报价时效 ${day(73)} 到仓：23 天`,
      `${day(73)} 到仓，收货后 ${day(80)} 上架：7 天`,
      params("freight_quote/sea/off_peak", -400, 60),
      params("cost_rule/season", -400, 90),
      params("replenish_rule/receive_days", -400),
    ],
  );
  await verify(
    !detail.includes("是=1"),
    "latest-ship-hides-internal-codes",
    detail,
  );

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
  // 有风险、没有判断、低于最低分时的依据，见后面几个阶段的 gateSource。
  const parts = [
    ["结论：通过", "市场分层", "Top100 月销量：55450 件", PARAM, EVIDENCE],
    ["结论：通过", "风险分级"],
    ["结论：通过", "CPC", "建议 CPC：0.61 USD", PARAM, EVIDENCE],
    ["结论：通过", "垄断系数", "Amazon 自营", PARAM, EVIDENCE],
    ["结论：通过", "未记录首发 SKU 方案，须人工核对。"],
    ["结论：通过", "风险分级"],
    ["结论：通过", "微小市场财务 结论：不适用；非微小市场不套用"],
    ["结论：通过"],
    ["结论：未开始", "定款并采购后才开始测品，不影响定款。"],
  ];
  for (const [index, expected] of parts.entries())
    await gateSource(
      index + 1,
      "gate-" + (index + 1),
      expected,
      [3, 6, 8].includes(index),
    );
  await gateContrast("all-passed");
  await usable("打开选品简化表", "below-the-gates");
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
  const name = () => field(NAME, reviewForm());
  const rejected = async (at, message, tag) => {
    await mouse(button("保存", reviewForm()), tag);
    await blames(at, message, tag);
  };
  await rejected(name, "请填写评审人姓名。", "review-needs-a-name");
  await snap("review-without-a-name", false);
  fill(name(), "示例评审甲");
  await rejected(
    () => field("1", reviewForm()),
    "请选择 1 到 5 分。",
    "review-needs-a-rating",
  );
  await snap("review-without-a-rating", false);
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
    name,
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
  await blames(
    () => field("留", form()),
    "请选择留、待定或砍。",
    "verdict-needs-a-choice",
  );
  await snap("verdict-without-a-choice", false);
  await mouse(field("留", form()), "verdict-keep");
  await mouse(button("保存结论", form()), "verdict-bare");
  await blames(
    () => field("理由（必填）", form()),
    "请填写理由。",
    "verdict-needs-a-reason",
  );
  await snap("verdict-without-a-reason", false);
  fill(field("理由（必填）", form()), reason);
  await size(true);
  await errorFocus(
    "verdict",
    form,
    "保存结论",
    () => button("保存结论", form()),
    () => field(OWNER, form()),
  );
  await verify(
    blamed(field(OWNER, form()), "请确认你是负责人，再保存结论。") &&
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
  await blames(
    () => field("备注", form),
    "请填写备注，写明按哪一版报告核对了利润。",
    "profit-check-needs-a-note",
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
  find("tbody tr", region(CHANGES)).map((row) =>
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
  await numbersMatch(matrix(45, 5.2), "unit-costs-with-the-new-fee");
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
  find("tbody tr", region(CHANGES))
    .find((row) => row.innerText.includes("三档情景"))
    .scrollIntoView({ block: "center" });
  await snap("comparison-scenarios", false);
  await verify(
    profits.length === 18 &&
      profits.every(
        ([, , , param]) =>
          param.includes(FEE) && dated.every((part) => param.includes(part)),
      ),
    "comparison-names-the-rate-behind-every-scenario",
    profits.map((row) => row.join(" | ")).join("\n"),
  );
  // 同一个数字，对比和正文用同样的名称，例如「目标 压力 月利润」。
  const renamed = profits.filter(([name]) => {
    const [label, , , tier, , kind] = name.split(" ");
    return !figure(`${tier} ${kind} ${label}`);
  });
  await verify(
    !renamed.length && visible("压力（七项冲击同时发生）："),
    "comparison-and-report-use-the-same-names",
    renamed.map(([name]) => name).join("\n"),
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
  await generate(MAT, 5, { [SHIP]: day(45), [PEAK]: day(122) }, "requote");
  let missing = says([
    `sea 最晚发货日：${day(89)} 按淡季报价估算；该报价 ${day(60)} 失效，发货前要重新询价。`,
  ]);
  await verify(
    !missing.length &&
      shown("生命周期 sea 最晚发货日") === latestShip("sea", 45, 122) &&
      shown("生命周期 air 最晚发货日") === latestShip("air", 45, 122) &&
      latestShip("sea", 45, 122) === day(89) &&
      latestShip("air", 45, 122) === day(113),
    "latest-ship-date-on-an-expiring-quote",
    missing.join("\n"),
  );
  await source(
    () => figure("生命周期 sea 最晚发货日"),
    "requote",
    [
      `最晚发货日 ${day(89)} 属于淡季，按淡季报价时效 ${day(112)} 到仓；该报价 ${day(60)} 失效，发货前要重新询价：23 天`,
      params("freight_quote/sea/off_peak", -400, 60),
      `${day(112)} 到仓，收货后 ${day(119)} 上架：7 天`,
      `再晚一天（${day(90)}）属于旺季，按旺季报价时效 ${day(120)} 到仓、${day(127)} 上架，晚于 ${day(122)}：30 天`,
      params("freight_quote/sea/peak", -400),
    ],
    true,
  );
  await views("latest-ship", () => region(LIFECYCLE));

  await generate(MAT, 6, { [SHIP]: day(70), [PEAK]: day(122) }, "gap");
  missing = says([
    `sea 最晚发货日：${day(60)} 至 ${day(89)} 属于淡季，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚。`,
  ]);
  await verify(
    !missing.length &&
      shown("生命周期 sea 最晚发货日") === latestShip("sea", 70, 122) &&
      latestShip("sea", 70, 122) === day(59),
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
  await revokeHere(item, tag);
}
async function revokeHere(item, tag) {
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
const UNRELEASED = "P1 电子产品：没有放行，备注：说明里提到配套充电底座";
const TO_RELEASE = "在选品简化表写理由放行后可以继续评审";
/**
 * 有报告之后才被排除的产品：写明是哪条风险、为什么、接下来能做什么，并说明下面第 no 版的门禁
 * 和数字仍是生成时的结果。next 为空表示已经没有下一步。
 */
async function explainsExclusion(who, reason, next, no, tag) {
  const text = head();
  const parts = [
    who + "已被风险规则排除，不能选「留」，也不再生成新版本。",
    "这个产品的排除原因（风险分级规则）： " + reason,
    next,
    `下面的门禁和数字仍是第 ${no} 版生成时的结果，没有算入排除和之后的变化。`,
  ];
  await verify(
    parts.every((part) => text.includes(part)) &&
      (next || ![TO_RELEASE, "不能改判"].some((part) => text.includes(part))) &&
      !button("生成新版本"),
    tag,
    [...parts.filter((part) => !text.includes(part)), text].join("\n"),
  );
}

/** 评审中撤销放行：其余产品都有结论时任务当时就往下走，重新放行后继续评审。 */
async function revokeAndRelease() {
  await conclude(PAD, 1, "留", "数字都达标。", "pad");
  await verify(head().includes("待评审"), "waits-for-the-other-product");
  await open(RELEASE, BOX, 1, "box");
  await gateSource(2, "released-gate", [
    "结论：通过",
    "风险分级：已放行，已核实不含充电底座，只是普通配件",
    "风险 electronics（P1）：1 项",
    params("screen_rule/risk_levels", -400),
  ]);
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
  await explainsExclusion(
    "这个产品",
    UNRELEASED,
    TO_RELEASE + "；确定不做就选「砍」，任务不用再等它。",
    1,
    "report-explains-the-exclusion",
  );
  await verify(
    field("候选产品").textContent.includes("（已排除）") &&
      gates()[1] === "G2 场景与类目 通过",
    "gates-stay-as-generated",
    gates().join("\n"),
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
  // 带着待判定的风险生成一版，G6 写明是哪一项。
  await generate(TRAY, 2, {}, "tray-second");
  await verify(
    gates()[5] === "G6 准入与实现 待处理",
    "pending-p2-keeps-its-gate-open",
    gates().join("\n"),
  );
  await gateSource(
    6,
    "pending-p2-gate",
    [
      /结论：待处理 P2 \S+/,
      "风险 liquid_paste_powder（P2）：1 项",
      params("screen_rule/risk_levels", -400),
    ],
    true,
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
  await open(JUDGE, TRAY, 2, "tray-out");
  const ruled = "P2 液体、膏体或粉末：判为「排除」，理由：凝胶不能按普货发。";
  await explainsExclusion(
    "这个产品",
    ruled,
    "P2 判为「排除」后不能改判，也不能放行。任务不等这个产品，不用再处理。",
    2,
    "report-explains-the-p2-exclusion",
  );
  await verify(
    head().includes("待定") &&
      !head().includes(TO_RELEASE) &&
      gates()[5] === "G6 准入与实现 待处理",
    "p2-exclusion-offers-no-release",
    [head(), ...gates()].join("\n"),
  );
  await views("excluded-by-p2");
  // 已经选「砍」的产品没有下一步，只留原因。
  await conclude(TRAY, 2, "砍", "凝胶发不了，不做了。", "tray");
  await explainsExclusion(
    "这个产品",
    ruled,
    "",
    2,
    "dropped-product-needs-nothing-more",
  );
  await snap("excluded-and-dropped");
}

/** 唯一的产品被排除：任务不会自动结束，重新放行后可以继续，也可以砍。 */
async function onlyProduct() {
  await open(ONLY, LAMP, 1, "lamp");
  await revoke(LAMP, "lamp");
  await boardShows(ONLY, "待评审", "only-product-out-keeps-the-stage");
  await open(ONLY, LAMP, 1, "lamp-out");
  await explainsExclusion(
    "所有产品都",
    UNRELEASED,
    TO_RELEASE +
      "。任务不会自动结束，确定都不做就选「砍」，或在任务看板取消任务。",
    1,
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
  // 再撤销一次，仍被排除时直接选「砍」。
  await openShortlist("lamp-twice");
  await revokeHere(LAMP, "lamp-twice");
  await open(ONLY, LAMP, 1, "lamp-still-out");
  await verify(
    !button("生成新版本") && Boolean(button("给出结论")),
    "excluded-product-can-still-be-concluded",
  );
  await conclude(LAMP, 1, "砍", "放行依据不够，不做了。", "lamp");
  await verify(
    head().includes("已砍") &&
      head().includes("现在不能评分、评审和给结论：任务已砍，结论不能再改。") &&
      !["生成新版本", "评分", "添加评分", "修改结论"].some((name) =>
        button(name),
      ),
    "dropping-while-excluded-ends-the-task",
  );
  await views("dropped-while-excluded");
  await boardShows(ONLY, "已砍", "board-shows-dropped");
}

const UNSAVED = "有未保存的内容";
const NAME = "评审人姓名（自填）";
const REASON = "理由（必填）";
/** 整页的表单数。弹窗打开时后面的页面对读屏隐藏，find 找不到，直接数。 */
const forms = () => document.querySelectorAll("main form").length;
const onPage = (id) => navButton(id)?.getAttribute("aria-current") === "page";
/** 离开没保存的表单时先问，默认焦点在「继续编辑」，后面仍只有原来那一张表单。 */
async function asks(tag) {
  await wait(() => visible(UNSAVED, dialog()), tag + "-asks");
  await verify(
    (await soon(() => focused(button("继续编辑", dialog())))) &&
      forms() === 1 &&
      visible(
        "当前表单中的输入尚未保存。离开页面前，请选择保存、放弃，或留下继续编辑。",
        dialog(),
      ),
    "asks-before-" + tag,
  );
}
async function answer(choice, tag) {
  await click(choice, tag + "-answer", dialog());
}

/** 换表单、换产品、刷新和离开页面都先问：继续编辑、放弃并离开、保存后离开各走一遍。 */
async function unsavedChanges() {
  await seed("draft");
  await open(DRAFT, OVEN, 1, "draft");
  const rows = async () => [
    await count("ops_calculations"),
    await count("ops_report_reviews"),
    await count("ops_report_decisions"),
  ];
  const before = await rows();
  await click("评分", "clean-form");
  await wait(scoreForm, "clean-form-opened");
  await click("添加评分", "clean-switch", region(TEAM));
  await wait(() => reviewForm() && !scoreForm(), "clean-switched");
  await verify(!dialog() && forms() === 1, "clean-form-switches-at-once");

  // 真实鼠标点另一张表单的按钮，选「继续编辑」。
  await click("评分", "draft-score");
  await wait(scoreForm, "draft-score-opened");
  await fillScores([18, 13], "没写完");
  const typed = () =>
    forms() === 1 &&
    scoreField(0)?.value === "18" &&
    reasonField(1)?.value === "没写完：需求与关键词";
  const other = button("添加评分", region(TEAM));
  const at = await mouse(other, "leave-score");
  await asks("another-form");
  await views("unsaved");
  await answer("继续编辑", "another-form");
  await wait(() => !dialog(), "another-form-stayed");
  await pause(500);
  const now = document.activeElement;
  await verify(typed(), "continue-editing-keeps-the-input");
  if (at === "BUTTON")
    await verify(focused(other), "continue-editing-returns-to-the-button");
  // WebKit 点按钮不移动焦点，应当回到刚才填的输入框。
  else
    await defect(
      now !== reasonField(1),
      "continue-editing-loses-the-field",
      `点击时焦点在 ${at}，选「继续编辑」之后在 ${now.tagName}`,
    );
  await snap("unsaved-continued", false);
  other.focus();
  await key("Enter");
  await asks("another-form-by-key");
  await escapeKey();
  await wait(() => !dialog(), "another-form-escaped");
  await verify(
    (await soon(() => typed() && focused(other))) && same(await rows(), before),
    "escape-means-continue-editing",
  );

  await mouse(other, "discard-score");
  await asks("discarding");
  await answer("放弃并离开", "discarding");
  await wait(reviewForm, "discarded");
  await pause(500);
  await mark("focus-after-discard-on-" + document.activeElement.tagName);
  await verify(
    forms() === 1 && !scoreForm() && same(await rows(), before),
    "discard-opens-the-other-form-and-writes-nothing",
  );

  // 填完整的评审：保存后离开，只写一条，另一张表单随后打开。
  fill(field(NAME, reviewForm()), "示例评审甲");
  await press(field("4", reviewForm()));
  await mouse(button("给出结论"), "save-review");
  await asks("saving-a-review");
  await answer("保存后离开", "saving-a-review");
  const form = () => verdictForm(OVEN);
  await wait(() => form() && button("刷新"), "review-saved-then-left");
  await verify(
    (await soon(() => focused(field("留", form())))) &&
      forms() === 1 &&
      !reviewForm() &&
      visible("平均 4 分（1 人）", region(TEAM)) &&
      same(await rows(), [before[0], before[1] + 1, before[2]]),
    "save-and-leave-writes-once-and-opens-the-other-form",
  );
  await snap("unsaved-saved", false);

  // 没填完就选「保存后离开」：留在原页，焦点在出错的输入框。
  const saved = await rows();
  await press(field("待定", form()));
  await press(navButton("ops-board"));
  await asks("leaving-the-page");
  await answer("保存后离开", "leaving-the-page");
  await wait(() => !dialog(), "leaving-the-page-refused");
  await blames(
    () => field(REASON, form()),
    "请填写理由。",
    "save-and-leave-stops-at-the-missing-reason",
  );
  await verify(
    onPage("ops-reports") &&
      forms() === 1 &&
      field("待定", form()).checked &&
      same(await rows(), saved),
    "invalid-form-stays-on-the-page",
  );
  await snap("unsaved-invalid", false);

  // 「砍」选了保存后离开，仍要再确认一次；不确认就留在原处。
  await press(field("砍", form()));
  fill(field(REASON, form()), "同类太多。");
  await click("刷新", "drop-refresh");
  await asks("refreshing");
  await answer("保存后离开", "refreshing");
  await wait(
    () => visible(`确认砍掉「${OVEN.name}」？`, dialog()),
    "drop-asked-again",
  );
  await wait(() => focused(button("取消", dialog())), "drop-default", 2000);
  await snap("unsaved-drop", false);
  await escapeKey();
  await wait(() => !dialog(), "drop-not-confirmed");
  await verify(
    (await soon(() => focused(button("保存结论", form())))) &&
      forms() === 1 &&
      field("砍", form()).checked &&
      field(REASON, form()).value === "同类太多。" &&
      same(await rows(), saved),
    "drop-still-needs-its-own-confirmation",
  );

  // 换产品：继续编辑时选择不变，放弃后才换。用回车选中时先看提示框是不是自己关掉了。
  const trail = [];
  const types = ["keydown", "keypress", "keyup", "click"];
  const record = ({ type, isTrusted, target }) =>
    trail.push(
      `${type} ${isTrusted} ${target.tagName} ${clean(target.textContent).slice(0, 30)}`,
    );
  for (const type of types) window.addEventListener(type, record, true);
  await pick("候选产品", SPOON.asin, "switch-by-enter");
  await pause(500);
  for (const type of types) window.removeEventListener(type, record, true);
  await defect(
    !dialog(),
    "enter-in-a-select-closes-the-question",
    trail.join("\n"),
  );
  if (dialog()) {
    await answer("继续编辑", "switch-by-enter");
    await wait(() => !dialog(), "switch-by-enter-stayed");
  }
  await verify(
    showing(OVEN, 1) &&
      forms() === 1 &&
      field(REASON, form()).value === "同类太多。",
    "enter-in-a-select-loses-nothing",
  );
  await pick("候选产品", SPOON.asin, "switch-item", "Space");
  await asks("another-product");
  await answer("继续编辑", "another-product");
  await wait(() => !dialog(), "another-product-stayed");
  await pause(300);
  const left = document.activeElement;
  await verify(
    showing(OVEN, 1) &&
      field("候选产品").textContent.includes(OVEN.asin) &&
      forms() === 1 &&
      field(REASON, form()).value === "同类太多。",
    "continue-editing-keeps-the-product",
  );
  await defect(
    left === document.body,
    "continue-editing-after-a-select-drops-the-focus",
  );
  await pick("候选产品", SPOON.asin, "switch-item-again", "Space");
  await asks("another-product-again");
  await answer("放弃并离开", "another-product-again");
  await wait(() => showing(SPOON, 1), "product-switched");
  await verify(
    forms() === 0 && same(await rows(), saved),
    "discard-switches-the-product",
  );

  // 写入失败时不离开，恢复后再选一次才写入并离开。
  await fillReview("示例评审乙", 3, "离开前保存。", "leave-fails");
  await mark("failsave-ops_report_reviews");
  await press(navButton("ops-board"));
  await asks("leaving-with-a-failure");
  await answer("保存后离开", "leaving-with-a-failure");
  await wait(() => !dialog(), "leaving-with-a-failure-refused");
  await verify(
    (await soon(() => refused(reviewForm(), SAVE_ERROR))) &&
      onPage("ops-reports") &&
      forms() === 1 &&
      field("3", reviewForm()).checked &&
      field("意见（选填）", reviewForm()).value === "离开前保存。" &&
      same(await rows(), saved),
    "failed-save-stays-on-the-page",
    clean(reviewForm()?.innerText),
  );
  await snap("unsaved-save-failed", false);
  await mark("savesok-ops_report_reviews");
  await press(navButton("ops-board"));
  await asks("leaving-after-a-failure");
  await answer("保存后离开", "leaving-after-a-failure");
  await wait(() => onPage("ops-board"), "left-after-saving");
  await verify(
    same(await rows(), [saved[0], saved[1] + 1, saved[2]]),
    "saving-again-writes-once-and-leaves",
  );
}

/** 得分的格式和边界，四个档位的分界，以及低档时 G8 的依据和能不能选「留」。 */
async function scoreBands() {
  await open(DRAFT, OVEN, 1, "bands");
  const panel = () => region(SCORE);
  const g8 = () => gates()[7];
  await click("评分", "bands-open");
  await wait(scoreForm, "bands-form");
  await verify(
    DIMENSIONS.every(
      (_, index) => !scoreField(index).value && !reasonField(index).value,
    ),
    "discarded-scores-are-gone",
  );
  const calculations = await count("ops_calculations");
  const passing = [12, 10, 10, 14, 14, 10];
  await fillScores(passing, "按报告数字判断");
  for (const [value, tag] of [
    ["12.345", "three-decimals"],
    ["20.01", "above-the-maximum"],
    ["-1", "a-negative"],
    ["十二", "letters"],
    ["", "a-blank"],
  ]) {
    fill(scoreField(0), value);
    await press(button("保存评分", scoreForm()));
    await blames(
      () => scoreField(0),
      "「市场与 Top5」的得分须在 0–20 之间，最多两位小数。",
      "score-refuses-" + tag,
    );
  }
  await verify(
    (await count("ops_calculations")) === calculations,
    "refused-scores-write-nothing",
  );
  await snap("score-refused-blank", false);
  await click("取消", "bands-cancel", scoreForm());

  const bands = [
    [[12, 8, 8, 12, 12, 7.99], "59.99", "淘汰", "未通过"],
    [[12, 8, 8, 12, 12, 8], "60", "补证或降级", "需人工判断"],
    [[15, 11, 11, 15, 15, 7.99], "74.99", "补证或降级", "需人工判断"],
    [[15, 11, 11, 15, 15, 8], "75", "有条件通过", "通过"],
    [[17, 13, 13, 17, 17, 7.99], "84.99", "有条件通过", "通过"],
    [[17, 13, 13, 17, 17, 8], "85", "强推荐", "通过"],
  ];
  for (const [scores, total, band, state] of bands) {
    const tag = "band-" + total.replace(".", "-");
    await score(scores, tag);
    await verify(
      clean(find("p.text-2xl", panel())[0]?.innerText) === band &&
        g8() === "G8 综合评分 " + state &&
        visible(`G8 ${state} · 本机 · `, panel()),
      tag,
      clean(panel().innerText),
    );
  }

  // 六项都不低于最低分，总分在 60–74：可以先留，定款前要处理。
  await score([12.25, 10, 10, 14, 14, 10], "needs-evidence");
  await verify(
    find("p.text-2xl", panel())[0].innerText === "补证或降级" &&
      visible("还没有通过：G8 综合评分", panel()) &&
      !visible("低于最低分", panel()),
    "needs-evidence-without-a-low-item",
    clean(panel().innerText),
  );
  await gateSource(8, "g8-needs-evidence", [
    "结论：需人工判断",
    "总分 70.25，未到有条件通过线。",
  ]);
  await views("needs-evidence", panel);
  let form = await openVerdict(OVEN, "needs-evidence");
  await press(field("留", form));
  await verify(
    visible(
      "还没有通过：G8 综合评分。可以先留，定款前要处理。缺 Agent 提交的资料时，请先在任务看板重跑补齐，任务离开待评审后不能再重跑。",
      form,
    ),
    "needs-evidence-can-be-kept-for-now",
    clean(form.innerText),
  );
  await click("取消", "needs-evidence-cancel", form);

  await score([10, 8, 8, 10, 10, 5], "eliminated");
  await verify(
    find("p.text-2xl", panel())[0].innerText === "淘汰" &&
      visible("未通过：G8 综合评分。", panel()) &&
      !visible("硬门槛未通过", panel()) &&
      g8() === "G8 综合评分 未通过",
    "below-60-is-eliminated",
    clean(panel().innerText),
  );
  await gateSource(
    8,
    "g8-eliminated",
    [
      "结论：未通过",
      "总分 51，落入淘汰档。",
      "市场与 Top5 10 分，低于最低分 12。",
      "执行与合规 5 分，低于最低分 7。",
    ],
    true,
  );
  await views("eliminated", panel);
  form = await openVerdict(OVEN, "eliminated");
  await verify(
    field("留", form).disabled &&
      !field("待定", form).disabled &&
      !field("砍", form).disabled &&
      focused(field("待定", form)) &&
      visible("门禁未通过，不能选「留」：G8 综合评分。", form) &&
      !visible("硬门槛可在选品简化表", form),
    "eliminated-product-cannot-be-kept",
    clean(form.innerText),
  );
  await snap("eliminated-verdict", false);
  await click("取消", "eliminated-cancel", form);
  // 绕过页面直接提交，平台同样拒绝。
  const decisions = await count("ops_report_decisions");
  const { version, task } = (await versions("draft"))[0];
  const input = {
    reportId: version.id,
    decision: "keep",
    reason: "合成",
    taskVersion: task.version,
    ownerConfirmed: true,
  };
  const error = await invoke("conclude_ops_report", { input }).catch((e) => e);
  await verify(
    error.code === "OPS_DECISION_REJECTED" &&
      error.message.includes("G8 综合评分") &&
      (await count("ops_report_decisions")) === decisions,
    "platform-refuses-to-keep-an-eliminated-product",
    JSON.stringify(error),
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
  button("重试").focus();
  await key("Enter");
  await wait(() => button("刷新") && head(), "report-read");
  await verify(!visible("失败"), "first-read-retry-works");
  await pause(500);
  const at = document.activeElement;
  await mark("focus-after-retry-on-" + at.tagName, nameOf(at) ?? "");
  await defect(at === document.body, "first-read-retry-drops-the-focus");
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
    (await soon(() => focused(alertIn(document.querySelector("main"))))) &&
      inView(document.activeElement) &&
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

/** 对比读取失败：写明原因，「重新对比」后焦点在标题上，不会丢。 */
async function comparisonFailure() {
  const panel = () => region("版本对比");
  await mark("break-ops_reports");
  await click("与其他版本对比", "diff-fails");
  await wait(() => visible("对比失败：" + DB_ERROR, panel()), "diff-failed");
  await verify(
    !region(CHANGES) && Boolean(button("重新对比", panel())),
    "comparison-failure-is-shown",
  );
  await views("comparison-failed", panel);
  await mark("heal-ops_reports");
  await mouse(button("重新对比", panel()), "diff-retry");
  await wait(() => visible("第 1 版 → 第 2 版", panel()), "diff-read");
  await verify(
    (await soon(() => focused(document.getElementById("report-diff")))) &&
      !visible("对比失败", panel()),
    "comparison-retry-works-and-keeps-the-focus",
  );
  await click("收起对比", "diff-close");
}

/** 生成条件填错：焦点到出错的输入框，原因写在它下面，不生成。 */
async function wrongConditions() {
  const reports = await count("ops_reports");
  const form = await generateForm({}, "wrong");
  const DAILY = "目标日销";
  const daily = "目标日销应为正数，整数最多 9 位，小数最多 3 位。";
  const date = "请输入有效的日期（YYYY-MM-DD）。";
  for (const [label, value, message, tag] of [
    [SHIP, "", "计划发货日期：请选择日期。", "a-blank-date"],
    [SHIP, "2027-02-30", "计划发货日期：" + date, "a-wrong-date"],
    [DAILY, "0", daily, "zero-sales"],
    [DAILY, "1.2345", daily, "four-decimals"],
    [PEAK, "2027-13-01", "旺季开始日期：" + date, "a-wrong-peak"],
  ]) {
    const { value: old } = field(label, form);
    fill(field(label, form), value);
    await press(button("生成", form));
    await blames(() => field(label, form), message, "generate-refuses-" + tag);
    if (tag === "a-wrong-date") await views("wrong-date", () => form);
    fill(field(label, form), old);
  }
  await verify(
    form.isConnected && (await count("ops_reports")) === reports,
    "refused-conditions-make-no-report",
  );
  await click("取消", "wrong-cancel", form);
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
    () => field("留", form()),
  );
  await verify(
    blamed(field("留", form()), "数据或参数已变化，请先生成新版本。") &&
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
  await verify(
    !button("生成报告") &&
      visible(
        "这个任务已没有候选产品。在任务看板重跑，由 Agent 重新提交候选产品。",
      ),
    "state-no-candidate",
    clean(document.querySelector("main").innerText),
  );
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
  await gateSource(8, "low-item-gate", [
    "结论：需人工判断",
    "竞争与进入 9 分，低于最低分 10。",
  ]);
  await gateContrast("needs-review");
}

/** 没有放行的产品没有报告；放行后可以在页面生成。 */
async function reportAfterRelease() {
  await choose(STATES, WAITING, "waiting");
  await wait(
    () => visible("这个候选产品被风险规则排除，不生成报告。") && button("刷新"),
    "excluded-without-report",
  );
  await verify(
    !button("生成报告") &&
      visible(UNRELEASED) &&
      visible("在选品简化表写理由放行后，才能生成报告。") &&
      Boolean(button("打开选品简化表")),
    "state-excluded-without-report",
    clean(document.querySelector("main").innerText),
  );
  await views("excluded-without-report");
  await usable("打开选品简化表", "excluded-without-report");
  if (button("打开选品简化表")) await openShortlist("waiting");
  else await nav("ops-shortlist");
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
  await usable("生成报告", "no-report-yet");
  await click("生成报告", "first-open");
  const first = await wait(() => region("生成报告"), "first-form");
  await verify(
    field(SHIP, first).value === day(0) &&
      !visible("旧版", first) &&
      visible("生成后再评分、评审和给出结论。", first),
    "first-report-from-today",
    clean(first.innerText),
  );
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
  await verify(
    gates()[4] === "G5 产品定义 待处理" && gates()[6] === "G7 经济性 待处理",
    "missing-judgements-and-price-keep-gates-open",
    gates().join("\n"),
  );
  await gateSource(5, "unjudged-gate", [
    "结论：待处理",
    ...["刚需", "低价", "偏冷门", "轻小", "功能单一", "有想象空间"].map(
      (name) => name + "：还没有判断。",
    ),
  ]);
  await gateSource(7, "unpriced-gate", [
    "结论：待处理",
    "证据不存在、与任务或候选不符，或不含所需的原始字段。",
  ]);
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
  await gateSource(1, "failed-gate-source", [
    "结论：未通过",
    "Top100 月销量：100000 件",
    PARAM,
    EVIDENCE,
  ]);
  await gateContrast("failed");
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
  const skipped = `${day(90)} 至 ${day(93)} 属于旺季，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚`;
  const text = clean(region(LIFECYCLE).innerText);
  await verify(
    shown("生命周期 rail 最晚发货日") === day(89) &&
      latestShip("rail", 70, 118) === day(89) &&
      text.includes(`rail 最晚发货日：${skipped}。`) &&
      Boolean(figure("rail 淡季 毛利率")) &&
      !figure("rail 旺季 毛利率"),
    "latest-ship-date-without-a-peak-quote",
    text,
  );
  await source(() => figure("生命周期 rail 最晚发货日"), "rail", [
    `最晚发货日 ${day(89)} 属于淡季，按淡季报价时效 ${day(107)} 到仓：18 天`,
    params("freight_quote/rail/off_peak", -400),
    `${day(107)} 到仓，收货后 ${day(114)} 上架：7 天`,
    `${skipped}：4 天`,
    params("cost_rule/season", 90),
  ]);
  await numbersMatch(
    costCell("rail 淡季", 70, 18, 4, 4.2),
    "rail-costs-recalculated",
  );
  await size(true);
  await verify(scrolls(MATRIX), "three-channels-say-they-scroll");
  await size(false);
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
/** 画出了至少 2 像素的焦点框。 */
function ringed(el) {
  settle();
  const { outlineStyle, outlineWidth } = getComputedStyle(el);
  return outlineStyle !== "none" && parseFloat(outlineWidth) >= 2;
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
    if (left && lookOf(last) === look) unmarked.add(title(last));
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
  const rating = (value) => field(value, reviewForm());
  const plain = lookOf(rating("4"));
  await verify(
    ringed(rating("1")),
    "rating-reached-by-tab-is-marked",
    lookOf(rating("1")),
  );
  await snap("keyboard-rating-tab", false);
  await key("Space");
  for (let step = 0; step < 3; step++) await key("Right");
  await verify(
    rating("4").checked && focused(rating("4")),
    "arrow-keys-pick-a-rating",
  );
  await verify(
    ringed(rating("4")) && !ringed(rating("1")),
    "rating-reached-by-arrows-is-marked",
    [plain, lookOf(rating("4"))].join("\n"),
  );
  await snap("keyboard-rating-arrows", false);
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
  await theme(false);
  await size(false);
}

/** 弹窗里连按 Tab 和 Shift+Tab，焦点一直在弹窗里，每一站都看得见。 */
async function trapped(tag) {
  const box = dialog();
  const outside = [];
  for (let step = 0; step < 10; step++) {
    await mark(step < 6 ? "key-Tab" : "key-ShiftTab");
    await pause(60);
    const el = document.activeElement;
    const title = nameOf(el) || clean(el.textContent).slice(0, 60);
    if (!box.contains(el)) outside.push(title);
    else if (shareInSight(el) < 0.9) unseen.add(`${tag} ${title}`);
  }
  await verify(
    !outside.length,
    "focus-stays-in-the-dialog-" + tag,
    outside.join("\n"),
  );
}
/** 只用键盘跳到各段、看门禁依据、对比两版、在「砍」的确认框里取消、打开选品简化表。 */
async function keyboardTour() {
  await open(FAIL, LID, 2, "tour");
  await size(true);
  const jump = () => region("跳转到");
  const top = () => field("选品任务").focus();
  for (const [name, id] of [
    ["门禁", "report-gates"],
    ["综合评分", "report-score"],
    ["六部分报告", "report-section-product"],
    ["团队评审", "report-reviews"],
    ["结论", "report-verdict"],
    ["排雷清单", "report-vetting"],
    ["定款交接", "report-handoff"],
  ]) {
    top();
    await enter(name, "kb-to-" + id, jump);
    const title = document.getElementById(id);
    await verify(
      (await soon(() => focused(title))) && shareInSight(title) > 0.99,
      "keyboard-jumps-to-" + id,
    );
  }

  const loaded = () =>
    visible("出处：", dialog()) && !visible("正在读取出处…", dialog());
  const gate = () => find("li button", region(GATES))[0];
  top();
  await enter("门禁", "kb-gates", jump);
  await tabTo(gate, "kb-gate");
  await key("Enter");
  await wait(loaded, "kb-gate-opened");
  await snap("keyboard-gate", false);
  await trapped("gate");
  await escapeKey();
  await verify(
    await soon(() => !dialog() && focused(gate())),
    "keyboard-returns-to-the-gate",
  );

  top();
  await enter("与其他版本对比", "kb-compare");
  const panel = () => region("版本对比");
  await wait(() => visible("第 1 版 → 第 2 版", panel()), "kb-compared");
  const old = () => find('button[aria-label^="第 1 版 "]', panel())[0];
  await tabTo(old, "kb-old-side");
  await snap("keyboard-comparison", false);
  await key("Enter");
  await wait(loaded, "kb-old-side-opened");
  await trapped("comparison");
  await escapeKey();
  await verify(
    await soon(() => !dialog() && focused(old())),
    "keyboard-returns-to-the-comparison",
  );
  top();
  await enter("收起对比", "kb-compare-close");
  await verify(
    await soon(() => !panel() && focused(button("与其他版本对比"))),
    "keyboard-closes-the-comparison",
  );

  await enter("修改结论", "kb-drop");
  const form = () => verdictForm(LID);
  await wait(() => focused(field("留", form())), "kb-drop-form", 2000);
  await key("Right");
  await key("Right");
  const drop = field("砍", form());
  await verify(
    drop.checked && focused(drop) && ringed(drop),
    "verdict-reached-by-arrows-is-marked",
    lookOf(drop),
  );
  await snap("keyboard-verdict-arrows", false);
  await tabTo(() => field(REASON, form()), "kb-drop-reason");
  await type("68");
  await enter("保存结论", "kb-drop-save", form);
  await wait(
    () => visible(`确认砍掉「${LID.name}」？`, dialog()),
    "kb-drop-question",
  );
  await verify(
    await soon(() => focused(button("取消", dialog()))),
    "keyboard-drop-defaults-to-cancel",
  );
  await snap("keyboard-drop", false);
  await trapped("drop");
  await escapeKey();
  await verify(
    await soon(() => !dialog() && focused(button("保存结论", form()))),
    "keyboard-drop-returns-to-the-button",
  );
  await enter("取消", "kb-drop-cancel", form);
  await verify(
    await soon(() => !form() && focused(button("修改结论"))),
    "keyboard-cancel-returns-to-the-opener",
  );

  top();
  await enter("打开选品简化表", "kb-shortlist");
  await wait(
    () => onPage("ops-shortlist") && visible("市场与竞争硬门槛"),
    "kb-shortlist-opened",
  );
  await verify(true, "keyboard-opens-the-shortlist");
  await size(false);
}
/** 两段键盘操作经过的每个控件都看得见，焦点标识都在。 */
async function keyboardFocus() {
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
  await everyNumber("two-channels", 100);
  await open(STATES, HUGE, 2, "restored-huge");
  await everyNumber("three-channels", 100);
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
    await unsavedChanges();
    await scoreBands();
  },
  async () => {
    await readFailures();
    await saveFailures();
    await comparisonFailure();
    await wrongConditions();
    await outdatedVersions();
  },
  async () => {
    await missingStates();
    await reportAfterRelease();
    await failedGate();
    await withoutPeakQuote();
    await longNames();
  },
  async () => {
    await keyboardOnly();
    await keyboardTour();
    await keyboardFocus();
  },
  backupAndRestore,
];

run(async () => {
  if (PHASE > 1) await seed("state");
  const earlier = lab?.failures ?? {};
  // 停在第一个失败的阶段会漏掉后面的问题，所以每个阶段都走完，最后一个阶段一起判失败。
  try {
    await phases[PHASE - 1]();
  } catch (error) {
    const at = stage;
    const note = `${at}\n${error?.stack ?? error?.message ?? error}`;
    await verify(false, ("stopped-at-" + at).slice(0, 80), note);
  }
  await mark(
    "tables-that-say-they-scroll-" + wider.size,
    [...wider].map((line) => line.join(" ")).join("\n"),
  );
  await mark("phase-failures-" + failed.length, failed.join("\n"));
  if (PHASE < phases.length) {
    await seed(`failures-${PHASE}-${failed.length}`);
    return;
  }
  // 哪个阶段没有留下记录也算失败。
  const counts = phases.map((_, index) =>
    index + 1 < PHASE ? earlier[index + 1] : failed.length,
  );
  stage = "failed-phases";
  if (counts.some((count) => count !== 0)) throw Error(counts.join("-"));
  await mark("every-phase-passed-" + counts.length);
});
