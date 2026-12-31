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
import * as api from "@/lib/amazon-ops";
import type {
  BoardCard,
  RuleCell,
  ShortlistRow,
  ShortlistView,
} from "@/lib/amazon-ops";
import {
  UnsavedChangesProvider,
  useGuardedNavigation,
} from "@/components/ui/unsaved-changes";
import { chooseSelectOption } from "@/test/select";
import { Shortlist } from "./Shortlist";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
  getShortlist: vi.fn(),
  loadDefaultRules: vi.fn(),
  overrideRule: vi.fn(),
  revokeOverride: vi.fn(),
  decideP2: vi.fn(),
  getEvidence: vi.fn(),
}));

const task: BoardCard = {
  id: "t1",
  title: "类目节点：Kitchen",
  input: { source: "category", value: "Kitchen" },
  status: "screening",
  hold: null,
  exception: null,
  holdNote: null,
  assignee: null,
  agent: null,
  version: 1,
  updatedBy: "human:local",
  updatedAt: "2026-12-10T08:00:00.000Z",
  candidates: 1,
  p2Pending: 1,
};

function cell<T = never>(overrides: Partial<RuleCell<T>> = {}): RuleCell<T> {
  return {
    status: "pass",
    details: null,
    reasons: [],
    missing: [],
    lines: [],
    inputs: [],
    reviewKey: "reviewed-source",
    override: null,
    ...overrides,
  };
}

const param = {
  id: "p1",
  version: 1,
  table: "screen_rule",
  key: "cpc_price_multiple",
  effectiveFrom: "2026-01-01",
  effectiveTo: null,
};

function row(overrides: Partial<ShortlistRow> = {}): ShortlistRow {
  return {
    id: "c1",
    asin: "B0TEST0001",
    marketplace: "US",
    title: "硅胶烘焙垫",
    product: {
      titleZh: null,
      titleEn: null,
      category: null,
      image: null,
      offerUrl: null,
      notes: null,
    },
    cost: {
      channel: null,
      dailySales: null,
      plannedSeason: null,
      warnings: [],
      offPeak: {
        status: "unavailable",
        message: "缺少方案",
        values: null,
        lines: [],
      },
      peak: {
        status: "unavailable",
        message: "缺少方案",
        values: null,
        lines: [],
      },
    },
    metrics: {
      price: {
        id: "m1",
        name: "price",
        value: "7.99",
        unit: "USD",
        evidenceId: "e1",
        calculationId: null,
        updatedBy: "agent:codex",
        updatedAt: "2026-12-10T08:00:00.000Z",
      },
    },
    checks: [
      {
        id: "k1",
        code: "essential",
        passed: true,
        reason: "厨房刚需",
        updatedBy: "agent:codex",
        updatedAt: "2026-12-10T08:00:00.000Z",
      },
    ],
    risks: [
      {
        id: "r1",
        code: "liquid_paste_powder",
        label: "液体、膏体或粉末",
        level: "P2",
        decision: "undecided",
        status: "pending",
        note: null,
        evidenceId: "e1",
        suggestionId: "s1",
        decidedReason: null,
        version: 1,
        updatedBy: "agent:codex",
        updatedAt: "2026-12-10T08:00:00.000Z",
      },
    ],
    rules: {
      market: cell({
        details: {
          tier: "small",
          top100Units: "61000",
          targetUnits: "4095",
        },
      }),
      concentration: cell({
        details: {
          listing: { ratio: "0.52", band: "review" },
          brand: { ratio: "0.63", band: "exclude" },
          seller: { ratio: "0.45", band: "acceptable" },
        },
        status: "exclude",
        reasons: ["品牌口径超过上限"],
      }),
      cpc: cell({
        inputs: ["price", "core_keyword_cpc"],
        status: "exclude",
        details: {
          price: "7.99",
          cpc: "1.10",
          cpcMultiple: "11",
          multiplier: "10",
          withinPrice: false,
          lowPriceCapApplies: true,
        },
        reasons: ["CPC × 倍数不低于售价"],
        lines: [
          { item: "CPC × 倍数", value: "11", unit: "USD", params: [param] },
        ],
      }),
      amazonRetail: cell({ details: { retailInTop5: "0" } }),
      risk: cell({ status: "pending" }),
      finance: cell({ status: "notApplicable" }),
    },
    conclusion: {
      status: "exclude",
      reasons: ["垄断系数：品牌口径超过上限", "CPC：CPC × 倍数不低于售价"],
    },
    firstBatch: null,
    ...overrides,
  };
}

