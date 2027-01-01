import { invoke } from "@tauri-apps/api/core";
import type { PlanBatch } from "@/lib/first-batch";
import type {
  Check,
  Hold,
  LineView,
  Metric,
  ParamRefView,
  RiskView,
  RuleKey,
  ShortlistRow,
  Stage,
} from "@/lib/amazon-ops";

/** 选品报告、综合评分与评审（需求-01 F3、F4、F8 和第 6.6 节，#68）。 */

/** 任务到了这些阶段才有报告。 */
export const REPORT_STAGES: readonly Stage[] = [
  "reviewing",
  "kept",
  "dropped",
  "undecided",
  "vetting",
  "finalized",
];

export type Gate = "G1" | "G2" | "G3" | "G4" | "G5" | "G6" | "G7" | "G8" | "G9";
export type GateStatus =
  "pass" | "review" | "pending" | "exclude" | "notStarted";
export type Band = "eliminated" | "needsEvidence" | "conditional" | "strong";
export type SectionCode =
  "product" | "cost" | "competition" | "lifecycle" | "ip" | "reviews";
export type Verdict = "keep" | "drop" | "undecided";
export type Origin = "review" | "rateUpdate" | "manual";
/** 沿用费率库的负责人绑定；没有绑定时由提交人确认自己是负责人。 */
export type Access = "owner" | "unbound" | "member" | "unavailable";

export interface ReportMoney {
  value: string;
  /** 币种，例如 CNY。 */
  unit: string;
}

export type FigureSource =
  | { kind: "metric"; metric: Metric }
  | { kind: "rule"; rule: RuleKey }
  | {
      kind: "calculation";
      calculationId: string;
      /** 三档情景的利润另记单件成本取自哪次成本试算，早期版本没有。 */
      costCalculationId?: string;
      lines: LineView[];
    }
  | { kind: "evidence"; evidenceId: string };

/** 报告里的一个数字。`key` 稳定，也是版本对比的键；算得出的数字必有出处。 */
export type Figure = {
  key: string;
  label: string;
  /** USD / CNY、比例、件、天等；空字符串表示文字或日期。 */
  unit: string;
  /** 第三方估算值。 */
  estimated: boolean;
} & (
  | { state: "ready"; value: string; reason: null; source: FigureSource }
  | {
      /** 缺数据；参数不可用，没有计算；数值或单位不合法。 */
      state: "missing" | "unavailable" | "error";
      value: null;
      reason: string | null;
      source: null;
    }
);

export interface TaskRef {
  id: string;
  title: string;
  stage: Stage;
  hold: Hold | null;
  /** 乐观锁版本，给结论和定款时原样带回。 */
  version: number;
}

export interface ReportVersion {
  id: string;
  reportNo: number;
  origin: Origin;
  shipOn: string;
  channel: string | null;
  dailySales: string | null;
  createdBy: string;
  createdAt: string;
  ratings: number;
  averageRating: string | null;
  total: string | null;
  /** 没有评分或最新版的评分规则已变化。后者保留 total 供核对。 */
  band: Band | null;
}

export interface ReportDecision {
  id: string;
  reportId: string;
  reportNo: number;
  decision: Verdict;
  reason: string;
  decidedBy: string;
  decidedAt: string;
}

export interface CandidateReports {
  candidateId: string;
  asin: string;
  marketplace: string;
  title: string;
  /** 被风险规则排除，不再生成报告，也不能选「留」和定款。 */
  excluded: boolean;
  /** 排除的原因，写明是哪条风险。没有被排除时为空。 */
  exclusionReasons: string[];
  /** P2 已判为「排除」，不能改判也不能放行。 */
  ruledOut: boolean;
  /** 新的在前。 */
  versions: ReportVersion[];
  decision: ReportDecision | null;
  finalized: boolean;
}

export interface ReportOverview {
  task: TaskRef;
  access: Access;
  candidates: CandidateReports[];
}

export interface GateView {
  gate: Gate;
  label: string;
  status: GateStatus;
  reasons: string[];
  /** 依据的硬门槛，明细在 `content.rules`。 */
  rules: RuleKey[];
}

export interface Dimension {
  code: string;
  label: string;
  max: string;
  min: string;
  param: ParamRefView;
}

export interface DimensionInput {
  code: string;
  score: string;
  reason: string;
}

