// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as ops from "@/lib/amazon-ops";
import * as api from "@/lib/amazon-reports";
import type { Figure, ReportView } from "@/lib/amazon-reports";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import * as sample from "@/test/report-fixtures";
import { chooseSelectOption } from "@/test/select";
import { Reports } from "./Reports";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
  getEvidence: vi.fn(),
  getCalculationSource: vi.fn(),
}));
vi.mock("@/lib/amazon-reports", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-reports")>()),
  getReportOverview: vi.fn(),
  getReport: vi.fn(),
  compareReports: vi.fn(),
  generateReport: vi.fn(),
  scoreReport: vi.fn(),
  reviewReport: vi.fn(),
  concludeReport: vi.fn(),
  updateVettingItem: vi.fn(),
  finalizeCandidate: vi.fn(),
}));

const openShortlist = vi.fn();

function renderPage(taskId?: string) {
  return render(
    <UnsavedChangesProvider>
      <Reports initialTaskId={taskId} onOpenShortlist={openShortlist} />
    </UnsavedChangesProvider>,
  );
}

/** 打开一份报告并等它显示。 */
async function show(view: ReportView = sample.report()) {
  vi.mocked(api.getReport).mockResolvedValue(view);
  const user = userEvent.setup({ delay: null });
  renderPage();
  await screen.findByRole("heading", { name: "综合评分" });
  return user;
}

const region = (name: string) => screen.getByRole("region", { name });
/** 整页有近百个数字按钮，逐个算名称很慢，知道在哪一部分时只在那里找。 */
const press = (name: string | RegExp, part?: string) =>
  (part ? within(region(part)) : screen).getByRole("button", { name });
/** 等写入后的重读结束，按钮重新可用。 */
const ready = (name: string, part: string) =>
  waitFor(() =>
    expect(press(name, part)).toHaveAttribute("aria-disabled", "false"),
  );

beforeEach(() => {
  vi.mocked(ops.listBoard).mockResolvedValue([sample.card()]);
  vi.mocked(api.getReportOverview).mockResolvedValue(sample.overview());
  vi.mocked(api.getReport).mockResolvedValue(sample.report());
  vi.mocked(ops.getCalculationSource).mockResolvedValue({
    id: "calc-cost",
    kind: "cost.estimate",
    asOf: "2026-12-20",
    paramRefs: [],
    calculatedBy: "platform",
    calculatedAt: "2026-12-14T08:00:00.000Z",
  });
  vi.mocked(ops.getEvidence).mockResolvedValue({
    id: "evidence-1",
    source: "sellersprite",
    tool: "asin_detail",
    fetchedAt: "2026-12-10T08:00:00.000Z",
    device: "mac",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows loading, a failure with retry, then the empty state", async () => {
  const user = userEvent.setup({ delay: null });
  vi.mocked(ops.listBoard)
    .mockRejectedValueOnce("运营数据操作失败，请重试。")
    .mockResolvedValueOnce([sample.card({ candidates: 0 })]);
  renderPage();
  expect(screen.getByRole("status")).toHaveTextContent("正在读取选品任务");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取选品任务失败：运营数据操作失败",
  );
  await user.click(press("重试"));
  expect(await screen.findByText(/还没有带候选产品的选品任务/)).toBeVisible();
  expect(api.getReportOverview).not.toHaveBeenCalled();
});

it("opens the newest report of the first task that reached review", async () => {
  vi.mocked(ops.listBoard).mockResolvedValue([
    sample.card({ id: "t0", title: "初筛任务", status: "screening" }),
    sample.card(),
  ]);
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      candidates: [
        {
          ...sample.overview().candidates[0],
          versions: [
            sample.version({ id: "report-2", reportNo: 2 }),
            sample.version(),
          ],
        },
      ],
    }),
  );
  await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  expect(api.getReportOverview).toHaveBeenCalledWith("t1");
  expect(api.getReport).toHaveBeenCalledWith("report-2");
  expect(
    screen
      .getAllByRole("heading", { level: 2 })
      .map((heading) => heading.textContent)
      .filter((text) => /^\d\. /.test(text ?? "")),
  ).toEqual([
    "1. 产品基本情况",
    "2. 成本结构",
    "3. 需求与竞争",
    "4. 生命周期",
    "5. 专利与商标",
    "6. 评论分析",
  ]);
  expect(region("6. 评论分析")).toHaveTextContent("评论分析的分析文字。");
});

it("opens the task that the board asked for", async () => {
  vi.mocked(ops.listBoard).mockResolvedValue([
    sample.card(),
    sample.card({ id: "t2", title: "关键词：mat" }),
  ]);
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ task: { ...sample.task, id: "t2" } }),
  );
  renderPage("t2");
  await screen.findByRole("heading", { name: "综合评分" });
  expect(api.getReportOverview).toHaveBeenCalledTimes(1);
  expect(api.getReportOverview).toHaveBeenCalledWith("t2");
});

