// @vitest-environment jsdom
// 驱动自己的测试：不启动应用，用假的 checkpoint 核对场景会怎样收场。
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const LIB = readFileSync(join(import.meta.dirname, "lib.js"), "utf8");

/** 执行一个场景，返回日志里的步骤和备注。步骤名的限制和 qa/mod.rs 一致。 */
async function play(work) {
  const steps = [];
  const notes = [];
  window.__TAURI_INTERNALS__ = {
    async invoke(_command, { step, note }) {
      if (!/^[A-Za-z0-9_-]{1,100}$/.test(step))
        throw { code: "QA_STEP", message: "步骤名不合法。" };
      steps.push(step);
      if (note) notes.push(note);
      return null;
    },
  };
  new Function("QA", `${LIB}\nrun(async () => { ${work} });`)({ phase: 1 });
  // 测试程序给每个阶段 240 秒，到时还没有 finish 或 fail 就是卡住了。
  await vi.advanceTimersByTimeAsync(240_000);
  return { steps, notes: notes.join("\n") };
}

let listeners;
beforeEach(() => {
  // 没有接住的 Promise 失败，浏览器报给页面，Node 报给进程；这里改成浏览器的做法。
  listeners = process.listeners("unhandledRejection");
  process.removeAllListeners("unhandledRejection");
  process.on("unhandledRejection", (reason) =>
    window.dispatchEvent(
      Object.assign(new Event("unhandledrejection"), { reason }),
    ),
  );
  vi.useFakeTimers();
  document.body.innerHTML =
    '<button data-tour="nav-overview">工作台</button><button>跳过</button>';
  // jsdom 没有布局，补上脚本用到的几个接口。
  Object.defineProperty(HTMLElement.prototype, "innerText", {
    configurable: true,
    get() {
      return this.textContent;
    },
  });
  Element.prototype.getClientRects = () => [{}];
  document.getAnimations = () => [];
  window.scrollTo = () => {};
});
afterEach(() => {
  vi.useRealTimers();
  delete document.documentElement.scrollWidth;
  process.removeAllListeners("unhandledRejection");
  for (const listener of listeners) process.on("unhandledRejection", listener);
});

test("断言和截图都正常时以 finish 结束", async () => {
  const { steps } = await play(
    'await check(true, "works"); await snap("home");',
  );
  expect(steps).toEqual(expect.arrayContaining(["ok-works", "shot-home"]));
  expect(steps.at(-1)).toBe("finish");
});

test.each([
  ["漏写 await 的断言", 'check(false, "feature-works");', "check"],
  ["漏写 await 的标记", 'mark("计划已保存");', "步骤名不合法。"],
  [
    "漏写 await 的最后一张截图",
    `Object.defineProperty(document.documentElement, "scrollWidth", {
      configurable: true, value: 5000 });
    snap("late");`,
    "page-overflow",
  ],
  [
    "产品未捕获的错误",
    'dispatchEvent(new ErrorEvent("error", { message: "product crashed" }));',
    "product crashed",
  ],
])("%s让场景失败，内容写进备注", async (_name, last, message) => {
  const { steps, notes } = await play(`await snap("home"); ${last}`);
  expect(steps.at(-1)).toBe("fail");
  expect(steps).toContain("shot-unexpected");
  expect(notes.split("\n")).toContain(message);
});

test("浏览器的 ResizeObserver 提示不算页面错误", async () => {
  const { steps } = await play(
    `window.dispatchEvent(new ErrorEvent("error", {
      message: "ResizeObserver loop completed with undelivered notifications.",
    }));`,
  );
  expect(steps.at(-1)).toBe("finish");
});

test("白屏时截图失败", async () => {
  const { steps } = await play(
    'document.body.replaceChildren(); await snap("result");',
  );
  expect(steps).not.toContain("shot-result");
  expect(steps.at(-1)).toBe("fail");
});

test("断言等异步条件有了结果再判断", async () => {
  const { steps } = await play(
    'await check(Promise.resolve(false), "async-condition");',
  );
  expect(steps).not.toContain("ok-async-condition");
  expect(steps.at(-1)).toBe("fail");
});

test.each([true, false])(
  "标签不合法时也能结束并留下原因（断言为 %s）",
  async (ok) => {
    const { steps, notes } = await play(`await check(${ok}, "计划已保存");`);
    expect(steps.at(-1)).toBe("fail");
    expect(notes).toContain("计划已保存");
  },
);
