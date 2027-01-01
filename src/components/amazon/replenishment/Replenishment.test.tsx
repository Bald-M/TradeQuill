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
  FirstBatchTarget,
  PlanBatch,
  PlanInput,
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
      manual("下单件数", "540", "件"),
    ],
    lines: [
      { item: "单件完整成本", value: "6.4321", unit: "USD", params: [param] },
    ],
    ...overrides,
  };
}

const manual = (label: string, value: string, unit: string): PlanInput => ({
  label,
  value,
  unit,
  origin: "manual",
  reference: null,
  evidenceId: null,
});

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
    closedReason: null,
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

function mount(onLeave = () => {}, target?: FirstBatchTarget) {
  render(
    <UnsavedChangesProvider>
      <Leave onLeave={onLeave} />
      <Replenishment initialTarget={target} />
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

it("keeps focus in the view when retry disappears, whether or not it works", async () => {
  const failed = fail("本机运营库暂时无法读取。");
  serve({
    list_ops_first_batches: [failed, failed, list()],
    get_ops_first_batch: [failed, failed, detail()],
  });
  const user = mount();
  const view = screen.getByRole("region", { name: "首批备货方案" });
  const retry = async () => {
    await user.click(await screen.findByRole("button", { name: "重试" }));
  };
  await retry();
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(view).toHaveFocus();
  await retry();
  const open = await screen.findByRole("button", { name: /^测算/ });
  expect(view).toHaveFocus();

  await user.click(open);
  await retry();
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(view).toHaveFocus();
  await retry();
  expect(await screen.findByLabelText("下单件数（件）")).toBeVisible();
  expect(view).toHaveFocus();
});

it("leaves focus alone when the user moves on during a retry", async () => {
  const slow = deferred<FirstBatchDetail>();
  serve({
    list_ops_first_batches: [list()],
    get_ops_first_batch: [fail("本机运营库暂时无法读取。"), slow.promise],
  });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: /^测算/ }));
  await user.click(await screen.findByRole("button", { name: "重试" }));
  act(() => button("返回列表").focus());
  await act(async () => slow.resolve(detail()));
  expect(await screen.findByLabelText("下单件数（件）")).toBeVisible();
  expect(button("返回列表")).toHaveFocus();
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
  // Windows 的滚动条按 color-scheme 取色，深色主题下不能是白底。
  expect(
    await screen.findByRole("region", { name: "候选产品，可左右滚动" }),
  ).toHaveClass("dark:scheme-dark");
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
  // 按钮已经移除，提示和焦点还在。
  expect(screen.getByRole("status")).toHaveTextContent(
    "已载入 18 条默认规则。",
  );
  expect(screen.getByRole("status")).toHaveFocus();
});

it("keeps the loaded message once nothing is missing, until the next action", async () => {
  const loadDefaults = async (next: "刷新" | "试算") => {
    const user = await openPlan({
      get_ops_first_batch: [
        detail({ canLoadRules: true, missing: ["缺少首批补货参数"] }),
        detail(),
      ],
      load_ops_default_rules: [18],
      preview_ops_first_batch: [firstBatch()],
    });
    await user.click(button("载入默认参数"));
    await user.click(button("确认载入"));
    expect(await screen.findByLabelText("下单件数（件）")).toBeVisible();
    expect(screen.getByText("已载入 18 条默认规则。")).toHaveFocus();
    await user.click(button(next));
    await waitFor(() => expect(screen.queryByText(/^已载入/)).toBeNull());
    cleanup();
  };
  await loadDefaults("刷新");
  await loadDefaults("试算");
});

it("says the defaults were loaded even when the refresh after it fails", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({ canLoadRules: true, missing: ["缺少首批补货参数"] }),
      fail("本机运营库暂时无法读取。"),
    ],
    load_ops_default_rules: [18],
  });
  await user.click(button("载入默认参数"));
  await user.click(button("确认载入"));
  expect(await screen.findByRole("alert")).toHaveTextContent(/^刷新失败：/);
  expect(screen.getByRole("status")).toHaveTextContent(
    "已载入 18 条默认规则。",
  );
  expect(screen.getByRole("status")).toHaveFocus();
  expect(screen.queryByRole("button", { name: "载入默认参数" })).toBeNull();
});