it("keeps the last report readable and stops writes when a refresh fails", async () => {
  const user = await show();
  vi.mocked(api.getReportOverview).mockRejectedValueOnce({
    code: "OPS_REPORT_UNAVAILABLE",
    message: "运营数据操作失败，请重试。",
  });
  await user.click(press("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：运营数据操作失败，请重试。下面是上次读取的内容。",
  );
  expect(region("6. 评论分析")).toBeVisible();
  const add = press("添加评分", "团队评审");
  expect(add).toHaveAttribute("aria-disabled", "true");
  await user.click(add);
  expect(screen.queryByLabelText("评审人姓名（自填）")).not.toBeInTheDocument();
});

it("ignores a report that arrives after another candidate was chosen", async () => {
  const [first] = sample.overview().candidates;
  const second = {
    ...first,
    candidateId: "c2",
    asin: "B0TEST0002",
    title: "硅胶刮刀",
    versions: [sample.version({ id: "report-c2" })],
  };
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ candidates: [first, second] }),
  );
  let answer!: (view: ReportView) => void;
  const late = new Promise<ReportView>((resolve) => (answer = resolve));
  const reply = {
    "report-1": late,
    "report-c2": Promise.resolve(
      sample.report({
        candidateId: "c2",
        version: sample.version({ id: "report-c2" }),
        content: sample.content({
          candidate: {
            asin: "B0TEST0002",
            marketplace: "US",
            title: "硅胶刮刀",
          },
          product: { ...sample.content().product, titleZh: "硅胶刮刀" },
        }),
      }),
    ),
  } as Record<string, Promise<ReportView>>;
  await show();
  vi.mocked(api.getReport).mockImplementation((id) => reply[id]);
  await userEvent.click(press("刷新"));
  await chooseSelectOption("候选产品", "硅胶刮刀 · B0TEST0002");
  expect(
    await screen.findByRole("heading", { name: /硅胶刮刀/ }),
  ).toBeVisible();
  await act(async () => answer(sample.report()));
  expect(screen.getByRole("heading", { name: /硅胶刮刀/ })).toBeVisible();
  expect(
    screen.queryByRole("heading", { name: /硅胶烘焙垫/ }),
  ).not.toBeInTheDocument();
});

it("explains why a candidate has no report and only offers one in review", async () => {
  const [candidate] = sample.overview().candidates;
  const waiting = { ...candidate, versions: [] };
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      task: { ...sample.task, stage: "reporting" },
      candidates: [waiting],
    }),
  );
  const user = userEvent.setup({ delay: null });
  renderPage();
  expect(await screen.findByText(/任务还在「报告生成中」/)).toBeVisible();
  expect(
    screen.queryByRole("button", { name: "生成报告" }),
  ).not.toBeInTheDocument();
  expect(api.getReport).not.toHaveBeenCalled();

  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ candidates: [{ ...waiting, excluded: true }] }),
  );
  await user.click(press("刷新"));
  expect(await screen.findByText(/被风险规则排除，不生成报告/)).toBeVisible();

  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ candidates: [waiting] }),
  );
  await user.click(press("刷新"));
  await user.click(await screen.findByRole("button", { name: "生成报告" }));
  vi.mocked(api.generateReport).mockResolvedValue({
    id: "report-1",
    reportNo: 1,
    created: true,
  });
  vi.mocked(api.getReportOverview).mockResolvedValue(sample.overview());
  const date = screen.getByRole("textbox", { name: "计划发货日期" });
  await user.clear(date);
  await user.type(date, "2026-12-20");
  await user.click(press("生成"));
  expect(api.generateReport).toHaveBeenCalledWith("c1", {
    shipOn: "2026-12-20",
    channel: null,
    dailySales: null,
    peakStartOn: null,
  });
  // 原来的按钮已经不在，焦点落到新报告的标题上。
  expect(
    await screen.findByRole("heading", { name: /硅胶烘焙垫/ }),
  ).toHaveFocus();
  expect(screen.getByText("已生成第 1 版。")).toBeVisible();
});

it("makes every ready number open its source and never shows a gap as zero", async () => {
  const user = await show();
  const content = sample.content();
  const figures: Figure[] = [
    ...content.sections.flatMap((section) => section.figures),
    ...content.cost.rows.flatMap((row) => [
      ...row.offPeak.figures,
      ...row.peak.figures,
    ]),
    ...content.scenarios.shocks,
    ...content.scenarios.rows.flatMap((row) => [
      row.units,
      ...row.base,
      ...row.stressed,
    ]),
    ...content.sample.prices,
    ...content.sample.competitors.flatMap((item) => [
      item.price,
      item.monthlySales,
    ]),
  ];
  const ready = figures.filter((figure) => figure.state === "ready");
  const body = screen.getByTestId("report-sections");
  expect(body.querySelectorAll("[data-figure]")).toHaveLength(figures.length);
  expect(body.querySelectorAll("[data-figure] button")).toHaveLength(
    ready.length,
  );
  // 首批方案不在快照里，没有方案时写明原因。
  expect(region("2. 成本结构")).toHaveTextContent(
    "首批分批方案的单件完整成本缺数据：尚未保存首批备货方案。",
  );
  const gap = within(region("3. 需求与竞争"))
    .getByText("核心词月搜索量")
    .closest("div")!;
  expect(gap).toHaveTextContent("缺数据");
  expect(gap).toHaveTextContent("关键词数据还没有接入");
  expect(gap).not.toHaveTextContent("0");

  const price = press(
    "产品基本情况 售价 7.99 USD：查看出处",
    "1. 产品基本情况",
  );
  await user.click(price);
  expect(
    await screen.findByText(/sellersprite · asin_detail/),
  ).toBeInTheDocument();
  await user.keyboard("{Escape}");
  expect(price).toHaveFocus();
});

