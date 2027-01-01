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
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getAiStatus, listAiModels, type AiStatus } from "@/lib/ai";
import { listBoard, type BoardCard } from "@/lib/amazon-ops";
import { getBusinessSnapshot } from "@/lib/business";
import {
  chatReplyRunning,
  createChatSession,
  listChatMessages,
  listChatSessions,
  listTaskConversations,
  sendChatMessage,
  setChatContext,
  stopChatReply,
  type ChatEvent,
  type ChatSession,
  type SendResult,
} from "@/lib/chat";
import { getReportOverview, type ReportOverview } from "@/lib/amazon-reports";
import { getCommerceSnapshot } from "@/lib/commerce";
import { getFirstBatch, listFirstBatches } from "@/lib/first-batch";
import {
  getProduct,
  listProducts,
  saveOwner,
  saveStyle,
} from "@/lib/product-archive";
import { listFlows } from "@/lib/workflow";
import { getWorkspaceStatus, importDatabase } from "@/lib/workspace";
import { chooseSelectOption } from "@/test/select";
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
vi.mock("@/lib/amazon-reports", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-reports")>()),
  getReportOverview: vi.fn(),
}));
vi.mock("@/lib/first-batch", async (original) => ({
  ...(await original<typeof import("@/lib/first-batch")>()),
  getFirstBatch: vi.fn(),
  listFirstBatches: vi.fn(),
}));
vi.mock("@/lib/product-archive", async (original) => ({
  ...(await original<typeof import("@/lib/product-archive")>()),
  getProduct: vi.fn(),
  listProducts: vi.fn(),
  saveOwner: vi.fn(),
  saveStyle: vi.fn(),
}));
vi.mock("@/lib/workflow", async (original) => ({
  ...(await original<typeof import("@/lib/workflow")>()),
  listFlows: vi.fn(),
}));
vi.mock("@/lib/chat", async (original) => ({
  ...(await original<typeof import("@/lib/chat")>()),
  chatReplyRunning: vi.fn(),
  createChatSession: vi.fn(),
  listChatMessages: vi.fn(),
  listChatSessions: vi.fn(),
  listTaskConversations: vi.fn(),
  sendChatMessage: vi.fn(),
  setChatContext: vi.fn(),
  stopChatReply: vi.fn(),
}));

const session: ChatSession = {
  id: 1,
  title: "邮件改写",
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
};

let push: (event: ChatEvent) => void;
let finish: (result: SendResult) => void;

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
    credentials: [{ provider: "deepseek", stored: true }],
  } as AiStatus);
  vi.mocked(listAiModels).mockResolvedValue([
    { id: "deepseek-chat", label: "deepseek-chat" },
  ]);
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
    } as BoardCard,
  ]);
  vi.mocked(chatReplyRunning).mockResolvedValue(false);
  vi.mocked(listChatSessions).mockResolvedValue([session]);
  vi.mocked(listChatMessages).mockResolvedValue([]);
  vi.mocked(stopChatReply).mockResolvedValue(true);
  vi.mocked(sendChatMessage).mockImplementation(
    (_id, _content, _m, onEvent) => {
      push = onEvent;
      return new Promise((resolve) => {
        finish = resolve;
      });
    },
  );
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
});

const nav = (name: string) =>
  within(screen.getByRole("navigation", { name: "主要导航" })).getByRole(
    "button",
    { name },
  );
const toggle = () =>
  within(screen.getByRole("banner")).getByRole("button", { name: "对话" });
const input = () => screen.findByRole("textbox", { name: "消息" });

/** jsdom has no layout: puts the page and the panel in a window of this width. */
function layOut(width: number, covered: () => HTMLElement[]) {
  const docked = width >= 1280;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      if (this.id === "chat-panel")
        return new DOMRect(width - 384, 0, 384, 600);
      if (this.id === "main-content")
        return new DOMRect(224, 64, width - 224 - (docked ? 384 : 0), 900);
      return covered().includes(this as HTMLElement)
        ? new DOMRect(width - 300, 100, 80, 28)
        : new DOMRect(256, 100, 80, 28);
    },
  );
}