it("does not pull focus back when the user moves on while defaults load", async () => {
  const slow = deferred<number>();
  const user = await openPlan({
    get_ops_first_batch: [
      detail({ canLoadRules: true, missing: ["缺少首批补货参数"] }),
      detail({ missing: ["缺少采购价证据"] }),
    ],
    load_ops_default_rules: [slow.promise],
  });
  await user.click(button("载入默认参数"));
  await user.click(button("确认载入"));
  act(() => button("返回列表").focus());
  await act(async () => slow.resolve(18));
  expect(await screen.findByText("缺少采购价证据")).toBeVisible();
  expect(screen.getByRole("status")).toHaveTextContent(
    "已载入 18 条默认规则。",
  );
  expect(button("返回列表")).toHaveFocus();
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

it("stops quoting the default units once the sales or the minimum order differ", async () => {
  const user = await openPlan();
  const units = screen.getByLabelText("下单件数（件）");
  expect(units).toHaveAccessibleDescription("留空用默认值 540 件");
  await user.type(screen.getByLabelText("起订量（件）"), "1000");
  expect(units).toHaveAccessibleDescription("留空由平台按预测销量计算");
  await user.clear(screen.getByLabelText("起订量（件）"));
  expect(units).toHaveAccessibleDescription("留空用默认值 540 件");
  await user.click(button("自定义日销"));
  expect(units).toHaveAccessibleDescription("留空由平台按预测销量计算");
  await user.click(button("恢复默认日销"));
  expect(units).toHaveAccessibleDescription("留空用默认值 540 件");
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
  const conclusion = within(
    (await screen.findByText("不可定款")).parentElement!,
  );
  expect(conclusion.getByText(/超过上限 50,000 元/)).toHaveTextContent(
    "超出 11,230 元",
  );
  expect(conclusion.getByText("减少首批件数")).toBeVisible();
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

it("does not offer to fill in the units the plan already has", async () => {
  // 件数已经是最大的，换别的拆法才不超上限，填入同样的件数没有用。
  const user = await openPlan({
    preview_ops_first_batch: [
      overLimit({
        affordableUnits: 1800,
        suggestions: [
          "增加批次：1,800 件分 3 批，资金占用最高 49,800 元，但仍不能定款：第 2 批超期",
        ],
      }),
    ],
  });
  await user.click(button("试算"));
  expect(await screen.findByText(/不超上限最多可下/)).toHaveTextContent(
    "1,800 件，需调整拆法或渠道",
  );
  expect(screen.getByText(/仍不能定款/)).toHaveTextContent("第 2 批超期");
  expect(screen.queryByRole("button", { name: /填入/ })).toBeNull();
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

it("plots each day's amount, the limit and the peak at their true position", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.click(button("试算"));
  const chart = await screen.findByRole("img", { name: /资金占用曲线/ });
  // 由纵轴刻度反推每个高度代表的金额。
  const top = (text: string) =>
    parseFloat(within(chart).getByText(text).style.top);
  const perUnit = (top("0") - top("20,000")) / 20_000;
  expect(perUnit).toBeGreaterThan(0);
  const amount = (y: string) => (top("0") - Number(y)) / perUnit;
  const path = (selector: string) =>
    chart.querySelector(selector)?.getAttribute("d") ?? "";

  const steps = [
    ...path('path[stroke-width="2"]').matchAll(/H([\d.]+)V([\d.]+)/g),
  ];
  const expected = [
    [0, 1944],
    [7, 6480],
    [28, 13140.5],
    [51, 11040.25],
    [93, -3159.75],
  ];
  expect(steps).toHaveLength(expected.length);
  steps.forEach(([, x, y], index) => {
    expect((Number(x) / 100) * 93).toBeCloseTo(expected[index][0]);
    expect(amount(y)).toBeCloseTo(expected[index][1]);
  });

  const [, limit] = /^M0 ([\d.]+)H100$/.exec(path("path[stroke-dasharray]"))!;
  expect(amount(limit)).toBeCloseTo(50_000);
  const peak = within(chart).getByText(/^最高 13,140\.50 CNY/);
  expect(peak).toHaveTextContent("2027-01-28");
  expect(peak).not.toHaveTextContent("超过上限");
  expect((parseFloat(peak.style.left) / 100) * 93).toBeCloseTo(28);
});

it("writes on the chart that the peak is over the limit", async () => {
  const user = await openPlan({ preview_ops_first_batch: [overLimit()] });
  await user.click(button("试算"));
  const chart = await screen.findByRole("img", { name: /资金占用曲线/ });
  const peak = within(chart).getByText(/^最高 61,230\.00 CNY/);
  expect(peak).toHaveTextContent("2027-01-28，超过上限");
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

it("keeps a priced split when the comparison has no quote", async () => {
  const reason = "一次全部发出无法比较，缺少旺季头程报价";
  const result = firstBatch({
    baseline: null,
    alternatives: [plan()],
    skipped: [reason],
  });
  const user = await openPlan({ preview_ops_first_batch: [result] });
  await user.click(button("试算"));
  const table = within(await screen.findByRole("table", { name: "方案对比" }));
  expect(table.getByRole("row", { name: /推荐/ })).toHaveTextContent("分 2 批");
  expect(table.queryByRole("row", { name: /一次全部发出/ })).toBeNull();
  expect(screen.getByText(reason)).toBeVisible();
});

it("writes every plan's blocking reasons in the comparison", async () => {
  const rounded =
    "第 1 批上架后 91 天才卖完，超过 90 天（首单按 90 天销量 2,611 件向上凑满整箱到 2,620 件，多卖 1 天）";
  const result = overLimit();
  result.alternatives = [];
  result.baseline = {
    ...baseline,
    issues: [
      { code: "sell_out", blocking: true, batch: 1, message: rounded },
      {
        code: "cover_high",
        blocking: false,
        batch: 1,
        message: "第 1 批上架当天按保守销量够卖 120 天，高于 60 天，容易压货",
      },
      {
        code: "funding_cap",
        blocking: true,
        batch: null,
        message: "资金占用最高 52,000 元，超过上限 50,000 元，超出 2,000 元",
      },
    ],
  };
  const user = await openPlan({ preview_ops_first_batch: [result] });
  await user.click(button("试算"));
  const table = within(await screen.findByRole("table", { name: "方案对比" }));
  const all = within(table.getByRole("row", { name: /一次全部发出/ }));
  // 提醒不算阻止项。
  expect(all.getByText("2 项阻止定款")).toBeVisible();
  expect(all.getByText(rounded)).toBeVisible();
  expect(all.getByText(/超出 2,000 元/)).toBeVisible();
  expect(all.getByText("1 种提醒")).toBeVisible();
  expect(all.queryByText(/容易压货/)).toBeNull();
  const best = within(table.getByRole("row", { name: /相对最优/ }));
  expect(best.getByText("1 项阻止定款")).toBeVisible();
  expect(best.getByText(/超出 11,230 元/)).toBeVisible();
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
  expect(chosen).toHaveTextContent("没有阻止项");
  expect(screen.getByText(/^选方案时先比阻止项个数/)).toHaveTextContent(
    "选方案时先比阻止项个数，少的优先。个数相同时，不超资金上限的优先，都超上限时最高占用低的优先。再依次比提醒种类数和单件完整成本，取低的。仍相同时取批次少的。",
  );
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

it.each([
  [
    "succeeds",
    (late: ReturnType<typeof deferred<FirstBatch>>) =>
      late.resolve(overLimit()),
  ],
  [
    "fails",
    (late: ReturnType<typeof deferred<FirstBatch>>) =>
      late.reject({
        code: "plan_unavailable",
        message: "按当前销量无法在两年内卖完。",
      }),
  ],
] as const)(
  "saves and leaves during a trial, and ignores the trial when it %s later",
  async (_, finish) => {
    const late = deferred<FirstBatch>();
    const leave = vi.fn();
    const user = await openPlan(
      {
        preview_ops_first_batch: [late.promise],
        save_ops_first_batch: [saved()],
      },
      leave,
    );
    await user.type(screen.getByLabelText("下单件数（件）"), "600");
    await user.click(button("试算"));
    expect(button("正在试算…")).toHaveAttribute("aria-disabled", "true");
    await user.click(button("去其他页面"));
    await user.click(button("保存后离开"));
    await waitFor(() => expect(leave).toHaveBeenCalledTimes(1));
    expect(calls("save_ops_first_batch")).toEqual([
      { candidateId: "c1", options: { ...defaults, orderUnits: 600 } },
    ]);
    await act(async () => finish(late));
    expect(screen.getByRole("status")).toHaveTextContent("方案已保存，可定款");
    expect(screen.getByRole("heading", { name: "已保存的方案" })).toBeVisible();
    expect(screen.queryByText("不可定款")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(button("试算")).toHaveAttribute("aria-disabled", "false");
  },
);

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

it("leaves what is being typed beside the page alone when saving before leaving is slow", async () => {
  const late = deferred<FirstBatch>();
  render(<input aria-label="旁边的输入框" />);
  const user = await openPlan({ save_ops_first_batch: [late.promise] });
  const beside = screen.getByLabelText("旁边的输入框");
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await user.click(button("返回列表"));
  await user.click(button("保存后离开"));
  await waitFor(() => expect(calls("save_ops_first_batch")).toHaveLength(1));
  await user.type(beside, "甲");
  await act(async () => late.resolve(saved()));
  expect(await screen.findByRole("table")).toBeVisible();
  await user.keyboard("乙");
  expect(beside).toHaveValue("甲乙");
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

/** 提示里还列着的项；整块提示不在时为 `null`。填好的项只隐藏，不算在内。 */
function pending() {
  const box = screen.queryByRole("group", { name: "上次人工填写的值" });
  if (!box) return null;
  return within(box)
    .queryAllByRole("listitem")
    .map((item) => item.textContent);
}

it("lists the manual values of a reopened plan until each one is filled in again", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: saved({
          inputs: [
            ...firstBatch().inputs,
            manual("定金比例", "50", "%"),
            manual("上架后第 0 天起日销", "5", "件/天"),
            manual("上架后第 14 天起日销", "9.5", "件/天"),
          ],
        }),
      }),
    ],
  });
  const units = screen.getByLabelText("下单件数（件）");
  const status = screen.getByRole("status");
  expect(units).toHaveValue("");
  // 只提醒人工填写的项，证据和参数会按最新值重新取。
  expect(pending()).toEqual([
    "下单件数 540 件",
    "定金比例 50 %",
    "上架后第 0 天起日销 5 件/天",
    "上架后第 14 天起日销 9.5 件/天",
  ]);
  expect(screen.getByText(/要沿用请重新填写/)).toBeVisible();
  expect(status).toHaveTextContent("还有 4 项没有填回");
  expect(screen.queryByText(/表单已改动/)).toBeNull();

  // 边看边填，填完一项才少一项。
  await user.type(units, "5");
  expect(pending()).toContain("下单件数 540 件");
  expect(screen.getByText(/表单已改动/)).toBeVisible();
  await user.type(units, "40");
  expect(pending()).toHaveLength(3);
  expect(pending()).not.toContain("下单件数 540 件");
  // 填好的项只隐藏，仍占位置，正在填的输入框不会跳。
  expect(
    within(
      screen.getByRole("group", { name: "上次人工填写的值" }),
    ).getAllByRole("listitem", { hidden: true }),
  ).toHaveLength(4);
  // 换成别的数就是不沿用，不再提醒。
  await user.type(screen.getByLabelText("定金比例（%）"), "3");
  expect(pending()).not.toContain("定金比例 50 %");
  // 打开日销时填的是默认值，要逐段改回来。
  await user.click(button("自定义日销"));
  expect(pending()).toHaveLength(2);
  const fill = async (label: string, value: string) => {
    await user.clear(screen.getByLabelText(label));
    await user.type(screen.getByLabelText(label), value);
  };
  await fill("第 1 段日销（件/天）", "5");
  expect(pending()).toEqual(["上架后第 14 天起日销 9.5 件/天"]);
  expect(status).toHaveTextContent("还有 1 项没有填回");
  await fill("第 2 段日销（件/天）", "9.5");
  expect(pending()).toEqual([]);
  expect(screen.getByText(/都已重新填写/)).toBeVisible();
  expect(status).toHaveTextContent(/^试算不写入记录/);
  // 又清空了，还是要提醒。
  await user.clear(units);
  expect(pending()).toEqual(["下单件数 540 件"]);
});

it("drops the reminder once the plan is saved again without the old manual values", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: saved({
          inputs: [
            manual("起订量", "300", "件"),
            manual("生产天数", "20", "天"),
            manual("单件广告费", "1.25", "USD"),
          ],
        }),
      }),
    ],
    save_ops_first_batch: [saved({ inputs: [manual("生产天数", "20", "天")] })],
    preview_ops_first_batch: [firstBatch()],
  });
  const days = screen.getByLabelText("生产天数（天）");
  await user.type(days, "20");
  await user.click(button("试算"));
  await screen.findByText(/^试算完成/);
  // 试算没有写入记录，还没填回的值继续提醒。
  expect(pending()).toEqual(["起订量 300 件", "单件广告费 1.25 USD"]);
  await user.click(button("保存方案"));
  await screen.findByText(/^方案已保存/);
  expect(pending()).toBeNull();
  // 保存之后自己清空的，不是忘了填。
  await user.clear(days);
  expect(pending()).toBeNull();
});