function view(overrides: Partial<ShortlistView> = {}): ShortlistView {
  return {
    taskId: "t1",
    asOf: "2026-12-14",
    rulesUnavailable: [],
    channels: [],
    canLoadDefaults: false,
    legacyP2: [],
    rows: [row()],
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("starts from the plan of the report it was opened from", async () => {
  vi.mocked(api.listBoard).mockResolvedValue([
    { ...task, id: "t0" },
    { ...task, status: "reviewing" },
  ]);
  vi.mocked(api.getShortlist).mockResolvedValue(view({ asOf: "2026-12-20" }));
  render(
    <Shortlist
      preset={{
        taskId: "t1",
        asOf: "2026-12-20",
        channel: "示例海运",
        dailySales: "20",
      }}
    />,
  );
  expect(await screen.findByText("B0TEST0001")).toBeInTheDocument();
  expect(api.getShortlist).toHaveBeenLastCalledWith("t1", "2026-12-20", {
    channel: "示例海运",
    dailySales: "20",
  });
});

it("explains the empty state when no task has candidates", async () => {
  vi.mocked(api.listBoard).mockResolvedValue([{ ...task, candidates: 0 }]);
  render(<Shortlist />);
  expect(
    await screen.findByText(/还没有带候选产品的选品任务/),
  ).toBeInTheDocument();
  expect(api.getShortlist).not.toHaveBeenCalled();
});

it("retries a failed read and keeps the last table when a refresh fails", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist)
    .mockRejectedValueOnce("运营数据操作失败，请重试。")
    .mockResolvedValueOnce(view())
    .mockRejectedValueOnce("运营数据操作失败，请重试。");
  render(<Shortlist />);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取选品简化表失败：运营数据操作失败",
  );
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText("B0TEST0001")).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：运营数据操作失败，请重试。下面是上次读取的内容。",
  );
  expect(screen.getByText("B0TEST0001")).toBeInTheDocument();
});

it("refreshes the candidate count and available tasks without losing the current trial", async () => {
  const user = userEvent.setup();
  const added = { ...task, id: "t2", title: "新增选品任务" };
  vi.mocked(api.listBoard)
    .mockResolvedValueOnce([task])
    .mockResolvedValueOnce([added, { ...task, candidates: 2 }])
    .mockResolvedValueOnce([added])
    .mockResolvedValue([]);
  vi.mocked(api.getShortlist).mockImplementation(async (taskId) =>
    view({ taskId }),
  );
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  const daily = screen.getByLabelText(/目标日销/);
  await user.type(daily, "3");
  const refresh = screen.getByRole("button", { name: "刷新" });
  await user.click(refresh);
  const tasks = screen.getByRole("combobox", { name: "选品任务" });
  expect(tasks).toHaveTextContent("Kitchen（2 个候选）");
  expect(daily).toHaveValue("3");
  expect(api.getShortlist).toHaveBeenLastCalledWith("t1", expect.any(String), {
    channel: null,
    dailySales: "3",
  });

  await user.click(refresh);
  expect(tasks).toHaveTextContent("新增选品任务");
  expect(daily).toHaveValue("");
  expect(api.getShortlist).toHaveBeenLastCalledWith("t2", expect.any(String), {
    channel: null,
    dailySales: null,
  });
  await user.click(refresh);
  expect(await screen.findByText(/还没有带候选产品的选品任务/)).toBeVisible();
  expect(screen.queryByText("B0TEST0001")).not.toBeInTheDocument();
});

it("reads only the calculation source and parameter versions for a computed metric", async () => {
  const user = userEvent.setup();
  const candidate = row();
  candidate.metrics.price = {
    ...candidate.metrics.price,
    evidenceId: null,
    calculationId: "calc1",
  };
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view({ rows: [candidate] }));
  invoke.mockResolvedValueOnce({
    id: "calc1",
    kind: "selection.screen",
    asOf: "2026-12-14",
    paramRefs: [param],
    calculatedBy: "platform",
    calculatedAt: "2026-12-14T08:00:00.000Z",
  });
  render(<Shortlist />);
  await user.click(
    await screen.findByRole("button", { name: /硅胶烘焙垫 售价 7\.99 USD/ }),
  );
  expect(
    await screen.findByText(/平台计算（selection\.screen/),
  ).toHaveTextContent("screen_rule/cpc_price_multiple 第 1 版");
  expect(invoke).toHaveBeenCalledWith("get_ops_calculation_source", {
    calculationId: "calc1",
  });
});

it("shows cost columns as not calculated and opens the provenance of a number", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.getEvidence).mockResolvedValue({
    id: "e1",
    source: "sellersprite",
    tool: "asin_detail",
    fetchedAt: "2026-12-10T08:00:00.000Z",
    device: "mac",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  expect(screen.getAllByText("未计算").length).toBeGreaterThanOrEqual(10);

  await user.click(
    screen.getByRole("button", { name: /硅胶烘焙垫 售价 7\.99 USD/ }),
  );
  expect(
    await screen.findByText(/sellersprite · asin_detail/),
  ).toBeInTheDocument();
  expect(api.getEvidence).toHaveBeenCalledWith("e1");
  expect(screen.getByRole("dialog")).toHaveTextContent(/出处/);
  await user.keyboard("{Escape}");
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 售价 7.99 USD/ }),
  ).toHaveFocus();
  await user.click(
    screen.getByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  );
  expect(
    screen.getByRole("heading", { name: "出处：硅胶烘焙垫 · CPC" }),
  ).toHaveFocus();
  expect(
    screen.getByText(
      /screen_rule\/cpc_price_multiple 第 1 版（2026-01-01 起）/,
    ),
  ).toBeInTheDocument();
});

