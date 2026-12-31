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
import { afterEach, expect, it, vi } from "vitest";
import {
  UnsavedChangesProvider,
  useGuardedNavigation,
} from "@/components/ui/unsaved-changes";
import type {
  BatchPlan,
  FirstBatch,
  FirstBatchDetail,
  FirstBatchEntry,
  FirstBatchPage,
  PlanBatch,
} from "@/lib/first-batch";
import { Replenishment } from "./Replenishment";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const cny = (amount: string) => ({ amount, currency: "CNY" as const });
const usd = (amount: string) => ({ amount, currency: "USD" as const });

function batch(overrides: Partial<PlanBatch> = {}): PlanBatch {
  return {
    number: 1,
    channel: "示例货代|空派|美西",
    units: 180,
    cartons: 6,
    billable: { value: "72", unit: "kg" },
    labelBy: "2027-01-19",
    latestShipOn: null,
    shipOn: "2027-01-20",
    arriveOn: "2027-01-30",
    shelfOn: "2027-02-06",
    soldOutOn: "2027-03-15",
    daysToSell: 37,
    coverDays: "36.5",
    purchase: cny("2160"),
    handling: cny("180"),
    freight: cny("3240.5"),
    duty: cny("0"),
    placement: cny("0"),
    funds: cny("5580.5"),
    storagePerUnit: usd("0.05"),
    completePerUnit: usd("7.2"),
    ...overrides,
  };
}

function plan(overrides: Partial<BatchPlan> = {}): BatchPlan {
  return {
    split: ["0.3", "0.7"],
    units: 540,
    batches: [
      batch(),
      batch({
        number: 2,
        channel: "示例货代|海运快船|美西",
        units: 360,
        cartons: 12,
        labelBy: "2027-01-27",
        latestShipOn: "2027-01-28",
        shipOn: "2027-01-28",
        arriveOn: "2027-02-22",
        billable: { value: "0.346", unit: "m³" },
        shelfOn: "2027-03-01",
        soldOutOn: "2027-04-20",
        daysToSell: 50,
        funds: cny("7560"),
      }),
    ],
    completePerUnit: usd("6.4321"),
    storagePerUnit: usd("0.12"),
    peak: cny("13140.5"),
    peakOn: "2027-01-28",
    conservativePeak: cny("13900"),
    stockOutDays: { expected: 0, optimistic: 3, conservative: 0 },
    issues: [
      {
        code: "minimum_billable",
        blocking: false,
        batch: 1,
        message:
          "第 1 批计费量 72 kg，低于渠道 示例货代|空派|美西 的起运量 80 kg，按起运量收费",
      },
    ],
    ...overrides,
  };
}

const baseline = plan({
  split: ["1"],
  batches: [
    batch({
      channel: "示例货代|海运慢船|美西",
      units: 540,
      cartons: 18,
      funds: cny("11200"),
    }),
  ],
  completePerUnit: usd("6.01"),
  storagePerUnit: usd("0.35"),
  peak: cny("15200"),
  peakOn: "2027-01-22",
  stockOutDays: { expected: 0, optimistic: 0, conservative: 0 },
  issues: [],
});

const param = {
  id: "p1",
  version: 2,
  table: "replenish_rule",
  key: "production_days",
  effectiveFrom: "2026-12-31",
  effectiveTo: null,
};

function firstBatch(overrides: Partial<FirstBatch> = {}): FirstBatch {
  return {
    calculationId: null,
    calculatedAt: null,
    calculatedBy: null,
    stale: false,
    staleReason: null,
    orderOn: "2026-12-31",
    readyOn: "2027-01-17",
    cap: cny("50000"),
    finalizable: true,
    affordableUnits: null,
    plan: plan(),
    alternatives: [
      plan(),
      plan({
        split: ["0.2", "0.3", "0.5"],
        batches: [batch(), batch({ number: 2 }), batch({ number: 3 })],
        completePerUnit: usd("6.9"),
      }),
      baseline,
    ],
    baseline,
    cash: [
      { on: "2026-12-31", occupied: "1944" },
      { on: "2027-01-07", occupied: "6480" },
      { on: "2027-01-28", occupied: "13140.5" },
      { on: "2027-02-20", occupied: "11040.25" },
      { on: "2027-04-03", occupied: "-3159.75" },
    ],
    events: [
      { on: "2026-12-31", kind: "deposit", label: "定金", amount: "-1944" },
      { on: "2027-01-07", kind: "balance", label: "尾款", amount: "-4536" },
      {
        on: "2027-01-28",
        kind: "freight",
        label: "第 2 批头程",
        amount: "-6300.5",
      },
      {
        on: "2027-01-28",
        kind: "handling",
        label: "第 2 批国内处理费",
        amount: "-360",
      },
      { on: "2027-02-20", kind: "payout", label: "回款", amount: "2100.25" },
      { on: "2027-04-03", kind: "payout", label: "回款", amount: "14200" },
    ],
    suggestions: [],
    skipped: ["示例货代|卡派|美西：发货日没有有效报价"],
    inputs: [
      {
        label: "单件重量",
        value: "420",
        unit: "g",
        origin: "evidence",
        reference: null,
        evidenceId: "e1",
      },
      {
        label: "售价",
        value: "15.99",
        unit: "USD",
        origin: "evidence",
        reference: null,
        evidenceId: "e1",
      },
      {
        label: "生产天数",
        value: "7",
        unit: "天",
        origin: "param",
        reference: param,
        evidenceId: null,
      },
      {
        label: "下单件数",
        value: "540",
        unit: "件",
        origin: "manual",
        reference: null,
        evidenceId: null,
      },
    ],
    lines: [
      { item: "单件完整成本", value: "6.4321", unit: "USD", params: [param] },
    ],
    ...overrides,
  };
}

