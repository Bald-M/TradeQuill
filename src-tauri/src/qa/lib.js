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

/** 截图，同时检查页面没有横向溢出、弹窗没有超出视口。top 为 false 时保持滚动位置。 */
async function snap(name, top = true) {
  stage = "shot-" + name;
  if (!document.body.innerText.trim()) throw Error("blank");
  if (top) window.scrollTo(0, 0);
  await pause(250);
  // 窗口在后台时 WebKit 会暂停过渡动画，先结束它们再截图。
  for (const animation of document.getAnimations())
    if (animation.effect?.getComputedTiming().endTime !== Infinity)
      animation.finish();
  await pause(100);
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
