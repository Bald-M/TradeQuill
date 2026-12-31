import { useId, useState, type RefObject } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Textarea } from "@/components/ui/input";
import {
  BUILTIN_AGENT,
  jobResult,
  startAgentTask,
  type AgentJob,
} from "@/lib/agent-jobs";
import { stageLabels, type BoardCard, type Stage } from "@/lib/amazon-ops";
import { AgentJobDialog, type SettingsPage } from "./AgentJobDialog";
import { AgentProgress } from "./AgentProgress";
import { shortTime } from "./shortlist/common";
import type { useAgentJobs } from "./useAgentJobs";

const CLAIMABLE: readonly Stage[] = [
  "pending",
  "screening",
  "pricing",
  "shortlisted",
  "reporting",
];

/** 平台允许内置 Agent 领取：没有挂起、还没交人评审、没有指定给别的 Agent。 */
export function claimable(card: BoardCard) {
  return (
    card.hold === null &&
    CLAIMABLE.includes(card.status) &&
    (card.agent === null || card.agent === BUILTIN_AGENT)
  );
}

/** 结束时平台已把任务放回的原因。 */
const RELEASED = [
  "STOPPED",
  "SETTINGS_CHANGED",
  "AGENT_DISABLED",
  "MODEL_BUDGET_EXCEEDED",
  "ROUND_LIMIT",
  "TIME_LIMIT",
  "PROVIDER_ERROR",
  "REFUSED",
  "OUTPUT_LIMIT",
  "NO_SUBMISSION",
];

/** 任务现在怎样、下一步做什么。没有列出的原因不猜。 */
function nextStep({ status, errorCode }: AgentJob, card: BoardCard) {
  if (status === "succeeded") return "";
  if (status === "interrupted")
    return "任务最多锁定 15 分钟，到期后可重新开始。";
  if (errorCode === "LEASE_LOST") return "以卡片现在的状态为准。";
  const failed = errorCode === "TASK_FAILED";
  const noPrice =
    card.status === "pricing" &&
    (errorCode === "NO_SUBMISSION" ||
      (failed && card.exception === "dataMissing"));
  return [
    failed &&
      card.hold === "exception" &&
      "原因见上方的异常说明，点「已处理」后可重新开始。",
    RELEASED.includes(errorCode ?? "") &&
      (claimable(card) ? "任务已放回，可重新开始。" : "任务已放回。"),
    noPrice && "缺少采购价：请补充资料后再开始，或由外部 Agent 补录。",
  ]
    .filter(Boolean)
    .join("");
}

/** 卡片上这个任务最近一次后台运行：运行中是进度，结束后是结果和原因。 */
export function TaskRun({
  card,
  jobs,
  stopRef,
  resultRef,
}: {
  card: BoardCard;
  jobs: ReturnType<typeof useAgentJobs>;
  stopRef: RefObject<HTMLButtonElement | null>;
  resultRef: RefObject<HTMLParagraphElement | null>;
}) {
  if (jobs.running?.taskId === card.id)
    return (
      <AgentProgress
        job={jobs.running}
        stage={stageLabels[jobs.running.stage ?? card.status]}
        jobs={jobs}
        stopRef={stopRef}
      />
    );
  const job = jobs.latest.find(
    (job) => job.taskId === card.id && job.status !== "running",
  );
  // 任务重跑或已有结论后，旧的「待评审」不再成立。
  const current =
    job?.status === "succeeded"
      ? card.status === "reviewing"
      : card.status === "reviewing" || CLAIMABLE.includes(card.status);
  if (!job || !current) return null;
  return (
    <p
      ref={resultRef}
      tabIndex={-1}
      className="text-xs leading-5 wrap-anywhere outline-none"
    >
      内置 Agent · {shortTime(job.finishedAt ?? job.startedAt)}：
      {jobResult(job)}。{nextStep(job, card)}
    </p>
  );
}

const MAX_NOTES = 20_000;

/** 把一个选品任务交给内置 Agent 前的确认。 */
export function HandOverDialog({
  card,
  notes,
  onNotes,
  ...props
}: {
  card: BoardCard;
  /** 由看板保管，误关确认框不丢。 */
  notes: string;
  onNotes: (notes: string) => void;
  blocked: string;
  onStarted: (job: AgentJob) => void;
  onFailed: () => void;
  onOpenSettings: (page: SettingsPage) => void;
  onClose: () => void;
}) {
  const id = useId();
  const [allowSource, setAllowSource] = useState(false);
  // 平台按字符计数，一个表情算一个字。
  const length = [...notes].length;
  const tooLong = length > MAX_NOTES;
  return (
    <AgentJobDialog
      {...props}
      title={`交给内置 Agent：${card.title}`}
      description="内置 Agent 会领取这个任务，用平台工具推进到报告草稿，然后停在「待评审」由人决定。切换页面不影响运行，退出应用会中断。"
      invalidId={tooLong ? `${id}-long` : undefined}
      unsaved={notes && "离开看板后，补充资料不保留。"}
      start={(choice) => startAgentTask(card.id, choice, allowSource, notes)}
    >
      {(vendor) => (
        <>
          <div className="space-y-1.5">
            <label htmlFor={`${id}-notes`} className="font-medium">
              补充资料（可选）
            </label>
            <Textarea
              id={`${id}-notes`}
              rows={4}
              value={notes}
              aria-invalid={tooLong || undefined}
              aria-describedby={`${id}-hint${tooLong ? ` ${id}-long` : ""}`}
              className="dark:scheme-dark"
              onChange={(event) => onNotes(event.target.value)}
            />
            {tooLong && (
              <p id={`${id}-long`} className="text-destructive">
                补充资料最多 20,000 字，现在 {length.toLocaleString("en-US")}{" "}
                字。
              </p>
            )}
            <p
              id={`${id}-hint`}
              className="text-xs leading-5 text-muted-foreground"
            >
              内置 Agent 不能打开 1688
              页面。要补采购价，请写明商品链接、单价、起订量和每一档阶梯价。最多
              20,000 字，只随这次运行发送，不保存。
            </p>
          </div>
          <div className="flex gap-2">
            <Checkbox
              id={`${id}-source`}
              className="mt-0.5"
              checked={allowSource}
              aria-describedby={`${id}-source-hint`}
              onChange={(event) => setAllowSource(event.target.checked)}
            />
            <div className="min-w-0 space-y-1">
              <label htmlFor={`${id}-source`} className="font-medium">
                允许联网查询卖家精灵
              </label>
              <p
                id={`${id}-source-hint`}
                className="text-xs leading-5 text-muted-foreground"
              >
                会消耗卖家精灵额度，查到的数据也会发给模型。不勾选时只用本机已有的数据。
              </p>
            </div>
          </div>
          <p className="rounded-md bg-muted/50 p-3 leading-6 wrap-anywhere">
            将发送给 {vendor}：任务「{card.title}
            」的候选、指标、证据原文、成本试算、报告草稿、用量记录、已确认的货代报价和筛选规则，以及上面的补充资料。不发送客户、询盘、客户报价、样品和订单。
          </p>
        </>
      )}
    </AgentJobDialog>
  );
}