const saved = (overrides: Partial<FirstBatch> = {}) =>
  firstBatch({
    calculationId: "calc1",
    calculatedAt: "2026-12-31T08:00:00.000Z",
    calculatedBy: "human:local",
    ...overrides,
  });

function overLimit(overrides: Partial<FirstBatch> = {}) {
  return firstBatch({
    finalizable: false,
    affordableUnits: 1410,
    plan: plan({
      units: 1800,
      peak: cny("61230"),
      issues: [
        {
          code: "funding_cap",
          blocking: true,
          batch: null,
          message: "资金占用最高 61,230 元，超过上限 50,000 元，超出 11,230 元",
        },
        {
          code: "cover_low",
          blocking: false,
          batch: 1,
          message:
            "第 1 批上架当天按乐观销量只够卖 21 天，低于 28 天，容易断货",
        },
      ],
    }),
    suggestions: ["减少首批件数", "改用更便宜的渠道"],
    ...overrides,
  });
}

function entry(overrides: Partial<FirstBatchEntry> = {}): FirstBatchEntry {
  return {
    candidateId: "c1",
    taskId: "t1",
    taskTitle: "类目节点：Kitchen",
    stage: "vetting",
    asin: "B0TEST0001",
    title: "硅胶烘焙垫",
    latest: null,
    ...overrides,
  };
}

const summary: NonNullable<FirstBatchEntry["latest"]> = {
  calculationId: "calc1",
  calculatedAt: "2026-12-31T08:00:00.000Z",
  units: 540,
  batches: 2,
  peak: cny("13140.5"),
  completePerUnit: usd("6.4321"),
  finalizable: true,
  stale: false,
};

function list(
  entries: FirstBatchEntry[] = [entry()],
  overrides: Partial<FirstBatchPage> = {},
): FirstBatchPage {
  return {
    entries,
    total: entries.length,
    page: 1,
    pageSize: 30,
    ...overrides,
  };
}

function detail(overrides: Partial<FirstBatchDetail> = {}): FirstBatchDetail {
  return {
    entry: entry(),
    canLoadRules: false,
    missing: [],
    defaults: {
      orderUnits: 540,
      productionDays: 7,
      minimumOrder: 100,
      depositShare: "0.3",
      adCostUsd: "3.2",
      sales: [
        { fromDay: 0, dailyUnits: "3" },
        { fromDay: 14, dailyUnits: "6" },
        { fromDay: 28, dailyUnits: "10" },
      ],
      salesSource: "小市场目标月销 300 件",
    },
    latest: null,
    ...overrides,
  };
}

const defaults = {
  orderUnits: null,
  productionDays: null,
  minimumOrder: null,
  depositShare: null,
  adCostUsd: null,
  sales: null,
};

class Failure {
  constructor(readonly reason: unknown) {}
}
const fail = (message: string, code = "storage_unavailable") =>
  new Failure({ code, message });

/** 按命令排队返回，最后一个值重复使用；没有准备的命令直接报错。 */
function serve(replies: Record<string, unknown[]>) {
  invoke.mockImplementation(async (command: string) => {
    const queue = replies[command];
    if (!queue?.length) throw new Error(`没有准备 ${command} 的返回值`);
    const next = queue.length > 1 ? queue.shift() : queue[0];
    if (next instanceof Failure) throw next.reason;
    return next;
  });
}

const calls = (command: string) =>
  invoke.mock.calls
    .filter(([name]) => name === command)
    .map(([, args]) => args);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, failed) => {
    resolve = done;
    reject = failed;
  });
  return { promise, resolve, reject };
}

function Leave({ onLeave }: { onLeave: () => void }) {
  const guard = useGuardedNavigation();
  return <button onClick={() => guard(onLeave)}>去其他页面</button>;
}

