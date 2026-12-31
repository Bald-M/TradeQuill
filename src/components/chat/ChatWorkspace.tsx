import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import {
  Bot,
  Check,
  Copy,
  LoaderCircle,
  MessageSquarePlus,
  Paperclip,
  Pencil,
  RefreshCw,
  Send,
  Settings2,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Input, Textarea } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import {
  getAiStatus,
  listAiModels,
  providerLabels,
  providers,
  type AiProvider,
  type AiStatus,
  type ModelOption,
} from "@/lib/ai";
// Newer commands reject with `{code, message}`; this reads both that and plain text.
import { errorText } from "@/lib/amazon-ops";
import {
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
  chatReplyRunning,
  taskContext,
  toolLabels,
  type ChatContext,
  type ChatEvent,
  type ChatMessage,
  type ChatSession,
  type ModelChoice,
  type SendResult,
  type ToolState,
} from "@/lib/chat";
import { fillingOutside } from "@/lib/focus";
import { AttachDialog } from "./AttachDialog";
import { CitedText } from "./CitedText";

type Load<T> =
  | { kind: "loading" }
  | { kind: "ready"; data: T }
  | { kind: "error"; message: string };
type ModelList =
  | { kind: "loading" }
  | { kind: "ready"; models: ModelOption[] }
  | { kind: "error"; message: string };
type ToolRun = { name: string; state: ToolState; code?: string | null };
/** The reply being streamed, shown until the stored messages are reloaded. */
type Pending = {
  sessionId: number;
  user: string | null;
  text: string;
  tools: ToolRun[];
};

const time = (value: string) =>
  new Date(value).toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
function without<T>(record: Record<number, T>, id: number) {
  const next = { ...record };
  delete next[id];
  return next;
}
const tokens = (value: number | null) => (value === null ? "未知" : value);
/** Only the platform prices a request; without its amount the cost is unknown, never 0. */
function costText({ costUsd, inputTokens, outputTokens }: ChatMessage) {
  if (costUsd) return `估算 $${costUsd}`;
  if (costUsd === null) return "费用未知（未填单价）";
  return inputTokens === null || outputTokens === null
    ? "费用未知（没有收到用量）"
    : "费用未知（没有记录）";
}

const toolErrors: Record<string, string> = {
  unknown_tool: "没有这个工具",
  scope_denied: "超出附带资料的范围",
  permission_denied: "没有权限",
  invalid_arguments: "参数不符合要求",
  evidence_missing: "缺少证据或指标",
  result_too_large: "结果过大",
  scope_too_large: "查询范围过大",
  unit_mismatch: "指标单位不同，不能合并",
  numeric_overflow: "汇总超出计算范围",
  cache_policy_unavailable: "缓存天数参数不可用",
  rules_unavailable: "规则或所需指标不可用",
  quote_unavailable: "没有可用的已确认报价",
  rate_unavailable: "没有适用的费率或汇率",
  cost_plan_unavailable: "缺少负责人确认的方案",
  storage_unavailable: "运营数据暂不可用",
  too_many_calls: "一次要求的调用过多",
  AGENT_DISABLED: "内置 Agent 已停用",
  AGENT_UNAVAILABLE: "读不到内置 Agent 的状态",
};
function toolText({ name, state, code }: ToolRun) {
  const label = toolLabels[name] ?? name;
  if (state === "running") return `正在${label}…`;
  if (state === "done") return `${label}完成`;
  return `${label}失败${code ? `：${toolErrors[code] ?? code}` : ""}`;
}

/** Tools run one at a time, so a result always belongs to the entry still running. */
function withEvent(pending: Pending, event: ChatEvent): Pending {
  if (event.kind === "text")
    return { ...pending, text: pending.text + event.text };
  const { name, state, code } = event;
  const run = { name, state, code };
  return {
    ...pending,
    tools:
      state === "running"
        ? [...pending.tools, run]
        : pending.tools.map((tool) => (tool.state === "running" ? run : tool)),
  };
}

const contextName = (context: ChatContext | ChatSession) =>
  context.candidateId
    ? `候选 ${context.candidateAsin}${context.candidateTitle ? `「${context.candidateTitle}」` : ""}`
    : `任务「${context.taskTitle}」`;
/** What can be attached besides what already is: the candidate in view, then its whole task. */
function contextOffers(suggestion: ChatContext | null, session: ChatSession) {
  if (!suggestion) return [];
  const task = taskContext(suggestion.taskId, suggestion.taskTitle);
  const offers = suggestion.candidateId ? [suggestion, task] : [task];
  if (!session.taskId || session.contextMissing) return offers;
  // One row has room for what is attached and one other choice.
  return offers
    .filter(
      (offer) =>
        offer.taskId !== session.taskId ||
        offer.candidateId !== session.candidateId,
    )
    .slice(0, 1);
}

