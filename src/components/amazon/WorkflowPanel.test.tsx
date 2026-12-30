// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import {
  UnsavedChangesProvider,
  useGuardedNavigation,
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

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

const actions = (label: string) =>
  within(screen.getByRole("group", { name: `操作：${label}` }));
const row = (label: string) =>
  screen
    .getByRole("heading", { level: 4, name: label })
    .closest("li") as HTMLElement;
const events = () =>
  within(screen.getByRole("list", { name: "事件" })).getAllByRole("listitem");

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
  expect(await screen.findByText(/还有 1 条未能处理/)).toBeVisible();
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
  expect(screen.getByText("「图片准备」已完成。")).toBeVisible();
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
  const left = vi.fn();
  invoke.mockResolvedValue(page([flow()]));
  function Leave() {
    const guard = useGuardedNavigation();
    return <button onClick={() => guard(left)}>离开</button>;
  }
  render(
    <UnsavedChangesProvider>
      <WorkflowPanel />
      <Leave />
    </UnsavedChangesProvider>,
  );
  await screen.findByRole("region", { name: /SAMPLE-STYLE-1/ });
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
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(left).toHaveBeenCalledOnce();
  expect(screen.queryByRole("textbox", { name: /失败说明/ })).toBeNull();
});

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
  await user.click(replay);
  expect(
    await screen.findByText("这个事件已经处理过，没有重复生成任务。"),
  ).toBeVisible();
  await user.click(replay);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "运营数据操作失败",
  );
  expect(invoke).toHaveBeenCalledTimes(6);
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
