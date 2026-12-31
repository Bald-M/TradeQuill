// 场景共用的页面函数。qa/mod.rs 把它和 scenarios/<名>.js 拼进同一个函数后注入页面，
// 外层已经给出 `const QA = { scenario, phase, os, port, ci }`。
// 标签（tag）会进公开的 CI 日志，只能用字母、数字、- 和 _。
const PHASE = QA.phase;
const invoke = (command, args) =>
  window.__TAURI_INTERNALS__.invoke(command, args);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** 出错时用来说明停在哪里：最近一次等待、断言或步骤的名字。 */
let stage = "startup";
/** 执行一个步骤，见 qa/mod.rs 的 perform；其余名字只在日志里留标记。 */
function mark(step, note) {
  stage = step;
  return invoke("checkpoint", { step, note });
}
/** 让模型服务按这几轮回答带工具的请求，每轮的写法见 qa/model.rs 的 Round。 */
async function script(...rounds) {
  await mark("script", JSON.stringify(rounds));
  await mark("model-script");
}
/** 同上，只用于后台任务，对话仍按 script 给的回答。 */
async function jobScript(...rounds) {
  await mark("jobscript", JSON.stringify(rounds));
  await mark("model-script");
}
/** 模型服务最近收到的 count 个 POST，先收到的在前，每个是 { request, body }。 */
const bodies = async (count) => JSON.parse(await mark("bodies-" + count));
const pageErrors = [];
/** 上一次 reload 写下的说明，正常启动时是 null。 */
const RELOADED = sessionStorage.getItem("qa-reloaded");
/** 重新加载界面，Rust 一侧照常运行。之后场景从头执行，用 RELOADED 判断接着做哪一步。 */
async function reload(note) {
  if (pageErrors.length) throw Error("uncaught");
  await mark("reload-" + note);
  sessionStorage.setItem("qa-reloaded", note);
  location.reload();
  await new Promise(() => {});
}
window.addEventListener("error", (event) => {
  // 浏览器自己的布局提示，不是产品错误。
  if (!/^ResizeObserver loop/.test(event.message))
    pageErrors.push(event.message);
});
window.addEventListener("unhandledrejection", (event) =>
  pageErrors.push(String(event.reason?.message ?? event.reason)),
);

/** 等 read 返回真值并把它交回来；read 可以是异步的，元素还没出现时抛错也会继续等。 */
async function wait(read, tag, limit = 30000) {
  stage = tag;
  const start = Date.now();
  let reason;
  while (Date.now() - start < limit) {
    try {
      const result = await read();
      if (result) return result;
      reason = undefined;
    } catch (error) {
      reason = error;
    }
    await pause(80);
  }
  throw reason ?? Error("timeout");
}

/** v0.2.0 的业务库是 schema 21，之后各版新增的表，见 src/storage.rs 的升级步骤。 */
const NEW_TABLES = {
  22: ["ops_events", "ops_task_origins"],
  23: [
    "ops_factories",
    "ops_factory_codes",
    "ops_store_skus",
    "ops_stores",
    "ops_styles",
    "ops_variants",
  ],
  24: ["chat_tool_calls", "ops_task_conversations"],
  25: [
    "ops_finalizations",
    "ops_report_decisions",
    "ops_report_reviews",
    "ops_reports",
    "ops_vetting_items",
  ],
};
/**
 * 业务库从 old 版升到了 25，多出的表不多不少正好是这几版新增的。参数是 compare-<名> 的结果。
 * grown 是升级后启动时会接着写入的旧表，改了结构的旧表两边都会列出，由场景另外核对内容。
 */
function gained({ version, lost, added }, old, grown = []) {
  const expected = Object.entries(NEW_TABLES)
    .flatMap(([since, tables]) => (since > old ? tables : []))
    .sort();
  const found = added.filter((t) => !lost.includes(t) && !grown.includes(t));
  return version === 25 && found.join() === expected.join();
}

/** 断言，通过时在日志里留下 ok-<tag>。ok 可以是 Promise。 */
async function check(ok, tag) {
  stage = tag;
  if (!(await ok)) throw Error("check");
  await mark("ok-" + tag);
}

const clean = (text) => (text ?? "").replace(/\s+/g, " ").trim();
/** 看得见、也没有被弹窗挡在后面的元素。 */
const find = (selector, scope = document) =>
  [...scope.querySelectorAll(selector)].filter(
    (el) =>
      el.getClientRects().length > 0 &&
      !el.closest('[aria-hidden="true"], [inert]'),
  );
const nameOf = (el) =>
  clean(
    el.getAttribute("aria-label") ??
      (el.getAttribute("aria-labelledby") ?? "")
        .split(" ")
        .map((id) => document.getElementById(id)?.textContent)
        .join(" "),
  );
const visible = (text, scope = document.body) => scope.innerText.includes(text);
const focused = (el) => Boolean(el) && document.activeElement === el;
const dialog = () => find('[role="dialog"], [role="alertdialog"]').at(-1);
/** 按无障碍名称找区域、分组、表单、表格等。 */
const region = (name) =>
  find("[role], section, form, nav, table").find((el) => nameOf(el) === name);