async function openBoard() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(nav("任务看板"));
  await screen.findByRole("region", { name: "任务看板" });
  return user;
}

it("carries a streaming reply from the page to the panel and back", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(nav("AI 对话"));
  const box = await input();
  expect(screen.queryByRole("region", { name: "对话" })).toBeNull();
  await user.type(box, "你好{Enter}");
  act(() => push({ kind: "text", text: "第一段" }));

  await user.click(nav("任务看板"));
  expect(box).not.toBeVisible();
  act(() => push({ kind: "text", text: "，第二段" }));
  await user.click(toggle());
  const panel = screen.getByRole("region", { name: "对话" });
  expect(within(panel).getByText("第一段，第二段")).toBeVisible();
  // The same element, not a second copy or a remount.
  expect(await input()).toBe(box);

  await user.click(nav("AI 对话"));
  expect(await input()).toBe(box);
  expect(screen.getByText("第一段，第二段")).toBeVisible();
  expect(sendChatMessage).toHaveBeenCalledOnce();
  expect(stopChatReply).not.toHaveBeenCalled();
});

it("keeps the reply and an unsent draft while a personal page hides the panel", async () => {
  const user = await openBoard();
  await user.click(toggle());
  const box = await input();
  await user.type(box, "你好{Enter}");
  act(() => push({ kind: "text", text: "第一段" }));
  await user.type(box, "下一条");

  await user.click(nav("客户管理"));
  expect(box).not.toBeVisible();
  await user.click(nav("任务看板"));
  expect(screen.getByRole("region", { name: "对话" })).toBeVisible();

  await user.click(nav("AI 对话"));
  expect(await input()).toBe(box);
  expect(box).toHaveValue("下一条");
  expect(screen.getByText("第一段")).toBeVisible();
  expect(stopChatReply).not.toHaveBeenCalled();
});

it("keeps a flow task's draft and the unsent message whichever way the panel closes", async () => {
  vi.mocked(listFlows).mockResolvedValue({
    entries: [
      {
        scope: { kind: "store", id: "sample-store-a" },
        object: { kind: "product", id: "SAMPLE-STYLE-1", version: "1" },
        ruleVersion: 1,
        synthetic: true,
        events: [],
        tasks: [
          {
            id: "f1",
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
          },
        ],
        joins: [],
      },
    ],
    total: 1,
    pendingEvents: 0,
    page: 1,
    pageSize: 30,
  });
  const user = await openBoard();
  const section = (name: string) =>
    within(screen.getByRole("navigation", { name: "任务类型" })).getByRole(
      "button",
      { name },
    );
  await user.click(section("流程任务"));
  await user.click(await screen.findByRole("button", { name: "报告失败" }));
  // Only selection tasks go with a chat.
  expect(screen.queryByRole("button", { name: "在对话里问" })).toBeNull();
  expect(screen.queryByRole("button", { name: "已附对话" })).toBeNull();
  const note = screen.getByRole("textbox", { name: /失败说明/ });
  await user.type(note, "缺少白底主图");

  await user.click(toggle());
  const box = await input();
  const panel = screen.getByRole("region", { name: "对话" });
  await user.type(box, "下一条");
  await user.keyboard("{Escape}");
  expect(panel).not.toBeVisible();
  // Covering the form, it gives way as soon as the draft is continued.
  layOut(900, () => [note]);
  await user.click(toggle());
  act(() => note.focus());
  await waitFor(() => expect(panel).not.toBeVisible());
  await user.keyboard("，已联系供应商");

  // Closing the panel never asks; leaving the view or the page does.
  await user.click(toggle());
  for (const leave of [section("选品任务"), nav("AI 对话")]) {
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(leave);
    expect(
      screen.getByRole("dialog", { name: "有未保存的内容" }),
    ).toBeVisible();
    await user.click(screen.getByRole("button", { name: "继续编辑" }));
    expect(note).toHaveValue("缺少白底主图，已联系供应商");
    expect(panel).toBeVisible();
  }
  await user.click(nav("AI 对话"));
  await user.click(screen.getByRole("button", { name: "放弃并离开" }));
  expect(note).not.toBeInTheDocument();
  expect(await input()).toBe(box);
  expect(box).toHaveValue("下一条");
});

