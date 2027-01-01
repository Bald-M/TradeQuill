// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import {
  UnsavedChangesProvider,
  useGuardedNavigation,
  useNavigationSaving,
} from "@/components/ui/unsaved-changes";
import type {
  Blocker,
  Flow,
  FlowEvent,
  FlowPage,
  FlowTask,
  Receipt,
} from "@/lib/workflow";
import { chooseSelectOption } from "@/test/select";
import { shortTime } from "./shortlist/common";
import { WorkflowPanel } from "./WorkflowPanel";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const occurredAt = "2027-01-04T01:00:00.000Z";

function event(overrides: Partial<FlowEvent> = {}): FlowEvent {
  return {
    id: "e1",
    source: "manual",
    sourceKey: "sample-finalize-1",
    eventType: "product.finalized",
    occurredAt,
    receivedAt: "2026-12-31T00:00:00.000Z",
    status: "processed",
    causeTaskId: null,
    created: ["images", "copy"],
    existing: [],
    ...overrides,
  };
}

function images(overrides: Partial<FlowTask> = {}): FlowTask {
  return {
    id: "images",
    step: "listing.images",
    label: "图片准备",
    eventId: "e1",
    status: "pending",
    hold: null,
    exception: null,
    holdNote: null,
    assignee: null,
    version: 1,
    updatedBy: "platform",
    updatedAt: "2026-12-31T00:00:00.000Z",
    ...overrides,
  };
}
const copy = (overrides: Partial<FlowTask> = {}) =>
  images({
    id: "copy",
    step: "listing.copy",
    label: "文案准备",
    ...overrides,
  });
const summary = (overrides: Partial<FlowTask> = {}) =>
  images({
    id: "summary",
    step: "listing.summary",
    label: "刊登资料汇总",
    eventId: "e3",
    ...overrides,
  });

function blocker(overrides: Partial<Blocker> = {}): Blocker {
  return {
    step: "listing.images",
    label: "图片准备",
    state: "waiting",
    taskId: "images",
    reason: "图片准备尚未完成",
    ...overrides,
  };
}

function flow(overrides: Partial<Flow> = {}): Flow {
  return {
    scope: { kind: "store", id: "sample-store-a" },
    object: { kind: "product", id: "SAMPLE-STYLE-1", version: "1" },
    ruleVersion: 1,
    synthetic: true,
    events: [event()],
    tasks: [images(), copy()],
    joins: [
      {
        step: "listing.summary",
        label: "刊登资料汇总",
        blockers: [
          blocker(),
          blocker({
            step: "listing.copy",
            label: "文案准备",
            taskId: "copy",
            reason: "文案准备尚未完成",
          }),
        ],
      },
    ],
    ...overrides,
  };
}

function page(entries: Flow[], overrides: Partial<FlowPage> = {}): FlowPage {
  return {
    entries,
    total: entries.length,
    pendingEvents: entries
      .flatMap((flow) => flow.events)
      .filter((event) => event.status === "pending").length,
    page: 1,
    pageSize: 30,
    ...overrides,
  };
}

function receipt(overrides: Partial<Receipt> = {}): Receipt {
  return {
    eventId: "e2",
    duplicate: false,
    pending: false,
    created: [],
    existing: [],
    ...overrides,
  };
}

const unavailable = {
  code: "OPS_WORKFLOW_FAILED",
  message: "运营数据操作失败，请重试。",
};
const refused = () => Promise.reject(unavailable);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

/** 桌面 IPC 隔一段时间才返回，期间界面会重新渲染。 */
const later =
  <T,>(value: T) =>
  () =>
    new Promise<T>((done) => setTimeout(() => done(value), 5));

const actions = (label: string) =>
  within(screen.getByRole("group", { name: `操作：${label}` }));
const row = (label: string) =>
  screen
    .getByRole("heading", { level: 4, name: label })
    .closest("li") as HTMLElement;
const events = () =>
  within(screen.getByRole("list", { name: "事件" })).getAllByRole("listitem");

const failed = (task: FlowTask, holdNote: string): FlowTask => ({
  ...task,
  hold: "exception",
  exception: "dataMissing",
  holdNote,
  version: task.version + 1,
});
/** 已发出的失败说明，按先后。 */
const reported = () =>
  invoke.mock.calls
    .filter(([name]) => name === "fail_ops_flow_task")
    .map(([, input]) => `${input.id} v${input.version}：${input.note}`);

async function draftFailure(user: UserEvent, label: string, note: string) {
  await user.click(actions(label).getByRole("button", { name: "报告失败" }));
  const form = within(screen.getByRole("form", { name: `报告失败：${label}` }));
  await user.click(form.getByRole("combobox", { name: "失败原因" }));
  await user.click(screen.getByRole("option", { name: "数据缺失" }));
  await user.type(form.getByRole("textbox", { name: /失败说明/ }), note);
}

/** 带未保存保护的页面，「离开」代表任一页面切换，和导航按钮一样在保存期间禁用。 */
async function renderGuarded() {
  const left = vi.fn();
  function Leave() {
    const guard = useGuardedNavigation();
    return (
      <button disabled={useNavigationSaving()} onClick={() => guard(left)}>
        离开
      </button>
    );
  }
  render(
    <UnsavedChangesProvider>
      <WorkflowPanel />
      <Leave />
    </UnsavedChangesProvider>,
  );
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  return left;
}
/** 「保存后离开」在弹窗关闭后的下一帧才开始保存。 */
const nextFrame = () =>
  act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
const press = (user: UserEvent, name: string) =>
  user.click(screen.getByRole("button", { name }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows loading, then a failure with retry, then the empty state", async () => {
  const user = userEvent.setup();
  invoke
    .mockRejectedValueOnce(unavailable)
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce(page([]));
  render(<WorkflowPanel />);
  expect(screen.getByText("正在读取流程任务…")).toBeVisible();
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取流程任务失败：运营数据操作失败，请重试。",
  );
  expect(screen.queryByRole("button", { name: /合成样例/ })).toBeNull();
  const retry = screen.getByRole("button", { name: "重试" });
  retry.focus();
  await user.keyboard("{Enter}");
  expect(await screen.findByRole("button", { name: "重试" })).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(await screen.findByText(/还没有流程任务/)).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(invoke).toHaveBeenLastCalledWith("list_ops_flows", { page: 1 });
});

