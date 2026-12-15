// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import * as api from "@/lib/amazon-ops";
import type {
  BoardCard,
  RuleCell,
  ShortlistRow,
  ShortlistView,
} from "@/lib/amazon-ops";
import { Shortlist } from "./Shortlist";

vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  listBoard: vi.fn(),
  getShortlist: vi.fn(),
  loadDefaultRules: vi.fn(),
  overrideRule: vi.fn(),
  revokeOverride: vi.fn(),
  decideP2: vi.fn(),
  getEvidence: vi.fn(),
  getCalculation: vi.fn(),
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

function cell(overrides: Partial<RuleCell> = {}): RuleCell {
  return {
    status: "pass",
    details: null,
    reasons: [],
    missing: [],
    lines: [],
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
        status: "exclude",
        details: {
          price: "7.99",
          cpc: "1.10",
          cpcMultiple: "11",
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
    ...overrides,
  };
}

function view(overrides: Partial<ShortlistView> = {}): ShortlistView {
  return {
    taskId: "t1",
    asOf: "2026-12-14",
    rulesUnavailable: [],
    canLoadDefaults: false,
    rows: [row()],
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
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

it("shows cost columns as not calculated and opens the provenance of a number", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.getEvidence).mockResolvedValue({
    id: "e1",
    source: "sellersprite",
    tool: "asin_detail",
    arguments: {},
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
  );
  expect(api.getShortlist).toHaveBeenCalledTimes(2);
});

it("judges a P2 risk with a decision and a reason", async () => {
  const user = userEvent.setup();
  vi.mocked(api.listBoard).mockResolvedValue([task]);
  vi.mocked(api.getShortlist).mockResolvedValue(view());
  vi.mocked(api.decideP2).mockResolvedValue({});
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  await user.click(
    screen.getByRole("button", { name: "去判定 liquid_paste_powder" }),
  );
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
  expect(screen.queryByText(/没有可用的选品规则参数/)).toBeNull();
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
    arguments: {},
    fetchedAt: "2026-12-10T08:00:00.000Z",
    device: "mac",
    requestedBy: "agent:codex",
    quotaUsed: 1,
  });
  render(<Shortlist />);
  await screen.findByText("B0TEST0001");
  expect(
    screen.getByText("52%（需人工判断） / 63%（超上限） / 45%"),
  ).toBeInTheDocument();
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
