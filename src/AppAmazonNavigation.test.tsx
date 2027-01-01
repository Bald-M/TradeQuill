// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getWorkspaceStatus } from "@/lib/workspace";
import { amazonPages } from "@/components/amazon/pages";
import * as sample from "@/test/report-fixtures";
import App from "./App";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@/hooks/use-daily-reminder", () => ({ useDailyReminder: () => "" }));
vi.mock("@/hooks/use-theme", () => ({
  useTheme: () => ({ dark: false, toggleTheme: vi.fn() }),
}));
vi.mock("@/lib/workspace", () => ({
  getWorkspaceStatus: vi.fn(),
  importDatabase: vi.fn(),
}));
// jsdom 没有 ResizeObserver，选品报告用它判断表格放不放得下。
vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

beforeEach(() => {
  // Skip the first-launch tour; ProductTour.test.tsx covers it.
  localStorage.setItem("tradequill-tour", "done");
  vi.mocked(getWorkspaceStatus).mockRejectedValue(new Error("需要桌面环境"));
  invoke.mockRejectedValue(new Error("需要桌面环境"));
});
afterEach(cleanup);

it("groups navigation into workspace, Amazon operations and system", () => {
  render(<App />);
  const nav = screen.getByRole("navigation", { name: "主要导航" });
  const labels = (name: string) =>
    within(within(nav).getByRole("group", { name }))
      .getAllByRole("button")
      .map((button) => button.textContent);
  expect(labels("工作空间")).toEqual([
    "工作台",
    "客户管理",
    "业务管理",
    "产品与知识库",
    "AI 对话",
  ]);
  expect(labels("亚马逊运营 · 团队")).toEqual(
    amazonPages.map(({ label }) => label),
  );
  expect(labels("系统")).toEqual(["数据管理", "设置"]);
  expect(screen.getByText("客户与订单留在本机")).toBeInTheDocument();
  expect(screen.getByText("只有亚马逊运营同步到团队")).toBeInTheDocument();
});

it("shows the team space as not connected only on operations pages", async () => {
  const user = userEvent.setup();
  render(<App />);
  const header = screen.getByRole("banner");
  expect(header).toHaveTextContent("个人空间工作台本地模式");

  const entry = screen.getByRole("button", { name: "运营总览" });
  for (let index = 0; index < 7; index += 1) await user.tab(); // 跳转链接与工作空间 5 项
  expect(entry).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(entry).toHaveAttribute("aria-current", "page");
  expect(header).toHaveTextContent("团队空间亚马逊运营运营总览未连接团队");
  expect(header).not.toHaveTextContent("已同步");
  expect(header).not.toHaveTextContent("本地模式");

  await user.click(screen.getByRole("button", { name: "设置" }));
  expect(header).toHaveTextContent("个人空间设置本地模式");
});

it("explains the six-step split and hard thresholds on the overview", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "运营总览" }));
  const table = screen.getByRole("table");
  expect(
    within(table)
      .getAllByRole("columnheader")
      .map((header) => header.textContent),
  ).toEqual([
    "角色",
    "① 建任务",
    "② 撒网初筛",
    "③ 选品简化表",
    "④ 选品报告",
    "⑤ 团队评审",
    "⑥ 定款前排雷",
  ]);
  const cell = (role: RegExp, step: number) =>
    within(within(table).getByRole("row", { name: role })).getAllByRole("cell")[
      step - 1
    ];
  expect(cell(/^人/, 5)).toHaveTextContent("负责人定「留 / 砍 / 待定」");
  expect(cell(/^Agent/, 2)).toHaveTextContent("领任务");
  expect(cell(/^平台/, 5)).not.toHaveTextContent("定款交接");
  expect(cell(/^平台/, 6)).toHaveTextContent("定款交接");
  expect(cell(/^数据源/, 4)).toHaveTextContent("商标人工查 USPTO");
  for (const role of [/^人/, /^Agent/, /^平台/, /^数据源/])
    expect(
      within(table).getByRole("rowheader", { name: role }),
    ).toBeInTheDocument();
  expect(screen.getByText("硬门槛先于评分")).toBeInTheDocument();
  expect(screen.getByRole("note")).toHaveTextContent("尚未实现");
});

