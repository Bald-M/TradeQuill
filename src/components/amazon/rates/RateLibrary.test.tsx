// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import { listAgentJobs } from "@/lib/agent-jobs";
import { getAgentOverview, type AgentOverview } from "@/lib/agents";
import type { RateEntry, RateLibraryData } from "@/lib/logistics-rates";
import { chooseSelectOption } from "@/test/select";
import { RateLibrary } from "./RateLibrary";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@/lib/agent-jobs", async (original) => ({
  ...(await original<typeof import("@/lib/agent-jobs")>()),
  listAgentJobs: vi.fn(),
}));
vi.mock("@/lib/agents", () => ({ getAgentOverview: vi.fn() }));
afterEach(() => {
  cleanup();
  invoke.mockReset();
});
const entry: RateEntry = {
  id: "quote1",
  version: 2,
  status: "pending",
  key: "示例|快船|美西",
  draft: {
    effectiveFrom: "2026-12-01",
    effectiveTo: "2026-12-15",
    detail: {
      kind: "freight",
      forwarder: "示例",
      channel: "快船",
      contact: "小李",
      destination: "美西",
      period: "both",
      quote: {
        billing: "actual_kg",
        minimum: "10",
        bands: [{ from: "0", rate: "9.50" }],
        currency: "CNY",
        extra_flat: "0",
        extra_per_carton: "0",
        extra_rate: "0",
        transit_days: 16,
        tax_included: true,
      },
    },
  },
  source: {
    id: "s1",
    name: "报价原文.txt",
    tool: "text",
    enteredBy: "agent:qa",
    enteredAt: "2026-12-01T08:00:00Z",
    sha256: "abcd",
  },
  params: [],
  confirmedAt: null,
  confirmedBy: null,
};
const empty: RateLibraryData = {
  access: "unbound",
  today: "2026-12-12",
  entries: [],
  total: 0,
  pendingCount: 0,
  expiringCount: 0,
  legacy: [],
  mappings: [],
  policy: { validDays: 14, remindDays: 3 },
};
const active: RateEntry = {
  ...entry,
  status: "expiring",
  confirmedBy: "human:local",
  confirmedAt: "2026-12-02T08:00:00Z",
  params: [{ id: "new", version: 1 }],
};
const original = {
  tool: "text",
  text: "示例报价原件",
  image: null,
  sheet: null,
  warning: null,
};
function mount() {
  vi.mocked(listAgentJobs).mockResolvedValue({ running: null, latest: [] });
  vi.mocked(getAgentOverview).mockResolvedValue({
    agents: [
      { id: "qa", client: "codex" },
      { id: "01a2", client: "builtin" },
    ],
  } as AgentOverview);
  render(
    <UnsavedChangesProvider>
      <RateLibrary onOpenSettings={vi.fn()} />
    </UnsavedChangesProvider>,
  );
  return userEvent.setup();
}
const button = (name: string | RegExp) => screen.getByRole("button", { name });

it("fails closed, retries from keyboard and explains one-time owner enrollment", async () => {
  invoke
    .mockRejectedValueOnce(new Error("/private/credential"))
    .mockResolvedValueOnce(empty)
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce({ ...empty, access: "owner" });
  const user = mount();
  expect(screen.getByText(/正在读取费率库/)).toBeVisible();
  expect(await screen.findByRole("alert")).not.toHaveTextContent("private");
  button("重试").focus();
  await user.keyboard("{Enter}");
  expect(await screen.findByText("还没有已确认的头程报价")).toBeVisible();
  await user.click(button("绑定负责人"));
  expect(invoke).not.toHaveBeenCalledWith("bind_ops_rate_owner");
  expect(screen.getByText(/钥匙串/)).toBeVisible();
  await user.click(button("确认绑定本机"));
  expect(invoke).toHaveBeenCalledWith("bind_ops_rate_owner");
  expect(await screen.findByText("本机负责人")).toBeVisible();
});

