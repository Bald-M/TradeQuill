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
import {
  UnsavedChangesProvider,
  useGuardedNavigation,
  useNavigationSaving,
} from "@/components/ui/unsaved-changes";
import {
  getModelUsage,
  saveModelPolicy,
  saveModelPrice,
  type ModelPrice,
  type ModelUsage,
  type ModelUsageRow,
} from "@/lib/model-usage";
import { chooseSelectOption } from "@/test/select";
import { ModelUsageCard } from "./ModelUsageCard";

vi.mock("@/lib/model-usage", () => ({
  getModelUsage: vi.fn(),
  saveModelPolicy: vi.fn(),
  saveModelPrice: vi.fn(),
}));

const empty: ModelUsage = {
  policy: { monthlyCap: null, revision: 1 },
  month: "2026-12",
  used: "0",
  pending: "0",
  remaining: null,
  shortfall: null,
  unknownCount: 0,
  unpricedCount: 0,
  byModel: [],
  prices: [],
};
const price: ModelPrice = {
  id: "p1",
  version: 1,
  provider: "deepseek",
  model: "sample-a",
  input: "0.5",
  output: "1.25",
  effectiveFrom: "2026-12-01",
  effectiveTo: null,
  status: "active",
};
const used: ModelUsage = {
  ...empty,
  policy: { monthlyCap: "5", revision: 4 },
  used: "0.0123",
  pending: "0.004",
  remaining: "4.9837",
  unknownCount: 1,
  unpricedCount: 2,
  byModel: [
    {
      provider: "deepseek",
      model: "sample-a",
      requests: 3,
      inputTokens: 1200,
      outputTokens: 800,
      missingUsageCount: 1,
      used: "0.0123",
      unknownCount: 1,
      unpricedCount: 0,
    },
    {
      provider: "anthropic",
      model: "sample-b",
      requests: 2,
      inputTokens: 40,
      outputTokens: 6,
      missingUsageCount: 0,
      used: "0",
      unknownCount: 0,
      unpricedCount: 2,
    },
  ],
  prices: [
    price,
    {
      ...price,
      id: "p0",
      input: "0.4",
      output: "1",
      effectiveFrom: "2026-10-01",
      effectiveTo: "2026-12-01",
      status: "expired",
    },
  ],
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** 带未保存保护的页面，返回离开动作。 */
function renderWithLeave() {
  const leave = vi.fn();
  function Leave() {
    const guard = useGuardedNavigation();
    return (
      <button aria-busy={useNavigationSaving()} onClick={() => guard(leave)}>
        离开
      </button>
    );
  }
  render(
    <UnsavedChangesProvider>
      <ModelUsageCard />
      <Leave />
    </UnsavedChangesProvider>,
  );
  return leave;
}

beforeEach(() => {
  vi.mocked(getModelUsage).mockResolvedValue(empty);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("shows loading, then a failure with retry, then an empty month", async () => {
  const first = deferred<ModelUsage>();
  vi.mocked(getModelUsage).mockReturnValueOnce(first.promise);
  render(<ModelUsageCard />);
  expect(screen.getByRole("status")).toHaveTextContent("正在读取模型用量");
  await act(async () =>
    first.reject({
      code: "MODEL_USAGE_UNAVAILABLE",
      message: "暂时读不到用量。",
    }),
  );
  expect(screen.getByRole("alert")).toHaveTextContent("暂时读不到用量。");
  await userEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText("本月还没有计费的模型请求。")).toBeVisible();
  expect(screen.getByText(/还没有填写单价/)).toBeVisible();
  expect(screen.getByText(/未设上限/)).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText(/同一日期重填会更正原来那条/)).toBeVisible();
  // 平台不带价格表，界面也不能暗示有默认值。
  expect(screen.getByLabelText("输入单价")).toHaveValue("");
  expect(screen.getByLabelText("输出单价")).toHaveValue("");
});

it("shows usage by model and never shows an unknown cost as zero", async () => {
  vi.mocked(getModelUsage).mockResolvedValue(used);
  render(<ModelUsageCard />);
  const summary = await screen.findByRole("region", {
    name: "本月用量 · 2026-12",
  });
  expect(summary).toHaveTextContent("估算已用 $0.0123");
  expect(summary).toHaveTextContent("剩余 $4.9837");
  expect(summary).toHaveTextContent(/预留 \$0.004.*已从剩余额度扣除/);
  expect(summary).toHaveTextContent(/1 次请求待核实/);
  expect(summary).toHaveTextContent(/2 次请求费用未知（未填单价）/);
  const [priced, unpriced] = within(summary).getAllByRole("listitem");
  expect(priced).toHaveTextContent("DeepSeek · sample-a");
  expect(priced).toHaveTextContent(
    "3 次 · 输入 1,200 · 输出 800 tokens（其中 1 次没有收到完整用量） · 估算 $0.0123 · 1 次待核实",
  );
  expect(unpriced).toHaveTextContent("Claude（Anthropic） · sample-b");
  expect(unpriced).toHaveTextContent(
    "2 次 · 输入 40 · 输出 6 tokens · 费用未知（未填单价）",
  );
  expect(unpriced).not.toHaveTextContent("$0");
  expect(screen.getByText(/按你填写的单价估算.*以厂商账单为准/)).toBeVisible();
});

it("shows usage that has not arrived as unknown or unsettled, never as zero", async () => {
  const silent = {
    ...used.byModel[0],
    requests: 1,
    inputTokens: null,
    outputTokens: null,
    used: "0",
  };
  const running = { missingUsageCount: 0, unknownCount: 0 };
  // 没有单价的请求不计入待核实，仍要说明有没有收到用量。
  const unpriced = { unknownCount: 0, unpricedCount: 1 };
  const rows: [Partial<ModelUsageRow>, string][] = [
    [{}, "1 次 · 用量未知 · 1 次待核实"],
    // 一项都没有收到时，不再重复说明缺了几次。
    [
      { requests: 2, missingUsageCount: 2, unknownCount: 2 },
      "2 次 · 用量未知 · 2 次待核实",
    ],
    [running, "1 次 · 用量未知 · 费用待结算"],
    [unpriced, "1 次 · 用量未知 · 费用未知（未填单价）"],
    // Claude 的回复中途停止：先收到输入，没有收到输出。
    [
      { ...unpriced, inputTokens: 1234 },
      "1 次 · 输入 1,234 tokens · 输出未知 · 费用未知（未填单价）",
    ],
    [{ outputTokens: 5 }, "1 次 · 输入未知 · 输出 5 tokens · 1 次待核实"],
    [
      {
        requests: 3,
        inputTokens: 2468,
        missingUsageCount: 3,
        unknownCount: 0,
        unpricedCount: 3,
      },
      "3 次 · 输入 2,468 tokens · 输出未知（其中 3 次没有收到完整用量） · 费用未知（未填单价）",
    ],
  ];
  vi.mocked(getModelUsage).mockResolvedValue({
    ...used,
    byModel: rows.map(([row], i) => ({ ...silent, model: `m${i}`, ...row })),
  });
  render(<ModelUsageCard />);
  const items = await screen.findAllByRole("listitem");
  expect(items).toHaveLength(rows.length);
  rows.forEach(([, text], i) => {
    expect(items[i]).toHaveTextContent(`m${i}${text}`);
    expect(items[i]).not.toHaveTextContent(/(输入|输出) 0/);
  });
});

it("warns when the cap is used up or cannot cover another message", async () => {
  const shortfall = {
    provider: "deepseek" as const,
    model: "sample-a",
    minimum: "0.0082",
  };
  vi.mocked(getModelUsage).mockResolvedValueOnce({
    ...used,
    used: "4.999",
    pending: "0.001",
    remaining: "0",
    shortfall,
  });
  render(<ModelUsageCard />);
  // 用完时只说已达上限，不重复提示。
  expect(await screen.findByRole("alert")).toHaveTextContent(
    /已达每月上限.*不再发送/,
  );
  vi.mocked(getModelUsage).mockResolvedValueOnce({
    ...used,
    remaining: "0.008",
    shortfall,
  });
  await userEvent.click(screen.getByRole("button", { name: "刷新用量" }));
  await waitFor(() =>
    expect(screen.getByRole("alert")).toHaveTextContent(
      /^剩余额度不够用 DeepSeek · sample-a 再发一次对话或 AI 生成，发送前至少要预留 \$0\.0082。请核对用量，或调高上限。$/,
    ),
  );
});

it("keeps a cap draft when saving fails and blocks it after the cap changed elsewhere", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValue(used);
  vi.mocked(saveModelPolicy).mockRejectedValueOnce({
    code: "MODEL_POLICY_CHANGED",
    message: "上限已在其他窗口变更，请刷新后重试。",
  });
  render(<ModelUsageCard />);
  const cap = await screen.findByLabelText("每月上限（美元）");
  expect(cap).toHaveValue("5");
  await user.clear(cap);
  await user.type(cap, "8.5");
  const save = screen.getByRole("button", { name: "保存上限" });
  await user.click(save);
  expect(saveModelPolicy).toHaveBeenCalledExactlyOnceWith({
    monthlyCap: "8.5",
    revision: 4,
  });
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "上限已在其他窗口变更",
  );
  expect(cap).toHaveValue("8.5");

  vi.mocked(getModelUsage).mockResolvedValue({
    ...used,
    policy: { monthlyCap: "6", revision: 5 },
  });
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  // 已经刷新过，只留下一步该做什么，不再提示「请刷新后重试」。
  expect(await screen.findByText(/请取消修改后按最新上限重填/)).toBeVisible();
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  expect(cap).toHaveValue("8.5");
  await user.click(save);
  expect(saveModelPolicy).toHaveBeenCalledOnce();
  await user.click(screen.getByRole("button", { name: "取消修改" }));
  expect(cap).toHaveValue("6");
  expect(cap).toHaveFocus();
});