function mount(onLeave = () => {}) {
  render(
    <UnsavedChangesProvider>
      <Leave onLeave={onLeave} />
      <Replenishment />
    </UnsavedChangesProvider>,
  );
  return userEvent.setup();
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });

async function openPlan(
  replies: Record<string, unknown[]> = {},
  onLeave?: () => void,
) {
  serve({
    list_ops_first_batches: [list()],
    get_ops_first_batch: [detail()],
    ...replies,
  });
  const user = mount(onLeave);
  await user.click(await screen.findByRole("button", { name: /^测算/ }));
  await waitFor(() =>
    expect(screen.queryByText("正在读取首批方案…")).toBeNull(),
  );
  expect(
    screen.getByRole("heading", { level: 2, name: "硅胶烘焙垫" }),
  ).toBeVisible();
  return user;
}

it("reports loading, retries a failed read and tells where candidates come from", async () => {
  serve({
    list_ops_first_batches: [fail("本机运营库暂时无法读取。"), list([])],
  });
  const user = mount();
  expect(screen.getByRole("status")).toHaveTextContent("正在读取");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "本机运营库暂时无法读取",
  );
  await user.click(button("重试"));
  expect(await screen.findByText(/任务看板/)).toHaveTextContent(/成本证据/);
  expect(screen.queryByRole("table")).toBeNull();
  expect(calls("list_ops_first_batches")).toEqual([{ page: 1 }, { page: 1 }]);
});

it("lists candidates with stage, latest plan, conclusion and stale state in words", async () => {
  serve({
    list_ops_first_batches: [
      list([
        entry({ latest: summary }),
        entry({
          candidateId: "c2",
          asin: "B0TEST0002",
          title: null,
          latest: { ...summary, finalizable: false },
        }),
        entry({
          candidateId: "c3",
          asin: "B0TEST0003",
          title: "折叠沥水架",
          latest: { ...summary, stale: true },
        }),
        entry({ candidateId: "c4", asin: "B0TEST0004", title: "量勺" }),
      ]),
    ],
  });
  mount();
  const row = async (name: RegExp) =>
    within(await screen.findByRole("row", { name }));
  const first = await row(/B0TEST0001/);
  expect(first.getByText(/排雷中/)).toBeVisible();
  expect(first.getByText(/540 件 · 2 批/)).toBeVisible();
  expect(first.getByText(/13,140\.50 CNY/)).toBeVisible();
  expect(first.getByText(/6\.4321 USD/)).toBeVisible();
  expect(first.getByText("可定款")).toBeVisible();
  const second = await row(/B0TEST0002/);
  expect(second.getByText("不可定款")).toBeVisible();
  const third = await row(/B0TEST0003/);
  expect(third.getByText("已过期")).toBeVisible();
  expect(third.queryByText("可定款")).toBeNull();
  const fourth = await row(/B0TEST0004/);
  expect(fourth.getByText("尚未测算")).toBeVisible();
  expect(fourth.queryByText(/^0/)).toBeNull();
});

it("pages through candidates and drops a late answer for the previous page", async () => {
  const slow = deferred<FirstBatchPage>();
  const second = list([entry({ asin: "B0TEST0031" })], { total: 31, page: 2 });
  serve({
    list_ops_first_batches: [
      list([entry()], { total: 31 }),
      slow.promise,
      second,
    ],
  });
  const user = mount();
  expect(await screen.findByText("第 1 页，共 31 个候选")).toBeVisible();
  expect(button("上一页")).toBeDisabled();
  await user.click(button("刷新"));
  await user.click(button("下一页"));
  expect(await screen.findByText("B0TEST0031")).toBeVisible();
  expect(calls("list_ops_first_batches")).toEqual([
    { page: 1 },
    { page: 1 },
    { page: 2 },
  ]);
  expect(button("下一页")).toBeDisabled();
  await act(async () => slow.resolve(list([entry({ asin: "B0TESTLATE" })])));
  expect(screen.queryByText("B0TESTLATE")).toBeNull();
});