it("protects unsaved input, saves extracted text only as pending and never resubmits on a refresh failure", async () => {
  invoke
    .mockResolvedValueOnce(empty)
    .mockResolvedValueOnce([{ id: "quote1", version: 1 }])
    .mockRejectedValueOnce(new Error())
    .mockResolvedValueOnce({ ...empty, entries: [entry] });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  const source =
    "货代：示例；渠道：快船；目的地：美西；最低计费：10kg；时效：16天；包税；9.50元/kg";
  await user.click(screen.getByLabelText("报价原文"));
  await user.paste(source);
  await user.click(button("提取报价"));
  expect(screen.getByLabelText("渠道")).toHaveValue("快船");
  await user.click(button("返回费率库"));
  await user.click(button("继续编辑"));
  await user.click(button("保存到待确认"));
  expect(invoke).toHaveBeenCalledWith("submit_ops_rates", {
    original: { kind: "text", text: source },
    drafts: [
      {
        ...entry.draft,
        effectiveFrom: empty.today,
        effectiveTo: null,
        detail: { ...entry.draft.detail, contact: "" },
      },
    ],
  });
  expect(await screen.findByRole("alert")).toHaveTextContent(/已保存/);
  expect(screen.queryByRole("button", { name: "保存到待确认" })).toBeNull();
  await user.click(button("重试"));
  expect(await screen.findByRole("button", { name: "核对报价" })).toBeVisible();
  expect(
    invoke.mock.calls.filter(([cmd]) => cmd === "submit_ops_rates"),
  ).toHaveLength(1);
});

it("removes stale auto-filled terms when the source changes but preserves manual corrections", async () => {
  const quote =
    "货代：样例；渠道：快船；最低计费：10kg；包税；时效：14天；单价：9.5元/kg";
  invoke
    .mockResolvedValueOnce(empty)
    .mockResolvedValueOnce({ ...original, token: "a", text: quote })
    .mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce({ ...original, token: "b", text: "渠道：空派" })
    .mockResolvedValueOnce(undefined);
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  const upload = (name: string) =>
    user.upload(screen.getByLabelText("报价文件"), new File(["example"], name));
  await upload("A.txt");
  expect(await screen.findByDisplayValue("9.5")).toBeVisible();
  await user.type(screen.getByLabelText("货代"), "物流");
  await user.click(button("移除原件"));
  await upload("B.txt");
  expect(await screen.findByDisplayValue("空派")).toBeVisible();
  expect(screen.getByLabelText("货代")).toHaveValue("样例物流");
  expect(screen.getByLabelText(/^单价/)).toHaveValue("");
  expect(screen.getByLabelText(/^最低计费/)).toHaveValue("");
  await user.click(button("移除原件"));
  const source = screen.getByLabelText("报价原文");
  await user.click(source);
  await user.paste(quote);
  await user.click(button("提取报价"));
  expect(screen.getByLabelText(/^单价/)).toHaveValue("9.5");
  await user.clear(source);
  await user.paste("渠道：海运");
  await user.click(button("提取报价"));
  expect(screen.getByLabelText(/^单价/)).toHaveValue("");
  expect(screen.getByLabelText(/^承诺时效/)).toHaveValue("");
  expect(screen.getByRole("combobox", { name: "包税" })).not.toHaveTextContent(
    /^包税$/,
  );
});

it("allows only owners to explicitly retire earlier parameter revisions", async () => {
  const legacy = [
    {
      id: "old",
      version: 3,
      table: "freight_quote",
      key: "air/peak",
      status: "active",
      effectiveFrom: "2026-05-01",
      effectiveTo: null,
      document: "历史文件",
      enteredBy: "human:local",
      confirmedBy: "human:local",
      confirmedAt: null,
      content: { kind: "json", value: { rate: "10" } },
    },
  ];
  invoke
    .mockResolvedValueOnce({ ...empty, access: "member", legacy })
    .mockResolvedValueOnce({ ...empty, access: "owner", legacy })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce({ ...empty, access: "owner" });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: /旧版费率/ }));
  expect(screen.getByText(/air\/peak/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "作废旧版" })).toBeNull();
  await user.click(button("刷新"));
  await user.click(await screen.findByRole("button", { name: "作废旧版" }));
  expect(invoke).toHaveBeenCalledTimes(2);
  await user.click(button("确认作废"));
  expect(invoke).toHaveBeenCalledWith("retire_legacy_ops_rate", {
    revision: { id: "old", version: 3 },
    action: { kind: "void" },
  });
  expect(await screen.findByText(/已作废旧版费率/)).toBeVisible();
});

it.each(["member", "unavailable"])(
  "lets %s inspect an original but hides the publishing action",
  async (access) => {
    invoke
      .mockResolvedValueOnce({ ...empty, access, entries: [entry] })
      .mockResolvedValueOnce(original)
      .mockResolvedValueOnce(original);
    const user = mount();
    await user.click(await screen.findByRole("button", { name: /待确认/ }));
    await user.click(button("核对报价"));
    expect(await screen.findByText("示例报价原件")).toBeVisible();
    expect(screen.queryByRole("button", { name: "确认生效" })).toBeNull();
    expect(invoke).toHaveBeenCalledWith("inspect_ops_rate_original", {
      sourceId: "s1",
    });
  },
);