it("lets a message be typed on while a save in the product archive returns", async () => {
  const owners = {
    stores: [{ id: "s1", version: 1, name: "示例店铺 A" }],
    factories: [],
  };
  vi.mocked(listProducts).mockResolvedValue({
    items: [],
    page: 1,
    pageSize: 30,
    total: 0,
    today: "2026-12-31",
    ...owners,
  });
  vi.mocked(getProduct).mockResolvedValue({
    style: {
      id: "p1",
      version: 1,
      code: "SAMPLE-01",
      name: "垫",
      notes: "",
      updatedBy: "human:local",
      updatedAt: "2026-12-31T00:00:00.000Z",
    },
    variants: [],
    earlier: {},
    ...owners,
  });
  // Focus moves a frame after the save returns.
  const settled = () =>
    act(() => new Promise((resolve) => setTimeout(resolve, 50)));
  const user = userEvent.setup();
  render(<App />);
  await user.click(nav("商品档案"));
  await user.click(await screen.findByRole("button", { name: "店铺与厂家" }));
  await user.click(toggle());
  const box = await input();

  let reject!: (error: unknown) => void;
  vi.mocked(saveOwner).mockReturnValue(
    new Promise((_, fail) => {
      reject = fail;
    }),
  );
  await user.type(
    screen.getByRole("textbox", { name: "店铺名称" }),
    "示例店铺 A{Enter}",
  );
  await user.type(box, "这个产品的");
  await act(async () =>
    reject({ code: "x", message: "店铺名称已存在。", field: "name" }),
  );
  expect(screen.getByText("店铺名称已存在。")).toBeVisible();
  await settled();
  await user.keyboard("成本");
  expect(box).toHaveValue("这个产品的成本");
  expect(saveOwner).toHaveBeenCalledOnce();

  await user.clear(screen.getByRole("textbox", { name: "店铺名称" }));
  await user.click(screen.getByRole("button", { name: "商品" }));
  await user.click(await screen.findByRole("button", { name: "新建款式" }));
  let resolve!: (saved: { id: string; version: number }) => void;
  vi.mocked(saveStyle).mockReturnValue(
    new Promise((done) => {
      resolve = done;
    }),
  );
  await user.type(
    screen.getByRole("textbox", { name: "款式编号" }),
    "SAMPLE-01",
  );
  await user.type(
    screen.getByRole("textbox", { name: "款式名称" }),
    "垫{Enter}",
  );
  await user.type(box, "是");
  await act(async () => resolve({ id: "p1", version: 1 }));
  expect(await screen.findByText("已新建款式。")).toBeVisible();
  await settled();
  await user.keyboard("多少");
  expect(box).toHaveValue("这个产品的成本是多少");
});

it("leaves what is being typed on the page alone when the chat is slow", async () => {
  vi.mocked(listProducts).mockResolvedValue({
    items: [],
    page: 1,
    pageSize: 30,
    total: 0,
    today: "2026-12-31",
    stores: [],
    factories: [],
  });
  const user = userEvent.setup();
  render(<App />);
  await user.click(nav("商品档案"));
  await user.click(await screen.findByRole("button", { name: "店铺与厂家" }));
  await user.click(toggle());
  await input();
  const store = screen.getByRole("textbox", { name: "店铺名称" });

  let created!: (next: ChatSession) => void;
  vi.mocked(createChatSession).mockReturnValue(
    new Promise((done) => {
      created = done;
    }),
  );
  await user.click(screen.getByRole("button", { name: "新建对话" }));
  await user.type(store, "示例");
  await act(async () => created({ ...session, id: 2, title: "新对话" }));
  await user.keyboard("店铺");
  expect(store).toHaveValue("示例店铺");
  expect(await input()).toHaveValue("");

  // With nothing being filled in elsewhere, the focus still goes to the new chat.
  await user.click(screen.getByRole("button", { name: "新建对话" }));
  await act(async () => created({ ...session, id: 3, title: "新对话" }));
  expect(await input()).toHaveFocus();
});