it("removes the cap with an empty field and refuses amounts that are not positive", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValue(used);
  vi.mocked(saveModelPolicy).mockResolvedValue({
    ...used,
    policy: { monthlyCap: null, revision: 5 },
    remaining: null,
  });
  render(<ModelUsageCard />);
  const cap = await screen.findByLabelText("每月上限（美元）");
  const save = screen.getByRole("button", { name: "保存上限" });
  for (const text of ["0", "-1", "abc", "1.0000001"]) {
    await user.clear(cap);
    await user.type(cap, text);
    await user.click(save);
    expect(screen.getByRole("alert")).toHaveTextContent(/大于 0/);
    expect(cap).toHaveAttribute("aria-invalid", "true");
  }
  expect(saveModelPolicy).not.toHaveBeenCalled();
  await user.clear(cap);
  await user.keyboard("{Enter}");
  expect(saveModelPolicy).toHaveBeenCalledExactlyOnceWith({
    monthlyCap: null,
    revision: 4,
  });
  expect(await screen.findByText("已取消每月上限。")).toBeVisible();
  // 没有上限就没有剩余额度可扣。
  expect(screen.getByText(/预留 \$0.004/)).not.toHaveTextContent("剩余额度");
  expect(screen.getByText(/未设上限/)).toBeVisible();
});