it("requires the original and explicit review, retains conflicts for correction, and refreshes on confirmation", async () => {
  const lib = { ...empty, access: "owner", entries: [entry] };
  invoke
    .mockResolvedValueOnce(lib)
    .mockResolvedValueOnce(original)
    .mockRejectedValueOnce({ code: "source_missing", message: "无法读取原件" })
    .mockResolvedValueOnce(original)
    .mockRejectedValueOnce({ code: "rate_overlap", message: "生效期重叠" })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce({ ...lib, expiringCount: 1, entries: [active] });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: /待确认/ }));
  await user.click(button("核对报价"));
  expect(await screen.findByRole("alert")).toHaveTextContent("无法读取原件");
  expect(screen.queryByRole("button", { name: "确认生效" })).toBeNull();
  await user.click(button("重试原件"));
  expect(await screen.findByText("示例报价原件")).toBeVisible();
  expect(button("确认生效")).toBeDisabled();
  await user.click(screen.getByRole("checkbox", { name: /已对照原件/ }));
  await user.click(button("确认生效"));
  expect(await screen.findByRole("alert")).toHaveTextContent("生效期重叠");
  expect(invoke).toHaveBeenCalledWith("confirm_ops_rate", {
    revision: { id: "quote1", version: 2 },
  });
  expect(button("修订草稿")).toBeEnabled();
  await user.click(button("确认生效"));
  expect(await screen.findByText(/3 天内到期/)).toBeVisible();
  expect(button("查看详情")).toBeVisible();
});

it("previews updated cost by shipping day, retries a stale preview, then stores only the displayed comparison", async () => {
  const impact = {
    token: "t1",
    items: [
      {
        asin: "B000000001",
        title: "示例产品",
        previousId: "old",
        previousOn: "2026-11-01",
        previousParams: [{ id: "p1", version: 2 }],
        reason: null,
        change: {
          channel: "快船",
          period: "peak",
          beforeUsd: "12.50",
          afterUsd: "14.00",
          deltaUsd: "1.5",
        },
      },
    ],
  };
  invoke
    .mockResolvedValueOnce({ ...empty, access: "owner", entries: [active] })
    .mockResolvedValueOnce(impact)
    .mockRejectedValueOnce({
      code: "impact_changed",
      message: "影响清单已变化",
    })
    .mockResolvedValueOnce({ ...impact, token: "t2" })
    .mockResolvedValueOnce(["new-calc"]);
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "变动影响" }));
  expect(await screen.findByText("示例产品")).toBeVisible();
  await user.click(button(/一键重算/));
  expect(await screen.findByRole("alert")).toHaveTextContent("影响清单已变化");
  await user.click(button("刷新预览"));
  await user.click(await screen.findByRole("button", { name: /一键重算/ }));
  expect(invoke).toHaveBeenCalledWith("recalculate_ops_rates", {
    request: { rateId: "quote1", shipOn: empty.today },
    token: "t2",
  });
  expect(await screen.findByText(/已重算 1/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /一键重算/ })).toBeNull();

  invoke.mockResolvedValueOnce({
    id: "new-calc",
    kind: "cost.estimate",
    asOf: empty.today,
    input: { candidateId: "candidate1" },
    paramRefs: [{ id: "p1", version: 3 }],
    breakdown: [{ item: "示例头程" }],
    output: { rows: [{ channel: "示例空运" }] },
    calculatedBy: "platform",
    calculatedAt: "2026-12-01T00:00:00Z",
  });
  await user.click(button("查看新试算"));
  expect(invoke).toHaveBeenCalledWith("get_ops_calculation", {
    calculationId: "new-calc",
  });
  for (const [label, text] of [
    ["输入与证据", "candidate1"],
    ["引用参数", '"version": 3'],
    ["计算明细", "示例头程"],
    ["完整矩阵", "示例空运"],
  ]) {
    const summary = await screen.findByText(label);
    await user.click(summary);
    expect(summary.closest("details")).toHaveTextContent(text);
  }
});

