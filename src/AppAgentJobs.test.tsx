// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { listAgentJobs, startAgentTask, type AgentJob } from "@/lib/agent-jobs";
import { getAiStatus, listAiModels } from "@/lib/ai";
import { listBoard, type BoardCard } from "@/lib/amazon-ops";
import { getBusinessSnapshot } from "@/lib/business";
import {
  chatReplyRunning,
  listChatMessages,
  listChatSessions,
} from "@/lib/chat";
import { getCommerceSnapshot } from "@/lib/commerce";
import { getModelUsage, type ModelUsage } from "@/lib/model-usage";
import { getWorkspaceStatus } from "@/lib/workspace";
import App from "./App";

vi.mock("@/hooks/use-daily-reminder", () => ({ useDailyReminder: () => "" }));
vi.mock("@/hooks/use-theme", () => ({
  useTheme: () => ({ dark: false, toggleTheme: vi.fn() }),
}));
vi.mock("@/lib/workspace", () => ({
  getWorkspaceStatus: vi.fn(),
  importDatabase: vi.fn(),
}));
vi.mock("@/lib/business", async (original) => ({
  ...(await original<typeof import("@/lib/business")>()),
  getBusinessSnapshot: vi.fn(),
}));
vi.mock("@/lib/commerce", async (original) => ({
  ...(await original<typeof import("@/lib/commerce")>()),
  getCommerceSnapshot: vi.fn(),
}));
vi.mock("@/lib/ai", async (original) => ({
  ...(await original<typeof import("@/lib/ai")>()),
  getAiStatus: vi.fn(),
  listAiModels: vi.fn(),
}));
vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
}));
vi.mock("@/lib/agent-jobs", async (original) => ({
  ...(await original<typeof import("@/lib/agent-jobs")>()),
  listAgentJobs: vi.fn(),
  startAgentTask: vi.fn(),
}));
vi.mock("@/lib/chat", async (original) => ({
  ...(await original<typeof import("@/lib/chat")>()),
  chatReplyRunning: vi.fn(),
  listChatMessages: vi.fn(),
  listChatSessions: vi.fn(),
}));
vi.mock("@/lib/model-usage", async (original) => ({
  ...(await original<typeof import("@/lib/model-usage")>()),
  getModelUsage: vi.fn(),
}));

// 「去设置」打开真正的设置页，用量卡片会读全部字段。
const usage = (monthlyCap: string | null): ModelUsage => ({
  policy: { monthlyCap, revision: 1 },
  month: "2026-12",
  used: "3.52",
  pending: "0",
  remaining: monthlyCap && "16.48",
  shortfall: null,
  unknownCount: 0,
  unpricedCount: 0,
  byModel: [],
  prices: [
    {
      id: "m1",
      version: 1,
      provider: "deepseek",
      model: "deepseek-chat",
      input: "0.5",
      output: "2",
      effectiveFrom: "2026-12-01",
      effectiveTo: null,
      status: "active",
    },
  ],
});

beforeEach(() => {
  // Skip the first-launch tour; ProductTour.test.tsx covers it.
  localStorage.setItem("tradequill-tour", "done");
  vi.mocked(getWorkspaceStatus).mockResolvedValue({
    databasePath: "/tmp/tradequill.sqlite3",
    attachmentsPath: "/tmp/attachments",
    safetyBackupsPath: "/tmp/safety-backups",
    hasRestorePrevious: false,
    schemaVersion: 2,
    interruptedRestore: false,
  });
  vi.mocked(getBusinessSnapshot).mockResolvedValue({
    customers: [],
    inquiries: [],
    quotes: [],
    samples: [],
    tasks: [],
  });
  vi.mocked(getCommerceSnapshot).mockResolvedValue({
    products: [],
    suppliers: [],
    offers: [],
    quotes: [],
    orders: [],
    seller: "",
  });
  vi.mocked(getAiStatus).mockResolvedValue({
    settings: { enabled: true, provider: "deepseek", model: "deepseek-chat" },
    credentials: [{ provider: "deepseek", stored: true, error: null }],
    settingsError: null,
    testRunning: false,
  });
  vi.mocked(getModelUsage).mockResolvedValue(usage("20"));
  vi.mocked(listAgentJobs).mockResolvedValue({ running: null, latest: [] });
  vi.mocked(listBoard).mockResolvedValue([
    {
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
    },
  ]);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
});