it("fills the price form from an unpriced model and records the new price", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValue(used);
  vi.mocked(saveModelPrice).mockResolvedValue({
    ...used,
    prices: [
      ...used.prices,
      {
        ...price,
        id: "p2",
        provider: "anthropic",
        model: "sample-b",
        input: "3",
        output: "15",
        effectiveFrom: "2026-12-10",
      },
    ],
  });
  render(<ModelUsageCard />);
  await user.click(
    await screen.findByRole("button", { name: "为 sample-b 填写单价" }),
  );
  // 已有单价的模型不再提示填写。
  expect(screen.queryByRole("button", { name: /为 sample-a/ })).toBeNull();
  expect(screen.getByLabelText("输入单价")).toHaveFocus();
  expect(screen.getByRole("combobox", { name: "模型服务" })).toHaveTextContent(
    "Claude（Anthropic）",
  );
  expect(screen.getByLabelText("模型 ID")).toHaveValue("sample-b");
  await user.keyboard("3");
  await user.type(screen.getByLabelText("输出单价"), "15");
  const from = screen.getByRole("textbox", { name: "生效日期" });
  await user.clear(from);
  await user.type(from, "2026-12-10");
  await user.click(screen.getByRole("button", { name: "保存单价" }));
  expect(saveModelPrice).toHaveBeenCalledExactlyOnceWith({
    provider: "anthropic",
    model: "sample-b",
    input: "3",
    output: "15",
    effectiveFrom: "2026-12-10",
  });
  expect(
    await screen.findByText("sample-b 自 2026-12-10 起的单价已保存。"),
  ).toBeVisible();
  expect(screen.getByLabelText("输入单价")).toHaveValue("");
  const table = screen.getByRole("table", { name: "当前单价" });
  expect(
    within(table).getByRole("row", { name: /sample-b.*3.*15.*2026-12-10/ }),
  ).toBeVisible();
});