it("moves to the panel when a retry works and its button is gone", async () => {
  const user = userEvent.setup();
  invoke.mockRejectedValueOnce(unavailable).mockResolvedValueOnce(page([]));
  const { container } = render(<WorkflowPanel />);
  (await screen.findByRole("button", { name: "重试" })).focus();
  await user.keyboard("{Enter}");
  expect(await screen.findByText(/还没有流程任务/)).toBeVisible();
  expect(container.firstElementChild).toHaveFocus();
});

it("leaves what is being typed beside the panel alone when a retry is slow", async () => {
  const user = userEvent.setup();
  const reading = deferred<FlowPage>();
  invoke
    .mockRejectedValueOnce(unavailable)
    .mockReturnValueOnce(reading.promise);
  render(
    <>
      <WorkflowPanel />
      <input aria-label="旁边的输入框" />
    </>,
  );
  await user.click(await screen.findByRole("button", { name: "重试" }));
  await user.type(screen.getByLabelText("旁边的输入框"), "甲");
  await act(async () => reading.resolve(page([])));
  expect(await screen.findByText(/还没有流程任务/)).toBeVisible();
  await user.keyboard("乙");
  expect(screen.getByLabelText("旁边的输入框")).toHaveValue("甲乙");
});

it("traces each event to its trigger time and the tasks it created", async () => {
  invoke.mockResolvedValue(
    page([
      flow({
        events: [
          event(),
          event({
            id: "e2",
            source: "upstreamCompleted",
            sourceKey: "images",
            eventType: "task.completed",
            causeTaskId: "images",
            created: [],
          }),
          event({
            id: "e3",
            source: "upstreamCompleted",
            sourceKey: "copy",
            eventType: "task.completed",
            causeTaskId: "copy",
            created: ["summary"],
          }),
        ],
        tasks: [
          images({ status: "done" }),
          copy({ status: "done" }),
          summary(),
        ],
        joins: [],
      }),
    ]),
  );
  render(<WorkflowPanel />);
  const chain = await screen.findByRole("region", {
    name: /商品 SAMPLE-STYLE-1 · 版本 1.*店铺 sample-store-a/,
  });
  expect(chain).toHaveTextContent("规则第 1 版");
  expect(chain).toHaveTextContent("合成样例");
  const [finalized, imagesDone, copyDone] = events();
  expect(finalized).toHaveTextContent("人工操作 · 商品定款");
  expect(finalized).toHaveTextContent(`触发 ${shortTime(occurredAt)}`);
  expect(finalized).toHaveTextContent("sample-finalize-1");
  expect(finalized).toHaveTextContent("生成 图片准备、文案准备");
  expect(imagesDone).toHaveTextContent("上游完成 · 图片准备");
  expect(imagesDone).toHaveTextContent("未生成新任务");
  expect(copyDone).toHaveTextContent("上游完成 · 文案准备");
  expect(copyDone).toHaveTextContent("生成 刊登资料汇总");
  expect(row("图片准备")).toHaveTextContent("已完成");
  expect(within(row("图片准备")).queryByRole("button")).toBeNull();
  expect(row("刊登资料汇总")).toHaveTextContent("待处理");
  expect(screen.queryByText("待汇总")).toBeNull();
});

it("says when a second source reuses the existing task", async () => {
  const review = images({
    id: "review",
    step: "sourcing.batchReview",
    label: "核对厂家批次",
  });
  invoke.mockResolvedValue(
    page([
      flow({
        scope: { kind: "launchPool", id: "sample-pool" },
        object: { kind: "supplierBatch", id: "SAMPLE-BATCH-1", version: "1" },
        synthetic: false,
        events: [
          event({
            source: "schedule",
            sourceKey: "2027-01-04",
            eventType: "supplier.checkDue",
            created: ["review"],
          }),
          event({
            id: "e2",
            source: "externalMessage",
            sourceKey: "sample-message-1",
            eventType: "supplier.batchReceived",
            created: [],
            existing: ["review"],
          }),
        ],
        tasks: [review],
        joins: [],
      }),
    ]),
  );
  render(<WorkflowPanel />);
  const chain = await screen.findByRole("region", {
    name: /厂家批次 SAMPLE-BATCH-1 · 版本 1.*上新池 sample-pool/,
  });
  expect(chain).not.toHaveTextContent("合成样例");
  const [scheduled, message] = events();
  expect(scheduled).toHaveTextContent("定时 · 厂家批次到期核对");
  expect(scheduled).toHaveTextContent("生成 核对厂家批次");
  expect(message).toHaveTextContent("外部消息 · 收到厂家批次");
  expect(message).toHaveTextContent("沿用已有任务 核对厂家批次");
});

