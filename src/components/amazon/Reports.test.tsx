// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as ops from "@/lib/amazon-ops";
import * as api from "@/lib/amazon-reports";
import type {
  Figure,
  ReportFirstBatch,
  ReportView,
} from "@/lib/amazon-reports";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import * as sample from "@/test/report-fixtures";
import { chooseSelectOption } from "@/test/select";
import { Reports } from "./Reports";
import { shortTime } from "./shortlist/common";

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

/** jsdom 不排版，也没有 ResizeObserver：记下各滚动区的回调，宽度由测试给出。 */
const watched = new Map<Element, () => void>();
vi.stubGlobal(
  "ResizeObserver",
  class {
    seen: Element[] = [];
    changed: () => void;
    constructor(changed: () => void) {
      this.changed = changed;
    }
    observe(target: Element) {
      this.seen.push(target);
      watched.set(target, this.changed);
    }
    disconnect() {
      for (const target of this.seen) watched.delete(target);
    }
  },
);
function layOut(area: HTMLElement, content: number, visible: number) {
  for (const [name, value] of [
    ["scrollWidth", content],
    ["clientWidth", visible],
  ] as const)
    Object.defineProperty(area, name, { configurable: true, value });
  act(() => watched.get(area)!());
}

const openShortlist = vi.fn();
const openFirstBatch = vi.fn();

function renderPage(taskId?: string) {
  return render(
    <UnsavedChangesProvider>
      <Reports
        initialTaskId={taskId}
        onOpenShortlist={openShortlist}
        onOpenFirstBatch={openFirstBatch}
      />
    </UnsavedChangesProvider>,
  );
}

/** 打开一份报告并等它显示。 */
async function show(view: ReportView = sample.report()) {
  // 每次读取都是新对象，与真实接口一样。
  vi.mocked(api.getReport).mockImplementation(async () => ({ ...view }));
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
  vi.useRealTimers();
});

/** 平台还没有回答的一次写入，由测试决定什么时候成功或失败。 */
function hold(write: (...args: never[]) => Promise<unknown>) {
  let resolve!: (value: unknown) => void;
  let reject!: (reason: unknown) => void;
  vi.mocked(write).mockReturnValueOnce(
    new Promise((done, fail) => {
      resolve = done;
      reject = fail;
    }),
  );
  return {
    answer: (value?: unknown) => act(async () => resolve(value)),
    refuse: (reason: unknown) => act(async () => reject(reason)),
  };
}

/** 报告旁边可以开着对话栏，等平台回答时用户可能正在里面输入。 */
function besideChat() {
  render(<textarea aria-label="消息" />);
  return screen.getByLabelText("消息");
}

/** 焦点在出错的字段上，原因关联到它；单选和多选按一组标出。 */
function expectBlamed(field: HTMLElement, reason: string, group = field) {
  expect(field).toHaveFocus();
  expect(group).toHaveAttribute("aria-invalid", "true");
  expect(group).toHaveAccessibleDescription(reason);
}

/** 固定今天，只替换 Date，不影响异步等待。 */
function setToday(day: string) {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(`${day}T10:00:00`));
}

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
  const empty = await screen.findByText(/还没有带候选产品的选品任务/);
  expect(empty).toBeVisible();
  expect(empty).toHaveTextContent("在任务看板新建任务");
  expect(empty).toHaveTextContent("未被风险规则排除的候选产品");
  expect(api.getReportOverview).not.toHaveBeenCalled();
});

it("moves focus to the report when a keyboard retry removes its button", async () => {
  vi.mocked(api.getReport).mockRejectedValueOnce("暂时无法读取");
  const user = userEvent.setup();
  renderPage();
  (await screen.findByRole("button", { name: "重试" })).focus();
  await user.keyboard("{Enter}");
  expect(
    await screen.findByRole("heading", { name: "硅胶烘焙垫" }),
  ).toHaveFocus();
});

it("leaves focus in the chat when the retry finishes later", async () => {
  vi.mocked(api.getReport).mockRejectedValueOnce("暂时无法读取");
  const pending = hold(api.getReport);
  const user = userEvent.setup();
  renderPage();
  await user.click(await screen.findByRole("button", { name: "重试" }));
  const message = besideChat();
  await user.type(message, "还在输入");
  await pending.answer(sample.report());
  expect(
    await screen.findByRole("heading", { name: "硅胶烘焙垫" }),
  ).toBeVisible();
  expect(message).toHaveFocus();
});

it("does not grey out the buttons next to a grey explanation", async () => {
  const user = userEvent.setup({ delay: null });
  const [candidate] = sample.overview().candidates;
  vi.mocked(ops.listBoard).mockResolvedValueOnce([]);
  vi.mocked(api.getReportOverview).mockResolvedValueOnce(
    sample.overview({ candidates: [{ ...candidate, versions: [] }] }),
  );
  renderPage();
  // 按钮没有自己的文字颜色，放在灰字里看起来像停用。
  const grey = async (name: string) =>
    (await screen.findByRole("button", { name })).closest(
      ".text-muted-foreground",
    );
  expect(await grey("刷新")).toBeNull();
  await user.click(press("刷新"));
  expect(await grey("生成报告")).toBeNull();
  await user.click(press("刷新"));
  expect(await grey("打开选品简化表")).toBeNull();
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
  // 第一次生成，还没有旧版。
  expect(screen.getByRole("form", { name: "生成报告" })).not.toHaveTextContent(
    /旧版|新版/,
  );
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

it.each([
  [false, "reviewing", "在选品简化表写理由放行后，才能生成报告。"],
  [true, "reviewing", "P2 判为「排除」后不能改判，也不能放行。"],
  // 任务已经结束，不能再生成。
  [false, "dropped", ""],
] as const)(
  "says which rule left a candidate without a report (ruled out: %s, %s)",
  async (ruledOut, stage, next) => {
    setToday("2026-12-21");
    const reason = "P1 电子产品：没有放行，备注：带锂电池";
    const [candidate] = sample.overview().candidates;
    vi.mocked(api.getReportOverview).mockResolvedValue(
      sample.overview({
        task: { ...sample.task, stage },
        candidates: [
          {
            ...candidate,
            versions: [],
            excluded: true,
            exclusionReasons: [reason],
            ruledOut,
          },
        ],
      }),
    );
    renderPage();
    const open = await screen.findByRole("button", { name: "打开选品简化表" });
    const empty = open.parentElement!;
    expect(empty).toHaveTextContent("被风险规则排除，不生成报告");
    expect(within(empty).getByRole("listitem")).toHaveTextContent(reason);
    if (next) expect(empty).toHaveTextContent(next);
    else expect(empty).not.toHaveTextContent("放行后");
    if (ruledOut) expect(empty).not.toHaveTextContent("放行后");
    await userEvent.click(open);
    expect(openShortlist).toHaveBeenCalledWith({
      taskId: "t1",
      asOf: "2026-12-21",
      channel: null,
      dailySales: null,
    });
  },
);

it.each([
  ["reviewing", "在任务看板重跑，由 Agent 重新提交候选产品"],
  // 有评审结论的任务不能重跑。
  ["vetting", "要重新筛选，请在任务看板新建任务"],
] as const)(
  "says where to go when a task in %s has lost its candidates",
  async (stage, next) => {
    vi.mocked(api.getReportOverview).mockResolvedValue(
      sample.overview({ task: { ...sample.task, stage }, candidates: [] }),
    );
    renderPage();
    expect(await screen.findByText(/这个任务已没有候选产品/)).toHaveTextContent(
      next,
    );
  },
);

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
    "首批分批方案的单件完整成本缺数据：还没有人保存过首批方案。",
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
  expect(row(/上行 压力/)).toHaveTextContent("0.71 USD");
  const cost = region("2. 成本结构");
  // 版本对比、出处和 G7 都叫「压力」。
  expect(cost).toHaveTextContent("压力（七项冲击同时发生）：");
  expect(cost).toHaveTextContent("售价 -5%");
  expect(cost).toHaveTextContent("退货率 +2 个百分点");
});

it("names the cost trial and the rates behind a scenario profit", async () => {
  const user = await show();
  await user.click(
    press("目标 基准 单件利润 2.1 USD：查看出处", "三档销售情景"),
  );
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("单件成本取自成本试算 calc-cost");
  expect(dialog).toHaveTextContent(
    "成本试算：示例空运/peak/单件完整成本：5.88 USD",
  );
  expect(dialog).toHaveTextContent(
    "screen_rule/cost_rule 第 3 版（2026-01-01 起）",
  );
  await user.keyboard("{Escape}");
  // 冲击幅度不是由成本算出来的，不写成本试算。
  await user.click(press(/^冲击 售价/, "2. 成本结构"));
  expect(screen.getByRole("dialog")).not.toHaveTextContent("成本试算");
});

it("says when an early version did not record where the unit cost came from", async () => {
  const { scenarios } = sample.content();
  // 早期版本的情景没有成本试算编号，明细里也没有单件成本用到的参数。
  const early = (figures: Figure[]) =>
    figures.map((figure) =>
      figure.state === "ready" && figure.source.kind === "calculation"
        ? {
            ...figure,
            source: {
              kind: figure.source.kind,
              calculationId: figure.source.calculationId,
              lines: figure.source.lines.slice(0, 1),
            },
          }
        : figure,
    );
  const user = await show(
    sample.report({
      content: sample.content({
        templateVersion: 1,
        scenarios: {
          ...scenarios,
          rows: scenarios.rows.map((row) => ({
            ...row,
            base: early(row.base),
            stressed: early(row.stressed),
          })),
        },
      }),
    }),
  );
  await user.click(press(/^目标 压力 单件利润 0\.64 USD/, "三档销售情景"));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("目标/压力单件利润：0.64 USD");
  expect(dialog).toHaveTextContent(
    "这一版没有记录单件成本取自哪次成本试算和用到的参数版本",
  );
});

it("names every gate status and opens the rules behind a gate", async () => {
  const user = await show();
  const gates = within(region("门禁 G1–G9")).getAllByRole("listitem");
  expect(gates).toHaveLength(9);
  expect(gates[3]).toHaveTextContent("G4竞品未通过");
  expect(gates[7]).toHaveTextContent("G8综合评分待处理");
  expect(gates[8]).toHaveTextContent("G9测品未开始");
  // 列数只看自己的宽度。窗口断点会随滚动条出现和隐藏变化，打开弹窗时整页会重新排版。
  expect(gates[0].parentElement!.className).not.toMatch(
    /(^|\s)(sm|md|lg|xl|2xl):/,
  );
  await user.click(press("G4 竞品 未通过：查看依据", "门禁 G1–G9"));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("垄断系数：品牌口径超过上限");
  expect(dialog).toHaveTextContent("品牌垄断系数：0.63 比例");
  expect(dialog).toHaveTextContent("Amazon 自营");
  await user.keyboard("{Escape}");
  const failed = press("G4 竞品 未通过：查看依据", "门禁 G1–G9");
  expect(failed).toHaveFocus();
  // 浅红底上的红字对比度不到 4.5:1，只把图标标红。
  expect(failed).toHaveClass("bg-destructive/10");
  expect(failed).not.toHaveClass("text-destructive");
  // 同一条风险规则支撑 G2 和 G6，G6 看的是 P2，不能写成 P0/P1。
  await user.click(press("G6 准入与实现 通过：查看依据", "门禁 G1–G9"));
  expect(
    within(screen.getByRole("dialog")).getByRole("heading", {
      name: "风险分级",
    }),
  ).toBeVisible();
});

