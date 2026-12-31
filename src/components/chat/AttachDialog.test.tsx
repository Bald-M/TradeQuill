// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import "@/test/select";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { listBoard, type BoardCard } from "@/lib/amazon-ops";
import {
  attachChat,
  type ChatMessage,
  type ChatSession,
  type TaskConversation,
} from "@/lib/chat";
import { chooseSelectOption } from "@/test/select";
import { AttachDialog } from "./AttachDialog";

vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
}));
vi.mock("@/lib/chat", async (original) => ({
  ...(await original<typeof import("@/lib/chat")>()),
  attachChat: vi.fn(),
}));

const session = {
  id: 1,
  title: "到岸成本",
  provider: "deepseek",
  model: "deepseek-chat",
} as ChatSession;
const message = (
  id: number,
  role: ChatMessage["role"],
  content: string,
  extra: Partial<ChatMessage> = {},
) =>
  ({
    id,
    sessionId: 1,
    role,
    content,
    status: "complete",
    provider: role === "assistant" ? "deepseek" : null,
    model: role === "assistant" ? "deepseek-chat" : null,
    citations: [],
    tools: [],
    createdAt: "2026-12-30T08:00:00.000Z",
    ...extra,
  }) as ChatMessage;
const messages = [
  message(1, "user", "先看规则"),
  message(2, "assistant", "好的。"),
  message(3, "user", "到岸多少？"),
  message(4, "assistant", "约 13.5 USD", {
    status: "interrupted",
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
  }),
];
const tasks = [
  { id: "t1", title: "类目节点：Kitchen" },
  { id: "t2", title: "关键词：baking mat" },
] as BoardCard[];

const onClose = vi.fn();
const onAttached = vi.fn();
function open(taskId: string | null = "t1") {
  render(
    <AttachDialog
      session={session}
      messages={messages}
      replyId={4}
      taskId={taskId}
      onClose={onClose}
      onAttached={onAttached}
      returnFocus={{ current: null }}
    />,
  );
  return userEvent.setup();
}