it("lists every reason that blocks the summary", async () => {
  const reasons = [
    "缺少图片准备任务",
    "图片准备尚未完成",
    "图片准备已暂停",
    "图片准备已取消",
    "图片准备失败：数据缺失，缺少白底主图",
  ];
  const states = [
    "missing",
    "waiting",
    "paused",
    "cancelled",
    "failed",
  ] as const;
  invoke.mockResolvedValue(
    page([
      flow({
        joins: [
          {
            step: "listing.summary",
            label: "刊登资料汇总",
            blockers: states.map((state, index) =>
              blocker({ step: state, state, reason: reasons[index] }),
            ),
          },
        ],
      }),
    ]),
  );
  render(<WorkflowPanel />);
  const waiting = await screen.findByRole("list", {
    name: "刊登资料汇总的阻塞原因",
  });
  expect(
    within(waiting)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(reasons);
  expect(screen.queryByRole("button", { name: /继续处理/ })).toBeNull();
});

it("offers to continue only while an event is unfinished and reports what is left", async () => {
  const user = userEvent.setup();
  const stuck = flow({
    events: [event({ status: "pending", created: [] })],
    tasks: [],
    joins: [],
  });
  invoke
    .mockResolvedValueOnce(page([stuck]))
    .mockResolvedValueOnce({ processed: 0, remaining: 1 })
    .mockResolvedValueOnce(page([stuck]))
    .mockResolvedValueOnce({ processed: 1, remaining: 0 })
    .mockResolvedValueOnce(page([flow()]));
  render(<WorkflowPanel />);
  const resume = await screen.findByRole("button", {
    name: "继续处理 1 条未完成事件",
  });
  expect(events()[0]).toHaveTextContent("未完成");
  expect(events()[0]).toHaveTextContent("事件已保存，尚未处理。");
  await user.click(resume);
  expect(invoke).toHaveBeenNthCalledWith(2, "resume_ops_events");
  expect(await screen.findByText(/还有 1 条未能处理/)).toHaveFocus();
  await user.click(
    screen.getByRole("button", { name: "继续处理 1 条未完成事件" }),
  );
  expect(await screen.findByText("已处理 1 条未完成事件。")).toHaveFocus();
  expect(screen.queryByRole("button", { name: /继续处理/ })).toBeNull();
  expect(row("图片准备")).toHaveTextContent("待处理");
});

it("explains a summary that is ready but not created yet", async () => {
  invoke.mockResolvedValue(
    page([
      flow({
        events: [
          event(),
          event({
            id: "e2",
            source: "upstreamCompleted",
            eventType: "task.completed",
            causeTaskId: "copy",
            status: "pending",
            created: [],
          }),
        ],
        tasks: [images({ status: "done" }), copy({ status: "done" })],
        joins: [
          { step: "listing.summary", label: "刊登资料汇总", blockers: [] },
        ],
      }),
    ]),
  );
  render(<WorkflowPanel />);
  expect(await screen.findByText(/上游任务已全部完成/)).toHaveTextContent(
    "继续处理",
  );
});

it("completes a task once at its current version and moves focus to the result", async () => {
  const user = userEvent.setup();
  const saving = deferred<Receipt>();
  invoke
    .mockResolvedValueOnce(
      page([
        flow({ tasks: [images({ status: "done" }), copy({ version: 3 })] }),
      ]),
    )
    .mockReturnValueOnce(saving.promise)
    .mockResolvedValueOnce(
      page([
        flow({
          tasks: [
            images({ status: "done" }),
            copy({ status: "done", version: 4 }),
            summary(),
          ],
          joins: [],
        }),
      ]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  const done = actions("文案准备").getByRole("button", { name: "标记完成" });
  await user.dblClick(done);
  expect(done).toHaveAttribute("aria-disabled", "true");
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenLastCalledWith("complete_ops_flow_task", {
    id: "copy",
    version: 3,
  });
  await act(async () => saving.resolve(receipt({ created: ["summary"] })));
  expect(
    await screen.findByText("「文案准备」已完成，生成了 1 个后续任务。"),
  ).toBeVisible();
  expect(row("文案准备")).toHaveFocus();
  expect(row("刊登资料汇总")).toHaveTextContent("待处理");
});

it("does not present an ungenerated follow-up as success", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockResolvedValueOnce(receipt({ pending: true }))
    .mockResolvedValueOnce(
      page([
        flow({
          events: [event(), event({ id: "e2", status: "pending" })],
          tasks: [images({ status: "done" }), copy()],
        }),
      ]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  expect(
    await screen.findByText(
      "「图片准备」已完成，但后续任务还没有处理。请点「继续处理」。",
    ),
  ).toBeVisible();
  expect(
    screen.getByRole("button", { name: "继续处理 1 条未完成事件" }),
  ).toBeEnabled();
});

it("keeps the last flows read-only after a failed refresh and never repeats a saved action", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockResolvedValueOnce(receipt())
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce(
      page([flow({ tasks: [images({ status: "done" }), copy()] })]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(
    /^刷新失败：运营数据操作失败，请重试。下面是上次读取的内容。$/,
  );
  expect(screen.getByText("「图片准备」已完成。")).toHaveFocus();
  const again = actions("图片准备").getByRole("button", { name: "标记完成" });
  expect(again).toHaveAttribute("aria-disabled", "true");
  again.focus();
  await user.keyboard("{Enter}");
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(row("图片准备")).toHaveTextContent("已完成");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(
    invoke.mock.calls.filter(([name]) => name === "complete_ops_flow_task"),
  ).toHaveLength(1);
});

it("does not read or write anything else while an action is being saved", async () => {
  const user = userEvent.setup();
  const saving = deferred<Receipt>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockReturnValueOnce(saving.promise)
    .mockResolvedValueOnce(
      page([flow({ tasks: [images({ status: "done" }), copy()] })]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  for (const button of [
    screen.getByRole("button", { name: "刷新" }),
    actions("文案准备").getByRole("button", { name: "标记完成" }),
  ]) {
    expect(button).toHaveAttribute("aria-disabled", "true");
    button.focus();
    await user.keyboard("{Enter}");
  }
  expect(invoke).toHaveBeenCalledTimes(2);
  await act(async () => saving.resolve(receipt()));
  expect(row("图片准备")).toHaveTextContent("已完成");
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("leaves focus in a draft that is being written when a completed task is read again", async () => {
  const user = userEvent.setup();
  const reading = deferred<FlowPage>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockResolvedValueOnce(receipt())
    .mockReturnValueOnce(reading.promise);
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("文案准备").getByRole("button", { name: "报告失败" }),
  );
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  const note = screen.getByRole("textbox", { name: /失败说明/ });
  await user.type(note, "缺");
  await act(async () =>
    reading.resolve(
      page([flow({ tasks: [images({ status: "done" }), copy()] })]),
    ),
  );
  expect(row("图片准备")).toHaveTextContent("已完成");
  expect(note).toHaveFocus();
  await user.keyboard("卖点");
  expect(note).toHaveValue("缺卖点");
});

it.each([
  {
    when: "another failure report is not saved",
    trigger: "确认失败",
    first: [],
    last: refused,
    shows: /没有保存：运营数据操作失败/,
  },
  {
    when: "a completed task cannot be read again",
    trigger: "标记完成",
    first: [receipt()],
    last: refused,
    shows: /^刷新失败/,
  },
  {
    when: "unfinished events have been processed",
    trigger: "继续处理 1 条未完成事件",
    first: [{ processed: 1, remaining: 0 }],
    last: () => page([flow()]),
    shows: "已处理 1 条未完成事件。",
  },
])(
  "keeps focus and the page where a draft is being written when $when",
  async ({ trigger, first, last, shows }) => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    const waiting = deferred<void>();
    invoke.mockResolvedValueOnce(page([flow()], { pendingEvents: 1 }));
    for (const value of first) invoke.mockResolvedValueOnce(value);
    invoke.mockImplementationOnce(() => waiting.promise.then(last));
    render(<WorkflowPanel />);
    await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
    await draftFailure(user, "文案准备", "缺");
    const note = screen.getByRole("textbox", { name: /失败说明/ });
    if (trigger === "确认失败") await draftFailure(user, "图片准备", "缺图");
    await user.click(screen.getAllByRole("button", { name: trigger })[0]);
    await user.click(note);
    scroll.mockClear();
    await act(async () => waiting.resolve());
    expect(screen.getByText(shows)).toBeVisible();
    expect(note).toHaveFocus();
    expect(scroll).not.toHaveBeenCalled();
    await user.keyboard("卖点");
    expect(note).toHaveValue("缺卖点");
  },
);

it.each(["textbox", "combobox", "option"])(
  "does not scroll to a failed action while a %s of another task has focus",
  async (role) => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    const saving = deferred<void>();
    invoke
      .mockResolvedValueOnce(page([flow()]))
      .mockImplementationOnce(() => saving.promise.then(refused));
    render(<WorkflowPanel />);
    await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
    await draftFailure(user, "文案准备", "缺");
    const task = row("图片准备");
    await user.click(
      actions("图片准备").getByRole("button", { name: "标记完成" }),
    );
    await user.click(screen.getByRole(role === "textbox" ? role : "combobox"));
    if (role === "combobox")
      await user.click(screen.getByRole("option", { name: "费率过期" }));
    const field = document.activeElement;
    expect(screen.getAllByRole(role)).toContain(field);
    scroll.mockClear();
    await act(async () => saving.resolve());
    // 选项展开时，页面其余部分对辅助技术隐藏。
    expect(within(task).getByRole("alert", { hidden: true })).toHaveTextContent(
      "运营数据操作失败，请重试。",
    );
    expect(field).toHaveFocus();
    expect(scroll).not.toHaveBeenCalled();
  },
);

it("scrolls to a failed action when nothing else is being filled in", async () => {
  const user = userEvent.setup();
  const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
  const saving = deferred<void>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(() => saving.promise.then(refused));
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  // 焦点已到别处的按钮上，但没有在填写。
  actions("文案准备").getByRole("button", { name: "暂停" }).focus();
  await act(async () => saving.resolve());
  expect(scroll.mock.contexts).toEqual([
    within(row("图片准备")).getByRole("alert"),
  ]);
});

it("scrolls to a failed report while that task's own reasons are open", async () => {
  const user = userEvent.setup();
  const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
  const saving = deferred<void>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(() => saving.promise.then(refused));
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await draftFailure(user, "图片准备", "缺图");
  const task = row("图片准备");
  await user.click(screen.getByRole("button", { name: "确认失败" }));
  await user.click(screen.getByRole("combobox"));
  const options = screen.getByRole("listbox");
  scroll.mockClear();
  await act(async () => saving.resolve());
  expect(scroll.mock.contexts).toEqual([
    within(task).getByRole("alert", { hidden: true }),
  ]);
  expect(options).toBeInTheDocument();
});

it("says next to a failure report that the page must be refreshed first", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(async () => refused())
    .mockResolvedValueOnce(page([flow()]));
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await draftFailure(user, "图片准备", "缺图");
  const save = screen.getByRole("button", { name: "确认失败" });
  const refresh = screen.getByRole("button", { name: "刷新" });
  expect(save).not.toHaveAccessibleDescription();
  await user.click(refresh);
  expect(save).toHaveAttribute("aria-disabled", "true");
  expect(save).toHaveAccessibleDescription("内容可能已过期，请先刷新。");
  await user.click(refresh);
  expect(save).not.toHaveAttribute("aria-disabled");
  expect(save).not.toHaveAccessibleDescription();
});

it("scrolls to a completed task that already holds focus, as after a click in WebKit", async () => {
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(later(receipt()))
    .mockImplementationOnce(
      later(page([flow({ tasks: [images({ status: "done" }), copy()] })])),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  const task = row("图片准备");
  const shown: (string | null)[] = [];
  vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(function (
    this: Element,
  ) {
    if (this === task) shown.push(this.textContent);
  });
  // WebKit 点按钮时，焦点落在外层任务上，按钮本身没有焦点。
  task.focus();
  fireEvent.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  await waitFor(() => expect(shown).toHaveLength(1));
  // 完成后流程会重新排序，显示新内容之后再滚动才准。
  expect(shown[0]).toContain("已完成");
  expect(task).toHaveFocus();
});

it("moves focus to the result when the completed task is no longer on the page", async () => {
  const user = userEvent.setup();
  const other = flow({
    object: { kind: "product", id: "SAMPLE-STYLE-9", version: "1" },
    tasks: [],
  });
  invoke
    .mockResolvedValueOnce(page([flow()], { total: 31 }))
    .mockResolvedValueOnce(receipt())
    .mockResolvedValueOnce(page([other], { total: 31 }));
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  await screen.findByRole("region", { name: /SAMPLE-STYLE-9/ });
  await waitFor(() =>
    expect(screen.getByText("「图片准备」已完成。")).toHaveFocus(),
  );
});

it("shows a stale version error in the task until a newer version is read", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockRejectedValueOnce({
      code: "OPS_WORKFLOW_FAILED",
      message: "记录不存在或已被更新，请刷新后重试。",
    })
    .mockResolvedValueOnce(
      page([flow({ tasks: [images({ version: 2 }), copy()] })]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  expect(await within(row("图片准备")).findByRole("alert")).toHaveTextContent(
    "请刷新后重试",
  );
  expect(invoke).toHaveBeenCalledTimes(2);
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(within(row("图片准备")).queryByRole("alert")).toBeNull();
});

it("requires a reason and a note for a failure and keeps them until they are saved", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(
      page([
        flow({
          tasks: [
            images({
              hold: "exception",
              exception: "dataMissing",
              holdNote: "缺少白底主图",
              version: 2,
            }),
            copy(),
          ],
        }),
      ]),
    );
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "报告失败" }),
  );
  expect(screen.getByRole("combobox", { name: "失败原因" })).toHaveFocus();
  const save = screen.getByRole("button", { name: "确认失败" });
  await user.click(save);
  expect(screen.getByRole("alert")).toHaveTextContent("请选择失败原因。");
  await chooseSelectOption("失败原因", "数据缺失");
  await user.click(save);
  expect(screen.getByRole("alert")).toHaveTextContent("请填写失败说明。");
  const note = screen.getByRole("textbox", { name: /失败说明/ });
  expect(note).toHaveFocus();
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.type(note, " 缺少白底主图 ");
  await user.click(save);
  expect(screen.getByRole("alert")).toHaveTextContent("运营数据操作失败");
  expect(note).toHaveValue(" 缺少白底主图 ");
  await user.click(save);
  expect(invoke).toHaveBeenCalledWith("fail_ops_flow_task", {
    id: "images",
    version: 1,
    reason: "dataMissing",
    note: "缺少白底主图",
  });
  expect(screen.queryByRole("textbox", { name: /失败说明/ })).toBeNull();
  expect(row("图片准备")).toHaveTextContent("失败：数据缺失");
  expect(row("图片准备")).toHaveTextContent("缺少白底主图");
});

it("keeps a failure draft through a refresh and asks before leaving it", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue(page([flow()]));
  const left = await renderGuarded();
  await user.click(
    actions("图片准备").getByRole("button", { name: "报告失败" }),
  );
  await user.type(screen.getByRole("textbox", { name: /失败说明/ }), "缺图");
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue("缺图");
  await user.click(screen.getByRole("button", { name: "离开" }));
  await user.click(screen.getByRole("button", { name: "继续编辑" }));
  expect(left).not.toHaveBeenCalled();
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue("缺图");
  await user.click(screen.getByRole("button", { name: "离开" }));
  await user.click(screen.getByRole("button", { name: "保存后离开" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "请选择失败原因。",
  );
  expect(left).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "离开" }));
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(left).toHaveBeenCalledOnce();
  expect(screen.queryByRole("textbox", { name: /失败说明/ })).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("saves every failure draft in turn before leaving", async () => {
  const user = userEvent.setup();
  const saved = failed(images(), "缺图");
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(later(page([flow({ tasks: [saved, copy()] })])))
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(
      later(page([flow({ tasks: [saved, failed(copy(), "缺卖点")] })])),
    );
  const left = await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await draftFailure(user, "文案准备", "缺卖点");
  const focus = vi.spyOn(HTMLElement.prototype, "focus");
  await press(user, "离开");
  await press(user, "保存后离开");
  await waitFor(() => expect(left).toHaveBeenCalledOnce());
  expect(reported()).toEqual(["images v1：缺图", "copy v1：缺卖点"]);
  expect(invoke).toHaveBeenCalledTimes(5);
  // 还在保存下一份时，页面不先跳到已保存的任务。
  expect(focus.mock.contexts).not.toContain(row("图片准备"));
});

it("stays at the draft that could not be saved and sends only that one again", async () => {
  const user = userEvent.setup();
  const saved = failed(images(), "缺图");
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(later(page([flow({ tasks: [saved, copy()] })])))
    .mockRejectedValueOnce(unavailable)
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(
      later(page([flow({ tasks: [saved, failed(copy(), "缺卖点")] })])),
    );
  const left = await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await draftFailure(user, "文案准备", "缺卖点");
  await press(user, "离开");
  await press(user, "保存后离开");
  expect(await within(row("文案准备")).findByRole("alert")).toHaveTextContent(
    "商品 SAMPLE-STYLE-1 · 版本 1（店铺 sample-store-a）的「文案准备」失败说明没有保存：运营数据操作失败，请重试。",
  );
  await waitFor(() => expect(row("文案准备")).toHaveFocus());
  expect(row("图片准备")).toHaveTextContent("失败：数据缺失");
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue(
    "缺卖点",
  );
  expect(left).not.toHaveBeenCalled();

  await press(user, "离开");
  await press(user, "保存后离开");
  await waitFor(() => expect(left).toHaveBeenCalledOnce());
  expect(reported()).toEqual([
    "images v1：缺图",
    "copy v1：缺卖点",
    "copy v1：缺卖点",
  ]);
});

it.each([
  ["reason", "请选择失败原因。"],
  ["note", "请填写失败说明。"],
] as const)(
  "stays at the missing %s of the next draft after an earlier one was saved",
  async (missing, message) => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    const saving = deferred<object>();
    const reading = deferred<FlowPage>();
    invoke
      .mockResolvedValueOnce(page([flow()]))
      .mockReturnValueOnce(saving.promise)
      .mockReturnValueOnce(reading.promise);
    const left = await renderGuarded();
    await draftFailure(user, "图片准备", "缺图");
    await user.click(
      actions("文案准备").getByRole("button", { name: "报告失败" }),
    );
    const form = within(
      screen.getByRole("form", { name: "报告失败：文案准备" }),
    );
    const reason = form.getByRole("combobox", { name: "失败原因" });
    const note = form.getByRole("textbox", { name: /失败说明/ });
    if (missing === "reason") await user.type(note, "缺卖点");
    else {
      await user.click(reason);
      await user.click(screen.getByRole("option", { name: "数据缺失" }));
    }
    await press(user, "离开");
    await press(user, "保存后离开");
    // 桌面上写入和读取都比界面更新慢，第一份的焦点要等第二份校验完才移。
    await waitFor(() => expect(reported()).toEqual(["images v1：缺图"]));
    await nextFrame();
    saving.resolve({});
    expect(await screen.findByText("已记录「图片准备」失败。")).toBeVisible();
    await nextFrame();
    reading.resolve(
      page([flow({ tasks: [failed(images(), "缺图"), copy()] })]),
    );
    await waitFor(() =>
      expect(row("图片准备")).toHaveTextContent("失败：数据缺失"),
    );
    await nextFrame();
    expect(missing === "reason" ? reason : note).toHaveFocus();
    const alert = within(row("文案准备")).getByRole("alert");
    expect(alert).toHaveTextContent(message);
    expect(scroll.mock.contexts).toContain(alert);
    expect(left).not.toHaveBeenCalled();
    expect(reported()).toEqual(["images v1：缺图"]);
  },
);

it("still says what is missing when the next draft's task turns out to have a newer version", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(
      later(
        page([
          flow({ tasks: [failed(images(), "缺图"), copy({ version: 2 })] }),
        ]),
      ),
    );
  await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await user.click(
    actions("文案准备").getByRole("button", { name: "报告失败" }),
  );
  await user.type(
    within(row("文案准备")).getByRole("textbox", { name: /失败说明/ }),
    "缺卖点",
  );
  await press(user, "离开");
  await press(user, "保存后离开");
  expect(
    await within(row("文案准备")).findByText("请选择失败原因。"),
  ).toBeVisible();
  expect(
    within(row("文案准备")).getByRole("combobox", { name: "失败原因" }),
  ).toHaveFocus();
});

it.each([
  { state: "not saved", first: [], shows: /没有保存：运营数据操作失败/ },
  {
    state: "saved but not read again",
    first: [{}],
    shows: "已记录「图片准备」失败。",
  },
  {
    state: "refused as out of date",
    first: [],
    shows: /没有保存：现在显示的内容可能已过期/,
  },
])(
  "stops at a draft that was $state on leave even if WebKit gives focus back to another draft",
  async ({ state, first, shows }) => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    invoke.mockResolvedValueOnce(page([flow()]));
    for (const value of first) invoke.mockResolvedValueOnce(value);
    invoke.mockImplementationOnce(() => later(null)().then(refused));
    const left = await renderGuarded();
    await draftFailure(user, "图片准备", "缺图");
    await draftFailure(user, "文案准备", "缺卖点");
    const note = within(row("文案准备")).getByRole("textbox");
    if (state === "refused as out of date") {
      await press(user, "刷新");
      await screen.findByText(/^刷新失败/);
      await user.click(note);
    }
    // WebKit 点按钮不给按钮焦点，弹窗关闭后焦点还给之前写的输入框。
    act(() => note.blur());
    fireEvent.click(screen.getByRole("button", { name: "离开" }));
    const returned = vi.fn();
    note.addEventListener("focus", returned);
    await press(user, "保存后离开");
    const message = await screen.findByText(shows);
    await waitFor(() =>
      expect(state === "not saved" ? row("图片准备") : message).toHaveFocus(),
    );
    expect(returned).toHaveBeenCalledOnce();
    // 最后滚动到错误或结果提示，任务比窗口高时也能看到。
    expect(scroll.mock.contexts.slice(-1)).toEqual([message]);
    expect(left).not.toHaveBeenCalled();
  },
);

