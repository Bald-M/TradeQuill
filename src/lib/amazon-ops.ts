import { invoke } from "@tauri-apps/api/core";
import type { FirstBatchBrief } from "./first-batch";

/** 选品看板状态列（需求-01 第 4.2 节），顺序即看板列顺序。 */
export const STAGES = [
  ["pending", "待领取"],
  ["screening", "初筛中"],
  ["pricing", "待补价"],
  ["shortlisted", "简化表完成"],
  ["reporting", "报告生成中"],
  ["reviewing", "待评审"],
  ["kept", "已留"],
  ["dropped", "已砍"],
  ["undecided", "待定"],
  ["vetting", "排雷中"],
  ["finalized", "定款"],
] as const;

export type Stage = (typeof STAGES)[number][0];
export type Hold = "paused" | "cancelled" | "exception";
export type ExceptionKind =
  "sourceError" | "quotaExhausted" | "dataMissing" | "rateExpired";
export type Source = "category" | "keyword" | "asin";

export const stageLabels = Object.fromEntries(STAGES) as Record<Stage, string>;

export const exceptionLabels: Record<ExceptionKind, string> = {
  sourceError: "数据源报错",
  quotaExhausted: "次数不足",
  dataMissing: "数据缺失",
  rateExpired: "费率过期",
};

export const sourceLabels: Record<Source, string> = {
  category: "类目节点",
  keyword: "关键词",
  asin: "竞品 ASIN",
};

export interface SelectionInput {
  source: Source;
  value: string;
}

export interface BoardCard {
  id: string;
  title: string;
  input: SelectionInput;
  status: Stage;
  hold: Hold | null;
  exception: ExceptionKind | null;
  holdNote: string | null;
  assignee: string | null;
  agent: string | null;
  version: number;
  updatedBy: string;
  updatedAt: string;
  candidates: number;
  p2Pending: number;
}

export type QuotaEstimate =
  | {
      kind: "ready";
      units: string;
      paramId: string;
      paramVersion: number;
      effectiveFrom: string;
    }
  | { kind: "unavailable"; reason: string };

export type TaskAction =
  | { action: "assign"; assignee: string | null; agent: string | null }
  | { action: "pause" }
  | { action: "resume" }
  | { action: "cancel" }
  | { action: "rerun" }
  | { action: "resolveException" };

export interface NewSelectionTask {
  input: SelectionInput;
  assignee: string | null;
  agent: string | null;
}

export function listBoard(): Promise<BoardCard[]> {
  return invoke<BoardCard[]>("list_ops_board");
}

export function estimateQuota(source: Source): Promise<QuotaEstimate> {
  return invoke<QuotaEstimate>("estimate_ops_task_quota", { source });
}

export function createSelectionTask(task: NewSelectionTask): Promise<unknown> {
  return invoke("create_ops_task", {
    input: {
      module: "selection",
      input: task.input,
      assignee: task.assignee,
      agent: task.agent,
    },
  });
}

export function actOnTask(
  card: Pick<BoardCard, "id" | "version">,
  action: TaskAction,
): Promise<unknown> {
  return invoke("update_ops_task", {
    input: { id: card.id, version: card.version, ...action },
  });
}

/** 操作人编号转成界面文字；#71 团队登录前本机操作人记为 human:local。 */
export function actorLabel(actor: string) {
  if (actor === "human:local") return "本机";
  if (actor === "platform") return "平台";
  return actor.replace(/^agent:/, "Agent ").replace(/^human:/, "");
}

export function errorText(error: unknown) {
  return typeof error === "string"
    ? error
    : error &&
        typeof error === "object" &&
        "message" in error &&
        typeof error.message === "string"
      ? error.message
      : "操作失败，请重试。";
}

/** 选品简化表（需求-01 F2，#67）。 */
export type RuleStatus =
  | "pass"
  | "review"
  | "pending"
  | "exclude"
  | "missing"
  | "error"
  | "unavailable"
  | "notApplicable";