it("keeps the displayed Chinese name on the number, gate and manual override", async () => {
  const user = userEvent.setup();
  const candidate = row({ title: "烘焙工具" });
  candidate.product.titleZh = "硅胶烘焙垫";
  vi.mocked(api.getEvidence).mockResolvedValue({
    id: "e1",
    source: "sellersprite",
    tool: "asin_detail",
    fetchedAt: "2026-12-10T08:00:00.000Z",
    device: "mac",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view({ rows: [candidate] }));
  render(<Shortlist />);

  await user.click(
    await screen.findByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent("硅胶烘焙垫 · CPC");
  await user.keyboard("{Escape}");
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 售价 7\.99 USD/ }),
  ).toBeVisible();
  await user.click(screen.getByRole("button", { name: "放行" }));
  expect(
    screen.getByRole("form", { name: /放行「硅胶烘焙垫」/ }),
  ).toBeVisible();
});

it("requires a reason to release a red gate", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.overrideRule).mockResolvedValue({
    id: "o1",
    rule: "concentration",
    reason: "差异化明显",
    released: {},
    stale: false,
    version: 1,
    updatedBy: "human:local",
    updatedAt: "2026-12-14T08:00:00.000Z",
  });
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  await user.click(screen.getByRole("button", { name: "放行" }));
  const form = screen.getByRole("form", { name: /放行「硅胶烘焙垫」/ });
  await user.click(within(form).getByRole("button", { name: "确认放行" }));
  expect(within(form).getByRole("alert")).toHaveTextContent("请填写放行理由");
  expect(api.overrideRule).not.toHaveBeenCalled();
  await user.type(within(form).getByLabelText(/放行理由/), "差异化明显");
  await user.click(within(form).getByRole("button", { name: "确认放行" }));
  expect(api.overrideRule).toHaveBeenCalledWith(
    "c1",
    "concentration",
    "差异化明显",
    "2026-12-14",
    { channel: null, dailySales: null },
    "reviewed-source",
    { ownerConfirmed: false, accessoryConfirmed: false },
  );
  expect(api.getShortlist).toHaveBeenCalledTimes(2);
});

it("judges a P2 risk with a decision and a reason", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.decideP2).mockResolvedValue(undefined);
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  await user.click(screen.getByRole("button", { name: /去判定.*液体/ }));
  const form = screen.getByRole("form", {
    name: /判定「硅胶烘焙垫」的 P2 风险/,
  });
  await user.click(within(form).getByRole("button", { name: "保存判定" }));
  expect(within(form).getByRole("alert")).toHaveTextContent("请选择判定结果");
  await user.click(within(form).getByLabelText("有条件继续"));
  await user.type(within(form).getByLabelText(/判定理由/), "补齐 MSDS");
  await user.click(within(form).getByRole("button", { name: "保存判定" }));
  expect(api.decideP2).toHaveBeenCalledWith(
    expect.objectContaining({ id: "r1", version: 1 }),
    "continueWithConditions",
    "补齐 MSDS",
    "2026-12-14",
  );
});

function renderGuardedPage() {
  const leave = vi.fn();
  function Page() {
    const guard = useGuardedNavigation();
    return (
      <>
        <button onClick={() => guard(leave)}>返回看板</button>
        <Shortlist />
      </>
    );
  }
  render(
    <UnsavedChangesProvider>
      <Page />
    </UnsavedChangesProvider>,
  );
  return leave;
}

it("lets an empty workspace enable risk rules before the first candidate arrives", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([]);
  let finish!: (count: number) => void;
  vi.mocked(api.loadDefaultRules).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const leave = renderGuardedPage();
  await screen.findByText(/还没有带候选产品/);
  await user.click(screen.getByRole("button", { name: "载入 V1.1 默认规则" }));
  expect(api.loadDefaultRules).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "确认载入" }));
  await user.click(screen.getByRole("button", { name: "返回看板" }));
  expect(leave).not.toHaveBeenCalled();
  await act(async () => finish(23));
  expect(await screen.findByText(/已载入 23 条/)).toBeVisible();
  expect(api.loadDefaultRules).toHaveBeenCalledOnce();
  await user.click(screen.getByRole("button", { name: "返回看板" }));
  expect(leave).toHaveBeenCalledOnce();
});