it("waits for a running refresh before saving a draft on leave", async () => {
  const user = userEvent.setup();
  const reading = deferred<FlowPage>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockReturnValueOnce(reading.promise)
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(
      later(page([flow({ tasks: [failed(images(), "缺图"), copy()] })])),
    );
  const left = await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await press(user, "刷新");
  await press(user, "离开");
  await press(user, "保存后离开");
  await nextFrame();
  expect(reported()).toEqual([]);
  await act(async () => reading.resolve(page([flow()])));
  await waitFor(() => expect(left).toHaveBeenCalledOnce());
  expect(reported()).toEqual(["images v1：缺图"]);
});

it("keeps a draft unsaved while the list is out of date and drops the hint after a refresh", async () => {
  const user = userEvent.setup();
  // 每条流程的任务名称相同，提示要写明是哪一条。
  const other = flow({
    object: { kind: "product", id: "SAMPLE-STYLE-2", version: "1" },
    tasks: [copy({ id: "other" })],
  });
  invoke
    .mockResolvedValueOnce(page([other, flow()]))
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce(page([other, flow()]))
    .mockImplementationOnce(later({}))
    .mockImplementationOnce(
      later(page([flow({ tasks: [failed(images(), "缺图"), copy()] })])),
    );
  const left = await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await press(user, "刷新");
  expect(await screen.findByRole("alert")).toHaveTextContent("刷新失败");
  await press(user, "离开");
  await press(user, "保存后离开");
  const hint = await screen.findByText(
    "商品 SAMPLE-STYLE-1 · 版本 1（店铺 sample-store-a）的「图片准备」失败说明没有保存：现在显示的内容可能已过期，请先刷新。",
  );
  await waitFor(() => expect(hint).toHaveFocus());
  expect(within(row("图片准备")).queryByRole("alert")).toBeNull();
  expect(left).not.toHaveBeenCalled();
  expect(reported()).toEqual([]);

  await press(user, "刷新");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue("缺图");
  await press(user, "离开");
  await press(user, "保存后离开");
  await waitFor(() => expect(left).toHaveBeenCalledOnce());
  expect(reported()).toEqual(["images v1：缺图"]);
});