it("shows the current price and keeps earlier versions in the history", async () => {
  vi.mocked(getModelUsage).mockResolvedValue({
    ...used,
    prices: [
      { ...price, id: "p3", input: "0.6", effectiveFrom: "2027-01-01" },
      ...used.prices,
    ].map((item) =>
      item.id === "p3" ? { ...item, status: "upcoming" as const } : item,
    ),
  });
  render(<ModelUsageCard />);
  const current = await screen.findByRole("table", { name: "当前单价" });
  expect(within(current).getAllByRole("row")).toHaveLength(2);
  expect(current).toHaveTextContent("0.5");
  expect(current).toHaveTextContent("2026-12-01 起");
  await userEvent.click(screen.getByText("历史与未生效单价（2）"));
  const history = screen.getByRole("table", { name: "历史与未生效单价" });
  expect(
    within(history).getByRole("row", { name: /0\.6.*2027-01-01 起.*未生效/ }),
  ).toBeVisible();
  expect(
    within(history).getByRole("row", {
      name: /0\.4.*2026-10-01 至 2026-12-01（不含结束日）.*已结束/,
    }),
  ).toBeVisible();
});

it("marks each wrong price field, moves focus there and keeps the form after a failed save", async () => {
  const user = userEvent.setup();
  vi.mocked(saveModelPrice).mockRejectedValueOnce({
    code: "MODEL_PRICE_INVALID",
    message: "该模型从 2026-12-05 起已有单价。",
  });
  render(<ModelUsageCard />);
  const save = await screen.findByRole("button", { name: "保存单价" });
  const model = screen.getByLabelText("模型 ID");
  const input = screen.getByLabelText("输入单价");
  const output = screen.getByLabelText("输出单价");
  const from = screen.getByRole("textbox", { name: "生效日期" });
  await chooseSelectOption("模型服务", "ChatGPT（OpenAI）");
  await user.type(output, "0");
  await user.clear(from);
  // 还没保存时不提前报错。
  for (const field of [model, input, output, from]) expect(field).toBeValid();
  await user.click(save);
  // 一次标出全部问题，焦点到第一处。
  expect(model).toHaveFocus();
  expect(model).toHaveAccessibleDescription("请填写模型 ID。");
  expect(input).toHaveAccessibleDescription(/^输入单价须为大于 0 的数字/);
  expect(output).toHaveAccessibleDescription(/^输出单价须为大于 0 的数字/);
  expect(from).toHaveAccessibleDescription(/请填写有效的生效日期/);
  for (const field of [model, input, output, from]) expect(field).toBeInvalid();

  await user.keyboard(" sample-c ");
  await user.type(input, "2");
  await user.type(from, "2026-12-10");
  for (const field of [model, input, from]) expect(field).toBeValid();
  await user.click(save);
  expect(output).toHaveFocus();
  expect(output).toBeInvalid();
  expect(screen.queryByText(/输入单价须/)).toBeNull();
  expect(saveModelPrice).not.toHaveBeenCalled();
  await user.clear(output);
  await user.type(output, "8");
  expect(output).toBeValid();
  await user.click(save);
  expect(await screen.findByText(/已有单价/)).toBeVisible();
  expect(saveModelPrice).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({
      provider: "openai",
      model: "sample-c",
      input: "2",
      output: "8",
      effectiveFrom: "2026-12-10",
    }),
  );
  expect(output).toHaveValue("8");
});

it("keeps the last usage when a refresh fails and disables saving", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValueOnce(used).mockRejectedValueOnce({
    code: "MODEL_USAGE_UNAVAILABLE",
    message: "数据库正忙。",
  });
  render(<ModelUsageCard />);
  await user.type(await screen.findByLabelText("每月上限（美元）"), "0");
  await user.click(
    screen.getByRole("button", { name: "为 sample-b 填写单价" }),
  );
  await user.keyboard("3");
  await user.type(screen.getByLabelText("输出单价"), "15");
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "刷新失败：数据库正忙。以下为上次读取结果。",
  );
  expect(screen.getByText(/估算已用 \$0.0123/)).toBeVisible();
  expect(screen.getByLabelText("每月上限（美元）")).toHaveValue("50");
  await user.click(screen.getByRole("button", { name: "保存上限" }));
  await user.click(screen.getByRole("button", { name: "保存单价" }));
  expect(saveModelPolicy).not.toHaveBeenCalled();
  expect(saveModelPrice).not.toHaveBeenCalled();
});

