// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import "@/test/select";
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
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getAiStatus, listAiModels, type AiStatus } from "@/lib/ai";
import { listBoard, type BoardCard } from "@/lib/amazon-ops";
import {
  attachChat,
  chatReplyRunning,
  createChatSession,
  deleteChatSession,
  listChatMessages,
  listChatSessions,
  regenerateChatReply,
  renameChatSession,
  sendChatMessage,
  setChatContext,
  setChatSessionModel,
  stopChatReply,
  type ChatContext,
  type ChatEvent,
  type ChatMessage,
  type ChatSession,
  type SendResult,
} from "@/lib/chat";
import { ChatWorkspace } from "./ChatWorkspace";

vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  writeText: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@/lib/ai", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/ai")>();
  return { ...actual, getAiStatus: vi.fn(), listAiModels: vi.fn() };
});
vi.mock("@/lib/amazon-ops", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
  getCalculationSource: vi.fn(() => new Promise(() => undefined)),
}));
vi.mock("@/lib/chat", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/chat")>()),
  attachChat: vi.fn(),
  chatReplyRunning: vi.fn(),
  createChatSession: vi.fn(),
  deleteChatSession: vi.fn(),
  listChatMessages: vi.fn(),
  listChatSessions: vi.fn(),
  regenerateChatReply: vi.fn(),
  renameChatSession: vi.fn(),
  sendChatMessage: vi.fn(),
  setChatContext: vi.fn(),
  setChatSessionModel: vi.fn(),
  stopChatReply: vi.fn(),
}));

const status = (enabled: boolean, ...stored: string[]): AiStatus => ({
  settings: { enabled, provider: "deepseek", model: "deepseek-chat" },
  credentials: (["deepseek", "openai", "anthropic"] as const).map(
    (provider) => ({
      provider,
      stored: stored.includes(provider),
      error: null,
    }),
  ),
  settingsError: null,
  testRunning: false,
});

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
const task: ChatContext = {
  taskId: "t1",
  taskTitle: "类目节点：Kitchen",
  candidateId: null,
  candidateAsin: null,
  candidateTitle: null,
};
const candidate: ChatContext = {
  ...task,
  candidateId: "c1",
  candidateAsin: "B0TEST0001",
  candidateTitle: "硅胶烘焙垫",
};
const user = (id: number, content: string): ChatMessage => ({
  id,
  sessionId: 1,
  role: "user",
  content,
  status: "complete",
  provider: null,
  model: null,
  reportedModel: null,
  inputTokens: null,
  outputTokens: null,
  citations: [],
  tools: [],
  createdAt: "2026-12-07T01:00:00Z",
});
const answer = (
  id: number,
  content: string,
  extra: Partial<ChatMessage> = {},
): ChatMessage => ({
  ...user(id, content),
  role: "assistant",
  provider: "openai",
  model: "gpt-5",
  inputTokens: 12,
  outputTokens: null,
  ...extra,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const openSettings = vi.fn();
const renderChat = (props: Partial<Parameters<typeof ChatWorkspace>[0]> = {}) =>
  render(
    <ChatWorkspace
      active
      layout="page"
      suggestion={null}
      onOpenSettings={openSettings}
      {...props}
    />,
  );

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(getAiStatus).mockResolvedValue(status(true, "deepseek", "openai"));
  vi.mocked(listAiModels).mockResolvedValue([
    { id: "deepseek-chat", label: "deepseek-chat" },
    { id: "deepseek-reasoner", label: "deepseek-reasoner" },
  ]);
  vi.mocked(listChatSessions).mockResolvedValue([session]);
  vi.mocked(listChatMessages).mockResolvedValue([]);
  vi.mocked(chatReplyRunning).mockResolvedValue(false);
  vi.mocked(stopChatReply).mockResolvedValue(true);
});
afterEach(cleanup);