it("shows why a draft was refused when the awaited refresh brings a newer task", async () => {
  const user = userEvent.setup();
  const reading = deferred<FlowPage>();
  invoke
    .mockResolvedValueOnce(page([flow()]))
    .mockReturnValueOnce(reading.promise)
    .mockRejectedValueOnce({
      code: "OPS_WORKFLOW_FAILED",
      message: "记录不存在或已被更新，请刷新后重试。",
    });
  const left = await renderGuarded();
  await draftFailure(user, "图片准备", "缺图");
  await press(user, "刷新");
  await press(user, "离开");
  await press(user, "保存后离开");
  await nextFrame();
  await act(async () =>
    reading.resolve(page([flow({ tasks: [images({ version: 2 }), copy()] })])),
  );
  expect(await within(row("图片准备")).findByRole("alert")).toHaveTextContent(
    "商品 SAMPLE-STYLE-1 · 版本 1（店铺 sample-store-a）的「图片准备」失败说明没有保存：记录不存在或已被更新，请刷新后重试。",
  );
  expect(reported()).toEqual(["images v1：缺图"]);
  expect(left).not.toHaveBeenCalled();
});

it.each(["离开", "回放样例"])(
  "does not go on to %s when the report was saved but the list could not be read again",
  async (trigger) => {
    const user = userEvent.setup();
    invoke
      .mockResolvedValueOnce(page([flow()]))
      .mockImplementationOnce(later({}))
      .mockRejectedValueOnce(unavailable)
      .mockResolvedValueOnce(
        page([flow({ tasks: [failed(images(), "缺图"), copy()] })]),
      )
      .mockResolvedValueOnce(receipt())
      .mockResolvedValue(page([flow()]));
    const left = await renderGuarded();
    const gone = () =>
      left.mock.calls.length +
      invoke.mock.calls.filter(([name]) => name === "replay_ops_event_sample")
        .length;
    await user.click(screen.getByRole("button", { name: /合成样例/ }));
    await draftFailure(user, "图片准备", "缺图");
    await press(user, trigger);
    await press(user, "保存后离开");
    expect(await screen.findByText(/^刷新失败/)).toBeVisible();
    await waitFor(() =>
      expect(screen.getByText("已记录「图片准备」失败。")).toHaveFocus(),
    );
    expect(gone()).toBe(0);
    await press(user, "刷新");
    await press(user, trigger);
    expect(gone()).toBe(1);
    expect(reported()).toEqual(["images v1：缺图"]);
  },
);