it("compares one cost item across channels and seasons in a row", async () => {
  const { cost } = sample.content();
  const [air, sea] = cost.rows;
  await show(
    sample.report({
      content: sample.content({
        cost: {
          ...cost,
          rows: [
            {
              ...air,
              offPeak: sample.costCell("示例空运", "offPeak", "5.42", true),
              peak: sample.costCell("示例空运", "peak", "5.88", true),
            },
            {
              ...sea,
              offPeak: sample.costCell("示例海运", "offPeak", "4.61", true),
            },
          ],
        },
      }),
    }),
  );
  const matrix = within(region("各渠道淡旺季成本与利润"));
  // 费用项有 17 个，放在行上，窄窗口里也能并排看各渠道。
  expect(matrix.getAllByRole("row")).toHaveLength(2 + 17);
  const complete = matrix.getByRole("row", { name: /^单件完整成本/ });
  expect(
    within(complete)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["5.42 USD", "5.88 USD", "4.61 USD"]);
  expect(
    matrix.getAllByRole("columnheader").map((header) => header.textContent),
  ).toEqual([
    "费用项",
    "示例空运",
    "示例海运",
    "淡季",
    "旺季（计划）",
    "淡季",
    "旺季",
  ]);
  expect(matrix.getByText("旺季报价已过期")).toBeVisible();
});

it("keeps every reason when no channel can be priced", async () => {
  const failed = (error: string) => ({ error, figures: [], lines: [] });
  const { cost } = sample.content();
  await show(
    sample.report({
      content: sample.content({
        cost: {
          ...cost,
          rows: [
            {
              channel: "示例空运",
              offPeak: failed("缺少空运报价"),
              peak: failed("旺季报价已过期"),
            },
          ],
        },
      }),
    }),
  );
  const matrix = region("各渠道淡旺季成本与利润");
  expect(matrix).toHaveTextContent("缺少空运报价");
  expect(matrix).toHaveTextContent("旺季报价已过期");
});

it("groups the price gap with the competitor price range", async () => {
  await show();
  const prices = screen
    .getByRole("heading", { name: "竞品价格区间" })
    .closest("div")!;
  expect(prices).toHaveTextContent("Top100 最低售价5.99 USD");
  expect(prices).toHaveTextContent(
    "搜索结果前几页的售价区间缺数据当前数据源未提供",
  );
});

it("opens the calculation lines and parameter versions behind a cost", async () => {
  const user = await show();
  const cost = region("2. 成本结构");
  await user.click(
    within(cost).getByRole("button", {
      name: "示例空运 旺季 单件完整成本 5.88 USD：查看出处",
    }),
  );
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("5.88 USD");
  expect(dialog).toHaveTextContent("示例空运/peak/单件完整成本：5.88 USD");
  expect(dialog).toHaveTextContent("screen_rule/cost_rule 第 3 版");
  expect(
    await within(dialog).findByText(/平台计算（cost\.estimate/),
  ).toBeVisible();
  expect(ops.getCalculationSource).toHaveBeenCalledWith("calc-cost");
});

it("shows three scenarios with all seven shocks applied at once", async () => {
  await show();
  const table = region("三档销售情景");
  const row = (name: RegExp) => within(table).getByRole("row", { name });
  expect(row(/目标 基准/)).toHaveTextContent("4,095 件");
  expect(row(/目标 基准/)).toHaveTextContent("26.3%");
  expect(row(/上行 七项同时冲击/)).toHaveTextContent("0.71 USD");
  const cost = region("2. 成本结构");
  expect(cost).toHaveTextContent("售价 -5%");
  expect(cost).toHaveTextContent("退货率 +2 个百分点");
});

it("names every gate status and opens the rules behind a gate", async () => {
  const user = await show();
  const gates = within(region("门禁 G1–G9")).getAllByRole("listitem");
  expect(gates).toHaveLength(9);
  expect(gates[3]).toHaveTextContent("G4竞品未通过");
  expect(gates[7]).toHaveTextContent("G8综合评分待处理");
  expect(gates[8]).toHaveTextContent("G9测品未开始");
  await user.click(press("G4 竞品 未通过：查看依据", "门禁 G1–G9"));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("垄断系数：品牌口径超过上限");
  expect(dialog).toHaveTextContent("品牌垄断系数：0.63 比例");
  expect(dialog).toHaveTextContent("Amazon 自营");
  await user.keyboard("{Escape}");
  expect(press("G4 竞品 未通过：查看依据", "门禁 G1–G9")).toHaveFocus();
  // 同一条风险规则支撑 G2 和 G6，G6 看的是 P2，不能写成 P0/P1。
  await user.click(press("G6 准入与实现 通过：查看依据", "门禁 G1–G9"));
  expect(
    within(screen.getByRole("dialog")).getByRole("heading", {
      name: "风险分级",
    }),
  ).toBeVisible();
});

