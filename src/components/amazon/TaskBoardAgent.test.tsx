// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import * as agent from "@/lib/agent-jobs";
import type { AgentJob } from "@/lib/agent-jobs";
import { getAiStatus, type AiProvider, type AiStatus } from "@/lib/ai";
import {
  actOnTask,
  listBoard,
  type BoardCard,
  type Stage,
} from "@/lib/amazon-ops";
import { listTaskConversations } from "@/lib/chat";
import {
  getModelUsage,
  type ModelPrice,
  type ModelUsage,
} from "@/lib/model-usage";
import { chooseSelectOption } from "@/test/select";
import { rendered, settled } from "@/test/timing";
import { TaskBoard } from "./TaskBoard";

vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
  actOnTask: vi.fn(),
}));
vi.mock("@/lib/agent-jobs", async (original) => ({
  ...(await original<typeof import("@/lib/agent-jobs")>()),
  listAgentJobs: vi.fn(),
  startAgentTask: vi.fn(),
  stopAgentJob: vi.fn(),
}));
vi.mock("@/lib/ai", async (original) => ({
  ...(await original<typeof import("@/lib/ai")>()),
  getAiStatus: vi.fn(),
}));
vi.mock("@/lib/model-usage", () => ({ getModelUsage: vi.fn() }));
vi.mock("@/lib/chat", async (original) => ({
  ...(await original<typeof import("@/lib/chat")>()),
  listTaskConversations: vi.fn(),
}));

const board = vi.mocked(listBoard);
const jobs = vi.mocked(agent.listAgentJobs);
const start = vi.mocked(agent.startAgentTask);
const stop = vi.mocked(agent.stopAgentJob);

function card(overrides: Partial<BoardCard> = {}): BoardCard {
  return {
    id: "t1",
    title: "类目节点：Kitchen",
    input: { source: "category", value: "Kitchen" },
    status: "pending",
    hold: null,
    exception: null,
    holdNote: null,
    assignee: null,
    agent: null,
    version: 1,
    updatedBy: "human:local",
    updatedAt: "2026-12-10T08:00:00.000Z",
    candidates: 0,
    p2Pending: 0,
    ...overrides,
  };
}
const garden = (overrides: Partial<BoardCard> = {}) =>
  card({
    id: "t2",
    title: "类目节点：Garden",
    input: { source: "category", value: "Garden" },
    ...overrides,
  });
function job(overrides: Partial<AgentJob> = {}): AgentJob {
  return {
    id: "j1",
    kind: "task",
    taskId: "t1",
    provider: "deepseek",
    model: "sample-chat",
    status: "running",
    stage: "screening",
    rounds: 3,
    lastTool: "cache_lookup",
    costUsd: "0.0123",
    errorCode: null,
    startedAt: "2026-12-10T08:00:00Z",
    finishedAt: null,
    released: false,
    records: [],
    ...overrides,
  };
}
const running = (overrides: Partial<AgentJob> = {}) => {
  const current = job(overrides);
  return { running: current, latest: [current] };
};
const ended = (overrides: Partial<AgentJob> = {}) => ({
  running: null,
  latest: [
    job({
      status: "failed",
      stage: null,
      released: true,
      finishedAt: "2026-12-10T08:05:00Z",
      ...overrides,
    }),
  ],
});
const idle = { running: null, latest: [] };

const ai: AiStatus = {
  settings: { enabled: true, provider: "deepseek", model: "sample-chat" },
  credentials: [
    { provider: "deepseek", stored: true, error: null },
    { provider: "anthropic", stored: true, error: null },
  ],
  settingsError: null,
  testRunning: false,
};
const price = (provider: AiProvider, model: string): ModelPrice => ({
  id: model,
  version: 1,
  provider,
  model,
  input: "1",
  output: "2",
  effectiveFrom: "2026-12-01",
  effectiveTo: null,
  status: "active",
});
const usage: ModelUsage = {
  policy: { monthlyCap: "20", revision: 1 },
  month: "2026-12",
  used: "3.5",
  pending: "0",
  remaining: "16.5",
  shortfall: null,
  unknownCount: 0,
  unpricedCount: 0,
  byModel: [],
  prices: [
    price("anthropic", "sample-large"),
    price("deepseek", "sample-chat"),
  ],
};

const HAND_OVER = "交给内置 Agent";
const region = () => screen.findByRole("region", { name: "任务看板" });
const item = (title: string) =>
  screen.getByRole("heading", { level: 3, name: title }).closest("li")!;