it("stays after save-and-leave if the write succeeded but the re-read failed", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce(view())
    .mockRejectedValueOnce("读取失败")
    .mockResolvedValue(view());
  vi.mocked(api.decideP2).mockResolvedValue(undefined);
  const leave = renderGuardedPage();
  await user.click(await screen.findByRole("button", { name: /去判定.*液体/ }));
  await user.click(screen.getByLabelText("有条件继续"));
  await user.type(screen.getByLabelText(/判定理由/), "核实包装");
  await user.click(screen.getByRole("button", { name: "返回看板" }));
  await user.click(await screen.findByRole("button", { name: "保存后离开" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(/刷新失败/);
  expect(leave).not.toHaveBeenCalled();
  expect(screen.queryByRole("form")).toBeNull();
  await user.click(screen.getByRole("button", { name: "刷新" }));
  await user.click(screen.getByRole("button", { name: "返回看板" }));
  expect(leave).toHaveBeenCalledOnce();
  expect(api.decideP2).toHaveBeenCalledOnce();
});

it("keeps a conflicting legacy decision read-only and offers its source", async () => {
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue({
    ...view(),
    legacyP2: [
      {
        id: "conflicting",
        version: 2,
        candidateId: null,
        label: "旧版风险",
        inconsistent: true,
        decision: null,
        reason: null,
        evidenceId: "e1",
      },
    ],
  });
  renderGuardedPage();
  expect(await screen.findByText(/请核对原始数据/)).toBeVisible();
  expect(screen.getByRole("button", { name: /历史 P2 依据/ })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "去判定历史 P2" })).toBeNull();
});

it("requires a candidate and a reason before deciding a legacy P2 without a risk row", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce({
      ...view(),
      legacyP2: [
        {
          id: "old",
          version: 1,
          candidateId: null,
          label: "旧版风险",
          inconsistent: false,
          decision: null,
          reason: null,
          evidenceId: "e1",
        },
      ],
    })
    .mockResolvedValue(view());
  vi.mocked(api.decideP2).mockResolvedValue(undefined);
  renderGuardedPage();
  await screen.findByText("B0TEST0001");
  await user.click(screen.getByRole("button", { name: "去判定历史 P2" }));
  await user.click(screen.getByLabelText("有条件继续"));
  await user.type(screen.getByLabelText(/判定理由/), "已核对来源");
  await user.click(screen.getByRole("button", { name: "保存判定" }));
  expect(api.decideP2).not.toHaveBeenCalled();
  expect(screen.getByText(/请选择历史判定单对应的候选产品/)).toBeVisible();
  const target = screen.getByRole("combobox", { name: "对应候选产品" });
  // jsdom 没有滚动布局。只为 Radix 的键盘定位补齐该浏览器方法。
  const original = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    "scrollIntoView",
  );
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    configurable: true,
    value: vi.fn(),
  });
  try {
    target.focus();
    await user.keyboard("{Enter}");
    await screen.findByRole("option", { name: /B0TEST0001/ });
    await user.keyboard("{End}{Enter}");
  } finally {
    if (original)
      Object.defineProperty(HTMLElement.prototype, "scrollIntoView", original);
    else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
  }
  await user.click(screen.getByRole("button", { name: "保存判定" }));
  expect(api.decideP2).toHaveBeenCalledWith(
    expect.objectContaining({ id: "old", legacyCandidateId: "c1" }),
    "continueWithConditions",
    "已核对来源",
    "2026-12-14",
  );
  expect(screen.queryByText("旧版风险")).toBeNull();
});

it("loads the default rules after a confirmation that defaults to cancel", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce(
      view({
        rulesUnavailable: [
          "没有已生效的参数 screen_rule/market_small_min_units",
        ],
        canLoadDefaults: true,
      }),
    )
    .mockResolvedValueOnce(view());
  vi.mocked(api.loadDefaultRules).mockResolvedValue(30);
  render(<Shortlist />);
  await user.click(
    await screen.findByRole("button", { name: "载入 V1.1 默认规则" }),
  );
  expect(screen.getByRole("button", { name: "取消" })).toHaveFocus();
  await user.click(screen.getByRole("button", { name: "确认载入" }));
  expect(api.loadDefaultRules).toHaveBeenCalledOnce();
  expect(
    await screen.findByRole("heading", { name: /市场与竞争硬门槛/ }),
  ).toBeInTheDocument();
  expect(screen.queryByText(/部分选品规则参数不可用/)).toBeNull();
});

it("marks a stale release, keeps the gate red and lets it be revoked", async () => {
  const user = userEvent.setup();
  const stale = {
    id: "o1",
    rule: "cpc" as const,
    reason: "核心词另有长尾",
    released: { cpcMultiple: "11" },
    stale: true,
    version: 1,
    updatedBy: "human:local",
    updatedAt: "2026-12-14T08:00:00.000Z",
  };
  const base = row();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(
    view({
      rows: [
        row({
          rules: { ...base.rules, cpc: { ...base.rules.cpc, override: stale } },
        }),
      ],
    }),
  );
  vi.mocked(api.revokeOverride).mockResolvedValue();
  render(<Shortlist />);
  expect(
    await screen.findByText(/放行已失效（数据或规则已变化/),
  ).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  ).toHaveClass("text-destructive");
  await user.click(screen.getByRole("button", { name: "撤销放行CPC" }));
  expect(api.revokeOverride).toHaveBeenCalledWith(stale);
  expect(api.getShortlist).toHaveBeenCalledTimes(2);
});