it("shows six dimensions with minimums, the total and the band", async () => {
  await show(
    sample.report({
      score: sample.score(),
      conclusion: {
        band: "eliminated",
        failedGates: ["G4"],
        openGates: ["G8", "G9"],
      },
    }),
  );
  const card = region("综合评分");
  const rows = within(card).getAllByRole("row").slice(1);
  expect(rows).toHaveLength(6);
  expect(rows[0]).toHaveTextContent("市场与 Top518 / 20");
  expect(rows[0]).toHaveTextContent("达标");
  expect(rows[5]).toHaveTextContent("执行与合规6 / 10");
  expect(rows[5]).toHaveTextContent("低于最低分");
  // 硬门槛失败，82 分也判淘汰。
  expect(card).toHaveTextContent("淘汰");
  expect(card).toHaveTextContent("82 分");
  expect(card).toHaveTextContent("未通过：G4 竞品");
  expect(card).toHaveTextContent("不能抵消");
  expect(card).toHaveTextContent("还没有通过：G8 综合评分");
  // 测品在采购之后，不算这里的待办。
  expect(card).not.toHaveTextContent("G9");
});

it("says where to load the scoring rules when none are in effect", async () => {
  await show(
    sample.report({
      dimensions: [],
      dimensionsReason:
        "2026-12-20 没有已生效的参数 screen_rule/score_dimensions",
    }),
  );
  const card = region("综合评分");
  expect(within(card).getByRole("alert")).toHaveTextContent(
    "评分规则不可用：2026-12-20 没有已生效的参数 screen_rule/score_dimensions。请在选品简化表载入默认规则，或核对参数的生效期。",
  );
  expect(press("评分", "综合评分")).toHaveAttribute("aria-disabled", "true");
});

it("does not call a low score a hard gate that can be released", async () => {
  const user = await show(
    sample.report({
      gates: sample.gates({
        G4: { status: "pass", reasons: [] },
        G8: { status: "exclude", reasons: ["总分 52，落入淘汰档。"] },
      }),
      score: { ...sample.score(), total: "52", band: "eliminated" },
      conclusion: {
        band: "eliminated",
        failedGates: ["G8"],
        openGates: ["G9"],
      },
    }),
  );
  const card = region("综合评分");
  expect(card).toHaveTextContent("未通过：G8 综合评分");
  expect(card).not.toHaveTextContent("硬门槛");
  await user.click(press("给出结论", "负责人结论"));
  const verdict = region("负责人结论");
  expect(verdict).toHaveTextContent("G8 综合评分 未通过，不能选「留」");
  // 评分低要重新评分，不能在简化表里放行。
  expect(verdict).not.toHaveTextContent("放行");
});

it("validates six scores with reasons and leaves the total to the platform", async () => {
  const user = await show();
  const card = region("综合评分");
  expect(card).toHaveTextContent("未评分");
  await user.click(press("评分", "综合评分"));
  await user.click(press("保存评分", "综合评分"));
  expect(within(card).getByRole("alert")).toHaveTextContent(
    "请填写「市场与 Top5」的得分，范围 0 到 20。",
  );
  const max = [20, 15, 15, 20, 20, 10];
  for (const [index, { label }] of sample.dimensions.entries()) {
    await user.type(
      screen.getByLabelText(`${label} 得分（0–${max[index]}）`),
      index === 0 ? "21" : "9.5",
    );
    await user.type(screen.getByLabelText(`${label} 理由`), "有依据");
  }
  await user.click(press("保存评分", "综合评分"));
  expect(within(card).getByRole("alert")).toHaveTextContent("市场与 Top5");
  expect(api.scoreReport).not.toHaveBeenCalled();
  const first = screen.getByLabelText("市场与 Top5 得分（0–20）");
  await user.clear(first);
  await user.type(first, "18");
  await user.click(press("保存评分", "综合评分"));
  expect(api.scoreReport).toHaveBeenCalledWith(
    "report-1",
    sample.dimensions.map(({ code }, index) => ({
      code,
      score: index === 0 ? "18" : "9.5",
      reason: "有依据",
    })),
  );
  expect(api.getReport).toHaveBeenCalledTimes(2);
  expect(press("评分", "综合评分")).toHaveFocus();
});

it("prefills the previous version's scores without saving them", async () => {
  const user = await show(
    sample.report({
      previousScore: {
        reportNo: 1,
        scores: sample.score().dimensions,
      },
    }),
  );
  await user.click(press("评分", "综合评分"));
  expect(screen.getByLabelText("市场与 Top5 得分（0–20）")).toHaveValue("18");
  expect(region("综合评分")).toHaveTextContent("已带入第 1 版的评分");
  expect(api.scoreReport).not.toHaveBeenCalled();
});

