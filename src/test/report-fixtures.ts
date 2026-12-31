import type {
  BoardCard,
  LineView,
  Metric,
  ParamRefView,
  RuleCell,
} from "@/lib/amazon-ops";
import type {
  Competitor,
  CostCell,
  Figure,
  GateView,
  ReportContent,
  ReportDiff,
  ReportFirstBatch,
  ReportOverview,
  ReportVersion,
  ReportView,
  Scenario,
} from "@/lib/amazon-reports";

// 选品报告的合成样本，字段与 Rust 返回结构一致，数字只为界面测试服务。
const at = "2026-12-14T08:00:00.000Z";

export function param(key: string, version = 1): ParamRefView {
  return {
    id: `screen_rule.${key}`,
    version,
    table: "screen_rule",
    key,
    effectiveFrom: "2026-01-01",
    effectiveTo: null,
  };
}

function line(
  item: string,
  value: string,
  unit: string,
  ...params: ParamRefView[]
): LineView {
  return { item, value, unit, params };
}

function metric(name: string, value: string, unit: string): Metric {
  return {
    id: `metric-${name}`,
    name,
    value,
    unit,
    evidenceId: "evidence-1",
    calculationId: null,
    updatedBy: "agent:codex",
    updatedAt: at,
  };
}

function cell<T>(overrides: Partial<RuleCell<T>> = {}): RuleCell<T> {
  return {
    status: "pass",
    details: null,
    reasons: [],
    missing: [],
    lines: [],
    inputs: [],
    reviewKey: "reviewed",
    override: null,
    ...overrides,
  };
}

type ReadyFigure = Extract<Figure, { state: "ready" }>;

export function figure(
  key: string,
  label: string,
  value: string,
  unit: string,
  overrides: Partial<Pick<ReadyFigure, "source" | "estimated">> = {},
): ReadyFigure {
  return {
    key,
    label,
    value,
    unit,
    estimated: false,
    state: "ready",
    reason: null,
    source: {
      kind: "calculation",
      calculationId: "calc-cost",
      lines: [line(label, value, unit, param("cpc_price_multiple"))],
    },
    ...overrides,
  };
}

export function missing(key: string, label: string, reason: string): Figure {
  return {
    key,
    label,
    value: null,
    unit: "",
    estimated: false,
    state: "missing",
    reason,
    source: null,
  };
}

/** 成本格的全部费用项，代码、名称和顺序与平台一致。 */
const costFields = [
  ["freight", "单件头程", "4.2", "CNY"],
  ["transitDays", "时效", "12", "天"],
  ["arrivalOn", "到仓日", "2027-01-01", ""],
  ["duty", "关税", "0.18", "USD"],
  ["landed", "到岸成本", "1.93", "USD"],
  ["fulfillment", "FBA 配送费", "2.36", "USD"],
  ["commission", "佣金", "1.2", "USD"],
  ["breakEven", "盈亏平衡点", "5.49", "USD"],
  ["grossProfit", "毛利", "2.5", "USD"],
  ["grossMargin", "毛利率", "0.3125", "比例"],
  ["roi", "ROI", "1.2953", "比例"],
  ["storage", "单件在库仓储费", "0.11", "USD"],
  ["placement", "入库配置费", "0.21", "USD"],
  ["capitalCost", "资金占用成本", "0.07", "USD"],
  ["complete", "单件完整成本", "", "USD"],
  ["cashTied", "压款", "9800", "CNY"],
  ["purchaseCeiling", "采购价上限", "14.6", "CNY"],
] as const;