it("shows the band in text and lists input sources for a gate", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.getEvidence).mockResolvedValue({
    id: "e1",
    source: "sellersprite",
    tool: "keyword_batch_info",
    fetchedAt: "2026-12-10T08:00:00.000Z",
    device: "mac",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 垄断系数：查看出处/ }),
  ).toHaveTextContent("52%（需人工判断） / 63%（超上限） / 45%");
  expect(screen.getByText("45%")).not.toHaveClass("text-destructive");
  expect(screen.getByText("63%（超上限）")).toHaveClass("text-destructive");
  await user.click(
    screen.getByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  );
  expect(screen.getByText("输入数据")).toBeInTheDocument();
  expect(
    await screen.findByText(/sellersprite · keyword_batch_info/),
  ).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "关闭" }));
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  ).toHaveFocus();
});

function costView(): ShortlistView {
  const data = row();
  const money = (amount: string, currency: "USD" | "CNY" = "USD") => ({
    amount,
    currency,
  });
  data.product = {
    titleZh: "硅胶烘焙垫",
    titleEn: "Baking Mat",
    category: "Kitchen",
    image: "data:image/png;base64,iVBORw0KGgo=",
    offerUrl: "https://detail.1688.com/offer/123.html",
    notes: "可组合",
  };
  data.cost = {
    channel: "air",
    dailySales: "2",
    plannedSeason: "offPeak",
    warnings: [],
    offPeak: {
      status: "ready",
      message: null,
      values: {
        sizeTier: "standard",
        freight: {
          ...money("1.8", "CNY"),
          equivalent: money("0.2571428571428571428571428571"),
        },
        fulfillment: money("4.2"),
        storage: money("0.0036171332185184055407480894"),
        months: [{ month: "2026-05", total: money("1") }],
        duty: money("0"),
        landed: money("1.5"),
        grossMargin: "0.32",
        roi: "0.7",
        cashTied: money("839.2", "CNY"),
        purchaseCeiling: money("8", "CNY"),
      },
      lines: [
        {
          item: "air/off_peak/头程",
          value: "1.8",
          unit: "CNY",
          params: [
            {
              ...param,
              table: "freight_quote",
              key: "air/off_peak",
              version: 3,
            },
          ],
        },
      ],
    },
    peak: {
      status: "expired",
      message: "air/peak 报价已于 2026-05-02 过期",
      values: null,
      lines: [],
    },
  };
  return view({ channels: ["air", "sea"], rows: [data] });
}

it("renders F2 fields, seasonal costs, expiry and scoped source details", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(costView());
  vi.mocked(api.getEvidence).mockResolvedValue({
    id: "e1",
    source: "sellersprite",
    tool: "asin_list",
    fetchedAt: "2026-05-01T10:00:00Z",
    device: "qa",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  expect(screen.getByText("Baking Mat")).toBeVisible();
  expect(screen.getByText("Kitchen")).toBeVisible();
  expect(screen.getByRole("img", { name: /硅胶烘焙垫/ })).toHaveAttribute(
    "src",
    expect.stringMatching(/^data:image/),
  );
  expect(screen.getByText("可组合")).toBeVisible();
  expect(screen.getByRole("button", { name: /复制.*1688/ })).toBeEnabled();
  expect(screen.getByText("standard")).toBeVisible();
  expect(screen.getByText("32%")).toBeVisible();
  expect(screen.getByText("70%")).toBeVisible();
  const amount = screen.getByRole("button", { name: /淡季 头程/ });
  expect(amount).toHaveTextContent(/1\.8.*CNY/);
  expect(amount).toHaveTextContent("0.2571 USD");
  const storage = screen.getByRole("button", { name: /淡季 月仓储费/ });
  expect(storage).toHaveTextContent("0.0036 USD");
  expect(storage).not.toHaveTextContent("0.003617133218");
  await user.click(storage);
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "0.0036171332185184055407480894 USD",
  );
  expect(screen.getByRole("dialog")).toHaveTextContent("2026-05");
  await user.keyboard("{Escape}");
  await user.click(amount);
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("freight_quote/air/off_peak 第 3 版");
  expect(
    await within(dialog).findByText(/sellersprite · asin_list/),
  ).toBeVisible();
  await user.keyboard("{Escape}");
  expect(amount).toHaveFocus();
  await user.click(screen.getByRole("button", { name: /旺季 头程/ }));
  expect(screen.getByRole("dialog")).toHaveTextContent("2026-05-02 过期");
});

const firstBatchLabel = "首批方案单件完整成本（含预计在库仓储费）";