function twoVersions() {
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      candidates: [
        {
          ...sample.overview().candidates[0],
          versions: [
            sample.version({
              id: "report-2",
              reportNo: 2,
              origin: "rateUpdate",
            }),
            sample.version(),
          ],
        },
      ],
    }),
  );
}

it("compares two versions and names the parameter versions that changed", async () => {
  twoVersions();
  const latest = sample.report({
    version: sample.version({ id: "report-2", reportNo: 2 }),
    content: sample.content({}, "6.12"),
  });
  const user = await show(latest);
  vi.mocked(api.getReport).mockResolvedValue(sample.report());
  vi.mocked(api.compareReports)
    .mockRejectedValueOnce("运营数据操作失败，请重试。")
    .mockResolvedValue(sample.diff());
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "对比失败：运营数据操作失败",
  );
  await user.click(press("重新对比", "版本对比"));
  const panel = region("版本对比");
  expect(await within(panel).findByText("第 1 版 → 第 2 版")).toBeVisible();
  expect(api.compareReports).toHaveBeenLastCalledWith("report-1", "report-2");
  const changed = within(panel).getByRole("row", { name: /单件完整成本/ });
  expect(changed).toHaveTextContent("5.88 USD");
  expect(changed).toHaveTextContent("6.12 USD");
  expect(changed).toHaveTextContent(
    "screen_rule/freight_air 第 1 版（2026-01-01 起） → 第 1 版（2027-01-10 起）",
  );
  expect(
    within(panel).getByRole("row", { name: /核心词月搜索量/ }),
  ).toHaveTextContent("本版没有这一项");
  const gone = within(panel).getByRole("row", { name: /单件利润/ });
  expect(gone).toHaveTextContent("本版没有这一项");
  expect(gone).not.toHaveTextContent("未引用");
  expect(panel).toHaveTextContent("G7 经济性：通过 → 需人工判断");
  expect(panel).toHaveTextContent("另有 41 个数字没有变化");
  expect(panel).toHaveTextContent("新的成本分析。");
  expect(panel).toHaveTextContent("没有对应的文字");
  const condition = within(panel).getByRole("row", { name: /计划发货日/ });
  expect(condition).toHaveTextContent("2026-12-202027-01-10");
  expect(within(condition).queryByRole("button")).not.toBeInTheDocument();
  // 旧版的数字打开的是旧版自己的出处。
  await user.click(
    within(changed).getByRole("button", { name: /^第 1 版 .*5\.88 USD/ }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "示例空运/peak/单件完整成本：5.88 USD",
  );
});

it("generates a version for another plan and says when nothing changed", async () => {
  const user = await show();
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  await chooseSelectOption("头程渠道", "示例海运");
  await user.type(screen.getByLabelText("目标日销"), "0");
  await user.click(press("生成", "硅胶烘焙垫"));
  expect(screen.getByRole("alert")).toHaveTextContent("目标日销应为正数");
  await user.clear(screen.getByLabelText("目标日销"));
  await user.type(screen.getByLabelText("目标日销"), "20");
  vi.mocked(api.generateReport).mockResolvedValue({
    id: "report-1",
    reportNo: 1,
    created: false,
  });
  await user.click(press("生成", "硅胶烘焙垫"));
  expect(api.generateReport).toHaveBeenCalledWith("c1", {
    shipOn: "2026-12-20",
    channel: "示例海运",
    dailySales: "20",
    peakStartOn: null,
  });
  expect(
    await screen.findByText("内容与第 1 版相同，没有新增版本。"),
  ).toBeVisible();
  expect(press("生成新版本", "硅胶烘焙垫")).toHaveFocus();
});

it("flags stale and superseded versions and opens the shortlist with the same plan", async () => {
  twoVersions();
  const reason = "这不是最新版，请在最新版上操作。";
  const old = sample.report({ latest: false, lockedReason: reason });
  const latest = sample.report({
    version: sample.version({ id: "report-2", reportNo: 2 }),
    stale: true,
  });
  vi.mocked(api.getReport).mockImplementation(async (id) =>
    id === "report-1" ? old : latest,
  );
  const user = userEvent.setup({ delay: null });
  renderPage();
  expect(await screen.findByText(/生成之后，数据或参数有变化/)).toBeVisible();
  await user.click(press("打开选品简化表"));
  expect(openShortlist).toHaveBeenCalledWith({
    taskId: "t1",
    asOf: "2026-12-20",
    channel: null,
    dailySales: null,
  });
  await chooseSelectOption("版本", "第 1 版 · 2026-12-20 发货");
  expect(await screen.findByText(/正在看第 1 版，最新是第 2 版/)).toBeVisible();
  expect(press("添加评分", "团队评审")).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  expect(press("评分", "综合评分")).toHaveAttribute("aria-disabled", "true");
  await user.click(press("看最新版", "硅胶烘焙垫"));
  expect(await screen.findByText(/生成之后，数据或参数有变化/)).toBeVisible();
});