it("opens the task board instead of a placeholder", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "任务看板" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "任务看板",
  );
  expect(screen.queryByText("任务看板尚未实现")).toBeNull();
});

it("opens selection tasks first and asks before leaving a draft for flow tasks", async () => {
  const user = userEvent.setup();
  vi.mocked(getWorkspaceStatus).mockResolvedValue({
    databasePath: "/tmp/tradequill.sqlite3",
    attachmentsPath: "/tmp/attachments",
    safetyBackupsPath: "/tmp/safety-backups",
    hasRestorePrevious: false,
    schemaVersion: 22,
    interruptedRestore: false,
  });
  invoke.mockImplementation(async (command: string) => {
    if (command === "list_ops_board") return [];
    if (command === "list_ops_flows")
      return {
        entries: [],
        total: 0,
        pendingEvents: 0,
        page: 1,
        pageSize: 30,
      };
    throw new Error("需要桌面环境");
  });
  render(<App />);
  await user.click(screen.getByRole("button", { name: "任务看板" }));
  const kinds = within(
    await screen.findByRole("navigation", { name: "任务类型" }),
  );
  const selection = kinds.getByRole("button", { name: "选品任务" });
  const workflow = kinds.getByRole("button", { name: "流程任务" });
  expect(selection).toHaveAttribute("aria-current", "page");
  expect(await screen.findByText(/还没有选品任务/)).toBeVisible();
  expect(invoke).not.toHaveBeenCalledWith("list_ops_flows", expect.anything());

  await user.click(screen.getByRole("button", { name: "新建任务" }));
  await user.type(
    screen.getByRole("textbox", { name: "类目节点" }),
    "SAMPLE-NODE",
  );
  await user.click(workflow);
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(await screen.findByText(/还没有流程任务/)).toBeVisible();
  expect(workflow).toHaveAttribute("aria-current", "page");
  expect(screen.queryByText(/还没有选品任务/)).toBeNull();

  await user.click(selection);
  expect(await screen.findByText(/还没有选品任务/)).toBeVisible();
});

it("opens the report of the task chosen on the board", async () => {
  const user = userEvent.setup();
  vi.mocked(getWorkspaceStatus).mockResolvedValue({
    databasePath: "/tmp/tradequill.sqlite3",
    attachmentsPath: "/tmp/attachments",
    safetyBackupsPath: "/tmp/safety-backups",
    hasRestorePrevious: false,
    schemaVersion: 24,
    interruptedRestore: false,
  });
  const card = (id: string, status: string) => ({
    id,
    title: `示例任务 ${id}`,
    input: { source: "category", value: "SAMPLE-NODE" },
    status,
    hold: null,
    exception: null,
    holdNote: null,
    assignee: null,
    agent: null,
    version: 1,
    updatedBy: "human:local",
    updatedAt: "2026-12-10T08:00:00.000Z",
    candidates: 1,
    p2Pending: 0,
  });
  invoke.mockImplementation(async (command: string) => {
    if (command === "list_ops_board")
      return [card("first", "reviewing"), card("second", "vetting")];
    throw new Error("需要桌面环境");
  });
  render(<App />);
  await user.click(screen.getByRole("button", { name: "任务看板" }));
  const open = await screen.findAllByRole("button", { name: "打开报告" });
  expect(open).toHaveLength(2);
  await user.click(open[1]);
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "选品报告",
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("get_ops_report_overview", {
      taskId: "second",
    }),
  );
});

it("keeps the report page unavailable until the desktop workspace connects", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "选品报告" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "选品报告",
  );
  expect(screen.queryByText("选品报告尚未实现")).toBeNull();
  expect(screen.getByText(/需要桌面环境/)).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "候选产品" })).toBeNull();
});

it("keeps the rate library unavailable until the desktop workspace connects", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "物流费率库" }));
  expect(screen.queryByText("物流费率库尚未实现")).not.toBeInTheDocument();
  expect(screen.getByText(/需要桌面环境/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "录入报价" })).toBeNull();
});

it("keeps the product archive unavailable until the desktop workspace connects", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "商品档案" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "商品档案",
  );
  expect(screen.queryByText("商品档案尚未实现")).not.toBeInTheDocument();
  expect(screen.getByText(/需要桌面环境/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "新建款式" })).toBeNull();
});