it("keeps the previous list readable when a refresh fails", async () => {
  serve({
    list_ops_first_batches: [
      list(),
      fail("本机运营库暂时无法读取。"),
      list([entry({ latest: summary })]),
    ],
  });
  const user = mount();
  await screen.findByText("尚未测算");
  await user.click(button("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：本机运营库暂时无法读取。下面是上次读取的内容。",
  );
  expect(screen.getByText("尚未测算")).toBeVisible();
  await user.click(button("刷新"));
  expect(await screen.findByText("可定款")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("lists missing data and where to add it, then loads defaults only after confirmation", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        canLoadRules: true,
        missing: ["缺少采购价证据", "缺少首批补货参数"],
      }),
      detail({ missing: ["缺少采购价证据"] }),
    ],
    load_ops_default_rules: [18],
  });
  expect(screen.getByText("缺少采购价证据")).toBeVisible();
  expect(screen.getByText(/「任务看板」/)).toHaveTextContent(/「物流费率库」/);
  expect(screen.getByText(/「任务看板」/)).toHaveTextContent(
    /应用内暂无编辑页面/,
  );
  expect(screen.queryByRole("button", { name: "试算" })).toBeNull();
  await user.click(button("载入默认参数"));
  expect(calls("load_ops_default_rules")).toHaveLength(0);
  expect(screen.getByText(/首批补货参数的默认值/)).toBeVisible();
  await user.click(button("确认载入"));
  await waitFor(() =>
    expect(screen.queryByText("缺少首批补货参数")).toBeNull(),
  );
  expect(calls("load_ops_default_rules")).toHaveLength(1);
  expect(calls("get_ops_first_batch")).toHaveLength(2);
  expect(screen.queryByRole("button", { name: "载入默认参数" })).toBeNull();
});

it("shows default values with units and lets the platform fill untouched fields", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("");
  expect(screen.getByText("留空用默认值 540 件")).toBeVisible();
  expect(screen.getByText("留空用默认值 7 天")).toBeVisible();
  expect(screen.getByText("留空用默认值 100 件")).toBeVisible();
  expect(screen.getByText("留空用默认值 30%")).toBeVisible();
  expect(screen.getByText("留空用默认值 3.20 USD")).toBeVisible();
  expect(screen.getByText(/小市场目标月销 300 件/)).toBeVisible();
  expect(screen.getByText(/第 14 天起每天 6 件/)).toBeVisible();
  await user.click(button("试算"));
  await screen.findByRole("heading", { name: "试算结果（未保存）" });
  expect(calls("preview_ops_first_batch")).toEqual([
    { candidateId: "c1", options: defaults },
  ]);
  expect(calls("save_ops_first_batch")).toHaveLength(0);
});

it("says a missing default is unknown instead of showing zero", async () => {
  await openPlan({
    get_ops_first_batch: [
      detail({
        defaults: {
          ...detail().defaults,
          orderUnits: null,
          minimumOrder: null,
        },
      }),
    ],
  });
  expect(screen.getByText("留空由平台按预测销量计算")).toBeVisible();
  expect(screen.getByText("留空表示没有起订量要求")).toBeVisible();
  expect(screen.queryByText(/默认值 0/)).toBeNull();
});

it("sends the manual values as decimal text without rounding", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await user.type(screen.getByLabelText("生产天数（天）"), "10");
  await user.type(screen.getByLabelText("起订量（件）"), "300");
  await user.type(screen.getByLabelText("定金比例（%）"), "28.35");
  await user.type(screen.getByLabelText("单件广告费（USD）"), "2.75");
  await user.click(button("自定义日销"));
  const second = screen.getByLabelText("第 2 段日销（件/天）");
  await user.clear(second);
  await user.type(second, "7.5");
  await user.click(button("移除第 3 段"));
  await user.click(button("试算"));
  await waitFor(() =>
    expect(calls("preview_ops_first_batch")).toEqual([
      {
        candidateId: "c1",
        options: {
          orderUnits: 600,
          productionDays: 10,
          minimumOrder: 300,
          depositShare: "0.2835",
          adCostUsd: "2.75",
          sales: [
            { fromDay: 0, dailyUnits: "3" },
            { fromDay: 14, dailyUnits: "7.5" },
          ],
        },
      },
    ]),
  );
});

it.each([
  ["0", "0"],
  ["5", "0.05"],
  ["100", "1"],
  ["12.5", "0.125"],
])("sends a %s%% deposit as %s", async (percent, share) => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.type(screen.getByLabelText("定金比例（%）"), percent);
  await user.click(button("试算"));
  await waitFor(() =>
    expect(calls("preview_ops_first_batch")).toEqual([
      { candidateId: "c1", options: { ...defaults, depositShare: share } },
    ]),
  );
});

it("explains invalid input beside the field and does not call the platform", async () => {
  const user = await openPlan();
  const units = screen.getByLabelText("下单件数（件）");
  await user.type(units, "0");
  await user.type(screen.getByLabelText("定金比例（%）"), "130");
  await user.click(button("试算"));
  expect(units).toHaveAttribute("aria-invalid", "true");
  expect(units).toHaveAccessibleDescription(/请填写大于 0 的整数/);
  await waitFor(() => expect(units).toHaveFocus());
  expect(screen.getByLabelText("定金比例（%）")).toHaveAccessibleDescription(
    /0 到 100/,
  );
  expect(calls("preview_ops_first_batch")).toHaveLength(0);
  await user.clear(units);
  expect(units).not.toHaveAttribute("aria-invalid", "true");
});

