import { useId, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import {
  jobResult,
  settledCodes,
  startAgentQuote,
  type AgentJob,
} from "@/lib/agent-jobs";
import { localDateValue } from "@/lib/business";
import type { Original } from "@/lib/logistics-rates";
import { AgentJobDialog, type SettingsPage } from "../AgentJobDialog";
import { AgentProgress, endTime } from "../AgentProgress";
import type { useAgentJobs } from "../useAgentJobs";

/** 最近一次报价识别：运行中是进度，结束后是当天的结果。 */
export function QuoteRun({
  jobs,
  showResult,
  focusRef,
  openDrafts,
}: {
  jobs: ReturnType<typeof useAgentJobs>;
  showResult: boolean;
  /** 「停止」，结束后是结果文字。 */
  focusRef: RefObject<HTMLElement | null>;
  /** 已经在待确认列表时为空。 */
  openDrafts: (() => void) | undefined;
}) {
  const attach = (node: HTMLElement | null) => {
    focusRef.current = node;
  };
  if (jobs.running?.kind === "quote")
    return <AgentProgress job={jobs.running} jobs={jobs} stopRef={attach} />;
  const job = jobs.latest.find(
    (job) => job.kind === "quote" && job.status !== "running",
  );
  if (!job || !showResult) return null;
  // 费率库的日期只在读取时更新，页面可能从前一天一直开着，所以和现在的日期比。
  const at = new Date(job.finishedAt ?? job.startedAt);
  if (localDateValue(at) !== localDateValue()) return null;
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border p-3">
      <p
        ref={attach}
        tabIndex={-1}
        className="min-w-0 flex-1 leading-6 wrap-anywhere outline-none"
      >
        报价识别 · {endTime(job)}：{jobResult(job)}。{nextStep(job)}
      </p>
      {job.status === "succeeded" && openDrafts && (
        <Button type="button" variant="outline" onClick={openDrafts}>
          打开待确认草稿
        </Button>
      )}
    </div>
  );
}

function nextStep({ status, errorCode }: AgentJob) {
  if (status === "succeeded") return "负责人对照原件逐条确认后才参与计算。";
  if (errorCode === "STORAGE_FAILED")
    return "没有写入草稿。请检查磁盘空间后重新识别，仍然失败时请重启应用。";
  if (settledCodes.includes(errorCode)) return "没有写入草稿。";
  return "重新识别前，先看「待确认」里有没有新草稿。";
}

/** 把已提取的报价文字发给模型前的确认。 */
export function QuoteDialog({
  text,
  original,
  ...props
}: {
  /** 将发送的全文。文件由平台按预览发送它自己保存的同一份文字。 */
  text: string;
  original: Original;
  blocked: string;
  onStarted: (job: AgentJob) => void;
  onFailed: () => void;
  onOpenSettings: (page: SettingsPage) => void;
  onClose: () => void;
}) {
  const id = useId();
  return (
    <AgentJobDialog
      {...props}
      title="用模型识别报价"
      description="模型把原文整理成待确认草稿，一次最多 20 条。草稿附上原件，由负责人逐条核对。"
      start={(choice) => startAgentQuote(original, choice)}
    >
      {(vendor) => (
        <div className="space-y-1.5">
          <p id={`${id}-text`} className="font-medium">
            将发送给 {vendor} 的全文
          </p>
          <div
            role="region"
            aria-labelledby={`${id}-text`}
            tabIndex={0}
            className="max-h-56 overflow-y-auto rounded-md border bg-muted/40 p-3 leading-6 wrap-anywhere whitespace-pre-wrap outline-none focus-visible:ring-2 focus-visible:ring-ring dark:scheme-dark"
          >
            {text}
          </div>
          <p className="text-xs leading-5 text-muted-foreground">
            不发送原件文件和图片，也不使用表单里已填的字段。请确认其中没有客户或订单资料。
          </p>
        </div>
      )}
    </AgentJobDialog>
  );
}