describe("ChatWorkspace", () => {
  it("shows a settings guide and sends nothing while AI is off", async () => {
    vi.mocked(getAiStatus).mockResolvedValue(status(false, "deepseek"));
    renderChat();
    expect(await screen.findByText("还不能开始对话")).toBeInTheDocument();
    expect(screen.getByText(/AI 服务未启用/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "前往设置" }));
    expect(openSettings).toHaveBeenCalled();
    expect(listChatSessions).not.toHaveBeenCalled();
    expect(listAiModels).not.toHaveBeenCalled();
  });

  it("asks for a key when AI is on but no vendor is configured", async () => {
    vi.mocked(getAiStatus).mockResolvedValue(status(true));
    renderChat();
    expect(
      await screen.findByText(/还没有保存任何模型服务的 API Key/),
    ).toBeInTheDocument();
    expect(listAiModels).not.toHaveBeenCalled();
  });

  it("shows each reply's vendor, model and token usage, unknown when missing", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "hi"),
      answer(2, "hello", { status: "interrupted" }),
    ]);
    renderChat();
    const reply = await screen.findByRole("article", { name: "模型回复" });
    expect(within(reply).getByText(/ChatGPT（OpenAI） · gpt-5/)).toBeVisible();
    expect(within(reply).getByText("输入 12 · 输出 未知 tokens")).toBeVisible();
    expect(within(reply).getByText("已中断")).toBeVisible();
    // Unconfigured vendors cannot be picked.
    await userEvent.click(screen.getByRole("combobox", { name: "模型服务" }));
    expect(
      await screen.findByRole("option", {
        name: "Claude（Anthropic）（未配置）",
      }),
    ).toHaveAttribute("data-disabled");
  });

  it("labels a reply's cost as an estimate, or says why it is unknown", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "hi"),
      answer(2, "before the ledger", { outputTokens: 34 }),
      answer(3, "no usage returned"),
      answer(4, "no price", { costUsd: null }),
      answer(5, "priced", { costUsd: "0.0123" }),
    ]);
    renderChat();
    const replies = await screen.findAllByRole("article", { name: "模型回复" });
    [
      "费用未知（没有记录）",
      "费用未知（没有收到用量）",
      "费用未知（未填单价）",
      "估算 $0.0123",
    ].forEach((text, index) =>
      expect(within(replies[index]).getByText(text)).toBeVisible(),
    );
    expect(
      screen.getByText(/费用按你在设置页填写的单价估算.*以厂商账单为准/),
    ).toBeVisible();
  });

  it("streams a reply, stops with Escape and reloads the stored messages", async () => {
    const pending = deferred<SendResult>();
    let push: (event: ChatEvent) => void = () => undefined;
    vi.mocked(sendChatMessage).mockImplementation((_id, _c, _m, onEvent) => {
      push = onEvent;
      return pending.promise;
    });
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "第一行{Shift>}{Enter}{/Shift}第二行");
    expect(input).toHaveValue("第一行\n第二行");
    await userEvent.type(input, "{Enter}");
    expect(sendChatMessage).toHaveBeenCalledWith(
      1,
      "第一行\n第二行",
      {
        provider: "deepseek",
        model: "deepseek-chat",
        taskId: null,
        candidateId: null,
      },
      expect.any(Function),
    );
    expect(input).toHaveValue("");
    push({ kind: "text", text: "Hel" });
    push({ kind: "text", text: "lo" });
    expect(await screen.findByText("Hello")).toBeVisible();
    await userEvent.keyboard("{Escape}");
    expect(stopChatReply).toHaveBeenCalled();

    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "第一行\n第二行"),
      answer(2, "Hello", { status: "interrupted" }),
    ]);
    pending.resolve({ message: null, error: "已停止生成。" });
    expect(await screen.findByText("已中断")).toBeVisible();
    expect(screen.getByRole("alert")).toHaveTextContent("已停止生成。");
  });

  it("keeps the draft when nothing was stored and retries a failed reply", async () => {
    vi.mocked(sendChatMessage).mockRejectedValueOnce(
      "AI 服务未启用，未发送任何请求。",
    );
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "hello{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("未启用");
    expect(input).toHaveValue("hello");
    // Nothing was stored, so there is nothing to retry.
    expect(
      screen.queryByRole("button", { name: /重试|重新生成/ }),
    ).not.toBeInTheDocument();

    // Stored, but the vendor failed: the message stays and can be retried.
    vi.mocked(sendChatMessage).mockResolvedValueOnce({
      message: null,
      error: "凭据无效或已过期，请更换 API Key（HTTP 401）。",
    });
    vi.mocked(listChatMessages).mockResolvedValue([user(1, "hello")]);
    await userEvent.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("凭据无效");
    expect(input).toHaveValue("");
    vi.mocked(regenerateChatReply).mockResolvedValueOnce({
      message: answer(2, "ok"),
      error: null,
    });
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "hello"),
      answer(2, "ok"),
    ]);
    await userEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(regenerateChatReply).toHaveBeenCalledWith(
      1,
      {
        provider: "deepseek",
        model: "deepseek-chat",
        taskId: null,
        candidateId: null,
      },
      expect.any(Function),
    );
    expect(await screen.findByText("ok")).toBeVisible();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("stops with Escape after asking again, though that button is gone", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "hello"),
      answer(2, "ok"),
    ]);
    vi.mocked(regenerateChatReply).mockReturnValue(
      new Promise(() => undefined),
    );
    renderChat();
    await userEvent.click(
      await screen.findByRole("button", { name: "重新生成" }),
    );
    expect(screen.getByRole("button", { name: "停止" })).toBeVisible();
    await userEvent.keyboard("{Escape}");
    expect(stopChatReply).toHaveBeenCalledOnce();
  });

  it("switches the model for later messages", async () => {
    vi.mocked(setChatSessionModel).mockResolvedValue({
      ...session,
      model: "deepseek-reasoner",
    });
    renderChat();
    await userEvent.click(
      await screen.findByRole("combobox", { name: "模型" }),
    );
    await userEvent.click(
      await screen.findByRole("option", { name: "deepseek-reasoner" }),
    );
    expect(setChatSessionModel).toHaveBeenCalledWith(1, {
      provider: "deepseek",
      model: "deepseek-reasoner",
    });
    expect(screen.getByRole("combobox", { name: "模型" })).toHaveTextContent(
      "deepseek-reasoner",
    );
  });

  it("blocks sending and regenerating until the new model has been saved", async () => {
    const saving = deferred<ChatSession>();
    vi.mocked(setChatSessionModel).mockReturnValue(saving.promise);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "第一条"),
      answer(2, "答复"),
    ]);
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "第二条");
    expect(screen.getByRole("button", { name: "重新生成" })).toBeVisible();
    await userEvent.click(screen.getByRole("combobox", { name: "模型" }));
    await userEvent.click(
      await screen.findByRole("option", { name: "deepseek-reasoner" }),
    );
    expect(screen.queryByRole("button", { name: "重新生成" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "发送" }));
    await userEvent.type(input, "{Enter}");
    expect(sendChatMessage).not.toHaveBeenCalled();
    expect(input).toHaveValue("第二条");
    await act(async () =>
      saving.resolve({ ...session, model: "deepseek-reasoner" }),
    );
    expect(screen.getByRole("button", { name: "重新生成" })).toBeVisible();
    vi.mocked(sendChatMessage).mockReturnValue(new Promise(() => undefined));
    await userEvent.type(input, "{Enter}");
    expect(sendChatMessage).toHaveBeenCalledWith(
      1,
      "第二条",
      expect.objectContaining({ model: "deepseek-reasoner" }),
      expect.any(Function),
    );
  });

  it("ignores a reply's late session refresh after the attached material changes", async () => {
    const old = deferred<ChatSession[]>();
    vi.mocked(listChatSessions)
      .mockResolvedValueOnce([session])
      .mockReturnValueOnce(old.promise);
    vi.mocked(sendChatMessage).mockResolvedValue({
      message: answer(2, "好"),
      error: null,
    });
    vi.mocked(setChatContext).mockResolvedValue({ ...session, ...candidate });
    renderChat({ suggestion: candidate });
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "你好{Enter}");
    await waitFor(() => expect(listChatSessions).toHaveBeenCalledTimes(2));
    await userEvent.click(screen.getByRole("button", { name: /附带当前候选/ }));
    await screen.findByText(/已附带候选/);
    await act(async () => old.resolve([session]));
    expect(input).toHaveAccessibleDescription(/候选 B0TEST0001/);
  });

  it("cannot send through an old selection while a change of context is pending", async () => {
    const saving = deferred<ChatSession>();
    vi.mocked(setChatContext).mockReturnValue(saving.promise);
    renderChat({ suggestion: task });
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "算成本");
    await userEvent.click(screen.getByRole("button", { name: /附带当前任务/ }));
    const send = screen.getByRole("button", { name: "发送" });
    expect(send).toHaveAttribute("aria-disabled", "true");
    await userEvent.click(send);
    await userEvent.type(input, "{Enter}");
    expect(input).toHaveValue("算成本");
    expect(sendChatMessage).not.toHaveBeenCalled();
    await act(async () => saving.resolve({ ...session, ...task }));
    expect(send).toHaveAttribute("aria-disabled", "false");
  });

  it("creates, renames and deletes sessions after confirmation", async () => {
    vi.mocked(createChatSession).mockResolvedValue({
      ...session,
      id: 2,
      title: "新对话",
    });
    vi.mocked(renameChatSession).mockResolvedValue({
      ...session,
      title: "术语解释",
    });
    renderChat();
    await screen.findByRole("heading", { name: "邮件改写" });
    await userEvent.click(screen.getByRole("button", { name: "新建对话" }));
    expect(createChatSession).toHaveBeenCalledWith({
      provider: "deepseek",
      model: "deepseek-chat",
    });
    expect(
      await screen.findByRole("heading", { name: "新对话" }),
    ).toBeVisible();

    await userEvent.click(
      screen.getByRole("button", { name: "重命名「邮件改写」" }),
    );
    const name = screen.getByRole("textbox", { name: "会话名称" });
    await userEvent.clear(name);
    await userEvent.type(name, "术语解释{Enter}");
    expect(renameChatSession).toHaveBeenCalledWith(1, "术语解释");

    await userEvent.click(
      await screen.findByRole("button", { name: "删除「术语解释」" }),
    );
    const confirm = screen.getByRole("group", { name: "删除「术语解释」" });
    expect(within(confirm).getByRole("button", { name: "保留" })).toHaveFocus();
    await userEvent.click(
      within(confirm).getByRole("button", { name: "保留" }),
    );
    expect(
      screen.getByRole("button", { name: "删除「术语解释」" }),
    ).toHaveFocus();
    await userEvent.click(
      screen.getByRole("button", { name: "删除「术语解释」" }),
    );
    vi.mocked(listChatSessions).mockResolvedValue([]);
    await userEvent.click(screen.getByRole("button", { name: "删除" }));
    expect(deleteChatSession).toHaveBeenCalledWith(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "新建对话" })).toHaveFocus(),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: /术语解释/ }),
      ).not.toBeInTheDocument(),
    );
  });

  it("focuses the message field when the first session is created", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([]);
    vi.mocked(createChatSession).mockResolvedValue(session);
    renderChat();
    await screen.findByText(/新建一个对话/);
    await userEvent.click(screen.getByRole("button", { name: "新建对话" }));
    expect(await screen.findByRole("textbox", { name: "消息" })).toHaveFocus();
  });

  it.each(["finished", "stopped"])(
    "reloads the %s background reply only after it has been saved",
    async (ending) => {
      const stopped = ending === "stopped";
      let saved = false;
      vi.mocked(chatReplyRunning).mockImplementation(async () => !saved);
      vi.mocked(listChatMessages).mockImplementation(async () =>
        saved
          ? [
              user(1, "问成本"),
              answer(2, "后台回复", {
                status: stopped ? "interrupted" : "complete",
              }),
            ]
          : [user(1, "问成本"), answer(3, "正在被替换的旧回复")],
      );
      renderChat();
      const notice = await screen.findByText(/之前的一条回复仍在后台生成/);
      expect(await screen.findByText("正在被替换的旧回复")).toBeVisible();
      expect(screen.queryByRole("button", { name: "附到任务" })).toBeNull();
      const input = screen.getByRole("textbox", { name: "消息" });
      await userEvent.type(input, "下一条{Enter}");
      if (stopped)
        await userEvent.click(screen.getByRole("button", { name: "停止" }));
      expect(notice).toBeVisible();
      expect(screen.getByRole("button", { name: "发送" })).toHaveAttribute(
        "aria-disabled",
        "true",
      );
      saved = true;
      expect(
        await screen.findByText("后台回复", {}, { timeout: 2500 }),
      ).toBeVisible();
      expect(notice).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "附到任务" })).toBeVisible();
      expect(input).toHaveValue("下一条");
      expect(screen.getByRole("button", { name: "发送" })).toHaveAttribute(
        "aria-disabled",
        "false",
      );
      if (stopped) expect(screen.getByText("已中断")).toBeVisible();
    },
  );

  it("offers to stop a reply still running from before a remount", async () => {
    vi.mocked(chatReplyRunning).mockResolvedValue(true);
    vi.mocked(stopChatReply).mockImplementation(async () => {
      vi.mocked(chatReplyRunning).mockResolvedValue(false);
      return true;
    });
    renderChat();
    expect(await screen.findByText(/之前的一条回复仍在后台生成/)).toBeVisible();
    const input = screen.getByRole("textbox", { name: "消息" });
    await userEvent.type(input, "hi{Enter}");
    expect(sendChatMessage).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "停止" }));
    expect(stopChatReply).toHaveBeenCalled();
    await waitFor(() =>
      expect(
        screen.queryByText(/之前的一条回复仍在后台生成/),
      ).not.toBeInTheDocument(),
    );
  });

  it("offers nothing and sends as before when no task is involved", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "hi"),
      answer(2, "约 12 天"),
    ]);
    renderChat();
    const reply = await screen.findByRole("article", { name: "模型回复" });
    expect(
      screen.getByText(
        "只发送你输入的内容和本会话历史，不附带客户、报价等业务数据；发往 DeepSeek。",
      ),
    ).toBeVisible();
    expect(screen.queryByText(/附带当前/)).not.toBeInTheDocument();
    expect(reply).not.toHaveTextContent(/未核实|出处|平台工具/);
  });

  it("attaches the suggested task only when clicked and says what goes where", async () => {
    const attached: ChatSession = { ...session, ...task };
    vi.mocked(setChatContext).mockResolvedValue(attached);
    renderChat({ suggestion: task });
    const input = await screen.findByRole("textbox", { name: "消息" });
    const offer = screen.getByRole("button", {
      name: "附带当前任务「类目节点：Kitchen」",
    });
    await waitFor(() =>
      expect(input).toHaveAccessibleDescription(/^只发送你输入的内容/),
    );
    expect(setChatContext).not.toHaveBeenCalled();

    await userEvent.click(offer);
    expect(setChatContext).toHaveBeenCalledWith(1, "t1", null);
    expect(
      await screen.findByText("已附带任务「类目节点：Kitchen」"),
    ).toBeVisible();
    expect(offer).not.toBeInTheDocument();
    expect(input).toHaveFocus();
    expect(input).toHaveAccessibleDescription(
      "本次会附带任务「类目节点：Kitchen」的资料：候选、指标、证据原文、成本试算、首批方案、报告草稿、用量记录、已确认的货代报价和筛选规则，连同你输入的内容和本会话历史发往 DeepSeek。不附带客户、询盘、客户报价、样品和订单。",
    );

    // Removing it returns to a plain chat.
    vi.mocked(setChatContext).mockResolvedValue(session);
    await userEvent.click(
      screen.getByRole("button", { name: "移除附带的资料" }),
    );
    expect(setChatContext).toHaveBeenLastCalledWith(1, null, null);
    await waitFor(() =>
      expect(input).toHaveAccessibleDescription(/^只发送你输入的内容/),
    );
  });

  it("narrows to one candidate and offers the whole task again", async () => {
    vi.mocked(setChatContext).mockResolvedValue({ ...session, ...candidate });
    renderChat({ suggestion: candidate });
    await userEvent.click(
      await screen.findByRole("button", {
        name: "附带当前候选 B0TEST0001「硅胶烘焙垫」",
      }),
    );
    expect(setChatContext).toHaveBeenCalledWith(1, "t1", "c1");
    expect(
      await screen.findByText("已附带候选 B0TEST0001「硅胶烘焙垫」"),
    ).toBeVisible();
    expect(
      screen.getByRole("textbox", { name: "消息" }),
    ).toHaveAccessibleDescription(
      "本次会附带任务「类目节点：Kitchen」中候选 B0TEST0001 的资料：指标、证据原文（还包含其他商品的只附编号、来源、工具和时间）、成本试算、首批方案、报告草稿、用量记录、已确认的货代报价和筛选规则，连同你输入的内容和本会话历史发往 DeepSeek。不附带客户、询盘、客户报价、样品和订单。",
    );
    expect(
      screen.queryByRole("button", { name: /附带当前候选/ }),
    ).not.toBeInTheDocument();
    await userEvent.click(
      screen.getByRole("button", { name: "附带当前任务「类目节点：Kitchen」" }),
    );
    expect(setChatContext).toHaveBeenLastCalledWith(1, "t1", null);
  });

  it("offers one other choice beside what is attached, the candidate in view first", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([
      { ...session, ...task, taskId: "t2", taskTitle: "关键词：baking mat" },
    ]);
    vi.mocked(setChatContext).mockResolvedValue({ ...session, ...candidate });
    renderChat({ suggestion: candidate });
    await screen.findByText("已附带任务「关键词：baking mat」");
    const offers = () =>
      screen
        .getAllByRole("button", { name: /^附带当前/ })
        .map((button) => button.textContent);
    expect(offers()).toEqual(["附带当前候选 B0TEST0001「硅胶烘焙垫」"]);
    await userEvent.click(screen.getByRole("button", { name: /^附带当前/ }));
    await waitFor(() =>
      expect(offers()).toEqual(["附带当前任务「类目节点：Kitchen」"]),
    );
    // The row cuts long names off; both stay readable in full.
    for (const name of [
      "候选 B0TEST0001「硅胶烘焙垫」",
      "任务「类目节点：Kitchen」",
    ])
      expect(screen.getByTitle(name)).toHaveTextContent(name);
  });

  it("keeps the chat unchanged when attaching fails, and shows the platform's reason", async () => {
    vi.mocked(setChatContext).mockRejectedValue({
      code: "CONTEXT_NOT_FOUND",
      message: "任务不存在或已删除，请刷新看板。",
    });
    renderChat({ suggestion: task });
    const offer = await screen.findByRole("button", { name: /附带当前任务/ });
    await userEvent.click(offer);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "任务不存在或已删除，请刷新看板。",
    );
    expect(offer).toBeVisible();
    expect(screen.queryByText(/已附带/)).not.toBeInTheDocument();
  });

  it("sends nothing while the attached data is gone, until it is chosen again", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([
      { ...session, ...candidate, contextMissing: true },
    ]);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "到岸多少？"),
      answer(2, "缺少方案。"),
    ]);
    renderChat({ suggestion: candidate });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "附带的资料已失效，请重新选择或移除",
    );
    expect(screen.queryByText(/已附带/)).not.toBeInTheDocument();
    const reply = await screen.findByRole("article", { name: "模型回复" });
    expect(
      within(reply).queryByRole("button", { name: "重新生成" }),
    ).not.toBeInTheDocument();
    const input = screen.getByRole("textbox", { name: "消息" });
    expect(input).toHaveAccessibleDescription(
      "重新选择或移除附带的资料之前，不会发送任何内容。",
    );
    await userEvent.type(input, "再问一次{Enter}");
    const send = screen.getByRole("button", { name: "发送" });
    expect(send).toHaveAttribute("aria-disabled", "true");
    await userEvent.click(send);
    expect(sendChatMessage).not.toHaveBeenCalled();
    expect(input).toHaveValue("再问一次");

    // The same candidate is offered again: it may have come back.
    vi.mocked(setChatContext).mockResolvedValue({ ...session, ...candidate });
    await userEvent.click(screen.getByRole("button", { name: /附带当前候选/ }));
    expect(setChatContext).toHaveBeenCalledWith(1, "t1", "c1");
    expect(
      await screen.findByText("已附带候选 B0TEST0001「硅胶烘焙垫」"),
    ).toBeVisible();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(send).toHaveAttribute("aria-disabled", "false");
    expect(
      within(reply).getByRole("button", { name: "重新生成" }),
    ).toBeVisible();
  });

  it("notices on sending that the attached data is gone, and goes on without it", async () => {
    const reason =
      "附带的任务或候选不存在、已删除，或候选不属于该任务。请重新选择，或移除附带的资料。";
    vi.mocked(listChatSessions)
      .mockResolvedValueOnce([{ ...session, ...task }])
      // The record itself is gone, so there is no name to show.
      .mockResolvedValue([{ ...session, taskId: "t1", contextMissing: true }]);
    vi.mocked(sendChatMessage).mockRejectedValue({
      code: "CONTEXT_NOT_FOUND",
      message: reason,
    });
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    await userEvent.type(input, "到岸多少？{Enter}");
    expect(await screen.findByText(reason)).toBeVisible();
    expect(sendChatMessage).toHaveBeenCalledWith(
      1,
      "到岸多少？",
      expect.objectContaining({ taskId: "t1", candidateId: null }),
      expect.any(Function),
    );
    expect(
      await screen.findByText("附带的资料已失效，请重新选择或移除"),
    ).toBeVisible();
    expect(input).toHaveValue("到岸多少？");
    expect(document.body).not.toHaveTextContent("null");

    vi.mocked(setChatContext).mockResolvedValue(session);
    await userEvent.click(
      screen.getByRole("button", { name: "移除附带的资料" }),
    );
    expect(setChatContext).toHaveBeenCalledWith(1, null, null);
    // The refusal no longer applies.
    await waitFor(() =>
      expect(screen.queryByRole("alert")).not.toBeInTheDocument(),
    );
    expect(input).toHaveAccessibleDescription(/^只发送你输入的内容/);
    expect(input).toHaveValue("到岸多少？");
  });

  it("keeps the retry for an unanswered message when the attached data changes", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    vi.mocked(listChatMessages).mockResolvedValue([user(1, "到岸多少？")]);
    vi.mocked(sendChatMessage).mockResolvedValue({
      message: null,
      error: "内置 Agent 已停用，不能使用任务资料。",
    });
    renderChat();
    await userEvent.type(
      await screen.findByRole("textbox", { name: "消息" }),
      "到岸多少？{Enter}",
    );
    expect(await screen.findByRole("button", { name: "重试" })).toBeVisible();
    vi.mocked(setChatContext).mockResolvedValue(session);
    await userEvent.click(
      screen.getByRole("button", { name: "移除附带的资料" }),
    );
    await waitFor(() =>
      expect(screen.queryByText(/^已附带/)).not.toBeInTheDocument(),
    );
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
  });

  it("says that earlier replies with task data are still sent after removal", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "到岸多少？"),
      answer(2, "13.50 USD", {
        tools: [{ tool: "cost_estimate", ok: true, errorCode: null }],
      }),
    ]);
    renderChat();
    await screen.findByRole("article", { name: "模型回复" });
    expect(
      screen.getByText(
        "已不附带任务资料，但之前的回复会随本会话历史一起发往 DeepSeek。不附带客户、询盘、客户报价、样品和订单。",
      ),
    ).toBeVisible();
  });

  it("does not say what the history holds before it has been read", async () => {
    const first = deferred<ChatMessage[]>();
    vi.mocked(listChatMessages).mockReturnValueOnce(first.promise);
    vi.mocked(sendChatMessage).mockResolvedValue({
      message: null,
      error: null,
    });
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    const unread =
      "本会话的历史会一起发送，其中可能包含之前回复里的平台数据；发往 DeepSeek。";
    expect(input).toHaveAccessibleDescription(unread);
    first.reject("本地对话记录任务未完成，请重试。");
    expect(await screen.findByText(/^读取消息失败/)).toBeVisible();
    expect(input).toHaveAccessibleDescription(unread);
    // Sending still works, and reads the messages again.
    await userEvent.type(input, "hi{Enter}");
    expect(sendChatMessage).toHaveBeenCalledOnce();
    await waitFor(() =>
      expect(input).toHaveAccessibleDescription(/^只发送你输入的内容/),
    );
  });

  it("shows a reply that ended without text, with its tools and cost", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "到岸成本多少？"),
      answer(2, "", {
        status: "interrupted",
        costUsd: "0.0010",
        tools: [
          { tool: "data_query", ok: true, errorCode: null },
          { tool: "cost_estimate", ok: false, errorCode: "rate_unavailable" },
        ],
      }),
    ]);
    renderChat();
    const reply = await screen.findByRole("article", { name: "模型回复" });
    expect(within(reply).getByText("没有收到正文")).toBeVisible();
    expect(within(reply).getByText("已中断")).toBeVisible();
    expect(within(reply).getByText("估算 $0.0010")).toBeVisible();
    expect(reply).toHaveTextContent(
      "平台工具：查询任务数据完成、试算成本失败：没有适用的费率或汇率",
    );
    // There is nothing to copy or to show the team, but it can be asked for again.
    expect(
      within(reply)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["重新生成"]);
  });

  it("announces tools and progress outside the message log, which is busy until the reply ends", async () => {
    let push: (event: ChatEvent) => void = () => undefined;
    vi.mocked(sendChatMessage).mockImplementation((_id, _c, _m, onEvent) => {
      push = onEvent;
      return new Promise(() => undefined);
    });
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    const { container } = renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    // It is there before anything happens, or a screen reader would miss the first entry.
    const live = container.querySelector("[aria-live=polite]")!;
    expect(live).toBeEmptyDOMElement();
    await userEvent.type(input, "到岸成本多少？{Enter}");
    act(() => push({ kind: "tool", name: "data_query", state: "running" }));
    const log = screen.getByRole("log", { name: "对话消息" });
    expect(log).toHaveAttribute("aria-busy", "true");
    expect(live).toHaveTextContent("正在查询任务数据…");
    expect(live).toHaveTextContent("正在生成…按 Esc 停止");
    expect(live.closest("[aria-busy]")).toBeNull();
    expect(log).not.toHaveTextContent(/正在/);
  });

  it("shows a failed reply and a failed action together, until each is tried again", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([user(1, "hi")]);
    vi.mocked(sendChatMessage).mockResolvedValue({
      message: null,
      error: "模型服务没有响应。",
    });
    const gone = {
      code: "CONTEXT_NOT_FOUND",
      message: "任务不存在或已删除，请刷新看板。",
    };
    vi.mocked(setChatContext).mockRejectedValueOnce(gone);
    renderChat({ suggestion: task });
    await userEvent.type(
      await screen.findByRole("textbox", { name: "消息" }),
      "hi{Enter}",
    );
    await screen.findByText("模型服务没有响应。");
    const offer = screen.getByRole("button", { name: /附带当前任务/ });
    await userEvent.click(offer);
    expect(await screen.findByText(gone.message)).toBeVisible();
    expect(screen.getByText("模型服务没有响应。")).toBeVisible();
    // Both come after the messages and scroll with them, outside the log.
    const log = screen.getByRole("log");
    for (const alert of screen.getAllByRole("alert")) {
      expect(log.parentElement).toContainElement(alert);
      expect(log).not.toContainElement(alert);
      expect(
        log.compareDocumentPosition(alert) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
    }

    vi.mocked(setChatContext).mockResolvedValueOnce({ ...session, ...task });
    await userEvent.click(offer);
    await waitFor(() =>
      expect(screen.queryByText(gone.message)).not.toBeInTheDocument(),
    );
    expect(screen.getByText("模型服务没有响应。")).toBeVisible();

    vi.mocked(setChatContext).mockRejectedValueOnce(gone);
    await userEvent.click(
      screen.getByRole("button", { name: "移除附带的资料" }),
    );
    expect(await screen.findByText(gone.message)).toBeVisible();
    vi.mocked(regenerateChatReply).mockReturnValue(
      new Promise(() => undefined),
    );
    await userEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(screen.queryByText("模型服务没有响应。")).not.toBeInTheDocument();
    expect(screen.getByText(gone.message)).toBeVisible();
  });

  it("lists tool progress as text while replying and keeps the results afterwards", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    const pending = deferred<SendResult>();
    let push: (event: ChatEvent) => void = () => undefined;
    vi.mocked(sendChatMessage).mockImplementation((_id, _c, _m, onEvent) => {
      push = onEvent;
      return pending.promise;
    });
    renderChat({ suggestion: task });
    await userEvent.type(
      await screen.findByRole("textbox", { name: "消息" }),
      "到岸成本多少？{Enter}",
    );
    push({ kind: "tool", name: "data_query", state: "running" });
    expect(await screen.findByText("正在查询任务数据…")).toBeVisible();
    // The data being used cannot change under a running reply.
    await userEvent.click(
      screen.getByRole("button", { name: "移除附带的资料" }),
    );
    expect(setChatContext).not.toHaveBeenCalled();

    push({ kind: "tool", name: "data_query", state: "done" });
    push({ kind: "tool", name: "cost_estimate", state: "running" });
    push({
      kind: "tool",
      name: "cost_estimate",
      state: "failed",
      code: "cost_plan_unavailable",
    });
    push({ kind: "tool", name: "new_tool", state: "running" });
    push({ kind: "tool", name: "new_tool", state: "failed", code: "odd_code" });
    const list = await screen.findByRole("list", { name: "工具执行状态" });
    await waitFor(() =>
      expect(
        within(list)
          .getAllByRole("listitem")
          .map((item) => item.textContent),
      ).toEqual([
        "查询任务数据完成",
        "试算成本失败：缺少负责人确认的方案",
        "new_tool失败：odd_code",
      ]),
    );
    expect(screen.getByText(/数字在生成完成后核对出处/)).toBeVisible();

    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "到岸成本多少？"),
      answer(2, "缺少方案，售价 7.99 USD。", {
        tools: [
          { tool: "data_query", ok: true, errorCode: null },
          { tool: "cost_estimate", ok: false, errorCode: "scope_denied" },
        ],
        citations: [
          {
            start: 8,
            end: 16,
            text: "7.99 USD",
            state: "unverified",
            source: null,
            tool: null,
            at: null,
          },
        ],
      }),
    ]);
    pending.resolve({ message: null, error: null });
    const reply = await screen.findByRole("article", { name: "模型回复" });
    expect(reply).toHaveTextContent(
      "平台工具：查询任务数据完成、试算成本失败：超出附带资料的范围",
    );
    expect(reply).toHaveTextContent("7.99 USD未核实");
    expect(reply).toHaveTextContent("有 1 个数字没有平台出处，请勿直接采用。");
  });

  it("explains every failure the read tools and the reply limits can return", async () => {
    const failed: [string, string, string][] = [
      ["cache_lookup", "cache_policy_unavailable", "缓存天数参数不可用"],
      ["metrics_summary", "unit_mismatch", "指标单位不同，不能合并"],
      ["metrics_summary", "numeric_overflow", "汇总超出计算范围"],
      ["no_such_tool", "unknown_tool", "没有这个工具"],
      ["rules_get", "too_many_calls", "一次要求的调用过多"],
      ["quote_get", "AGENT_DISABLED", "内置 Agent 已停用"],
      ["data_query", "AGENT_UNAVAILABLE", "读不到内置 Agent 的状态"],
    ];
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "汇总一下"),
      answer(2, "没有结果。", {
        tools: failed.map(([tool, errorCode]) => ({
          tool,
          ok: false,
          errorCode,
        })),
      }),
    ]);
    renderChat();
    const reply = await screen.findByRole("article", { name: "模型回复" });
    for (const [, code, reason] of failed) {
      expect(reply).toHaveTextContent(`失败：${reason}`);
      expect(reply).not.toHaveTextContent(code);
    }
  });

  it("closes a source dialog with Escape without stopping the running reply", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "到岸多少？"),
      answer(2, "13.50 USD", {
        citations: [
          {
            start: 0,
            end: 9,
            text: "13.50 USD",
            state: "sourced",
            source: { kind: "calculation", id: "k1" },
            tool: "cost_estimate",
            at: "2026-12-30T08:00:00.000Z",
          },
        ],
      }),
    ]);
    vi.mocked(sendChatMessage).mockReturnValue(new Promise(() => undefined));
    renderChat();
    await userEvent.type(
      await screen.findByRole("textbox", { name: "消息" }),
      "再算一次{Enter}",
    );
    const number = screen.getByRole("button", { name: "13.50 USD：查看出处" });
    await userEvent.click(number);
    expect(await screen.findByRole("dialog")).toBeVisible();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(stopChatReply).not.toHaveBeenCalled();
    expect(number).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    expect(stopChatReply).toHaveBeenCalledOnce();
  });

  it("picks sessions from a select in the panel", async () => {
    const other = { ...session, id: 2, title: "选品提问" };
    vi.mocked(listChatSessions).mockResolvedValue([session, other]);
    vi.mocked(createChatSession).mockResolvedValue({
      ...session,
      id: 3,
      title: "新对话",
    });
    renderChat({ layout: "panel" });
    const picker = await screen.findByRole("combobox", { name: "会话" });
    expect(picker).toHaveTextContent("邮件改写");
    // Renaming and deleting stay on the page.
    expect(
      screen.queryByRole("button", { name: /重命名|删除/ }),
    ).not.toBeInTheDocument();
    await userEvent.click(picker);
    await userEvent.click(
      await screen.findByRole("option", { name: "选品提问" }),
    );
    await waitFor(() => expect(listChatMessages).toHaveBeenLastCalledWith(2));
    await userEvent.click(screen.getByRole("button", { name: "新建对话" }));
    await waitFor(() => expect(picker).toHaveTextContent("新对话"));
  });

  it("stays at the latest message when it moves between the page and the panel", async () => {
    vi.mocked(listChatMessages).mockResolvedValue([user(1, "hi")]);
    const props = { active: true, suggestion: null, onOpenSettings: vi.fn() };
    const { rerender } = render(<ChatWorkspace {...props} layout="page" />);
    const log = await screen.findByRole("log", { name: "对话消息" });
    await within(log).findByText("hi");
    const area = log.parentElement!;
    // The narrower panel wraps the same messages onto more lines.
    Object.defineProperty(area, "scrollHeight", { value: 900 });
    rerender(<ChatWorkspace {...props} layout="panel" />);
    expect(screen.getByRole("log", { name: "对话消息" })).toBe(log);
    expect(area.scrollTop).toBe(900);
  });

  it("follows the latest message, but leaves someone reading further up alone", async () => {
    let push: (event: ChatEvent) => void = () => undefined;
    vi.mocked(sendChatMessage).mockImplementation((_id, _c, _m, onEvent) => {
      push = onEvent;
      return new Promise(() => undefined);
    });
    renderChat();
    const input = await screen.findByRole("textbox", { name: "消息" });
    const area = screen.getByRole("log").parentElement!;
    let height = 500;
    Object.defineProperty(area, "scrollHeight", { get: () => height });
    Object.defineProperty(area, "clientHeight", { value: 200 });
    const grow = (to: number) =>
      act(() => {
        height = to;
        push({ kind: "text", text: "一段。" });
      });
    // Sending goes to the end from anywhere.
    area.scrollTop = 0;
    fireEvent.scroll(area);
    await userEvent.type(input, "你好{Enter}");
    expect(area.scrollTop).toBe(500);
    grow(700);
    expect(area.scrollTop).toBe(700);

    area.scrollTop = 100;
    fireEvent.scroll(area);
    grow(900);
    expect(area.scrollTop).toBe(100);

    area.scrollTop = 700;
    fireEvent.scroll(area);
    grow(1100);
    expect(area.scrollTop).toBe(1100);
  });

  it.each(["page", "panel"] as const)(
    "tells loading and failure apart from an empty start in the %s",
    async (layout) => {
      const first = deferred<ChatSession[]>();
      vi.mocked(listChatSessions)
        .mockReturnValueOnce(first.promise)
        .mockResolvedValueOnce([]);
      renderChat({ layout });
      const start = () => screen.queryByText(/新建一个对话，就可以/);
      expect(await screen.findByText("正在读取会话…")).toBeVisible();
      expect(start()).toBeNull();
      await waitFor(() => expect(listChatSessions).toHaveBeenCalled());
      first.reject("本地对话记录任务未完成，请重试。");
      expect(await screen.findByRole("alert")).toHaveTextContent(
        "读取会话失败：本地对话记录任务未完成，请重试。",
      );
      expect(start()).toBeNull();
      await userEvent.click(screen.getByRole("button", { name: "重试" }));
      await waitFor(() => expect(start()).toBeVisible());
      expect(screen.queryByRole("alert")).toBeNull();
      expect(screen.getByRole("button", { name: "新建对话" })).toBeVisible();
      expect(
        screen.queryByRole("combobox", { name: "会话" }),
      ).not.toBeInTheDocument();
    },
  );

  it("creates no session while the list to show it in is missing", async () => {
    const first = deferred<ChatSession[]>();
    vi.mocked(listChatSessions).mockReturnValueOnce(first.promise);
    vi.mocked(createChatSession).mockResolvedValue({
      ...session,
      id: 2,
      title: "新对话",
    });
    renderChat();
    const create = await screen.findByRole("button", { name: "新建对话" });
    await userEvent.click(create);
    first.reject("本地对话记录任务未完成，请重试。");
    await screen.findByRole("alert");
    await userEvent.click(create);
    await userEvent.click(create);
    expect(createChatSession).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "重试" }));
    await screen.findByRole("heading", { name: "邮件改写" });
    await userEvent.click(create);
    expect(createChatSession).toHaveBeenCalledOnce();
    expect(
      await screen.findByRole("heading", { name: "新对话" }),
    ).toBeVisible();
  });

  it("marks only the replies actually chosen in the attachment preview", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "问题一"),
      answer(2, "选中"),
      user(3, "问题二"),
      answer(4, "不选"),
    ]);
    vi.mocked(listBoard).mockResolvedValue([
      { id: "t1", title: task.taskTitle } as BoardCard,
    ]);
    renderChat();
    const replies = await screen.findAllByRole("article", { name: "模型回复" });
    await userEvent.click(
      within(replies[1]).getByRole("button", { name: "附到任务" }),
    );
    const dialog = within(await screen.findByRole("dialog"));
    await dialog.findByRole("combobox");
    await userEvent.click(
      dialog.getByRole("checkbox", { name: "附上第 4 条" }),
    );
    await userEvent.click(
      dialog.getByRole("checkbox", { name: "附上第 2 条" }),
    );
    await userEvent.click(dialog.getByRole("button", { name: "附到任务" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(
      within(replies[0]).getByRole("button", { name: "已附到任务" }),
    ).toBeVisible();
    expect(
      within(replies[1]).getByRole("button", { name: "附到任务" }),
    ).toBeVisible();
  });

  it("attaches a reply and its question to a task, then says where to find it", async () => {
    vi.mocked(listChatSessions).mockResolvedValue([{ ...session, ...task }]);
    vi.mocked(listChatMessages).mockResolvedValue([
      user(1, "你好"),
      answer(2, "你好！"),
      user(3, "到岸多少？"),
      answer(4, "缺少方案。"),
    ]);
    vi.mocked(listBoard).mockResolvedValue([
      { id: "t1", title: "类目节点：Kitchen" } as BoardCard,
    ]);
    vi.mocked(attachChat).mockResolvedValue({
      id: "v1",
      taskId: "t1",
      title: "邮件改写",
      messages: [],
      version: 1,
      updatedBy: "human:local",
      updatedAt: "2026-12-30T08:00:00.000Z",
      createdAt: "2026-12-30T08:00:00.000Z",
    });
    renderChat();
    const replies = await screen.findAllByRole("article", { name: "模型回复" });
    const attachFrom = async (reply: HTMLElement) => {
      const open = within(reply).getByRole("button", { name: "附到任务" });
      await userEvent.click(open);
      const dialog = await screen.findByRole("dialog", { name: "附到任务" });
      await within(dialog).findByRole("combobox", { name: "附到哪个任务" });
      await userEvent.click(
        within(dialog).getByRole("button", { name: "附到任务" }),
      );
      await waitFor(() => expect(dialog).not.toBeInTheDocument());
      return open;
    };
    const open = await attachFrom(replies[1]);
    expect(attachChat).toHaveBeenCalledWith(1, "t1", [3, 4], session.title);
    const notice = await screen.findByText(
      "已附到任务「类目节点：Kitchen」。可在任务看板该任务的「已附对话」里查看或撤回。",
    );
    expect(notice).toBeVisible();
    expect(open).toHaveFocus();
    await userEvent.click(screen.getByRole("button", { name: "关闭提示" }));
    expect(notice).not.toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "消息" })).toHaveFocus();

    // The notice is at the end; the reply it came from may be further up, so it says so too.
    const earlier = await attachFrom(replies[0]);
    expect(attachChat).toHaveBeenLastCalledWith(1, "t1", [1, 2], session.title);
    expect(earlier).toHaveTextContent("已附到任务");
    expect(earlier).toHaveFocus();
    expect(open).toHaveTextContent(/^附到任务$/);
  });
});
