// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import * as agent from "@/lib/agent-jobs";
import type { AgentJob } from "@/lib/agent-jobs";
import { getAiStatus } from "@/lib/ai";
import * as rates from "@/lib/logistics-rates";
import type {
  Prepared,
  RateEntry,
  RateLibraryData,
} from "@/lib/logistics-rates";
import { getModelUsage } from "@/lib/model-usage";
import { RateLibrary } from "./RateLibrary";

vi.mock("@/lib/agent-jobs", async (original) => ({
  ...(await original<typeof import("@/lib/agent-jobs")>()),
  listAgentJobs: vi.fn(),
  startAgentQuote: vi.fn(),
  stopAgentJob: vi.fn(),
}));
vi.mock("@/lib/ai", async (original) => ({
  ...(await original<typeof import("@/lib/ai")>()),
  getAiStatus: vi.fn(),
}));
vi.mock("@/lib/model-usage", () => ({ getModelUsage: vi.fn() }));
vi.mock("@/lib/logistics-rates", async (original) => ({
  ...(await original<typeof import("@/lib/logistics-rates")>()),
  listRates: vi.fn(),
  previewRateFile: vi.fn(),
  releaseRateFile: vi.fn(),
  submitRates: vi.fn(),
  inspectOriginal: vi.fn(),
}));

const jobs = vi.mocked(agent.listAgentJobs);
const start = vi.mocked(agent.startAgentQuote);
const stop = vi.mocked(agent.stopAgentJob);
const release = vi.mocked(rates.releaseRateFile);