it("asks to confirm an older verdict again only on the newest version", async () => {
  twoVersions();
  const { decision } = sample.kept();
  const stale = "这个结论不是针对本版给出的";
  await show(
    sample.kept({
      version: sample.version({ id: "report-2", reportNo: 2 }),
      decision,
    }),
  );
  expect(region("负责人结论")).toHaveTextContent("针对第 1 版");
  expect(region("负责人结论")).toHaveTextContent(stale);
  vi.mocked(api.getReport).mockResolvedValue(
    sample.kept({
      latest: false,
      lockedReason: "这不是最新版，请在最新版上操作。",
      decision: { ...decision!, reportId: "report-2", reportNo: 2 },
    }),
  );
  await chooseSelectOption("版本", "第 1 版 · 2026-12-20 发货");
  expect(await screen.findByText(/正在看第 1 版，最新是第 2 版/)).toBeVisible();
  expect(region("负责人结论")).toHaveTextContent("针对第 2 版");
  expect(region("负责人结论")).not.toHaveTextContent(stale);
});

it("collects self-declared ratings and edits one with its version", async () => {
  const existing = {
    id: "review-1",
    version: 3,
    reviewer: "评审人甲",
    rating: 4,
    comment: "价格有优势",
    updatedAt: "2026-12-15T08:00:00.000Z",
  };
  const user = await show(
    sample.report({ reviews: [existing], averageRating: "4" }),
  );
  const panel = region("团队评审");
  expect(panel).toHaveTextContent("平均 4 分（1 人）");
  expect(panel).toHaveTextContent("姓名由填写人自填，未经登录核实");
  await user.click(press("添加评分", "团队评审"));
  await user.click(press("保存", "团队评审"));
  expect(within(panel).getByRole("alert")).toHaveTextContent("请填写评审人");
  await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
  await user.click(press("保存", "团队评审"));
  expect(within(panel).getByRole("alert")).toHaveTextContent(
    "请选择 1 到 5 分",
  );
  await user.click(screen.getByRole("radio", { name: "5" }));
  await user.click(press("保存", "团队评审"));
  expect(within(panel).getByRole("alert")).toHaveTextContent(
    "「评审人甲」在本版已有评分",
  );
  const name = screen.getByLabelText("评审人姓名（自填）");
  await user.clear(name);
  await user.type(name, " 评审人乙 ");
  await user.click(press("保存", "团队评审"));
  expect(api.reviewReport).toHaveBeenLastCalledWith({
    reportId: "report-1",
    reviewer: "评审人乙",
    rating: 5,
    comment: "",
    version: null,
  });
  await ready("修改评审人甲的评分", "团队评审");
  await user.click(press("修改评审人甲的评分", "团队评审"));
  expect(screen.getByLabelText("评审人姓名（自填）")).toHaveAttribute(
    "readonly",
  );
  await user.click(screen.getByRole("radio", { name: "2" }));
  await user.click(press("保存", "团队评审"));
  expect(api.reviewReport).toHaveBeenLastCalledWith({
    reportId: "report-1",
    reviewer: "评审人甲",
    rating: 2,
    comment: "价格有优势",
    version: 3,
  });
  expect(press("修改评审人甲的评分", "团队评审")).toHaveFocus();
});

it("asks before an unsaved rating is lost to another selection", async () => {
  twoVersions();
  const user = await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  await user.click(press("添加评分", "团队评审"));
  await user.click(screen.getByRole("radio", { name: "3" }));
  await chooseSelectOption("版本", "第 1 版 · 2026-12-20 发货");
  expect(screen.getByRole("dialog")).toHaveTextContent("有未保存的内容");
  await user.click(press("继续编辑"));
  expect(screen.getByRole("radio", { name: "3" })).toBeChecked();
  expect(api.getReport).toHaveBeenCalledTimes(1);
});

