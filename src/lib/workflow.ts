import { invoke } from "@tauri-apps/api/core";
import type { ExceptionKind, Hold } from "@/lib/amazon-ops";

/** 事件与流程任务（#168）。规则、阻塞原因和是否重复都由平台判断，这里只显示。 */
export type EventSource =
  "schedule" | "externalMessage" | "manual" | "upstreamCompleted";

export const eventSourceLabels: Record<EventSource, string> = {
  schedule: "定时",
  externalMessage: "外部消息",
  manual: "人工操作",
  upstreamCompleted: "上游完成",
};

export const scopeLabels = { store: "店铺", launchPool: "上新池" };

/** 未收录的事件类型和对象类型直接显示原编码。 */
export const eventTypeLabels: Record<string, string> = {
  "supplier.checkDue": "厂家批次到期核对",
  "supplier.batchReceived": "收到厂家批次",
  "product.finalized": "商品定款",
};
export const objectLabels: Record<string, string> = {
  supplierBatch: "厂家批次",
  product: "商品",
};

export interface FlowEvent {
  id: string;
  source: EventSource;
  /** 计划时点、消息编号或操作编号；上游完成时为已完成任务的编号。 */
  sourceKey: string;
  eventType: string;
  occurredAt: string;
  receivedAt: string;
  /** pending：事件已保存，任务还没有生成。 */
  status: "pending" | "processed";
  causeTaskId: string | null;
  created: string[];
  existing: string[];
}

export interface FlowTask {
  id: string;
  step: string;
  label: string;
  eventId: string;
  status: "pending" | "done";
  hold: Hold | null;
  exception: ExceptionKind | null;
  holdNote: string | null;
  assignee: string | null;
  version: number;
  updatedBy: string;
  updatedAt: string;
}

export interface Blocker {
  step: string;
  label: string;
  state: "missing" | "waiting" | "paused" | "cancelled" | "failed";
  taskId: string | null;
  reason: string;
}

/** 同一店铺或上新池、同一对象版本、同一规则版本的一条任务链。 */
export interface Flow {
  scope: { kind: keyof typeof scopeLabels; id: string };
  object: { kind: string; id: string; version: string };
  ruleVersion: number;
  synthetic: boolean;
  events: FlowEvent[];
  tasks: FlowTask[];
  joins: { step: string; label: string; blockers: Blocker[] }[];
}

export interface FlowPage {
  entries: Flow[];
  total: number;
  /** 全部未完成事件数，不限于当前页。 */
  pendingEvents: number;
  page: number;
  pageSize: number;
}

export interface Receipt {
  eventId: string;
  duplicate: boolean;
  /** 事件已保存，但任务还没有生成。 */
  pending: boolean;
  created: string[];
  existing: string[];
}

export interface SampleInput {
  sample: EventSource;
  /** 只有人工操作样例可以选店铺。 */
  storeId: string | null;
  objectVersion: string;
}

export function listFlows(page: number): Promise<FlowPage> {
  return invoke<FlowPage>("list_ops_flows", { page });
}

export function completeFlowTask(
  task: Pick<FlowTask, "id" | "version">,
): Promise<Receipt> {
  return invoke<Receipt>("complete_ops_flow_task", {
    id: task.id,
    version: task.version,
  });
}

export function failFlowTask(
  task: Pick<FlowTask, "id" | "version">,
  reason: ExceptionKind,
  note: string,
): Promise<unknown> {
  return invoke("fail_ops_flow_task", {
    id: task.id,
    version: task.version,
    reason,
    note,
  });
}

export function resumeEvents(): Promise<{
  processed: number;
  remaining: number;
}> {
  return invoke("resume_ops_events");
}

export function replaySample(input: SampleInput): Promise<Receipt> {
  return invoke<Receipt>("replay_ops_event_sample", { input });
}