it("uses a named Excel template after a column move and keeps the original out of the submit payload", async () => {
  const mapping = {
    forwarder: "示例",
    columns: {
      channel: "运输",
      rate: "费",
      days: "天",
      minimum: "起",
      destination: "地",
      tax: "税",
    },
  };
  invoke
    .mockResolvedValueOnce({ ...empty, mappings: [mapping] })
    .mockResolvedValueOnce({
      token: "preview",
      tool: "xlsx",
      sheet: {
        headers: ["地", "税", "运输", "天", "起", "费"],
        rows: [["美西", "是", "快船", "16", "10", "9.50"]],
      },
      image: null,
      text: null,
      warning: null,
    })
    .mockResolvedValueOnce([{ id: "quote1", version: 1 }])
    .mockResolvedValueOnce({ ...empty, entries: [entry] })
    .mockResolvedValueOnce(undefined);
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  await user.upload(
    screen.getByLabelText("报价文件"),
    new File(["example"], "原件.xlsx"),
  );
  await screen.findByRole("combobox", { name: "货代模板" });
  await chooseSelectOption("货代模板", "示例");
  await user.click(button("按列生成草稿"));
  expect(screen.getByLabelText("渠道")).toHaveValue("快船");
  await user.type(screen.getByLabelText("货代"), "物流");
  await user.click(button("保存到待确认"));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("submit_ops_rates", {
      original: {
        kind: "file",
        token: "preview",
        mapping: { ...mapping, forwarder: "示例物流" },
      },
      drafts: [
        expect.objectContaining({
          detail: { ...entry.draft.detail, contact: "", forwarder: "示例物流" },
        }),
      ],
    }),
  );
  expect(invoke).toHaveBeenCalledWith("release_ops_rate_file", {
    token: "preview",
  });
});

it("highlights a legacy quote that is about to expire and lets its owner inspect it", async () => {
  const old = {
    id: "o",
    version: 1,
    table: "freight_quote",
    key: "air/peak",
    status: "active",
    effectiveFrom: "2026-11-04",
    effectiveTo: "2026-12-13",
    content: { kind: "number", value: "2.25" },
    enteredBy: "local",
    windowStatus: "expiring",
  };
  invoke.mockResolvedValueOnce({ ...empty, access: "owner", legacy: [old] });
  const user = mount();
  await user.click(
    await screen.findByRole("button", { name: "查看即将到期的旧版费率" }),
  );
  expect(screen.getByText(/即将到期.*2026-12-13/)).toBeVisible();
  expect(button("缩短生效期")).toBeEnabled();
});

it("shows confirmed periods chronologically and graphs only the same tariff basis", async () => {
  const freight = entry.draft.detail;
  if (freight.kind !== "freight") throw Error();
  const other: RateEntry = {
    ...active,
    id: "other",
    status: "expired",
    draft: {
      effectiveFrom: "2026-10-01",
      effectiveTo: "2026-11-01",
      detail: {
        ...freight,
        quote: {
          ...freight.quote,
          currency: "USD",
          bands: [{ from: "0", rate: "2" }],
        },
      },
    },
  };
  const older: RateEntry = {
    ...active,
    id: "old",
    status: "expired",
    draft: {
      effectiveFrom: "2026-11-01",
      effectiveTo: "2026-12-01",
      detail: {
        ...freight,
        quote: {
          ...freight.quote,
          billing: { kg: { divisor_cm3: "6000.00" } },
          bands: [{ from: "0.00", rate: "10.10" }],
        },
      },
    },
  };
  invoke
    .mockResolvedValueOnce({
      ...empty,
      entries: [
        {
          ...active,
          draft: {
            ...active.draft,
            detail: {
              ...freight,
              quote: {
                ...freight.quote,
                billing: { kg: { divisor_cm3: "6000" } },
              },
            },
          },
        },
        older,
        other,
        entry,
      ],
    })
    .mockResolvedValueOnce(original);
  const user = mount();
  await user.click(
    (await screen.findAllByRole("button", { name: "查看详情" }))[0],
  );
  const timeline = screen.getByRole("list", { name: "生效期时间轴" });
  expect(timeline.textContent).toMatch(/2026-10-01.*2026-11-01.*2026-12-01/);
  expect(timeline).not.toHaveTextContent("待确认");
  const trend = screen.getByRole("figure", { name: "价格走势" });
  expect(trend.textContent).toMatch(/10.10.*9.50/);
  expect(trend).not.toHaveTextContent("USD");
});