async function openCost(
  firstBatch: ShortlistRow["firstBatch"],
  status = task.status,
) {
  const user = userEvent.setup();
  const data = costView();
  data.rows[0].firstBatch = firstBatch;
  vi.mocked(api.listBoard).mockResolvedValue([{ ...task, status }]);
  vi.mocked(api.getShortlist).mockResolvedValue(data);
  vi.mocked(api.getEvidence).mockReturnValue(new Promise(() => {}));
  // 报价过期、算不出成本时也能看到这一行。
  render(<Shortlist />);
  await user.click(
    await screen.findByRole("button", { name: /旺季 到岸成本/ }),
  );
  const box = within(screen.getByRole("group", { name: firstBatchLabel }));
  return { user, box };
}

const firstBatch: NonNullable<ShortlistRow["firstBatch"]> = {
  calculationId: "plan1",
  calculatedAt: "2026-12-31T08:00:00.000Z",
  units: 2620,
  batches: 4,
  peak: { amount: "23288.8", currency: "CNY" },
  completePerUnit: {
    amount: "7.453067796301681196159612187",
    currency: "USD",
  },
  finalizable: true,
  stale: false,
};

it("adds the saved plan's complete cost to the cost details and reads its source on request", async () => {
  invoke
    .mockRejectedValueOnce({
      code: "OPS_CALCULATION_UNAVAILABLE",
      message: "找不到该计算记录。",
    })
    .mockResolvedValueOnce({
      id: "plan1",
      kind: "replenish.firstBatch",
      asOf: "2026-12-31",
      paramRefs: [{ ...param, table: "replenish_rule", key: "safety_days" }],
      calculatedBy: "human:local",
      calculatedAt: "2026-12-31T08:00:00.000Z",
    });
  const { user, box } = await openCost(firstBatch);
  expect(box.getByText("7.453067796301681196159612187 USD")).toBeVisible();
  expect(box.getByText(/2,620 件，分 4 批/)).toBeVisible();
  expect(box.queryByText(/已过期|不可定款/)).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
  await user.click(box.getByRole("button", { name: "查看方案出处" }));
  expect(await box.findByRole("alert")).toHaveTextContent("找不到该计算记录");
  await user.click(box.getByRole("button", { name: "重试" }));
  expect(
    await box.findByText(/平台计算（replenish\.firstBatch/),
  ).toHaveTextContent("replenish_rule/safety_days 第 1 版");
  expect(invoke).toHaveBeenLastCalledWith("get_ops_calculation_source", {
    calculationId: "plan1",
  });
});

it("says when the saved plan is out of date instead of presenting its cost as current", async () => {
  const { box } = await openCost({ ...firstBatch, stale: true });
  expect(box.getByText(/已过期/)).toHaveTextContent(
    /「补货计划」查看原因并重新测算/,
  );
  expect(box.getByText("7.453067796301681196159612187 USD")).toBeVisible();
});

it("says when the saved plan cannot be finalized so its cost is not read as approved", async () => {
  const { box } = await openCost({ ...firstBatch, finalizable: false });
  expect(box.getByText(/不可定款/)).toHaveTextContent(/原因见「补货计划」/);
  expect(box.queryByText(/已过期/)).toBeNull();
});

it.each([
  ["finalized", true, "任务已结束，这是最后保存的方案。"],
  ["dropped", false, "任务已结束，这是最后保存的方案，不可定款。"],
] as const)(
  "presents the plan of a %s task as the last one without asking for another",
  async (status, finalizable, text) => {
    const { box } = await openCost({ ...firstBatch, finalizable }, status);
    expect(box.getByText(text)).toBeVisible();
    // 补货计划不列已结束任务的候选，不能指过去。
    expect(box.queryByText(/补货计划|重新测算/)).toBeNull();
    expect(box.getByText("7.453067796301681196159612187 USD")).toBeVisible();
  },
);

it("says no plan has been calculated yet and never shows zero for it", async () => {
  const { box } = await openCost(null);
  expect(box.getByText("尚未测算首批方案")).toBeVisible();
  expect(box.queryByText(/USD|\d/)).toBeNull();
  expect(box.queryByRole("button")).toBeNull();
});

it("recalculates with a positive daily target and prevents acting on stale results", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(costView());
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  expect(screen.getByRole("combobox", { name: "头程渠道" })).toBeEnabled();
  const input = screen.getByRole("textbox", { name: /目标日销/ });
  await user.type(input, "0");
  expect(input).toHaveAttribute("aria-invalid", "true");
  expect(screen.getByRole("button", { name: "放行" })).toBeDisabled();
  await user.clear(input);
  await user.type(input, "3");
  expect(api.getShortlist).toHaveBeenLastCalledWith("t1", expect.any(String), {
    channel: null,
    dailySales: "3",
  });
  expect(screen.getByRole("button", { name: "放行" })).toBeEnabled();
  vi.mocked(api.getShortlist).mockRejectedValueOnce("失败");
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("刷新失败");
  expect(screen.getByRole("button", { name: "放行" })).toBeDisabled();
});

