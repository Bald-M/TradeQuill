import type {
  Draft,
  Freight,
  Mapping,
  Period,
  Sheet,
} from "@/lib/logistics-rates";
import { isDateValue } from "@/lib/date-input";

export type FreightFields = {
  kind: "freight";
  forwarder: string;
  channel: string;
  destination: string;
  contact: string;
  effectiveFrom: string;
  effectiveTo: string;
  period: Period;
  days: string;
  billing: "kg" | "actual_kg" | "m3";
  divisor: string;
  tax: string;
  minimum: string;
  currency: "CNY" | "USD";
  extraFlat: string;
  extraPerCarton: string;
  extraRate: string;
  bands: { from: string; rate: string }[];
};

export const blankFreight = (today: string): FreightFields => ({
  kind: "freight",
  forwarder: "",
  channel: "",
  destination: "",
  contact: "",
  effectiveFrom: today,
  effectiveTo: "",
  period: "both",
  days: "",
  billing: "actual_kg",
  divisor: "",
  tax: "",
  minimum: "",
  currency: "CNY",
  extraFlat: "0",
  extraPerCarton: "0",
  extraRate: "0",
  bands: [{ from: "0", rate: "" }],
});

export function editFreight(
  detail: Freight,
  start: string,
  end: string,
): FreightFields {
  const { quote: q, ...fields } = detail;
  return {
    ...fields,
    effectiveFrom: start,
    effectiveTo: end,
    days: String(q.transit_days),
    billing: typeof q.billing === "string" ? q.billing : "kg",
    divisor: typeof q.billing === "string" ? "" : q.billing.kg.divisor_cm3,
    currency: q.currency,
    tax: q.tax_included ? "yes" : "no",
    minimum: q.minimum,
    bands: q.bands,
    extraFlat: q.extra_flat,
    extraPerCarton: q.extra_per_carton,
    extraRate: q.extra_rate,
  };
}

export class FieldError extends Error {}

export function dates(
  {
    effectiveFrom,
    effectiveTo,
  }: { effectiveFrom: string; effectiveTo: string },
  required = true,
) {
  if (
    !isDateValue(effectiveFrom) ||
    ((effectiveTo || required) && !isDateValue(effectiveTo))
  )
    throw new FieldError("请填写有效的生效和结束日期。");
  if (effectiveTo && effectiveTo <= effectiveFrom)
    throw new FieldError("结束日须晚于生效日。");
  return { effectiveFrom, effectiveTo: effectiveTo || null };
}

export function integer(value: string, name: string) {
  if (!/^\d{1,10}$/.test(value) || Number(value) > 4294967295)
    throw new FieldError(name + "须为非负整数。");
  return Number(value);
}

export function toDraft(f: FreightFields): Draft {
  if (!f.forwarder.trim() || !f.channel.trim() || !f.destination.trim())
    throw new FieldError("请填写货代、渠道和目的地。");
  if (f.tax !== "yes" && f.tax !== "no")
    throw new FieldError("请选择是否包税。");
  if (f.bands.some((b) => !b.rate || !b.from))
    throw new FieldError("请补全每档的起点和单价。");
  return {
    ...dates(f, false),
    detail: {
      kind: "freight",
      forwarder: f.forwarder,
      contact: f.contact,
      channel: f.channel,
      destination: f.destination,
      period: f.period,
      quote: {
        billing:
          f.billing === "kg" ? { kg: { divisor_cm3: f.divisor } } : f.billing,
        minimum: f.minimum,
        currency: f.currency,
        bands: f.bands,
        extra_flat: f.extraFlat,
        extra_per_carton: f.extraPerCarton,
        extra_rate: f.extraRate,
        transit_days: integer(f.days, "承诺时效"),
        tax_included: f.tax === "yes",
      },
    },
  };
}

/** 原文有没有提到税或 DDP、DDU 一类条款。只写「双清」不算，它不说明税由谁付。 */
export function mentionsTax(text: string) {
  return /[税稅]|(?:^|[^a-z])(?:dd[pu]|dap|tax(?:es)?|dut(?:y|ies)|vat)(?![a-z])/i.test(
    text.normalize("NFKC"),
  );
}

function tax(value: string) {
  if (/^(?:包税|含税|是|1|yes|true)$/i.test(value)) return "yes";
  if (/^(?:[不未非][包含]税|否|0|no|false)$/i.test(value)) return "no";
  return "";
}