it("loads only the selected page, counts pending items outside it and searches the whole library", async () => {
  const page = { entries: [active], page: 1, pageSize: 30, total: 31 };
  const second = {
    ...active,
    id: "second",
    source: { ...active.source, name: "第二页.txt" },
  };
  invoke
    .mockResolvedValueOnce({
      ...empty,
      total: 63,
      pendingCount: 32,
      expiringCount: 1,
    })
    .mockResolvedValueOnce(page)
    .mockRejectedValueOnce(new Error("failure"))
    .mockResolvedValueOnce({ ...page, page: 2, entries: [second] })
    .mockResolvedValueOnce({ ...page, total: 1 });
  const user = mount();
  expect(await screen.findByText("报价原文.txt")).toBeVisible();
  expect(button(/待确认/)).toHaveTextContent("32");
  await user.click(button("下一页"));
  await user.click(await screen.findByRole("button", { name: "重试分页" }));
  expect(await screen.findByText("第二页.txt")).toBeVisible();
  expect(button("下一页")).toBeDisabled();
  await user.click(screen.getByLabelText("筛选"));
  await user.paste("原文");
  expect(await screen.findByText("报价原文.txt")).toBeVisible();
  expect(invoke).toHaveBeenLastCalledWith("list_ops_rate_page", {
    query: { scope: "freight", filter: "原文", page: 1 },
  });
});

it("keeps the last filtered list visible but read-only after a refresh failure", async () => {
  invoke
    .mockResolvedValueOnce({ ...empty, entries: [active] })
    .mockRejectedValueOnce({ code: "rate_storage", message: "加载失败" })
    .mockResolvedValueOnce({ ...empty, entries: [active] });
  const user = mount();
  const filter = await screen.findByLabelText("筛选");
  await user.type(filter, "快船");
  await user.click(button("刷新"));
  expect(await screen.findByRole("alert")).toHaveTextContent("加载失败");
  expect(screen.getByText("报价原文.txt")).toBeVisible();
  expect(button("查看详情")).toBeDisabled();
  await user.click(button("重试"));
  expect(button("查看详情")).toBeEnabled();
  expect(screen.getByLabelText("筛选")).toHaveValue("快船");
});

it("leaves what is being typed beside the page alone when a slow save returns", async () => {
  let settle!: (outcome: () => unknown) => void;
  invoke
    .mockResolvedValueOnce({ ...empty, entries: [entry], access: "member" })
    .mockResolvedValue(original);
  render(<input aria-label="旁边的输入框" />);
  const user = mount();
  const beside = screen.getByLabelText("旁边的输入框");
  await user.click(await screen.findByRole("button", { name: /待确认/ }));
  await user.click(button("核对报价"));
  await user.click(button("修订草稿"));
  await user.type(screen.getByLabelText("目的地"), "南");
  const save = async (outcome: () => unknown) => {
    invoke.mockImplementationOnce(() =>
      new Promise((resolve) => {
        settle = resolve;
      }).then((run) => (run as () => unknown)()),
    );
    await user.click(button("保存修订"));
    await user.type(beside, "甲");
    await act(async () => settle(outcome));
    // Focus moves a frame after the save returns.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    await user.keyboard("乙");
  };

  await save(() => {
    throw { code: "rate_changed", message: "记录已变更" };
  });
  expect(screen.getByRole("alert")).toHaveTextContent("记录已变更");
  expect(beside).toHaveValue("甲乙");

  invoke.mockResolvedValue({ ...empty, access: "member" });
  await save(() => undefined);
  expect(screen.queryByRole("button", { name: "保存修订" })).toBeNull();
  expect(beside).toHaveValue("甲乙甲乙");
});