it("does not send a rating twice when only the refresh after it failed", async () => {
  const user = await show();
  await user.click(press("添加评分", "团队评审"));
  await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
  await user.click(screen.getByRole("radio", { name: "4" }));
  vi.mocked(api.reviewReport).mockRejectedValueOnce({
    code: "OPS_REPORT_CHANGED",
    message: "报告已有新版本，请刷新。",
  });
  await user.click(press("保存", "团队评审"));
  expect(await screen.findByRole("alert")).toHaveTextContent("请刷新");
  expect(screen.getByLabelText("评审人姓名（自填）")).toHaveValue("评审人甲");
  vi.mocked(api.getReport).mockRejectedValueOnce("读取失败。");
  await user.click(press("保存", "团队评审"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：读取失败。下面是上次读取的内容。",
  );
  expect(screen.queryByLabelText("评审人姓名（自填）")).not.toBeInTheDocument();
  await user.click(press("刷新"));
  expect(api.reviewReport).toHaveBeenCalledTimes(2);
});

it("cannot keep a candidate while a hard gate failed", async () => {
  const user = await show();
  await user.click(press("给出结论", "负责人结论"));
  expect(screen.getByRole("radio", { name: "留" })).toBeDisabled();
  expect(region("负责人结论")).toHaveTextContent(
    "G4 竞品 未通过，不能选「留」",
  );
  await user.click(screen.getByRole("radio", { name: "待定" }));
  await user.click(press("保存结论", "负责人结论"));
  expect(screen.getByRole("alert")).toHaveTextContent("请填写理由");
  await user.type(screen.getByLabelText("理由（必填）"), "等放行复核");
  await user.click(press("保存结论", "负责人结论"));
  expect(api.concludeReport).toHaveBeenCalledWith({
    reportId: "report-1",
    decision: "undecided",
    reason: "等放行复核",
    taskVersion: 7,
    ownerConfirmed: false,
  });
});

it("asks an unbound person to confirm being the owner", async () => {
  const user = await show(
    sample.kept({ access: "unbound", decision: null, vetting: [] }),
  );
  await user.click(press("给出结论", "负责人结论"));
  await user.click(screen.getByRole("radio", { name: "留" }));
  await user.type(screen.getByLabelText("理由（必填）"), "差异化明显");
  await user.click(press("保存结论", "负责人结论"));
  expect(screen.getByRole("alert")).toHaveTextContent("请确认你是负责人");
  await user.click(screen.getByRole("checkbox", { name: /我是负责人/ }));
  await user.click(press("保存结论", "负责人结论"));
  expect(api.concludeReport).toHaveBeenCalledWith(
    expect.objectContaining({ decision: "keep", ownerConfirmed: true }),
  );
});

it("confirms a drop with the safe choice focused", async () => {
  const user = await show();
  await user.click(press("给出结论", "负责人结论"));
  await user.click(screen.getByRole("radio", { name: "砍" }));
  await user.type(screen.getByLabelText("理由（必填）"), "头部集中");
  await user.click(press("保存结论", "负责人结论"));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "确认砍掉「硅胶烘焙垫」",
  );
  const cancel = within(screen.getByRole("dialog")).getByRole("button", {
    name: "取消",
  });
  expect(cancel).toHaveFocus();
  await user.click(cancel);
  expect(api.concludeReport).not.toHaveBeenCalled();
  expect(screen.getByLabelText("理由（必填）")).toHaveValue("头部集中");
  // 取消后焦点回到提交按钮，不能掉到页面开头。
  await waitFor(() => expect(press("保存结论", "负责人结论")).toHaveFocus());
  await user.click(press("保存结论", "负责人结论"));
  await user.click(press("确认砍掉"));
  expect(api.concludeReport).toHaveBeenCalledTimes(1);
  expect(api.concludeReport).toHaveBeenCalledWith(
    expect.objectContaining({ decision: "drop", reason: "头部集中" }),
  );
});

it.each([
  ["member", "本机不是绑定的负责人"],
  ["unavailable", "读不到负责人身份"],
] as const)("keeps verdicts from a %s machine", async (access, reason) => {
  const user = await show(sample.kept({ access }));
  expect(region("负责人结论")).toHaveTextContent(reason);
  // 从「跳转到」直接过来的人也要看到按钮不可用的原因。
  expect(region("定款交接")).toHaveTextContent(reason);
  const change = press("修改结论", "负责人结论");
  expect(change).toHaveAttribute("aria-disabled", "true");
  await user.click(change);
  expect(screen.queryByLabelText("理由（必填）")).not.toBeInTheDocument();
  expect(press("定款", "定款交接")).toHaveAttribute("aria-disabled", "true");
});

it("shows the reason the platform locked a report and keeps it readable", async () => {
  const user = await show(
    sample.report({ lockedReason: "任务已暂停，恢复后再评审。" }),
  );
  expect(screen.getByText(/任务已暂停，恢复后再评审/)).toBeVisible();
  await user.click(press("评分", "综合评分"));
  expect(screen.queryByRole("button", { name: "保存评分" })).toBeNull();
});

it("updates checklist items and needs a note for the profit recalculation", async () => {
  const [item] = sample.kept().vetting;
  const user = await show(
    sample.kept({
      vetting: [
        item,
        {
          ...item,
          id: "vetting-2",
          version: 2,
          code: "recalculate",
          label: "重算利润",
        },
      ],
    }),
  );
  const list = region("定款前排雷清单");
  expect(list).toHaveTextContent("已完成 0 / 2");
  await user.click(press("更新「重算利润」", "定款前排雷清单"));
  await user.click(screen.getByRole("checkbox", { name: "已完成" }));
  await user.click(press("保存", "定款前排雷清单"));
  expect(within(list).getByRole("alert")).toHaveTextContent("请填写备注");
  await user.type(screen.getByLabelText("备注"), "按第 2 版核对");
  await user.click(press("保存", "定款前排雷清单"));
  expect(api.updateVettingItem).toHaveBeenCalledWith({
    id: "vetting-2",
    version: 2,
    done: true,
    note: "按第 2 版核对",
  });
  expect(press("更新「重算利润」", "定款前排雷清单")).toHaveFocus();
});

