import { invoke } from "@tauri-apps/api/core";
import type { Stage } from "@/lib/amazon-ops";
import { toolLabels, type ModelChoice } from "@/lib/chat";
import type { Original, Revision } from "@/lib/logistics-rates";

export type AgentJobStatus =
  "running" | "succeeded" | "failed" | "cancelled" | "interrupted";

/** 内置 Agent 的一次后台运行：选品任务或报价识别。 */
export interface AgentJob extends ModelChoice {
  id: string;
  kind: "task" | "quote";
  /** 报价识别没有任务。 */
  taskId: string | null;
  status: AgentJobStatus;
  /** 当前业务库能确认这次运行已放回任务。识别报价没有租约。 */
  released: boolean;
  /** 只在选品任务运行中有值，结束后以看板为准。 */
  stage: Stage | null;
  /** 已完成的模型请求轮数。 */
  rounds: number;
  /** 最近一次调用的平台工具。 */
  lastTool: string | null;
  /** 已结算的估算费用，美元十进制文本。null 表示有请求没有单价或用量待核实。 */
  costUsd: string | null;
  errorCode: string | null;
  startedAt: string;
  /** 应用退出而中断时为空：不知道准确时间。 */
  finishedAt: string | null;
  /** 报价识别写入的待确认记录，选品任务为空。 */
  records: Revision[];
}

export interface AgentJobs {
  running: AgentJob | null;
  /** 每个任务最近一次运行，加上最近一次报价识别。 */
  latest: AgentJob[];
}

/** `notes` 是补充资料，只随这次运行发送，不保存。 */
export function startAgentTask(
  taskId: string,
  choice: ModelChoice,
  allowSource: boolean,
  notes: string,
): Promise<AgentJob> {
  return invoke<AgentJob>("start_agent_task", {
    taskId,
    choice,
    allowSource,
    notes,
  });
}

/** 文件只传预览编号，发送的是平台提取并保存的文字。 */
export function startAgentQuote(
  original: Original,
  choice: ModelChoice,
): Promise<AgentJob> {
  return invoke<AgentJob>("start_agent_quote", { original, choice });
}

/** 已经结束时也返回成功。 */
export function stopAgentJob(id: string): Promise<void> {
  return invoke("stop_agent_job", { id });
}

export function listAgentJobs(taskIds: string[]): Promise<AgentJobs> {
  return invoke<AgentJobs>("list_agent_jobs", { taskIds });
}

/** 与平台登记的名称一致。任务指定给它时，后台任务才能领取。 */
export const BUILTIN_AGENT = "内置 Agent";

/** 只读工具沿用对话里的说法。 */
export const jobToolLabels: Record<string, string> = {
  ...toolLabels,
  task_claim: "领取任务",
  source_query: "联网查询卖家精灵",
  candidates_submit: "提交候选",
  price_1688_submit: "提交采购价",
  report_section_submit: "提交报告段落",
  task_progress: "更新任务进度",
  task_fail: "报告任务异常",
  quote_draft_submit: "提交报价草稿",
};

const reasons: Record<string, string> = {
  TASK_FAILED: "任务被标记为异常",
  SETTINGS_CHANGED: "设置、密钥或数据库有变化",
  AGENT_DISABLED: "内置 Agent 已停用",
  MODEL_BUDGET_EXCEEDED: "每月费用上限不够下一次请求",
  MODEL_CAP_REQUIRED: "每月费用上限被取消",
  MODEL_PRICE_MISSING: "所选模型没有当日生效的单价",
  MODEL_USAGE_UNAVAILABLE: "读不到模型用量或单价，不能继续计费",
  ROUND_LIMIT: "达到一次运行的轮数上限",
  TIME_LIMIT: "达到一次运行的时长上限",
  PROVIDER_ERROR: "模型厂商返回错误",
  REFUSED: "模型拒绝回答",
  OUTPUT_LIMIT: "模型输出过长，被截断",
  LEASE_LOST: "任务被暂停、改派、重跑或取消，或锁定到期",
  NO_SUBMISSION: "模型停下来，但没有提交结果",
  PRICE_MISSING: "缺少采购价",
  HUMAN_REVIEW_REQUIRED: "有风险要先由人核对",
  TOOL_FAILED: "同一个平台工具连续三轮因同一原因失败",
  STORAGE_FAILED: "本机数据库读写失败",
  VALUE_NOT_IN_TEXT: "模型两次给出原文没有的数字或日期",
  PREVIEW_EXPIRED: "原件预览已更换或失效",
};

/** 已结束的运行的结果和原因，不带句号。任务或草稿怎么处理由所在页面补充。 */
export function jobResult({ kind, status, errorCode, records }: AgentJob) {
  if (status === "succeeded")
    return kind === "task"
      ? "已提交报告草稿，待评审"
      : `已生成 ${records.length} 条待确认草稿`;
  if (status === "interrupted") return "应用退出，运行中断";
  const label =
    errorCode === "LEASE_LOST"
      ? "已结束"
      : status === "cancelled"
        ? "已停止"
        : "失败";
  if (!errorCode || errorCode === "STOPPED") return label;
  return `${label}：${reasons[errorCode] ?? `原因代码 ${errorCode}`}`;
}

/** 正常收尾时选品任务会放回，报价识别没有写入草稿。换库后还须核对 released。 */
export const settledCodes: readonly (string | null)[] = [
  "STOPPED",
  "SETTINGS_CHANGED",
  "AGENT_DISABLED",
  "MODEL_BUDGET_EXCEEDED",
  "MODEL_CAP_REQUIRED",
  "MODEL_PRICE_MISSING",
  "MODEL_USAGE_UNAVAILABLE",
  "ROUND_LIMIT",
  "TIME_LIMIT",
  "PROVIDER_ERROR",
  "REFUSED",
  "OUTPUT_LIMIT",
  "NO_SUBMISSION",
  "PRICE_MISSING",
  "HUMAN_REVIEW_REQUIRED",
  "TOOL_FAILED",
  "STORAGE_FAILED",
  "VALUE_NOT_IN_TEXT",
  "PREVIEW_EXPIRED",
];

/** 只显示平台给出的错误。其他错误可能带本机路径，换成统一说法。 */
export function jobError(error: unknown): {
  code: string | null;
  message: string;
} {
  if (
    error &&
    typeof error === "object" &&
    "code" in error &&
    "message" in error &&
    typeof error.code === "string" &&
    typeof error.message === "string"
  )
    return { code: error.code, message: error.message };
  return { code: null, message: "操作失败，请重试。" };
}