it.each([
  ["P0", "baby", "母婴", /负责人/],
  ["P1", "electronics", "电子产品", /不带电.*低认证/],
] as const)(
  "requires explicit eligibility before releasing a %s exclusion",
  async (level, code, label, confirmation) => {
    const user = userEvent.setup();
    const data = row();
    data.rules.cpc = cell();
    data.rules.concentration = cell();
    data.rules.risk = cell({ status: "exclude" });
    data.risks = [
      {
        ...data.risks[0],
        code,
        label,
        level,
        status: "exclude",
      },
    ];
    vi.mocked(api.listBoard).mockResolvedValue([task]);
    vi.mocked(api.getShortlist).mockResolvedValue(view({ rows: [data] }));
    render(<Shortlist />);
    await user.click(await screen.findByRole("button", { name: "放行" }));
    await user.type(screen.getByLabelText(/放行理由/), "已复核");
    await user.click(screen.getByRole("button", { name: "确认放行" }));
    expect(api.overrideRule).not.toHaveBeenCalled();
    await user.click(screen.getByRole("checkbox", { name: confirmation }));
    await user.click(screen.getByRole("button", { name: "确认放行" }));
    expect(api.overrideRule).toHaveBeenCalledWith(
      "c1",
      "risk",
      "已复核",
      "2026-12-14",
      expect.any(Object),
      "reviewed-source",
      { ownerConfirmed: level === "P0", accessoryConfirmed: level === "P1" },
    );
  },
);

it("leaves what is being typed beside the page alone when an override is slow to save", async () => {
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  let saved!: () => void;
  vi.mocked(api.overrideRule).mockReturnValue(
    new Promise((resolve) => {
      saved = () => resolve(undefined as never);
    }),
  );
  const user = userEvent.setup();
  render(
    <>
      <Shortlist />
      <input aria-label="旁边的输入框" />
    </>,
  );
  await user.click(await screen.findByRole("button", { name: "放行" }));
  await user.type(screen.getByLabelText(/放行理由/), "已复核");
  await user.click(screen.getByRole("button", { name: "确认放行" }));
  await user.type(screen.getByLabelText("旁边的输入框"), "甲");
  await act(async () => saved());
  expect(screen.queryByRole("button", { name: "确认放行" })).toBeNull();
  await user.keyboard("乙");
  expect(screen.getByLabelText("旁边的输入框")).toHaveValue("甲乙");
});

it("moves into each form it opens when nothing is typed elsewhere", async () => {
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  const user = userEvent.setup();
  render(<Shortlist />);
  await user.click(await screen.findByRole("button", { name: "放行" }));
  expect(screen.getByLabelText(/放行理由/)).toHaveFocus();
  await user.click(screen.getByRole("button", { name: /去判定.*液体/ }));
  expect(screen.getAllByRole("radio")[0]).toHaveFocus();
});

it.each(["放行", "判定"])(
  "opens the %s form without taking over what is being typed beside the page",
  async (next) => {
    vi.mocked(api.listBoard).mockResolvedValue([task]);
    vi.mocked(api.getShortlist).mockResolvedValue(view());
    let saved!: () => void;
    const slow = new Promise<never>((resolve) => {
      saved = () => resolve(undefined as never);
    });
    vi.mocked(api.overrideRule).mockReturnValue(slow);
    vi.mocked(api.decideP2).mockReturnValue(slow);
    const user = userEvent.setup();
    renderGuardedPage();
    render(<input aria-label="旁边的输入框" />);
    const override = await screen.findByRole("button", { name: "放行" });
    const decide = screen.getByRole("button", { name: /去判定.*液体/ });
    await user.click(next === "放行" ? decide : override);
    if (next === "放行") await user.click(screen.getByLabelText("有条件继续"));
    await user.type(screen.getByLabelText(/(放行|判定)理由/), "已复核");
    await user.click(next === "放行" ? override : decide);
    await user.click(screen.getByRole("button", { name: "保存后离开" }));
    const beside = screen.getByLabelText("旁边的输入框");
    await user.type(beside, "甲");
    await act(async () => saved());
    expect(
      await screen.findByLabelText(`${next}理由`, { exact: false }),
    ).toHaveValue("");
    await user.keyboard("乙");
    expect(beside).toHaveValue("甲乙");
  },
);

it("preserves the newest calculation when an older daily sales request finishes last", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  let finish!: (data: ShortlistView) => void;
  const delayed = new Promise<ShortlistView>((resolve) => {
    finish = resolve;
  });
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce(costView())
    .mockReturnValueOnce(delayed)
    .mockResolvedValueOnce(view({ rows: [row({ asin: "B0LATEST01" })] }));
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  const daily = screen.getByRole("textbox", { name: /目标日销/ });
  await user.type(daily, "1");
  expect(screen.getByRole("button", { name: "放行" })).toBeDisabled();
  expect(screen.getByText(/正在重新计算/)).toBeVisible();
  await user.type(daily, "2");
  await screen.findByText("B0LATEST01");
  await act(async () => finish(costView()));
  expect(screen.queryByText("B0TEST0001")).toBeNull();
  expect(screen.getByRole("button", { name: "放行" })).toBeEnabled();
});

