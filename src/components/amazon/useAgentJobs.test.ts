// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "@/lib/agent-jobs";
import type { AgentJob } from "@/lib/agent-jobs";
import { useAgentJobs } from "./useAgentJobs";

vi.mock("@/lib/agent-jobs", async (original) => ({
  ...(await original<typeof import("@/lib/agent-jobs")>()),
  listAgentJobs: vi.fn(),
  stopAgentJob: vi.fn(),
}));

const list = vi.mocked(api.listAgentJobs);
const stop = vi.mocked(api.stopAgentJob);
const onChange = vi.fn();

function job(overrides: Partial<AgentJob> = {}): AgentJob {
  return {
    id: "j1",
    kind: "task",
    taskId: "t1",
    provider: "deepseek",
    model: "sample-model",
    status: "running",
    stage: "screening",
    rounds: 0,
    lastTool: null,
    costUsd: "0",
    errorCode: null,
    startedAt: "2026-12-10T08:00:00Z",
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
    job({ stage: null, finishedAt: "2026-12-10T08:05:00Z", ...overrides }),
  ],
});
const idle = { running: null, latest: [] };
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const mount = (ids: string[] | null = ["t1"]) =>
  renderHook(({ taskIds }) => useAgentJobs(taskIds, onChange), {
    initialProps: { taskIds: ids },
  });

beforeEach(() => {
  vi.useFakeTimers();
  stop.mockResolvedValue(undefined);
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("reads once and does not poll while nothing runs", async () => {
  list.mockResolvedValue(idle);
  const { result, rerender } = mount(null);
  await pass(10000);
  expect(list).not.toHaveBeenCalled();
  rerender({ taskIds: ["t1", "t2"] });
  await pass(10000);
  expect(list).toHaveBeenCalledExactlyOnceWith(["t1", "t2"]);
  expect(result.current.latest).toEqual([]);
  // 看板重读后编号没变，不必再读一次。
  rerender({ taskIds: ["t1", "t2"] });
  await pass(0);
  expect(list).toHaveBeenCalledTimes(1);
  rerender({ taskIds: ["t1", "t2", "t3"] });
  await pass(0);
  expect(list).toHaveBeenCalledTimes(2);
});

it("polls every two seconds while a run is active and stops when it ends", async () => {
  list.mockResolvedValue(running());
  const { result } = mount();
  await pass(0);
  expect(result.current.running?.rounds).toBe(0);
  await pass(1900);
  expect(list).toHaveBeenCalledTimes(1);
  list.mockResolvedValue(running({ rounds: 1 }));
  await pass(100);
  expect(list).toHaveBeenCalledTimes(2);
  expect(result.current.running?.rounds).toBe(1);
  expect(onChange).not.toHaveBeenCalled();

  const finished = ended({ status: "succeeded" });
  list.mockResolvedValue(finished);
  await pass(2000);
  expect(result.current.running).toBeNull();
  expect(result.current.latest).toEqual(finished.latest);
  expect(onChange).toHaveBeenCalledExactlyOnceWith(finished.latest[0]);
  await pass(10000);
  expect(list).toHaveBeenCalledTimes(3);
});

it("reports each change of stage once", async () => {
  list.mockResolvedValue(running());
  mount();
  await pass(0);
  const pricing = running({ stage: "pricing" });
  list.mockResolvedValue(pricing);
  await pass(6000);
  expect(onChange).toHaveBeenCalledExactlyOnceWith(pricing.running);
});

it("clears the timer and drops a late answer after unmounting", async () => {
  list.mockResolvedValueOnce(running());
  const { unmount } = mount();
  await pass(0);
  let answer: (value: api.AgentJobs) => void = () => undefined;
  list.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
  await pass(2000);
  expect(list).toHaveBeenCalledTimes(2);
  unmount();
  answer(ended({ status: "succeeded" }));
  await pass(10000);
  expect(vi.getTimerCount()).toBe(0);
  expect(list).toHaveBeenCalledTimes(2);
  expect(onChange).not.toHaveBeenCalled();
});

it("shows a run it was just handed without waiting, ignoring an older answer", async () => {
  let answer: (value: api.AgentJobs) => void = () => undefined;
  list.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
  const { result } = mount();
  act(() => result.current.started(job({ id: "j2" })));
  expect(result.current.running?.id).toBe("j2");
  answer(idle);
  await pass(0);
  expect(result.current.running?.id).toBe("j2");
  list.mockResolvedValue(running({ id: "j2", rounds: 1 }));
  await pass(2000);
  expect(result.current.running?.rounds).toBe(1);
});

it("keeps the last progress when a read fails and goes on polling", async () => {
  list.mockResolvedValueOnce(running({ rounds: 3 }));
  const { result } = mount();
  await pass(0);
  list.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能读取。" });
  await pass(2000);
  expect(result.current.error).toBe("暂时不能读取。");
  expect(result.current.running?.rounds).toBe(3);
  list.mockResolvedValue(running({ rounds: 4 }));
  await pass(2000);
  expect(result.current.error).toBe("");
  expect(result.current.running?.rounds).toBe(4);
});

it("does not poll after the first read fails, until asked again", async () => {
  list.mockRejectedValueOnce(new Error("/private/library.sqlite3"));
  const { result } = mount();
  await pass(10000);
  expect(list).toHaveBeenCalledTimes(1);
  expect(result.current.error).toBe("操作失败，请重试。");
  list.mockResolvedValue(running());
  await act(() => result.current.refresh());
  expect(result.current.error).toBe("");
  expect(result.current.running?.id).toBe("j1");
});

it("stops a run once and stays in that state until the run has ended", async () => {
  list.mockResolvedValue(running());
  const { result } = mount();
  await pass(0);
  await act(() => result.current.stop());
  await act(() => result.current.stop());
  expect(stop).toHaveBeenCalledExactlyOnceWith("j1");
  expect(result.current.stopping).toBe(true);
  await pass(2000);
  expect(result.current.stopping).toBe(true);
  list.mockResolvedValue(ended({ status: "cancelled", errorCode: "STOPPED" }));
  await pass(2000);
  expect(result.current.stopping).toBe(false);
  expect(onChange).toHaveBeenCalledTimes(1);
});

it("lets a failed stop be tried again", async () => {
  list.mockResolvedValue(running());
  const { result } = mount();
  await pass(0);
  stop.mockRejectedValueOnce({ code: "STORAGE", message: "暂时不能停止。" });
  await act(() => result.current.stop());
  expect(result.current.stopping).toBe(false);
  expect(result.current.stopError).toBe("暂时不能停止。");
  await act(() => result.current.stop());
  expect(stop).toHaveBeenCalledTimes(2);
  expect(result.current.stopError).toBe("");
  expect(result.current.stopping).toBe(true);
});