it("opens the calculation of a scored dimension and the evidence for a sample rank", async () => {
  const user = await show(sample.kept());
  await user.click(press("市场与 Top5 得分 18 / 20：查看出处", "综合评分"));
  expect(screen.getByRole("dialog")).toHaveTextContent("市场与 Top5的打分依据");
  expect(ops.getCalculationSource).toHaveBeenCalledWith("calc-score");
  await user.keyboard("{Escape}");
  await user.click(press("B0SAMPLE01 排名 1：查看出处"));
  expect(ops.getEvidence).toHaveBeenCalledWith("evidence-top100");
  const source = screen.getByRole("dialog");
  expect(source).toHaveTextContent("B0SAMPLE01 · 排名");
  expect(source).toHaveTextContent("月销量排名第 1 名");
  await user.keyboard("{Escape}");
  await user.click(press("B0SAMPLE01 售价 9.01 USD：查看出处"));
  expect(screen.getByRole("dialog")).toHaveTextContent("9.01 USD");
});

it("shows who contributed to the local average and when", async () => {
  const reviews = ["评审人甲", "评审人乙"].map((reviewer, index) => ({
    id: `review-${index}`,
    version: 1,
    reviewer,
    rating: 3 + index,
    comment: "",
    updatedAt: "2026-12-15T08:00:00.000Z",
  }));
  const user = await show(sample.report({ reviews, averageRating: "3.5" }));
  await user.click(press("平均 3.5 分（2 人）：查看出处", "团队评审"));
  const detail = screen.getByRole("dialog");
  expect(detail).toHaveTextContent("评分之和除以人数");
  for (const review of reviews) {
    expect(detail).toHaveTextContent(review.reviewer);
    expect(detail).toHaveTextContent(shortTime(review.updatedAt));
    expect(detail).toHaveTextContent(`${review.rating} 分`);
  }
});

it("shows six dimensions with minimums, the total and the band", async () => {
  await show(sample.scored());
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
  // 评分卡和门禁条写同一个状态。
  expect(card).toHaveTextContent("G8 需人工判断");
  expect(press("G8 综合评分 需人工判断：查看依据", "门禁 G1–G9")).toBeVisible();
  // 测品在采购之后，不算这里的待办。
  expect(card).not.toHaveTextContent("G9");
});

it("keeps a saved score readable with its own limits after the rule changed", async () => {
  const changed = "评分规则已变化，请重新评分。";
  const kept = sample.kept();
  await show({
    ...kept,
    // 新一版规则把执行与合规的最低分提到 9。
    dimensions: sample.dimensions.map((dimension) =>
      dimension.code === "execution_compliance"
        ? { ...dimension, min: "9", param: sample.param("score_dimensions", 2) }
        : dimension,
    ),
    gates: sample.gates({
      G4: { status: "pass", reasons: [] },
      G8: { status: "pending", reasons: [changed] },
    }),
    conclusion: null,
    keepBlockers: [{ code: "score", message: changed }],
  });
  const card = region("综合评分");
  expect(card).toHaveTextContent("待重新评分");
  expect(card).not.toHaveTextContent("未评分");
  expect(card).toHaveTextContent("84 分");
  expect(card).toHaveTextContent("G8 待处理");
  expect(card).toHaveTextContent(changed);
  const row = within(card).getByRole("row", { name: /执行与合规/ });
  expect(row).toHaveTextContent("8 / 10");
  expect(
    within(row).getByRole("button", { name: /执行与合规 最低分 7/ }),
  ).toBeVisible();
  expect(row).toHaveTextContent("达标");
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
      keepBlockers: [
        {
          code: "gateFailed",
          message: "门禁未通过，不能选「留」：G8 综合评分。",
        },
      ],
    }),
  );
  const card = region("综合评分");
  expect(card).toHaveTextContent("未通过：G8 综合评分");
  expect(card).not.toHaveTextContent("硬门槛");
  await user.click(press("给出结论", "负责人结论"));
  const verdict = region("负责人结论");
  expect(verdict).toHaveTextContent("门禁未通过，不能选「留」：G8 综合评分。");
  // 评分低要重新评分，不能在简化表里放行。
  expect(verdict).not.toHaveTextContent("放行");
});

