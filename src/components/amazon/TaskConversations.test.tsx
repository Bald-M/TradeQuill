// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  detachTaskConversation,
  listTaskConversations,
  type TaskConversation,
  type TaskConversationPage,
} from "@/lib/chat";
import { TaskConversations } from "./TaskConversations";

vi.mock("@/lib/chat", async (original) => ({
  ...(await original<typeof import("@/lib/chat")>()),
  detachTaskConversation: vi.fn(),
  listTaskConversations: vi.fn(),
}));

const conversation = (
  extra: Partial<TaskConversation> = {},
): TaskConversation => ({
  id: "v1",
  taskId: "t1",
  title: "到岸成本",
  messages: [
    {
      role: "user",
      content: "到岸多少？",
      status: "complete",
      provider: null,
      model: null,
      createdAt: "2026-12-30T08:00:00.000Z",
      citations: [],
    },
    {
      role: "assistant",
      content: "约 13.5 USD",
      status: "truncated",
      provider: "deepseek",
      model: "deepseek-chat",
      createdAt: "2026-12-30T08:00:05.000Z",
      citations: [
        {
          start: 2,
          end: 10,
          text: "13.5 USD",
          state: "unverified",
          source: null,
          tool: null,
          at: null,
        },
      ],
    },
  ],
  version: 3,
  updatedBy: "human:local",
  updatedAt: "2026-12-30T09:00:00.000Z",
  createdAt: "2026-12-30T09:00:00.000Z",
  ...extra,
});

const pageOf = (
  entries: TaskConversation[],
  page = 1,
  total = entries.length,
): TaskConversationPage => ({ entries, page, pageSize: 10, total });

const onClose = vi.fn();
function open() {
  render(
    <TaskConversations
      task={{ id: "t1", title: "类目节点：Kitchen" }}
      onClose={onClose}
      returnFocus={{ current: null }}
    />,
  );
  return userEvent.setup();
}

beforeEach(() => {
  vi.mocked(listTaskConversations).mockResolvedValue(pageOf([conversation()]));
  vi.mocked(detachTaskConversation).mockResolvedValue();
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows loading, a failure with retry, then how to attach the first chat", async () => {
  vi.mocked(listTaskConversations)
    .mockReset()
    .mockRejectedValueOnce({ code: "X", message: "运营数据操作失败，请重试。" })
    .mockResolvedValueOnce(pageOf([]));
  const user = open();
  expect(
    screen.getByRole("dialog", { name: "已附对话：类目节点：Kitchen" }),
  ).toHaveTextContent("团队同步尚未接入，目前仅保存在本机");
  expect(screen.getByRole("status")).toHaveTextContent("正在读取已附对话…");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取已附对话失败：运营数据操作失败，请重试。",
  );
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText(/还没有附上对话/)).toBeVisible();
  expect(listTaskConversations).toHaveBeenLastCalledWith("t1", 1);
});

it("shows who attached what, with cut-off replies and unverified numbers marked", async () => {
  open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  expect(item).toHaveTextContent("本机 · 2026-12-30");
  expect(item).toHaveTextContent("2 条消息");
  // 一段可以有 256 KiB，展开后才渲染。
  expect(within(item).queryByText("到岸多少？")).toBeNull();
  await userEvent.click(within(item).getByText("查看内容"));
  expect(within(item).getByText("到岸多少？")).toBeVisible();
  expect(item).toHaveTextContent("DeepSeek · deepseek-chat");
  expect(item).toHaveTextContent("已达输出上限");
  expect(item).toHaveTextContent("约 13.5 USD未核实");
});

it("withdraws after a confirmation that defaults to keeping it", async () => {
  const user = open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  const withdraw = within(item).getByRole("button", { name: "撤回" });
  await user.click(withdraw);
  const keep = within(item).getByRole("button", { name: "保留" });
  expect(keep).toHaveFocus();
  await user.click(keep);
  expect(within(item).getByRole("button", { name: "撤回" })).toHaveFocus();
  expect(detachTaskConversation).not.toHaveBeenCalled();

  await user.click(within(item).getByRole("button", { name: "撤回" }));
  vi.mocked(listTaskConversations).mockResolvedValue(pageOf([]));
  await user.click(within(item).getByRole("button", { name: "确认撤回" }));
  expect(detachTaskConversation).toHaveBeenCalledWith("v1", 3);
  expect(await screen.findByText(/还没有附上对话/)).toBeVisible();
  // 撤回的那条原本持有焦点，焦点要留在对话框里。
  expect(
    screen.getByRole("heading", { name: "已附对话：类目节点：Kitchen" }),
  ).toHaveFocus();
});