it("keeps focus, sends once and ignores an older read while saving the cap", async () => {
  const user = userEvent.setup();
  const read = deferred<ModelUsage>();
  const write = deferred<ModelUsage>();
  vi.mocked(getModelUsage)
    .mockResolvedValueOnce(used)
    .mockReturnValueOnce(read.promise);
  vi.mocked(saveModelPolicy).mockReturnValueOnce(write.promise);
  render(<ModelUsageCard />);
  await user.type(await screen.findByLabelText("每月上限（美元）"), "0");
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  const save = screen.getByRole("button", { name: "保存上限" });
  save.focus();
  await user.keyboard("{Enter}");
  expect(save).toHaveTextContent("正在保存");
  expect(save).toHaveAttribute("aria-disabled", "true");
  expect(save).not.toBeDisabled();
  await user.keyboard("{Enter}");
  expect(saveModelPolicy).toHaveBeenCalledOnce();
  await act(async () =>
    write.resolve({ ...used, policy: { monthlyCap: "50", revision: 5 } }),
  );
  await act(async () => read.resolve(used));
  expect(screen.getByLabelText("每月上限（美元）")).toHaveValue("50");
  expect(screen.getByText("每月上限已保存。")).toBeVisible();
  expect(save).toHaveFocus();
});

it("rereads usage every ten seconds without touching a draft", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
  vi.mocked(getModelUsage).mockResolvedValueOnce(used);
  render(<ModelUsageCard />);
  await user.type(await screen.findByLabelText("输入单价"), "7");
  vi.mocked(getModelUsage).mockResolvedValue({ ...used, used: "0.5" });
  await act(async () => vi.advanceTimersByTimeAsync(10000));
  expect(screen.getByText(/估算已用 \$0.5/)).toBeVisible();
  expect(screen.getByLabelText("输入单价")).toHaveValue("7");
});

it("asks before leaving and saves both drafts on request", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValue(used);
  vi.mocked(saveModelPolicy).mockResolvedValue({
    ...used,
    policy: { monthlyCap: "50", revision: 5 },
  });
  vi.mocked(saveModelPrice).mockResolvedValue(used);
  const leave = renderWithLeave();
  await user.type(await screen.findByLabelText("每月上限（美元）"), "0");
  await user.click(
    screen.getByRole("button", { name: "为 sample-b 填写单价" }),
  );
  await user.keyboard("3");
  await user.type(screen.getByLabelText("输出单价"), "15");
  await user.click(screen.getByRole("button", { name: "离开" }));
  expect(leave).not.toHaveBeenCalled();
  await user.click(await screen.findByRole("button", { name: "保存后离开" }));
  await waitFor(() => expect(leave).toHaveBeenCalledOnce());
  expect(saveModelPolicy).toHaveBeenCalledOnce();
  expect(saveModelPrice).toHaveBeenCalledOnce();
});

it("does not save from the leave dialog after a failed refresh", async () => {
  const user = userEvent.setup();
  vi.mocked(getModelUsage).mockResolvedValueOnce(used).mockRejectedValue({
    code: "MODEL_USAGE_UNAVAILABLE",
    message: "数据库正忙。",
  });
  vi.mocked(saveModelPolicy).mockResolvedValue(used);
  vi.mocked(saveModelPrice).mockResolvedValue(used);
  const leave = renderWithLeave();
  const leaveAndSave = async () => {
    await user.click(screen.getByRole("button", { name: "离开" }));
    await user.click(await screen.findByRole("button", { name: "保存后离开" }));
    // 对话框关闭后隔一帧才尝试保存，等这次尝试结束再继续操作。
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "离开" })).toHaveAttribute(
        "aria-busy",
        "false",
      ),
    );
  };
  const cap = await screen.findByLabelText("每月上限（美元）");
  await user.type(cap, "0");
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  expect(await screen.findByText(/刷新失败/)).toBeVisible();
  await leaveAndSave();
  expect(cap).toHaveValue("50");
  await user.click(screen.getByRole("button", { name: "取消修改" }));
  await user.click(
    screen.getByRole("button", { name: "为 sample-b 填写单价" }),
  );
  await user.keyboard("3");
  await user.type(screen.getByLabelText("输出单价"), "15");
  await leaveAndSave();
  expect(screen.getByLabelText("输出单价")).toHaveValue("15");
  expect(saveModelPolicy).not.toHaveBeenCalled();
  expect(saveModelPrice).not.toHaveBeenCalled();
  expect(leave).not.toHaveBeenCalled();
});
