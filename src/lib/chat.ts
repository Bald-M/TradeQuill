import { Channel, invoke } from "@tauri-apps/api/core";
import type { AiProvider } from "@/lib/ai";

export interface ModelChoice {
  provider: AiProvider;
  model: string;
}

/** A selection task, optionally narrowed to one candidate, whose platform records a chat may read. */
export interface ChatContext {
  taskId: string;
  taskTitle: string;
  candidateId: string | null;
  candidateAsin: string | null;
  candidateTitle: string | null;
}
export function taskContext(taskId: string, taskTitle: string): ChatContext {
  return {
    taskId,
    taskTitle,
    candidateId: null,
    candidateAsin: null,
    candidateTitle: null,
  };
}

export interface ChatSession extends ModelChoice {
  id: number;
  title: string;
  /** Attached task and candidate; all null when nothing is attached. */
  taskId: string | null;
  taskTitle: string | null;
  candidateId: string | null;
  candidateAsin: string | null;
  candidateTitle: string | null;
  /** The attached record is gone: nothing can be sent until it is replaced or removed. */
  contextMissing: boolean;
  createdAt: string;
  updatedAt: string;
}

/** The scope shown when the user pressed send, also checked by Rust before saving. */
export type ReplyChoice = ModelChoice &
  Pick<ChatSession, "taskId" | "candidateId">;

export type ChatStatus = "complete" | "interrupted" | "truncated";

export type CitationSource =
  | { kind: "evidence"; id: string }
  | { kind: "calculation"; id: string }
  | {
      kind: "parameter";
      id: string;
      version: number;
      table: string;
      key: string;
    }
  /** Computed on the spot and not stored; the citation's `tool` and `at` say by what and when. */
  | { kind: "tool" };

/** A number in a reply, checked by the platform. Offsets are UTF-16, `end` exclusive. */
export interface Citation {
  start: number;
  end: number;
  text: string;
  state: "sourced" | "user" | "unverified";
  /** Present only when `state` is "sourced". */
  source: CitationSource | null;
  tool: string | null;
  at: string | null;
  /** The platform's own number, before the reply rounded it. */
  value?: string | null;
  unit?: string | null;
  /** Where it stands, in words. Missing when unknown, as in replies stored before this was kept. */
  place?: string | null;
  /** Other platform numbers that match as well. The platform keeps at most 9. */
  others?: { value: string; unit: string | null; place: string }[];
}

export interface ChatToolCall {
  tool: string;
  ok: boolean;
  errorCode: string | null;
}

export interface ChatMessage {
  id: number;
  sessionId: number;
  role: "user" | "assistant";
  content: string;
  status: ChatStatus;
  provider: AiProvider | null;
  model: string | null;
  reportedModel: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  /**
   * Estimate in USD from this device's ledger. Null: no price was entered.
   * Absent: the ledger has no entry, or the vendor returned no usage.
   */
  costUsd?: string | null;
  /** Empty without an attached task: numbers are checked only against platform records. */
  citations: Citation[];
  tools: ChatToolCall[];
  createdAt: string;
}

/** Platform tools a chat may use, as a verb phrase: "正在…", "…完成" or "…失败". */
export const toolLabels: Record<string, string> = {
  rules_get: "读取筛选规则",
  rules_evaluate: "按规则判断",
  cache_lookup: "查找已有数据",
  quote_get: "读取货代报价",
  cost_estimate: "试算成本",
  data_query: "查询任务数据",
  metrics_summary: "汇总指标",
};

export type ToolState = "running" | "done" | "failed";
export type ChatEvent =
  | { kind: "text"; text: string }
  | { kind: "tool"; name: string; state: ToolState; code?: string };

/** Once the user's message is stored, failures arrive here, with any partial reply saved. */
export interface SendResult {
  message: ChatMessage | null;
  error: string | null;
}

/** A copy of chosen messages stored with a task; later changes to the chat do not reach it. */
export interface TaskConversation {
  id: string;
  taskId: string;
  title: string;
  messages: AttachedMessage[];
  version: number;
  updatedBy: string;
  updatedAt: string;
  createdAt: string;
}

export interface TaskConversationPage {
  entries: TaskConversation[];
  page: number;
  pageSize: number;
  total: number;
}
export type AttachedMessage = Pick<
  ChatMessage,
  | "role"
  | "content"
  | "status"
  | "provider"
  | "model"
  | "createdAt"
  | "citations"
>;

export function listChatSessions(): Promise<ChatSession[]> {
  return invoke<ChatSession[]>("list_chat_sessions");
}

export function createChatSession(choice: ModelChoice): Promise<ChatSession> {
  return invoke<ChatSession>("create_chat_session", { choice });
}

export function renameChatSession(
  id: number,
  title: string,
): Promise<ChatSession> {
  return invoke<ChatSession>("rename_chat_session", { id, title });
}

export function deleteChatSession(id: number): Promise<void> {
  return invoke("delete_chat_session", { id });
}

export function setChatSessionModel(
  id: number,
  choice: ModelChoice,
): Promise<ChatSession> {
  return invoke<ChatSession>("set_chat_session_model", { id, choice });
}

export function listChatMessages(sessionId: number): Promise<ChatMessage[]> {
  return invoke<ChatMessage[]>("list_chat_messages", { sessionId });
}

function eventChannel(onEvent: (event: ChatEvent) => void) {
  const channel = new Channel<ChatEvent>();
  channel.onmessage = onEvent;
  return channel;
}

/** Rejects only when nothing was stored or sent. */
export function sendChatMessage(
  sessionId: number,
  content: string,
  choice: ReplyChoice,
  onEvent: (event: ChatEvent) => void,
): Promise<SendResult> {
  return invoke<SendResult>("send_chat_message", {
    input: { sessionId, content, choice },
    onEvent: eventChannel(onEvent),
  });
}

/** Replaces the last reply, or answers a message whose reply failed. */
export function regenerateChatReply(
  sessionId: number,
  choice: ReplyChoice,
  onEvent: (event: ChatEvent) => void,
): Promise<SendResult> {
  return invoke<SendResult>("regenerate_chat_reply", {
    input: { sessionId, choice },
    onEvent: eventChannel(onEvent),
  });
}

export function stopChatReply(): Promise<boolean> {
  return invoke<boolean>("stop_chat_reply");
}

export function chatReplyRunning(): Promise<boolean> {
  return invoke<boolean>("chat_reply_running");
}

/** Applies to later messages only; two nulls remove what was attached. */
export function setChatContext(
  sessionId: number,
  taskId: string | null,
  candidateId: string | null,
): Promise<ChatSession> {
  return invoke<ChatSession>("set_chat_context", {
    sessionId,
    taskId,
    candidateId,
  });
}

/** Writes to the team's records, so call it only after the user confirmed the preview. */
export function attachChat(
  sessionId: number,
  taskId: string,
  messageIds: number[],
  sessionTitle: string,
): Promise<TaskConversation> {
  return invoke<TaskConversation>("attach_chat", {
    sessionId,
    taskId,
    messageIds,
    sessionTitle,
    confirmed: true,
  });
}

/** Newest first; `page` starts at 1. Past the last page `entries` is empty and `total` still holds. */
export function listTaskConversations(
  taskId: string,
  page: number,
): Promise<TaskConversationPage> {
  return invoke<TaskConversationPage>("list_task_conversations", {
    taskId,
    page,
  });
}

export function detachTaskConversation(
  id: string,
  version: number,
): Promise<void> {
  return invoke("detach_task_conversation", { id, version });
}