/** 按文字或 aria-label 找可用的按钮、页签和链接。 */
const button = (name, scope) =>
  find('button, a[href], [role="button"], [role="tab"]', scope).find(
    (el) =>
      !el.disabled &&
      el.getAttribute("aria-disabled") !== "true" &&
      [el.textContent, el.getAttribute("aria-label")].some(
        (text) => clean(text) === name,
      ),
  );
/** 按标签文字找输入控件，也支持用 aria-labelledby 关联的下拉框。 */
function field(title, scope) {
  for (const label of find("label", scope)) {
    if (clean(label.textContent) !== title) continue;
    const control =
      label.control ??
      (label.id &&
        document.querySelector(`[aria-labelledby~="${CSS.escape(label.id)}"]`));
    if (control) return control;
  }
  return find("input, textarea, select, button", scope).find(
    (el) => el.getAttribute("aria-label") === title,
  );
}

async function press(el) {
  el.focus();
  el.click();
  await pause(150);
}
const click = async (name, tag, scope) =>
  press(await wait(() => button(name, scope), tag));

function fill(el, value) {
  const type =
    { TEXTAREA: HTMLTextAreaElement, SELECT: HTMLSelectElement }[el.tagName] ??
    HTMLInputElement;
  el.focus();
  Object.getOwnPropertyDescriptor(type.prototype, "value").set.call(el, value);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/** 左侧导航按钮；id 是 App.tsx 里的页面 id。 */
const navButton = (id) =>
  document.querySelector(`button[data-tour="nav-${id}"]:not(:disabled)`);
async function nav(id) {
  await press(await wait(() => navButton(id), "nav-" + id));
  await wait(
    () => navButton(id)?.getAttribute("aria-current") === "page",
    "nav-" + id + "-open",
  );
}

/** 真实按键：Tab ShiftTab Enter Escape Space Up Down Left Right Home End。 */
async function key(name) {
  await mark("key-" + name);
  await pause(200);
}
const escapeKey = () => key("Escape");

/** Radix 下拉框点不开，只能用键盘。target 是触发按钮，text 是选项文字。 */
async function selectOption(target, text) {
  const options = () => find('[role="option"]');
  for (let attempt = 0; attempt < 2 && !options().length; attempt++) {
    target.focus();
    await pause(400);
    await key("Enter");
    await pause(400);
  }
  const option = await wait(
    () => options().find((el) => clean(el.textContent) === text),
    "select-option",
  );
  option.focus();
  await key("Enter");
  await wait(() => !options().length, "select-closed");
}

/** 不移动焦点，所以弹窗打开时也能切换。 */
async function theme(dark) {
  const name = dark ? "切换到深色主题" : "切换到浅色主题";
  document.querySelector(`button[aria-label="${name}"]`)?.click();
  await wait(
    () => document.documentElement.classList.contains("dark") === dark,
    dark ? "theme-dark" : "theme-light",
  );
  await pause(200);
}

/** 视口 900×600（small）或 1280×820；屏幕放不下大窗口时只要求不小于 900×600。 */
async function size(small) {
  const [name, height] = small ? ["small", 600] : ["large", 820];
  await mark(name);
  await pause(450);
  // macOS 设置的高度包含标题栏，把差值补上。
  const gap = height - innerHeight;
  if (gap > 0 && gap <= 80) {
    await mark(`size-${name}-${gap}`);
    await pause(400);
  }
  await mark(`viewport-${innerWidth}x${innerHeight}`);
  stage = "size-" + name;
  if (innerWidth < 899 || innerHeight < 599) throw Error("viewport");
  if (small && (innerWidth > 901 || innerHeight > 601)) throw Error("viewport");
}

/** 结束过渡动画。窗口在后台时 WebKit 会暂停它们，颜色和位置会停在半路。 */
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
/** 量过的文字：页面、位置、主题和两种颜色都相同的合成一条，见 measureText。 */
const measured = new Map();
/**
 * 量当前页面上每段文字与背景的对比度。背景按层叠加，包括半透明的。不可用的控件不要求对比度。
 * WebKit 不给出占位文字的颜色，读到的与输入文字相同，这时不记。
 */
function measureText() {
  const dark = document.documentElement.classList.contains("dark");
  const page = document
    .querySelector('button[data-tour^="nav-"][aria-current="page"]')
    ?.dataset.tour.slice(4);
  for (const el of find("body *")) {
    if (el.closest(".sr-only, :disabled, [aria-disabled='true']")) continue;
    const style = getComputedStyle(el);
    let { color } = style;
    let text = clean(
      [...el.childNodes]
        .map((node) => (node.nodeType === Node.TEXT_NODE ? node.data : ""))
        .join(""),
    );
    if (el.matches("input[type='text'], input:not([type]), textarea")) {
      text = clean(el.value || el.placeholder);
      if (!el.value) {
        color = getComputedStyle(el, "::placeholder").color;
        if (!color || color === style.color) continue;
      }
    }
    if (!text || style.visibility !== "visible") continue;
    const layers = [];
    for (let node = el; node; node = node.parentElement) layers.unshift(node);
    let [back, alpha] = [paint("#fff"), 1];
    for (const layer of layers) {
      const { backgroundColor, opacity } = getComputedStyle(layer);
      alpha *= Number(opacity);
      back = paint(backgroundColor, alpha);
    }
    const front = paint(color, alpha);
    const place = el.closest("[role$='dialog'], [role='listbox']")
      ? "弹窗"
      : el.closest("main")
        ? "正文"
        : "框架";
    const danger = Boolean(el.closest("button[class~='bg-destructive/10']"));
    // 指针停在哪里因机器而异，正好停在按钮上时量到的是悬停的颜色。
    const hover = Boolean(el.closest("button:hover"));
    const key = [page, place, dark, front, back, danger, hover].join();
    const row = measured.get(key) ?? {
      ...{ page, place, dark, front, back, danger, hover, text, times: 0 },
      ratio: contrast(front, back),
    };
    row.times++;
    measured.set(key, row);
  }
}
/**
 * 把量到的对比度写进 notes.txt，由低到高，每行一种颜色搭配，比值舍去第三位小数。
 * 然后核对这个页面的正文和弹窗都不低于 4.5。共用的危险按钮（button.tsx，早于 #170）在浅色主题里
 * 和悬停时不够，已经上报，只记录。
 */
async function textContrast(page) {
  const rows = [...measured.values()].sort((a, b) => a.ratio - b.ratio);
  const lines = rows.map((row) =>
    [
      (Math.floor(row.ratio * 100) / 100).toFixed(2),
      row.dark ? "深色" : "浅色",
      `文字 ${row.front} 背景 ${row.back}`,
      `${row.page} ${row.place}${row.danger ? " 危险按钮" : ""}${row.hover ? " 悬停" : ""}`,
      `${row.times} 次，例如「${row.text.slice(0, 40)}」`,
    ].join(" · "),
  );
  await mark("contrast", lines.join("\n"));
  const wanted = rows.filter(
    (row) =>
      row.page === page &&
      row.place !== "框架" &&
      !(row.danger && (row.hover || !row.dark)),
  );
  await check(
    wanted.length > 0 && wanted[0].ratio >= 4.5,
    "text-contrast-except-danger-button",
  );
}
/** 每张截图之前做的检查，由场景决定，例如 measureText。 */
let inspect = () => {};

/** 截图，同时检查页面没有横向溢出、弹窗没有超出视口。top 为 false 时保持滚动位置。 */
async function snap(name, top = true) {
  stage = "shot-" + name;
  if (!document.body.innerText.trim()) throw Error("blank");
  if (top) window.scrollTo(0, 0);
  await pause(250);
  settle();
  await pause(100);
  inspect();
  if (document.documentElement.scrollWidth > innerWidth + 1)
    throw Error("page-overflow");
  const box = dialog()?.getBoundingClientRect();
  if (box && (box.width > innerWidth || box.height > innerHeight))
    throw Error("dialog-overflow");
  await mark("shot-" + name);
}

/** 同一状态的四张图：两种窗口 × 两种主题。before 在每张图之前滚动到要看的位置。 */
async function shots(name, before) {
  for (const small of [false, true]) {
    await size(small);
    for (const dark of [small, !small]) {
      await theme(dark);
      await before?.();
      await snap(
        `${name}-${small ? "small" : "large"}-${dark ? "dark" : "light"}`,
        !before,
      );
    }
  }
  await size(false);
}

/** 独占业务库期间执行 work，让页面停在加载状态。只做断言和截图，5 秒内结束。 */
async function held(work) {
  await mark("hold");
  const start = Date.now();
  try {
    await work();
  } finally {
    const reached = stage;
    await mark("release");
    stage = reached;
  }
  if (Date.now() - start > 4500) throw Error("hold-too-long");
}

/** 场景入口：跳过导览、浅色、大窗口，然后执行 work；出错时截图并记下位置。 */
async function run(work) {
  try {
    await mark("start");
    await wait(() => navButton("overview"), "startup");
    // 无痕窗口没有上次的 localStorage，每次启动都会出现导览；重新加载不算启动。
    if (!RELOADED) {
      await click("跳过", "tour-skip");
      await wait(() => !dialog(), "tour-closed");
    }
    await theme(false);
    await size(false);
    await work();
    // 产品未捕获的错误和漏写 await 的步骤只会进 pageErrors，不能算通过。snap 约 350 毫秒后才查完。
    await pause(500);
    if (pageErrors.length) {
      stage = "page-error";
      throw Error("uncaught");
    }
    await mark("finish");
  } catch (error) {
    const reason = String(error?.code ?? error?.message ?? error);
    const reached = `${stage} ${reason}`;
    // 标签不合法时这一步也要能记下来，否则应用会一直等到超时。
    const failed = `failed-${stage}-${reason}`.replace(/[^A-Za-z0-9_-]/g, "");
    await mark("shot-unexpected").catch(() => {});
    await mark(
      failed.slice(0, 90),
      [reached, error?.message, ...pageErrors, document.body.innerText].join(
        "\n",
      ),
    ).catch(() => {});
    await mark("fail");
  }
}