export type RuleKey =
  "market" | "concentration" | "cpc" | "amazonRetail" | "risk" | "finance";

export const ruleLabels: Record<RuleKey, string> = {
  market: "市场分层",
  concentration: "垄断系数",
  cpc: "CPC",
  amazonRetail: "Amazon 自营",
  risk: "风险分级（P0/P1）",
  finance: "微小市场财务",
};

export interface ParamRefView {
  id: string;
  version: number;
  table: string;
  key: string;
  effectiveFrom: string;
  effectiveTo: string | null;
}

/** 参数表的一个版本。列表包含全部历史版本。 */
export interface ParamVersion extends ParamRefView {
  status: "draft" | "pending" | "active" | "voided";
  enteredBy: string;
  confirmedBy: string | null;
  confirmedAt: string | null;
}

export interface LineView {
  item: string;
  value: string;
  unit: string;
  params: ParamRefView[];
}

export interface RuleOverride {
  id: string;
  rule: RuleKey;
  reason: string;
  /** 放行时看到的门槛明细；风险门槛为放行的风险行 id。 */
  released: unknown;
  /** 数据或规则已变化，放行不再生效，须撤销后重新判断。 */
  stale: boolean;
  version: number;
  updatedBy: string;
  updatedAt: string;
}

interface Share {
  ratio: string;
  band: string;
}
interface RuleDetails {
  market: { tier: string; top100Units: string; targetUnits: string };
  concentration: { listing: Share; brand: Share; seller: Share };
  cpc: {
    price: string;
    cpc: string;
    cpcMultiple: string;
    multiplier: string;
    withinPrice: boolean;
    lowPriceCapApplies: boolean;
  };
  amazonRetail: { retailInTop5: string };
  risk: unknown;
  finance: {
    workflowGross: string;
    workflowNet: string;
    breakEvenGross: string;
    breakEvenNet: string;
    paybackDays: string;
    investmentCny: string;
  };
}

export interface RuleCell<Details = unknown> {
  status: RuleStatus;
  details: Details | null;
  reasons: string[];
  missing: string[];
  lines: LineView[];
  inputs: string[];
  /** 平台提供的当前判定依据，放行时原样回传，避免覆盖已变化的数据。 */
  reviewKey: string;
  override: RuleOverride | null;
}

export interface Metric {
  id: string;
  name: string;
  value: string;
  unit: string;
  evidenceId: string | null;
  calculationId: string | null;
  updatedBy: string;
  updatedAt: string;
}

export type CheckCode =
  | "essential"
  | "lowPrice"
  | "niche"
  | "lightSmall"
  | "singleFunction"
  | "imagination";

export const CHECKS: [CheckCode, string][] = [
  ["essential", "刚需"],
  ["lowPrice", "低价"],
  ["niche", "偏冷门"],
  ["lightSmall", "轻小"],
  ["singleFunction", "功能单一"],
  ["imagination", "想象空间"],
];

export interface Check {
  id: string;
  code: CheckCode;
  passed: boolean;
  reason: string;
  updatedBy: string;
  updatedAt: string;
}

export type P2Decision = "exclude" | "continueWithConditions" | "needMoreInfo";

export interface RiskView {
  id: string;
  label: string;
  code: string;
  level: "P0" | "P1" | "P2" | "P3" | null;
  decision: "undecided" | "release" | P2Decision;
  status: "pass" | "review" | "pending" | "exclude" | null;
  note: string | null;
  evidenceId: string;
  suggestionId: string | null;
  decidedReason: string | null;
  version: number;
  updatedBy: string;
  updatedAt: string;
}

export interface ShortlistOptions {
  channel: string | null;
  dailySales: string | null;
}

interface Money {
  amount: string;
  currency: "USD" | "CNY";
  equivalent?: { amount: string; currency: "USD" | "CNY" } | null;
}

export interface SeasonValues {
  sizeTier: string;
  freight: Money;
  fulfillment: Money;
  storage: Money;
  months: { month: string; total: Money }[];
  duty: Money;
  landed: Money;
  grossMargin: string;
  roi: string;
  cashTied: Money;
  purchaseCeiling: Money;
}