/** 默认只放四个费用项，让整页测试保持轻量；`all` 给出平台返回的 17 项。 */
export function costCell(
  channel: string,
  season: "offPeak" | "peak",
  complete: string,
  all = false,
): CostCell {
  const short = ["freight", "transitDays", "grossMargin", "complete"];
  const fields = costFields.filter(([field]) => all || short.includes(field));
  return {
    error: null,
    figures: fields.map(([field, label, value, unit]) =>
      figure(
        `cost.${channel}.${season}.${field}`,
        label,
        value || complete,
        unit,
        {
          source: {
            kind: "calculation",
            calculationId: "calc-cost",
            lines: [],
          },
        },
      ),
    ),
    lines: [
      line(
        `${channel}/${season === "peak" ? "peak" : "off_peak"}/单件完整成本`,
        complete,
        "USD",
        param("cost_rule", 3),
      ),
    ],
  };
}

function scenario(
  code: Scenario["code"],
  label: string,
  units: string,
  stressed: string,
): Scenario {
  const key = (field: string) => `scenario.${code}.${field}`;
  const source = {
    kind: "calculation" as const,
    calculationId: "calc-scenarios",
    costCalculationId: "calc-cost",
    lines: [
      line(`${label}/压力单件利润`, stressed, "USD"),
      line(
        "成本试算：示例空运/peak/单件完整成本",
        "5.88",
        "USD",
        param("cost_rule", 3),
      ),
    ],
  };
  return {
    code,
    label,
    units: figure(key("units"), "月销量", units, "件", {
      estimated: true,
      source: { kind: "rule", rule: "market" },
    }),
    base: [
      figure(key("base.unitProfit"), "单件利润", "2.1", "USD", { source }),
      figure(key("base.netMargin"), "净利率", "0.2628", "比例", { source }),
    ],
    stressed: [
      figure(key("stressed.unitProfit"), "单件利润", stressed, "USD", {
        source,
      }),
      figure(key("stressed.netMargin"), "净利率", "0.08", "比例", { source }),
    ],
  };
}

function competitor(rank: number, tier: Competitor["tier"]): Competitor {
  const source = { kind: "evidence" as const, evidenceId: "evidence-top100" };
  return {
    asin: `B0SAMPLE${String(rank).padStart(2, "0")}`,
    title: `合成竞品 ${rank}`,
    rank,
    tier,
    price: figure(`sample.${rank}.price`, "售价", `${9 + rank / 100}`, "USD", {
      source,
    }),
    monthlySales: figure(
      `sample.${rank}.monthlySales`,
      "近 30 天销量",
      String(5000 - rank * 40),
      "件",
      { source, estimated: true },
    ),
  };
}

const sectionTitles = {
  product: "产品基本情况",
  cost: "成本结构",
  competition: "需求与竞争",
  lifecycle: "生命周期",
  ip: "专利与商标",
  reviews: "评论分析",
} as const;