const SOURCE = "示例货代 快船 美西 10kg 起 9.50 元/kg 包税 16 天";
const draft: RateEntry = {
  id: "quote1",
  version: 1,
  status: "pending",
  key: "示例|快船|美西",
  draft: {
    effectiveFrom: "2026-12-01",
    effectiveTo: "2026-12-15",
    detail: {
      kind: "freight",
      forwarder: "示例",
      channel: "快船",
      contact: "",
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
    enteredBy: "agent:builtin",
    enteredAt: "2026-12-12T08:00:00Z",
    sha256: "abcd",
  },
  params: [],
  confirmedAt: null,
  confirmedBy: null,
};
const library = (
  overrides: Partial<RateLibraryData> = {},
): RateLibraryData => ({
  access: "owner",
  today: "2026-12-12",
  entries: [],
  total: 0,
  pendingCount: 0,
  expiringCount: 0,
  legacy: [],
  mappings: [],
  policy: { validDays: 14, remindDays: 3 },
  ...overrides,
});
const withDraft = library({ entries: [draft], total: 1, pendingCount: 1 });
const file = (overrides: Partial<Prepared> = {}): Prepared => ({
  token: "p1",
  tool: "pdf",
  sheet: null,
  text: SOURCE,
  image: null,
  warning: null,
  ...overrides,
});

function job(overrides: Partial<AgentJob> = {}): AgentJob {
  return {
    id: "q1",
    kind: "quote",
    taskId: null,
    provider: "deepseek",
    model: "sample-chat",
    status: "running",
    stage: null,
    rounds: 0,
    lastTool: null,
    costUsd: "0",
    errorCode: null,
    startedAt: "2026-12-12T03:00:00Z",
    finishedAt: null,
    released: false,
    records: [],
    ...overrides,
  };
}
const running = (overrides: Partial<AgentJob> = {}) => {
  const current = job(overrides);
  return { running: current, latest: [current] };
};
const ended = (overrides: Partial<AgentJob>) => ({
  running: null,
  latest: [
    job({ status: "failed", finishedAt: "2026-12-12T03:01:00Z", ...overrides }),
  ],
});
const succeeded = ended({
  status: "succeeded",
  rounds: 1,
  records: [
    { id: "quote1", version: 1 },
    { id: "quote2", version: 1 },
  ],
});
const idle = { running: null, latest: [] };

const RECOGNIZE = "用模型识别";
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const dialog = () => screen.getByRole("dialog", { name: "用模型识别报价" });
const begin = () => within(dialog()).getByRole("button", { name: "开始" });
const progress = () =>
  screen.queryByRole("group", { name: "内置 Agent 正在识别报价" });
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const said = () =>
  document.querySelector("[aria-live=polite].sr-only")?.textContent;

function mount(onOpenSettings = vi.fn()) {
  const view = render(
    <UnsavedChangesProvider>
      <RateLibrary onOpenSettings={onOpenSettings} />
    </UnsavedChangesProvider>,
  );
  return {
    ...view,
    onOpenSettings,
    user: userEvent.setup({ advanceTimers: vi.advanceTimersByTime }),
  };
}
type User = ReturnType<typeof userEvent.setup>;
async function paste(user: User) {
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  await user.click(screen.getByLabelText("报价原文"));
  await user.paste(SOURCE);
}
async function choose(user: User, prepared: Prepared) {
  vi.mocked(rates.previewRateFile).mockResolvedValue(prepared);
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  await user.upload(
    screen.getByLabelText("报价文件"),
    new File(["SAMPLE"], "sample.pdf", { type: "application/pdf" }),
  );
  await screen.findByText(/原件预览/);
}
async function confirm(user: User) {
  await user.click(button(RECOGNIZE));
  await vi.waitFor(() =>
    expect(within(dialog()).queryByText("正在读取模型和额度…")).toBeNull(),
  );
}

beforeEach(() => {
  vi.useFakeTimers({
    shouldAdvanceTime: true,
    now: new Date("2026-12-12T03:02:00Z"),
  });
  vi.mocked(rates.listRates).mockResolvedValue(library());
  release.mockResolvedValue(undefined);
  jobs.mockResolvedValue(idle);
  stop.mockResolvedValue(undefined);
  vi.mocked(getAiStatus).mockResolvedValue({
    settings: { enabled: true, provider: "deepseek", model: "sample-chat" },
    credentials: [{ provider: "deepseek", stored: true, error: null }],
    settingsError: null,
    testRunning: false,
  });
  vi.mocked(getModelUsage).mockResolvedValue({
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
      {
        id: "m1",
        version: 1,
        provider: "deepseek",
        model: "sample-chat",
        input: "1",
        output: "2",
        effectiveFrom: "2026-12-01",
        effectiveTo: null,
        status: "active",
      },
    ],
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("shows the vendor, model and exact text before anything is sent", async () => {
  const { user } = mount();
  await paste(user);
  await confirm(user);
  const box = within(dialog());
  expect(box.getByRole("button", { name: "取消" })).toHaveFocus();
  expect(box.getByRole("combobox", { name: "厂商与模型" })).toHaveTextContent(
    "DeepSeek · sample-chat",
  );
  expect(box.getByText(/本月剩余 \$16\.5/)).toBeVisible();
  const text = box.getByRole("region", { name: /将发送给 DeepSeek 的全文/ });
  expect(text.textContent).toBe(SOURCE);
  expect(text).toHaveAttribute("tabindex", "0");
  expect(dialog()).toHaveTextContent(/不发送原件文件和图片/);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  await vi.waitFor(() => expect(button(RECOGNIZE)).toHaveFocus());
  expect(start).not.toHaveBeenCalled();
});

it("recognizes pasted text, locks the form while running and leads to the drafts", async () => {
  start.mockResolvedValue(job());
  const { user } = mount();
  await paste(user);
  await confirm(user);
  jobs.mockResolvedValue(running({ rounds: 1, costUsd: "0.002" }));
  await user.click(begin());
  expect(start).toHaveBeenCalledExactlyOnceWith(
    { kind: "text", text: SOURCE },
    { provider: "deepseek", model: "sample-chat" },
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(said()).toBe("内置 Agent 已开始识别报价。");
  expect(button("停止")).toHaveFocus();
  expect(screen.getByLabelText("报价原文")).toBeDisabled();
  expect(screen.getByText(/结束前不能录入新的报价或费率/)).toBeVisible();
  expect(button("保存到待确认")).toBeDisabled();
  await pass(2000);
  expect(progress()).toHaveTextContent("已完成 1 轮");
  expect(progress()).toHaveTextContent("估算 $0.002");
  expect(progress()).not.toHaveTextContent("阶段");

  jobs.mockResolvedValue(succeeded);
  vi.mocked(rates.listRates).mockResolvedValue(withDraft);
  await pass(2000);
  expect(said()).toBe("报价识别：已生成 2 条待确认草稿。");
  const result = screen.getByText(/已生成 2 条待确认草稿。/, {
    selector: "p:not(.sr-only)",
  });
  expect(result).toHaveTextContent("负责人对照原件逐条确认后才参与计算");
  expect(result).toHaveFocus();
  // 原文已经写进草稿，录入页恢复空白，避免再存一份。
  expect(await screen.findByLabelText("报价原文")).toHaveValue("");
  await user.click(button("打开待确认草稿"));
  expect(await screen.findByText("报价原文.txt")).toBeVisible();
  expect(button(/待确认/)).toHaveAttribute("aria-pressed", "true");
  expect(screen.queryByRole("button", { name: "打开待确认草稿" })).toBeNull();
});

it("keeps the file preview until the run ends, then releases it", async () => {
  start.mockResolvedValue(job());
  const { user } = mount();
  await choose(user, file());
  await confirm(user);
  expect(
    within(dialog()).getByRole("region", { name: /全文/ }).textContent,
  ).toBe(SOURCE);
  jobs.mockResolvedValue(running());
  await user.click(begin());
  expect(start).toHaveBeenCalledExactlyOnceWith(
    { kind: "file", token: "p1", mapping: null },
    { provider: "deepseek", model: "sample-chat" },
  );
  expect(button("移除原件")).toBeDisabled();
  jobs.mockResolvedValue(ended({ errorCode: "VALUE_NOT_IN_TEXT" }));
  await pass(2000);
  expect(
    screen.getByText(/失败：模型两次给出原文没有的数字或日期。没有写入草稿。$/),
  ).toBeVisible();
  // 失败后原件和已填内容都还在，可以重试或手动保存。
  expect(screen.getByText(/原件预览/)).toBeVisible();
  expect(button(RECOGNIZE)).toBeEnabled();
  expect(rates.listRates).toHaveBeenCalledTimes(1);
  expect(release).not.toHaveBeenCalled();
  await user.click(button("移除原件"));
  expect(release).toHaveBeenCalledExactlyOnceWith("p1");
});

it("keeps the preview when leaving the form during a run, and locks new entries", async () => {
  start.mockResolvedValue(job());
  const { user } = mount();
  await choose(user, file());
  await confirm(user);
  jobs.mockResolvedValue(running());
  await user.click(begin());
  await user.click(button("返回费率库"));
  await user.click(await screen.findByRole("button", { name: "放弃并离开" }));
  expect(await screen.findByText("还没有已确认的头程报价")).toBeVisible();
  expect(progress()).toBeVisible();
  expect(release).not.toHaveBeenCalled();
  // 预览只有一个位置，新选的文件会顶掉正在识别的原件。
  await user.click(button("FBA 配送费"));
  await user.click(button("新增费率"));
  expect(screen.getByLabelText("报价文件")).toBeDisabled();
  expect(screen.getByText(/结束前不能录入新的报价或费率/)).toBeVisible();
  jobs.mockResolvedValue(ended({ errorCode: "PROVIDER_ERROR" }));
  await pass(2000);
  expect(screen.getByLabelText("报价文件")).toBeEnabled();
});

it("does not save while a run is using the same original", async () => {
  start.mockResolvedValue(job());
  const { user } = mount();
  await paste(user);
  await confirm(user);
  jobs.mockResolvedValue(running());
  await user.click(begin());
  await user.click(button("返回费率库"));
  await user.click(await screen.findByRole("button", { name: "保存后离开" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "正在用模型识别，结束后才能保存。",
  );
  expect(rates.submitRates).not.toHaveBeenCalled();
  jobs.mockResolvedValue(ended({ errorCode: "REFUSED" }));
  await pass(2000);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByLabelText("报价原文")).toHaveValue(SOURCE);
});

it.each<[string, Partial<Prepared>, RegExp]>([
  [
    "a file without readable text",
    { tool: "manual", text: null, warning: "没有识别出文字。" },
    /没有从原件提取出文字/,
  ],
  [
    "a spreadsheet",
    {
      tool: "xlsx",
      text: null,
      sheet: { headers: ["渠道"], rows: [["快船"]] },
    },
    /表格请按列生成草稿/,
  ],
])("says why it cannot recognize %s", async (_name, prepared, reason) => {
  const { user } = mount();
  await choose(user, file(prepared));
  expect(button(RECOGNIZE)).toBeDisabled();
  expect(button(RECOGNIZE)).toHaveAccessibleDescription(reason);
});

it("needs text first, and says which of the two buttons sends it out", async () => {
  const { user } = mount();
  await user.click(await screen.findByRole("button", { name: "录入报价" }));
  expect(button(RECOGNIZE)).toBeDisabled();
  expect(button(RECOGNIZE)).toHaveAccessibleDescription(
    /粘贴原文后可用。「提取报价」只在本机处理，「用模型识别」会把全文发给你选的模型厂商/,
  );
  await user.type(screen.getByLabelText("报价原文"), "快船");
  expect(button(RECOGNIZE)).toBeEnabled();
  expect(screen.getByText(/确认后才会把文字发给你选的模型厂商/)).toBeVisible();
});

it("is not offered for other rates", async () => {
  const { user } = mount();
  await user.click(await screen.findByRole("button", { name: "FBA 配送费" }));
  await user.click(button("新增费率"));
  expect(screen.queryByRole("button", { name: RECOGNIZE })).toBeNull();
  expect(screen.getByText(/^仅在本机处理/)).toBeVisible();
});

it.each<[string, Partial<AgentJob>, RegExp]>([
  [
    "a stop",
    { status: "cancelled", errorCode: "STOPPED" },
    /已停止。没有写入草稿。$/,
  ],
  [
    "a vendor error",
    { errorCode: "PROVIDER_ERROR" },
    /失败：模型厂商返回错误。没有写入草稿。$/,
  ],
  [
    "a local write that failed",
    { errorCode: "STORAGE_FAILED" },
    /失败：本机数据库读写失败。没有写入草稿。请检查磁盘空间后重新识别，仍然失败时请重启应用。$/,
  ],
  [
    "a closed app",
    { status: "interrupted", finishedAt: null },
    /\d{2}:\d{2} 开始：应用退出，运行中断。重新识别前，先看「待确认」里有没有新草稿。$/,
  ],
  [
    "an unknown code",
    { errorCode: "SOMETHING_NEW" },
    /失败：原因代码 SOMETHING_NEW。重新识别前，先看「待确认」里有没有新草稿。$/,
  ],
])("explains today's last run after %s", async (_name, run, text) => {
  jobs.mockResolvedValue(ended(run));
  mount();
  const result = await screen.findByText(text);
  expect(result).toHaveTextContent(/^报价识别 · 2026-12-12 \d{2}:\d{2}/);
  expect(said()).toBe("");
});

it("does not bring back a result from another day", async () => {
  jobs.mockResolvedValue({
    running: null,
    latest: [
      job({
        status: "succeeded",
        finishedAt: "2026-12-10T03:01:00Z",
        records: [{ id: "quote1", version: 1 }],
      }),
    ],
  });
  mount();
  expect(await screen.findByText("还没有已确认的头程报价")).toBeVisible();
  await pass(0);
  expect(screen.queryByText(/已生成/)).toBeNull();
});

it("shows today's failure on a page left open since yesterday", async () => {
  vi.mocked(rates.listRates).mockResolvedValue(
    library({ today: "2026-12-11" }),
  );
  jobs.mockResolvedValue(running());
  mount();
  await screen.findByRole("button", { name: "停止" });
  jobs.mockResolvedValue(ended({ errorCode: "PROVIDER_ERROR" }));
  await pass(2000);
  expect(
    screen.getByText(/失败：模型厂商返回错误。没有写入草稿。$/),
  ).toBeVisible();
  expect(rates.listRates).toHaveBeenCalledTimes(1);
});

it("shows a start failure in the dialog and keeps the text", async () => {
  start.mockRejectedValue({
    code: "MODEL_BUDGET_EXCEEDED",
    message: "本月剩余额度不够这次请求。",
  });
  const { user, onOpenSettings } = mount();
  await paste(user);
  await confirm(user);
  await user.click(begin());
  expect(await within(dialog()).findByRole("alert")).toHaveTextContent(
    "没有开始：本月剩余额度不够这次请求。",
  );
  expect(jobs).toHaveBeenCalledTimes(2);
  await user.click(within(dialog()).getByRole("button", { name: "去设置" }));
  await vi.waitFor(() =>
    expect(onOpenSettings).toHaveBeenCalledExactlyOnceWith("settings"),
  );
  expect(screen.getByLabelText("报价原文")).toHaveValue(SOURCE);
});

it("stops a run, and keeps it on screen when stopping fails", async () => {
  jobs.mockResolvedValue(running());
  stop.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能停止。" });
  const { user } = mount();
  await user.click(await screen.findByRole("button", { name: "停止" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "没有停止：暂时不能停止。",
  );
  await user.click(button("停止"));
  expect(stop).toHaveBeenCalledTimes(2);
  expect(button("正在停止…")).toHaveAttribute("aria-disabled", "true");
});

it("keeps the progress while the status cannot be read", async () => {
  jobs.mockResolvedValue(running({ rounds: 2 }));
  mount();
  await screen.findByRole("button", { name: "停止" });
  jobs.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  await pass(2000);
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent(
    "读取运行状态失败：暂时不能读取。正在重试，下面是上次读到的进度。",
  );
  expect(progress()).toContainElement(alert);
  expect(progress()).toHaveTextContent("已完成 2 轮");
});

it("offers a retry when the status cannot be read at first", async () => {
  jobs.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  const { user } = mount();
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取内置 Agent 运行状态失败：暂时不能读取。",
  );
  jobs.mockResolvedValue(running());
  await user.click(button("重试"));
  await vi.waitFor(() => expect(progress()).toBeVisible());
  expect(screen.queryByRole("alert")).toBeNull();
});

it("picks up the run after leaving the page and coming back, then its result", async () => {
  jobs.mockResolvedValue(running());
  const first = mount();
  await screen.findByRole("button", { name: "停止" });
  first.unmount();
  const reads = jobs.mock.calls.length;
  await pass(10000);
  expect(jobs).toHaveBeenCalledTimes(reads);

  const second = mount();
  await screen.findByRole("button", { name: "停止" });
  second.unmount();
  jobs.mockResolvedValue(succeeded);
  mount();
  expect(await screen.findByText(/已生成 2 条待确认草稿/)).toBeVisible();
  expect(button("打开待确认草稿")).toBeVisible();
});

it("does not wipe a revision that is open when the run ends", async () => {
  vi.mocked(rates.listRates).mockResolvedValue(withDraft);
  vi.mocked(rates.inspectOriginal).mockResolvedValue(file());
  jobs.mockResolvedValue(running());
  const { user } = mount();
  await user.click(await screen.findByRole("button", { name: /待确认/ }));
  await user.click(button("核对报价"));
  await user.click(await screen.findByRole("button", { name: /修订/ }));
  const channel = screen.getByLabelText("渠道");
  expect(channel).toBeEnabled();
  expect(screen.queryByRole("button", { name: RECOGNIZE })).toBeNull();
  await user.clear(channel);
  await user.type(channel, "慢船");
  jobs.mockResolvedValue(succeeded);
  await pass(2000);
  expect(screen.getByLabelText("渠道")).toHaveValue("慢船");
  expect(rates.listRates).toHaveBeenCalledTimes(1);
  await user.click(button("打开待确认草稿"));
  await user.click(await screen.findByRole("button", { name: "继续编辑" }));
  expect(screen.getByLabelText("渠道")).toHaveValue("慢船");
});

it.each<[string, (string | RegExp)[], string | RegExp]>([
  ["the impact page", ["变动影响"], /^待确认/],
  ["a draft", [/^待确认/, "核对报价"], "返回费率库"],
  ["a draft, from the result", [/^待确认/, "核对报价"], "打开待确认草稿"],
])("lists the new drafts after leaving %s", async (_name, path, back) => {
  vi.mocked(rates.listRates).mockResolvedValue(withDraft);
  vi.mocked(rates.inspectOriginal).mockResolvedValue(file());
  jobs.mockResolvedValue(running());
  const { user } = mount();
  await screen.findByRole("button", { name: "停止" });
  for (const name of path)
    await user.click(await screen.findByRole("button", { name }));
  vi.mocked(rates.listRates).mockResolvedValue(
    library({
      entries: [draft, { ...draft, id: "quote2" }],
      total: 2,
      pendingCount: 2,
    }),
  );
  jobs.mockResolvedValue(succeeded);
  await pass(2000);
  // 正在看的内容先不重读，回到列表时才读一次。
  expect(rates.listRates).toHaveBeenCalledTimes(1);
  await user.click(button(back));
  await vi.waitFor(() =>
    expect(screen.getAllByRole("button", { name: "核对报价" })).toHaveLength(2),
  );
  expect(button(/^待确认/)).toHaveTextContent("2");
  await user.click(button("头程报价"));
  expect(rates.listRates).toHaveBeenCalledTimes(2);
});

it("waits for a running selection task without locking the form", async () => {
  jobs.mockResolvedValue(
    running({ kind: "task", taskId: "t1", stage: "pricing" }),
  );
  const { user } = mount();
  await paste(user);
  expect(progress()).toBeNull();
  await confirm(user);
  expect(begin()).toHaveAttribute("aria-disabled", "true");
  expect(begin()).toHaveAccessibleDescription(
    /正在处理选品任务.*一次只运行一个/,
  );
  jobs.mockResolvedValue(idle);
  await pass(2000);
  expect(begin()).toHaveAttribute("aria-disabled", "false");
});
