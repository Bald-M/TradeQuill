import type {
  Draft,
  Fulfillment,
  RateKind,
  StorageRate,
} from "@/lib/logistics-rates";
import { isDateValue } from "@/lib/date-input";
import {
  blankFreight,
  dates,
  editFreight,
  FieldError,
  integer,
  toDraft,
  type FreightFields,
} from "./import";

type WindowFields = { effectiveFrom: string; effectiveTo: string };
export type StorageFields = WindowFields & {
  kind: "storage";
  storageClass: string;
  months: { month: string; rate: string }[];
  assessmentDay: string;
  afterSellerDays: string;
  afterStockDays: string;
  minFt3: string;
  utilization: StorageRate["schedule"]["utilization"]["bands"];
  aged: { from: string; volume: string; minimum: string; exempt: string }[];
};
export type RateForm =
  FreightFields | (WindowFields & Fulfillment) | StorageFields;
export const newDeliveryBand = (): Fulfillment["bands"][number] => ({
  max_lb: "",
  low_usd: "",
  regular_usd: "",
  high_usd: "",
});

export function formFor(
  kind: RateKind,
  today: string,
  draft?: Draft,
): RateForm {
  const w = {
    effectiveFrom: draft?.effectiveFrom ?? today,
    effectiveTo: draft?.effectiveTo ?? "",
  };
  const d = draft?.detail;
  if (kind === "freight")
    return d?.kind === "freight"
      ? editFreight(d, w.effectiveFrom, w.effectiveTo)
      : blankFreight(today);
  if (kind === "fulfillment")
    return d?.kind === "fulfillment"
      ? { ...w, ...d }
      : {
          ...w,
          kind,
          group: "",
          tier: "",
          period: "both",
          bands: [newDeliveryBand()],
        };
  if (d?.kind !== "storage")
    return {
      ...w,
      kind,
      storageClass: "",
      assessmentDay: "",
      afterSellerDays: "",
      afterStockDays: "",
      minFt3: "",
      months: [{ month: today.slice(0, 7), rate: "" }],
      utilization: [],
      aged: [],
    };
  const { schedule: s } = d;
  return {
    ...w,
    kind,
    storageClass: d.storageClass,
    assessmentDay: String(s.assessment_day),
    afterSellerDays: String(s.utilization.after_seller_days),
    afterStockDays: String(s.utilization.after_stock_days),
    minFt3: s.utilization.min_ft3,
    months: Object.entries(s.per_ft3_usd).map(([month, rate]) => ({
      month,
      rate,
    })),
    utilization: s.utilization.bands,
    aged: s.aged.map((b) => ({
      from: String(b.from_days),
      volume: b.per_ft3_usd,
      minimum: b.min_item_usd,
      exempt: b.exempt_categories?.join("\n") ?? "",
    })),
  };
}

export function asDraft(form: RateForm): Draft {
  if (form.kind === "freight") return toDraft(form);
  const window = dates(form);
  if (form.kind === "fulfillment") {
    const { kind, group, tier, bands, period } = form;
    return { ...window, detail: { kind, group, tier, bands, period } };
  }
  const months: Record<string, string> = {};
  for (const row of form.months) {
    if (!isDateValue(row.month + "-01"))
      throw new FieldError("月份请按 YYYY-MM 填写。");
    if (row.month in months) throw new FieldError("月份重复，请核对仓储费。");
    months[row.month] = row.rate;
  }
  return {
    ...window,
    detail: {
      kind: "storage",
      storageClass: form.storageClass,
      schedule: {
        per_ft3_usd: months,
        assessment_day: integer(form.assessmentDay, "评估日"),
        utilization: {
          after_seller_days: integer(form.afterSellerDays, "卖家天数"),
          after_stock_days: integer(form.afterStockDays, "在库天数"),
          min_ft3: form.minFt3,
          bands: form.utilization,
        },
        aged: form.aged.map((b) => ({
          from_days: integer(b.from, "库龄"),
          per_ft3_usd: b.volume,
          min_item_usd: b.minimum,
          exempt_categories: b.exempt
            .split("\n")
            .map((s) => s.trim())
            .filter(Boolean),
        })),
      },
    },
  };
}
