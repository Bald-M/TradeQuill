import { expect, it } from "vitest";
import {
  extractFields,
  fromSheet,
  blankFreight,
  toDraft,
  autoMap,
  mentionsTax,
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
    "币种：EUR；单价：12/kg",
    "币种：美元；币种：人民币；单价：12/kg",
    "单价：1,20",
    "单价：-1",
    "22元/kg，35元/kg",
  ])
    expect(extractFields(ambiguous), ambiguous).not.toHaveProperty("bands");
});

it("tells an original that never mentions tax from one that does", () => {
  for (const text of [
    "美西 不包税",
    "关税实报实销",
    "双清包稅",
    "9.5元/kg，DDP",
    "ＤＤＵ 美东",
    "DAP Chicago",
    "Tax included",
    "Duties prepaid",
    "ex. VAT",
  ])
    expect(mentionsTax(text), text).toBe(true);
  for (const text of [
    "美东空派：21KG起，48元/KG。体积重除6000，时效15天",
    "双清到门",
    "private syntax",
    "联系人 Daphne",
    "taxi service",
  ])
    expect(mentionsTax(text), text).toBe(false);
});

it("never infers positive tax coverage or mixes surcharge currencies", () => {
  for (const text of ["未含税", "未包税", "非包税"])
    expect(extractFields(text).tax).toBe("no");
  for (const text of [
    "是否包税？",
    "包税吗",
    "包税，未包税",
    "包税待定",
    "包税或不包税",
    "是否包税：是；是否包税：否",
    "包税：是；含税：否",
    "不包税：是",
  ])
    expect(extractFields(text).tax).not.toBe("yes");
  expect(extractFields("包税 ：否；是否含税：否").tax).toBe("no");
  expect(extractFields("包税：否；包税：是").tax).toBe("");
  expect(extractFields("21kg+ 8元/kg；固定附加费：30 美元")).toMatchObject({
    currency: "CNY",
    extraFlat: "",
  });
  expect(extractFields("21kg+ 8元/kg；固定附加费：30 人民币")).toMatchObject({
    currency: "CNY",
    extraFlat: "30",
  });
  expect(extractFields("附加费率：0.030")).toMatchObject({
    extraRate: "0.030",
  });
  for (const token of ["3 %", "3％", "3 至 5", "0.02；附加费率：0.05"])
    expect(extractFields("附加费率：" + token)).toMatchObject({
      extraRate: "",
    });
});

it("keeps explicit currencies on labeled amounts and declines unqualified price ranges", () => {
  expect(extractFields("单价：10 美元；时效：12天")).toMatchObject({
    currency: "USD",
    bands: [{ from: "0", rate: "10" }],
  });
  expect(extractFields("单价：10 至 12")).not.toHaveProperty("bands");
  expect(extractFields("单价：10 美元/磅")).not.toHaveProperty("bands");
  expect(extractFields("单价：10 USD；单价：12 USD")).not.toHaveProperty(
    "bands",
  );
});

it("retains Excel heading units and refuses incompatible or ambiguous annotations", () => {
  const read = (headers: string[], row: string[]) =>
    fromSheet(
      { headers: ["渠道", ...headers], rows: [["空派", ...row]] },
      { forwarder: "样例", columns: autoMap(["渠道", ...headers]) },
      blankFreight("2026-02-01"),
    )[0];
  expect(
    read(["单价（USD/m³）", "最低计费（方）"], ["210.00", "2"]),
  ).toMatchObject({
    currency: "USD",
    billing: "m3",
    minimum: "2",
    bands: [{ from: "0", rate: "210.00" }],
  });
  expect(read(["单价（美元/kg）", "除数"], ["5.50", "6000"])).toMatchObject({
    currency: "USD",
    billing: "kg",
  });
  expect(read(["单价 USD/m³"], ["205"])).toMatchObject({
    currency: "USD",
    billing: "m3",
  });
  expect(() => read(["单价 EUR/kg"], ["10"])).toThrow(/单位/);
  expect(() =>
    read(["单价（USD/m³）", "附加费率（%）"], ["210.00", "3"]),
  ).toThrow(/小数/);
  expect(() =>
    read(["单价（USD/m³）", "附加费率（百分比）"], ["210.00", "3"]),
  ).toThrow(/小数/);
  for (const name of ["固定附加费", "每箱附加费"])
    expect(() =>
      read(["单价（USD/m³）", name + "（USD/m³）"], ["210", "3"]),
    ).toThrow(/单位/);
  expect(
    read(
      ["单价", "固定附加费（USD）", "每箱附加费（USD/箱）", "附加费率（小数）"],
      ["10", "22", "3", "0.03"],
    ),
  ).toMatchObject({
    currency: "USD",
    extraFlat: "22",
    extraPerCarton: "3",
    extraRate: "0.03",
  });
  expect(() => read(["单价（USD/m³）", "币种"], ["210.00", "CNY"])).toThrow(
    /币种/,
  );
  expect(() =>
    read(["单价（USD/m³）", "计费方式"], ["210.00", "实重"]),
  ).toThrow(/计费/);
  expect(() => read(["单价（CNY/kg）", "档位起点（方）"], ["8", "1"])).toThrow(
    /单位/,
  );
  expect(() => read(["单价（USD/lb）"], ["2"])).toThrow(/单位/);
  expect(() => read(["单价（USD/kg）", "最低计费（USD）"], ["2", "3"])).toThrow(
    /单位/,
  );
  expect(() => read(["单价", "附加费率 百分比"], ["2", "3"])).toThrow(/小数/);
  expect(() =>
    read(["单价（USD/kg）", "每箱附加费（CNY）"], ["2", "20"]),
  ).toThrow(/币种/);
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
