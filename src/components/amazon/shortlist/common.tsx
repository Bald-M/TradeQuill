import { type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  type Check,
  type LineView,
  type Metric,
  type P2Decision,
  type ParamRefView,
  type RiskView,
  type RuleCell,
  type RuleKey,
  type ShortlistRow,
  type CostSide,
  type SeasonValues,
} from "@/lib/amazon-ops";

/** 表格、出处和人工判定显示同一个品名。 */
export function productName(row: ShortlistRow) {
  return row.product.titleZh ?? row.title;
}

export const statusLabels: Record<RuleCell["status"], string> = {
  pass: "通过",
  review: "人工判断",
  pending: "待处理",
  exclude: "排除",
  missing: "缺数据",
  error: "数据有误",
  unavailable: "规则不可用",
  notApplicable: "不适用",
};

const conclusionLabels: Record<ShortlistRow["conclusion"]["status"], string> = {
  pass: "硬门槛通过",
  review: "需人工判断",
  pending: "待处理",
  exclude: "排除",
};

export const tierLabels: Record<string, string> = {
  midLarge: "中大市场",
  small: "小市场",
  micro: "微小市场",
};

export const p2Labels: Record<P2Decision, string> = {
  exclude: "排除",
  continueWithConditions: "有条件继续",
  needMoreInfo: "补资料",
};

/** 风险项现在的处理结果。版本对比里由平台写的文字用同一套说法。 */
export function riskStatus({ decision, status }: RiskView) {
  if (decision === "release") return "已放行";
  if (decision === "continueWithConditions") return "有条件继续";
  if (decision === "needMoreInfo") return "待补资料";
  if (status === "exclude") return "排除";
  if (status === "review") return "须复核";
  return status === "pass" ? "通过" : "待判定";
}

/** 标红的门槛：规则排除或须人工判断，且没有生效的放行。 */
export function failing(cell: RuleCell) {
  return (
    (cell.status === "exclude" || cell.status === "review") &&
    (!cell.override || cell.override.stale)
  );
}

const bandLabels: Record<string, string> = {
  review: "需人工判断",
  exclude: "超上限",
};

/** 垄断系数带区间文字，不只靠颜色区分。 */
export function share(value: { ratio: string; band: string }) {
  const band = bandLabels[value.band];
  return band ? `${percent(value.ratio)}（${band}）` : percent(value.ratio);
}

export function ruleFocus(
  row: Pick<ShortlistRow, "rules" | "metrics">,
  rule: RuleKey,
  label: string,
): Extract<Focus, { kind: "rule" }> {
  return {
    kind: "rule",
    label,
    cell: row.rules[rule],
    inputs: row.rules[rule].inputs
      .map((name) => row.metrics[name])
      .filter((metric): metric is Metric => Boolean(metric)),
  };
}

export function count(text: string) {
  const value = Number(text);
  return Number.isFinite(value) ? value.toLocaleString("en-US") : text;
}

export function percent(text: string) {
  const value = Number(text) * 100;
  return Number.isFinite(value) ? `${Number(value.toFixed(1))}%` : text;
}

export function shortTime(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export type Focus =
  | { kind: "evidence"; label: string; evidenceId: string; value?: string }
  | {
      kind: "parameter";
      label: string;
      parameter: Pick<ParamRefView, "id" | "version" | "table" | "key">;
    }
  | { kind: "tool"; label: string; tool: string; at: string }
  | { kind: "metric"; label: string; metric: Metric }
  | { kind: "rule"; label: string; cell: RuleCell; inputs: Metric[] }
  | { kind: "check"; label: string; check: Check }
  | { kind: "risk"; label: string; risk: RiskView; cell: RuleCell }
  | {
      kind: "calculation";
      label: string;
      /** 只引用参数、没有计算记录时为 null。 */
      calculationId: string | null;
      /** 只有报告三档情景的利润才给：单件成本取自哪次成本试算，早期版本没有记录时为 null。 */
      costCalculationId?: string | null;
      /** 对话回复里的数字只有计算编号，没有下面两项。 */
      value?: string;
      lines?: LineView[];
    }
  | {
      kind: "gate";
      label: string;
      status: string;
      reasons: string[];
      rules: { label: string; cell: RuleCell; inputs: Metric[] }[];
    }
  | {
      kind: "cost";
      label: string;
      side: CostSide;
      field?: Exclude<keyof SeasonValues, "months">;
      row: ShortlistRow;
      asOf: string;
    };

export function NumberButton({
  children,
  label,
  danger = false,
  onClick,
}: {
  children: ReactNode;
  label: string;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={`${label}：查看出处`}
      className={`rounded-sm px-1 text-left underline decoration-dotted underline-offset-4 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring/40 ${danger ? "text-destructive" : ""}`}
      onClick={(event) => {
        event.currentTarget.focus();
        onClick();
      }}
    >
      {children}
    </button>
  );
}

export const missingCell = <span className="text-muted-foreground">—</span>;
export const uncalculated = (
  <span className="text-muted-foreground">未计算</span>
);

export const th = "px-3 py-2 text-left text-xs font-medium whitespace-nowrap";
export const td = "px-3 py-2 align-top whitespace-nowrap";
export const tdWrap = "px-3 py-2 align-top wrap-anywhere";
export const pinned =
  "sticky left-0 z-10 w-40 min-w-40 max-w-40 border-r bg-card";
export const scroller =
  "relative scroll-pl-40 overflow-x-auto rounded-md border outline-none dark:scheme-dark focus-visible:ring-2 focus-visible:ring-ring";

export type OpenFocus = (focus: Focus) => void;

/** 跳到列组时保持当前产品可见，也可让键盘用户直接用左右键微调。 */
export function ColumnJumps({
  groups,
  table,
}: {
  groups: string[];
  table: React.RefObject<HTMLDivElement | null>;
}) {
  return (
    <div className="flex flex-wrap gap-1" role="group" aria-label="跳转到列组">
      {groups.map((label, index) => (
        <Button
          key={label}
          size="xs"
          variant="outline"
          onClick={() => {
            const box = table.current;
            const header = box?.querySelector<HTMLElement>(
              `[data-group="${index}"]`,
            );
            if (!box || !header) return;
            const width =
              box.querySelector<HTMLElement>("tbody th")?.offsetWidth ?? 0;
            box.scrollLeft = header.offsetLeft - width;
            box.focus({ preventScroll: true });
          }}
        >
          {label}
        </Button>
      ))}
    </div>
  );
}

// 长小数只在窄列中缩写，出处保留平台返回的完整十进制文本。
const decimals = new Intl.NumberFormat("en-US", { maximumFractionDigits: 4 });
export function displayMoney({
  amount,
  currency,
}: {
  amount: string;
  currency: string;
}) {
  if ((amount.split(".")[1]?.length ?? 0) <= 4) return `${amount} ${currency}`;
  const n = Number(amount);
  if (n !== 0 && Math.abs(n) < 0.0001)
    return `${n < 0 ? "−" : ""}<0.0001 ${currency}`;
  return `≈${decimals.format(n)} ${currency}`;
}

export function seasonText(
  value: SeasonValues[Exclude<keyof SeasonValues, "months" | "sizeTier">],
) {
  return typeof value === "string" ? percent(value) : displayMoney(value);
}

export function ConclusionText({ row }: { row: ShortlistRow }) {
  const { status } = row.conclusion;
  return (
    <span
      className={
        status === "exclude" || status === "review"
          ? "text-destructive"
          : status === "pending"
            ? "text-muted-foreground"
            : ""
      }
    >
      {conclusionLabels[status]}
    </span>
  );
}