/** What the next message sends, and to whom. Must match what the platform tools really return. */
function disclosure(session: ChatSession, messages: Load<ChatMessage[]>) {
  if (session.contextMissing)
    return "重新选择或移除附带的资料之前，不会发送任何内容。";
  const vendor = providerLabels[session.provider];
  if (session.taskId) {
    const scope = session.candidateId
      ? `任务「${session.taskTitle}」中候选 ${session.candidateAsin} 的资料：指标、证据原文（还包含其他商品的只附编号、来源、工具和时间）`
      : `任务「${session.taskTitle}」的资料：候选、指标、证据原文`;
    return `本次会附带${scope}、成本试算、首批方案、报告草稿、用量记录、已确认的货代报价和筛选规则，连同你输入的内容和本会话历史发往 ${vendor}。不附带客户、询盘、客户报价、样品和订单。`;
  }
  if (messages.kind !== "ready")
    return `本会话的历史会一起发送，其中可能包含之前回复里的平台数据；发往 ${vendor}。`;
  if (messages.data.some((message) => message.tools.length > 0))
    return `已不附带任务资料，但之前的回复会随本会话历史一起发往 ${vendor}。不附带客户、询盘、客户报价、样品和订单。`;
  return `只发送你输入的内容和本会话历史，不附带客户、报价等业务数据；发往 ${vendor}。`;
}

/** Vendors that can be used now: AI is enabled and the vendor's key is saved. */
function replyChoice({ provider, model, taskId, candidateId }: ChatSession) {
  return { provider, model, taskId, candidateId };
}

function usableProviders(status: AiStatus): AiProvider[] {
  if (!status.settings.enabled) return [];
  return providers.filter(
    (provider) =>
      status.credentials.find((c) => c.provider === provider)?.stored,
  );
}