it("stops the reply with the first Escape and closes the panel with the next", async () => {
  const user = await openBoard();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  await user.click(toggle());
  const box = await input();
  expect(toggle()).toHaveAttribute("aria-expanded", "true");
  await user.type(box, "你好{Enter}");
  await user.keyboard("{Escape}");
  expect(stopChatReply).toHaveBeenCalledOnce();
  expect(screen.getByRole("region", { name: "对话" })).toBeVisible();

  await act(async () => finish({ message: null, error: null }));
  // This Escape only cancels an input method candidate.
  fireEvent.keyDown(box, { key: "Escape", keyCode: 229 });
  expect(box).toBeVisible();
  await user.keyboard("{Escape}");
  expect(box).not.toBeVisible();
  expect(stopChatReply).toHaveBeenCalledOnce();
  expect(toggle()).toHaveFocus();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");

  // Once loaded, opening puts the focus straight into the input.
  await user.click(toggle());
  expect(box).toHaveFocus();
  await user.click(screen.getByRole("button", { name: "关闭对话" }));
  expect(box).not.toBeVisible();
  expect(toggle()).toHaveFocus();
});

it("gives way to a control it covers once that has the focus, without stopping the reply", async () => {
  const user = await openBoard();
  const refresh = screen.getByRole("button", { name: "刷新" });
  const ask = screen.getByRole("button", { name: "在对话里问" });
  layOut(900, () => [ask]);
  await user.click(toggle());
  await user.type(await input(), "你好{Enter}");
  const panel = screen.getByRole("region", { name: "对话" });

  // A control beside the panel can be used while it stays open.
  act(() => refresh.focus());
  await new Promise(requestAnimationFrame);
  expect(panel).toBeVisible();

  act(() => ask.focus());
  await waitFor(() => expect(panel).not.toBeVisible());
  expect(ask).toHaveFocus();
  expect(stopChatReply).not.toHaveBeenCalled();
});

it("closes with Escape from the page it covers, and leaves the focus there", async () => {
  const user = await openBoard();
  const refresh = screen.getByRole("button", { name: "刷新" });
  vi.mocked(listTaskConversations).mockResolvedValue({
    entries: [],
    page: 1,
    pageSize: 10,
    total: 0,
  });
  // A dialog of the page opens above the panel, wherever its controls are.
  layOut(900, () => [
    ...document.querySelectorAll<HTMLElement>("[role=dialog], [role=dialog] *"),
  ]);
  await user.click(toggle());
  await user.type(await input(), "你好{Enter}");
  const panel = screen.getByRole("region", { name: "对话" });
  await user.click(screen.getByRole("button", { name: "已附对话" }));
  const dialog = await screen.findByRole("dialog");
  expect(dialog).toContainElement(document.activeElement as HTMLElement);
  await new Promise(requestAnimationFrame);
  // It also uses the first Escape.
  await user.keyboard("{Escape}");
  expect(dialog).not.toBeInTheDocument();
  expect(panel).toBeVisible();

  act(() => refresh.focus());
  await user.keyboard("{Escape}");
  expect(panel).not.toBeVisible();
  expect(refresh).toHaveFocus();

  // Without a focus of its own the page has nowhere to keep it.
  await user.click(toggle());
  act(() => (document.activeElement as HTMLElement).blur());
  await user.keyboard("{Escape}");
  expect(panel).not.toBeVisible();
  expect(toggle()).toHaveFocus();
  expect(stopChatReply).not.toHaveBeenCalled();
});

it("stays open beside the page, whatever has the focus there", async () => {
  const user = await openBoard();
  const ask = screen.getByRole("button", { name: "在对话里问" });
  layOut(1280, () => []);
  await user.click(toggle());
  await input();
  const panel = screen.getByRole("region", { name: "对话" });
  act(() => ask.focus());
  await new Promise(requestAnimationFrame);
  await user.keyboard("{Escape}");
  expect(panel).toBeVisible();
  expect(ask).toHaveFocus();
});