it("applies the platform's own limits beside each field before calling it", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  const days = screen.getByLabelText("生产天数（天）");
  await user.type(days, "366");
  await user.click(button("自定义日销"));
  const start = screen.getByLabelText("第 3 段从第几天起");
  const sold = screen.getByLabelText("第 1 段日销（件/天）");
  await user.clear(start);
  await user.type(start, "730");
  await user.clear(sold);
  await user.type(sold, "0");
  await user.click(button("试算"));
  expect(days).toHaveAccessibleDescription(/0 到 365/);
  expect(start).toHaveAccessibleDescription(/不超过 729/);
  expect(sold).toHaveAccessibleDescription(/大于 0/);
  expect(calls("preview_ops_first_batch")).toHaveLength(0);
  for (const [field, value] of [
    [days, "365"],
    [start, "729"],
    [sold, "0.001"],
  ] as const) {
    await user.clear(field);
    await user.type(field, value);
  }
  await user.click(button("试算"));
  await waitFor(() =>
    expect(calls("preview_ops_first_batch")).toEqual([
      {
        candidateId: "c1",
        options: {
          ...defaults,
          productionDays: 365,
          sales: [
            { fromDay: 0, dailyUnits: "0.001" },
            { fromDay: 14, dailyUnits: "6" },
            { fromDay: 729, dailyUnits: "10" },
          ],
        },
      },
    ]),
  );
});

it("edits sales phases by keyboard, checks their order and restores the default curve", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  button("自定义日销").focus();
  await user.keyboard("{Enter}");
  // 第一段固定从上架当天开始，焦点落到它的日销。
  expect(screen.getByLabelText("第 1 段日销（件/天）")).toHaveFocus();
  expect(screen.queryByLabelText("第 1 段从第几天起")).toBeNull();
  await user.click(button("添加一段"));
  const day = screen.getByLabelText("第 4 段从第几天起");
  expect(day).toHaveFocus();
  await user.type(day, "20");
  await user.type(screen.getByLabelText("第 4 段日销（件/天）"), "12");
  await user.click(button("试算"));
  expect(day).toHaveAccessibleDescription(/要晚于上一段/);
  expect(calls("preview_ops_first_batch")).toHaveLength(0);
  button("移除第 4 段").focus();
  await user.keyboard("{Enter}");
  expect(button("添加一段")).toHaveFocus();
  await user.click(button("恢复默认日销"));
  expect(button("自定义日销")).toHaveFocus();
  await user.click(button("试算"));
  await waitFor(() =>
    expect(calls("preview_ops_first_batch")).toEqual([
      { candidateId: "c1", options: defaults },
    ]),
  );
});

it("shows units, batches, channels, latest ship dates and the capital peak of a trial", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.click(button("试算"));
  expect(await screen.findByText(/^试算完成/)).toHaveTextContent(
    "试算完成，可定款。结果在下方，尚未保存。",
  );
  const result = within(
    screen.getByRole("region", { name: "试算结果（未保存）" }),
  );
  expect(result.getByText("可定款")).toBeVisible();
  const figure = (label: string) =>
    result.getByText(label, { selector: "dt" }).parentElement!;
  expect(figure("总件数")).toHaveTextContent("540 件");
  expect(figure("批次")).toHaveTextContent("2 批");
  expect(figure("资金占用最高点")).toHaveTextContent("13,140.50 CNY");
  expect(figure("资金占用最高点")).toHaveTextContent("2027-01-28");
  expect(figure("资金占用最高点")).toHaveTextContent("上限 50,000.00 CNY");
  expect(figure("单件完整成本")).toHaveTextContent("6.4321 USD");
  expect(figure("单件完整成本")).toHaveTextContent("在库仓储费 0.12 USD");

  const table = within(result.getByRole("table", { name: "分批发货计划" }));
  const order = table.getByRole("row", { name: /采购下单/ });
  expect(order).toHaveTextContent("2026-12-31");
  expect(order).toHaveTextContent("540 件");
  expect(order).toHaveTextContent("定金 1,944.00 CNY");
  const first = table.getByRole("row", { name: /第 1 批/ });
  expect(first).toHaveTextContent("备齐即发");
  expect(first).toHaveTextContent("示例货代|空派|美西");
  expect(first).toHaveTextContent("6 箱 · 计费 72 kg");
  const second = table.getByRole("row", { name: /第 2 批/ });
  // 按体积计费的渠道是立方米，不能写成公斤。
  expect(second).toHaveTextContent("12 箱 · 计费 0.346 m³");
  for (const text of [
    "2027-01-28",
    "示例货代|海运快船|美西",
    "360 件",
    "12 箱",
    "2027-03-01",
    "7,560.00 CNY",
  ])
    expect(second).toHaveTextContent(text);
  // 平台给的原因里已经写了批次，不再重复。
  expect(result.getByText(/按起运量收费/)).toHaveTextContent(/^第 1 批计费量/);
});

