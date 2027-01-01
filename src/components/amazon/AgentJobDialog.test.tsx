// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AgentJob } from "@/lib/agent-jobs";
import { getAiStatus, type AiProvider, type AiStatus } from "@/lib/ai";
import {
  getModelUsage,
  type ModelPrice,
  type ModelUsage,
} from "@/lib/model-usage";
import { chooseSelectOption } from "@/test/select";
import { AgentJobDialog } from "./AgentJobDialog";

vi.mock("@/lib/ai", async (original) => ({
  ...(await original<typeof import("@/lib/ai")>()),
  getAiStatus: vi.fn(),
}));
vi.mock("@/lib/model-usage", () => ({ getModelUsage: vi.fn() }));

const ai = (overrides: Partial<AiStatus> = {}): AiStatus => ({
  settings: { enabled: true, provider: "deepseek", model: "sample-chat" },
  credentials: [
    { provider: "deepseek", stored: true, error: null },
    { provider: "openai", stored: false, error: null },
    { provider: "anthropic", stored: true, error: null },
  ],
  settingsError: null,
  testRunning: false,
  ...overrides,
});
const price = (
  provider: AiProvider,
  model: string,
  status: ModelPrice["status"] = "active",
): ModelPrice => ({
  id: `${provider}-${model}`,
  version: 1,
  provider,
  model,
  input: "1",
  output: "2",
  effectiveFrom: "2026-12-01",
  effectiveTo: null,
  status,
});
const usage = (overrides: Partial<ModelUsage> = {}): ModelUsage => ({
  policy: { monthlyCap: "20", revision: 1 },
  month: "2026-12",
  used: "3.5",
  pending: "0",
  remaining: "16.5",
  shortfall: null,
  unknownCount: 0,
  unpricedCount: 0,
  byModel: [],
  prices: [
    price("anthropic", "sample-large"),
    price("deepseek", "sample-chat"),
    price("deepseek", "sample-old", "expired"),
    price("deepseek", "sample-next", "upcoming"),
    price("openai", "sample-mini"),
  ],
  ...overrides,
});

const start = vi.fn<() => Promise<AgentJob>>();
const onStarted = vi.fn();
const onFailed = vi.fn();
const onOpenSettings = vi.fn();
const onClose = vi.fn();
const button = (name: string) => screen.getByRole("button", { name });

function show(props: { blocked?: string; unsaved?: string } = {}) {
  render(
    <AgentJobDialog
      title="示例"
      description="示例说明"
      blocked=""
      start={start}
      onStarted={onStarted}
      onFailed={onFailed}
      onOpenSettings={onOpenSettings}
      onClose={onClose}
      {...props}
    >
      {(vendor) => <p>将发送给 {vendor}</p>}
    </AgentJobDialog>,
  );
  return userEvent.setup();
}
async function ready(props?: Parameters<typeof show>[0]) {
  const user = show(props);
  await waitFor(() =>
    expect(screen.queryByText("正在读取模型和额度…")).toBeNull(),
  );
  return user;
}