/** `airPeak` 是示例空运旺季的单件完整成本，用来做出两版之间的差异。 */
export function content(
  overrides: Partial<ReportContent> = {},
  airPeak = "5.88",
): ReportContent {
  const price = metric("price", "7.99", "USD");
  const cpc = metric("core_keyword_cpc", "0.62", "USD");
  const figures: Record<keyof typeof sectionTitles, Figure[]> = {
    product: [
      figure("product.price", "售价", "7.99", "USD", {
        source: { kind: "metric", metric: price },
      }),
    ],
    cost: [
      missing(
        "cost.searchPriceRange",
        "搜索结果前几页的售价区间",
        "当前数据源未提供，关键词数据还没有接入。",
      ),
    ],
    competition: [
      figure("competition.cpcMultiple", "CPC × 倍数", "6.2", "USD", {
        source: { kind: "rule", rule: "cpc" },
      }),
      missing(
        "competition.searchVolume",
        "核心词月搜索量",
        "当前数据源未提供，关键词数据还没有接入。",
      ),
    ],
    lifecycle: [
      figure("lifecycle.示例空运.transitDays", "示例空运 时效", "12", "天"),
      missing("lifecycle.latestShipOn", "最晚发货日", "未设置旺季开始日期。"),
    ],
    ip: [],
    reviews: [
      figure("reviews.rating", "评分", "4.4", "星", {
        source: { kind: "metric", metric: metric("rating", "4.4", "星") },
      }),
    ],
  };
  return {
    templateVersion: 3,
    candidate: {
      asin: "B0TEST0001",
      marketplace: "US",
      title: "硅胶烘焙垫",
    },
    product: {
      titleZh: "硅胶烘焙垫",
      titleEn: "Silicone baking mat",
      category: "Kitchen & Dining",
      notes: null,
      offerUrl: "https://detail.1688.com/offer/100000001.html",
    },
    shipOn: "2026-12-20",
    channel: "示例空运",
    dailySales: "20",
    peakStartOn: null,
    plannedSeason: "peak",
    sections: (
      Object.keys(sectionTitles) as (keyof typeof sectionTitles)[]
    ).map((code) => ({
      code,
      title: sectionTitles[code],
      analysis: {
        text: `${sectionTitles[code]}的分析文字。`,
        draftId: `draft-${code}`,
        updatedBy: "agent:codex",
        updatedAt: at,
        evidenceIds: ["evidence-1"],
        calculationIds: code === "cost" ? ["calc-cost"] : [],
      },
      figures: figures[code],
      notices: code === "ip" ? ["第一期须人工查询 USPTO 商标与专利。"] : [],
    })),
    checks: [
      {
        id: "check-essential",
        code: "essential",
        passed: true,
        reason: "厨房刚需",
        updatedBy: "agent:codex",
        updatedAt: at,
      },
    ],
    risks: [
      {
        id: "risk-1",
        code: "high_certification_or_ip_risk",
        label: "高门槛认证或侵权风险",
        level: "P2",
        decision: "continueWithConditions",
        status: "pass",
        note: null,
        evidenceId: "evidence-1",
        suggestionId: "suggestion-1",
        decidedReason: "外观由工厂自有，保留授权文件",
        version: 2,
        updatedBy: "human:local",
        updatedAt: at,
      },
    ],
    cost: {
      calculationId: "calc-cost",
      reason: null,
      warnings: [],
      rows: [
        {
          channel: "示例空运",
          offPeak: costCell("示例空运", "offPeak", "5.42"),
          peak: costCell("示例空运", "peak", airPeak),
        },
        {
          channel: "示例海运",
          offPeak: costCell("示例海运", "offPeak", "4.61"),
          peak: { error: "旺季报价已过期", figures: [], lines: [] },
        },
      ],
    },
    scenarios: {
      calculationId: "calc-scenarios",
      reason: null,
      shocks: [
        figure("scenario.shock.price", "售价", "-0.05", "比例"),
        figure("scenario.shock.returnRate", "退货率", "2", "个百分点"),
      ],
      rows: [
        scenario("conservative", "保守", "2730", "0.41"),
        scenario("target", "目标", "4095", "0.64"),
        scenario("upside", "上行", "5070", "0.71"),
      ],
    },
    sample: {
      evidenceId: "evidence-top100",
      reason: null,
      prices: [
        figure("sample.prices.min", "Top100 最低售价", "5.99", "USD", {
          source: { kind: "evidence", evidenceId: "evidence-top100" },
        }),
      ],
      competitors: [
        competitor(1, "head"),
        competitor(2, "head"),
        competitor(5, "head"),
        competitor(20, "mid"),
        competitor(30, "mid"),
        competitor(70, "tail"),
        competitor(90, "tail"),
      ],
    },
    rules: {
      market: cell({
        details: { tier: "small", top100Units: "61000", targetUnits: "4095" },
        lines: [
          line("保守情景月销量", "2730", "件", param("scenario_conservative")),
        ],
      }),
      concentration: cell({
        status: "exclude",
        reasons: ["品牌口径超过上限"],
        details: {
          listing: { ratio: "0.52", band: "review" },
          brand: { ratio: "0.63", band: "exclude" },
          seller: { ratio: "0.45", band: "acceptable" },
        },
        lines: [
          line(
            "品牌垄断系数",
            "0.63",
            "比例",
            param("concentration_review_max"),
          ),
        ],
      }),
      cpc: cell({
        inputs: ["price", "core_keyword_cpc"],
        lines: [line("CPC × 倍数", "6.2", "USD", param("cpc_price_multiple"))],
      }),
      amazonRetail: cell({ details: { retailInTop5: "0" } }),
      risk: cell(),
      finance: cell({ status: "notApplicable" }),
    },
    metrics: { price, core_keyword_cpc: cpc },
    ...overrides,
  };
}