it("says which manual values the affordable units still depend on", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: overLimit({
          calculationId: "calc1",
          calculatedAt: "2026-12-31T08:00:00.000Z",
          calculatedBy: "human:local",
          inputs: [
            manual("下单件数", "1800", "件"),
            manual("定金比例", "50", "%"),
            manual("上架后第 0 天起日销", "50", "件/天"),
          ],
        }),
      }),
    ],
    preview_ops_first_batch: [overLimit({ affordableUnits: 1200 })],
  });
  await user.click(button("填入 1,410 件"));
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("1410");
  expect(screen.getByRole("status")).toHaveTextContent(
    "已填入 1,410 件。这个件数是按上次人工填写的值算出的，请先填回表单上方列出的值，再试算。",
  );
  expect(pending()).toEqual(["定金比例 50 %", "上架后第 0 天起日销 50 件/天"]);
  expect(screen.getByText(/表单已改动/)).toBeVisible();
  // 试算后的件数按当前表单算出，不再依赖上次的人工值。
  await user.click(button("试算"));
  await user.click(
    await screen.findByRole("button", { name: "填入 1,200 件" }),
  );
  expect(screen.getByRole("status")).toHaveTextContent(
    "已填入 1,200 件，请重新试算。",
  );
  expect(pending()).toHaveLength(2);
});

