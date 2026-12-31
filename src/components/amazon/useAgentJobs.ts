import { useCallback, useEffect, useRef, useState } from "react";
import {
  jobError,
  listAgentJobs,
  stopAgentJob,
  type AgentJob,
  type AgentJobs,
} from "@/lib/agent-jobs";

const POLL_MS = 2000;

/**
 * 内置 Agent 后台运行的状态。打开页面时读一次，之后只在有运行时每 2 秒读一次。
 * `taskIds` 为 null 表示任务还没读到。看到的运行换阶段或结束时调用 `onChange`。
 */
export function useAgentJobs(
  taskIds: string[] | null,
  onChange: (job: AgentJob) => void,
) {
  const [jobs, setJobs] = useState<AgentJobs>({ running: null, latest: [] });
  const [error, setError] = useState("");
  const [stoppingId, setStoppingId] = useState("");
  const [stopError, setStopError] = useState("");
  const mounted = useRef(false);
  const request = useRef(0);
  const timer = useRef<number>(undefined);
  const running = useRef<AgentJob | null>(null);
  const latest = useRef({ taskIds, onChange });
  latest.current = { taskIds, onChange };

  const refresh = useCallback(async () => {
    if (!mounted.current) return;
    const id = ++request.current;
    window.clearTimeout(timer.current);
    let next: AgentJobs | null = null;
    let failure = "";
    try {
      next = await listAgentJobs(latest.current.taskIds ?? []);
    } catch (error) {
      failure = jobError(error).message;
    }
    if (id !== request.current) return;
    setError(failure);
    const before = running.current;
    if (next) {
      running.current = next.running;
      setJobs(next);
    }
    // 读取失败时不知道运行是否结束，保留上次的进度继续读。
    if (running.current)
      timer.current = window.setTimeout(() => void refresh(), POLL_MS);
    const after =
      before &&
      next &&
      [next.running, ...next.latest].find((job) => job?.id === before.id);
    if (after && (after.status !== "running" || after.stage !== before.stage))
      latest.current.onChange(after);
  }, []);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      request.current++;
      window.clearTimeout(timer.current);
    };
  }, []);
  const key = taskIds?.join();
  useEffect(() => {
    if (key !== undefined) void refresh();
  }, [key, refresh]);

  /** 刚开始的运行直接显示，并丢弃开始前发出的读取。 */
  function started(job: AgentJob) {
    if (!mounted.current) return;
    request.current++;
    window.clearTimeout(timer.current);
    running.current = job;
    setJobs({ ...jobs, running: job });
    setError("");
    setStopError("");
    timer.current = window.setTimeout(() => void refresh(), POLL_MS);
  }

  const stopping = jobs.running?.id === stoppingId;
  async function stop() {
    if (!jobs.running || stopping) return;
    setStoppingId(jobs.running.id);
    setStopError("");
    try {
      await stopAgentJob(jobs.running.id);
    } catch (error) {
      setStoppingId("");
      setStopError(jobError(error).message);
      return;
    }
    await refresh();
  }

  return { ...jobs, error, refresh, started, stop, stopping, stopError };
}
