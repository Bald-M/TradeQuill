import { beforeEach, expect, it, vi } from "vitest";
import {
  jobError,
  listAgentJobs,
  startAgentQuote,
  startAgentTask,
  stopAgentJob,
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