it("marks pending quotes whose original never mentions tax", async () => {
  const quote = (id: string, source: Partial<RateEntry["source"]>) => ({
    ...entry,
    id,
    source: { ...entry.source, name: id + ".txt", ...source },
  });
  const texts: Record<string, string> = {
    silent: "美东空派：21KG起，48元/KG，时效15天",
    taxed: "美西快船：21KG起，9.5元/KG，不包税",
  };
  const reads: string[] = [];
  let release = () => {};
  invoke.mockImplementation(async (command, args) => {
    if (command === "list_ops_rates")
      return {
        ...empty,
        entries: [
          quote("lost", { id: "lost" }),
          quote("first", { id: "silent" }),
          quote("second", { id: "silent" }),
          quote("stated", { id: "taxed" }),
          quote("table", { id: "sheet", tool: "xlsx" }),
          { ...active, source: { ...active.source, id: "confirmed" } },
        ],
      };
    reads.push(args.sourceId);
    if (args.sourceId === "lost") throw { code: "source_missing" };
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    return { ...original, text: texts[args.sourceId] };
  });
  const user = mount();
  const row = (name: RegExp) => screen.getByRole("row", { name });
  const hint = "原文没写是否包税，请核对";
  await user.click(await screen.findByRole("button", { name: /待确认/ }));
  // 同一份原件只读一次，前一份读完再读下一份，读不出来的跳过。
  await waitFor(() => expect(reads).toEqual(["lost", "silent"]));
  expect(screen.queryByText(hint)).toBeNull();
  release();
  await waitFor(() => expect(reads).toEqual(["lost", "silent", "taxed"]));
  release();
  expect(row(/first/)).toHaveTextContent("包税 " + hint);
  expect(row(/second/)).toHaveTextContent(hint);
  for (const name of [/lost/, /stated/, /table/])
    expect(row(name)).not.toHaveTextContent(hint);
});

it.each([
  ["a draft whose original never mentions tax", entry, "21KG起，48元/KG", true],
  ["a draft whose original states it", entry, "21KG起，48元/KG，DDU", false],
  ["a draft whose original has no text", entry, null, false],
  ["a confirmed quote", active, "21KG起，48元/KG", false],
])("reads the tax terms in the details of %s", async (_, row, text, marked) => {
  invoke.mockImplementation(async (command) =>
    command === "list_ops_rates"
      ? { ...empty, entries: [row] }
      : { ...original, text },
  );
  const user = mount();
  await screen.findByText(empty.today + " · 仅本机");
  if (row === entry) await user.click(button(/待确认/));
  await user.click(button(/核对报价|查看详情/));
  await waitFor(() => expect(screen.queryByText(/正在校验/)).toBeNull());
  expect(screen.getByText(/小李 · 淡旺季通用/)).toHaveTextContent(
    marked ? /包税 原文没写是否包税，请核对$/ : /包税$/,
  );
  expect(screen.queryAllByText(/原文没写/)).toHaveLength(marked ? 1 : 0);
});

it("names the built-in agent as the one who entered a quote", async () => {
  const quote = (id: string, enteredBy: string) => ({
    ...active,
    id,
    source: { ...active.source, enteredBy },
  });
  invoke.mockImplementation(async (command) =>
    command === "list_ops_rates"
      ? {
          ...empty,
          entries: [quote("q1", "agent:01a2"), quote("q2", "agent:qa")],
        }
      : original,
  );
  const user = mount();
  const inspect = async (index: number) => {
    await user.click(
      (await screen.findAllByRole("button", { name: "查看详情" }))[index],
    );
    await screen.findByText(original.text);
  };
  await inspect(0);
  expect(await screen.findByText(/文字 · 内置 Agent 录入 · /)).toBeVisible();
  await user.click(button("返回费率库"));
  await inspect(1);
  expect(screen.getByText(/文字 · Agent qa 录入 · /)).toBeVisible();
  // 接入列表读不出来时仍显示编号。
  await user.click(button("返回费率库"));
  vi.mocked(getAgentOverview).mockRejectedValue("接入库无法读取。");
  await inspect(0);
  expect(screen.getByText(/文字 · Agent 01a2 录入 · /)).toBeVisible();
});

it("saves corrections against the pending revision without replacing the source", async () => {
  invoke
    .mockResolvedValueOnce({ ...empty, entries: [entry], access: "member" })
    .mockResolvedValueOnce(original)
    .mockResolvedValueOnce(original)
    .mockResolvedValueOnce(original)
    .mockRejectedValueOnce({ code: "rate_changed", message: "记录已变更" });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: /待确认/ }));
  await user.click(button("核对报价"));
  await user.click(button("修订草稿"));
  await user.clear(screen.getByLabelText("目的地"));
  await user.type(screen.getByLabelText("目的地"), "美东");
  await user.click(button("保存修订"));
  expect(await screen.findByRole("alert")).toHaveTextContent("记录已变更");
  expect(screen.getByLabelText("目的地")).toHaveValue("美东");
  expect(invoke).toHaveBeenCalledWith("revise_ops_rate", {
    revision: { id: entry.id, version: entry.version },
    draft: {
      ...entry.draft,
      detail: { ...entry.draft.detail, destination: "美东" },
    },
  });
  expect(screen.queryByLabelText("报价文件")).toBeNull();
});