beforeEach(() => {
  vi.mocked(getAiStatus).mockResolvedValue(ai());
  vi.mocked(getModelUsage).mockResolvedValue(usage());
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("waits for the model and budget with the focus on cancel", async () => {
  let answer: (value: ModelUsage) => void = () => undefined;
  vi.mocked(getModelUsage).mockReturnValue(
    new Promise((resolve) => (answer = resolve)),
  );
  show();
  expect(button("取消")).toHaveFocus();
  expect(screen.getByRole("status")).toHaveTextContent("正在读取模型和额度");
  expect(screen.getByText("将发送给 所选厂商")).toBeVisible();
  expect(button("开始")).toHaveAttribute("aria-disabled", "true");
  await act(async () => answer(usage({ pending: "0.5" })));
  expect(
    screen.getByText("本月剩余 $16.5 · 上限 $20 · 估算已用 $3.5 · 预留 $0.5"),
  ).toBeVisible();
  expect(screen.getByText("将发送给 DeepSeek")).toBeVisible();
  expect(button("开始")).toHaveAttribute("aria-disabled", "false");
  expect(button("取消")).toHaveFocus();
});

it("offers only models with a saved key and a price for today", async () => {
  const user = await ready();
  await user.click(screen.getByRole("combobox", { name: "厂商与模型" }));
  expect(
    screen.getAllByRole("option").map((option) => option.textContent),
  ).toEqual(["Claude（Anthropic） · sample-large", "DeepSeek · sample-chat"]);
});

it("starts once with the chosen model and cannot be closed meanwhile", async () => {
  const user = await ready();
  await chooseSelectOption("厂商与模型", "Claude（Anthropic） · sample-large");
  expect(screen.getByText("将发送给 Claude（Anthropic）")).toBeVisible();
  let answer: (value: AgentJob) => void = () => undefined;
  start.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await user.click(button("开始"));
  expect(start).toHaveBeenCalledExactlyOnceWith({
    provider: "anthropic",
    model: "sample-large",
  });
  await user.click(button("正在开始…"));
  await user.keyboard("{Escape}");
  await user.click(button("取消"));
  expect(start).toHaveBeenCalledTimes(1);
  expect(onClose).not.toHaveBeenCalled();
  const job = { id: "j1" } as AgentJob;
  await act(async () => answer(job));
  expect(onStarted).toHaveBeenCalledExactlyOnceWith(job);
});

it("falls back to a priced model when the usual one has no price today", async () => {
  vi.mocked(getAiStatus).mockResolvedValue(
    ai({
      settings: { enabled: true, provider: "deepseek", model: "sample-old" },
    }),
  );
  await ready();
  expect(
    screen.getByRole("combobox", { name: "厂商与模型" }),
  ).toHaveTextContent("Claude（Anthropic） · sample-large");
});

it.each<[string, Partial<AiStatus>, Partial<ModelUsage>, RegExp]>([
  [
    "everything",
    {
      settings: { enabled: false, provider: "deepseek", model: "" },
      credentials: [{ provider: "deepseek", stored: false, error: null }],
    },
    { policy: { monthlyCap: null, revision: 0 }, remaining: null },
    /还没有启用 AI 模型服务。还没有保存厂商的 API Key。还没有设置每月上限。/,
  ],
  [
    "a price for today",
    {},
    { prices: [price("deepseek", "sample-chat", "upcoming")] },
    /已保存密钥的厂商没有今天生效的单价。/,
  ],
  [
    "readable settings and keys",
    {
      settingsError: "设置文件无法读取。",
      credentials: [
        { provider: "deepseek", stored: false, error: "钥匙串不可用。" },
      ],
    },
    {},
    /设置文件无法读取。钥匙串不可用。/,
  ],
])("says what is missing before starting: %s", async (_name, ...parts) => {
  const [status, amounts, reason] = parts;
  vi.mocked(getAiStatus).mockResolvedValue(ai(status));
  vi.mocked(getModelUsage).mockResolvedValue(usage(amounts));
  const user = await ready();
  expect(button("开始")).toHaveAttribute("aria-disabled", "true");
  expect(button("开始")).toHaveAccessibleDescription(reason);
  await user.click(button("开始"));
  expect(start).not.toHaveBeenCalled();
  await user.click(button("去设置"));
  expect(onClose).toHaveBeenCalledTimes(1);
  await waitFor(() =>
    expect(onOpenSettings).toHaveBeenCalledExactlyOnceWith("settings"),
  );
});

it("shows an unset cap as unset, not as zero", async () => {
  vi.mocked(getModelUsage).mockResolvedValue(
    usage({ policy: { monthlyCap: null, revision: 0 }, remaining: null }),
  );
  await ready();
  expect(screen.getByText("每月上限：未设置")).toBeVisible();
  expect(screen.queryByText(/本月剩余/)).toBeNull();
});

it("retries reading the model and budget", async () => {
  vi.mocked(getModelUsage).mockRejectedValueOnce("读取模型用量失败，请重试。");
  const user = await ready();
  expect(screen.getByRole("alert")).toHaveTextContent(
    "读取模型和额度失败：读取模型用量失败，请重试。",
  );
  expect(button("开始")).toHaveAttribute("aria-disabled", "true");
  await user.click(button("重试"));
  expect(await screen.findByText(/本月剩余/)).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("waits for another run and says which one", async () => {
  const user = await ready({ blocked: "内置 Agent 正在识别报价。" });
  expect(button("开始")).toHaveAccessibleDescription(
    "内置 Agent 正在识别报价。一次只运行一个后台任务，结束后可以开始。",
  );
  await user.click(button("开始"));
  expect(start).not.toHaveBeenCalled();
});

it.each([
  ["AI_DISABLED", "settings"],
  ["KEY_MISSING", "settings"],
  ["AGENT_DISABLED", "ops-agents"],
  ["MODEL_CAP_REQUIRED", "settings"],
  ["MODEL_PRICE_MISSING", "settings"],
  ["MODEL_BUDGET_EXCEEDED", "settings"],
  ["SOURCE_NOT_ENABLED", "ops-agents"],
])("shows the reason and where to fix %s", async (code, page) => {
  start.mockRejectedValue({ code, message: `示例原因 ${code}。` });
  const user = await ready({ unsaved: "离开后不保留。" });
  await user.click(button("开始"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    `没有开始：示例原因 ${code}。`,
  );
  expect(screen.getByText("离开后不保留。")).toBeVisible();
  expect(onFailed).toHaveBeenCalledTimes(1);
  await user.click(button("去设置"));
  await waitFor(() =>
    expect(onOpenSettings).toHaveBeenCalledExactlyOnceWith(page),
  );
});

it.each([
  "JOB_RUNNING",
  "PREVIEW_EXPIRED",
  "TEXT_MISSING",
  "NOTES_TOO_LONG",
  "invalid_state",
])("shows only the reason for %s, and can try again", async (code) => {
  start.mockRejectedValue({ code, message: `示例原因 ${code}。` });
  const user = await ready();
  await user.click(button("开始"));
  expect((await screen.findByRole("alert")).textContent).toBe(
    `没有开始：示例原因 ${code}。`,
  );
  expect(screen.queryByRole("button", { name: "去设置" })).toBeNull();
  await user.click(button("开始"));
  expect(start).toHaveBeenCalledTimes(2);
});

it("hides an error that did not come from the platform", async () => {
  start.mockRejectedValue(new Error("/private/library.sqlite3"));
  const user = await ready();
  await user.click(button("开始"));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "没有开始：操作失败，请重试。",
  );
});

it("rereads the budget after a failed start and keeps the chosen model", async () => {
  start.mockRejectedValue({
    code: "MODEL_BUDGET_EXCEEDED",
    message: "本月剩余额度不够这次请求。",
  });
  const user = await ready();
  await chooseSelectOption("厂商与模型", "Claude（Anthropic） · sample-large");
  vi.mocked(getModelUsage).mockResolvedValue(usage({ remaining: "0.5" }));
  await user.click(button("开始"));
  expect(await screen.findByText(/本月剩余 \$0\.5/)).toBeVisible();
  expect(screen.getByRole("alert")).toHaveTextContent(
    "没有开始：本月剩余额度不够这次请求。",
  );
  expect(
    screen.getByRole("combobox", { name: "厂商与模型" }),
  ).toHaveTextContent("Claude（Anthropic） · sample-large");
});