it("returns focus to the trigger and drops the error when a failure report is abandoned", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue(page([flow()]));
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await user.click(
    actions("图片准备").getByRole("button", { name: "报告失败" }),
  );
  // 只填说明、不选原因也不能提交。
  await user.type(screen.getByRole("textbox", { name: /失败说明/ }), "缺图");
  await user.click(screen.getByRole("button", { name: "确认失败" }));
  expect(screen.getByRole("alert")).toHaveTextContent("请选择失败原因。");
  await user.click(
    within(row("图片准备")).getByRole("button", { name: "取消" }),
  );
  expect(
    actions("图片准备").getByRole("button", { name: "报告失败" }),
  ).toHaveFocus();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(invoke).toHaveBeenCalledOnce();
});

it("offers the matching way out of every held state and confirms a cancellation", async () => {
  const user = userEvent.setup();
  const held = (tasks: FlowTask[]) => page([flow({ tasks, joins: [] })]);
  invoke
    .mockResolvedValueOnce(held([images()]))
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(held([images({ hold: "paused", version: 2 })]))
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(
      held([
        images({ hold: "exception", exception: "sourceError", version: 3 }),
      ]),
    )
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(held([images({ version: 4 })]))
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(held([images({ hold: "cancelled", version: 5 })]))
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce(held([images({ version: 6 })]));
  const act = (name: string) =>
    user.click(actions("图片准备").getByRole("button", { name }));
  const sent = (version: number, action: string) =>
    expect(invoke).toHaveBeenCalledWith("update_ops_task", {
      input: { id: "images", version, action },
    });
  render(<WorkflowPanel />);
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });

  await act("暂停");
  sent(1, "pause");
  expect(row("图片准备")).toHaveTextContent("已暂停");
  expect(screen.queryByRole("button", { name: "标记完成" })).toBeNull();
  await act("继续");
  sent(2, "resume");
  expect(row("图片准备")).toHaveTextContent("失败：数据源报错");
  await act("已处理");
  sent(3, "resolveException");

  await act("取消任务");
  const keep = screen.getByRole("button", { name: "保留" });
  expect(keep).toHaveFocus();
  expect(row("图片准备")).toHaveTextContent("依赖它的后续任务也不会生成");
  await user.click(keep);
  expect(
    actions("图片准备").getByRole("button", { name: "取消任务" }),
  ).toHaveFocus();
  expect(invoke).toHaveBeenCalledTimes(7);
  await act("取消任务");
  await user.click(screen.getByRole("button", { name: "确认取消" }));
  sent(4, "cancel");
  expect(row("图片准备")).toHaveTextContent("已取消");
  expect(row("图片准备")).toHaveFocus();
  expect(screen.queryByRole("button", { name: "取消任务" })).toBeNull();
  await act("重跑");
  sent(5, "rerun");
  expect(row("图片准备")).toHaveTextContent("待处理");
});