// 只认明确的标签或带单位的价格，避免把日期、仓库号、时效当成金额。
export function extractFields(text: string): Partial<FreightFields> {
  const f: Partial<FreightFields> = {};
  const source = text.normalize("NFKC").replace(/\s+/g, " ");
  const label = (pattern: string) =>
    new RegExp("(?:" + pattern + ")\\s*[:=]\\s*([^\\s;,、。]+)", "i").exec(
      source,
    )?.[1];
  const fields = {
    forwarder: label("货代|物流商"),
    channel:
      label("渠道|运输方式") ??
      source.match(
        /海运快船|海运慢船|美森快船|空派|海卡|海派|铁运|商业快递/,
      )?.[0],
    destination:
      label("目的地|仓库|仓点") ??
      source.match(/美西|美中|美东|\b[A-Z]{3}\d\b/)?.[0],
    contact: label("联系人"),
    days:
      label("时效")?.replace(/天$/, "") ??
      source
        .replace(/(?:有效期|有效|报价期|有效天数)\s*[:=]?\s*\d+\s*天/g, "")
        .match(/(\d{1,4})\s*天(?:到达|到仓|签收)?(?:$|[\s;,。])/)?.[1],
    minimum: label("最低计费|起运量|起运")?.replace(/(?:kg|公斤|m3|方)$/i, ""),
    divisor: label("体积重除数|除数"),
    effectiveFrom: label("生效日|开始日"),
    effectiveTo: label("结束日|到期日"),
  };
  const surcharge = amountLabel(source, "附加费率");
  if (surcharge !== undefined) f.extraRate = amountText(surcharge) ?? "";
  for (const [key, value] of Object.entries(fields))
    if (value) Object.assign(f, { [key]: value });
  const terms = Array.from(
    source.matchAll(
      /(?:^|[\s;,、。:])([不未非]?[包含]税)(?!\s*[:=])(?=$|[\s;,、。])/g,
    ),
    (m) => tax(m[1]),
  );
  for (const [, negative, value] of source.matchAll(
    /(?:是否)?([不未非]?)[包含]税\s*[:=]\s*([^\s;,、。]*)/g,
  ))
    terms.push(negative ? "" : tax(value));
  if (terms.length) {
    f.tax =
      new Set(terms).size === 1 &&
      !/[包含]税\s*(?:\?|吗|么|否|待定|未知|另议|或)/.test(source)
        ? terms[0]
        : "";
  }
  const prices = extractPrices(source);
  if (prices) {
    f.bands = prices.bands;
    if (prices.currency) f.currency = prices.currency;
    if (prices.volume) f.billing = "m3";
  }
  if (!f.billing && f.divisor) f.billing = "kg";
  else if (!f.billing && /不计抛|实重/.test(source)) f.billing = "actual_kg";
  for (const [key, name] of [
    ["extraFlat", "固定附加费"],
    ["extraPerCarton", "每箱附加费"],
  ] as const) {
    const raw = amountLabel(source, name);
    if (raw !== undefined) {
      const money = labeledPrice(raw);
      // 明示的附加费币种与主价不一致时，留空要求重填，不能套用默认的零。
      f[key] =
        money && (!money.currency || money.currency === f.currency)
          ? money.rate
          : "";
    }
  }
  return f;
}

function currencyOf(value?: string): FreightFields["currency"] | undefined {
  if (!value) return;
  if (/^(?:USD|美元|\$)$/i.test(value)) return "USD";
  if (/^(?:CNY|人民币|元|¥)$/i.test(value)) return "CNY";
}

function amountText(raw: string) {
  if (/^(?:\d{1,28}|\d{1,3}(?:,\d{3}){1,8})(?:\.\d{1,28})?$/.test(raw))
    return raw.replace(/,/g, "");
}

function amountLabel(source: string, name: string) {
  const matches = Array.from(
    source.matchAll(
      new RegExp(name + "\\s*[:=]\\s*([^;、。]*?)(?=;|、|。|,(?!\\d)|$)", "g"),
    ),
  );
  return matches.length > 1 ? "" : matches[0]?.[1].trim();
}

function labeledPrice(raw: string) {
  const parts =
    /^(USD|CNY|人民币|美元|[$¥])?\s*(\d[\d,.]{0,63})\s*(人民币|美元|元|CNY|USD)?$/i.exec(
      raw,
    );
  if (!parts) return;
  const rate = amountText(parts[2]);
  const a = currencyOf(parts[1]),
    b = currencyOf(parts[3]);
  if (!rate || (a && b && a !== b)) return;
  return { rate, currency: a ?? b };
}