it("keeps focus during refresh, prevents duplicate reads and still lets users inspect the last result", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  let fail!: (error: unknown) => void;
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce(view())
    .mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          fail = reject;
        }),
    );
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  const refresh = screen.getByRole("button", { name: "刷新" });
  refresh.focus();
  await user.keyboard("{Enter}{Enter}");
  expect(refresh).toHaveFocus();
  expect(refresh).toHaveAttribute("aria-disabled", "true");
  expect(api.getShortlist).toHaveBeenCalledTimes(2);
  await act(async () =>
    fail({ code: "OPS_SHORTLIST_UNAVAILABLE", message: "请重试读取。" }),
  );
  expect(screen.getByRole("alert")).toHaveTextContent("请重试读取");
  expect(screen.getByRole("button", { name: "放行" })).toBeDisabled();
  expect(
    screen.getByRole("button", { name: /硅胶烘焙垫 CPC：查看出处/ }),
  ).toBeEnabled();
});

it("keeps an entered reason on write failure and only retries the read after the write succeeds", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist)
    .mockResolvedValueOnce(view())
    .mockRejectedValueOnce("网络不可用")
    .mockResolvedValueOnce(view());
  vi.mocked(api.decideP2)
    .mockRejectedValueOnce({
      code: "OPS_P2_REJECTED",
      message: "这条风险已更新。",
    })
    .mockResolvedValueOnce(undefined);
  render(<Shortlist />);
  await user.click(await screen.findByRole("button", { name: /去判定/ }));
  await user.click(screen.getByLabelText("补资料"));
  const reason = screen.getByLabelText(/判定理由/);
  await user.type(reason, "补齐成分说明");
  await user.click(screen.getByRole("button", { name: "保存判定" }));
  expect(screen.getByRole("alert")).toHaveTextContent("这条风险已更新");
  expect(reason).toHaveValue("补齐成分说明");
  await user.click(screen.getByRole("button", { name: "保存判定" }));
  expect(screen.queryByRole("form")).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent("刷新失败");
  expect(screen.getByRole("button", { name: /去判定/ })).toBeDisabled();
  await user.click(screen.getByRole("button", { name: "刷新" }));
  expect(api.decideP2).toHaveBeenCalledTimes(2);
  expect(api.getShortlist).toHaveBeenCalledTimes(3);
});

it("recovers an evidence lookup in the dialog without refreshing the table", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.getEvidence)
    .mockRejectedValueOnce("证据暂时不可用")
    .mockResolvedValueOnce({
      id: "e1",
      source: "sellersprite",
      tool: "asin_detail",
      fetchedAt: "2026-12-10T08:00:00.000Z",
      device: "test",
      requestedBy: "agent:qa",
      quotaUsed: 1,
    });
  render(<Shortlist />);
  await user.click(
    await screen.findByRole("button", { name: /硅胶烘焙垫 售价/ }),
  );
  const dialog = within(screen.getByRole("dialog"));
  expect(await dialog.findByRole("alert")).toHaveTextContent("证据暂时不可用");
  await user.click(dialog.getByRole("button", { name: "重试" }));
  expect(await dialog.findByText(/sellersprite · asin_detail/)).toBeVisible();
  expect(api.getEvidence).toHaveBeenCalledTimes(2);
  expect(api.getShortlist).toHaveBeenCalledOnce();
});

it("tells the chat which task is in view, and hands over one candidate on request", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([
    task,
    { ...task, id: "t2", title: "关键词：mat" },
  ]);
  vi.mocked(api.getShortlist).mockImplementation(async (taskId) =>
    view({ taskId }),
  );
  const wholeTask = {
    taskId: "t1",
    taskTitle: "类目节点：Kitchen",
    candidateId: null,
    candidateAsin: null,
    candidateTitle: null,
  };
  const onSelect = vi.fn();
  const onAsk = vi.fn();
  render(<Shortlist onSelect={onSelect} onAsk={onAsk} />);
  const ask = await screen.findByRole("button", {
    name: "在对话里问「硅胶烘焙垫」",
  });
  expect(onSelect).toHaveBeenCalledExactlyOnceWith(wholeTask);
  await user.click(ask);
  expect(onAsk).toHaveBeenCalledWith(
    {
      ...wholeTask,
      candidateId: "c1",
      candidateAsin: "B0TEST0001",
      candidateTitle: "硅胶烘焙垫",
    },
    ask,
  );

  // 重新读取同一任务，不能把正在问的候选改回整个任务。
  await user.click(screen.getByRole("button", { name: "刷新" }));
  await waitFor(() => expect(api.getShortlist).toHaveBeenCalledTimes(2));
  expect(onSelect).toHaveBeenCalledOnce();

  await chooseSelectOption("选品任务", "关键词：mat（1 个候选）");
  await waitFor(() =>
    expect(onSelect).toHaveBeenLastCalledWith({
      ...wholeTask,
      taskId: "t2",
      taskTitle: "关键词：mat",
    }),
  );
});