it("validates six scores with reasons and leaves the total to the platform", async () => {
  const user = await show();
  const card = region("综合评分");
  expect(card).toHaveTextContent("未评分");
  await user.click(press("评分", "综合评分"));
  expect(card).toHaveTextContent("得分最多两位小数，每项都要写理由");
  await user.click(press("保存评分", "综合评分"));
  const range = "「市场与 Top5」的得分须在 0–20 之间，最多两位小数。";
  const field = screen.getByLabelText("市场与 Top5 得分（0–20）");
  // 12 个输入框的表单比窗口高，原因写在出错的输入框下面才看得到。
  expect(field.nextElementSibling).toBe(within(card).getByRole("alert"));
  expect(field.nextElementSibling).toHaveTextContent(range);
  expect(field).toHaveFocus();
  expect(field).toHaveAttribute("aria-invalid", "true");
  expect(field).toHaveAccessibleDescription(range);
  // 三位小数也在范围里，说明要讲清是哪里不对。
  await user.type(field, "9.555");
  await user.click(press("保存评分", "综合评分"));
  expect(within(card).getByRole("alert")).toHaveTextContent(range);
  expect(field).toHaveFocus();
  await user.clear(field);
  await user.type(field, "9");
  await user.click(press("保存评分", "综合评分"));
  const reason = screen.getByLabelText("市场与 Top5 理由");
  expect(reason.nextElementSibling).toBe(within(card).getByRole("alert"));
  expect(reason).toHaveAccessibleDescription("请填写「市场与 Top5」的理由。");
  expect(reason).toHaveFocus();
  expect(reason).toHaveAttribute("aria-invalid", "true");
  expect(field).not.toHaveAttribute("aria-invalid");
  await user.clear(field);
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
    null,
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
  // 点过的按钮已经不在，焦点留在面板标题上。
  expect(
    within(panel).getByRole("heading", { name: "版本对比" }),
  ).toHaveFocus();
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
  expect(panel).toHaveTextContent("第 2 版：压力下单件利润不为正。");
  // 状态没变、放行理由变了也要列出来。
  expect(panel).toHaveTextContent("G4 竞品：通过，原因有变化");
  expect(panel).toHaveTextContent("第 1 版：垄断系数已放行：头部品牌即将退出");
  expect(panel).toHaveTextContent(
    "第 2 版：垄断系数已放行：已和新品牌谈好授权",
  );
  // 数字没变、参数换了版本的单独一组。
  const others = within(panel)
    .getByRole("heading", { name: "其他有变化的参数版本" })
    .closest("div")!;
  expect(others).toHaveTextContent(
    "screen_rule/top5_target_factor 第 1 版（2026-01-01 起） → 第 2 版（2026-01-01 起）",
  );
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
  await user.keyboard("{Escape}");
  // 不在正文里的财务数字打开那一版的财务规则。
  await user.click(
    within(panel).getByRole("button", {
      name: "第 1 版 微小市场财务 回款周期 50 天：查看出处",
    }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent("回款周期");
});

it("says which version left out the cost parameters instead of no change", async () => {
  twoVersions();
  const user = await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  const side = (
    value: string,
    paramsRecorded: boolean,
    params: api.DiffValue["params"] = [],
  ): api.DiffValue => ({
    value,
    unit: "USD",
    state: "ready",
    reason: null,
    params,
    paramsRecorded,
  });
  const profit = (
    label: string,
    before: api.DiffValue,
    after: api.DiffValue,
  ) => ({
    key: `scenario.target.base.${label}`,
    label,
    group: "三档情景 · 目标 · 基准",
    before,
    after,
  });
  const microPlan = (version: number) => [sample.param("microPlan", version)];
  vi.mocked(api.compareReports).mockResolvedValue(
    sample.diff({
      figures: [
        profit("早新", side("2.1", false), side("1.1", true)),
        profit(
          "都早",
          side("2.1", false, microPlan(1)),
          side("1.1", false, microPlan(2)),
        ),
        profit("都新", side("2.1", true), side("1.1", true)),
      ],
    }),
  );
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  const panel = within(region("版本对比"));
  const missing = "没有记录单件成本用到的参数版本，不能对比";
  const same = "参数版本没有变化";
  const early = await panel.findByRole("row", { name: /早新/ });
  expect(early).toHaveTextContent(`第 1 版${missing}`);
  expect(early).not.toHaveTextContent(same);
  // 两版都写明的参数照常列出变化。
  const both = panel.getByRole("row", { name: /都早/ });
  expect(both).toHaveTextContent(`第 1、2 版${missing}`);
  expect(both).toHaveTextContent(
    "screen_rule/microPlan 第 1 版（2026-01-01 起） → 第 2 版（2026-01-01 起）",
  );
  const recorded = panel.getByRole("row", { name: /都新/ });
  expect(recorded).toHaveTextContent(same);
  expect(recorded).not.toHaveTextContent(missing);
});

it("compares scores and ratings even when the report sections did not change", async () => {
  twoVersions();
  const version = sample.version({
    id: "report-2",
    reportNo: 2,
    total: "82",
    band: "conditional",
    averageRating: "4",
    ratings: 1,
  });
  const user = await show(sample.report({ version }));
  const before = {
    ...sample.score("9"),
    calculationId: "score-old",
    total: "85",
    band: "strong" as const,
  };
  const review = {
    id: "r1",
    version: 1,
    reviewer: "评审人甲",
    rating: 4,
    comment: "核对实物",
    updatedAt: "2026-12-15T08:00:00.000Z",
  };
  vi.mocked(api.compareReports).mockResolvedValue(
    sample.diff({
      base: sample.version({ total: "85", band: "strong" }),
      target: version,
      figures: [],
      gates: [],
      texts: [],
      params: { before: [], after: [] },
      assessments: [
        { score: before, reviews: [] },
        { score: sample.score(), reviews: [review] },
      ],
    }),
  );
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  const panel = region("版本对比");
  expect(await within(panel).findByText("85 分 · 强推荐")).toBeVisible();
  expect(panel).toHaveTextContent("82 分 · 有条件通过");
  expect(panel).toHaveTextContent("执行与合规");
  expect(panel).toHaveTextContent("平均 4 分（1 人）");
  expect(panel).not.toHaveTextContent("都相同");
  expect(panel).not.toHaveTextContent("没有影响");
  await user.click(within(panel).getByText("85 分 · 强推荐"));
  expect(ops.getCalculationSource).toHaveBeenCalledWith("score-old");
});

it("does not present the old band in a comparison while G8 needs rescoring", async () => {
  twoVersions();
  const version = sample.version({
    id: "report-2",
    reportNo: 2,
    total: "82",
    band: null,
  });
  const user = await show(sample.report({ version }));
  vi.mocked(api.compareReports).mockResolvedValue(
    sample.diff({
      target: version,
      assessments: [
        { score: null, reviews: [] },
        { score: sample.score(), reviews: [] },
      ],
    }),
  );
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  const panel = region("版本对比");
  expect(await within(panel).findByText("82 分 · 待重新评分")).toBeVisible();
  expect(panel).not.toHaveTextContent("82 分 · 有条件通过");
});

it("opens today's unresolved risk separately from the shipping-day plan", async () => {
  setToday("2026-12-15");
  const pending = {
    code: "riskPending",
    message: "按今天的规则还有风险待处理。",
  };
  const user = await show(
    sample.report({
      version: sample.version({
        shipOn: "2026-12-20",
        channel: "air",
        dailySales: "15",
      }),
      keepBlockers: [pending],
      blockers: [pending],
    }),
  );
  await user.click(press("按今天的规则核对风险"));
  expect(openShortlist).toHaveBeenCalledWith({
    taskId: "t1",
    asOf: "2026-12-15",
    channel: "air",
    dailySales: "15",
  });
  await user.click(press("打开选品简化表"));
  expect(openShortlist).toHaveBeenLastCalledWith({
    taskId: "t1",
    asOf: "2026-12-20",
    channel: "air",
    dailySales: "15",
  });
});

it("never calls two versions the same while their basis differs", async () => {
  twoVersions();
  const user = await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  const none = {
    figures: [],
    gates: [],
    texts: [],
    params: { before: [], after: [] },
  };
  vi.mocked(api.compareReports).mockResolvedValue(sample.diff(none));
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  const panel = region("版本对比");
  expect(await within(panel).findByText(/两版的依据有变化/)).toBeVisible();
  expect(panel).not.toHaveTextContent("都相同");
  vi.mocked(api.compareReports).mockResolvedValue(
    sample.diff({ ...none, identical: true }),
  );
  await user.click(press("刷新"));
  expect(
    await within(panel).findByText("两版的数字、门禁和文字都相同。"),
  ).toBeVisible();
});

it("says a table scrolls only while it is wider than its box", async () => {
  twoVersions();
  const user = await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  vi.mocked(api.compareReports).mockResolvedValue(sample.diff());
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  await screen.findByRole("region", { name: "有变化的数字" });
  // 只有两个渠道，放不下时也要提示。
  for (const name of [
    "各渠道淡旺季成本与利润",
    "三档销售情景",
    "有变化的数字",
  ]) {
    expect(screen.queryByText(/可左右滚动/)).not.toBeInTheDocument();
    layOut(region(name), 564, 561);
    expect(screen.getByText(/可左右滚动/)).toBeVisible();
    layOut(region(name), 561, 561);
  }
  expect(screen.queryByText(/可左右滚动/)).not.toBeInTheDocument();
});

it("reads the comparison again once the open report changed", async () => {
  twoVersions();
  const version = sample.version({ id: "report-2", reportNo: 2 });
  const user = await show(sample.report({ version }));
  const g8 = (after: "pending" | "pass") =>
    sample.diff({
      gates: [
        {
          gate: "G8",
          label: "综合评分",
          before: "pass",
          after,
          beforeReasons: [],
          afterReasons: after === "pass" ? [] : ["尚未综合评分。"],
        },
      ],
    });
  vi.mocked(api.compareReports).mockResolvedValueOnce(g8("pending"));
  await user.click(press("与其他版本对比", "硅胶烘焙垫"));
  const panel = region("版本对比");
  expect(await within(panel).findByText(/通过 → 待处理/)).toBeVisible();

  let answer!: (diff: api.ReportDiff) => void;
  vi.mocked(api.compareReports).mockReturnValueOnce(
    new Promise((resolve) => (answer = resolve)),
  );
  await user.click(press("刷新"));
  // 重读期间留着旧内容，并说明正在更新。
  expect(await within(panel).findByRole("status")).toHaveTextContent(
    "正在更新对比",
  );
  expect(panel).toHaveTextContent("通过 → 待处理");
  await act(async () => answer({ ...g8("pass"), gates: [] }));
  expect(panel).not.toHaveTextContent("通过 → 待处理");
  expect(within(panel).queryByRole("status")).not.toBeInTheDocument();
  expect(api.compareReports).toHaveBeenCalledTimes(2);
});

it("generates a version for another plan and says when nothing changed", async () => {
  setToday("2026-12-14");
  const user = await show();
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  expect(region("硅胶烘焙垫")).toHaveTextContent("计划发货日生效的参数");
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

it.each([
  ["2026-12-14", "2026-12-20"],
  ["2026-12-21", "2026-12-21"],
])(
  "plans from an old version on %s with the ship date %s",
  async (today, shipOn) => {
    setToday(today);
    twoVersions();
    // 平台只给还在评审的最新版核对发货日，旧版的 shipPassed 恒为 false。
    const reason = "这不是最新版，请在最新版上操作。";
    const old = sample.report({ latest: false, lockedReason: reason });
    const latest = sample.report({
      version: sample.version({ id: "report-2", reportNo: 2 }),
    });
    vi.mocked(api.getReport).mockImplementation(async (id) =>
      id === "report-1" ? old : latest,
    );
    vi.mocked(api.generateReport).mockResolvedValue({
      id: "report-1",
      reportNo: 1,
      created: false,
    });
    const user = userEvent.setup({ delay: null });
    renderPage();
    await screen.findByRole("heading", { name: "综合评分" });
    await chooseSelectOption("版本", "第 1 版 · 2026-12-20 发货");
    await screen.findByText(/正在看第 1 版，最新是第 2 版/);
    await user.click(press("生成新版本", "硅胶烘焙垫"));
    expect(screen.getByRole("textbox", { name: "计划发货日期" })).toHaveValue(
      shipOn,
    );
    await user.click(press("生成", "硅胶烘焙垫"));
    expect(api.generateReport).toHaveBeenCalledWith(
      "c1",
      expect.objectContaining({ shipOn }),
    );
  },
);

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
  // 点过的按钮已经不在，焦点落到报告标题。
  expect(screen.getByRole("heading", { name: /硅胶烘焙垫/ })).toHaveFocus();
});

it("names the version that a verdict was given for", async () => {
  const { decision } = sample.kept();
  const list = (reportId: string) =>
    sample.overview({
      candidates: [
        {
          ...sample.overview().candidates[0],
          versions: [
            sample.version({ id: "report-2", reportNo: 2 }),
            sample.version(),
          ],
          decision: { ...decision!, reportId },
        },
      ],
    });
  const version = sample.version({ id: "report-2", reportNo: 2 });
  vi.mocked(api.getReportOverview).mockResolvedValue(list("report-1"));
  const user = await show(sample.kept({ version, decision }));
  expect(screen.getByText("结论：留（针对第 1 版）")).toBeVisible();
  const picker = screen.getByRole("combobox", { name: "候选产品" });
  expect(picker).toHaveTextContent("（留，待重新确认）");
  const checklist = region("定款前排雷清单");
  expect(checklist).toHaveTextContent("这份清单针对第 1 版");
  const update = () => press("更新「试发布观察 2–3 天」", "定款前排雷清单");
  expect(update()).toHaveAttribute("aria-disabled", "true");
  await user.click(update());
  expect(within(checklist).queryByRole("checkbox")).toBeNull();

  vi.mocked(api.getReportOverview).mockResolvedValue(list("report-2"));
  vi.mocked(api.getReport).mockResolvedValue(
    sample.kept({
      version,
      decision: { ...decision!, reportId: "report-2", reportNo: 2 },
    }),
  );
  await user.click(press("刷新"));
  expect(await screen.findByText("结论：留")).toBeVisible();
  expect(picker).toHaveTextContent("（留）");
  expect(update()).toHaveAttribute("aria-disabled", "false");
});

const excludedReason = "该产品已被风险规则排除，不能选「留」。";
const unreleased = "P1 电子产品：没有放行，备注：带锂电池";
const ruledOut = "P2 液体、膏体或粉末：判为「排除」，理由：不做液体";

/** 已经有报告、之后才被排除的产品。 */
function excludedReport(overrides: Partial<ReportView> = {}) {
  return sample.kept({
    task: sample.task,
    decision: null,
    vetting: [],
    keepBlockers: [{ code: "excluded", message: excludedReason }],
    blockers: [
      { code: "excluded", message: "该产品已被风险规则排除，不能定款。" },
    ],
    ...overrides,
  });
}

it("explains a product that was excluded after its report was written", async () => {
  const [candidate] = sample.overview().candidates;
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      candidates: [
        { ...candidate, excluded: true, exclusionReasons: [unreleased] },
        { ...candidate, candidateId: "c2", asin: "B0TEST0002" },
      ],
    }),
  );
  const user = await show(excludedReport({ stale: true }));
  const header = region("硅胶烘焙垫");
  expect(header).toHaveTextContent("这个产品已被风险规则排除，不能选「留」");
  expect(header).toHaveTextContent("也不再生成新版本");
  // 平台给出的规则和原因逐条列出。
  expect(header).toHaveTextContent("风险分级");
  expect(
    within(header)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual([unreleased]);
  // 门禁仍是生成时的结果，与排除并不矛盾，两条都要写。
  expect(header).toHaveTextContent(
    "下面的门禁和数字仍是第 1 版生成时的结果，没有算入排除和之后的变化。",
  );
  // 不能叫人去生成新版本，这里没有那个按钮。
  expect(header).not.toHaveTextContent("要生成新版本");
  expect(
    within(header).queryByRole("button", { name: "生成新版本" }),
  ).not.toBeInTheDocument();
  await user.click(press("给出结论", "负责人结论"));
  expect(screen.getByRole("radio", { name: "留" })).toBeDisabled();
  expect(screen.getByRole("radio", { name: "砍" })).toBeEnabled();
  expect(region("负责人结论")).toHaveTextContent(excludedReason);
  expect(region("定款交接")).toHaveTextContent(
    "该产品已被风险规则排除，不能定款",
  );
  expect(header).toHaveTextContent(
    "在选品简化表写理由放行后可以继续评审；确定不做就选「砍」，任务不用再等它。",
  );
  // 已经选了「砍」，不用再提示。
  const decision = { ...sample.kept().decision!, decision: "drop" as const };
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      candidates: [
        {
          ...candidate,
          excluded: true,
          exclusionReasons: [unreleased],
          decision,
        },
        { ...candidate, candidateId: "c2", asin: "B0TEST0002" },
      ],
    }),
  );
  vi.mocked(api.getReport).mockResolvedValue(excludedReport({ decision }));
  await user.click(press("刷新"));
  expect(await screen.findByText("结论：砍")).toBeVisible();
  expect(header).toHaveTextContent("这个产品已被风险规则排除");
  expect(header).toHaveTextContent(unreleased);
  expect(header).not.toHaveTextContent("确定不做就选「砍」");
});