/** 上次保存的方案里，人工填写的只有这些。 */
const savedWith = (...inputs: PlanInput[]) =>
  detail({ latest: saved({ inputs }) });

it("does not ask to undo the affordable units it has just filled in", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: overLimit({
          calculationId: "calc1",
          calculatedAt: "2026-12-31T08:00:00.000Z",
          calculatedBy: "human:local",
          affordableUnits: 120,
          inputs: [manual("下单件数", "1200", "件")],
        }),
      }),
    ],
  });
  // 120 恰好是 1200 的开头几位，不能当成还没填完。
  await user.click(button("填入 120 件"));
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("120");
  expect(pending()).toEqual([]);
  expect(screen.getByRole("status")).toHaveTextContent(
    "已填入 120 件，请重新试算。",
  );
});

it("counts a shorter new value as dealt with once its field is left or tried", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      savedWith(
        manual("起订量", "300", "件"),
        manual("生产天数", "15", "天"),
        manual("定金比例", "50", "%"),
        manual("单件广告费", "1.5", "USD"),
      ),
    ],
    preview_ops_first_batch: [firstBatch()],
  });
  // 还在输入时，可能只是没打完。
  await user.type(screen.getByLabelText("起订量（件）"), "30");
  expect(pending()).toHaveLength(4);
  await user.tab();
  expect(pending()).toEqual([
    "生产天数 15 天",
    "定金比例 50 %",
    "单件广告费 1.5 USD",
  ]);
  await user.type(screen.getByLabelText("生产天数（天）"), "1");
  await user.type(screen.getByLabelText("定金比例（%）"), "5");
  await user.type(screen.getByLabelText("单件广告费（USD）"), "1");
  expect(pending()).toEqual(["单件广告费 1.5 USD"]);
  // 按回车试算时焦点没有离开。
  await user.keyboard("{Enter}");
  await screen.findByText(/^试算完成/);
  expect(pending()).toEqual([]);
  expect(calls("preview_ops_first_batch")).toEqual([
    {
      candidateId: "c1",
      options: {
        ...defaults,
        minimumOrder: 30,
        productionDays: 1,
        depositShare: "0.05",
        adCostUsd: "1",
      },
    },
  ]);
});

