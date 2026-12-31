// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { listAgentJobs, startAgentTask } from "@/lib/agent-jobs";
import { getAiStatus } from "@/lib/ai";
import { listBoard } from "@/lib/amazon-ops";
import { getBusinessSnapshot } from "@/lib/business";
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