const gateLabels = [
  "市场与站点",
  "场景与类目",
  "需求与关键词",
  "竞品",
  "产品定义",
  "准入与实现",
  "经济性",
  "综合评分",
  "测品",
];

/** 默认只有竞品门禁未通过；综合评分未打，测品未开始。 */
export function gates(
  overrides: Partial<Record<string, Partial<GateView>>> = {},
): GateView[] {
  const defaults: Record<string, Partial<GateView>> = {
    G1: { rules: ["market"] },
    G2: { rules: ["risk"] },
    G3: { rules: ["cpc"] },
    G4: {
      status: "exclude",
      reasons: ["垄断系数：品牌口径超过上限"],
      rules: ["concentration", "amazonRetail"],
    },
    G5: { reasons: ["未记录首发 SKU 方案，须人工核对。"] },
    G6: { rules: ["risk"] },
    G7: { rules: ["finance"] },
    G8: { status: "pending", reasons: ["尚未综合评分。"] },
    G9: {
      status: "notStarted",
      reasons: ["定款并采购后才开始测品，不影响定款。"],
    },
  };
  return gateLabels.map((label, index) => {
    const gate = `G${index + 1}` as GateView["gate"];
    return {
      gate,
      label,
      status: "pass",
      reasons: [],
      rules: [],
      ...defaults[gate],
      ...overrides[gate],
    };
  });
}

export const dimensions = [
  ["market_top5", "市场与 Top5", "20", "12"],
  ["demand_keywords", "需求与关键词", "15", "10"],
  ["competition_entry", "竞争与进入", "15", "10"],
  ["product_differentiation", "产品与差异化", "20", "12"],
  ["economics_cash", "经济性与现金流", "20", "12"],
  ["execution_compliance", "执行与合规", "10", "7"],
].map(([code, label, max, min]) => ({
  code,
  label,
  max,
  min,
  param: param("score_dimensions"),
}));

/** 默认总分 82，执行与合规 6 分低于最低分；`execution` 给 7 以上时 G8 通过。 */
export function score(execution = "6"): NonNullable<ReportView["score"]> {
  const scores = ["18", "13", "12", "17", "16", execution];
  const total = String(76 + Number(execution));
  return {
    calculationId: "calc-score",
    total,
    band: "conditional",
    g8Pass: Number(execution) >= 7,
    dimensions: dimensions.map(({ code, label, max, min }, index) => ({
      code,
      label,
      max,
      min,
      score: scores[index],
      meetsMin: Number(scores[index]) >= Number(min),
      reason: `${label}的打分依据`,
    })),
    lines: [line("综合评分", total, "分", param("score_dimensions"))],
    scoredBy: "human:local",
    scoredAt: at,
  };
}

export function version(overrides: Partial<ReportVersion> = {}): ReportVersion {
  return {
    id: "report-1",
    reportNo: 1,
    origin: "review",
    shipOn: "2026-12-20",
    channel: null,
    dailySales: null,
    createdBy: "platform",
    createdAt: at,
    ratings: 0,
    averageRating: null,
    total: null,
    band: null,
    ...overrides,
  };
}

export const task: ReportOverview["task"] = {
  id: "t1",
  title: "类目节点：Kitchen",
  stage: "reviewing",
  hold: null,
  version: 7,
};