const handOver = (title = "Kitchen") =>
  within(item(title)).getByRole("button", { name: HAND_OVER });
const dialog = () => screen.getByRole("dialog", { name: /交给内置 Agent/ });
const begin = () => within(dialog()).getByRole("button", { name: "开始" });
const stopButton = () => screen.getByRole("button", { name: "停止" });
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
/** 下一次读看板，数据在渲染提交之后、它的 useEffect 执行之前返回。 */
const answerRightAfterRender = (cards: BoardCard[]) =>
  board.mockImplementationOnce(() => rendered().then(() => cards));
/** 卡片到了这一列，焦点也到了这个元素上。 */
async function landed(column: RegExp, target: () => HTMLElement) {
  await settled();
  expect(item("Kitchen").closest("section")).toHaveAccessibleName(column);
  expect(target()).toHaveFocus();
}
const said = () =>
  document.querySelector("[aria-live=polite].sr-only")?.textContent;

function mount(onOpenSettings = vi.fn()) {
  const view = render(
    <UnsavedChangesProvider>
      <TaskBoard onOpenSettings={onOpenSettings} />
    </UnsavedChangesProvider>,
  );
  return {
    ...view,
    onOpenSettings,
    user: userEvent.setup({ advanceTimers: vi.advanceTimersByTime }),
  };
}
/** 打开确认框并等它读完模型和额度。 */
async function open(user: ReturnType<typeof userEvent.setup>) {
  await region();
  await user.click(handOver());
  await vi.waitFor(() =>
    expect(within(dialog()).queryByText("正在读取模型和额度…")).toBeNull(),
  );
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  board.mockResolvedValue([card(), garden()]);
  jobs.mockResolvedValue(idle);
  stop.mockResolvedValue(undefined);
  vi.mocked(getAiStatus).mockResolvedValue(ai);
  vi.mocked(getModelUsage).mockResolvedValue(usage);
  vi.mocked(listTaskConversations).mockResolvedValue({
    entries: [],
    page: 1,
    pageSize: 10,
    total: 0,
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("offers the built-in Agent only on tasks the platform lets it claim", async () => {
  board.mockResolvedValue([
    card({ id: "a", input: { source: "keyword", value: "open" } }),
    card({
      id: "b",
      status: "reporting",
      agent: "内置 Agent",
      input: { source: "keyword", value: "own" },
    }),
    card({
      id: "c",
      agent: "claude",
      input: { source: "keyword", value: "other agent" },
    }),
    card({
      id: "d",
      status: "pricing",
      hold: "paused",
      input: { source: "keyword", value: "paused" },
    }),
    card({
      id: "e",
      status: "reviewing",
      input: { source: "keyword", value: "in review" },
    }),
  ]);
  mount();
  await region();
  expect(jobs).toHaveBeenCalledWith(["a", "b", "c", "d", "e"]);
  for (const title of ["open", "own"])
    expect(handOver(title)).toBeInTheDocument();
  for (const title of ["other agent", "paused", "in review"])
    expect(
      within(item(title)).queryByRole("button", { name: HAND_OVER }),
    ).toBeNull();
});

it("shows vendor, budget, network cost and what is sent, and starts on cancel", async () => {
  const { user } = mount();
  await open(user);
  const box = within(dialog());
  expect(box.getByRole("button", { name: "取消" })).toHaveFocus();
  expect(box.getByText(/本月剩余 \$16\.5/)).toHaveTextContent("上限 $20");
  expect(box.getByRole("combobox", { name: "厂商与模型" })).toHaveTextContent(
    "DeepSeek · sample-chat",
  );
  expect(box.getByText(/将发送给 DeepSeek/)).toHaveTextContent(
    /类目节点：Kitchen.*证据原文.*首批方案.*补充资料.*不发送客户、询盘、客户报价、样品和订单/,
  );
  const network = box.getByRole("checkbox", { name: "允许联网查询卖家精灵" });
  expect(network).not.toBeChecked();
  expect(network).toHaveAccessibleDescription(/消耗卖家精灵额度/);
  expect(box.getByLabelText("补充资料（可选）")).toHaveAccessibleDescription(
    /不能打开 1688.*不保存/,
  );
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(handOver()).toHaveFocus();
  expect(start).not.toHaveBeenCalled();
});

it("starts with the chosen model, notes and network permission, then moves to stop", async () => {
  const { user } = mount();
  await open(user);
  await chooseSelectOption("厂商与模型", "Claude（Anthropic） · sample-large");
  expect(within(dialog()).getByText(/将发送给 Claude/)).toBeVisible();
  await user.type(
    within(dialog()).getByLabelText("补充资料（可选）"),
    "单价 9.5 元",
  );
  await user.click(
    within(dialog()).getByRole("checkbox", { name: "允许联网查询卖家精灵" }),
  );
  let answer: (value: AgentJob) => void = () => undefined;
  start.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await user.click(begin());
  expect(start).toHaveBeenCalledExactlyOnceWith(
    "t1",
    { provider: "anthropic", model: "sample-large" },
    true,
    "单价 9.5 元",
  );
  // 开始之前不能关闭，也不能重复提交。
  await user.click(within(dialog()).getByRole("button", { name: "正在开始…" }));
  await user.keyboard("{Escape}");
  expect(start).toHaveBeenCalledTimes(1);
  expect(dialog()).toBeVisible();

  board.mockResolvedValue([
    card({ status: "screening", version: 2 }),
    garden(),
  ]);
  jobs.mockResolvedValue(running());
  await act(async () => answer(job({ rounds: 0, lastTool: null })));
  expect(screen.queryByRole("dialog")).toBeNull();
  // 看板重读后卡片换到「初筛中」，焦点仍在新卡片的「停止」上。
  await vi.waitFor(() =>
    expect(item("Kitchen").closest("section")).toHaveAccessibleName(/初筛中/),
  );
  expect(
    within(item("Kitchen")).getByRole("button", { name: "停止" }),
  ).toHaveFocus();
  expect(said()).toBe("内置 Agent 已开始处理「类目节点：Kitchen」。");
  expect(
    within(item("Kitchen")).queryByRole("button", { name: HAND_OVER }),
  ).toBeNull();
});

it("shows stage, last tool, rounds and cost, and never writes an unknown cost as zero", async () => {
  jobs.mockResolvedValue(running());
  mount();
  await region();
  const run = await screen.findByRole("group", { name: "内置 Agent 运行中" });
  expect(run).toHaveTextContent("阶段初筛中");
  expect(run).toHaveTextContent("最近操作查找已有数据");
  expect(run).toHaveTextContent("轮数已完成 3 轮");
  expect(run).toHaveTextContent("费用估算 $0.0123");
  jobs.mockResolvedValue(running({ rounds: 4, costUsd: null, lastTool: null }));
  await pass(2000);
  expect(run).toHaveTextContent("轮数已完成 4 轮");
  expect(run).toHaveTextContent("费用未知（有请求没有单价或用量待核实）");
  expect(run).toHaveTextContent("最近操作还没有");
  expect(run).not.toHaveTextContent("$0");
});

it("announces the start, each stage and the end, but not every poll", async () => {
  jobs.mockResolvedValue(running());
  mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  expect(said()).toBe("");
  jobs.mockResolvedValue(running({ rounds: 9 }));
  await pass(2000);
  expect(said()).toBe("");
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await pass(2000);
  expect(said()).toBe("「类目节点：Kitchen」进入待补价。");
  board.mockResolvedValue([card({ status: "reviewing", version: 9 })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  await pass(2000);
  expect(said()).toBe("「类目节点：Kitchen」：已提交报告草稿，待评审。");
});

it("moves the card with the stage and leaves a finished report for human review", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  mount();
  await region();
  (await screen.findByRole("button", { name: "停止" })).focus();
  board.mockResolvedValue([card({ status: "pricing", version: 3 })]);
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await pass(2000);
  expect(item("Kitchen").closest("section")).toHaveAccessibleName(/待补价/);
  expect(screen.getByRole("button", { name: "停止" })).toHaveFocus();

  board.mockResolvedValue([card({ status: "reviewing", version: 6 })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  await pass(2000);
  const result = within(item("Kitchen")).getByText(/已提交报告草稿，待评审。/);
  expect(result).toHaveTextContent("内置 Agent");
  expect(result).toHaveFocus();
  expect(
    within(item("Kitchen")).queryByRole("button", { name: HAND_OVER }),
  ).toBeNull();
  const reads = jobs.mock.calls.length;
  await pass(10000);
  expect(jobs).toHaveBeenCalledTimes(reads);
});

it("keeps focus on the card when the board is read right after a render", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  mount();
  await region();
  (await screen.findByRole("button", { name: "停止" })).focus();
  answerRightAfterRender([card({ status: "pricing", version: 3 })]);
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await vi.advanceTimersByTimeAsync(2000);
  await landed(/待补价/, stopButton);

  answerRightAfterRender([card({ status: "reviewing", version: 6 })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  await vi.advanceTimersByTimeAsync(2000);
  await landed(/待评审/, () =>
    within(item("Kitchen")).getByText(/已提交报告草稿，待评审。/),
  );
});

it("moves to stop when the board is read right after the dialog closes", async () => {
  const { user } = mount();
  await open(user);
  start.mockResolvedValue(job());
  answerRightAfterRender([card({ status: "screening", version: 2 }), garden()]);
  jobs.mockResolvedValue(running());
  begin().click();
  await landed(/初筛中/, stopButton);
});

it("returns to the start button when the dialog closes right after a poll", async () => {
  jobs.mockResolvedValue(running({ taskId: "t2" }));
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await open(user);
  jobs.mockResolvedValue(running({ taskId: "t2", rounds: 4 }));
  const cancel = within(dialog()).getByRole("button", { name: "取消" });
  void rendered().then(() => cancel.click());
  await vi.advanceTimersByTimeAsync(2000);
  await landed(/待领取/, handOver);
});

it.each([
  ["assign form", "指派", "取消"],
  ["attached chats", "已附对话", "关闭"],
])(
  "keeps focus in the card when its %s closes and the waiting board is read at once",
  async (_name, opener, closer) => {
    jobs.mockResolvedValue(running());
    board.mockResolvedValue([card({ status: "screening", version: 2 })]);
    const { user } = mount();
    await region();
    await screen.findByRole("group", { name: "内置 Agent 运行中" });
    await user.click(screen.getByRole("button", { name: opener }));
    jobs.mockResolvedValue(running({ stage: "pricing" }));
    await pass(2000);
    answerRightAfterRender([card({ status: "pricing", version: 3 })]);
    screen.getByRole("button", { name: closer }).click();
    await landed(/待补价/, stopButton);
  },
);

it("shows the whole card in its new column before focusing stop", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  mount();
  await region();
  (await screen.findByRole("button", { name: "停止" })).focus();
  let focusedBefore: Element | null = null;
  const scroll = vi
    .spyOn(Element.prototype, "scrollIntoView")
    .mockImplementation(() => {
      focusedBefore = document.activeElement;
    });
  board.mockResolvedValue([card({ status: "pricing", version: 3 })]);
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await pass(2000);
  expect(scroll.mock.contexts).toEqual([item("Kitchen")]);
  expect(scroll).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
  // 反过来先聚焦再滚动，比窗口高的卡片会把按钮又滚出窗口。
  expect(focusedBefore).toBe(document.body);
  await landed(/待补价/, stopButton);
});

it.each([
  ["a filter has focus", () => screen.getByRole("combobox", { name: "类目" })],
  ["nothing has focus", () => document.body],
])(
  "neither moves focus nor scrolls to the card while %s",
  async (_name, target) => {
    jobs.mockResolvedValue(running());
    board.mockResolvedValue([card({ status: "screening", version: 2 })]);
    mount();
    await region();
    await screen.findByRole("group", { name: "内置 Agent 运行中" });
    target().focus();
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    answerRightAfterRender([card({ status: "pricing", version: 3 })]);
    jobs.mockResolvedValue(running({ stage: "pricing" }));
    await vi.advanceTimersByTimeAsync(2000);
    await landed(/待补价/, target);
    expect(scroll).not.toHaveBeenCalled();
  },
);

it("drops the old result once people have decided", async () => {
  board.mockResolvedValue([card({ status: "kept" })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  mount();
  await region();
  expect(screen.queryByText(/已提交报告草稿/)).toBeNull();
});

it.each<[string, Stage, Partial<AgentJob>, number]>([
  ["people rerun the task", "pending", { status: "succeeded" }, 1],
  ["another Agent finishes it", "reviewing", { errorCode: "PRICE_MISSING" }, 0],
  [
    "another Agent finishes it after the app was closed",
    "reviewing",
    { status: "interrupted", finishedAt: null },
    0,
  ],
])("drops the old result once %s", async (_name, status, run, buttons) => {
  board.mockResolvedValue([
    card({ status, updatedAt: "2026-12-10T09:00:00.000Z" }),
  ]);
  jobs.mockResolvedValue(ended(run));
  mount();
  await region();
  await pass(0);
  expect(screen.queryByText(/^内置 Agent ·/)).toBeNull();
  expect(screen.queryAllByRole("button", { name: HAND_OVER })).toHaveLength(
    buttons,
  );
});

it("stops a run, says the task is free again and returns to the start button", async () => {
  jobs.mockResolvedValue(running());
  const { user } = mount();
  await region();
  const button = await screen.findByRole("button", { name: "停止" });
  button.focus();
  await user.keyboard("{Enter}");
  expect(stop).toHaveBeenCalledExactlyOnceWith("j1");
  const stopping = screen.getByRole("button", { name: "正在停止…" });
  expect(stopping).toHaveAttribute("aria-disabled", "true");
  expect(stopping).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(stop).toHaveBeenCalledTimes(1);
  jobs.mockResolvedValue(ended({ status: "cancelled", errorCode: "STOPPED" }));
  await pass(2000);
  expect(
    within(item("Kitchen")).getByText(/已停止。任务已放回，可重新开始。/),
  ).toBeVisible();
  expect(handOver()).toHaveFocus();
});

it("keeps the run on the card with the reason when stopping fails", async () => {
  jobs.mockResolvedValue(running());
  stop.mockRejectedValue({ code: "STORAGE", message: "暂时不能停止。" });
  const { user } = mount();
  await region();
  await user.click(await screen.findByRole("button", { name: "停止" }));
  expect(await within(item("Kitchen")).findByRole("alert")).toHaveTextContent(
    "没有停止：暂时不能停止。",
  );
  expect(screen.getByRole("button", { name: "停止" })).toBeEnabled();
});

it("keeps the notes when the start fails, and rereads the runs", async () => {
  start.mockRejectedValue({
    code: "AGENT_DISABLED",
    message: "内置 Agent 已停用。",
  });
  const { user, onOpenSettings } = mount();
  await open(user);
  await user.type(within(dialog()).getByLabelText("补充资料（可选）"), "资料");
  await user.click(begin());
  expect(await within(dialog()).findByRole("alert")).toHaveTextContent(
    "没有开始：内置 Agent 已停用。",
  );
  expect(within(dialog()).getByLabelText("补充资料（可选）")).toHaveValue(
    "资料",
  );
  expect(within(dialog()).getByText(/补充资料不保留/)).toBeVisible();
  // 可能已有别的运行，重新读一次状态。
  expect(jobs).toHaveBeenCalledTimes(2);
  await user.click(within(dialog()).getByRole("button", { name: "去设置" }));
  await vi.waitFor(() =>
    expect(onOpenSettings).toHaveBeenCalledExactlyOnceWith("ops-agents"),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(handOver()).toHaveFocus();
});

it("explains a task that was claimed or reassigned elsewhere and rereads the board", async () => {
  start.mockRejectedValue({
    code: "no_task",
    message: "暂无可领取的选品任务。",
  });
  const { user } = mount();
  await open(user);
  board.mockResolvedValue([card({ agent: "claude", version: 2 }), garden()]);
  await user.click(begin());
  expect(await within(dialog()).findByRole("alert")).toHaveTextContent(
    /暂无可领取的选品任务。.*其他 Agent.*15 分钟/,
  );
  await user.click(within(dialog()).getByRole("button", { name: "取消" }));
  expect(
    within(item("Kitchen")).queryByRole("button", { name: HAND_OVER }),
  ).toBeNull();
  expect(item("Kitchen")).toHaveTextContent("Agentclaude");
  // 开始按钮已经没有了，焦点留在这张卡片里。
  expect(
    within(item("Kitchen")).getByRole("button", { name: "指派" }),
  ).toHaveFocus();
});

it("refuses notes over the limit without cutting them, and keeps them after closing", async () => {
  const { user } = mount();
  await open(user);
  const notes = within(dialog()).getByLabelText("补充资料（可选）");
  await user.click(notes);
  await user.paste("字".repeat(20001));
  expect(notes).toHaveValue("字".repeat(20001));
  expect(notes).toBeInvalid();
  expect(begin()).toHaveAccessibleDescription(/最多 20,000 字，现在 20,001 字/);
  await user.click(begin());
  expect(start).not.toHaveBeenCalled();
  await user.keyboard("{Backspace}");
  await user.click(notes);
  await user.keyboard("{Escape}");
  await open(user);
  expect(within(dialog()).getByLabelText("补充资料（可选）")).toHaveValue(
    (notes as HTMLTextAreaElement).value,
  );
  await user.click(within(dialog()).getByRole("button", { name: "取消" }));
  // 换一个任务不带上一个任务的资料。
  await user.click(handOver("Garden"));
  expect(within(dialog()).getByLabelText("补充资料（可选）")).toHaveValue("");
});

it("keeps each task's notes until that task starts", async () => {
  const { user } = mount();
  const notes = () => within(dialog()).getByLabelText("补充资料（可选）");
  const cancel = () => within(dialog()).getByRole("button", { name: "取消" });
  await open(user);
  await user.type(notes(), "甲");
  await user.click(cancel());
  await user.click(handOver("Garden"));
  expect(notes()).toHaveValue("");
  await user.type(notes(), "乙");
  await user.click(cancel());
  await open(user);
  expect(notes()).toHaveValue("甲");
  start.mockResolvedValue(job());
  jobs.mockResolvedValue(running());
  await user.click(begin());
  await user.click(handOver("Garden"));
  expect(notes()).toHaveValue("乙");
  await user.click(cancel());
  jobs.mockResolvedValue(ended({ errorCode: "ROUND_LIMIT" }));
  await pass(2000);
  await open(user);
  expect(notes()).toHaveValue("");
  // 去设置会离开看板，丢掉的还有别的任务的资料。
  start.mockRejectedValue({ code: "AGENT_DISABLED", message: "已停用。" });
  await user.click(begin());
  expect(await within(dialog()).findByText(/补充资料不保留/)).toBeVisible();
});

it("runs one job at a time and unblocks the dialog when it ends", async () => {
  jobs.mockResolvedValue(running({ taskId: "t2" }));
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await open(user);
  expect(begin()).toHaveAccessibleDescription(
    /正在处理「类目节点：Garden」.*一次只运行一个/,
  );
  await user.click(begin());
  expect(start).not.toHaveBeenCalled();
  await chooseSelectOption("厂商与模型", "Claude（Anthropic） · sample-large");
  let answer: (value: ModelUsage) => void = () => undefined;
  vi.mocked(getModelUsage).mockReturnValue(
    new Promise((resolve) => (answer = resolve)),
  );
  jobs.mockResolvedValue(
    ended({ taskId: "t2", status: "cancelled", errorCode: "STOPPED" }),
  );
  await pass(2000);
  // 刚结束的运行也花了钱，读到新的额度才能开始。
  expect(begin()).toHaveAttribute("aria-disabled", "true");
  await act(async () => answer({ ...usage, remaining: "0.5" }));
  expect(begin()).toHaveAttribute("aria-disabled", "false");
  expect(within(dialog()).getByText(/本月剩余 \$0\.5/)).toBeVisible();
  expect(
    within(dialog()).getByRole("combobox", { name: "厂商与模型" }),
  ).toHaveTextContent("Claude（Anthropic） · sample-large");
});

it("says quote recognition is running when that blocks the start", async () => {
  jobs.mockResolvedValue(running({ kind: "quote", taskId: null, stage: null }));
  const { user } = mount();
  await open(user);
  expect(begin()).toHaveAccessibleDescription(/正在识别报价/);
});

it.each<[string, Partial<AgentJob>, Partial<BoardCard>, RegExp]>([
  [
    "a platform hold",
    { errorCode: "TASK_FAILED" },
    {
      status: "screening",
      hold: "exception",
      exception: "sourceError",
      holdNote: "没有可用的缓存数据。",
    },
    /失败：任务被标记为异常。原因见上方的异常说明，点「已处理」后可重新开始。$/,
  ],
  [
    "a missing purchase price",
    { errorCode: "PRICE_MISSING" },
    { status: "pricing" },
    /失败：缺少采购价。任务已放回。请补充资料后再开始，或由外部 Agent 补录。$/,
  ],
  [
    "a missing purchase price while screening",
    { errorCode: "PRICE_MISSING" },
    { status: "screening" },
    /失败：缺少采购价。任务已放回。请补充资料后再开始，或由外部 Agent 补录。$/,
  ],
  [
    "a missing purchase price of a candidate released later",
    { errorCode: "PRICE_MISSING" },
    { status: "reporting" },
    /失败：缺少采购价。任务已放回。请补充资料后再开始，或由外部 Agent 补录。$/,
  ],
  [
    "a purchase price added since",
    { errorCode: "PRICE_MISSING" },
    { status: "shortlisted", updatedAt: "2026-12-10T09:00:00.000Z" },
    /失败：缺少采购价。任务已放回，可重新开始。$/,
  ],
  [
    "a risk only a person can judge",
    { errorCode: "HUMAN_REVIEW_REQUIRED" },
    { status: "pricing", p2Pending: 1 },
    /失败：有风险要先由人核对。任务已放回。请先在选品简化表处理待判定的 P2，或补充可用候选，再重新开始。$/,
  ],
  [
    "no submission",
    { errorCode: "NO_SUBMISSION" },
    { status: "pricing" },
    /没有提交结果。任务已放回，可重新开始。$/,
  ],
  [
    "a tool that keeps failing",
    { errorCode: "TOOL_FAILED" },
    { status: "screening" },
    /连续三轮因同一原因失败。任务已放回，可重新开始。$/,
  ],
  [
    "a local write that failed",
    { errorCode: "STORAGE_FAILED" },
    { status: "screening" },
    /失败：本机数据库读写失败。请检查磁盘空间后重新开始，仍然失败时请重启应用。任务没能放回时最多锁定 15 分钟。$/,
  ],
  [
    "a cap removed during the run",
    { errorCode: "MODEL_CAP_REQUIRED" },
    { status: "screening" },
    /失败：每月费用上限被取消。任务已放回，可重新开始。$/,
  ],
  [
    "a vendor error",
    { errorCode: "PROVIDER_ERROR" },
    { status: "reporting" },
    /失败：模型厂商返回错误。任务已放回，可重新开始。$/,
  ],
  [
    "changed settings",
    { status: "cancelled", errorCode: "SETTINGS_CHANGED" },
    { status: "screening" },
    /已停止：设置、密钥或数据库有变化。任务已放回，可重新开始。$/,
  ],
  [
    "a restored database with the old lease still running",
    { status: "cancelled", errorCode: "SETTINGS_CHANGED", released: false },
    { status: "screening" },
    /已停止：设置、密钥或数据库有变化。请查看当前任务状态。若仍被锁定，请等锁定到期后再试，最长 15 分钟。$/,
  ],
  [
    "a task paused elsewhere",
    { errorCode: "LEASE_LOST" },
    { status: "screening", hold: "paused" },
    /已结束：任务被暂停、改派、重跑或取消，或锁定到期。以卡片现在的状态为准。$/,
  ],
  [
    "a task paused after it was released",
    { errorCode: "ROUND_LIMIT" },
    { status: "screening", hold: "paused" },
    /失败：达到一次运行的轮数上限。任务已放回。$/,
  ],
  [
    "a closed app",
    { status: "interrupted", finishedAt: null },
    { status: "screening" },
    /\d{2}:\d{2} 开始：应用退出，运行中断。任务最多锁定 15 分钟，到期后可重新开始。$/,
  ],
  [
    "an unknown code",
    { errorCode: "SOMETHING_NEW" },
    { status: "screening" },
    /失败：原因代码 SOMETHING_NEW。$/,
  ],
])("explains the last run after %s", async (_name, run, state, text) => {
  board.mockResolvedValue([card(state)]);
  jobs.mockResolvedValue(ended(run));
  mount();
  await region();
  const result = await within(item("Kitchen")).findByText(text);
  expect(result).toHaveTextContent(
    /^内置 Agent · \d{4}-\d{2}-\d{2} \d{2}:\d{2}/,
  );
});

it("picks up the run after leaving the page and coming back", async () => {
  jobs.mockResolvedValue(running());
  const first = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  first.unmount();
  const reads = jobs.mock.calls.length;
  await pass(10000);
  expect(jobs).toHaveBeenCalledTimes(reads);

  jobs.mockResolvedValue(running({ rounds: 12 }));
  mount();
  await region();
  expect(
    await screen.findByRole("group", { name: "内置 Agent 运行中" }),
  ).toHaveTextContent("已完成 12 轮");
});

it("ends the run on the card when the task is reassigned elsewhere", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  board.mockResolvedValue([
    card({ status: "screening", version: 3, agent: "claude" }),
  ]);
  jobs.mockResolvedValue(ended({ errorCode: "LEASE_LOST" }));
  await pass(2000);
  expect(item("Kitchen")).toHaveTextContent("Agentclaude");
  expect(item("Kitchen")).toHaveTextContent(
    "已结束：任务被暂停、改派、重跑或取消，或锁定到期。以卡片现在的状态为准。",
  );
  expect(
    within(item("Kitchen")).queryByRole("button", { name: HAND_OVER }),
  ).toBeNull();
});

it("keeps the last progress and says so on the card while the status cannot be read", async () => {
  jobs.mockResolvedValue(running());
  mount();
  await region();
  const run = await screen.findByRole("group", { name: "内置 Agent 运行中" });
  jobs.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  await pass(2000);
  expect(screen.getByRole("alert")).toHaveTextContent(
    "读取运行状态失败：暂时不能读取。正在重试，下面是上次读到的进度。",
  );
  expect(run).toContainElement(screen.getByRole("alert"));
  expect(run).toHaveTextContent("已完成 3 轮");
  await pass(2000);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("offers a retry when the status cannot be read at first", async () => {
  jobs.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  const { user } = mount();
  await region();
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取内置 Agent 运行状态失败：暂时不能读取。",
  );
  jobs.mockResolvedValue(running());
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(
    await screen.findByRole("group", { name: "内置 Agent 运行中" }),
  ).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("does not throw away an open assign form when the run ends", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await user.click(screen.getByRole("button", { name: "指派" }));
  await user.type(screen.getByPlaceholderText("留空表示未指派"), "甲");
  const reads = board.mock.calls.length;
  board.mockResolvedValue([card({ status: "reviewing", version: 6 })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  await pass(2000);
  expect(screen.getByPlaceholderText("留空表示未指派")).toHaveValue("甲");
  expect(board).toHaveBeenCalledTimes(reads);
  await user.click(screen.getByRole("button", { name: "取消" }));
  await vi.waitFor(() =>
    expect(item("Kitchen").closest("section")).toHaveAccessibleName(/待评审/),
  );
  expect(board).toHaveBeenCalledTimes(reads + 1);
});

it("shows the submitted report while an open form elsewhere holds the board back", async () => {
  jobs.mockResolvedValue(running({ stage: "reporting" }));
  board.mockResolvedValue([
    card({ status: "reporting", updatedAt: "2026-12-10T08:05:00Z" }),
    garden(),
  ]);
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await user.click(
    within(item("Garden")).getByRole("button", { name: "指派" }),
  );
  jobs.mockResolvedValue(
    ended({ status: "succeeded", finishedAt: "2026-12-10T08:05:00.250Z" }),
  );
  await pass(2000);
  const kitchen = within(item("Kitchen"));
  expect(kitchen.getByText(/已提交报告草稿，待评审。$/)).toBeVisible();
  expect(kitchen.queryByRole("button", { name: HAND_OVER })).toBeNull();
});

it("keeps the attached chats open while the stage changes", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await user.click(screen.getByRole("button", { name: "已附对话" }));
  board.mockResolvedValue([card({ status: "pricing", version: 3 })]);
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await pass(2000);
  expect(screen.getByRole("dialog", { name: /已附对话/ })).toBeVisible();
  await user.keyboard("{Escape}");
  await vi.waitFor(() =>
    expect(item("Kitchen").closest("section")).toHaveAccessibleName(/待补价/),
  );
});

it("says so when the filters hide the running task", async () => {
  jobs.mockResolvedValue(running());
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await chooseSelectOption("类目", "Garden");
  expect(
    screen.getByText(/内置 Agent 正在处理「类目节点：Kitchen」/),
  ).toHaveTextContent("不在当前筛选结果里");
  // 进度不在页面上，读取失败就写在看板上方。
  jobs.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  await pass(2000);
  expect(screen.getByRole("alert")).toHaveTextContent(
    /^读取内置 Agent 运行状态失败：暂时不能读取。正在重试。$/,
  );
  await user.click(screen.getByRole("button", { name: "显示全部任务" }));
  expect(
    screen.getByRole("group", { name: "内置 Agent 运行中" }),
  ).toBeVisible();
  expect(screen.queryByText(/不在当前筛选结果里/)).toBeNull();
});

it("ignores a board answer that arrives after a newer one", async () => {
  let late: (value: BoardCard[]) => void = () => undefined;
  board.mockResolvedValueOnce([card({ status: "screening", version: 2 })]);
  jobs.mockResolvedValue(running());
  mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  board.mockReturnValueOnce(new Promise((resolve) => (late = resolve)));
  jobs.mockResolvedValue(running({ stage: "pricing" }));
  await pass(2000);
  board.mockResolvedValue([card({ status: "reviewing", version: 6 })]);
  jobs.mockResolvedValue(ended({ status: "succeeded" }));
  await pass(2000);
  await act(async () => late([card({ status: "pricing", version: 3 })]));
  expect(item("Kitchen").closest("section")).toHaveAccessibleName(/待评审/);
});

it("still lets people pause the task that is running", async () => {
  jobs.mockResolvedValue(running());
  board.mockResolvedValue([card({ status: "screening", version: 2 })]);
  vi.mocked(actOnTask).mockResolvedValue(undefined);
  const { user } = mount();
  await region();
  await screen.findByRole("group", { name: "内置 Agent 运行中" });
  await user.click(screen.getByRole("button", { name: "暂停" }));
  expect(actOnTask).toHaveBeenCalledWith(
    expect.objectContaining({ id: "t1", version: 2 }),
    { action: "pause" },
  );
});