export function ChatWorkspace({
  active,
  layout,
  suggestion,
  onOpenSettings,
}: {
  active: boolean;
  /** One mounted instance serves both, so switching keeps drafts and a streaming reply. */
  layout: "page" | "panel";
  /** What the user is looking at on an operations page. Offered only; a click attaches it. */
  suggestion: ChatContext | null;
  onOpenSettings: () => void;
}) {
  const panel = layout === "panel";
  const disclosureId = useId();
  const [status, setStatus] = useState<Load<AiStatus>>({ kind: "loading" });
  const [sessions, setSessions] = useState<Load<ChatSession[]>>({
    kind: "loading",
  });
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [messages, setMessages] = useState<Load<ChatMessage[]>>({
    kind: "loading",
  });
  const [models, setModels] = useState<Partial<Record<AiProvider, ModelList>>>(
    {},
  );
  const [pending, setPending] = useState<Pending | null>(null);
  /** `retry` is false when the message never reached storage: retrying would act on an older reply. */
  const [errors, setErrors] = useState<
    Record<number, { message: string; retry: boolean }>
  >({});
  const [drafts, setDrafts] = useState<Record<number, string>>({});
  /** A reply started before this page was remounted is still running in the backend. */
  const [background, setBackground] = useState(false);
  const [focusKey, setFocusKey] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState("");
  const [renaming, setRenaming] = useState<{ id: number; title: string }>();
  const [deleting, setDeleting] = useState<number | null>(null);
  const [copied, setCopied] = useState<number | null>(null);
  /** The reply whose attach dialog is open. */
  const [attaching, setAttaching] = useState<number | null>(null);
  const [attached, setAttached] = useState<{
    sessionId: number;
    messageIds: number[];
    to: string;
  }>();
  const attachOpener = useRef<HTMLElement | null>(null);
  /** Holds the messages and the notices after them. */
  const scrollRef = useRef<HTMLDivElement>(null);
  /** False while the user reads further up; new content then leaves the position alone. */
  const atEnd = useRef(true);
  const rootRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const sessionRead = useRef(0);
  const messageRead = useRef(0);
  const selectedRef = useRef<number | null>(null);
  selectedRef.current = selectedId;

  const usable = status.kind === "ready" ? usableProviders(status.data) : [];
  const ready = usable.length > 0;
  const sessionList = sessions.kind === "ready" ? sessions.data : [];
  const session = sessionList.find((s) => s.id === selectedId) ?? null;
  const missing = session?.contextMissing ?? false;
  const running = pending !== null;
  const locked = busy || running || background;
  const draft = selectedId !== null ? (drafts[selectedId] ?? "") : "";
  const setDraftFor = (id: number, value: string) =>
    setDrafts((current) => ({ ...current, [id]: value }));

  const refreshStatus = useCallback(async () => {
    try {
      setStatus({ kind: "ready", data: await getAiStatus() });
    } catch (error) {
      setStatus({ kind: "error", message: errorText(error) });
    }
  }, []);

  const refreshSessions = useCallback(async () => {
    const read = ++sessionRead.current;
    try {
      const data = await listChatSessions();
      // A completed edit can supersede a refresh started when the last reply ended.
      if (read !== sessionRead.current) return;
      setSessions({ kind: "ready", data });
      setSelectedId((current) =>
        current !== null && data.some((s) => s.id === current)
          ? current
          : (data[0]?.id ?? null),
      );
    } catch (error) {
      if (read === sessionRead.current)
        setSessions({ kind: "error", message: errorText(error) });
    }
  }, []);

  const refreshMessages = useCallback(async (sessionId: number) => {
    const read =
      selectedRef.current === sessionId ? ++messageRead.current : null;
    const current = () =>
      read === messageRead.current && selectedRef.current === sessionId;
    try {
      const data = await listChatMessages(sessionId);
      if (current()) setMessages({ kind: "ready", data });
      return data;
    } catch (error) {
      if (current()) setMessages({ kind: "error", message: errorText(error) });
      return null;
    }
  }, []);

  const loadModels = useCallback(async (provider: AiProvider) => {
    setModels((current) => ({ ...current, [provider]: { kind: "loading" } }));
    let next: ModelList;
    try {
      next = { kind: "ready", models: await listAiModels(provider) };
    } catch (error) {
      next = { kind: "error", message: errorText(error) };
    }
    setModels((current) => ({ ...current, [provider]: next }));
    return next;
  }, []);

  // Settings may change on another page; re-read them whenever this page is shown.
  useEffect(() => {
    if (active) void refreshStatus();
  }, [active, refreshStatus]);

  useEffect(() => {
    if (ready && sessions.kind === "loading") void refreshSessions();
  }, [ready, sessions.kind, refreshSessions]);

  // After a WebView reload the old event channel is gone. Only poll while a reply
  // is still being saved. Asking it to stop does not mean the write has finished.
  useEffect(() => {
    if (!ready || running) return;
    let closed = false;
    let waiting = false;
    let timer: ReturnType<typeof setTimeout>;
    async function checkReply() {
      try {
        const active = await chatReplyRunning();
        if (closed) return;
        if (!active) {
          if (waiting) {
            const id = selectedRef.current;
            if (id !== null) await refreshMessages(id);
            if (!closed) void refreshSessions();
          }
          if (!closed) setBackground(false);
          return;
        }
        waiting = true;
        setBackground(true);
      } catch {
        if (closed || !waiting) return;
      }
      timer = setTimeout(checkReply, 500);
    }
    void checkReply();
    return () => {
      closed = true;
      clearTimeout(timer);
    };
  }, [ready, running, refreshMessages, refreshSessions]);

  // Returns focus to a control after the element that held it was replaced.
  useEffect(() => {
    if (!focusKey) return;
    const target = rootRef.current?.querySelector<HTMLElement>(
      `[data-focus-key="${focusKey}"]`,
    );
    if (target) {
      if (focusKey !== "message" || !fillingOutside(rootRef.current))
        target.focus();
      setFocusKey(null);
    }
  }, [focusKey, sessions, renaming, deleting]);

  useEffect(() => {
    if (selectedId === null) return;
    atEnd.current = true;
    setMessages({ kind: "loading" });
    void refreshMessages(selectedId);
  }, [selectedId, refreshMessages]);

  // Model lists are read only for a vendor in use, and only while AI is usable.
  const sessionProvider = session?.provider;
  useEffect(() => {
    if (active && ready && sessionProvider && !models[sessionProvider])
      void loadModels(sessionProvider);
  }, [active, ready, sessionProvider, models, loadModels]);

  // After every render: a taller input area moves the end as much as a new message does.
  useLayoutEffect(() => {
    const area = scrollRef.current;
    if (area && atEnd.current) area.scrollTop = area.scrollHeight;
  });

  if (status.kind === "loading")
    return (
      <p role="status" className="flex items-center gap-2 text-sm">
        <LoaderCircle
          className="size-4 animate-spin motion-reduce:animate-none"
          aria-hidden="true"
        />
        正在读取 AI 设置…
      </p>
    );

  if (status.kind === "error")
    return (
      <Card className="shadow-none">
        <CardHeader>
          <CardTitle>无法读取 AI 设置</CardTitle>
          <CardDescription role="alert" className="leading-6">
            {status.message}
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Button variant="outline" onClick={() => void refreshStatus()}>
            <RefreshCw aria-hidden="true" />
            重试
          </Button>
        </CardContent>
      </Card>
    );

  if (!ready)
    return (
      <Card className="shadow-none">
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Bot className="size-5" aria-hidden="true" />
            还不能开始对话
          </CardTitle>
          <CardDescription className="leading-6">
            {status.data.settings.enabled
              ? "还没有保存任何模型服务的 API Key。"
              : "AI 服务未启用。"}
            请先在设置页启用 AI，并保存 DeepSeek、ChatGPT 或 Claude 的 API
            Key。在此之前这里不会发出任何请求。
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Button onClick={onOpenSettings}>
            <Settings2 aria-hidden="true" />
            前往设置
          </Button>
        </CardContent>
      </Card>
    );

  const settings = status.data.settings;
  /** The error shows after the messages, so it is brought into view: the user just acted. */
  const failAction = (message: string) => {
    atEnd.current = true;
    setActionError(message);
  };
  const defaultModel = async (provider: AiProvider): Promise<string | null> => {
    if (provider === settings.provider) return settings.model;
    const list = models[provider];
    const loaded = list?.kind === "ready" ? list : await loadModels(provider);
    if (loaded.kind === "ready") return loaded.models[0]?.id ?? null;
    failAction(
      `获取 ${providerLabels[provider]} 模型列表失败：${loaded.message}`,
    );
    return null;
  };

  const act = async (operation: () => Promise<void>) => {
    setBusy(true);
    setActionError("");
    try {
      await operation();
    } catch (error) {
      failAction(errorText(error));
    } finally {
      setBusy(false);
    }
  };

  /** For after a wait: the user may be filling in the page beside the panel by then. */
  const focusInput = () => {
    if (!fillingOutside(rootRef.current)) inputRef.current?.focus();
  };

  const newSession = () =>
    act(async () => {
      const provider = usable.includes(settings.provider)
        ? settings.provider
        : usable[0];
      const model = await defaultModel(provider);
      if (!model) return;
      const created = await createChatSession({ provider, model });
      sessionRead.current++;
      setSessions((current) =>
        current.kind === "ready"
          ? { kind: "ready", data: [created, ...current.data] }
          : current,
      );
      setSelectedId(created.id);
      setFocusKey("message");
    });

  const replaceSession = (next: ChatSession) => {
    sessionRead.current++;
    setSessions((current) =>
      current.kind === "ready"
        ? {
            kind: "ready",
            data: current.data.map((s) => (s.id === next.id ? next : s)),
          }
        : current,
    );
  };

  const changeModel = (choice: ModelChoice) =>
    act(async () => {
      if (!session) return;
      replaceSession(await setChatSessionModel(session.id, choice));
    });

  const changeProvider = (provider: AiProvider) =>
    act(async () => {
      if (!session || provider === session.provider) return;
      const model = await defaultModel(provider);
      if (model)
        replaceSession(
          await setChatSessionModel(session.id, { provider, model }),
        );
    });

  /** Later messages only. The button that was clicked disappears, so focus goes to the input. */
  const changeContext = (context: ChatContext | null) => {
    if (!session || locked) return;
    void act(async () => {
      replaceSession(
        await setChatContext(
          session.id,
          context?.taskId ?? null,
          context?.candidateId ?? null,
        ),
      );
      // A message refused for what was attached can now be sent again from the input.
      setErrors((current) =>
        current[session.id]?.retry ? current : without(current, session.id),
      );
      focusInput();
    });
  };

  const closeRename = (id: number) => {
    setRenaming(undefined);
    setFocusKey(`rename-${id}`);
  };

  const saveRename = () => {
    if (busy || !renaming) return;
    const { id, title } = renaming;
    void act(async () => {
      replaceSession(await renameChatSession(id, title));
      closeRename(id);
    });
  };

  const keepSession = (id: number) => {
    setDeleting(null);
    setFocusKey(`delete-${id}`);
  };

  const confirmDelete = (id: number) => {
    if (busy) return;
    void act(async () => {
      await deleteChatSession(id);
      setDeleting(null);
      setErrors((current) => without(current, id));
      setDrafts((current) => without(current, id));
      await refreshSessions();
      setFocusKey("new-session");
    });
  };

  /** Runs a send or regenerate; reloads the stored messages whatever the result. */
  const reply = async (
    sessionId: number,
    user: string | null,
    request: (onEvent: (event: ChatEvent) => void) => Promise<SendResult>,
  ) => {
    atEnd.current = true;
    setPending({ sessionId, user, text: "", tools: [] });
    setAttached(undefined);
    setErrors((current) => without(current, sessionId));
    let failure: string | null = null;
    let stored = true;
    setBackground(false);
    try {
      const result = await request((event) =>
        setPending((current) => current && withEvent(current, event)),
      );
      failure = result.error;
    } catch (error) {
      failure = errorText(error);
      stored = false;
    }
    const saved = await refreshMessages(sessionId);
    setPending(null);
    const last = saved ? saved[saved.length - 1] : undefined;
    const unsent =
      user !== null &&
      !stored &&
      !(last?.role === "user" && last.content === user);
    if (failure)
      setErrors((current) => ({
        ...current,
        [sessionId]: { message: failure, retry: !unsent && !!last },
      }));
    // A message that was never stored goes back into that session's input.
    if (unsent)
      setDrafts((current) =>
        current[sessionId] ? current : { ...current, [sessionId]: user },
      );
    void refreshSessions();
  };

  const send = () => {
    const content = draft;
    if (!session || missing || locked || !content.trim()) return;
    setDraftFor(session.id, "");
    const choice = replyChoice(session);
    void reply(session.id, content, (onEvent) =>
      sendChatMessage(session.id, content, choice, onEvent),
    );
  };

  const regenerate = () => {
    if (!session || missing || locked) return;
    // The button that was clicked disappears; from the input, Escape still stops the reply.
    inputRef.current?.focus();
    const choice = replyChoice(session);
    void reply(session.id, null, (onEvent) =>
      regenerateChatReply(session.id, choice, onEvent),
    );
  };

  const stop = () =>
    void stopChatReply().catch(() => failAction("停止回复失败，请重试。"));

  const copy = async (message: ChatMessage) => {
    setActionError("");
    try {
      await writeText(message.content);
      setCopied(message.id);
      setTimeout(
        () => setCopied((id) => (id === message.id ? null : id)),
        2000,
      );
    } catch (error) {
      failAction(`复制失败：${errorText(error)}`);
    }
  };

  const onComposerKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      send();
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // Only the reply shown on screen is stopped. A select or dialog opened from here
    // has already used its own Escape.
    if (event.key === "Escape" && !event.defaultPrevented && shownPending) {
      event.preventDefault();
      stop();
    }
  };

  const list = messages.kind === "ready" ? messages.data : [];
  const shownPending =
    pending && pending.sessionId === selectedId ? pending : null;
  const last = list[list.length - 1] as ChatMessage | undefined;
  const sessionError = selectedId !== null ? errors[selectedId] : undefined;
  const modelList = session ? models[session.provider] : undefined;
  const modelOptions: ModelOption[] = [
    ...(modelList?.kind === "ready" ? modelList.models : []),
  ];
  if (session && !modelOptions.some((m) => m.id === session.model))
    modelOptions.unshift({ id: session.model, label: session.model });
  const offers = session ? contextOffers(suggestion, session) : [];

  // Without the list a new session could not be shown, and each click would leave another one.
  const canCreate = !busy && sessions.kind === "ready";
  const newButton = (
    <Button
      size="sm"
      variant="outline"
      className="aria-disabled:opacity-50"
      data-focus-key="new-session"
      aria-disabled={!canCreate}
      onClick={() => {
        if (canCreate) void newSession();
      }}
    >
      <MessageSquarePlus aria-hidden="true" />
      新建对话
    </Button>
  );

  return (
    <div
      ref={rootRef}
      className={
        panel
          ? "flex min-h-0 flex-1 flex-col gap-3"
          : "grid gap-4 lg:grid-cols-[15rem_minmax(0,1fr)]"
      }
      onKeyDown={onKeyDown}
    >
      {panel ? (
        <div className="flex items-center justify-end gap-2">
          {session && (
            <SelectField
              aria-label="会话"
              className="flex-1"
              value={String(session.id)}
              options={sessionList.map((item) => ({
                value: String(item.id),
                label: item.title,
              }))}
              onValueChange={(value) => value && setSelectedId(Number(value))}
            />
          )}
          {newButton}
        </div>
      ) : (
        <Card className="shadow-none lg:h-[max(28rem,calc(100vh-17rem))]">
          <div className="flex items-center justify-between gap-2 px-4">
            <h2 className="text-sm font-medium">会话</h2>
            {newButton}
          </div>
          <div className="max-h-48 min-h-0 flex-1 overflow-y-auto px-2 lg:max-h-none dark:scheme-dark">
            {sessions.kind === "ready" && sessionList.length === 0 && (
              <p className="px-2 text-sm leading-6 text-muted-foreground">
                还没有对话。点击「新建对话」开始。
              </p>
            )}
            <ul className="space-y-1">
              {sessionList.map((item) => (
                <li key={item.id}>
                  {renaming?.id === item.id ? (
                    <form
                      className="flex items-center gap-1 p-1"
                      onSubmit={(event) => {
                        event.preventDefault();
                        void saveRename();
                      }}
                    >
                      <Input
                        autoFocus
                        aria-label="会话名称"
                        maxLength={80}
                        value={renaming.title}
                        onChange={(event) =>
                          setRenaming({
                            id: item.id,
                            title: event.target.value,
                          })
                        }
                        onKeyDown={(event) => {
                          if (event.key === "Escape") {
                            event.stopPropagation();
                            closeRename(item.id);
                          }
                        }}
                      />
                      <Button
                        type="submit"
                        size="icon-sm"
                        variant="ghost"
                        aria-label="保存名称"
                        aria-disabled={busy}
                      >
                        <Check aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        size="icon-sm"
                        variant="ghost"
                        aria-label="取消重命名"
                        onClick={() => closeRename(item.id)}
                      >
                        <X aria-hidden="true" />
                      </Button>
                    </form>
                  ) : deleting === item.id ? (
                    <div
                      role="group"
                      aria-label={`删除「${item.title}」`}
                      className="space-y-2 rounded-md border border-destructive/40 p-2"
                    >
                      <p className="text-sm leading-5">
                        删除「{item.title}」及其全部消息？删除后无法恢复。
                      </p>
                      <div className="flex gap-2">
                        <Button
                          autoFocus
                          size="sm"
                          variant="outline"
                          onClick={() => keepSession(item.id)}
                        >
                          保留
                        </Button>
                        <Button
                          size="sm"
                          variant="destructive"
                          aria-disabled={busy}
                          onClick={() => confirmDelete(item.id)}
                        >
                          删除
                        </Button>
                      </div>
                    </div>
                  ) : (
                    <div
                      className={`group flex items-center gap-1 rounded-md pr-1 ${
                        item.id === selectedId
                          ? "bg-secondary"
                          : "hover:bg-accent"
                      }`}
                    >
                      <button
                        type="button"
                        aria-current={
                          item.id === selectedId ? "true" : undefined
                        }
                        className="min-w-0 flex-1 rounded-md px-2 py-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
                        onClick={() => setSelectedId(item.id)}
                      >
                        <span className="block truncate text-sm">
                          {item.title}
                        </span>
                        <span className="block truncate text-xs text-muted-foreground">
                          {time(item.updatedAt)}
                        </span>
                      </button>
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        aria-label={`重命名「${item.title}」`}
                        data-focus-key={`rename-${item.id}`}
                        onClick={() =>
                          setRenaming({ id: item.id, title: item.title })
                        }
                      >
                        <Pencil aria-hidden="true" />
                      </Button>
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        aria-label={`删除「${item.title}」`}
                        data-focus-key={`delete-${item.id}`}
                        disabled={pending?.sessionId === item.id}
                        onClick={() => setDeleting(item.id)}
                      >
                        <Trash2 aria-hidden="true" />
                      </Button>
                    </div>
                  )}
                </li>
              ))}
            </ul>
          </div>
        </Card>
      )}

      <Card
        className={`shadow-none ${panel ? "min-h-0 flex-1" : "h-[max(28rem,calc(100vh-17rem))]"}`}
        style={{ "--card-spacing": "0px" } as CSSProperties}
      >
        {sessions.kind !== "ready" ? (
          // At the top, so that a small window shows the reason and the button without scrolling.
          <div className="space-y-2 p-4">
            {sessions.kind === "loading" ? (
              <p role="status" className="text-sm text-muted-foreground">
                正在读取会话…
              </p>
            ) : (
              <>
                <p role="alert" className="text-sm leading-6 text-destructive">
                  读取会话失败：{sessions.message}
                </p>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void refreshSessions()}
                >
                  重试
                </Button>
              </>
            )}
          </div>
        ) : !session ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
            <Bot className="size-8 text-muted-foreground" aria-hidden="true" />
            <p className="max-w-sm text-sm leading-6 text-muted-foreground">
              新建一个对话，就可以向模型提问、改写邮件或解释术语。默认只发送你在这里输入的内容和本会话的历史。
            </p>
            {actionError && (
              <p role="alert" className="text-sm text-destructive">
                {actionError}
              </p>
            )}
          </div>
        ) : (
          <>
            <div className="flex flex-wrap items-center gap-2 border-b p-3">
              {!panel && (
                <h2 className="min-w-0 flex-1 basis-40 truncate font-medium">
                  {session.title}
                </h2>
              )}
              <SelectField
                aria-label="模型服务"
                className={
                  panel ? "flex-1 basis-32" : "w-auto min-w-36 flex-none"
                }
                value={session.provider}
                disabled={locked}
                options={providers.map((provider) => ({
                  value: provider,
                  label: usable.includes(provider)
                    ? providerLabels[provider]
                    : `${providerLabels[provider]}（未配置）`,
                  disabled: !usable.includes(provider),
                }))}
                onValueChange={(value) =>
                  value && void changeProvider(value as AiProvider)
                }
              />
              <SelectField
                aria-label="模型"
                className={
                  panel
                    ? "flex-1 basis-32"
                    : "w-auto min-w-44 flex-none basis-48"
                }
                value={session.model}
                disabled={locked}
                options={modelOptions.map((m) => ({
                  value: m.id,
                  label: m.label,
                }))}
                onValueChange={(value) =>
                  value &&
                  value !== session.model &&
                  void changeModel({ provider: session.provider, model: value })
                }
              />
              {modelList?.kind === "loading" && (
                <span role="status" className="text-xs text-muted-foreground">
                  正在获取模型列表…
                </span>
              )}
              {modelList?.kind === "error" && (
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => void loadModels(session.provider)}
                >
                  <RefreshCw aria-hidden="true" />
                  重新获取模型列表
                </Button>
              )}
            </div>
            {modelList?.kind === "error" && (
              <p role="alert" className="px-3 pt-2 text-xs text-destructive">
                获取模型列表失败：{modelList.message}
              </p>
            )}

            <div
              ref={scrollRef}
              className="min-h-32 flex-1 space-y-4 overflow-y-auto p-3 dark:scheme-dark"
              onScroll={({ currentTarget: area }) => {
                atEnd.current =
                  area.scrollHeight - area.scrollTop - area.clientHeight < 4;
              }}
            >
              <div
                role="log"
                aria-label="对话消息"
                aria-busy={running}
                className="space-y-4"
              >
                {messages.kind === "loading" && (
                  <p role="status" className="text-sm text-muted-foreground">
                    正在读取消息…
                  </p>
                )}
                {messages.kind === "error" && (
                  <div className="space-y-2">
                    <p role="alert" className="text-sm text-destructive">
                      读取消息失败：{messages.message}
                    </p>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void refreshMessages(session.id)}
                    >
                      重试
                    </Button>
                  </div>
                )}
                {messages.kind === "ready" &&
                  list.length === 0 &&
                  !shownPending && (
                    <p className="text-sm leading-6 text-muted-foreground">
                      在下方输入第一条消息。对话记录只保存在本机，不会同步。
                    </p>
                  )}
                {list.map((message) => (
                  <MessageItem
                    key={message.id}
                    message={message}
                    copied={copied === message.id}
                    attached={
                      attached?.messageIds.includes(message.id) ?? false
                    }
                    onCopy={() => void copy(message)}
                    onRegenerate={
                      message === last &&
                      message.role === "assistant" &&
                      !locked &&
                      !missing
                        ? regenerate
                        : undefined
                    }
                    onAttach={
                      running
                        ? undefined
                        : (opener) => {
                            attachOpener.current = opener;
                            setAttaching(message.id);
                          }
                    }
                  />
                ))}
                {shownPending?.user !== null && shownPending && (
                  <div className="ml-auto max-w-[85%] rounded-lg bg-secondary px-3 py-2 text-sm leading-6 break-words whitespace-pre-wrap">
                    {shownPending.user}
                  </div>
                )}
                {shownPending && (
                  <div className="space-y-1">
                    <p className="text-xs text-muted-foreground">
                      {providerLabels[session.provider]} · {session.model}
                    </p>
                    {shownPending.text && (
                      <div className="text-sm leading-6 break-words whitespace-pre-wrap">
                        {shownPending.text}
                      </div>
                    )}
                  </div>
                )}
              </div>
              {background && !running && (
                <div
                  role="status"
                  className="flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm"
                >
                  <span className="min-w-0 flex-1">
                    之前的一条回复仍在后台生成，完成后才能发送新消息。
                  </span>
                  <Button size="sm" variant="outline" onClick={stop}>
                    <Square aria-hidden="true" />
                    停止
                  </Button>
                </div>
              )}
              {sessionError && (
                <div
                  role="alert"
                  className="flex flex-wrap items-center gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm text-destructive"
                >
                  <span className="min-w-0 flex-1">{sessionError.message}</span>
                  {sessionError.retry && last && !locked && !missing && (
                    <Button size="sm" variant="outline" onClick={regenerate}>
                      <RefreshCw aria-hidden="true" />
                      {last.role === "user" ? "重试" : "重新生成"}
                    </Button>
                  )}
                </div>
              )}
              {actionError && (
                <p
                  role="alert"
                  className="rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm text-destructive"
                >
                  {actionError}
                </p>
              )}
              {attached && attached.sessionId === session.id && (
                <div className="flex items-start gap-1 rounded-md border py-1 pr-1 pl-3 text-sm">
                  <p role="status" className="min-w-0 flex-1 py-1 leading-6">
                    已附到任务「{attached.to}
                    」。可在任务看板该任务的「已附对话」里查看或撤回。
                  </p>
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    aria-label="关闭提示"
                    onClick={() => {
                      setAttached(undefined);
                      inputRef.current?.focus();
                    }}
                  >
                    <X aria-hidden="true" />
                  </Button>
                </div>
              )}
            </div>

            {/* Always there, and outside the busy log: a screen reader may hold back what a busy
                region says, and may miss a region that appears together with its text. */}
            <div aria-live="polite" className="shrink-0">
              {shownPending && (
                <div className="space-y-1 border-t p-3 text-xs text-muted-foreground">
                  {shownPending.tools.length > 0 && (
                    // Reversed, so it rests on the latest entry.
                    <div className="flex max-h-10 flex-col-reverse overflow-y-auto dark:scheme-dark">
                      <ul aria-label="工具执行状态" className="leading-5">
                        {shownPending.tools.map((tool, index) => (
                          <li key={index}>{toolText(tool)}</li>
                        ))}
                      </ul>
                    </div>
                  )}
                  <p className="flex items-center gap-2">
                    <LoaderCircle
                      className="size-3.5 animate-spin motion-reduce:animate-none"
                      aria-hidden="true"
                    />
                    正在生成…按 Esc 停止
                    {session.taskId && "。数字在生成完成后核对出处"}
                  </p>
                </div>
              )}
            </div>

            {/* The first to give way in a low window: it scrolls, the messages keep their room. */}
            <div className="min-h-0 space-y-2 overflow-y-auto border-t p-3 dark:scheme-dark">
              {(session.taskId || offers.length > 0) && (
                <div
                  className={`flex items-center gap-2 ${session.taskId && !missing ? "" : "flex-wrap"}`}
                >
                  {session.taskId && (
                    <span
                      className={`flex min-w-0 items-center gap-1 rounded-md pl-2 text-xs ${
                        missing
                          ? "border border-destructive/40 bg-destructive/5 text-destructive"
                          : "bg-secondary"
                      }`}
                    >
                      <span
                        role={missing ? "alert" : undefined}
                        title={missing ? undefined : contextName(session)}
                        className={`min-w-0 py-1 ${missing ? "wrap-anywhere" : "truncate"}`}
                      >
                        {missing
                          ? "附带的资料已失效，请重新选择或移除"
                          : `已附带${contextName(session)}`}
                      </span>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        className="aria-disabled:opacity-50"
                        aria-label="移除附带的资料"
                        aria-disabled={locked}
                        onClick={() => changeContext(null)}
                      >
                        <X aria-hidden="true" />
                      </Button>
                    </span>
                  )}
                  {offers.map((offer) => (
                    <Button
                      key={offer.candidateId ?? offer.taskId}
                      size="xs"
                      variant="outline"
                      className="max-w-full min-w-30 shrink-9 aria-disabled:opacity-50"
                      aria-disabled={locked}
                      onClick={() => changeContext(offer)}
                    >
                      <Paperclip aria-hidden="true" />
                      <span className="truncate" title={contextName(offer)}>
                        附带当前{contextName(offer)}
                      </span>
                    </Button>
                  ))}
                </div>
              )}
              <div className="flex items-end gap-2">
                <Textarea
                  ref={inputRef}
                  data-focus-key="message"
                  aria-label="消息"
                  aria-describedby={disclosureId}
                  rows={2}
                  className="max-h-48 min-h-16 resize-none"
                  placeholder="输入消息，Enter 发送，Shift+Enter 换行"
                  value={draft}
                  onChange={(event) =>
                    setDraftFor(session.id, event.target.value)
                  }
                  onKeyDown={onComposerKey}
                />
                {/* One element for both actions keeps keyboard focus when it switches. */}
                <Button
                  variant={shownPending ? "outline" : "default"}
                  className="h-10 aria-disabled:cursor-not-allowed aria-disabled:opacity-50"
                  aria-disabled={
                    !shownPending && (missing || locked || !draft.trim())
                  }
                  onClick={shownPending ? stop : send}
                >
                  {shownPending ? (
                    <Square aria-hidden="true" />
                  ) : (
                    <Send aria-hidden="true" />
                  )}
                  {shownPending ? "停止" : "发送"}
                </Button>
              </div>
              <p id={disclosureId} className="text-xs text-muted-foreground">
                {disclosure(session, messages)}
              </p>
              <p className="text-xs text-muted-foreground">
                费用按你在设置页填写的单价估算，未计缓存优惠，以厂商账单为准。
              </p>
            </div>
          </>
        )}
      </Card>
      {session && attaching !== null && (
        <AttachDialog
          session={session}
          messages={list}
          replyId={attaching}
          taskId={session.taskId ?? suggestion?.taskId ?? null}
          returnFocus={attachOpener}
          onClose={() => setAttaching(null)}
          onAttached={(to, messageIds) => {
            setAttached({ sessionId: session.id, messageIds, to });
            setAttaching(null);
          }}
        />
      )}
    </div>
  );
}

