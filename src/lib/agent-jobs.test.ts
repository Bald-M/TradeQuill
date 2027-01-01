import { beforeEach, expect, it, vi } from "vitest";
import {
  jobError,
  jobResult,
  listAgentJobs,
  startAgentQuote,
  startAgentTask,
  stopAgentJob,
  type AgentJob,
} from "./agent-jobs";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const choice = { provider: "deepseek", model: "sample-model" } as const;

beforeEach(() => {
  invoke.mockReset().mockResolvedValue("job");
});

it("starts a selection task with the chosen model, network permission and notes", async () => {
  await expect(
    startAgentTask("t1", choice, false, "单价 9.5 元"),
  ).resolves.toBe("job");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("start_agent_task", {
    taskId: "t1",
    choice,
    allowSource: false,
    notes: "单价 9.5 元",
  });
});

it("starts quote recognition from pasted text or from the previewed file", async () => {
  const text = { kind: "text", text: "渠道：快船" } as const;
  await startAgentQuote(text, choice);
  expect(invoke).toHaveBeenLastCalledWith("start_agent_quote", {
    original: text,
    choice,
  });
  const file = { kind: "file", token: "p1", mapping: null } as const;
  await startAgentQuote(file, choice);
  expect(invoke).toHaveBeenLastCalledWith("start_agent_quote", {
    original: file,
    choice,
  });
});

it("stops one run and reads the latest run of each task", async () => {
  await stopAgentJob("j1");
  expect(invoke).toHaveBeenLastCalledWith("stop_agent_job", { id: "j1" });
  await listAgentJobs(["t1", "t2"]);
  expect(invoke).toHaveBeenLastCalledWith("list_agent_jobs", {
    taskIds: ["t1", "t2"],
  });
});

it("keeps the code and message of a rejected command, and hides anything else", () => {
  expect(
    jobError({ code: "MODEL_CAP_REQUIRED", message: "请先设置每月上限。" }),
  ).toEqual({ code: "MODEL_CAP_REQUIRED", message: "请先设置每月上限。" });
  expect(jobError(new Error("/private/library.sqlite3"))).toEqual({
    code: null,
    message: "操作失败，请重试。",
  });
});

const ended = (overrides: Partial<AgentJob>): AgentJob => ({
  ...choice,
  id: "j1",
  kind: "task",
  taskId: "t1",
  status: "failed",
  stage: null,
  rounds: 2,
  lastTool: null,
  costUsd: "0.01",
  errorCode: null,
  startedAt: "2026-12-10T08:00:00Z",
  finishedAt: "2026-12-10T08:05:00Z",
  released: false,
  records: [],
  ...overrides,
});

it.each<[Partial<AgentJob>, string]>([
  [{ status: "succeeded" }, "已提交报告草稿，待评审"],
  [
    {
      kind: "quote",
      status: "succeeded",
      records: [
        { id: "r1", version: 1 },
        { id: "r2", version: 1 },
      ],
    },
    "已生成 2 条待确认草稿",
  ],
  [{ status: "cancelled", errorCode: "STOPPED" }, "已停止"],
  [
    { status: "cancelled", errorCode: "SETTINGS_CHANGED" },
    "已停止：设置、密钥或数据库有变化",
  ],
  [
    { status: "cancelled", errorCode: "AGENT_DISABLED" },
    "已停止：内置 Agent 已停用",
  ],
  [{ status: "interrupted" }, "应用退出，运行中断"],
  [{ errorCode: "TASK_FAILED" }, "失败：任务被标记为异常"],
  [{ errorCode: "MODEL_BUDGET_EXCEEDED" }, "失败：每月费用上限不够下一次请求"],
  [{ errorCode: "MODEL_CAP_REQUIRED" }, "失败：每月费用上限被取消"],
  [{ errorCode: "MODEL_PRICE_MISSING" }, "失败：所选模型没有当日生效的单价"],
  [
    { errorCode: "MODEL_USAGE_UNAVAILABLE" },
    "失败：读不到模型用量或单价，不能继续计费",
  ],
  [{ errorCode: "ROUND_LIMIT" }, "失败：达到一次运行的轮数上限"],
  [{ errorCode: "TIME_LIMIT" }, "失败：达到一次运行的时长上限"],
  [{ errorCode: "PROVIDER_ERROR" }, "失败：模型厂商返回错误"],
  [{ errorCode: "REFUSED" }, "失败：模型拒绝回答"],
  [{ errorCode: "OUTPUT_LIMIT" }, "失败：模型输出过长，被截断"],
  [{ errorCode: "NO_SUBMISSION" }, "失败：模型停下来，但没有提交结果"],
  [{ errorCode: "PRICE_MISSING" }, "失败：缺少采购价"],
  [{ errorCode: "HUMAN_REVIEW_REQUIRED" }, "失败：有风险要先由人核对"],
  [{ errorCode: "TOOL_FAILED" }, "失败：同一个平台工具连续三轮因同一原因失败"],
  [{ errorCode: "STORAGE_FAILED" }, "失败：本机数据库读写失败"],
  [
    { errorCode: "VALUE_NOT_IN_TEXT" },
    "失败：模型两次给出原文没有的数字或日期",
  ],
  [{ errorCode: "PREVIEW_EXPIRED" }, "失败：原件预览已更换或失效"],
  [
    { errorCode: "LEASE_LOST" },
    "已结束：任务被暂停、改派、重跑或取消，或锁定到期",
  ],
  [{ errorCode: "SOMETHING_NEW" }, "失败：原因代码 SOMETHING_NEW"],
])("says how a run ended: %o", (overrides, text) => {
  expect(jobResult(ended(overrides))).toBe(text);
});