beforeEach(() => {
  vi.mocked(listBoard).mockResolvedValue(tasks);
  vi.mocked(attachChat).mockResolvedValue({} as TaskConversation);
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("requires another preview if a selected message has since been replaced", async () => {
  const user = userEvent.setup();
  const dialog = (items: ChatMessage[]) => (
    <AttachDialog
      session={session}
      messages={items}
      replyId={4}
      taskId="t1"
      onClose={onClose}
      onAttached={onAttached}
      returnFocus={{ current: null }}
    />
  );
  const view = render(dialog(messages));
  await screen.findByRole("combobox");
  view.rerender(
    dialog(messages.map((m) => (m.id === 4 ? { ...m, id: 5 } : m))),
  );
  await user.click(screen.getByRole("button", { name: "附到任务" }));
  expect(attachChat).not.toHaveBeenCalled();
  expect(screen.getByRole("alert")).toHaveTextContent("消息已变化");
  await user.click(screen.getByRole("button", { name: "全选" }));
  await user.click(screen.getByRole("button", { name: "附到任务" }));
  expect(attachChat).toHaveBeenCalledWith(1, "t1", [1, 2, 3, 5], session.title);
});

it("previews exactly what will be shared, warns first and defaults to cancel", async () => {
  open();
  const dialog = screen.getByRole("dialog", { name: "附到任务" });
  expect(screen.getByRole("button", { name: "取消" })).toHaveFocus();
  expect(dialog).toHaveAccessibleDescription(
    "将写入团队运营数据，请勿包含客户资料、报价对象或密钥。团队同步尚未接入，目前仅保存在本机。",
  );
  expect(
    await screen.findByRole("combobox", { name: "附到哪个任务" }),
  ).toHaveTextContent("类目节点：Kitchen");
  // The title is written too, so it is part of the preview.
  expect(dialog).toHaveTextContent("标题：到岸成本");

  // Only the reply and its question are ticked at first.
  const boxes = within(dialog).getAllByRole("checkbox");
  expect(boxes.map((box) => (box as HTMLInputElement).checked)).toEqual([
    false,
    false,
    true,
    true,
  ]);
  expect(dialog).toHaveTextContent("已选 2 / 4 条");
  expect(dialog).toHaveTextContent("约 13.5 USD未核实");
  expect(dialog).toHaveTextContent("已中断");
  expect(attachChat).not.toHaveBeenCalled();
});

it("attaches the ticked messages in chat order to the chosen task", async () => {
  const user = open();
  const dialog = screen.getByRole("dialog", { name: "附到任务" });
  await screen.findByRole("combobox", { name: "附到哪个任务" });
  const boxes = within(dialog).getAllByRole("checkbox");
  await user.click(screen.getByRole("button", { name: "全选" }));
  expect(dialog).toHaveTextContent("已选 4 / 4 条");
  await user.click(boxes[0]);
  await chooseSelectOption("附到哪个任务", "关键词：baking mat");
  await user.click(screen.getByRole("button", { name: "附到任务" }));
  expect(attachChat).toHaveBeenCalledWith(1, "t2", [2, 3, 4], "到岸成本");
  expect(onAttached).toHaveBeenCalledWith("关键词：baking mat", [2, 3, 4]);
});

it("distinguishes tasks with the same title before copying private messages", async () => {
  vi.mocked(listBoard).mockResolvedValue([
    { ...tasks[0], assignee: "小李" },
    { ...tasks[0], id: "t2", assignee: "小王" },
  ]);
  const user = open();
  const picker = await screen.findByRole("combobox", { name: "附到哪个任务" });
  expect(picker).toHaveTextContent("小李");
  await user.click(picker);
  await user.click(await screen.findByRole("option", { name: /小王.*t2/ }));
  expect(picker).toHaveTextContent("小王");
  await user.click(screen.getByRole("button", { name: "附到任务" }));
  expect(attachChat).toHaveBeenCalledWith(1, "t2", [3, 4], "到岸成本");
  expect(onAttached).toHaveBeenCalledWith(
    expect.stringMatching(/小王.*t2/),
    [3, 4],
  );
});

it("does nothing until a task and at least one message are chosen", async () => {
  // The task attached to this chat is no longer on the board.
  const user = open("gone");
  const picker = await screen.findByRole("combobox", { name: "附到哪个任务" });
  expect(picker).toHaveTextContent("请选择任务");
  const confirm = screen.getByRole("button", { name: "附到任务" });
  expect(confirm).toHaveAttribute("aria-disabled", "true");
  await user.click(confirm);
  await chooseSelectOption("附到哪个任务", "类目节点：Kitchen");
  for (const box of screen.getAllByRole("checkbox").slice(2))
    await user.click(box);
  expect(confirm).toHaveAttribute("aria-disabled", "true");
  await user.click(confirm);
  expect(attachChat).not.toHaveBeenCalled();
});

it("reports a failed task list with a retry, and an empty board with the next step", async () => {
  vi.mocked(listBoard)
    .mockReset()
    .mockRejectedValueOnce("运营数据操作失败，请重试。")
    .mockResolvedValueOnce([]);
  const user = open();
  expect(screen.getByRole("status")).toHaveTextContent("正在读取任务…");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取任务失败：运营数据操作失败，请重试。",
  );
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(
    await screen.findByText("还没有选品任务，请先在任务看板新建。"),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: "附到任务" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
});

it("cannot be closed or sent twice while writing, and keeps the choice after a failure", async () => {
  let fail!: (error: unknown) => void;
  vi.mocked(attachChat).mockReturnValueOnce(
    new Promise((_, reject) => {
      fail = reject;
    }),
  );
  const user = open();
  await screen.findByRole("combobox", { name: "附到哪个任务" });
  await user.click(screen.getByRole("button", { name: "附到任务" }));
  const busy = screen.getByRole("button", { name: "正在附上…" });
  expect(busy).toHaveFocus();
  await user.click(busy);
  await user.keyboard("{Escape}");
  await user.click(screen.getByRole("button", { name: "取消" }));
  expect(attachChat).toHaveBeenCalledOnce();
  expect(onClose).not.toHaveBeenCalled();

  fail({
    code: "ATTACH_CREDENTIAL",
    message: "内容疑似含有密钥，请去掉后再附。",
  });
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "没有附上：内容疑似含有密钥，请去掉后再附。",
  );
  expect(screen.getAllByRole("checkbox")[3]).toBeChecked();
  expect(onAttached).not.toHaveBeenCalled();
  await user.keyboard("{Escape}");
  expect(onClose).toHaveBeenCalledOnce();
});