export interface ScoreView {
  calculationId: string;
  total: string;
  band: Band;
  g8Pass: boolean;
  dimensions: (DimensionInput & {
    label: string;
    max: string;
    min: string;
    meetsMin: boolean;
  })[];
  lines: LineView[];
  scoredBy: string;
  scoredAt: string;
}

export interface Review {
  id: string;
  version: number;
  reviewer: string;
  rating: number;
  comment: string;
  updatedAt: string;
}

export interface VettingItem {
  id: string;
  version: number;
  code: string;
  label: string;
  done: boolean;
  note: string;
  updatedBy: string;
  updatedAt: string;
}

/** 最近保存的首批备货方案（#61）里定款要用的部分。 */
export interface ReportFirstBatch {
  calculationId: string;
  savedAt: string;
  savedBy: string;
  /** 首单总件数。 */
  units: number;
  batches: number;
  /** 早期交接只保存批次数，不能用后来的方案补写。 */
  shipments?: Pick<PlanBatch, "number" | "channel" | "units" | "shipOn">[];
  /** 资金占用最高点。 */
  peak: ReportMoney;
  cap: ReportMoney;
  completePerUnit: ReportMoney;
  finalizable: boolean;
  stale: boolean;
  /** 不能定款或已过期的原因。 */
  reasons: string[];
  lines: LineView[];
}

export interface Handoff {
  competitorMin: number;
  competitorMax: number;
  plan: ReportFirstBatch | null;
  planReason: string | null;
  /** 任务已结束而这个产品没有定款：方案只供查看，不能再保存新的。 */
  closed: boolean;
}

export interface Finalization {
  reportId: string;
  reportNo: number;
  reason: string;
  competitors: { asin: string; title: string; reason: string }[];
  plan: ReportFirstBatch | null;
  finalizedBy: string;
  finalizedAt: string;
}

export interface ReportSection {
  code: SectionCode;
  title: string;
  /** Agent 提交的文字，按不可信文本显示。 */
  analysis: {
    text: string;
    draftId: string;
    updatedBy: string;
    updatedAt: string;
    evidenceIds: string[];
    calculationIds: string[];
  } | null;
  figures: Figure[];
  /** 平台写的说明：哪些数据源还没有接入，以及数字的前提，如报价在发货前失效。 */
  notices: string[];
}

export interface CostCell {
  error: string | null;
  figures: Figure[];
  lines: LineView[];
}

export interface CostMatrix {
  calculationId: string | null;
  reason: string | null;
  warnings: string[];
  rows: { channel: string; offPeak: CostCell; peak: CostCell }[];
}

export interface Scenario {
  code: "conservative" | "target" | "upside";
  label: string;
  units: Figure;
  base: Figure[];
  stressed: Figure[];
}

export interface Competitor {
  asin: string;
  title: string;
  rank: number;
  tier: "head" | "mid" | "tail";
  price: Figure;
  monthlySales: Figure;
}

/** 生成时存库的快照。旧版读到的是当时的数字，不随参数变化。 */
export interface ReportContent {
  templateVersion: number;
  candidate: { asin: string; marketplace: string; title: string };
  product: {
    titleZh: string | null;
    titleEn: string | null;
    category: string | null;
    notes: string | null;
    offerUrl: string | null;
  };
  shipOn: string;
  channel: string | null;
  dailySales: string | null;
  peakStartOn: string | null;
  plannedSeason: "offPeak" | "peak" | null;
  sections: ReportSection[];
  checks: Check[];
  risks: RiskView[];
  cost: CostMatrix;
  scenarios: {
    calculationId: string | null;
    reason: string | null;
    shocks: Figure[];
    rows: Scenario[];
  };
  sample: {
    evidenceId: string | null;
    reason: string | null;
    prices: Figure[];
    competitors: Competitor[];
  };
  rules: ShortlistRow["rules"];
  metrics: Record<string, Metric>;
}

/** 平台不允许某个操作的一条原因。 */
export interface Blocker {
  code: string;
  message: string;
}

