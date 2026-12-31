// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  getModelUsage,
  listModelRequests,
  type ModelRequest,
  type ModelRequestPage,
  type ModelUsage,
} from "@/lib/model-usage";
import { ModelUsageCard } from "./ModelUsageCard";

vi.mock("@/lib/model-usage", () => ({
  getModelUsage: vi.fn(),
  listModelRequests: vi.fn(),
  saveModelPolicy: vi.fn(),
  saveModelPrice: vi.fn(),
}));

const usage: ModelUsage = {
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
const request: ModelRequest = {
  id: "r1",
  // 由本机时间换算成 UTC，断言不依赖运行测试的时区。
  startedAt: new Date(2026, 11, 10, 9, 5, 7).toISOString(),
  purpose: "chat",
  provider: "deepseek",
  model: "sample-a",
  reportedModel: "sample-a",
  inputTokens: 1200,
  outputTokens: 800,
  estimatedUsd: "0.009",
  costUsd: "0.0021",
  status: "settled",
};
const pageOf = (
  page: number,
  total: number,
  ...entries: ModelRequest[]
): ModelRequestPage => ({ entries, total, page, pageSize: 20 });
/** 第 `page` 页只放一条，用模型名区分是哪一页。 */
const marked = (page: number) =>
  pageOf(page, 41, { ...request, id: `p${page}`, model: `page-${page}` });

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** 打开卡片里的「最近调用」，返回这一块的查询。 */
async function openRecent() {
  const user = userEvent.setup();
  render(<ModelUsageCard />);
  const summary = await screen.findByText("最近调用");
  expect(listModelRequests).not.toHaveBeenCalled();
  await user.click(summary);
  return { user, recent: within(summary.closest("details")!) };
}

beforeEach(() => {
  // 每次刷新都是新对象，与真实接口一致。
  vi.mocked(getModelUsage).mockImplementation(async () => ({ ...usage }));
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("reads recent calls only while expanded", async () => {
  const first = deferred<ModelRequestPage>();
  vi.mocked(listModelRequests).mockReturnValueOnce(first.promise);
  const { user, recent } = await openRecent();
  expect(await recent.findByRole("status")).toHaveTextContent(
    "正在读取最近调用",
  );
  expect(listModelRequests).toHaveBeenCalledExactlyOnceWith(1);
  await act(async () => first.resolve(pageOf(1, 0)));
  expect(recent.getByText("还没有模型请求。")).toBeVisible();
  expect(recent.queryByRole("status")).toBeNull();
  expect(recent.queryByRole("button")).toBeNull();

  await user.click(recent.getByText("最近调用"));
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  expect(listModelRequests).toHaveBeenCalledOnce();
});

it("lists the time, purpose, model, tokens and cost of each call", async () => {
  vi.mocked(listModelRequests).mockResolvedValue(
    pageOf(
      1,
      7,
      request,
      {
        ...request,
        id: "unpriced",
        purpose: "generation",
        provider: "anthropic",
        reportedModel: "sample-a-1210",
        estimatedUsd: null,
        costUsd: null,
      },
      {
        ...request,
        id: "silent",
        purpose: "test",
        reportedModel: null,
        inputTokens: null,
        outputTokens: null,
        costUsd: null,
        status: "unknown",
      },
      {
        ...request,
        id: "partial",
        inputTokens: 20,
        outputTokens: null,
        costUsd: null,
        status: "unknown",
      },
      {
        ...request,
        id: "silent-unpriced",
        inputTokens: null,
        outputTokens: null,
        estimatedUsd: null,
        costUsd: null,
        status: "unknown",
      },
      {
        ...request,
        id: "running",
        purpose: "task",
        reportedModel: null,
        inputTokens: null,
        outputTokens: null,
        costUsd: null,
        status: "pending",
      },
      {
        ...request,
        id: "refused",
        purpose: "quote",
        reportedModel: null,
        inputTokens: null,
        outputTokens: null,
        costUsd: null,
        status: "released",
      },
    ),
  );
  const { recent } = await openRecent();
  const list = await recent.findByRole("list", { name: "最近调用" });
  const rows = within(list).getAllByRole("listitem");
  const expected = [
    ["对话", "DeepSeek · sample-a", "输入 1,200 · 输出 800", "估算 $0.0021"],
    [
      "内容生成",
      "Claude（Anthropic） · sample-a（服务返回 sample-a-1210）",
      "输入 1,200 · 输出 800",
      "费用未知（未填单价）",
    ],
    ["连接测试", "DeepSeek", "用量未知", "待核实，暂按 $0.009 计入"],
    [
      "对话",
      "DeepSeek",
      "输入 20 tokens · 输出未知",
      "待核实，暂按 $0.009 计入",
    ],
    ["对话", "DeepSeek", "用量未知", "费用未知（未填单价）"],
    ["后台任务", "DeepSeek", "用量未知", "进行中"],
    [
      "报价识别",
      "DeepSeek",
      "用量未知",
      "未计费：没有连上服务，或被服务商拒绝",
    ],
  ];
  expect(rows).toHaveLength(expected.length);
  expected.forEach((texts, index) => {
    for (const text of ["2026/12/10 09:05:07", ...texts])
      expect(rows[index]).toHaveTextContent(text);
    // 未知的用量和费用都不写成 0。
    expect(rows[index]).not.toHaveTextContent(/\$0(?!\.)|(输入|输出) 0/);
  });
  // 返回的模型与所选相同或没有返回时不重复写。
  for (const index of [0, 2])
    expect(rows[index]).not.toHaveTextContent("服务返回");
  // 进行中和未计费的请求不显示金额。
  for (const index of [5, 6]) expect(rows[index]).not.toHaveTextContent("$");
});

it("does not call the month empty when every request was refused", async () => {
  const refused: ModelRequest = {
    ...request,
    inputTokens: null,
    outputTokens: null,
    costUsd: null,
    status: "released",
  };
  vi.mocked(listModelRequests).mockResolvedValue(
    pageOf(1, 2, refused, { ...refused, id: "r2" }),
  );
  const { recent } = await openRecent();
  expect(await recent.findAllByText(/^未计费：/)).toHaveLength(2);
  expect(screen.getByText("本月还没有计费的模型请求。")).toBeVisible();
});

it("offers a retry when the first read fails", async () => {
  vi.mocked(listModelRequests).mockRejectedValueOnce({
    code: "MODEL_USAGE_UNAVAILABLE",
    message: "模型用量记录暂不可用，请稍后重试。",
  });
  const { user, recent } = await openRecent();
  expect(await recent.findByRole("alert")).toHaveTextContent(
    /^模型用量记录暂不可用，请稍后重试。$/,
  );
  expect(recent.queryByRole("list")).toBeNull();
  vi.mocked(listModelRequests).mockResolvedValue(pageOf(1, 1, request));
  await user.click(recent.getByRole("button", { name: "重试" }));
  expect(await recent.findByRole("listitem")).toHaveTextContent("sample-a");
  expect(recent.queryByRole("alert")).toBeNull();
  // 只有一页时不显示翻页。
  expect(recent.queryByRole("button")).toBeNull();
});

it("follows the card's refresh and keeps the rows when it fails", async () => {
  vi.mocked(listModelRequests).mockResolvedValueOnce(
    pageOf(1, 1, { ...request, status: "pending", costUsd: null }),
  );
  const { user, recent } = await openRecent();
  expect(await recent.findByRole("listitem")).toHaveTextContent("进行中");

  vi.mocked(listModelRequests).mockRejectedValueOnce("暂时读不到。");
  const refresh = screen.getByRole("button", { name: "刷新用量" });
  await user.click(refresh);
  expect(await recent.findByRole("alert")).toHaveTextContent(
    "刷新失败：暂时读不到。以下为上次读取结果。",
  );
  expect(recent.getByRole("listitem")).toHaveTextContent("进行中");

  vi.mocked(listModelRequests).mockResolvedValue(pageOf(1, 1, request));
  await user.click(refresh);
  expect(await recent.findByText("估算 $0.0021")).toBeVisible();
  expect(recent.queryByRole("alert")).toBeNull();
});

it("turns pages, stops at both ends and keeps the page when turning fails", async () => {
  vi.mocked(listModelRequests).mockImplementation(async (page) => marked(page));
  const { user, recent } = await openRecent();
  const previous = await recent.findByRole("button", { name: "上一页" });
  const next = recent.getByRole("button", { name: "下一页" });
  expect(recent.getByRole("status")).toHaveTextContent("第 1 页，共 3 页");
  // 翻页在列表上方：换到较短的一页时，按钮不会移出视线。
  expect(
    next.compareDocumentPosition(recent.getByRole("list")) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  // 到头时只标记不可用，焦点不会从按钮上丢失。
  expect(previous).toHaveAttribute("aria-disabled", "true");
  await user.click(previous);
  expect(listModelRequests).toHaveBeenCalledOnce();

  await user.click(next);
  expect(await recent.findByText(/page-2/)).toBeVisible();
  expect(recent.queryByText(/page-1/)).toBeNull();
  expect(previous).toHaveAttribute("aria-disabled", "false");

  vi.mocked(listModelRequests).mockRejectedValueOnce("暂时读不到。");
  await user.click(next);
  expect(await recent.findByRole("alert")).toHaveTextContent(
    "第 3 页读取失败：暂时读不到。以下为上次读取结果。",
  );
  expect(recent.getByText(/page-2/)).toBeVisible();
  expect(recent.getByRole("status")).toHaveTextContent("第 2 页，共 3 页");
  await user.click(recent.getByRole("button", { name: "重试" }));
  expect(await recent.findByText(/page-3/)).toBeVisible();
  expect(recent.queryByRole("alert")).toBeNull();
  expect(next).toHaveAttribute("aria-disabled", "true");
  await user.click(next);
  expect(listModelRequests).toHaveBeenLastCalledWith(3);

  // 卡片刷新时仍读取正在看的这一页。
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  expect(listModelRequests).toHaveBeenLastCalledWith(3);
});

it("says which page is loading and ignores an earlier page that arrives late", async () => {
  vi.mocked(listModelRequests).mockResolvedValueOnce(marked(1));
  const { user, recent } = await openRecent();
  const next = await recent.findByRole("button", { name: "下一页" });
  const slow = deferred<ModelRequestPage>();
  vi.mocked(listModelRequests).mockReturnValueOnce(slow.promise);
  await user.click(next);
  expect(recent.getByRole("status")).toHaveTextContent("正在读取第 2 页");
  expect(recent.getByText(/page-1/)).toBeVisible();
  expect(next).toHaveAttribute("aria-disabled", "true");

  // 等待期间卡片刷新，重新读取第 2 页；先前那次的结果作废。
  const fresh = deferred<ModelRequestPage>();
  vi.mocked(listModelRequests).mockReturnValueOnce(fresh.promise);
  await user.click(screen.getByRole("button", { name: "刷新用量" }));
  expect(listModelRequests).toHaveBeenLastCalledWith(2);
  await act(async () => slow.resolve(marked(9)));
  expect(recent.queryByText(/page-9/)).toBeNull();
  await act(async () => fresh.resolve(marked(2)));
  expect(recent.getByText(/page-2/)).toBeVisible();
  expect(recent.getByRole("status")).toHaveTextContent("第 2 页，共 3 页");

  // 第 3 页读取失败后改翻第 1 页：先前的失败不算在还没读到的这一页上。
  vi.mocked(listModelRequests).mockRejectedValueOnce("暂时读不到。");
  await user.click(next);
  expect(await recent.findByRole("alert")).toHaveTextContent("第 3 页读取失败");
  const back = deferred<ModelRequestPage>();
  vi.mocked(listModelRequests).mockReturnValueOnce(back.promise);
  await user.click(recent.getByRole("button", { name: "上一页" }));
  expect(recent.queryByRole("alert")).toBeNull();
  expect(recent.getByRole("status")).toHaveTextContent("正在读取第 1 页");
  await act(async () => back.resolve(marked(1)));
  expect(recent.getByText(/page-1/)).toBeVisible();
});