async function openDialog() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "任务看板" }));
  await user.click(
    await screen.findByRole("button", { name: "交给内置 Agent" }),
  );
  return { user, dialog: within(screen.getByRole("dialog")) };
}

it("opens the settings page when the monthly cap is missing", async () => {
  vi.mocked(getModelUsage).mockResolvedValue(usage(null));
  const { user, dialog } = await openDialog();
  await user.click(await dialog.findByRole("button", { name: "去设置" }));
  await vi.waitFor(() =>
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("设置"),
  );
  expect(await screen.findByText("估算已用 $3.52 · 未设上限")).toBeVisible();
  expect(screen.getByText(/内置 Agent 的后台任务.*都计入/)).toBeVisible();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(startAgentTask).not.toHaveBeenCalled();
});

it("opens Agent 与数据源 when the built-in agent is disabled", async () => {
  vi.mocked(startAgentTask).mockRejectedValue({
    code: "AGENT_DISABLED",
    message: "内置 Agent 已停用，不能运行后台任务。",
  });
  const { user, dialog } = await openDialog();
  await dialog.findByText(/本月剩余/);
  await user.click(dialog.getByRole("button", { name: "开始" }));
  await user.click(await dialog.findByRole("button", { name: "去设置" }));
  await vi.waitFor(() =>
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
      "Agent 与数据源",
    ),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("lets a chat message be typed on while a run changes stage and ends", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
  const poll = () => act(() => vi.advanceTimersByTimeAsync(2000));
  vi.mocked(listAiModels).mockResolvedValue([]);
  vi.mocked(chatReplyRunning).mockResolvedValue(false);
  vi.mocked(listChatMessages).mockResolvedValue([]);
  vi.mocked(listChatSessions).mockResolvedValue([
    {
      id: 1,
      title: "成本核算",
      provider: "deepseek",
      model: "deepseek-chat",
      taskId: null,
      taskTitle: null,
      candidateId: null,
      candidateAsin: null,
      candidateTitle: null,
      contextMissing: false,
      createdAt: "2026-12-07T01:00:00Z",
      updatedAt: "2026-12-07T01:00:00Z",
    },
  ]);
  const [card] = await listBoard();
  const run = (change: Partial<AgentJob>): AgentJob => ({
    id: "j1",
    kind: "task",
    taskId: "t1",
    provider: "deepseek",
    model: "deepseek-chat",
    status: "running",
    stage: "screening",
    rounds: 1,
    lastTool: null,
    costUsd: "0.01",
    errorCode: null,
    startedAt: "2026-12-10T08:00:00.000Z",
    finishedAt: null,
    released: false,
    records: [],
    ...change,
  });
  const report = (job: AgentJob) =>
    vi.mocked(listAgentJobs).mockResolvedValue({
      running: job.status === "running" ? job : null,
      latest: [job],
    });
  report(run({}));
  render(<App />);
  await user.click(screen.getByRole("button", { name: "任务看板" }));
  const stop = await screen.findByRole("button", { name: "停止" });
  await user.click(
    within(screen.getByRole("banner")).getByRole("button", { name: "对话" }),
  );
  const box = await screen.findByRole("textbox", { name: "消息" });

  // 焦点在卡片里时换了阶段，看板还没读完，用户已经在对话里输入。
  act(() => stop.focus());
  let show!: (cards: BoardCard[]) => void;
  vi.mocked(listBoard).mockReturnValue(
    new Promise((resolve) => {
      show = resolve;
    }),
  );
  report(run({ stage: "pricing" }));
  await poll();
  await user.type(box, "这个产品的");
  await act(async () => show([{ ...card, status: "pricing" }]));
  expect(stop).not.toBeInTheDocument();
  await user.keyboard("成本");

  vi.mocked(listBoard).mockResolvedValue([{ ...card, status: "pricing" }]);
  report(
    run({
      status: "failed",
      stage: null,
      errorCode: "PRICE_MISSING",
      finishedAt: "2026-12-10T08:01:00.000Z",
    }),
  );
  await poll();
  expect(screen.queryByRole("button", { name: "停止" })).toBeNull();
  await user.keyboard("是多少");
  expect(box).toHaveValue("这个产品的成本是多少");
});