export function card(overrides: Partial<BoardCard> = {}): BoardCard {
  return {
    id: "t1",
    title: "类目节点：Kitchen",
    input: { source: "category", value: "Kitchen" },
    status: "reviewing",
    hold: null,
    exception: null,
    holdNote: null,
    assignee: null,
    agent: null,
    version: 7,
    updatedBy: "agent:codex",
    updatedAt: at,
    candidates: 1,
    p2Pending: 0,
    ...overrides,
  };
}

export function overview(
  overrides: Partial<ReportOverview> = {},
): ReportOverview {
  return {
    task,
    access: "owner",
    candidates: [
      {
        candidateId: "c1",
        asin: "B0TEST0001",
        marketplace: "US",
        title: "硅胶烘焙垫",
        excluded: false,
        exclusionReasons: [],
        ruledOut: false,
        versions: [version()],
        decision: null,
        finalized: false,
      },
    ],
    ...overrides,
  };
}

export function report(overrides: Partial<ReportView> = {}): ReportView {
  return {
    version: version(),
    candidateId: "c1",
    task,
    access: "owner",
    latest: true,
    stale: false,
    shipPassed: false,
    lockedReason: null,
    content: content(),
    gates: gates(),
    dimensions,
    dimensionsReason: null,
    score: null,
    previousScore: null,
    conclusion: null,
    reviews: [],
    averageRating: null,
    decision: null,
    keepBlockers: [
      { code: "gateFailed", message: "门禁未通过，不能选「留」：G4 竞品。" },
    ],
    history: [],
    vetting: [],
    handoff: {
      competitorMin: 3,
      competitorMax: 7,
      plan: null,
      planReason: "还没有人保存过首批方案。",
      closed: false,
    },
    finalization: null,
    blockers: [{ code: "notKept", message: "还没有给出「留」的结论。" }],
    ...overrides,
  };
}

/** 已评分的报告：总分够，执行与合规低于最低分，G8 要人工判断。 */
export function scored(overrides: Partial<ReportView> = {}): ReportView {
  return report({
    gates: gates({
      G8: { status: "review", reasons: ["执行与合规 6 分，低于最低分 7。"] },
    }),
    score: score(),
    conclusion: {
      band: "eliminated",
      failedGates: ["G4"],
      openGates: ["G8", "G9"],
    },
    ...overrides,
  });
}

export function plan(
  overrides: Partial<ReportFirstBatch> = {},
): ReportFirstBatch {
  return {
    calculationId: "calc-plan",
    savedAt: at,
    savedBy: "human:local",
    units: 1540,
    batches: 2,
    shipments: [
      { number: 1, channel: "空运", units: 540, shipOn: "2026-12-20" },
      { number: 2, channel: "海运", units: 1000, shipOn: "2026-12-23" },
    ],
    peak: { value: "42300", unit: "CNY" },
    cap: { value: "50000", unit: "CNY" },
    completePerUnit: { value: "5.31", unit: "USD" },
    finalizable: true,
    stale: false,
    reasons: [],
    lines: [line("资金占用最高点", "42300", "CNY", param("funding_cap_cny"))],
    ...overrides,
  };
}

/** 已给出「留」的结论，门禁和清单齐全，可以定款。 */
export function kept(overrides: Partial<ReportView> = {}): ReportView {
  return report({
    task: { ...task, stage: "vetting", version: 9 },
    gates: gates({
      G4: { status: "pass", reasons: [] },
      G8: { status: "pass", reasons: [] },
    }),
    score: score("8"),
    conclusion: { band: "conditional", failedGates: [], openGates: ["G9"] },
    keepBlockers: [],
    decision: {
      id: "decision-1",
      reportId: "report-1",
      reportNo: 1,
      decision: "keep",
      reason: "差异化明显",
      decidedBy: "human:local",
      decidedAt: at,
    },
    vetting: [
      {
        id: "vetting-1",
        version: 1,
        code: "trialListing",
        label: "试发布观察 2–3 天",
        done: false,
        note: "",
        updatedBy: "human:local",
        updatedAt: at,
      },
    ],
    handoff: {
      competitorMin: 3,
      competitorMax: 7,
      plan: plan(),
      planReason: null,
      closed: false,
    },
    blockers: [],
    ...overrides,
  });
}