// 从单位向前读取完整价格。币种只取自同一价格或明确的币种标签，歧义留给人工核对。
function extractPrices(text: string) {
  const bands: FreightFields["bands"] = [];
  let currency: FreightFields["currency"] | undefined;
  for (const [, raw] of text.matchAll(/币种\s*[:=]\s*([^\s;,、。]*)/g)) {
    const next = currencyOf(raw);
    if (!next || (currency && currency !== next)) return;
    currency = next;
  }
  let volume: boolean | undefined;
  for (const unit of text.matchAll(
    /\/\s*(kg|公斤|m3|立方米|方)(?![a-z0-9])/gi,
  )) {
    const isVolume = !/^(?:kg|公斤)$/i.test(unit[1]);
    if (volume !== undefined && volume !== isVolume) return;
    volume = isVolume;
    // 有界窗口避免在长 OCR 文本中重复回溯。不能从超长数字中间截取尾数。
    const before = text.slice(Math.max(0, unit.index - 240), unit.index);
    const price =
      /(USD|CNY|人民币|美元|[$¥])?\s*(\d[\d,.]{0,63})\s*(人民币|美元|元|CNY|USD)?\s*$/i.exec(
        before,
      );
    if (!price) return;
    const rate = amountText(price[2]);
    if (!rate) return;
    const prefix = before.slice(0, price.index).trimEnd();
    if (/[.\d−–—~至-]$/.test(prefix)) return;
    for (const token of [price[1], price[3]]) {
      const local = currencyOf(token);
      if (currency && local && currency !== local) return;
      currency ??= local;
    }
    const tier =
      /(?:^|[^\d.−-])(\d{1,28}(?:\.\d{1,28})?)\s*(?:(?:kg|公斤|m3|方|立方米)?\s*\+|(?:kg|公斤|m3|方|立方米)?\s*[-–—~至]\s*\d{1,28}(?:\.\d{1,28})?\s*(?:kg|公斤|m3|方|立方米))\s*[:=]?$/i.exec(
        prefix,
      );
    const from = tier?.[1] ?? "0";
    if (bands.some((b) => b.from === from) || bands.length >= 200) return;
    bands.push({ from, rate });
  }
  if (!bands.length) {
    const labeled = labeledPrice(amountLabel(text, "单价") ?? "");
    if (
      !labeled ||
      (currency && labeled.currency && currency !== labeled.currency)
    )
      return;
    currency ??= labeled.currency;
    bands.push({ from: "0", rate: labeled.rate });
  }
  return { bands, currency, volume };
}

export const columnNames = {
  channel: "渠道",
  destination: "目的地",
  rate: "单价",
  from: "档位起点",
  minimum: "最低计费",
  days: "时效",
  tax: "包税",
  effectiveFrom: "生效日",
  effectiveTo: "结束日",
  contact: "联系人",
  currency: "币种",
  billing: "计费方式",
  divisor: "除数",
  extraFlat: "固定附加费",
  extraPerCarton: "每箱附加费",
  extraRate: "附加费率",
};

function headingParts(header: string) {
  const text = header.normalize("NFKC").trim();
  const parts =
    /^(.+?)\s*\(([^()]*)\)$/.exec(text) ??
    /^(.+?)\s+(\S+\s*\/\s*\S+|[a-z]{3}|人民币|美元|元|[$¥%‰]|kg|公斤|m3|立方米|方|百分比|百分数|小数)$/i.exec(
      text,
    );
  return { name: parts?.[1] ?? text, unit: parts?.[2].replace(/\s/g, "") };
}

export function autoMap(headers: string[]) {
  const found: Record<string, string> = {};
  for (const [key, name] of Object.entries(columnNames)) {
    const header = headers.find((h) => headingParts(h).name === name);
    if (header) found[key] = header;
  }
  return found;
}

function excelDay(value: string, date1904 = false) {
  if (/^\d{1,7}$/.test(value)) {
    // 1900 日期系统错误地包含了 2 月 29 日，无法映射到公历。
    const day = Number(value);
    if (!date1904 && (day === 60 || day === 0)) return value;
    const base = date1904
      ? Date.UTC(1904, 0, 1)
      : Date.UTC(1899, 11, day < 60 ? 31 : 30);
    const time = base + day * 86_400_000;
    if (time > Date.UTC(9999, 11, 31)) return value;
    return new Date(time).toISOString().slice(0, 10);
  }
  return value.replace(/^(\d{4})[/-](\d{1,2})[/-](\d{1,2})$/u, (_, y, m, d) =>
    [y, m.padStart(2, "0"), d.padStart(2, "0")].join("-"),
  );
}