export interface CostSide {
  status: "ready" | "expired" | "unavailable";
  message: string | null;
  lines: LineView[];
  values: SeasonValues | null;
}

export interface CostPreview extends ShortlistOptions {
  plannedSeason: "offPeak" | "peak" | null;
  warnings: string[];
  offPeak: CostSide;
  peak: CostSide;
}

export interface ShortlistRow {
  id: string;
  asin: string;
  marketplace: string;
  title: string;
  product: {
    titleZh: string | null;
    titleEn: string | null;
    category: string | null;
    notes: string | null;
    image: string | null;
    offerUrl: string | null;
  };
  cost: CostPreview;
  metrics: Record<string, Metric>;
  checks: Check[];
  risks: RiskView[];
  rules: { [K in RuleKey]: RuleCell<RuleDetails[K]> };
  conclusion: {
    status: "pass" | "review" | "pending" | "exclude";
    reasons: string[];
  };
  /** 最近一次由人保存的首批方案，没有时为空。 */
  firstBatch: FirstBatchBrief | null;
}

export interface LegacyP2 {
  id: string;
  version: number;
  inconsistent: boolean;
  candidateId: string | null;
  label: string;
  evidenceId: string | null;
  decision: P2Decision | null;
  reason: string | null;
}

export interface ShortlistView {
  taskId: string;
  asOf: string;
  channels: string[];
  rulesUnavailable: string[];
  canLoadDefaults: boolean;
  legacyP2: LegacyP2[];
  rows: ShortlistRow[];
}

export interface Evidence {
  id: string;
  source: string;
  tool: string;
  fetchedAt: string;
  device: string;
  requestedBy: string;
  quotaUsed: number;
}

export interface CalculationSource {
  id: string;
  kind: string;
  asOf: string;
  paramRefs: ParamRefView[];
  calculatedBy: string;
  calculatedAt: string;
}

export function getShortlist(
  taskId: string,
  asOf: string,
  options: ShortlistOptions,
): Promise<ShortlistView> {
  return invoke<ShortlistView>("get_ops_shortlist", { taskId, asOf, options });
}

export function loadDefaultRules(): Promise<number> {
  return invoke<number>("load_ops_default_rules");
}

/** 放行一条当前标红的门槛；`asOf` 为读取简化表时的计划发货日期。 */
export function overrideRule(
  candidateId: string,
  rule: RuleKey,
  reason: string,
  asOf: string,
  options: ShortlistOptions,
  reviewKey: string,
  confirmed: { ownerConfirmed: boolean; accessoryConfirmed: boolean },
): Promise<RuleOverride> {
  return invoke<RuleOverride>("override_ops_rule", {
    input: { candidateId, rule, reason, reviewKey, ...confirmed },
    options,
    asOf,
  });
}

export function revokeOverride(
  release: Pick<RuleOverride, "id" | "version">,
): Promise<void> {
  return invoke("revoke_ops_override", {
    input: { id: release.id, version: release.version },
  });
}

export function decideP2(
  risk: Pick<RiskView, "id" | "version"> & { legacyCandidateId?: string },
  decision: P2Decision,
  reason: string,
  asOf: string,
): Promise<void> {
  return invoke("decide_ops_p2", {
    input: { riskId: risk.id, version: risk.version, decision, reason },
    legacyCandidateId: risk.legacyCandidateId ?? null,
    asOf,
  });
}

export function getEvidence(evidenceId: string): Promise<Evidence> {
  return invoke<Evidence>("get_ops_evidence", { evidenceId });
}

export function getCalculationSource(
  calculationId: string,
): Promise<CalculationSource> {
  return invoke<CalculationSource>("get_ops_calculation_source", {
    calculationId,
  });
}

export function listParams(): Promise<ParamVersion[]> {
  return invoke<ParamVersion[]>("list_ops_params");
}