it("does not offer to release a product whose P2 risk was ruled out", async () => {
  const [candidate] = sample.overview().candidates;
  const excluded = {
    ...candidate,
    excluded: true,
    exclusionReasons: [unreleased, ruledOut],
    ruledOut: true,
  };
  const other = { ...candidate, candidateId: "c2", asin: "B0TEST0002" };
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ candidates: [excluded, other] }),
  );
  const user = await show(excludedReport());
  const header = region("硅胶烘焙垫");
  expect(within(header).getAllByRole("listitem")).toHaveLength(2);
  expect(header).toHaveTextContent(ruledOut);
  // 任务不等这个产品，不用再选「砍」。
  expect(header).toHaveTextContent(
    "P2 判为「排除」后不能改判，也不能放行。任务不等这个产品，不用再处理。",
  );
  expect(header).not.toHaveTextContent(/放行后|选「砍」/);

  // 所有产品都被排除时任务不会自己结束。
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({ candidates: [excluded] }),
  );
  await user.click(press("刷新"));
  await waitFor(() =>
    expect(header).toHaveTextContent(
      "P2 判为「排除」后不能改判，也不能放行。任务不会自动结束，确定都不做就选「砍」，或在任务看板取消任务。",
    ),
  );
  expect(header).not.toHaveTextContent(/放行后|不用再处理/);
});

it("says what to do once every product was excluded", async () => {
  const [candidate] = sample.overview().candidates;
  const all = (task: api.TaskRef) =>
    sample.overview({
      task,
      candidates: [
        { ...candidate, excluded: true, exclusionReasons: [unreleased] },
      ],
    });
  vi.mocked(api.getReportOverview).mockResolvedValue(all(sample.task));
  const user = await show(excludedReport());
  const header = region("硅胶烘焙垫");
  expect(header).toHaveTextContent("所有产品都已被风险规则排除");
  expect(header).toHaveTextContent(
    "在选品简化表写理由放行后可以继续评审。任务不会自动结束，确定都不做就选「砍」，或在任务看板取消任务。",
  );
  // 离开待评审之后任务不能再取消。
  const task = { ...sample.task, stage: "undecided" as const };
  vi.mocked(api.getReportOverview).mockResolvedValue(all(task));
  vi.mocked(api.getReport).mockResolvedValue(excludedReport({ task }));
  await user.click(press("刷新"));
  await waitFor(() => expect(header).toHaveTextContent("待定"));
  expect(header).not.toHaveTextContent("取消任务");
});

it("keeps calling a finalized product finalized after it was excluded", async () => {
  const task = { ...sample.task, stage: "vetting" as const };
  const [candidate] = sample.overview().candidates;
  vi.mocked(api.getReportOverview).mockResolvedValue(
    sample.overview({
      task,
      candidates: [{ ...candidate, excluded: true, finalized: true }],
    }),
  );
  await show(sample.kept({ task, lockedReason: "该产品已定款，不能再改。" }));
  expect(screen.getByRole("combobox", { name: "候选产品" })).toHaveTextContent(
    "（已定款）",
  );
  expect(region("硅胶烘焙垫")).not.toHaveTextContent("排除");
});

it("separates a ship date that has passed from changed data", async () => {
  setToday("2026-12-21");
  const passed = "计划发货日已过，请按新的发货日生成新版本。";
  const user = await show(
    sample.kept({
      task: sample.task,
      decision: null,
      vetting: [],
      shipPassed: true,
      keepBlockers: [{ code: "shipPassed", message: passed }],
      blockers: [{ code: "shipPassed", message: passed }],
    }),
  );
  const header = region("硅胶烘焙垫");
  expect(header).toHaveTextContent("计划发货日 2026-12-20 已过");
  expect(header).not.toHaveTextContent("数据或参数有变化");
  await user.click(press("给出结论", "负责人结论"));
  expect(screen.getByRole("radio", { name: "留" })).toBeDisabled();
  expect(screen.getByRole("radio", { name: "待定" })).toBeEnabled();
  expect(region("负责人结论")).toHaveTextContent(passed);
  // 带入已过的日期只会得到同一版，所以先填今天。
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  expect(screen.getByRole("textbox", { name: "计划发货日期" })).toHaveValue(
    "2026-12-21",
  );
});

it("updates the stage of a task after leaving it", async () => {
  const user = userEvent.setup({ delay: null });
  vi.mocked(ops.listBoard).mockResolvedValue([
    sample.card(),
    sample.card({ id: "t2", title: "关键词：mat" }),
  ]);
  vi.mocked(api.getReportOverview).mockImplementation(async (id) =>
    sample.overview({
      // 看板读到「待评审」之后，第一个任务已经进入排雷。
      task: {
        ...sample.task,
        id,
        stage: id === "t1" ? "vetting" : "reviewing",
      },
    }),
  );
  renderPage();
  await screen.findByRole("heading", { name: "综合评分" });
  await chooseSelectOption("选品任务", "关键词：mat（待评审）");
  await screen.findByRole("heading", { name: "综合评分" });
  await user.click(screen.getByRole("combobox", { name: "选品任务" }));
  expect(
    screen.getAllByRole("option").map((option) => option.textContent),
  ).toEqual(["类目节点：Kitchen（排雷中）", "关键词：mat（待评审）"]);
});

it("tells a number that was not calculated from data that is wrong", async () => {
  const { sections, ...rest } = sample.content();
  const figure = (
    key: string,
    label: string,
    state: "unavailable" | "error",
    reason: string,
  ): Figure => ({ ...sample.missing(key, label, reason), state }) as Figure;
  await show(
    sample.report({
      content: {
        ...rest,
        sections: sections.map((section) =>
          section.code === "lifecycle"
            ? {
                ...section,
                figures: [
                  figure(
                    "lifecycle.示例海运.transitDays",
                    "示例海运 时效",
                    "unavailable",
                    "旺季报价已过期",
                  ),
                  figure(
                    "lifecycle.示例空运.transitDays",
                    "示例空运 时效",
                    "error",
                    "时效的单位须为天",
                  ),
                ],
              }
            : section,
        ),
      },
    }),
  );
  const value = (label: string) =>
    within(region("4. 生命周期"))
      .getByText(label)
      .closest("div")!
      .querySelector("[data-figure]")!;
  expect(value("示例海运 时效")).toHaveTextContent("未计算旺季报价已过期");
  expect(value("示例海运 时效")).not.toHaveClass("text-destructive");
  expect(value("示例空运 时效")).toHaveTextContent("数据有误时效的单位须为天");
  expect(value("示例空运 时效")).toHaveClass("text-destructive");
});