it("counts sales phases changed on purpose, and dropped ones once the form is tried", async () => {
  const phases = [
    ["0", "5"],
    ["14", "9.5"],
    ["40", "12"],
  ].map(([day, units]) => manual(`上架后第 ${day} 天起日销`, units, "件/天"));
  const user = await openPlan({
    get_ops_first_batch: [savedWith(...phases)],
    preview_ops_first_batch: [firstBatch()],
  });
  // 先填好的默认值不是人改的。
  await user.click(button("自定义日销"));
  expect(pending()).toHaveLength(3);
  for (const number of [1, 2, 3]) {
    const field = screen.getByLabelText(`第 ${number} 段日销（件/天）`);
    await user.clear(field);
    await user.type(field, "77");
  }
  // 表单里没有从第 40 天起的一段，试算之前还不知道是不是有意去掉。
  expect(pending()).toEqual(["上架后第 40 天起日销 12 件/天"]);
  await user.click(button("试算"));
  await screen.findByText(/^试算完成/);
  expect(pending()).toEqual([]);
  // 恢复默认就是又没有填。
  await user.click(button("恢复默认日销"));
  expect(pending()).toHaveLength(3);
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

it("shortens repeating daily sales and multiples in the inputs and the breakdown", async () => {
  const value = "1.2380952380952380952380952381";
  const daily = "36.666666666666666666666666667";
  const label = "乐观销量倍数";
  const formula = `${label} = 乐观情景系数 ÷ 目标系数`;
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: saved({
          inputs: [
            { ...manual(label, value, "倍"), origin: "rule" },
            { ...manual("日销", daily, "件/天"), origin: "rule" },
          ],
          lines: [
            { item: "目标日销", value: daily, unit: "件", params: [] },
            { item: formula, value, unit: "倍", params: [param] },
            { item: label, value, unit: "倍", params: [] },
            { item: "保守销量倍数", value: "0.5", unit: "倍", params: [] },
          ],
        }),
      }),
    ],
  });
  await user.click(button(/输入与来源/));
  for (const text of [
    `${label}：≈1.2381 倍 · 按规则推算`,
    `${formula}：≈1.2381 倍`,
    `${label}：≈1.2381 倍`,
    "保守销量倍数：0.5 倍",
    "日销：≈36.6667 件/天 · 按规则推算",
    "目标日销：≈36.6667 件",
  ])
    expect(screen.getByText(text)).toBeVisible();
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