export function diff(overrides: Partial<ReportDiff> = {}): ReportDiff {
  return {
    base: version(),
    target: version({ id: "report-2", reportNo: 2, origin: "rateUpdate" }),
    figures: [
      // 生成条件也列出变化，它是人选的，没有出处。
      {
        key: "options.shipOn",
        label: "计划发货日",
        group: "生成条件",
        before: {
          value: "2026-12-20",
          unit: "",
          state: "ready",
          reason: null,
          params: [],
          paramsRecorded: true,
        },
        after: {
          value: "2027-01-10",
          unit: "",
          state: "ready",
          reason: null,
          params: [],
          paramsRecorded: true,
        },
      },
      {
        key: "cost.示例空运.peak.complete",
        label: "单件完整成本",
        group: "成本结构 · 示例空运 · 旺季",
        before: {
          value: "5.88",
          unit: "USD",
          state: "ready",
          reason: null,
          params: [
            { ...param("freight_air"), id: "old", effectiveTo: "2027-01-10" },
          ],
          paramsRecorded: true,
        },
        after: {
          value: "6.12",
          unit: "USD",
          state: "ready",
          reason: null,
          // 新一段费率另起一行，版本号也从 1 开始，要靠生效日期区分。
          params: [
            {
              ...param("freight_air"),
              id: "new",
              effectiveFrom: "2027-01-10",
            },
          ],
          paramsRecorded: true,
        },
      },
      // 新版算不出来的数字只在旧版有，它引用过的参数不算变化。
      {
        key: "scenario.target.base.unitProfit",
        label: "单件利润",
        group: "三档情景 · 目标 · 基准",
        before: {
          value: "2.1",
          unit: "USD",
          state: "ready",
          reason: null,
          params: [param("sensitivity_price_change")],
          paramsRecorded: true,
        },
        after: null,
      },
      {
        key: "competition.searchVolume",
        label: "核心词月搜索量",
        group: "需求与竞争",
        before: {
          value: null,
          unit: "",
          state: "missing",
          reason: "当前数据源未提供，关键词数据还没有接入。",
          params: [],
          paramsRecorded: true,
        },
        after: null,
      },
      // 不在报告正文里的数字，出处是那一版的财务规则。
      {
        key: "finance.paybackDays",
        label: "回款周期",
        group: "微小市场财务",
        before: {
          value: "50",
          unit: "天",
          state: "ready",
          reason: null,
          params: [param("microPlan")],
          paramsRecorded: true,
        },
        after: {
          value: "55",
          unit: "天",
          state: "ready",
          reason: null,
          params: [param("microPlan", 2)],
          paramsRecorded: true,
        },
      },
    ],
    gates: [
      {
        gate: "G7",
        label: "经济性",
        before: "pass",
        after: "review",
        beforeReasons: [],
        afterReasons: ["压力下单件利润不为正。"],
      },
      // 状态没变，放行理由变了。
      {
        gate: "G4",
        label: "竞品",
        before: "pass",
        after: "pass",
        beforeReasons: ["垄断系数已放行：头部品牌即将退出"],
        afterReasons: ["垄断系数已放行：已和新品牌谈好授权"],
      },
    ],
    texts: [
      {
        section: "cost",
        title: "成本结构",
        before: "旧的成本分析。",
        after: "新的成本分析。",
      },
      // 只给出有变化的部分，新增的内容在旧版没有对应文字。
      {
        section: "ip",
        title: "专利与商标",
        before: null,
        after: "风险 P2 高门槛认证或侵权风险：有条件继续",
      },
    ],
    params: {
      before: [param("top5_target_factor")],
      after: [param("top5_target_factor", 2)],
    },
    unchanged: 41,
    identical: false,
    assessments: null,
    ...overrides,
  };
}