it("replays a sample on request and tells new tasks from a repeated event", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([]))
    .mockResolvedValueOnce(receipt({ created: ["images", "copy"] }))
    .mockResolvedValueOnce(page([flow()]))
    .mockResolvedValueOnce(receipt({ duplicate: true }))
    .mockResolvedValueOnce(page([flow()]))
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce(receipt({ existing: ["images"] }))
    .mockRejectedValueOnce(unavailable);
  render(<WorkflowPanel />);
  const samples = await screen.findByRole("button", { name: /合成样例/ });
  expect(samples).toHaveAttribute("aria-expanded", "false");
  expect(screen.queryByRole("button", { name: "回放样例" })).toBeNull();
  await user.click(samples);
  expect(screen.getByText(/写入本机数据库/)).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "店铺" })).toBeNull();
  await chooseSelectOption("样例", "人工操作：商品定款");
  await chooseSelectOption("店铺", "sample-store-b");
  await chooseSelectOption("对象版本", "2");
  const replay = screen.getByRole("button", { name: "回放样例" });
  await user.click(replay);
  expect(invoke).toHaveBeenNthCalledWith(2, "replay_ops_event_sample", {
    input: { sample: "manual", storeId: "sample-store-b", objectVersion: "2" },
  });
  expect(await screen.findByText("已生成 2 个任务。")).toBeVisible();
  expect(row("图片准备")).toBeVisible();
  expect(replay).toHaveFocus();
  await user.click(replay);
  expect(
    await screen.findByText("这个事件已经处理过，没有重复生成任务。"),
  ).toBeVisible();
  await user.click(replay);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "运营数据操作失败",
  );
  expect(invoke).toHaveBeenCalledTimes(6);
  await user.click(replay);
  expect(await screen.findByText(/^刷新失败/)).toBeVisible();
  expect(screen.getByText(/^沿用已有的 1 个任务/)).toBeVisible();
  await nextFrame();
  expect(replay).toHaveFocus();
});