it("keeps the record when a withdrawal conflicts and offers a fresh read", async () => {
  vi.mocked(detachTaskConversation).mockRejectedValueOnce({
    code: "OPS_CONFLICT",
    message: "已在其他窗口变更，请刷新后重试。",
  });
  const user = open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  await user.click(within(item).getByRole("button", { name: "撤回" }));
  await user.click(within(item).getByRole("button", { name: "确认撤回" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "撤回失败：已在其他窗口变更，请刷新后重试。",
  );
  expect(item).toBeInTheDocument();
  vi.mocked(listTaskConversations).mockResolvedValue(
    pageOf([conversation({ title: "到岸成本（改）", version: 4 })]),
  );
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(
    await screen.findByRole("article", { name: "到岸成本（改）" }),
  ).toBeVisible();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("keeps the last list when a refresh fails and blocks withdrawing from it", async () => {
  const user = open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  vi.mocked(listTaskConversations).mockRejectedValueOnce("读取超时。");
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：读取超时。下面是上次读取的内容。",
  );
  expect(item).toBeInTheDocument();
  await user.click(within(item).getByRole("button", { name: "撤回" }));
  expect(
    screen.queryByRole("button", { name: "确认撤回" }),
  ).not.toBeInTheDocument();
});

it("locks the other copies and page controls during a withdrawal", async () => {
  const other = conversation({ id: "v2", title: "另一段" });
  vi.mocked(listTaskConversations)
    .mockResolvedValueOnce(pageOf([conversation(), other], 1, 11))
    .mockRejectedValueOnce("读取超时。");
  let finish!: () => void;
  vi.mocked(detachTaskConversation).mockReturnValueOnce(
    new Promise<void>((resolve) => {
      finish = resolve;
    }),
  );
  const user = open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  const second = screen.getByRole("article", { name: "另一段" });
  await user.click(within(item).getByRole("button", { name: "撤回" }));
  await user.click(within(second).getByRole("button", { name: "撤回" }));
  await user.click(within(item).getByRole("button", { name: "确认撤回" }));
  for (const control of [
    within(second).getByRole("button", { name: "确认撤回" }),
    screen.getByRole("button", { name: "刷新" }),
    screen.getByRole("button", { name: "下一页" }),
  ]) {
    expect(control).toHaveAttribute("aria-disabled", "true");
    await user.click(control);
  }
  expect(detachTaskConversation).toHaveBeenCalledOnce();
  expect(listTaskConversations).toHaveBeenCalledOnce();
  finish();
  expect(await screen.findByRole("alert")).toHaveTextContent("已撤回");
  expect(item).not.toBeInTheDocument();
  expect(second).toBeVisible();
});

it("removes a withdrawn chat even when the list cannot be read again", async () => {
  const other = conversation({ id: "v2", title: "另一段" });
  vi.mocked(listTaskConversations).mockResolvedValueOnce(
    pageOf([conversation(), other]),
  );
  const user = open();
  const item = await screen.findByRole("article", { name: "到岸成本" });
  await user.click(within(item).getByRole("button", { name: "撤回" }));
  vi.mocked(listTaskConversations).mockRejectedValueOnce("读取超时。");
  await user.click(within(item).getByRole("button", { name: "确认撤回" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "已撤回，但列表刷新失败，请刷新。原因：读取超时。",
  );
  expect(item).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "确认撤回" })).toBeNull();
  expect(screen.getByRole("article", { name: "另一段" })).toBeVisible();

  vi.mocked(listTaskConversations).mockResolvedValueOnce(pageOf([other]));
  await user.click(screen.getByRole("button", { name: "刷新" }));
  await vi.waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(detachTaskConversation).toHaveBeenCalledOnce();
});

it("turns pages and steps back after the last chat of the last page is withdrawn", async () => {
  const first = pageOf([conversation()], 1, 11);
  const last = conversation({ id: "v11", title: "最早的一段" });
  vi.mocked(listTaskConversations).mockImplementation(async (_, page) =>
    page === 1 ? first : pageOf([last], page, 11),
  );
  const user = open();
  await screen.findByRole("article", { name: "到岸成本" });
  expect(screen.getByRole("status")).toHaveTextContent("第 1 页，共 2 页");
  const next = screen.getByRole("button", { name: "下一页" });
  const previous = screen.getByRole("button", { name: "上一页" });
  expect(previous).toHaveAttribute("aria-disabled", "true");

  // 读取失败时留在这一页，可以再翻。
  vi.mocked(listTaskConversations).mockRejectedValueOnce("读取超时。");
  await user.click(next);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "第 2 页读取失败：读取超时。下面是上次读取的内容。",
  );
  expect(screen.getByRole("status")).toHaveTextContent("第 1 页，共 2 页");
  await user.click(next);
  const item = await screen.findByRole("article", { name: "最早的一段" });
  expect(screen.queryByRole("article", { name: "到岸成本" })).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(next).toHaveFocus();
  expect(next).toHaveAttribute("aria-disabled", "true");

  await user.click(within(item).getByRole("button", { name: "撤回" }));
  vi.mocked(listTaskConversations).mockImplementation(async (_, page) =>
    pageOf(page === 1 ? [conversation()] : [], page, 10),
  );
  await user.click(within(item).getByRole("button", { name: "确认撤回" }));
  expect(
    await screen.findByRole("article", { name: "到岸成本" }),
  ).toBeVisible();
  expect(listTaskConversations).toHaveBeenLastCalledWith("t1", 1);
  expect(screen.queryByRole("button", { name: "上一页" })).toBeNull();
});
