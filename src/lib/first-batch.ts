import { invoke } from "@tauri-apps/api/core";
import type { LineView, ParamRefView, Stage } from "./amazon-ops";

/** 首批备货分批方案（需求-04 第 6 节、需求-01 F8，#61）。数字都由平台计算，界面只展示。 */
export interface Money {
  amount: string;
  currency: "CNY" | "USD";
}

export interface SalesPhase {
  fromDay: number;
  dailyUnits: string;
}

/** 每项为 `null` 时由平台按证据和参数取值，并记录出处。 */
export interface FirstBatchOptions {
  orderUnits: number | null;
  productionDays: number | null;
  minimumOrder: number | null;
  depositShare: string | null;
  adCostUsd: string | null;
  sales: SalesPhase[] | null;
}

/** 最近一次由人保存的方案，列表和初筛简化表共用。 */
export interface FirstBatchBrief {
  calculationId: string;
  calculatedAt: string;
  units: number;
  batches: number;
  peak: Money;
  /** 已含预计在库仓储费。 */
  completePerUnit: Money;
  finalizable: boolean;
  stale: boolean;
}

export interface FirstBatchEntry {
  candidateId: string;
  taskId: string;
  taskTitle: string;
  stage: Stage;
  asin: string;
  title: string | null;
  latest: FirstBatchBrief | null;
}

/** 打开某个候选的方案要带的内容，读到方案之前先用它显示标题。 */
export type FirstBatchTarget = Pick<
  FirstBatchEntry,
  "candidateId" | "taskId" | "asin" | "title" | "taskTitle" | "stage"
>;

export interface FirstBatchPage {
  entries: FirstBatchEntry[];
  total: number;
  page: number;
  pageSize: number;
}

export interface PlanIssue {
  code: string;
  blocking: boolean;
  batch: number | null;
  message: string;
}

export interface PlanBatch {
  number: number;
  channel: string;
  units: number;
  cartons: number;
  /** 计费量。单位为 kg 或 m³，按渠道的计费方式。 */
  billable: { value: string; unit: string };
  /** 工厂代贴标时为空。 */
  labelBy: string | null;
  /** 第 1 批备齐即发，没有倒推的最晚日期。 */
  latestShipOn: string | null;
  shipOn: string;
  arriveOn: string;
  shelfOn: string;
  soldOutOn: string;
  daysToSell: number;
  coverDays: string;
  purchase: Money;
  handling: Money;
  freight: Money;
  duty: Money;
  placement: Money;
  funds: Money;
  storagePerUnit: Money;
  completePerUnit: Money;
}

export interface BatchPlan {
  split: string[];
  units: number;
  batches: PlanBatch[];
  completePerUnit: Money;
  storagePerUnit: Money;
  peak: Money;
  peakOn: string;
  conservativePeak: Money;
  stockOutDays: { expected: number; optimistic: number; conservative: number };
  issues: PlanIssue[];
}

export interface PlanInput {
  label: string;
  value: string;
  unit: string;
  origin: "evidence" | "param" | "rule" | "manual";
  reference: ParamRefView | null;
  evidenceId: string | null;
}

export interface FirstBatch {
  /** 只有保存过的方案才有计算编号、时间和操作人。 */
  calculationId: string | null;
  calculatedAt: string | null;
  calculatedBy: string | null;
  stale: boolean;
  staleReason: string | null;
  orderOn: string;
  readyOn: string;
  cap: Money;
  finalizable: boolean;
  affordableUnits: number | null;
  plan: BatchPlan;
  alternatives: BatchPlan[];
  /** 一次全部发出仅缺头程报价时为空，原因列在 skipped。 */
  baseline: BatchPlan | null;
  /** 资金占用（CNY），只在变化日给点。 */
  cash: { on: string; occupied: string }[];
  /** 正数为流入，负数为流出（CNY）。 */
  events: { on: string; kind: string; label: string; amount: string }[];
  suggestions: string[];
  skipped: string[];
  inputs: PlanInput[];
  lines: LineView[];
}

export interface FirstBatchDetail {
  entry: FirstBatchEntry;
  /** 产品已定款或任务已结束、不能再保存方案的原因，这时只供查看。 */
  closedReason: string | null;
  canLoadRules: boolean;
  missing: string[];
  defaults: FirstBatchOptions & { salesSource: string };
  latest: FirstBatch | null;
}

export function listFirstBatches(page: number): Promise<FirstBatchPage> {
  return invoke<FirstBatchPage>("list_ops_first_batches", { page });
}

export function getFirstBatch(candidateId: string): Promise<FirstBatchDetail> {
  return invoke<FirstBatchDetail>("get_ops_first_batch", { candidateId });
}

/** 只试算，不写入记录。 */
export function previewFirstBatch(
  candidateId: string,
  options: FirstBatchOptions,
): Promise<FirstBatch> {
  return invoke<FirstBatch>("preview_ops_first_batch", {
    candidateId,
    options,
  });
}

/** 平台重新计算，确认证据和参数没有变后保存，返回保存后的方案。 */
export function saveFirstBatch(
  candidateId: string,
  options: FirstBatchOptions,
): Promise<FirstBatch> {
  return invoke<FirstBatch>("save_ops_first_batch", { candidateId, options });
}
