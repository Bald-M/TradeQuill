import { expect, it } from "vitest";
import {
  extractFields,
  fromSheet,
  blankFreight,
  toDraft,
  autoMap,
} from "./import";

it("extracts structured freight terms and tiered prices without converting decimal digits to floats", () => {
  const q = extractFields(
    "货代：示例物流；渠道：美森快船；目的地：ONT8；联系人：小李；最低计费：21kg；时效：15天；除数：6000；不包税；生效日：2026-12-01；结束日：2026-12-31；21kg+ 12.05000元/kg，45kg+ 11.90元/kg",
  );
  expect(q).toMatchObject({
    forwarder: "示例物流",
    channel: "美森快船",
    destination: "ONT8",
    contact: "小李",
    minimum: "21",
    days: "15",
    divisor: "6000",
    tax: "no",
    effectiveFrom: "2026-12-01",
    effectiveTo: "2026-12-31",
    bands: [
      { from: "21", rate: "12.05000" },
      { from: "45", rate: "11.90" },
    ],
  });
  expect(extractFields("空派 美西 8.45 元/kg 包税 9 天")).toMatchObject({
    channel: "空派",
    destination: "美西",
    days: "9",
    tax: "yes",
    bands: [{ from: "0", rate: "8.45" }],
  });
  expect(
    extractFields("仓库 ONT8，2026-12-31 发货，7 天，有效期 14 天"),
  ).not.toHaveProperty("bands");
});

it("maps by header name even after a column moves, merges tiers only within a route and keeps missing cells editable", () => {
  const headers = [
    "方案",
    "目的地",
    "最低计费",
    "单价",
    "档位起点",
    "时效",
    "包税",
    "生效日",
  ];
  const columns = { ...autoMap(headers), channel: "方案" };
  const template = { forwarder: "示例", columns };
  const first = [
    "海运",
    "美西",
    "21",
    "9.0000000000000001",
    "21",
    "18",
    "包税",
    "46357",
  ];
  const second = ["海运", "美西", "21", "8", "45", "18", "包税", "46357"];
  const last = ["海运", "美东", "21", "", "21", "20", "不包税", "46357"];
  const sheet = {
    headers: headers.slice().reverse(),
    rows: [first, second, last].map((row) => row.slice().reverse()),
  };
  const quotes = fromSheet(sheet, template, blankFreight("2026-01-01"));
  expect(quotes).toHaveLength(2);
  expect(quotes[0]).toMatchObject({
    forwarder: "示例",
    channel: "海运",
    days: "18",
    tax: "yes",
    effectiveFrom: "2026-12-01",
    bands: [
      { from: "21", rate: "9.0000000000000001" },
      { from: "45", rate: "8" },
    ],
  });
  expect(quotes[1]).toMatchObject({
    destination: "美东",
    tax: "no",
    bands: [{ from: "21", rate: "" }],
  });
  expect(() => toDraft(quotes[1])).toThrow(/单价/);
  expect(() =>
    fromSheet(
      {
        ...sheet,
        headers: sheet.headers.map((x) => (x === "方案" ? "新列" : x)),
      },
      template,
      blankFreight("2026-01-01"),
    ),
  ).toThrow(/方案/);
});

it("leaves missing validity for the platform and never treats unknown tax status as a decision", () => {
  const base = {
    ...blankFreight("2026-12-01"),
    forwarder: "示例",
    channel: "快船",
    destination: "美东",
    days: "10",
    minimum: "1",
    bands: [{ from: "0", rate: "1.80" }],
  };
  expect(() => toDraft(base)).toThrow(/包税/);
  const dto = toDraft({ ...base, tax: "no" });
  expect(dto).toMatchObject({
    effectiveTo: null,
    detail: {
      quote: {
        tax_included: false,
        transit_days: 10,
        bands: [{ from: "0", rate: "1.80" }],
      },
    },
  });
  expect(() =>
    toDraft({ ...base, tax: "yes", effectiveTo: "2026-02-30" }),
  ).toThrow(/日期/);
});

it("never reverses a negative tax label or treats the quote's validity as its transit time", () => {
  const fields = extractFields(
    "美森快船 美东 包税：否 有效期 14 天，21–44kg 13.9 元/kg，45kg+ 12元/kg",
  );
  expect(fields.tax).toBe("no");
  expect(fields.days).toBeUndefined();
  expect(fields.bands).toEqual([
    { from: "21", rate: "13.9" },
    { from: "45", rate: "12" },
  ]);
  expect(extractFields("包税：待定").tax).not.toBe("yes");
  expect(extractFields("不包税，报价 -9 元/kg")).not.toHaveProperty("bands");
  expect(extractFields("费用 0.005 USD/kg，时效 12 天")).toMatchObject({
    currency: "USD",
    days: "12",
    bands: [{ from: "0", rate: "0.005" }],
  });
});

it("keeps an entire price token and pairs its units and currency locally", () => {
  expect(extractFields("￥1,200.00 元/方，报关费 30 美元")).toMatchObject({
    billing: "m3",
    currency: "CNY",
    bands: [{ from: "0", rate: "1200.00" }],
  });
  expect(extractFields("9.50 元/kg，报关费 30 美元")).toMatchObject({
    currency: "CNY",
    bands: [{ from: "0", rate: "9.50" }],
  });
  expect(extractFields("空派，10.02美元/kg，附加费 2 元/箱")).toMatchObject({
    currency: "USD",
    bands: [{ from: "0", rate: "10.02" }],
  });
  for (const ambiguous of [
    "10-12元/kg",
    "单价：10 至 12元/kg",
    "21kg+ -10元/kg",
    "12,34元/kg",
    "1.2.5元/kg",
    "21kg+ 9元/kg 45kg+ 2美元/kg",
    "21kg+ 9元/kg 45kg+ 200元/方",
    "USD 2 人民币/kg",
    "单价：1,20",
    "单价：-1",
    "22元/kg，35元/kg",
  ])
    expect(extractFields(ambiguous), ambiguous).not.toHaveProperty("bands");
});

it("respects the workbook's epoch for numeric dates", () => {
  const headers = ["渠道", "单价", "生效日"];
  const sheet = { headers, rows: [["海运", "1.00", "44895"]], date1904: true };
  const quotes = fromSheet(
    sheet,
    { forwarder: "样例", columns: autoMap(headers) },
    blankFreight("2020-05-01"),
  );
  expect(quotes[0].effectiveFrom).toBe("2026-12-01");
});