it("blocks finalizing over the cap and shows the peak and the cap", async () => {
  await show(
    sample.kept({
      handoff: {
        competitorMin: 3,
        competitorMax: 7,
        plan: sample.plan({
          peak: { amount: "61200", currency: "CNY" },
          finalizable: false,
        }),
        planReason: null,
      },
      blockers: [
        {
          code: "planOverCap",
          message:
            "首批资金占用最高点 61200 CNY 超过上限 50000 CNY，不能定款。",
        },
      ],
    }),
  );
  const panel = region("定款交接");
  expect(panel).toHaveTextContent("61200 CNY 超过上限 50000 CNY，不能定款");
  expect(
    within(panel).getByRole("button", {
      name: "资金占用最高点 61200 CNY：查看出处",
    }),
  ).toBeVisible();
  expect(
    within(panel).getByRole("button", {
      name: "资金上限 50000 CNY：查看出处",
    }),
  ).toBeVisible();
  expect(press("定款", "定款交接")).toHaveAttribute("aria-disabled", "true");
});

it("shows the unit cost of the saved first batch in the cost section", async () => {
  const user = await show(sample.kept());
  await user.click(
    within(region("2. 成本结构")).getByRole("button", {
      name: "首批方案单件完整成本 5.31 USD：查看出处",
    }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "screen_rule/funding_cap_cny 第 1 版",
  );
  expect(ops.getCalculationSource).toHaveBeenCalledWith("calc-plan");
});

it("finalizes with three to seven reasoned competitors after a confirmation", async () => {
  const user = await show(sample.kept());
  await user.click(press("定款", "定款交接"));
  const panel = region("定款交接");
  const pick = (rank: string) =>
    screen.getByRole("checkbox", { name: new RegExp(`B0SAMPLE${rank}`) });
  await user.click(pick("01"));
  await user.click(pick("20"));
  await user.type(screen.getByLabelText("定款理由（必填）"), "清单已完成");
  await user.click(press("提交定款", "定款交接"));
  expect(within(panel).getByRole("alert")).toHaveTextContent(
    "请选 3 到 7 个对标竞品，现在是 2 个",
  );
  await user.click(pick("70"));
  await user.click(press("提交定款", "定款交接"));
  expect(within(panel).getByRole("alert")).toHaveTextContent(
    "请填写 B0SAMPLE01 的入选理由",
  );
  for (const rank of ["01", "20", "70"])
    await user.type(
      screen.getByLabelText(`B0SAMPLE${rank} 入选理由`),
      `参照 ${rank}`,
    );
  await user.click(press("提交定款", "定款交接"));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "确认定款「硅胶烘焙垫」",
  );
  expect(
    within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }),
  ).toHaveFocus();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(press("提交定款", "定款交接")).toHaveFocus());
  expect(api.finalizeCandidate).not.toHaveBeenCalled();
  await user.click(press("提交定款", "定款交接"));
  await user.click(press("确认定款"));
  expect(api.finalizeCandidate).toHaveBeenCalledWith({
    reportId: "report-1",
    taskVersion: 9,
    competitors: [
      { asin: "B0SAMPLE01", reason: "参照 01" },
      { asin: "B0SAMPLE20", reason: "参照 20" },
      { asin: "B0SAMPLE70", reason: "参照 70" },
    ],
    reason: "清单已完成",
    ownerConfirmed: false,
  });
});

it("names the gates that the finalizing reason has to answer for", async () => {
  const kept = sample.kept();
  const user = await show({
    ...kept,
    gates: kept.gates.map((gate) =>
      gate.gate === "G7"
        ? { ...gate, status: "review", reasons: ["压力下单件利润不为正。"] }
        : gate,
    ),
  });
  await user.click(press("定款", "定款交接"));
  // 需人工判断的门禁不阻止定款，但要让负责人看到并写进理由。
  expect(region("定款交接")).toHaveTextContent(
    "G7 经济性 需人工判断，请在理由里写明为什么可以定款",
  );
});

it("shows the stored handoff after finalizing without claiming the next modules", async () => {
  await show(
    sample.kept({
      task: { ...sample.task, stage: "finalized" },
      lockedReason: "这个候选产品已定款。",
      finalization: {
        reportId: "report-1",
        reportNo: 1,
        reason: "清单已完成",
        competitors: [
          { asin: "B0SAMPLE01", title: "合成竞品 1", reason: "头部参照" },
        ],
        plan: sample.plan(),
        finalizedBy: "human:local",
        finalizedAt: "2026-12-18T08:00:00.000Z",
      },
    }),
  );
  const panel = region("定款交接");
  expect(panel).toHaveTextContent("已定款");
  expect(panel).toHaveTextContent("头部参照");
  expect(panel).toHaveTextContent("竞品跟踪和补货模块尚未接入");
  expect(screen.queryByRole("button", { name: "定款" })).toBeNull();
});

it("moves focus to a chosen part of the page", async () => {
  const user = await show();
  const jumps = screen.getByRole("group", { name: "跳转到" });
  await user.click(within(jumps).getByRole("button", { name: "团队评审" }));
  expect(screen.getByRole("heading", { name: "团队评审" })).toHaveFocus();
});
