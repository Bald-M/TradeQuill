import { beforeEach, expect, it, vi } from "vitest";
import {
  attachChat,
  detachTaskConversation,
  listTaskConversations,
  regenerateChatReply,
  sendChatMessage,
  setChatContext,
  type ChatEvent,
} from "./chat";

const { invoke, channels } = vi.hoisted(() => ({
  invoke: vi.fn(),
  channels: [] as { onmessage?: (event: unknown) => void }[],
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke,
  Channel: class {
    onmessage?: (event: unknown) => void;
    constructor() {
      channels.push(this);
    }
  },
}));

beforeEach(() => {
  invoke.mockReset().mockResolvedValue(null);
  channels.length = 0;
});

const choice = {
  provider: "deepseek",
  model: "deepseek-chat",
  taskId: "task-a",
  candidateId: "candidate-a",
} as const;

it("streams text and tool events through one channel", async () => {
  const events: ChatEvent[] = [];
  await sendChatMessage(1, "到岸成本多少？", choice, (e) => events.push(e));
  expect(invoke).toHaveBeenLastCalledWith("send_chat_message", {
    input: { sessionId: 1, content: "到岸成本多少？", choice },
    onEvent: channels[0],
  });
  const sent: ChatEvent[] = [
    { kind: "tool", name: "cost_estimate", state: "running" },
    { kind: "tool", name: "cost_estimate", state: "failed", code: "x" },
    { kind: "text", text: "缺少报价" },
  ];
  sent.forEach((event) => channels[0].onmessage?.(event));
  expect(events).toEqual(sent);

  await regenerateChatReply(1, choice, () => undefined);
  expect(invoke).toHaveBeenLastCalledWith("regenerate_chat_reply", {
    input: { sessionId: 1, choice },
    onEvent: channels[1],
  });
});

it("sets and clears the attached task or candidate", async () => {
  await setChatContext(1, "t1", "c1");
  expect(invoke).toHaveBeenLastCalledWith("set_chat_context", {
    sessionId: 1,
    taskId: "t1",
    candidateId: "c1",
  });
  await setChatContext(1, null, null);
  expect(invoke).toHaveBeenLastCalledWith("set_chat_context", {
    sessionId: 1,
    taskId: null,
    candidateId: null,
  });
});

it("attaches chosen messages with an explicit confirmation, lists and withdraws them", async () => {
  await attachChat(1, "t1", [3, 4], "已确认的标题");
  expect(invoke).toHaveBeenLastCalledWith("attach_chat", {
    sessionId: 1,
    taskId: "t1",
    messageIds: [3, 4],
    sessionTitle: "已确认的标题",
    confirmed: true,
  });
  await listTaskConversations("t1", 2);
  expect(invoke).toHaveBeenLastCalledWith("list_task_conversations", {
    taskId: "t1",
    page: 2,
  });
  await detachTaskConversation("v1", 2);
  expect(invoke).toHaveBeenLastCalledWith("detach_task_conversation", {
    id: "v1",
    version: 2,
  });
});