it("says the unsaved trial is what remains when the refresh after it fails", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({ latest: saved({ inputs: [] }) }),
      fail("运营数据暂不可用，请稍后重试。"),
    ],
    preview_ops_first_batch: [firstBatch()],
  });
  const failed =
    "刷新失败：运营数据暂不可用，请稍后重试。下面仍是刷新前的试算结果，尚未保存。";
  await user.click(button("试算"));
  await screen.findByText(/^试算完成/);
  await user.click(button("刷新"));
  expect((await screen.findByRole("alert")).textContent).toBe(failed);
  expect(
    screen.getByRole("heading", { name: "试算结果（未保存）" }),
  ).toBeVisible();
  // 最后一次操作是刷新，状态行不再说试算完成。
  expect(screen.getByRole("status")).toHaveTextContent(/^试算不写入记录/);

  // 刷新前放弃了输入，下面留着的仍是那次试算。
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await user.click(button("试算"));
  await screen.findByText(/^试算完成/);
  await user.click(button("刷新"));
  await user.click(button("放弃并离开"));
  expect((await screen.findByRole("alert")).textContent).toBe(failed);
  expect(screen.getByText(/表单已改动/)).toBeVisible();
});

it("drops a trial's verdict when a refresh brings back the blocked saved plan", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail({
        latest: overLimit({
          calculationId: "calc1",
          calculatedAt: "2026-12-31T08:00:00.000Z",
          calculatedBy: "human:local",
          inputs: [],
        }),
      }),
    ],
    preview_ops_first_batch: [firstBatch()],
  });
  await user.click(button("填入 1,410 件"));
  await user.click(button("试算"));
  await screen.findByText(/^试算完成，可定款/);
  await user.click(button("刷新"));
  await user.click(button("放弃并离开"));
  expect(await screen.findByText("不可定款")).toBeVisible();
  expect(screen.getByRole("heading", { name: "已保存的方案" })).toBeVisible();
  expect(screen.getByLabelText("下单件数（件）")).toHaveValue("");
  expect(screen.getByRole("status")).toHaveTextContent(/^试算不写入记录/);
  expect(screen.queryByText(/表单已改动/)).toBeNull();
});

it("says nothing about a trial that a refresh has cleared", async () => {
  const user = await openPlan({ preview_ops_first_batch: [firstBatch()] });
  await user.click(button("试算"));
  await screen.findByText(/^试算完成/);
  await user.click(button("刷新"));
  expect(await screen.findByText(/^还没有保存过方案/)).toBeVisible();
  expect(screen.queryByText("可定款")).toBeNull();
  expect(screen.getByRole("status")).toHaveTextContent(/^试算不写入记录/);
});

it.each([
  ["succeeds", detail(), []],
  [
    "fails",
    fail("本机运营库暂时无法读取。"),
    ["刷新失败：本机运营库暂时无法读取。下面是上次读取的内容。"],
  ],
] as const)(
  "clears a failed save's message once a refresh %s",
  async (_, reply, alerts) => {
    const user = await openPlan({
      get_ops_first_batch: [detail(), reply],
      save_ops_first_batch: [
        fail("测算期间证据或参数有更新，这次没有保存，请再试一次。"),
      ],
    });
    await user.click(button("保存方案"));
    expect(await screen.findByRole("alert")).toHaveTextContent("保存失败");
    await user.click(button("刷新"));
    await waitFor(() =>
      expect(screen.queryAllByRole("alert").map((x) => x.textContent)).toEqual(
        alerts,
      ),
    );
  },
);

it("does not keep calling a plan ready after a refresh finds it stale", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail(),
      detail({
        latest: saved({ stale: true, staleReason: "费率已更新。", inputs: [] }),
      }),
    ],
    save_ops_first_batch: [saved({ inputs: [] })],
  });
  await user.click(button("保存方案"));
  await screen.findByText(/^方案已保存，可定款/);
  await user.click(button("刷新"));
  expect(await screen.findByText("已过期，需要重新测算")).toBeVisible();
  expect(screen.getByRole("status")).toHaveTextContent(/^试算不写入记录/);
});

it.each([
  ["succeeds", detail(), []],
  [
    "fails",
    fail("本机运营库暂时无法读取。"),
    ["刷新失败：本机运营库暂时无法读取。下面是上次读取的内容。"],
  ],
] as const)(
  "does not claim the input was kept after discarding it for a refresh that %s",
  async (_, reply, alerts) => {
    const user = await openPlan({
      get_ops_first_batch: [detail(), reply],
      save_ops_first_batch: [fail("报价已过期，请先更新报价。")],
    });
    await user.type(screen.getByLabelText("下单件数（件）"), "600");
    await user.click(button("保存方案"));
    expect(await screen.findByRole("alert")).toHaveTextContent("输入已保留");
    await user.click(button("刷新"));
    await user.click(button("放弃并离开"));
    await waitFor(() =>
      expect(screen.queryAllByRole("alert").map((x) => x.textContent)).toEqual(
        alerts,
      ),
    );
    expect(screen.getByLabelText("下单件数（件）")).toHaveValue("");
  },
);