it.each(["流程任务", "运营总览"])(
  "stops offering the previous selection after navigating to %s",
  async (next) => {
    vi.mocked(listFlows).mockResolvedValue({
      entries: [],
      total: 0,
      pendingEvents: 0,
      page: 1,
      pageSize: 30,
    });
    const user = await openBoard();
    await user.click(screen.getByRole("button", { name: "在对话里问" }));
    await screen.findByRole("button", { name: /附带当前任务/ });
    const box = await input();
    await user.type(box, "保留输入");
    await user.click(
      next === "流程任务"
        ? within(
            screen.getByRole("navigation", { name: "任务类型" }),
          ).getByRole("button", { name: next })
        : nav(next),
    );
    expect(screen.queryByRole("button", { name: /附带当前任务/ })).toBeNull();
    expect(box).toHaveValue("保留输入");
    expect(setChatContext).not.toHaveBeenCalled();
  },
);

it("offers the task asked about without attaching it, and returns to its card", async () => {
  const user = await openBoard();
  const ask = screen.getByRole("button", { name: "在对话里问" });
  await user.click(ask);
  const offer = await screen.findByRole("button", {
    name: "附带当前任务「类目节点：Kitchen」",
  });
  expect(screen.getByRole("region", { name: "对话" })).toContainElement(
    document.activeElement as HTMLElement,
  );
  expect(setChatContext).not.toHaveBeenCalled();
  expect(offer).toBeVisible();
  await user.keyboard("{Escape}");
  expect(offer).not.toBeVisible();
  expect(ask).toHaveFocus();

  // Its card is gone after a page change, so the header button takes the focus.
  await user.click(ask);
  await user.click(nav("运营总览"));
  await user.click(screen.getByRole("button", { name: "关闭对话" }));
  expect(toggle()).toHaveFocus();
});

it("offers what the page shows, not the task asked about on another page", async () => {
  const [asked] = await vi.mocked(listBoard)();
  const shown = {
    ...asked,
    id: "t2",
    title: "关键词：沥水垫",
    status: "reviewing",
    candidates: 1,
  } as BoardCard;
  const other = { ...shown, id: "t3", title: "关键词：刮刀" };
  const tray = {
    candidateId: "c2",
    asin: "B0TEST0002",
    title: "硅胶沥水垫",
  };
  const scraper = {
    candidateId: "c3",
    asin: "B0TEST0003",
    title: "硅胶刮刀",
  };
  const overview = (task: BoardCard, candidate: typeof tray) =>
    ({
      task: { ...task, stage: "reviewing" },
      access: "owner",
      candidates: [
        {
          ...candidate,
          marketplace: "US",
          excluded: false,
          exclusionReasons: [],
          ruledOut: false,
          versions: [],
          decision: null,
          finalized: false,
        },
      ],
    }) as ReportOverview;
  vi.mocked(listBoard).mockResolvedValue([asked, shown, other]);
  vi.mocked(getReportOverview).mockResolvedValue(overview(shown, tray));
  const entry = {
    taskId: shown.id,
    taskTitle: shown.title,
    stage: "reviewing",
    latest: null,
  } as const;
  vi.mocked(listFirstBatches).mockResolvedValue({
    entries: [
      { ...entry, ...tray },
      { ...entry, ...scraper, title: null },
    ],
    total: 2,
    page: 1,
    pageSize: 30,
  });
  vi.mocked(getFirstBatch).mockReturnValue(new Promise(() => {}));
  const user = await openBoard();
  await user.click(screen.getAllByRole("button", { name: "在对话里问" })[0]);
  const chat = within(screen.getByRole("region", { name: "对话" }));
  const offers = () =>
    chat
      .queryAllByRole("button", { name: /^附带当前/ })
      .map((button) => button.textContent);
  await waitFor(() =>
    expect(offers()).toEqual(["附带当前任务「类目节点：Kitchen」"]),
  );
  const inView = [
    "附带当前候选 B0TEST0002「硅胶沥水垫」",
    "附带当前任务「关键词：沥水垫」",
  ];

  await user.click(nav("选品报告"));
  await waitFor(() => expect(offers()).toEqual(inView));
  // 换了任务，它的报告还没有读完时，不能沿用上一个任务的候选。
  let read!: (overview: ReportOverview) => void;
  vi.mocked(getReportOverview).mockReturnValueOnce(
    new Promise((resolve) => {
      read = resolve;
    }),
  );
  await chooseSelectOption("选品任务", "关键词：刮刀（待评审）");
  expect(offers()).toEqual(["附带当前任务「关键词：刮刀」"]);
  await act(async () => read(overview(other, scraper)));
  expect(offers()).toEqual([
    "附带当前候选 B0TEST0003「硅胶刮刀」",
    "附带当前任务「关键词：刮刀」",
  ]);
  // 费率库不针对某个任务，清单也还没有选定候选。
  await user.click(nav("物流费率库"));
  expect(offers()).toEqual([]);
  await user.click(nav("补货计划"));
  const untitled = await screen.findByRole("button", { name: /B0TEST0003/ });
  expect(offers()).toEqual([]);
  // 没有标题的候选只写 ASIN，回到清单就不再提供。
  await user.click(untitled);
  await waitFor(() => expect(offers()[0]).toBe("附带当前候选 B0TEST0003"));
  await user.click(screen.getByRole("button", { name: "返回列表" }));
  await waitFor(() => expect(offers()).toEqual([]));
  await user.click(await screen.findByRole("button", { name: /硅胶沥水垫/ }));
  await waitFor(() => expect(offers()).toEqual(inView));
  // 独立对话页没有当前任务。离开补货计划后不再建议附带刚才看的产品，输入仍在。
  const box = await input();
  await user.type(box, "核实成本");
  await user.click(nav("AI 对话"));
  expect(await input()).toHaveValue("核实成本");
  expect(screen.queryAllByRole("button", { name: /^附带当前/ })).toHaveLength(
    0,
  );
  expect(setChatContext).not.toHaveBeenCalled();
});