function MessageItem({
  message,
  copied,
  attached,
  onCopy,
  onRegenerate,
  onAttach,
}: {
  message: ChatMessage;
  copied: boolean;
  attached: boolean;
  onCopy: () => void;
  onRegenerate?: () => void;
  onAttach?: (opener: HTMLElement) => void;
}) {
  if (message.role === "user")
    return (
      <div className="ml-auto max-w-[85%] rounded-lg bg-secondary px-3 py-2 text-sm leading-6 break-words whitespace-pre-wrap">
        {message.content}
      </div>
    );
  return (
    <article className="space-y-1" aria-label="模型回复">
      <CitedText content={message.content} citations={message.citations} />
      {message.tools.length > 0 && (
        <p className="text-xs leading-5 text-muted-foreground">
          平台工具：
          {message.tools
            .map(({ tool, ok, errorCode }) =>
              toolText({
                name: tool,
                state: ok ? "done" : "failed",
                code: errorCode,
              }),
            )
            .join("、")}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        {message.status === "interrupted" && (
          <Badge variant="outline">已中断</Badge>
        )}
        {message.status === "truncated" && (
          <Badge variant="outline">已达输出上限</Badge>
        )}
        <span>
          {message.provider ? providerLabels[message.provider] : "未知服务"} ·{" "}
          {message.model ?? "未知模型"}
        </span>
        <span>{time(message.createdAt)}</span>
        <span>
          输入 {tokens(message.inputTokens)} · 输出{" "}
          {tokens(message.outputTokens)} tokens
        </span>
        <span>{costText(message)}</span>
        <span className="flex gap-1">
          {message.content && (
            <Button
              size="xs"
              variant="ghost"
              aria-label={copied ? "已复制" : "复制回复"}
              onClick={onCopy}
            >
              {copied ? (
                <Check aria-hidden="true" />
              ) : (
                <Copy aria-hidden="true" />
              )}
              {copied ? "已复制" : "复制"}
            </Button>
          )}
          {onRegenerate && (
            <Button size="xs" variant="ghost" onClick={onRegenerate}>
              <RefreshCw aria-hidden="true" />
              重新生成
            </Button>
          )}
          {onAttach && message.content && (
            <Button
              size="xs"
              variant="ghost"
              onClick={(event) => {
                event.currentTarget.focus();
                onAttach(event.currentTarget);
              }}
            >
              <Paperclip aria-hidden="true" />
              {attached ? "已附到任务" : "附到任务"}
            </Button>
          )}
        </span>
      </div>
    </article>
  );
}