it("blocks sizing when the peak exceeds the limit, says why and offers the affordable size", async () => {
  const user = await openPlan({
    preview_ops_first_batch: [overLimit(), firstBatch()],
  });
  await user.click(button("试算"));
  expect(await screen.findByText("不可定款")).toBeVisible();
  expect(screen.getByText(/超过上限 50,000 元/)).toHaveTextContent(
    "超出 11,230 元",
  );
  expect(screen.getByText("减少首批件数")).toBeVisible();
  // 超上限的方案只是各拆法里相对最好的，不能标成推荐。
  expect(screen.getByText("相对最优")).toBeVisible();
  expect(screen.queryByText("推荐")).toBeNull();
  await user.click(button("填入 1,410 件"));
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("1410");
  expect(screen.getByRole("status")).toHaveTextContent("已填入 1,410 件");
  // 只填入件数，由人再点一次试算。
  expect(calls("preview_ops_first_batch")).toHaveLength(1);
  expect(button("试算")).toHaveFocus();
  expect(screen.getByText(/表单已改动/)).toBeVisible();
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(calls("preview_ops_first_batch")[1]).toEqual({
      candidateId: "c1",
      options: { ...defaults, orderUnits: 1410 },
    }),
  );
  expect(await screen.findByText("可定款")).toBeVisible();
  expect(screen.queryByText(/表单已改动/)).toBeNull();
});

it("does not offer to fill in units while missing data hides the form", async () => {
  await openPlan({
    get_ops_first_batch: [
      detail({
        missing: ["缺少有效的头程报价"],
        latest: overLimit({ calculationId: "calc1" }),
      }),
    ],
  });
  expect(screen.getByText("不可定款")).toBeVisible();
  expect(screen.getByText(/不超上限最多可下/)).toHaveTextContent("1,410 件");
  expect(screen.queryByRole("button", { name: /填入/ })).toBeNull();
});

it("allows sizing when the platform accepts a peak exactly at the limit", async () => {
  const user = await openPlan({
    preview_ops_first_batch: [
      firstBatch({ plan: plan({ peak: cny("50000"), issues: [] }) }),
    ],
  });
  await user.click(button("试算"));
  expect(await screen.findByText("可定款")).toBeVisible();
  expect(screen.queryByText("不可定款")).toBeNull();
  expect(screen.queryByText(/超过上限/)).toBeNull();
  expect(screen.getByText("没有需要留意的提醒。")).toBeVisible();
});

it("draws the capital curve with its limit and lists the same figures in a table", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.click(button("试算"));
  const chart = await screen.findByRole("img", { name: /资金占用曲线/ });
  expect(chart).toHaveAccessibleName(
    /最高 13,140\.50 CNY（2027-01-28），上限 50,000\.00 CNY/,
  );
  expect(chart.querySelector("svg path")).not.toBeNull();
  await user.click(screen.getByText("查看每日资金进出"));
  const table = within(screen.getByRole("table", { name: "每日资金进出" }));
  expect(table.getAllByRole("row")).toHaveLength(6);
  const day = table.getByRole("row", { name: /2027-01-28/ });
  expect(day).toHaveTextContent("第 2 批头程");
  expect(day).toHaveTextContent("-6,300.50");
  expect(day).toHaveTextContent("-360.00");
  expect(day).toHaveTextContent("13,140.50");
  const last = table.getByRole("row", { name: /2027-04-03/ });
  expect(last).toHaveTextContent("+14,200.00");
  expect(last).toHaveTextContent("-3,159.75");
});

it("compares each split with shipping everything at once", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.click(button("试算"));
  const table = within(await screen.findByRole("table", { name: "方案对比" }));
  // 推荐方案和一次全部发出在备选里重复出现时只列一行。
  expect(table.getAllByRole("row")).toHaveLength(4);
  expect(table.getByRole("row", { name: /推荐/ })).toHaveTextContent(
    "分 2 批（30% / 70%）",
  );
  expect(
    table.getByRole("row", { name: /分 3 批（20% \/ 30% \/ 50%）/ }),
  ).toHaveTextContent("6.90 USD");
  const all = table.getByRole("row", { name: /一次全部发出/ });
  expect(all).toHaveTextContent("0.35 USD");
  expect(all).toHaveTextContent("15,200.00 CNY");
  expect(all).toHaveTextContent("正常 0 天");
  expect(all).toHaveTextContent("540 件 · 示例货代|海运慢船|美西");
  expect(all).toHaveTextContent("对比");
  expect(screen.getByText(/没有有效报价/)).toBeVisible();
});