it("docks beside wide pages, covers narrow ones and stays off personal pages", async () => {
  const user = await openBoard();
  const content = screen.getByRole("banner").parentElement!;
  expect(content).not.toHaveClass("xl:pr-96");
  await user.click(toggle());
  const panel = screen.getByRole("region", { name: "对话" });
  // Fixed to the window edge; only from `xl` does the page make room for it.
  expect(panel).toHaveClass("fixed", "inset-y-0", "right-0", "w-96");
  expect(content).toHaveClass("xl:pr-96");
  // Tab reaches the page before the panel beside it.
  expect(
    screen
      .getByRole("region", { name: "任务看板" })
      .compareDocumentPosition(panel) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  await user.click(nav("客户管理"));
  expect(panel).not.toBeVisible();
  expect(content).not.toHaveClass("xl:pr-96");
  expect(
    within(screen.getByRole("banner")).queryByRole("button", { name: "对话" }),
  ).toBeNull();
});

it("stays in place while a dialog takes the page's scrollbar away", async () => {
  // jsdom has no layout, so the page gets a scrollbar 15px wide.
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(
    window.innerWidth - 15,
  );
  vi.mocked(listTaskConversations).mockResolvedValue({
    entries: [],
    page: 1,
    pageSize: 10,
    total: 0,
  });
  const user = await openBoard();
  await user.click(toggle());
  await input();
  const panel = screen.getByRole("region", { name: "对话" });
  const right = getComputedStyle(panel).right;
  await user.click(screen.getByRole("button", { name: "已附对话" }));
  const dialog = await screen.findByRole("dialog");
  expect(getComputedStyle(panel).right).toBe("15px");
  await user.keyboard("{Escape}");
  expect(dialog).not.toBeInTheDocument();
  expect(getComputedStyle(panel).right).toBe(right);
});

it("forgets the offered task once another database is loaded", async () => {
  const user = await openBoard();
  await user.click(screen.getByRole("button", { name: "在对话里问" }));
  await screen.findByRole("button", { name: /附带当前任务/ });
  vi.mocked(importDatabase).mockResolvedValue(
    "恢复前-20261130-101010.tqbackup",
  );
  await user.click(nav("设置"));
  await user.click(screen.getByRole("button", { name: "选择文件…" }));
  await waitFor(() => expect(getWorkspaceStatus).toHaveBeenCalledTimes(2));
  await user.click(nav("AI 对话"));
  await input();
  expect(
    screen.queryByRole("button", { name: /附带当前任务/ }),
  ).not.toBeInTheDocument();
});
