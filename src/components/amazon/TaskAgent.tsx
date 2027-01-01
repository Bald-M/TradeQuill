import { useId, useState, type RefObject } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Textarea } from "@/components/ui/input";
import {
  BUILTIN_AGENT,
  jobResult,
  settledCodes,
  startAgentTask,
  type AgentJob,
} from "@/lib/agent-jobs";
import { stageLabels, type BoardCard, type Stage } from "@/lib/amazon-ops";
import { AgentJobDialog, type SettingsPage } from "./AgentJobDialog";
import { AgentProgress, endTime } from "./AgentProgress";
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

/** 运行结束后任务没有再变过。各处的 UTC 文本格式不一样，先解析再比。 */
function unchangedSince(job: AgentJob, card: BoardCard) {
  return (
    Date.parse(card.updatedAt) <= Date.parse(job.finishedAt ?? job.startedAt)
  );
}

/** 任务最近一次结束的运行。任务重跑、已有结论或由别人做完后，旧结果不再成立。 */
export function lastRun(card: BoardCard, latest: AgentJob[]) {
  const job = latest.find(
    (job) => job.taskId === card.id && job.status !== "running",
  );
  if (!job) return undefined;
  const open = CLAIMABLE.includes(card.status);
  const reviewing = card.status === "reviewing";
  const fits = job.status === "succeeded" ? reviewing : open;
  // 看板可能还没重新读取，所以停在别的阶段时再看任务有没有变过。
  return fits || ((open || reviewing) && unchangedSince(job, card))
    ? job
    : undefined;
}

/** 任务现在怎样、下一步做什么。没有列出的原因不猜。 */
function nextStep(job: AgentJob, card: BoardCard) {
  const { status, errorCode } = job;
  if (status === "succeeded") return "";
  if (status === "interrupted")
    return "任务最多锁定 15 分钟，到期后可重新开始。";
  if (errorCode === "LEASE_LOST") return "以卡片现在的状态为准。";
  if (errorCode === "TASK_FAILED")
    return card.hold === "exception"
      ? "原因见上方的异常说明，点「已处理」后可重新开始。"
      : "";
  // 放回任务也要写本机数据库，可能同样没有写成。
  if (errorCode === "STORAGE_FAILED")
    return "请检查磁盘空间后重新开始，仍然失败时请重启应用。任务没能放回时最多锁定 15 分钟。";
  if (!settledCodes.includes(errorCode)) return "";
  if (!job.released)
    return "请查看当前任务状态。若仍被锁定，请等锁定到期后再试，最长 15 分钟。";
  // 进入「简化表完成」时平台会核对采购价，之后又变过的任务可能已经补上。
  if (
    errorCode === "PRICE_MISSING" &&
    (card.status === "screening" ||
      card.status === "pricing" ||
      unchangedSince(job, card))
  )
    return "任务已放回。请补充资料后再开始，或由外部 Agent 补录。";
  if (errorCode === "HUMAN_REVIEW_REQUIRED")
    return "任务已放回。请先在选品简化表处理待判定的 P2，或补充可用候选，再重新开始。";
  return claimable(card) ? "任务已放回，可重新开始。" : "任务已放回。";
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
  const job = lastRun(card, jobs.latest);
  if (!job) return null;
  return (
    <p
      ref={resultRef}
      tabIndex={-1}
      className="text-xs leading-5 wrap-anywhere outline-none"
    >
      内置 Agent · {endTime(job)}：{jobResult(job)}。{nextStep(job, card)}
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
  unsaved: string;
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
  // 发送范围和联网选项排在可选的补充资料前面，小窗口里不滚动也能看到。
  return (
    <AgentJobDialog
      {...props}
      title={`交给内置 Agent：${card.title}`}
      description="做到报告草稿后停在「待评审」，由人决定。可以切换页面，退出应用会中断。"
      invalidId={tooLong ? `${id}-long` : undefined}
      start={(choice) => startAgentTask(card.id, choice, allowSource, notes)}
    >
      {(vendor) => (
        <>
          <p className="rounded-md bg-muted/50 p-3 leading-6 wrap-anywhere">
            将发送给 {vendor}：任务「{card.title}
            」的候选、指标、证据原文、成本试算、首批方案、报告草稿、用量记录、已确认的货代报价和筛选规则，以及你填写的补充资料。不发送客户、询盘、客户报价、样品和订单。
          </p>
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
          <div className="space-y-1.5">
            <label htmlFor={`${id}-notes`} className="block font-medium">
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
        </>
      )}
    </AgentJobDialog>
  );
}