it("counts reminders by kind, the way the platform ranks the plans", async () => {
  const result = firstBatch();
  const low = (batch: number) => ({
    code: "cover_low",
    blocking: false,
    batch,
    message: `第 ${batch} 批上架当天按乐观销量只够卖 17 天，低于 28 天，容易断货`,
  });
  result.plan.issues = [
    low(1),
    low(2),
    {
      code: "cover_high",
      blocking: false,
      batch: 2,
      message: "第 2 批上架当天按保守销量够卖 77 天，高于 60 天，容易压货",
    },
  ];
  const user = await openPlan({ preview_ops_first_batch: [result] });
  await user.click(button("试算"));
  const table = within(await screen.findByRole("table", { name: "方案对比" }));
  const chosen = table.getByRole("row", { name: /推荐/ });
  expect(chosen).toHaveTextContent("2 种提醒");
  expect(chosen).not.toHaveTextContent("项提醒");
  expect(
    screen.getByText(/依次比较阻止项个数、提醒种类数和单件完整成本/),
  ).toBeVisible();
});

it("keeps input after a failed save, saves once and records who saved it", async () => {
  const user = await openPlan({
    save_ops_first_batch: [
      fail("报价已过期，请先更新报价。", "rate_unavailable"),
      saved(),
    ],
  });
  await user.type(screen.getByLabelText("下单件数（件）"), "540");
  await user.click(button("保存方案"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "保存失败：报价已过期，请先更新报价。输入已保留。",
  );
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("540");
  await user.click(button("保存方案"));
  expect(
    await screen.findByRole("heading", { name: "已保存的方案" }),
  ).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText(/本机保存/)).toBeVisible();
  expect(calls("save_ops_first_batch")).toHaveLength(2);
});

it("ignores repeated clicks while a save is running", async () => {
  const pending = deferred<FirstBatch>();
  const user = await openPlan({ save_ops_first_batch: [pending.promise] });
  await user.click(button("保存方案"));
  const busy = button("正在保存…");
  expect(busy).toHaveFocus();
  expect(busy).toHaveAttribute("aria-disabled", "true");
  await user.click(busy);
  await user.click(button("试算"));
  expect(calls("save_ops_first_batch")).toHaveLength(1);
  expect(calls("preview_ops_first_batch")).toHaveLength(0);
  await act(async () => pending.resolve(saved()));
  expect(await screen.findByText(/方案已保存/)).toBeVisible();
});

it("does not save again when only the list refresh fails after saving", async () => {
  const user = await openPlan({
    list_ops_first_batches: [
      list(),
      fail("本机运营库暂时无法读取。"),
      list([entry({ latest: summary })]),
    ],
    save_ops_first_batch: [saved()],
  });
  await user.click(button("保存方案"));
  await screen.findByText(/方案已保存/);
  await user.click(button("返回列表"));
  expect(await screen.findByRole("alert")).toHaveTextContent("刷新失败");
  await user.click(button("刷新"));
  expect(await screen.findByText(/540 件 · 2 批/)).toBeVisible();
  expect(calls("save_ops_first_batch")).toHaveLength(1);
});

it("asks before leaving with unsaved input and can discard or save it", async () => {
  const leave = vi.fn();
  const user = await openPlan({ save_ops_first_batch: [saved()] }, leave);
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await user.click(button("返回列表"));
  expect(screen.getByRole("dialog", { name: "有未保存的内容" })).toBeVisible();
  await user.click(button("继续编辑"));
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("600");
  await user.click(button("去其他页面"));
  await user.click(button("保存后离开"));
  await waitFor(() => expect(leave).toHaveBeenCalledTimes(1));
  expect(calls("save_ops_first_batch")).toEqual([
    { candidateId: "c1", options: { ...defaults, orderUnits: 600 } },
  ]);
  // 保存后同一份输入不再算未保存。
  await user.click(button("去其他页面"));
  expect(leave).toHaveBeenCalledTimes(2);
  await user.type(screen.getByLabelText("生产天数（天）"), "9");
  await user.click(button("返回列表"));
  await user.click(button("放弃并离开"));
  expect(await screen.findByRole("table")).toBeVisible();
  expect(calls("save_ops_first_batch")).toHaveLength(1);
});

it("stays on the page when saving before leaving is rejected", async () => {
  const leave = vi.fn();
  const user = await openPlan(
    { save_ops_first_batch: [fail("报价已过期，请先更新报价。")] },
    leave,
  );
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await user.click(button("去其他页面"));
  await user.click(button("保存后离开"));
  expect(await screen.findByRole("alert")).toHaveTextContent("保存失败");
  expect(leave).not.toHaveBeenCalled();
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("600");
});