export interface ReportView {
  version: ReportVersion;
  candidateId: string;
  task: TaskRef;
  access: Access;
  latest: boolean;
  /** 数据或参数在生成后有变化。 */
  stale: boolean;
  /** 计划发货日早于今天。只对还会继续评审的最新版判断，旧版恒为 false。 */
  shipPassed: boolean;
  /** 现在不能评分、评审和给结论的原因。 */
  lockedReason: string | null;
  content: ReportContent;
  gates: GateView[];
  dimensions: Dimension[];
  dimensionsReason: string | null;
  score: ScoreView | null;
  previousScore: { reportNo: number; scores: DimensionInput[] } | null;
  /** 还没评分，或评分之后规则换了版本时为 null。 */
  conclusion: {
    band: Band;
    failedGates: Gate[];
    openGates: Gate[];
  } | null;
  reviews: Review[];
  averageRating: string | null;
  decision: ReportDecision | null;
  /** 现在不能选「留」的原因。「待定」「砍」不受影响。 */
  keepBlockers: Blocker[];
  history: ReportDecision[];
  vetting: VettingItem[];
  handoff: Handoff;
  finalization: Finalization | null;
  /** 还不能定款的原因。 */
  blockers: Blocker[];
}

export interface DiffValue {
  value: string | null;
  unit: string;
  state: Figure["state"];
  reason: string | null;
  params: ParamRefView[];
  /** 为 false 表示这一版没有记录单件成本用到的参数，不能说参数没有变化。 */
  paramsRecorded: boolean;
}

export type Assessment = Pick<ReportView, "score" | "reviews">;

export interface ReportDiff {
  base: ReportVersion;
  target: ReportVersion;
  /** 只有综合评分或团队评审内容不同才附两版的评分与评审，顺序与 base、target 一致。 */
  assessments: [Assessment, Assessment] | null;
  figures: {
    key: string;
    label: string;
    group: string;
    before: DiffValue | null;
    after: DiffValue | null;
  }[];
  gates: {
    gate: Gate;
    label: string;
    before: GateStatus;
    after: GateStatus;
    beforeReasons: string[];
    afterReasons: string[];
  }[];
  texts: {
    section: SectionCode;
    title: string;
    before: string | null;
    after: string | null;
  }[];
  /** 换了版本，但没有随某个有变化的数字列出的参数。 */
  params: { before: ParamRefView[]; after: ParamRefView[] };
  unchanged: number;
  /** 两版内容完全相同。为 false 时即使没有列出变化，依据也不一样。 */
  identical: boolean;
}

export interface ReportOptions {
  shipOn: string;
  channel: string | null;
  dailySales: string | null;
  peakStartOn: string | null;
}

export function getReportOverview(taskId: string): Promise<ReportOverview> {
  return invoke<ReportOverview>("get_ops_report_overview", { taskId });
}

export function getReport(reportId: string): Promise<ReportView> {
  return invoke<ReportView>("get_ops_report", { reportId });
}

export function compareReports(
  baseId: string,
  targetId: string,
): Promise<ReportDiff> {
  return invoke<ReportDiff>("compare_ops_reports", { baseId, targetId });
}

/** `created` 为 false 表示内容与最新版相同，没有新增版本。 */
export function generateReport(
  candidateId: string,
  options: ReportOptions,
): Promise<{ id: string; reportNo: number; created: boolean }> {
  return invoke("generate_ops_report", { candidateId, options });
}

/** `calculationId` 是读到的本版评分，还没有评分时为 null。 */
export function scoreReport(
  reportId: string,
  scores: DimensionInput[],
  calculationId: string | null,
): Promise<unknown> {
  return invoke("score_ops_report", {
    input: { reportId, calculationId, scores },
  });
}

/** 新评审人的 `version` 为 null，修改已有评分时带回读到的版本。 */
export function reviewReport(input: {
  reportId: string;
  reviewer: string;
  rating: number;
  comment: string;
  version: number | null;
}): Promise<unknown> {
  return invoke("review_ops_report", { input });
}

/** `decisionId` 是读到的结论，还没有结论时为 null。 */
export function concludeReport(input: {
  reportId: string;
  decision: Verdict;
  reason: string;
  taskVersion: number;
  decisionId: string | null;
  ownerConfirmed: boolean;
}): Promise<unknown> {
  return invoke("conclude_ops_report", { input });
}

export function updateVettingItem(input: {
  id: string;
  version: number;
  done: boolean;
  note: string;
}): Promise<unknown> {
  return invoke("update_ops_vetting_item", { input });
}

export function finalizeCandidate(input: {
  reportId: string;
  taskVersion: number;
  /** 页面上显示的首批方案，之后另存过时平台会拒绝。 */
  planCalculationId: string;
  competitors: { asin: string; reason: string }[];
  reason: string;
  ownerConfirmed: boolean;
}): Promise<unknown> {
  return invoke("finalize_ops_candidate", { input });
}