it("writes out how each risk stands instead of only colouring it", async () => {
  const [risk] = sample.content().risks;
  const user = await show(
    sample.report({
      content: sample.content({
        risks: [
          risk,
          {
            ...risk,
            id: "risk-2",
            label: "带电",
            level: null,
            decision: "undecided",
            status: "pending",
            decidedReason: null,
          },
          {
            ...risk,
            id: "risk-3",
            label: "卡通形象",
            level: "P0",
            decision: "undecided",
            status: "exclude",
            decidedReason: null,
          },
          {
            ...risk,
            id: "risk-4",
            label: "季节性",
            level: "P1",
            decision: "release",
            status: "exclude",
            decidedReason: "只在旺季前备货",
          },
        ],
      }),
    }),
  );
  const items = within(region("5. 专利与商标")).getAllByRole("listitem");
  expect(items.map((item) => item.textContent)).toEqual([
    "P2 高门槛认证或侵权风险 · 有条件继续：外观由工厂自有，保留授权文件",
    "未分级 带电 · 待判定",
    "P0 卡通形象 · 排除",
    "P1 季节性 · 已放行：只在旺季前备货",
  ]);
  await user.click(
    within(items[1]).getByRole("button", {
      name: "风险 未分级 带电 · 待判定：查看出处",
    }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent("状态：待判定");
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
  const name = screen.getByLabelText("评审人姓名（自填）");
  await user.click(press("保存", "团队评审"));
  expectBlamed(name, "请填写评审人姓名。");
  expect(name.nextElementSibling).toBe(within(panel).getByRole("alert"));
  await user.type(name, "评审人甲");
  await user.click(press("保存", "团队评审"));
  expectBlamed(
    screen.getByRole("radio", { name: "1" }),
    "请选择 1 到 5 分。",
    screen.getByRole("radiogroup", { name: "评分（1 最低，5 最高）" }),
  );
  expect(name).not.toHaveAttribute("aria-invalid");
  await user.click(screen.getByRole("radio", { name: "5" }));
  await user.click(press("保存", "团队评审"));
  // 姓名重复时，原因写在姓名下面，不隔着两个字段。
  expectBlamed(name, "「评审人甲」在本版已有评分，请在列表里修改。");
  expect(name.nextElementSibling).toBe(within(panel).getByRole("alert"));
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

it.each([
  ["团队评审", "添加评分", "1", "2"],
  ["负责人结论", "给出结论", "待定", "砍"],
])(
  "keeps a focus ring in %s when an arrow key moves the choice",
  async (part, open, from, to) => {
    const user = await show();
    await user.click(press(open, part));
    await user.click(screen.getByRole("radio", { name: from }));
    await user.keyboard("{ArrowRight}");
    const chosen = screen.getByRole("radio", { name: to });
    expect(chosen).toHaveFocus();
    // WebKit 不把方向键移来的焦点当作 :focus-visible，不会画浏览器自带的焦点框。
    expect(chosen).toHaveClass("focus:outline-2");
  },
);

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

it.each(["Enter", "Space"])(
  "keeps the draft and returns to the version picker after choosing with %s",
  async (key) => {
    twoVersions();
    const user = await show(
      sample.report({
        version: sample.version({ id: "report-2", reportNo: 2 }),
      }),
    );
    await user.click(press("添加评分", "团队评审"));
    await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审甲");
    const picker = screen.getByRole("combobox", { name: "版本" });
    picker.focus();
    await user.keyboard("{Enter}");
    const previous = await screen.findByRole("option", { name: /第 1 版/ });
    await user.keyboard("{ArrowDown}");
    await waitFor(() => expect(previous).toHaveFocus());
    // WebView 会把未拦下的回车继续送给新得到焦点的「继续编辑」。
    const allowed = fireEvent.keyDown(previous, {
      key: key === "Enter" ? "Enter" : " ",
      code: key,
    });
    expect(allowed).toBe(false);
    const stay = await screen.findByRole("button", { name: "继续编辑" });
    expect(stay).toHaveFocus();
    await user.click(stay);
    await waitFor(() => expect(picker).toHaveFocus());
    expect(picker).toHaveTextContent("第 2 版");
    expect(screen.getByLabelText("评审人姓名（自填）")).toHaveValue("评审甲");
  },
);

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
  // 保存失败后焦点落到提示上，输入还在。
  expect(screen.getByRole("alert")).toHaveFocus();
  // 要说清已经写进去了，免得人再交一次。再刷新仍失败时也一样，直到读到新内容。
  const saved =
    "已保存，但刷新失败。点「刷新」重新读取，不用再次提交。下面是上次读取的内容。";
  vi.mocked(api.getReport).mockRejectedValueOnce("读取失败。");
  await user.click(press("保存", "团队评审"));
  expect(await screen.findByRole("alert")).toHaveTextContent(saved);
  expect(screen.queryByLabelText("评审人姓名（自填）")).not.toBeInTheDocument();
  vi.mocked(api.getReport).mockRejectedValueOnce("读取失败。");
  await user.click(press("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent(saved);
  await user.click(press("刷新"));
  await waitFor(() =>
    expect(screen.queryByRole("alert")).not.toBeInTheDocument(),
  );
  vi.mocked(api.getReport).mockRejectedValueOnce("读取失败。");
  await user.click(press("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：读取失败。下面是上次读取的内容。",
  );
  expect(api.reviewReport).toHaveBeenCalledTimes(2);
});

it("moves focus to the problem every time a form cannot be saved", async () => {
  twoVersions();
  const user = await show(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  await user.click(press("添加评分", "团队评审"));
  const name = screen.getByLabelText("评审人姓名（自填）");
  await user.type(name, "评审人甲");
  await user.click(press("保存", "团队评审"));
  const first = screen.getByRole("radio", { name: "1" });
  const missing = () => {
    expect(first).toHaveFocus();
    expect(within(region("团队评审")).getByRole("alert")).toHaveTextContent(
      "请选择 1 到 5 分",
    );
  };
  missing();
  // 同一句提示连续出现，也要把人带回来。
  await user.click(name);
  await user.keyboard("{Enter}");
  missing();
  await chooseSelectOption("版本", "第 1 版 · 2026-12-20 发货");
  await user.click(press("保存后离开"));
  await waitFor(missing);
  expect(api.reviewReport).not.toHaveBeenCalled();
});

it("puts a refusal on the field that the platform names", async () => {
  const user = await show();
  await user.click(press("添加评分", "团队评审"));
  const name = screen.getByLabelText("评审人姓名（自填）");
  await user.type(name, "评审人甲");
  await user.click(screen.getByRole("radio", { name: "4" }));
  // 打开表单之后才写进去的同名评分，只有平台知道。
  const message = "这个名字在本版已有评分，请刷新后修改那一条。";
  const refusal = { code: "OPS_REPORT_CHANGED", message, field: "reviewer" };
  vi.mocked(api.reviewReport).mockRejectedValueOnce(refusal);
  await user.click(press("保存", "团队评审"));
  await waitFor(() => expectBlamed(name, message));
  // 用户在对话栏里输入时只写出原因，不移动焦点。
  const chat = besideChat();
  const saving = hold(api.reviewReport);
  await user.click(press("保存", "团队评审"));
  await user.type(chat, "前");
  await saving.refuse(refusal);
  expect(name).toHaveAccessibleDescription(message);
  expect(chat).toHaveFocus();
  // 表单里没有平台说的那一项，原因写在底部。
  vi.mocked(api.reviewReport).mockRejectedValueOnce({
    code: "OPS_OWNER_REQUIRED",
    message: "本机还没有绑定负责人，请先确认你是负责人。",
    field: "ownerConfirmed",
  });
  await user.click(press("保存", "团队评审"));
  const alert = await within(region("团队评审")).findByRole("alert");
  await waitFor(() => expect(alert).toHaveFocus());
  expect(alert).toHaveTextContent("请先确认你是负责人");
  expect(name).not.toHaveAttribute("aria-invalid");
});

it("names the field that stops a new version", async () => {
  const user = await show();
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  expect(screen.getByRole("form", { name: "生成新版本" })).toHaveTextContent(
    "旧版保留不变",
  );
  const box = (name: string) => screen.getByRole("textbox", { name });
  const generate = () => user.click(press("生成", "硅胶烘焙垫"));
  const ship = box("计划发货日期");
  await user.clear(ship);
  await generate();
  // 日期框的说明后面还有它自己的格式提示。
  expectBlamed(ship, "计划发货日期：请选择日期。 YYYY-MM-DD");
  await user.type(ship, "2026-12-20");
  const daily = box("目标日销");
  await user.clear(daily);
  await user.type(daily, "0");
  await generate();
  expectBlamed(daily, "目标日销应为正数，整数最多 9 位，小数最多 3 位。");
  await user.clear(daily);
  const peak = box("旺季开始日期");
  await user.type(peak, "2027-02-30");
  await generate();
  expectBlamed(
    peak,
    "旺季开始日期：请输入有效的日期（YYYY-MM-DD）。 YYYY-MM-DD",
  );
  await user.clear(peak);
  expect(api.generateReport).not.toHaveBeenCalled();
  const message = "该产品的已确认方案不含所选渠道。";
  vi.mocked(api.generateReport).mockRejectedValueOnce({
    code: "OPS_REPORT_GENERATE_FAILED",
    message,
    field: "channel",
  });
  await generate();
  await waitFor(() =>
    expectBlamed(screen.getByRole("combobox", { name: "头程渠道" }), message),
  );
});

it("reveals the entire reason field when tabbing from a verdict", async () => {
  const user = await show(sample.kept());
  await user.click(press("修改结论", "负责人结论"));
  const form = within(region("负责人结论"));
  await user.click(form.getByRole("radio", { name: "砍" }));
  const reason = form.getByLabelText("理由（必填）");
  const reveal = vi.spyOn(reason, "scrollIntoView");
  await user.tab();
  expect(reason).toHaveFocus();
  expect(reveal).toHaveBeenCalledWith({ block: "nearest" });
  await user.keyboard("等复核");
  expect(reason).toHaveValue("等复核");
  expect(reveal).toHaveBeenCalledTimes(1);
});

it("moves focus to the problem after a confirmed verdict was refused", async () => {
  const user = await show();
  await user.click(press("给出结论", "负责人结论"));
  await user.click(screen.getByRole("radio", { name: "砍" }));
  await user.type(screen.getByLabelText("理由（必填）"), "头部集中");
  await user.click(press("保存结论", "负责人结论"));
  let refuse!: (reason: unknown) => void;
  vi.mocked(api.concludeReport).mockReturnValueOnce(
    new Promise((_, reject) => {
      refuse = reject;
    }),
  );
  await user.click(press("确认砍掉"));
  // 平台的回答总在确认框关闭、焦点回到提交按钮之后才到。
  await waitFor(() => expect(press("正在处理…", "负责人结论")).toHaveFocus());
  const message = "任务已被更新，请刷新后重试。";
  await act(async () => refuse({ code: "OPS_REPORT_CHANGED", message }));
  const alert = within(region("负责人结论")).getByRole("alert");
  expect(alert).toHaveTextContent(message);
  expect(alert).toHaveFocus();
  expect(screen.getByLabelText("理由（必填）")).toHaveValue("头部集中");
});

it("returns to the button that opened a form when it is saved with Enter", async () => {
  const user = await show();
  await user.click(press("添加评分", "团队评审"));
  await user.click(screen.getByRole("radio", { name: "4" }));
  await user.type(
    screen.getByLabelText("评审人姓名（自填）"),
    "评审人甲{Enter}",
  );
  await ready("添加评分", "团队评审");
  expect(api.reviewReport).toHaveBeenCalledTimes(1);
  expect(press("添加评分", "团队评审")).toHaveFocus();
});

it("leaves a message being typed alone when a rating is slow to save", async () => {
  const user = await show();
  const message = besideChat();
  await user.click(press("添加评分", "团队评审"));
  await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
  await user.click(screen.getByRole("radio", { name: "4" }));
  const saving = hold(api.reviewReport);
  await user.click(press("保存", "团队评审"));
  await user.type(message, "前");
  await saving.answer();
  await ready("添加评分", "团队评审");
  await user.keyboard("后");
  expect(message).toHaveValue("前后");
});

it("leaves a message being typed alone when a new version is slow to generate", async () => {
  const user = await show();
  const message = besideChat();
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  const generating = hold(api.generateReport);
  await user.click(press("生成", "硅胶烘焙垫"));
  await user.type(message, "前");
  twoVersions();
  vi.mocked(api.getReport).mockResolvedValue(
    sample.report({ version: sample.version({ id: "report-2", reportNo: 2 }) }),
  );
  await generating.answer({ id: "report-2", reportNo: 2, created: true });
  expect(await screen.findByText("已生成第 2 版。")).toBeVisible();
  await user.keyboard("后");
  expect(message).toHaveValue("前后");
});

it("says the refresh after a save failed without pulling the focus out of a message", async () => {
  const user = await show();
  const message = besideChat();
  await user.click(press("添加评分", "团队评审"));
  await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
  await user.click(screen.getByRole("radio", { name: "4" }));
  const reading = hold(api.getReport);
  await user.click(press("保存", "团队评审"));
  await user.type(message, "前");
  await reading.refuse("读取失败。");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "已保存，但刷新失败。",
  );
  await user.keyboard("后");
  expect(message).toHaveValue("前后");
});

it("reports a late refusal without pulling the focus out of a message", async () => {
  const user = await show();
  const message = besideChat();
  await user.click(press("添加评分", "团队评审"));
  await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
  await user.click(screen.getByRole("radio", { name: "4" }));
  const saving = hold(api.reviewReport);
  await user.click(press("保存", "团队评审"));
  await user.type(message, "前");
  await saving.refuse("报告已有新版本，请刷新。");
  expect(within(region("团队评审")).getByRole("alert")).toHaveTextContent(
    "报告已有新版本，请刷新。",
  );
  await user.keyboard("后");
  expect(message).toHaveValue("前后");
  expect(screen.getByLabelText("评审人姓名（自填）")).toHaveValue("评审人甲");
});

it.each([
  ["重新评分", "综合评分"],
  ["添加评分", "团队评审"],
  ["修改评审人甲的评分", "团队评审"],
  ["修改结论", "负责人结论"],
  ["更新「试发布观察 2–3 天」", "定款前排雷清单"],
  ["定款", "定款交接"],
])(
  "opens %s in %s after a slow save without taking the focus from a message",
  async (name, part) => {
    const user = await show(
      sample.kept({
        reviews: [
          {
            id: "review-1",
            version: 3,
            reviewer: "评审人甲",
            rating: 4,
            comment: "",
            updatedAt: "2026-12-15T08:00:00.000Z",
          },
        ],
        averageRating: "4",
      }),
    );
    const message = besideChat();
    await user.click(press("生成新版本", "硅胶烘焙垫"));
    await user.type(screen.getByLabelText("目标日销"), "20");
    const generating = hold(api.generateReport);
    await user.click(press(name, part));
    await user.click(press("保存后离开"));
    await waitFor(() => expect(api.generateReport).toHaveBeenCalled());
    await user.type(message, "前");
    await generating.answer({ id: "report-1", reportNo: 1, created: false });
    await waitFor(() =>
      expect(press(name, part)).toHaveAttribute("aria-expanded", "true"),
    );
    await user.keyboard("后");
    expect(message).toHaveValue("前后");
  },
);

it.each([
  ["is refused", "4", "报告已有新版本，请刷新。"],
  // 没有填完时焦点在第一个选项上，没有对应的输入框时在提示上。
  ["is incomplete", "", "请选择 1 到 5 分。"],
])(
  "moves focus to the problem when the form saved before leaving %s",
  async (_, rating, problem) => {
    const user = await show();
    const message = besideChat();
    await user.click(press("添加评分", "团队评审"));
    await user.type(screen.getByLabelText("评审人姓名（自填）"), "评审人甲");
    if (rating) await user.click(screen.getByRole("radio", { name: rating }));
    vi.mocked(api.reviewReport).mockRejectedValueOnce(problem);
    // WebKit 点按钮不移动焦点，对话框关闭后焦点回到消息框，用户并没有在里面输入。
    await user.click(message);
    fireEvent.click(press("评分", "综合评分"));
    await user.click(press("保存后离开"));
    const alert = await within(region("团队评审")).findByRole("alert");
    expect(alert).toHaveTextContent(problem);
    const wrong = rating ? alert : screen.getByRole("radio", { name: "1" });
    await waitFor(() => expect(wrong).toHaveFocus());
  },
);

it("says when a task can no longer be rerun", async () => {
  await show();
  const panel = region("负责人结论");
  // 多产品任务里给了一个结论之后仍然可以重跑。
  expect(panel).toHaveTextContent(
    "任务里所有未被排除的产品都有结论之后，任务不能再重跑或取消",
  );
  expect(panel).not.toHaveTextContent("给出结论后任务不能重跑");
});

it("cannot keep a candidate while a hard gate failed", async () => {
  const user = await show();
  await user.click(press("给出结论", "负责人结论"));
  expect(screen.getByRole("radio", { name: "留" })).toBeDisabled();
  expect(region("负责人结论")).toHaveTextContent(
    "门禁未通过，不能选「留」：G4 竞品。",
  );
  expect(region("负责人结论")).toHaveTextContent(
    "硬门槛可在选品简化表写理由放行",
  );
  await user.click(press("保存结论", "负责人结论"));
  // 「留」不能选，焦点在第一个能选的上面。
  expectBlamed(
    screen.getByRole("radio", { name: "待定" }),
    "请选择留、待定或砍。",
    screen.getByRole("radiogroup", { name: "结论" }),
  );
  await user.click(screen.getByRole("radio", { name: "待定" }));
  await user.click(press("保存结论", "负责人结论"));
  const reason = screen.getByLabelText("理由（必填）");
  expectBlamed(reason, "请填写理由。");
  await user.type(reason, "等放行复核");
  await user.click(press("保存结论", "负责人结论"));
  expect(api.concludeReport).toHaveBeenCalledWith({
    reportId: "report-1",
    decision: "undecided",
    reason: "等放行复核",
    taskVersion: 7,
    decisionId: null,
    ownerConfirmed: false,
  });
});

it.each([
  ["reviewing", true],
  ["vetting", false],
] as const)(
  "says before keeping with open gates whether the task can still be rerun (%s)",
  async (stage, rerun) => {
    const gates = sample.gates({
      G4: { status: "pending" },
      G8: { status: "pass" },
    });
    const user = await show(
      sample.report({
        task: { ...sample.task, stage },
        gates,
        keepBlockers: [],
        decision: null,
      }),
    );
    await user.click(press("给出结论", "负责人结论"));
    await user.click(screen.getByRole("radio", { name: "留" }));
    const panel = region("负责人结论");
    expect(panel).toHaveTextContent(
      "还没有通过：G4 竞品。可以先留，定款前要处理。",
    );
    // 离开待评审后补不了 Agent 的资料，不能让人先留下再去重跑。
    if (rerun) expect(panel).toHaveTextContent("请先在任务看板重跑补齐");
    else expect(panel).not.toHaveTextContent("请先在任务看板重跑补齐");
  },
);

it("asks an unbound person to confirm being the owner", async () => {
  const user = await show(
    sample.kept({ access: "unbound", decision: null, vetting: [] }),
  );
  await user.click(press("给出结论", "负责人结论"));
  await user.click(screen.getByRole("radio", { name: "留" }));
  await user.type(screen.getByLabelText("理由（必填）"), "差异化明显");
  await user.click(press("保存结论", "负责人结论"));
  const owner = screen.getByRole("checkbox", { name: /我是负责人/ });
  expectBlamed(owner, "请确认你是负责人，再保存结论。");
  await user.click(owner);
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
  const note = screen.getByLabelText("备注");
  expectBlamed(note, "请填写备注，写明按哪一版报告核对了利润。");
  await user.type(note, "按第 2 版核对");
  await user.click(press("保存", "定款前排雷清单"));
  expect(api.updateVettingItem).toHaveBeenCalledWith({
    id: "vetting-2",
    version: 2,
    done: true,
    note: "按第 2 版核对",
  });
  expect(press("更新「重算利润」", "定款前排雷清单")).toHaveFocus();
});

/** 打开补货计划时带上的候选，读到方案之前先用它显示标题。 */
const target = {
  candidateId: "c1",
  taskId: "t1",
  asin: "B0TEST0001",
  title: "硅胶烘焙垫",
  taskTitle: "类目节点：Kitchen",
  stage: "vetting",
};
/** 打开定款表单，选三个竞品并写好理由，停在提交之前。 */
async function fillFinalize(user: ReturnType<typeof userEvent.setup>) {
  await user.click(press("定款", "定款交接"));
  const panel = within(within(region("定款交接")).getByRole("form"));
  for (const rank of ["01", "20", "70"]) {
    await user.click(panel.getByLabelText(new RegExp(`· B0SAMPLE${rank} ·`)));
    fireEvent.change(panel.getByLabelText(`B0SAMPLE${rank} 入选理由`), {
      target: { value: `参照 ${rank}` },
    });
  }
  fireEvent.change(panel.getByLabelText("定款理由（必填）"), {
    target: { value: "清单已完成" },
  });
}
const planFigures = (panel: HTMLElement) =>
  within(panel)
    .getAllByRole("button", { name: /查看出处$/ })
    .map((figure) => figure.getAttribute("aria-label"));

it("shows a first batch that can be finalized and opens it in the plan page", async () => {
  const user = await show(sample.kept());
  const panel = region("定款交接");
  expect(planFigures(panel)).toEqual([
    "总件数 1,540 件：查看出处",
    "批次 2 批：查看出处",
    "资金占用最高点 42,300.00 CNY：查看出处",
    "资金上限 50,000.00 CNY：查看出处",
    "单件完整成本 5.31 USD：查看出处",
    "第 1 批 · 空运 · 540 件 · 2026-12-20 发货：查看出处",
    "第 2 批 · 海运 · 1,000 件 · 2026-12-23 发货：查看出处",
  ]);
  await user.click(press(/第 2 批 · 海运/, "定款交接"));
  expect(screen.getByRole("dialog")).toHaveTextContent("1,000 件");
  expect(ops.getCalculationSource).toHaveBeenCalledWith("calc-plan");
  await user.keyboard("{Escape}");
  expect(panel).toHaveTextContent(
    `${shortTime("2026-12-14T08:00:00.000Z")} · 本机保存`,
  );
  expect(panel).not.toHaveTextContent("不可定款");
  expect(panel).not.toHaveTextContent("过期");
  expect(press("定款", "定款交接")).toHaveAttribute("aria-disabled", "false");
  await user.click(press("打开补货计划", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledTimes(1);
  expect(openFirstBatch).toHaveBeenCalledWith(target);
});

it("rounds the first batch like the plan page and keeps the exact value in its source", async () => {
  const user = await show(
    sample.kept({
      handoff: {
        ...sample.kept().handoff,
        plan: sample.plan({
          peak: { value: "42300.123456", unit: "CNY" },
          completePerUnit: { value: "5.312345678", unit: "USD" },
        }),
      },
    }),
  );
  const panel = region("定款交接");
  expect(planFigures(panel)).toContain("单件完整成本 ≈5.3123 USD：查看出处");
  await user.click(
    press("资金占用最高点 ≈42,300.1235 CNY：查看出处", "定款交接"),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent("42300.123456 CNY");
  expect(ops.getCalculationSource).toHaveBeenCalledWith("calc-plan");
  await user.keyboard("{Escape}");
  // 确认定款时说的数字与上面一致。
  await fillFinalize(user);
  await user.click(press("提交定款", "定款交接"));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "首批方案的资金占用最高点是 ≈42,300.1235 CNY，上限 50,000.00 CNY。",
  );
});

it("blocks finalizing over the cap and lists every reason of the plan", async () => {
  const reasons = [
    "资金占用最高 61,200 元，超过上限 50,000 元，超出 11,200 元",
    "第 2 批最晚要在 2026-12-18 发出，已经过了",
  ];
  const user = await show(
    sample.kept({
      handoff: {
        ...sample.kept().handoff,
        plan: sample.plan({
          peak: { value: "61200", unit: "CNY" },
          finalizable: false,
          reasons,
        }),
      },
      blockers: [
        {
          code: "planNotFinalizable",
          message: `首批方案有阻止项：${reasons.join("；")}。`,
        },
      ],
    }),
  );
  const panel = region("定款交接");
  // 平台把原因合成一句放在阻止原因里，下面已经逐条列出，不重复一遍。
  expect(panel).toHaveTextContent("还不能定款：首批方案有阻止项，原因见下方。");
  expect(within(panel).getAllByRole("listitem")).toHaveLength(5);
  expect(
    within(panel).getByRole("list", { name: "分批发货" }),
  ).toHaveTextContent("第 2 批 · 海运");
  expect(planFigures(panel)).toContain(
    "资金占用最高点 61,200.00 CNY：查看出处",
  );
  expect(planFigures(panel)).toContain("资金上限 50,000.00 CNY：查看出处");
  const list = within(panel).getByRole("list", { name: "方案不可定款：" });
  expect(
    within(list)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(reasons);
  expect(panel).not.toHaveTextContent("过期");
  const finalize = press("定款", "定款交接");
  expect(finalize).toHaveAttribute("aria-disabled", "true");
  await user.click(finalize);
  expect(screen.queryByLabelText("定款理由（必填）")).not.toBeInTheDocument();
  await user.click(press("打开补货计划", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledWith(target);
});

it("asks for a new calculation once the saved first batch is out of date", async () => {
  const reasons = [
    "所用参数已更新或失效：首批资金上限",
    "首批发出日 2026-12-12 已过",
  ];
  const user = await show(
    sample.kept({
      handoff: {
        ...sample.kept().handoff,
        plan: sample.plan({ stale: true, reasons }),
      },
      blockers: [
        { code: "checklist", message: "排雷清单还有 1 项未完成。" },
        {
          code: "planStale",
          message: `首批方案已过期（${reasons.join("；")}）。`,
        },
      ],
    }),
  );
  const panel = region("定款交接");
  expect(
    within(panel)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual([
    "排雷清单还有 1 项未完成。",
    "首批方案已过期，原因见下方。",
    ...reasons,
    "第 1 批 · 空运 · 540 件 · 2026-12-20 发货",
    "第 2 批 · 海运 · 1,000 件 · 2026-12-23 发货",
  ]);
  const list = within(panel).getByRole("list", {
    name: "方案已过期，需要重新测算：",
  });
  expect(
    within(list)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(reasons);
  // 旧数字仍可查看，但不说成可以定款。
  expect(planFigures(panel)).toContain("总件数 1,540 件：查看出处");
  expect(panel).not.toHaveTextContent("方案不可定款");
  expect(press("定款", "定款交接")).toHaveAttribute("aria-disabled", "true");
  expect(region("2. 成本结构")).toHaveTextContent("方案已过期");
  await user.click(press("打开补货计划", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledWith(target);
});

it("says where to make the first batch when none was saved", async () => {
  const user = await show(
    sample.kept({
      handoff: sample.report().handoff,
      blockers: [{ code: "planMissing", message: "还没有人保存过首批方案。" }],
    }),
  );
  const panel = region("定款交接");
  expect(panel).toHaveTextContent(
    "还没有保存首批方案，请到「补货计划」测算并保存。",
  );
  expect(panel).not.toHaveTextContent("总件数");
  expect(panel).not.toHaveTextContent("0 件");
  expect(press("定款", "定款交接")).toHaveAttribute("aria-disabled", "true");
  expect(
    within(panel).queryByRole("button", { name: "打开补货计划" }),
  ).toBeNull();
  await user.click(press("去补货计划测算", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledWith(target);
});

/** 任务已砍，这个产品没有定款。 */
const dropped = (plan: ReportFirstBatch | null) =>
  sample.kept({
    task: { ...sample.task, stage: "dropped", version: 10 },
    lockedReason: "任务已砍，结论不能再改。",
    handoff: { ...sample.kept().handoff, plan, closed: true },
    blockers: [{ code: "locked", message: "任务已砍，结论不能再改。" }],
  });

it("presents the first batch of an ended task as the last one", async () => {
  const reasons = ["资金占用最高 61,200 元，超过上限 50,000 元"];
  const user = await show(
    dropped(sample.plan({ finalizable: false, reasons })),
  );
  const panel = region("定款交接");
  expect(panel).toHaveTextContent("任务已结束，这是最后保存的方案。");
  // 保存时就有的问题照常列出，但不再说要重新测算。
  expect(
    within(panel).getByRole("list", { name: "方案不可定款：" }),
  ).toHaveTextContent(reasons[0]);
  expect(panel).not.toHaveTextContent(/过期|测算/);
  expect(planFigures(panel)).toHaveLength(7);
  const cost = region("2. 成本结构");
  expect(cost).toHaveTextContent("任务已结束，这是最后保存的方案");
  expect(cost).not.toHaveTextContent("方案已过期");
  await user.click(press("打开补货计划", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledWith({ ...target, stage: "dropped" });
});

it("does not send anyone to make a first batch once the task has ended", async () => {
  await show(dropped(null));
  const text = "任务已结束，没有保存首批方案。";
  const panel = region("定款交接");
  expect(panel).toHaveTextContent(text);
  expect(panel).not.toHaveTextContent(/补货计划|测算/);
  expect(within(panel).queryByRole("button", { name: /补货计划/ })).toBeNull();
  expect(within(region("2. 成本结构")).getByText(text)).toBeVisible();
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
  const user = await show(sample.kept({ access: "unbound" }));
  await user.click(press("定款", "定款交接"));
  const form = within(within(region("定款交接")).getByRole("form"));
  const submit = form.getByRole("button", { name: "提交定款" });
  const pick = (rank: string) =>
    form.getByRole("checkbox", { name: new RegExp(`B0SAMPLE${rank}`) });
  await user.click(pick("20"));
  await user.click(pick("70"));
  await user.click(submit);
  const [first] = form.getAllByRole("checkbox", { name: /B0SAMPLE/ });
  expectBlamed(
    first,
    "请选 3 到 7 个对标竞品，现在是 2 个。",
    form.getByRole("group", { name: /^对标竞品/ }),
  );
  await user.click(pick("01"));
  for (const rank of ["01", "20", "70"]) {
    const why = form.getByLabelText(`B0SAMPLE${rank} 入选理由`);
    await user.click(submit);
    expectBlamed(why, `请填写 B0SAMPLE${rank} 的入选理由。`);
    await user.type(why, `参照 ${rank}`);
  }
  await user.click(submit);
  const reason = form.getByLabelText("定款理由（必填）");
  expectBlamed(reason, "请填写定款理由。");
  await user.type(reason, "清单已完成");
  await user.click(submit);
  const owner = form.getByRole("checkbox", { name: /我是负责人/ });
  expectBlamed(owner, "请确认你是负责人，再提交定款。");
  await user.click(owner);
  await user.click(submit);
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "确认定款「硅胶烘焙垫」",
  );
  expect(
    within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }),
  ).toHaveFocus();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(submit).toHaveFocus());
  expect(api.finalizeCandidate).not.toHaveBeenCalled();
  await user.click(submit);
  await user.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "确认定款",
    }),
  );
  expect(api.finalizeCandidate).toHaveBeenCalledWith({
    reportId: "report-1",
    taskVersion: 9,
    planCalculationId: "calc-plan",
    competitors: [
      { asin: "B0SAMPLE01", reason: "参照 01" },
      { asin: "B0SAMPLE20", reason: "参照 20" },
      { asin: "B0SAMPLE70", reason: "参照 70" },
    ],
    reason: "清单已完成",
    ownerConfirmed: true,
  });
});

it("points at the competitor whose reason the platform refused", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  // 理由里像密钥的文字只有平台能查出来。
  const message = "竞品的入选理由不能超过 1000 字或包含凭据。";
  vi.mocked(api.finalizeCandidate).mockRejectedValueOnce({
    code: "OPS_FINALIZE_BLOCKED",
    message,
    field: "B0SAMPLE20-reason",
  });
  await user.click(press("提交定款", "定款交接"));
  await user.click(press("确认定款"));
  await waitFor(() =>
    expectBlamed(screen.getByLabelText("B0SAMPLE20 入选理由"), message),
  );
});

/** 定款之后平台返回的内容：方案按定款时保存。 */
const finalized = () =>
  sample.kept({
    task: { ...sample.task, stage: "finalized", version: 10 },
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
  });

it("shows the stored handoff once finalizing succeeded", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  await user.click(press("提交定款", "定款交接"));
  vi.mocked(api.getReport).mockResolvedValue(finalized());
  await user.click(press("确认定款"));
  const panel = region("定款交接");
  expect(await within(panel).findByText("已定款")).toBeVisible();
  expect(panel).toHaveTextContent("头部参照");
  expect(screen.queryByLabelText("定款理由（必填）")).not.toBeInTheDocument();
  expect(within(panel).queryByRole("button", { name: "定款" })).toBeNull();
  // 定款按钮已经不在，焦点回到报告标题。
  expect(screen.getByRole("heading", { name: "硅胶烘焙垫" })).toHaveFocus();
  expect(api.finalizeCandidate).toHaveBeenCalledTimes(1);
});

it("keeps the input and says why when the platform refuses to finalize", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  const panel = region("定款交接");
  let refuse!: (reason: unknown) => void;
  vi.mocked(api.finalizeCandidate).mockReturnValueOnce(
    new Promise((_, reject) => {
      refuse = reject;
    }),
  );
  await user.click(press("提交定款", "定款交接"));
  await user.click(press("确认定款"));
  // 平台要重算几秒，这段时间不能重复提交，也不能离开。
  expect(press("正在处理…", "定款交接")).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  expect(press("打开补货计划", "定款交接")).toBeDisabled();
  const message =
    "还不能定款：首批方案按今天（2026-12-31）重新测算：资金占用最高 50,200 元，超过上限 50,000 元，超出 200 元。";
  await act(async () => refuse({ code: "OPS_FINALIZE_BLOCKED", message }));
  const alert = within(panel).getByRole("alert");
  expect(alert).toHaveTextContent(message);
  expect(alert).toHaveFocus();
  expect(within(panel).getByLabelText("定款理由（必填）")).toHaveValue(
    "清单已完成",
  );
  expect(within(panel).getByLabelText("B0SAMPLE20 入选理由")).toHaveValue(
    "参照 20",
  );
  expect(panel).not.toHaveTextContent("已定款");
  expect(press("打开补货计划", "定款交接")).toBeEnabled();
  expect(api.getReport).toHaveBeenCalledTimes(1);
});

/** 打开报告之后，另一个窗口又保存了一份方案。 */
const replanned = () =>
  sample.kept({
    task: { ...sample.task, stage: "vetting", version: 10 },
    handoff: {
      ...sample.kept().handoff,
      plan: sample.plan({
        calculationId: "calc-plan-2",
        units: 4000,
        peak: { value: "48760", unit: "CNY" },
      }),
    },
  });
const savedAgain = {
  code: "OPS_REPORT_CHANGED",
  message: "首批方案已另存一份，请核对最新的方案后再定款。",
};

it("shows the plan saved meanwhile and keeps the input for another confirmation", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  vi.mocked(api.finalizeCandidate).mockRejectedValueOnce(savedAgain);
  vi.mocked(api.getReport).mockResolvedValue(replanned());
  await user.click(press("提交定款", "定款交接"));
  await user.click(press("确认定款"));
  const panel = region("定款交接");
  const alert = await within(panel).findByRole("alert");
  expect(alert).toHaveTextContent(
    `${savedAgain.message}已重新读取，填写的内容还在。`,
  );
  expect(alert).toHaveFocus();
  // 上面已经是新方案，填过的还在。
  expect(planFigures(panel)).toContain("总件数 4,000 件：查看出处");
  expect(within(panel).getByLabelText("定款理由（必填）")).toHaveValue(
    "清单已完成",
  );
  expect(within(panel).getByLabelText("B0SAMPLE20 入选理由")).toHaveValue(
    "参照 20",
  );
  // 重新确认的是新数字，提交的也是这一份。
  await user.click(press("提交定款", "定款交接"));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "首批方案的资金占用最高点是 48,760.00 CNY",
  );
  await user.click(press("确认定款"));
  expect(api.finalizeCandidate).toHaveBeenLastCalledWith(
    expect.objectContaining({
      taskVersion: 10,
      planCalculationId: "calc-plan-2",
      reason: "清单已完成",
    }),
  );
  expect(api.finalizeCandidate).toHaveBeenCalledTimes(2);
});

it("keeps the draft but does not confirm a replacement plan over the cap", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  const message = "首批方案资金占用已超过上限。";
  vi.mocked(api.finalizeCandidate).mockRejectedValueOnce(savedAgain);
  vi.mocked(api.getReport).mockResolvedValue({
    ...replanned(),
    blockers: [{ code: "planNotFinalizable", message }],
  });
  await user.click(press("提交定款", "定款交接"));
  await user.click(press("确认定款"));
  const panel = within(region("定款交接"));
  expect(await panel.findByRole("alert")).toHaveTextContent("已重新读取");
  expect(panel.getByLabelText("定款理由（必填）")).toHaveValue("清单已完成");
  await user.click(press("提交定款", "定款交接"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(panel.getByRole("alert")).toHaveTextContent(message);
  expect(api.finalizeCandidate).toHaveBeenCalledTimes(1);
});

it("keeps the input and reads again on the next try when the new plan could not be read", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  vi.mocked(api.finalizeCandidate).mockRejectedValue(savedAgain);
  vi.mocked(api.getReport)
    .mockRejectedValueOnce("读取失败。")
    .mockResolvedValue(replanned());
  const panel = region("定款交接");
  const submit = async () => {
    await user.click(press("提交定款", "定款交接"));
    await user.click(press("确认定款"));
  };
  await submit();
  const alert = await within(panel).findByRole("alert");
  expect(alert).toHaveTextContent(savedAgain.message);
  expect(alert).not.toHaveTextContent("已重新读取");
  expect(screen.getByText(/^刷新失败：读取失败。/)).toBeVisible();
  expect(planFigures(panel)).toContain("总件数 1,540 件：查看出处");
  await submit();
  expect(await within(panel).findByText(/已重新读取/)).toBeVisible();
  expect(screen.queryByText(/^刷新失败/)).toBeNull();
  expect(planFigures(panel)).toContain("总件数 4,000 件：查看出处");
  expect(within(panel).getByLabelText("定款理由（必填）")).toHaveValue(
    "清单已完成",
  );
});

it("does not finalize twice when only the refresh after it failed", async () => {
  const user = await show(sample.kept());
  await fillFinalize(user);
  await user.click(press("提交定款", "定款交接"));
  vi.mocked(api.getReport)
    .mockRejectedValueOnce("读取失败。")
    .mockResolvedValue(finalized());
  await user.click(press("确认定款"));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(
    "已保存，但刷新失败。点「刷新」重新读取，不用再次提交。下面是上次读取的内容。",
  );
  // 说明在页面顶部，表单在页面底部，要把人带过去。
  expect(alert).toHaveFocus();
  const again = press("定款", "定款交接");
  expect(again).toHaveAttribute("aria-disabled", "true");
  await user.click(again);
  expect(screen.queryByLabelText("定款理由（必填）")).not.toBeInTheDocument();
  vi.mocked(api.getReport).mockRejectedValueOnce("读取失败。");
  await user.click(press("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent("已保存");
  // 之后由人自己刷新，焦点留在按钮上。
  expect(press("刷新")).toHaveFocus();
  await user.click(press("刷新"));
  expect(await within(region("定款交接")).findByText("已定款")).toBeVisible();
  expect(api.finalizeCandidate).toHaveBeenCalledTimes(1);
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
  const user = await show(finalized());
  const panel = region("定款交接");
  expect(panel).toHaveTextContent("已定款");
  expect(panel).toHaveTextContent("头部参照");
  expect(planFigures(panel)).toHaveLength(7);
  expect(panel).toHaveTextContent(
    "竞品跟踪和动态补货尚未实现，这里只保存内容，不会自动推送。",
  );
  expect(screen.queryByRole("button", { name: "定款" })).toBeNull();
  // 任务结束后仍可查看方案明细，能不能再保存由补货计划页说明。
  await user.click(press("打开补货计划", "定款交接"));
  expect(openFirstBatch).toHaveBeenCalledWith({
    ...target,
    stage: "finalized",
  });
});

it("moves focus to a chosen part of the page", async () => {
  const user = await show();
  const jumps = screen.getByRole("group", { name: "跳转到" });
  await user.click(within(jumps).getByRole("button", { name: "团队评审" }));
  expect(screen.getByRole("heading", { name: "团队评审" })).toHaveFocus();
});

it.each(["定款", "砍掉"])(
  "resumes navigation only after confirming and saving %s",
  async (action) => {
    const user = await show(sample.kept());
    if (action === "定款") await fillFinalize(user);
    else {
      await user.click(press("修改结论", "负责人结论"));
      await user.click(screen.getByRole("radio", { name: "砍" }));
      await user.type(screen.getByLabelText("理由（必填）"), "头部集中");
    }
    const write =
      action === "定款" ? api.finalizeCandidate : api.concludeReport;
    const refresh = screen.getByText("刷新", { selector: "button" });
    async function leave() {
      await user.click(refresh);
      const unsaved = within(screen.getByRole("dialog"));
      await user.click(unsaved.getByRole("button", { name: "保存后离开" }));
      const confirm = within(
        await screen.findByRole("dialog", {
          name: new RegExp(`^确认${action}`),
        }),
      );
      await waitFor(() =>
        expect(confirm.getByRole("button", { name: "取消" })).toHaveFocus(),
      );
      return confirm.getByRole("button", { name: `确认${action}` });
    }
    await leave();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(write).not.toHaveBeenCalled();
    expect(ops.listBoard).toHaveBeenCalledTimes(1);
    const saving = hold(write);
    await user.click(await leave());
    expect(write).toHaveBeenCalledTimes(1);
    expect(ops.listBoard).toHaveBeenCalledTimes(1);
    await saving.answer();
    await waitFor(() => expect(ops.listBoard).toHaveBeenCalledTimes(2));
    expect(write).toHaveBeenCalledTimes(1);
  },
);

it.each([
  ["定款", "定款交接"],
  ["砍掉", "负责人结论"],
])(
  "does not ask to confirm %s again while it is being written",
  async (action, part) => {
    const user = await show(sample.kept());
    if (action === "定款") await fillFinalize(user);
    else {
      await user.click(press("修改结论", part));
      await user.click(screen.getByRole("radio", { name: "砍" }));
      await user.type(screen.getByLabelText("理由（必填）"), "头部集中");
    }
    await user.click(press(/^(提交定款|保存结论)$/, part));
    const write =
      action === "定款" ? api.finalizeCandidate : api.concludeReport;
    const writing = hold(write);
    await user.click(press(`确认${action}`));
    await user.click(press("正在处理…", part));
    expect(screen.queryByRole("dialog")).toBeNull();
    // 被拒绝时原因就在表单里，没有被确认框盖住。
    await writing.refuse("运营数据操作失败，请重试。");
    expect(within(region(part)).getByRole("alert")).toHaveFocus();
    expect(write).toHaveBeenCalledTimes(1);
  },
);

it.each([
  ["生成新版本", "硅胶烘焙垫", "目标日销", "30", "请在本版重新给出结论。"],
  ["重新评分", "综合评分", "市场与 Top5 理由", "头部集中", "综合评分未通过。"],
  ["重新评分", "综合评分", "市场与 Top5 理由", "需求稳定", ""],
])(
  "opens the finalizing form after saving %s first only when it can still be finalized (%#)",
  async (open, part, field, text, blocker) => {
    const user = await show(sample.kept());
    await user.click(press(open, part));
    await user.type(screen.getByLabelText(field), text);
    await user.click(press("定款", "定款交接"));
    twoVersions();
    vi.mocked(api.generateReport).mockResolvedValue({
      id: "report-2",
      reportNo: 2,
      created: true,
    });
    vi.mocked(api.getReport).mockImplementation(async (id) =>
      sample.kept({
        version: sample.version({ id }),
        blockers: blocker ? [{ code: "after", message: blocker }] : [],
      }),
    );
    await user.click(press("保存后离开"));
    // 保存期间不能离开这一页，按钮恢复时接着要做的事已经做完。
    await waitFor(() =>
      expect(press("打开补货计划", "定款交接")).toBeEnabled(),
    );
    expect(api.getReport).toHaveBeenCalledTimes(2);
    const reason = screen.queryByLabelText("定款理由（必填）");
    if (!blocker) {
      expect(reason).toBeVisible();
      return;
    }
    expect(region("定款交接")).toHaveTextContent(`还不能定款：${blocker}`);
    expect(reason).toBeNull();
    const button = press("定款", "定款交接");
    expect(button).toHaveAttribute("aria-expanded", "false");
    // 还是同一版时焦点回到点过的「定款」，原因就在下面。
    if (open === "重新评分") expect(button).toHaveFocus();
  },
);

it("stays on the version it just generated when a refresh waited for the save", async () => {
  const user = await show(sample.kept());
  // 在第 1 版保存过之后，页面固定看这一版。
  const update = "更新「试发布观察 2–3 天」";
  await user.click(press(update, "定款前排雷清单"));
  await user.click(press("保存", "定款前排雷清单"));
  await ready(update, "定款前排雷清单");
  await user.click(press("生成新版本", "硅胶烘焙垫"));
  await user.type(screen.getByLabelText("目标日销"), "30");
  await user.click(press("刷新"));
  twoVersions();
  vi.mocked(api.generateReport).mockResolvedValue({
    id: "report-2",
    reportNo: 2,
    created: true,
  });
  vi.mocked(api.getReport).mockImplementation(async (id) =>
    sample.kept({ version: sample.version({ id }) }),
  );
  await user.click(press("保存后离开"));
  await waitFor(() => expect(ops.listBoard).toHaveBeenCalledTimes(2));
  await ready("生成新版本", "硅胶烘焙垫");
  expect(api.getReport).toHaveBeenLastCalledWith("report-2");
  expect(screen.getByRole("combobox", { name: "版本" })).toHaveTextContent(
    "第 2 版",
  );
});

it("says which score and verdict it was reading when it replaces them", async () => {
  const user = await show(sample.kept());
  await user.click(press("重新评分", "综合评分"));
  await user.click(press("保存评分", "综合评分"));
  expect(api.scoreReport).toHaveBeenCalledWith(
    "report-1",
    expect.any(Array),
    "calc-score",
  );
  await ready("修改结论", "负责人结论");
  await user.click(press("修改结论", "负责人结论"));
  await user.click(screen.getByRole("radio", { name: "待定" }));
  await user.type(screen.getByLabelText("理由（必填）"), "再看一周");
  await user.click(press("保存结论", "负责人结论"));
  expect(api.concludeReport).toHaveBeenCalledWith(
    expect.objectContaining({ decisionId: "decision-1" }),
  );
});
