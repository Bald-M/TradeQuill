import type { Ref } from "react";
import { LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { jobToolLabels, type AgentJob } from "@/lib/agent-jobs";
import type { useAgentJobs } from "./useAgentJobs";

/** 运行中的后台任务：进度和「停止」。报价识别没有阶段。 */
export function AgentProgress({
  job,
  stage,
  jobs: { stop, stopping, stopError },
  stopRef,
}: {
  job: AgentJob;
  stage?: string;
  jobs: ReturnType<typeof useAgentJobs>;
  stopRef?: Ref<HTMLButtonElement>;
}) {
  const rows = [
    ["阶段", stage],
    [
      "最近操作",
      job.lastTool ? (jobToolLabels[job.lastTool] ?? job.lastTool) : "还没有",
    ],
    ["轮数", `已完成 ${job.rounds} 轮`],
    ["费用", cost(job.costUsd)],
  ];
  return (
    <div
      role="group"
      aria-label="内置 Agent 运行中"
      className="space-y-2 rounded-md border p-2 text-xs"
    >
      <p className="flex items-center gap-1.5 font-medium">
        <LoaderCircle
          aria-hidden="true"
          className="size-3.5 animate-spin motion-reduce:animate-none"
        />
        内置 Agent 运行中
      </p>
      <dl className="grid grid-cols-[auto_1fr] gap-x-2 gap-y-0.5 text-muted-foreground">
        {rows.map(
          ([name, value]) =>
            value && (
              <div key={name} className="contents">
                <dt>{name}</dt>
                <dd className="min-w-0 wrap-anywhere text-foreground">
                  {value}
                </dd>
              </div>
            ),
        )}
      </dl>
      {stopError && (
        <p role="alert" className="leading-5 text-destructive">
          没有停止：{stopError}
        </p>
      )}
      <Button
        ref={stopRef}
        size="sm"
        variant="outline"
        className="aria-disabled:opacity-50"
        aria-disabled={stopping}
        onClick={() => void stop()}
      >
        {stopping ? "正在停止…" : "停止"}
      </Button>
    </div>
  );
}

function cost(usd: string | null) {
  if (usd === null) return "未知（有请求没有单价或用量待核实）";
  return /[1-9]/.test(usd) ? `估算 $${usd}` : "还没有已结算的费用";
}