function headingTerms(columns: Mapping["columns"]) {
  let currency: FreightFields["currency"] | undefined;
  let volume: boolean | undefined;
  for (const key of [
    "rate",
    "minimum",
    "from",
    "extraFlat",
    "extraPerCarton",
    "extraRate",
  ]) {
    const header = columns[key]?.normalize("NFKC");
    if (!header) continue;
    const { unit } = headingParts(header);
    if (
      key === "extraRate" &&
      (/[％%‰]|百分/.test(header) || (unit !== undefined && unit !== "小数"))
    )
      throw new FieldError(
        "请先将附加费率列统一为小数并注明小数，例如 3% 填 0.03。",
      );
    if (key === "extraRate") continue;
    if (!unit && /[/%]/.test(header))
      throw new FieldError(
        "请核对「" + header + "」的单位，例如单价（USD/kg）。",
      );
    if (!unit) continue;
    const parts =
      /^(USD|CNY|美元|人民币|元|[$¥])?\/?(kg|公斤|m3|立方米|方|箱)?$/i.exec(
        unit,
      );
    if (
      !parts ||
      (!parts[1] && !parts[2]) ||
      (parts[1] && (key === "minimum" || key === "from")) ||
      (parts[2] && key === "extraFlat") ||
      (parts[2] && key === "extraPerCarton" && parts[2] !== "箱") ||
      (parts[2] === "箱" && key !== "extraPerCarton")
    )
      throw new FieldError(
        "请核对「" +
          columns[key] +
          "」的单位。单价按公斤或立方米计费，固定费只标币种，每箱费可标注 USD/箱。",
      );
    const cur = currencyOf(parts[1]);
    if (currency && cur && cur !== currency)
      throw new FieldError("表头标明的币种不一致，请核对原表。");
    currency ??= cur;
    if (parts[2] && parts[2] !== "箱") {
      const byVolume = !/^(kg|公斤)$/i.test(parts[2]);
      if (volume !== undefined && volume !== byVolume)
        throw new FieldError("单价和计费数量的单位不一致，请核对原表。");
      volume = byVolume;
    }
  }
  return { currency, volume };
}

export function fromSheet(
  sheet: Sheet,
  { forwarder, columns }: Mapping,
  base: FreightFields,
): FreightFields[] {
  if (!forwarder.trim() || !columns.channel || !columns.rate)
    throw new FieldError("请填写货代并对应渠道和单价列。");
  if (Array.from(forwarder.trim()).length > 40 || /[|/]/.test(forwarder))
    throw new FieldError("货代最多 40 字，不能包含 | 或 /。");
  const mapped = Object.values(columns);
  if (new Set(mapped).size !== mapped.length)
    throw new FieldError("同一列不能重复使用。");
  for (const header of mapped)
    if (!sheet.headers.includes(header))
      throw new FieldError("缺少「" + header + "」列，请重新对应。");
  const heading = headingTerms(columns);
  const groups = new Map<string, FreightFields>();
  for (const [idx, row] of sheet.rows.entries()) {
    const read = (key: keyof typeof columnNames) =>
      row[sheet.headers.indexOf(columns[key])] ?? "";
    const f: FreightFields = {
      ...base,
      forwarder,
      channel: read("channel"),
      bands: [],
    };
    for (const key of [
      "destination",
      "minimum",
      "contact",
      "days",
      "divisor",
      "extraFlat",
      "extraPerCarton",
      "extraRate",
    ] as const)
      if (columns[key]) f[key] = read(key);
    if (columns.tax) f.tax = tax(read("tax"));
    if (columns.effectiveFrom)
      f.effectiveFrom = excelDay(read("effectiveFrom"), sheet.date1904);
    if (columns.effectiveTo)
      f.effectiveTo = excelDay(read("effectiveTo"), sheet.date1904);
    const currency = read("currency").toUpperCase();
    if (heading.currency) f.currency = heading.currency;
    if (currency) {
      if (currency === "人民币" || currency === "CNY") f.currency = "CNY";
      else if (currency === "美元" || currency === "USD") f.currency = "USD";
      else
        throw new FieldError(
          "数据第 " + (idx + 1) + " 行币种不明，请核对原表。",
        );
    }
    if (heading.currency && f.currency !== heading.currency)
      throw new FieldError(
        "数据第 " + (idx + 1) + " 行币种与表头不一致，请核对原表。",
      );
    const billing = read("billing");
    if (heading.volume && !billing && !f.divisor) f.billing = "m3";
    if (/^(方|立方米|m3|m³)$/i.test(billing)) f.billing = "m3";
    else if (/^(实重|不计抛|actual_kg)$/i.test(billing))
      f.billing = "actual_kg";
    else if (f.divisor || /^(计抛|体积重)$/i.test(billing)) f.billing = "kg";
    else if (billing && !/^(公斤|kg)$/i.test(billing))
      throw new FieldError(
        "数据第 " + (idx + 1) + " 行计费方式不明，请核对原表。",
      );
    if (heading.volume !== undefined && heading.volume !== (f.billing === "m3"))
      throw new FieldError(
        "数据第 " + (idx + 1) + " 行计费方式与表头单位不一致，请核对原表。",
      );
    const key = JSON.stringify(f);
    const match = groups.get(key) ?? f;
    match.bands.push({ from: read("from") || "0", rate: read("rate") });
    groups.set(key, match);
  }
  if (!groups.size || groups.size > 200)
    throw new FieldError("请每次导入 1–200 条报价。");
  return [...groups.values()];
}
