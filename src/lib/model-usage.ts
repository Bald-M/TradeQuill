import { invoke, isTauri } from "@tauri-apps/api/core";
import type { ModelChoice } from "@/lib/chat";

// 金额和单价都是平台给出的美元十进制字符串，界面只显示，不换算、不求和。
export interface ModelPolicy {
  /** null 表示未设上限。 */
  monthlyCap: string | null;
  revision: number;
}

/** 一个模型本月的请求与已结算费用。 */
export interface ModelUsageRow extends ModelChoice {
  requests: number;
  /** 只加已收到的部分；一次都没有收到时为 null，不能当作 0。 */
  inputTokens: number | null;
  outputTokens: number | null;
  /** 没有收到完整用量的请求数，不论有没有单价。进行中的不算。 */
  missingUsageCount: number;
  used: string;
  /** 有单价但用量待核实的请求数，按预留金额计入。 */
  unknownCount: number;
  /** 发送时没有单价的请求数，费用未知。 */
  unpricedCount: number;
}

/** 一条带生效期的单价，单位是美元 / 百万 tokens。 */
export interface ModelPrice extends ModelChoice {
  id: string;
  version: number;
  input: string;
  output: string;
  effectiveFrom: string;
  /** 不含这一天；null 表示长期有效。 */
  effectiveTo: string | null;
  /** 按本机今天的日期判断。 */
  status: "active" | "upcoming" | "expired";
}

export interface ModelUsage {
  policy: ModelPolicy;
  /** 本机日历月，YYYY-MM。 */
  month: string;
  used: string;
  /** 请求进行中或用量待核实的预留金额。 */
  pending: string;
  /** 上限减去已用和预留，最小为 0；null 表示未设上限。 */
  remaining: string | null;
  /** 剩余额度不够用设置里所选的模型再发一次对话或生成，至少要预留 `minimum`；够用或无法判断时为 null。 */
  shortfall: (ModelChoice & { minimum: string }) | null;
  unknownCount: number;
  unpricedCount: number;
  byModel: ModelUsageRow[];
  prices: ModelPrice[];
}

/** 一次模型请求。金额没有值时为 null，不能当作 0。 */
export interface ModelRequest extends ModelChoice {
  id: string;
  /** UTC 时刻，ISO 8601。 */
  startedAt: string;
  purpose: "chat" | "task" | "quote" | "generation" | "test";
  /** 服务返回的模型，可能与所选的不同。 */
  reportedModel: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  /** 发送前预留的最高可能费用。发送时没有单价则为 null。 */
  estimatedUsd: string | null;
  /** 收到用量后结算的费用。 */
  costUsd: string | null;
  /** 依次为进行中、已收到用量、没有收到用量（含 15 分钟仍没有结果的）、未计费。 */
  status: "pending" | "settled" | "unknown" | "released";
}

export interface ModelRequestPage {
  entries: ModelRequest[];
  total: number;
  page: number;
  pageSize: number;
}

export interface ModelPriceInput extends ModelChoice {
  input: string;
  output: string;
  effectiveFrom: string;
}

export async function getModelUsage(): Promise<ModelUsage> {
  if (!isTauri())
    throw new Error("当前为界面预览，请启动桌面应用以查看模型用量。");
  return invoke<ModelUsage>("model_usage");
}

/** 全部模型请求，新的在前。页码从 1 开始，每页条数由平台决定。 */
export function listModelRequests(page: number): Promise<ModelRequestPage> {
  return invoke<ModelRequestPage>("list_model_requests", { page });
}

export function saveModelPolicy(input: ModelPolicy): Promise<ModelUsage> {
  return invoke<ModelUsage>("save_model_policy", { input });
}

export function saveModelPrice(input: ModelPriceInput): Promise<ModelUsage> {
  return invoke<ModelUsage>("save_model_price", { input });
}