it.each(["试算", "保存方案"])(
  "clears an old refresh failure once %s succeeds",
  async (action) => {
    const user = await openPlan({
      get_ops_first_batch: [detail(), fail("本机运营库暂时无法读取。")],
      preview_ops_first_batch: [firstBatch()],
      save_ops_first_batch: [saved()],
    });
    await user.click(button("刷新"));
    expect(await screen.findByRole("alert")).toHaveTextContent("刷新失败");
    await user.click(button(action));
    expect(await screen.findByText("可定款")).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

it("shows the outcome of whichever was asked for last, a refresh or a save", async () => {
  const refresh = deferred<FirstBatchDetail>();
  const trial = deferred<FirstBatch>();
  const user = await openPlan({
    get_ops_first_batch: [detail(), detail(), refresh.promise],
    preview_ops_first_batch: [trial.promise],
    save_ops_first_batch: [saved()],
  });
  await user.click(button("试算"));
  await user.click(button("刷新"));
  await act(async () => trial.resolve(firstBatch()));
  expect(screen.queryByText("可定款")).toBeNull();
  expect(screen.getByText(/^还没有保存过方案/)).toBeVisible();
  // 保存之前发出的读取还不知道新方案，晚到了也不能盖掉它。
  await user.click(button("刷新"));
  await user.click(button("保存方案"));
  await screen.findByText(/^方案已保存/);
  await act(async () => refresh.resolve(detail()));
  expect(screen.getByRole("heading", { name: "已保存的方案" })).toBeVisible();
  expect(screen.getByRole("status")).toHaveTextContent("方案已保存，可定款");
});

it("shows the task and stage returned by the latest read", async () => {
  const user = await openPlan({
    get_ops_first_batch: [
      detail(),
      detail({
        entry: entry({ stage: "kept", taskTitle: "类目节点：Bakeware" }),
      }),
    ],
  });
  expect(
    screen.getByText("B0TEST0001 · 类目节点：Kitchen · 排雷中"),
  ).toBeVisible();
  await user.click(button("刷新"));
  expect(
    await screen.findByText("B0TEST0001 · 类目节点：Bakeware · 已留"),
  ).toBeVisible();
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

/** 选品报告带过来的候选。 */
const target: FirstBatchTarget = {
  candidateId: "c1",
  taskId: "t1",
  asin: "B0TEST0001",
  title: "硅胶烘焙垫",
  taskTitle: "类目节点：Kitchen",
  stage: "vetting",
};

it("opens the candidate that a report asked for, then goes back to the list", async () => {
  const pending = deferred<FirstBatchDetail>();
  serve({
    list_ops_first_batches: [list([entry({ latest: summary })])],
    get_ops_first_batch: [pending.promise],
  });
  const user = mount(undefined, target);
  // 读到方案之前就写明是哪个候选，焦点在这一页的内容上。
  expect(
    screen.getByRole("heading", { level: 2, name: "硅胶烘焙垫" }),
  ).toBeVisible();
  expect(
    screen.getByText("B0TEST0001 · 类目节点：Kitchen · 排雷中"),
  ).toBeVisible();
  expect(screen.getByRole("status")).toHaveTextContent("正在读取首批方案");
  expect(screen.getByRole("region", { name: "首批备货方案" })).toHaveFocus();
  // 方案读到的候选原名可能是英文，报告里展示的是中文名。
  await act(async () =>
    pending.resolve(
      detail({
        entry: entry({ title: "Silicone baking mat" }),
        latest: saved(),
      }),
    ),
  );
  expect(
    screen.getByRole("heading", { level: 2, name: "硅胶烘焙垫" }),
  ).toBeVisible();
  expect(screen.getByRole("heading", { name: "已保存的方案" })).toBeVisible();
  expect(calls("get_ops_first_batch")).toEqual([{ candidateId: "c1" }]);
  // 列表没有显示，不提前读取。
  expect(calls("list_ops_first_batches")).toEqual([]);

  await user.click(button("返回列表"));
  expect(await screen.findByRole("table")).toBeVisible();
  expect(calls("list_ops_first_batches")).toEqual([{ page: 1 }]);
  expect(screen.getByRole("region", { name: "首批备货方案" })).toHaveFocus();
  expect(screen.queryByRole("button", { name: "返回列表" })).toBeNull();
});

it("shows the usual notice when a candidate from a report cannot be read", async () => {
  serve({
    list_ops_first_batches: [list([])],
    get_ops_first_batch: [fail("没有找到这个候选。", "candidate_missing")],
  });
  const user = mount(undefined, target);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取首批方案失败：没有找到这个候选。",
  );
  await user.click(button("返回列表"));
  expect(await screen.findByText(/还没有可以测算的候选产品/)).toBeVisible();
});

const productFinalized = "该产品已定款，不能再保存首批方案。";
const taskEnded = "任务已定款或已淘汰，不能再保存首批方案。";

/** 不能再保存之后，页面上不该还有的说法和操作。 */
function expectReadOnly() {
  expect(
    screen.queryByText(/可定款|由人决定|重新测算|请重新试算|点「试算」/),
  ).toBeNull();
  for (const name of [/试算/, /保存/, /填入/])
    expect(screen.queryByRole("button", { name })).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
}

it.each([
  // 任务还在等另一个产品，阶段仍是排雷中，只能靠这句看出它已定款。
  ["vetting", productFinalized],
  ["dropped", taskEnded],
] as const)(
  "keeps the last plan readable once a product in %s can no longer change it",
  async (stage, closedReason) => {
    serve({
      get_ops_first_batch: [
        detail({ entry: entry({ stage }), closedReason, latest: saved() }),
      ],
    });
    mount(undefined, { ...target, stage });
    expect(
      await screen.findByRole("heading", { name: "已保存的方案" }),
    ).toBeVisible();
    expect(screen.getByText(closedReason)).toBeVisible();
    expect(
      screen.getByText("这是最后保存的方案，保存时没有阻止定款的问题。"),
    ).toBeVisible();
    // 上次人工填写的值不用再填回。
    expect(screen.queryByRole("group", { name: /人工填写/ })).toBeNull();
    expectReadOnly();
  },
);

it("lists what stopped the last plan without suggesting changes after the task ended", async () => {
  const { calculationId, calculatedAt, calculatedBy } = saved();
  const over = overLimit({ calculationId, calculatedAt, calculatedBy });
  serve({
    get_ops_first_batch: [detail({ closedReason: taskEnded, latest: over })],
  });
  mount(undefined, target);
  expect(
    await screen.findByRole("list", {
      name: "这是最后保存的方案，保存时有阻止定款的问题：",
    }),
  ).toHaveTextContent("超出 11,230 元");
  expect(screen.queryByText(/可以这样调整|不超上限最多可下/)).toBeNull();
  expectReadOnly();
});

it("does not ask for data or a trial when an ended task never had a plan", async () => {
  serve({
    get_ops_first_batch: [
      detail({
        closedReason: taskEnded,
        missing: ["缺少单件重量的证据"],
        canLoadRules: true,
      }),
    ],
  });
  mount(undefined, target);
  expect(
    await screen.findByText(`${taskEnded}没有保存过首批方案。`),
  ).toBeVisible();
  expect(screen.queryByText(/资料不全|缺少单件重量/)).toBeNull();
  expect(screen.queryByRole("button", { name: /载入/ })).toBeNull();
  expectReadOnly();
});

it("keeps a refused edit until the user explicitly discards it to see the finalized plan", async () => {
  serve({
    get_ops_first_batch: [
      detail({ latest: saved() }),
      detail({ closedReason: productFinalized, latest: saved() }),
    ],
    save_ops_first_batch: [fail(productFinalized, "task_closed")],
  });
  const user = mount(undefined, target);
  const adCost = await screen.findByLabelText("单件广告费（USD）");
  await user.type(adCost, "1.25");
  await user.click(button("保存方案"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    `保存失败：${productFinalized}输入已保留。`,
  );
  await user.click(button("刷新"));
  expect(button("继续编辑")).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(adCost).toHaveValue("1.25");
  expect(calls("get_ops_first_batch")).toHaveLength(1);
  await user.click(button("刷新"));
  await user.click(button("放弃并离开"));
  expect(await screen.findByText(productFinalized)).toBeVisible();
  expectReadOnly();
  expect(calls("get_ops_first_batch")).toHaveLength(2);
  expect(calls("save_ops_first_batch")).toHaveLength(1);
});

it("says why saving is refused and turns read-only when the product was finalized meanwhile", async () => {
  const refreshed = deferred<FirstBatchDetail>();
  serve({
    list_ops_first_batches: [list()],
    get_ops_first_batch: [detail({ latest: saved() }), refreshed.promise],
    save_ops_first_batch: [fail(productFinalized, "task_closed")],
  });
  const user = mount(undefined, target);
  await user.click(await screen.findByRole("button", { name: "保存方案" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    `保存失败：${productFinalized}输入已保留。`,
  );
  await user.click(button("刷新"));
  // 刷新期间填的内容用不上了，不提示重新试算，离开时也不再问。
  await user.type(screen.getByLabelText("下单件数（件）"), "600");
  await act(async () =>
    refreshed.resolve(
      detail({ closedReason: productFinalized, latest: saved() }),
    ),
  );
  expect(screen.getByText(productFinalized)).toBeVisible();
  expectReadOnly();
  await user.click(button("返回列表"));
  expect(await screen.findByRole("table")).toBeVisible();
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