it("opens the first-batch plan instead of a placeholder and waits for the desktop workspace", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "补货计划" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "补货计划",
  );
  expect(screen.queryByText("补货计划尚未实现")).not.toBeInTheDocument();
  // 页面只有首批方案，动态补货不能写成可用。
  expect(screen.getByText(/首批分批发货方案/)).toHaveTextContent(
    "动态补货尚未实现",
  );
  expect(screen.getByText(/需要桌面环境/)).toBeVisible();
  expect(screen.queryByRole("region", { name: "首批备货方案" })).toBeNull();
});

it("opens the first batch of the report's product and asks about unsaved input first", async () => {
  const user = userEvent.setup();
  vi.mocked(getWorkspaceStatus).mockResolvedValue({
    databasePath: "/tmp/tradequill.sqlite3",
    attachmentsPath: "/tmp/attachments",
    safetyBackupsPath: "/tmp/safety-backups",
    hasRestorePrevious: false,
    schemaVersion: 24,
    interruptedRestore: false,
  });
  const report = sample.kept();
  invoke.mockImplementation(async (command: string) => {
    if (command === "list_ops_board") return [sample.card()];
    if (command === "get_ops_report_overview")
      return sample.overview({ task: report.task });
    if (command === "get_ops_report") return report;
    if (command === "get_ops_first_batch")
      return {
        entry: {
          candidateId: "c1",
          taskId: "t1",
          taskTitle: "类目节点：Kitchen",
          stage: "vetting",
          asin: "B0TEST0001",
          title: "硅胶烘焙垫",
          latest: null,
        },
        canLoadRules: false,
        missing: ["缺少单件重量的证据"],
        latest: null,
      };
    if (command === "list_ops_first_batches")
      return { entries: [], total: 0, page: 1, pageSize: 30 };
    throw new Error("需要桌面环境");
  });
  render(<App />);
  await user.click(screen.getByRole("button", { name: "选品报告" }));
  const panel = within(await screen.findByRole("region", { name: "定款交接" }));
  await user.click(panel.getByRole("button", { name: "定款" }));
  const reason = panel.getByLabelText("定款理由（必填）");
  await user.type(reason, "清单已完成");
  await user.click(panel.getByRole("button", { name: "打开补货计划" }));
  const dialog = screen.getByRole("dialog", { name: "有未保存的内容" });
  await user.click(within(dialog).getByRole("button", { name: "继续编辑" }));
  expect(reason).toHaveValue("清单已完成");
  expect(invoke).not.toHaveBeenCalledWith(
    "get_ops_first_batch",
    expect.anything(),
  );

  await user.click(panel.getByRole("button", { name: "打开补货计划" }));
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "补货计划",
  );
  expect(await screen.findByText("缺少单件重量的证据")).toBeVisible();
  expect(
    screen.getByRole("heading", { level: 2, name: "硅胶烘焙垫" }),
  ).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("get_ops_first_batch", {
    candidateId: "c1",
  });
  expect(screen.getByRole("region", { name: "首批备货方案" })).toHaveFocus();

  // 从导航再进入时仍是列表，不停在上次的候选。
  await user.click(screen.getByRole("button", { name: "运营总览" }));
  await user.click(screen.getByRole("button", { name: "补货计划" }));
  expect(await screen.findByText(/还没有可以测算的候选产品/)).toBeVisible();
});

it.each(
  amazonPages.filter(
    ({ id }) =>
      id !== "ops-overview" &&
      id !== "ops-board" &&
      id !== "ops-shortlist" &&
      id !== "ops-reports" &&
      id !== "ops-agents" &&
      id !== "ops-rates" &&
      id !== "ops-products" &&
      id !== "ops-replenishment",
  ),
)("marks $label as not implemented", async ({ label }) => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: label }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(label);
  expect(screen.getByText(`${label}尚未实现`)).toBeInTheDocument();
});

it("shows agent access on the Agent 与数据源 page, not in settings", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(screen.getByRole("button", { name: "Agent 与数据源" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
    "Agent 与数据源",
  );
  expect(screen.queryByText("Agent 与数据源尚未实现")).not.toBeInTheDocument();
  expect(screen.getByText("接入与数据源设置")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "设置" }));
  expect(screen.queryByText("接入与数据源设置")).not.toBeInTheDocument();
});
