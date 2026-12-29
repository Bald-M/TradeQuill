import { invoke } from "@tauri-apps/api/core";

export type Revision = { id: string; version: number };
export type Period = "offPeak" | "peak" | "both";
export type Freight = {
  kind: "freight";
  forwarder: string;
  contact: string;
  channel: string;
  destination: string;
  period: Period;
  quote: {
    billing: "actual_kg" | "m3" | { kg: { divisor_cm3: string } };
    minimum: string;
    bands: { from: string; rate: string }[];
    currency: "CNY" | "USD";
    extra_flat: string;
    extra_per_carton: string;
    extra_rate: string;
    transit_days: number;
    tax_included: boolean;
  };
};
export type DeliveryBand = {
  max_lb: string;
  low_usd: string;
  regular_usd: string;
  high_usd: string;
  step?: { above_lb: string; every_lb: string; usd: string };
};
export type Fulfillment = {
  kind: "fulfillment";
  group: string;
  tier: string;
  period: Period;
  bands: DeliveryBand[];
};
export type StorageRate = {
  kind: "storage";
  storageClass: string;
  schedule: {
    per_ft3_usd: Record<string, string>;
    utilization: {
      after_seller_days: number;
      min_ft3: string;
      after_stock_days: number;
      bands: { over_weeks: string; per_ft3_usd: string }[];
    };
    assessment_day: number;
    aged: {
      from_days: number;
      per_ft3_usd: string;
      min_item_usd: string;
      exempt_categories?: string[];
    }[];
  };
};
export type Draft = {
  effectiveFrom: string;
  effectiveTo: string | null;
  detail: Freight | Fulfillment | StorageRate;
};
export type RateKind = Draft["detail"]["kind"];
export type RateStatus =
  "pending" | "active" | "upcoming" | "expiring" | "expired";
export type Mapping = { forwarder: string; columns: Record<string, string> };
export type Sheet = { headers: string[]; rows: string[][]; date1904?: boolean };
export type Tool = "text" | "image" | "xlsx" | "pdf" | "pdfOcr" | "manual";
export type Inspection = {
  tool: Tool;
  sheet: Sheet | null;
  text: string | null;
  image: string | null;
  warning: string | null;
};
export type Prepared = Inspection & { token: string };
export type Original =
  | { kind: "text"; text: string }
  | { kind: "file"; token: string; mapping: Mapping | null };
export type RateEntry = Revision & {
  key: string;
  draft: Draft;
  status: RateStatus;
  source: {
    id: string;
    name: string;
    tool: Tool;
    sha256: string;
    enteredBy: string;
    enteredAt: string;
  };
  params: Revision[];
  confirmedAt: string | null;
  confirmedBy: string | null;
};
export type LegacyRate = Revision & {
  windowStatus: Exclude<RateStatus, "pending"> | null;
  table: "freight_quote" | "fba_fulfillment_fee" | "storage_monthly";
  key: string;
  content: { kind: "json" | "number"; value: unknown };
  status: "draft" | "pending" | "active";
  effectiveFrom: string;
  effectiveTo: string | null;
  document: string | null;
  enteredBy: string;
  confirmedBy: string | null;
  confirmedAt: string | null;
};
export type LegacyAction =
  { kind: "end"; effectiveTo: string } | { kind: "void" };
export type RateLibraryData = {
  today: string;
  policy: { validDays: number; remindDays: number };
  access: "unbound" | "owner" | "member" | "unavailable";
  entries: RateEntry[];
  total: number;
  pendingCount: number;
  expiringCount: number;
  legacy: LegacyRate[];
  mappings: Mapping[];
};
export type RateScope =
  RateKind | "pending" | "expiring" | "impact" | "history";
export type RatePage = {
  page: number;
  pageSize: number;
  total: number;
  entries: RateEntry[];
};
export const listRatePage = (query: {
  scope: RateScope;
  page: number;
  filter: string;
  rateId?: string;
}) => invoke<RatePage>("list_ops_rate_page", { query });
export type ImpactRequest = { rateId: string; shipOn: string };
export type RateImpactData = {
  token: string;
  items: {
    asin: string;
    title: string;
    previousId: string;
    previousOn: string;
    previousParams: Revision[];
    change: {
      channel: string;
      period: Exclude<Period, "both">;
      beforeUsd: string;
      afterUsd: string;
      deltaUsd: string;
    } | null;
    reason: string | null;
  }[];
};
export type Calculation = {
  id: string;
  kind: string;
  input: unknown;
  asOf: string;
  paramRefs: unknown;
  output: unknown;
  breakdown: unknown;
  calculatedBy: string;
  calculatedAt: string;
};

export const listRates = () => invoke<RateLibraryData>("list_ops_rates");
export const bindRateOwner = () => invoke<void>("bind_ops_rate_owner");
export const retireLegacyRate = (
  { id, version }: Revision,
  action: LegacyAction,
) =>
  invoke<void>("retire_legacy_ops_rate", { revision: { id, version }, action });
export const previewRateFile = (name: string, base64: string) =>
  invoke<Prepared>("preview_ops_rate_file", { name, base64 });
export const releaseRateFile = (token: string) =>
  invoke<void>("release_ops_rate_file", { token });
export const submitRates = (original: Original, drafts: Draft[]) =>
  invoke<Revision[]>("submit_ops_rates", { original, drafts });
export const reviseRate = ({ id, version }: Revision, draft: Draft) =>
  invoke<Revision>("revise_ops_rate", { revision: { id, version }, draft });
export const confirmRate = ({ id, version }: Revision) =>
  invoke<void>("confirm_ops_rate", { revision: { id, version } });
export const inspectOriginal = (sourceId: string) =>
  invoke<Inspection>("inspect_ops_rate_original", { sourceId });
export const exportOriginal = (sourceId: string) =>
  invoke<boolean>("export_ops_rate_original", { sourceId });
export const previewImpact = (request: ImpactRequest) =>
  invoke<RateImpactData>("preview_ops_rate_impact", { request });
export const recalculateRates = (request: ImpactRequest, token: string) =>
  invoke<string[]>("recalculate_ops_rates", { request, token });
export const rateCalculation = (calculationId: string) =>
  invoke<Calculation>("get_ops_calculation", { calculationId });

// 只回显业务错误。文件读取、系统和 IPC 的原始错误可能带本机路径。
export function rateError(error: unknown, fallback: string) {
  if (
    error &&
    typeof error === "object" &&
    "code" in error &&
    "message" in error &&
    typeof error.message === "string" &&
    typeof error.code === "string" &&
    /^[a-z_]+$/.test(error.code)
  )
    return error.message;
  return fallback;
}