it("pages through flows and asks before dropping an unsaved failure report", async () => {
  const user = userEvent.setup();
  const other = flow({
    object: { kind: "product", id: "SAMPLE-STYLE-9", version: "1" },
  });
  invoke
    .mockResolvedValueOnce(page([flow()], { total: 31 }))
    .mockRejectedValueOnce(unavailable)
    .mockResolvedValueOnce(page([other], { total: 31, page: 2 }))
    .mockResolvedValueOnce(page([flow()], { total: 31 }));
  render(
    <UnsavedChangesProvider>
      <WorkflowPanel />
    </UnsavedChangesProvider>,
  );
  expect(await screen.findByText(/^第 1 页，共 31 条流程/)).toBeVisible();
  expect(screen.getByRole("button", { name: "上一页" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await user.click(screen.getByRole("button", { name: "下一页" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("刷新失败");
  expect(screen.getByText(/^第 1 页，共 31 条流程/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "下一页" }));
  expect(await screen.findByText(/^第 2 页，共 31 条流程/)).toHaveFocus();
  expect(invoke).toHaveBeenLastCalledWith("list_ops_flows", { page: 2 });
  expect(screen.getByRole("region", { name: /SAMPLE-STYLE-9/ })).toBeVisible();
  expect(screen.getByRole("button", { name: "下一页" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );

  await user.click(
    actions("图片准备").getByRole("button", { name: "报告失败" }),
  );
  await user.type(screen.getByRole("textbox", { name: /失败说明/ }), "缺图");
  await user.click(screen.getByRole("button", { name: "上一页" }));
  expect(invoke).toHaveBeenCalledTimes(3);
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(await screen.findByText(/^第 1 页，共 31 条流程/)).toBeVisible();
});

it("does not present a replay without tasks as success", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([]))
    .mockResolvedValueOnce(receipt({ pending: true }))
    .mockResolvedValueOnce(
      page([
        flow({
          events: [event({ status: "pending", created: [] })],
          tasks: [],
          joins: [],
        }),
      ]),
    );
  render(<WorkflowPanel />);
  await user.click(await screen.findByRole("button", { name: /合成样例/ }));
  await press(user, "回放样例");
  expect(
    await screen.findByText("事件已保存，任务尚未生成。请点「继续处理」。"),
  ).toBeVisible();
  expect(
    screen.getByRole("button", { name: "继续处理 1 条未完成事件" }),
  ).toBeEnabled();
});

/** 打开第 2 页，那里只有 SAMPLE-STYLE-1 一条流程，并为「文案准备」写好失败说明。 */
async function draftOnSecondPage(user: UserEvent, pendingEvents = 0) {
  const other = flow({
    object: { kind: "product", id: "SAMPLE-STYLE-9", version: "1" },
  });
  invoke
    .mockResolvedValueOnce(page([other], { total: 31, pendingEvents }))
    .mockResolvedValueOnce(
      page([flow()], { total: 31, page: 2, pendingEvents }),
    );
  render(
    <UnsavedChangesProvider>
      <WorkflowPanel />
    </UnsavedChangesProvider>,
  );
  await user.click(await screen.findByRole("button", { name: "下一页" }));
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
  await draftFailure(user, "文案准备", "缺卖点");
}

it("asks before a replay leaves a later page and then shows the first page", async () => {
  const user = userEvent.setup();
  await draftOnSecondPage(user);
  invoke
    .mockResolvedValueOnce(receipt({ created: ["review"] }))
    .mockResolvedValueOnce(page([flow()], { total: 31 }));
  await user.click(screen.getByRole("button", { name: /合成样例/ }));
  await press(user, "回放样例");
  expect(invoke).toHaveBeenCalledTimes(2);
  await press(user, "放弃并离开");
  expect(await screen.findByText("已生成 1 个任务。")).toBeVisible();
  expect(invoke).toHaveBeenLastCalledWith("list_ops_flows", { page: 1 });
  expect(screen.getByText(/^第 1 页，共 31 条流程/)).toBeVisible();
});

it("asks before completing a task on a later page and then shows it on the first page", async () => {
  const user = userEvent.setup();
  await draftOnSecondPage(user);
  invoke
    .mockResolvedValueOnce(receipt({ pending: true }))
    .mockResolvedValueOnce(
      page(
        [
          flow({
            events: [event(), event({ id: "e2", status: "pending" })],
            tasks: [images({ status: "done", version: 2 }), copy()],
          }),
        ],
        { total: 31 },
      ),
    );
  const done = () =>
    user.click(actions("图片准备").getByRole("button", { name: "标记完成" }));
  await done();
  await press(user, "继续编辑");
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue(
    "缺卖点",
  );
  expect(invoke).toHaveBeenCalledTimes(2);
  await done();
  await press(user, "放弃并离开");
  expect(
    await screen.findByText(
      "「图片准备」已完成，但后续任务还没有处理。请点「继续处理」。",
    ),
  ).toBeVisible();
  await waitFor(() => expect(row("图片准备")).toHaveFocus());
  expect(invoke).toHaveBeenLastCalledWith("list_ops_flows", { page: 1 });
  expect(
    screen.getByRole("button", { name: "继续处理 1 条未完成事件" }),
  ).toBeEnabled();
});

it.each(
  ["保存后离开", "放弃并离开"].flatMap((answer) =>
    ["标记完成", "继续处理 2 条未完成事件", "回放样例"].map((trigger) => [
      answer,
      trigger,
    ]),
  ),
)("after %s keeps focus on %s, not on the draft", async (answer, trigger) => {
  const user = userEvent.setup();
  await draftOnSecondPage(user, 2);
  await user.click(screen.getByRole("button", { name: /合成样例/ }));
  if (answer === "保存后离开")
    invoke.mockImplementationOnce(later({})).mockImplementationOnce(
      later(
        page([flow({ tasks: [images(), failed(copy(), "缺卖点")] })], {
          total: 31,
          page: 2,
          pendingEvents: 2,
        }),
      ),
    );
  const replays = trigger === "回放样例";
  if (replays)
    invoke
      .mockImplementationOnce(later(receipt({ duplicate: true })))
      .mockImplementationOnce(
        later(page([flow()], { total: 31, pendingEvents: 2 })),
      );
  else
    invoke.mockImplementationOnce(() =>
      later(null)().then(() => Promise.reject(unavailable)),
    );
  const button = screen.getByRole("button", { name: trigger });
  await user.click(button);
  await press(user, answer);
  expect(
    await screen.findByText(
      replays
        ? "这个事件已经处理过，没有重复生成任务。"
        : "运营数据操作失败，请重试。",
    ),
  ).toBeVisible();
  if (replays) await screen.findByText(/^第 1 页/);
  await nextFrame();
  expect(button).toHaveFocus();
  expect(reported()).toEqual(
    answer === "保存后离开" ? ["copy v1：缺卖点"] : [],
  );
});

it("offers to continue on every page and asks before leaving a draft there", async () => {
  const user = userEvent.setup();
  await draftOnSecondPage(user, 2);
  invoke
    .mockResolvedValueOnce({ processed: 2, remaining: 0 })
    .mockResolvedValueOnce(page([flow()], { total: 31 }));
  await press(user, "继续处理 2 条未完成事件");
  expect(invoke).toHaveBeenCalledTimes(2);
  await press(user, "放弃并离开");
  const result = await screen.findByText("已处理 2 条未完成事件。");
  await waitFor(() => expect(result).toHaveFocus());
  expect(invoke).toHaveBeenLastCalledWith("list_ops_flows", { page: 1 });
  expect(screen.queryByRole("button", { name: /继续处理/ })).toBeNull();
});

it("asks before continuing on the first of several pages, where the draft may move to another page", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce(page([flow()], { total: 31, pendingEvents: 1 }));
  await renderGuarded();
  await draftFailure(user, "文案准备", "缺卖点");
  await press(user, "继续处理 1 条未完成事件");
  await press(user, "继续编辑");
  expect(invoke).toHaveBeenCalledOnce();
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue(
    "缺卖点",
  );
});

it("does not ask about a draft that stays on the first page", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(page([flow()], { pendingEvents: 1 }))
    .mockResolvedValueOnce({ processed: 1, remaining: 0 })
    .mockResolvedValueOnce(page([flow()]))
    .mockResolvedValueOnce(receipt())
    .mockResolvedValueOnce(
      page([flow({ tasks: [images({ status: "done", version: 2 }), copy()] })]),
    );
  await renderGuarded();
  await draftFailure(user, "文案准备", "缺卖点");
  await press(user, "继续处理 1 条未完成事件");
  expect(await screen.findByText("已处理 1 条未完成事件。")).toBeVisible();
  await user.click(
    actions("图片准备").getByRole("button", { name: "标记完成" }),
  );
  expect(await screen.findByText("「图片准备」已完成。")).toBeVisible();
  expect(screen.getByRole("textbox", { name: /失败说明/ })).toHaveValue(
    "缺卖点",
  );
});
