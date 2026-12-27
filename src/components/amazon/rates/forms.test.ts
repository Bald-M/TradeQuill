import { expect, it } from "vitest";
import { formFor, asDraft } from "./forms";
import type { Draft } from "@/lib/logistics-rates";

it("edits delivery and monthly storage without flattening step prices, exemptions or precision", () => {
  const period = { effectiveFrom: "2026-01-01", effectiveTo: "2027-01-01" };
  const fba: Draft = {
    ...period,
    detail: {
      kind: "fulfillment",
      group: "general",
      tier: "large",
      period: "peak",
      bands: [
        {
          max_lb: "10",
          low_usd: "2",
          regular_usd: "3.000",
          high_usd: "4",
          step: { above_lb: "3", every_lb: "1", usd: "0.5" },
        },
      ],
    },
  };
  const storage: Draft = {
    ...period,
    detail: {
      kind: "storage",
      storageClass: "standard",
      schedule: {
        per_ft3_usd: { "2026-12": "1.2500000", "2027-01": "0.78" },
        assessment_day: 15,
        utilization: {
          after_seller_days: 30,
          after_stock_days: 31,
          min_ft3: "50",
          bands: [{ over_weeks: "10", per_ft3_usd: "2" }],
        },
        aged: [
          {
            from_days: 180,
            min_item_usd: "0.22",
            per_ft3_usd: "0.88",
            exempt_categories: ["服装", "鞋"],
          },
        ],
      },
    },
  };
  for (const draft of [fba, storage]) {
    const form = formFor(draft.detail.kind, "2026-12-31", draft);
    expect(asDraft(form)).toEqual(draft);
  }
  const form = formFor("storage", "2026-01-01", storage);
  if (form.kind !== "storage") throw Error();
  form.months.push(form.months[0]);
  expect(() => asDraft(form)).toThrow(/重复/);
  expect(() => asDraft({ ...form, months: [], effectiveTo: "" })).toThrow(
    /日期/,
  );
});
