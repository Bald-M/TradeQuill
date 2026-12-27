// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import type { RateEntry, RateLibraryData } from "@/lib/logistics-rates";
import { chooseSelectOption } from "@/test/select";
import { RateLibrary } from "./RateLibrary";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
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
  render(
    <UnsavedChangesProvider>
      <RateLibrary />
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
  await user.type(screen.getByLabelText("报价原文"), source);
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

it.each(["member", "unavailable"])(
  "lets %s inspect an original but hides the publishing action",
  async (access) => {
    invoke
      .mockResolvedValueOnce({ ...empty, access, entries: [entry] })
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
    .mockRejectedValueOnce({ code: "source_missing", message: "无法读取原件" })
    .mockResolvedValueOnce(original)
    .mockRejectedValueOnce({ code: "rate_overlap", message: "生效期重叠" })
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce({ ...lib, entries: [active] });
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
  await user.click(button("保存到待确认"));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("submit_ops_rates", {
      original: { kind: "file", token: "preview", mapping },
      drafts: [
        expect.objectContaining({
          detail: { ...entry.draft.detail, contact: "" },
        }),
      ],
    }),
  );
  expect(invoke).toHaveBeenCalledWith("release_ops_rate_file", {
    token: "preview",
  });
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
        quote: { ...freight.quote, bands: [{ from: "0", rate: "10.10" }] },
      },
    },
  };
  invoke
    .mockResolvedValueOnce({ ...empty, entries: [active, older, other, entry] })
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

it("saves corrections against the pending revision without replacing the source", async () => {
  invoke
    .mockResolvedValueOnce({ ...empty, entries: [entry], access: "member" })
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