it("does not call a stale saved plan ready and explains what changed", async () => {
  await openPlan({
    get_ops_first_batch: [
      detail({
        entry: entry({ latest: { ...summary, stale: true } }),
        latest: saved({
          stale: true,
          staleReason: "采购价证据已更新。",
        }),
      }),
    ],
  });
  expect(screen.getByRole("heading", { name: "已保存的方案" })).toBeVisible();
  expect(screen.getByText("已过期，需要重新测算")).toBeVisible();
  expect(screen.getByText(/采购价证据已更新/)).toBeVisible();
  expect(screen.queryByText("可定款")).toBeNull();
});

it("warns that a reopened plan does not bring its manual values back into the form", async () => {
  const user = await openPlan({
    get_ops_first_batch: [detail({ latest: saved({ stale: true }) })],
    save_ops_first_batch: [saved({ inputs: [] })],
  });
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("");
  const warning = screen.getByText(/上次保存时人工填写了/);
  expect(warning).toHaveTextContent("下单件数 540 件");
  // 只提示人工填写的项，证据和参数会按最新值重新取。
  expect(warning).not.toHaveTextContent("生产天数");
  await user.type(screen.getByLabelText("下单件数（件）"), "5");
  expect(screen.queryByText(/上次保存时人工填写了/)).toBeNull();
  await user.clear(screen.getByLabelText("下单件数（件）"));
  expect(screen.getByText(/上次保存时人工填写了/)).toBeVisible();
  // 确实改用默认值保存后，提示不再适用。
  await user.click(button("保存方案"));
  expect(await screen.findByText(/方案已保存/)).toBeVisible();
  expect(screen.queryByText(/上次保存时人工填写了/)).toBeNull();
});

it("opens inputs with their evidence and parameter versions on demand", async () => {
  const user = await openPlan({
    get_ops_first_batch: [detail({ latest: saved() })],
    get_ops_evidence: [
      fail("读取证据失败。"),
      {
        id: "e1",
        source: "sellersprite",
        tool: "asin_detail",
        fetchedAt: "2026-12-30T08:00:00.000Z",
        device: "测试电脑",
        requestedBy: "agent:codex",
        quotaUsed: 1,
      },
    ],
  });
  expect(calls("get_ops_evidence")).toHaveLength(0);
  const toggle = button(/输入与来源/);
  expect(toggle).toHaveAttribute("aria-expanded", "false");
  await user.click(toggle);
  // 同一份证据提供多个数值时只取一次出处。
  await waitFor(() =>
    expect(calls("get_ops_evidence")).toEqual([{ evidenceId: "e1" }]),
  );
  const sources = within(screen.getByRole("group", { name: "输入数据" }));
  expect(sources.getByText(/单件重量/)).toHaveTextContent("420 g");
  expect(sources.getByText(/下单件数/)).toHaveTextContent("人工填写");
  expect(sources.getByText(/生产天数/)).toHaveTextContent(
    "replenish_rule/production_days 第 2 版",
  );
  await user.click(await screen.findByRole("button", { name: "重试" }));
  expect(await screen.findByText(/sellersprite · asin_detail/)).toBeVisible();
  expect(screen.getByText(/平台计算明细（1 项）/)).toBeVisible();
});

it("keeps the form and saved plan when a detail refresh fails", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({ latest: saved() }),
      fail("本机运营库暂时无法读取。"),
      detail({ latest: saved({ stale: true, staleReason: "费率已更新。" }) }),
    ],
  });
  await user.click(button("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：本机运营库暂时无法读取。下面是上次读取的内容。",
  );
  expect(screen.getByText("可定款")).toBeVisible();
  await user.click(button("刷新"));
  expect(await screen.findByText(/费率已更新/)).toBeVisible();
});

it("retries a candidate that could not be opened and can go back", async () => {
  serve({
    list_ops_first_batches: [list()],
    get_ops_first_batch: [
      fail("没有找到这个候选。", "candidate_missing"),
      detail(),
    ],
  });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: /^测算/ }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "没有找到这个候选",
  );
  expect(button("返回列表")).toBeVisible();
  await user.click(button("重试"));
  expect(await screen.findByLabelText("下单件数（件）")).toBeVisible();
});

it("keeps the last trial when the next one fails and ignores answers after leaving", async () => {
  const late = deferred<FirstBatch>();
  const user = await openPlan({
    preview_ops_first_batch: [
      firstBatch(),
      fail("按当前销量无法在两年内卖完。", "plan_unavailable"),
      late.promise,
    ],
  });
  await user.click(button("试算"));
  await screen.findByText("可定款");
  await user.click(button("试算"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "试算失败：按当前销量无法在两年内卖完。",
  );
  expect(screen.getByText("可定款")).toBeVisible();
  await user.click(button("试算"));
  await user.click(button("返回列表"));
  await screen.findByRole("table");
  await act(async () => late.resolve(overLimit()));
  expect(screen.queryByText("不可定款")).toBeNull();
});
