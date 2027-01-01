import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { ConfirmationDialog } from "@/components/backup/ConfirmationDialog";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import { errorText, type LineView } from "@/lib/amazon-ops";
import type {
  Band,
  Figure,
  Gate,
  GateStatus,
  GateView,
  ReportContent,
  ReportFirstBatch,
  ReportVersion,
  Verdict,
} from "@/lib/amazon-reports";
import { fillingOutside } from "@/lib/focus";
import { decimal, units } from "../replenishment/format";
import {
  count,
  displayMoney,
  NumberButton,
  percent,
  ruleFocus,
  type Focus,
  type OpenFocus,
} from "../shortlist/common";

export const gateLabels: Record<GateStatus, string> = {
  pass: "通过",
  review: "需人工判断",
  pending: "待处理",
  exclude: "未通过",
  notStarted: "未开始",
};

export const bandLabels: Record<Band, string> = {
  strong: "强推荐",
  conditional: "有条件通过",
  needsEvidence: "补证或降级",
  eliminated: "淘汰",
};

export const verdictLabels: Record<Verdict, string> = {
  keep: "留",
  undecided: "待定",
  drop: "砍",
};

export const originLabels: Record<ReportVersion["origin"], string> = {
  review: "进入待评审时生成",
  rateUpdate: "费率重算后生成",
  manual: "手动生成",
};

export const seasonLabels = { offPeak: "淡季", peak: "旺季" } as const;

const stateLabels = {
  missing: "缺数据",
  unavailable: "未计算",
  error: "数据有误",
} as const;

export function gateNames(gates: GateView[], codes: Gate[]) {
  return codes
    .map((code) => `${code} ${gates.find((g) => g.gate === code)!.label}`)
    .join("、");
}

export function figureText({
  value,
  unit,
}: {
  value: string | null;
  unit: string;
}) {
  if (value === null) return "缺数据";
  if (unit === "USD" || unit === "CNY")
    return displayMoney({ amount: value, currency: unit });
  if (unit === "比例") return percent(value);
  if (unit === "件") return `${count(value)} 件`;
  return unit ? `${value} ${unit}` : value;
}

type Sources = Pick<ReportContent, "rules" | "metrics">;

/** `lines` 只在一组数字共用一份明细时传入，例如成本矩阵的一格。 */
export function figureFocus(
  figure: Extract<Figure, { state: "ready" }>,
  label: string,
  content: Sources,
  lines?: LineView[],
): Focus {
  const { source, value, unit } = figure;
  if (source.kind === "metric")
    return { kind: "metric", label, metric: source.metric };
  if (source.kind === "rule") return ruleFocus(content, source.rule, label);
  const original =
    unit === "比例" ? `原始比率 ${value}` : `${value} ${unit}`.trim();
  if (source.kind === "evidence")
    return {
      kind: "evidence",
      label,
      evidenceId: source.evidenceId,
      value: original,
    };
  return {
    kind: "calculation",
    label,
    calculationId: source.calculationId,
    costCalculationId: /^scenario\.\w+\.(base|stressed)\./.test(figure.key)
      ? (source.costCalculationId ?? null)
      : undefined,
    value: original,
    lines: lines ?? source.lines,
  };
}

/** 报告里的一个数字：算得出就能点开出处，缺数据写原因，不显示成 0。 */
export function FigureValue({
  figure,
  name,
  content,
  lines,
  signed = false,
  onFocus,
}: {
  figure: Figure;
  /** 读屏名称，要能单独说清是哪个数字。 */
  name: string;
  content: Sources;
  lines?: LineView[];
  /** 正数带加号，用于变动幅度。 */
  signed?: boolean;
  onFocus: OpenFocus;
}) {
  if (figure.state !== "ready")
    return (
      <span
        data-figure
        className={
          figure.state === "error"
            ? "text-destructive"
            : "text-muted-foreground"
        }
      >
        {stateLabels[figure.state]}
        {figure.reason && (
          <span className="block text-xs leading-5 whitespace-normal">
            {figure.reason}
          </span>
        )}
      </span>
    );
  const text = `${signed && Number(figure.value) > 0 ? "+" : ""}${figureText(figure)}`;
  return (
    <span data-figure className="tabular-nums">
      <NumberButton
        label={`${name} ${text}`}
        onClick={() => onFocus(figureFocus(figure, name, content, lines))}
      >
        {text}
      </NumberButton>
      {figure.estimated && (
        <span className="text-xs whitespace-nowrap text-muted-foreground">
          估算
        </span>
      )}
    </span>
  );
}

type PlanField = "units" | "batches" | "peak" | "cap" | "completePerUnit";

/** 首批备货方案里的一个数字，取位与补货计划页一致。 */
export function planText(plan: ReportFirstBatch, field: PlanField) {
  if (field === "units") return units(plan.units);
  if (field === "batches") return `${plan.batches} 批`;
  const { value, unit } = plan[field];
  return `${decimal(value)} ${unit}`;
}

/** 点开看方案的计算记录，金额在那里给出完整数值。 */
export function PlanFigure({
  plan,
  field,
  label,
  onFocus,
}: {
  plan: ReportFirstBatch;
  field: PlanField;
  label: string;
  onFocus: OpenFocus;
}) {
  const figure = plan[field];
  const text = planText(plan, field);
  return (
    <span className="tabular-nums">
      <NumberButton
        label={`${label} ${text}`}
        onClick={() =>
          onFocus({
            kind: "calculation",
            label: `首批备货方案 · ${label}`,
            calculationId: plan.calculationId,
            value:
              typeof figure === "number"
                ? text
                : `${figure.value} ${figure.unit}`,
            lines: plan.lines,
          })
        }
      >
        {text}
      </NumberButton>
    </span>
  );
}

/** 报告页的一块内容。标题可获得焦点，供页内跳转使用。 */
export function Block({
  id,
  title,
  action,
  children,
}: {
  id: string;
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section aria-labelledby={id}>
      <Card className="shadow-none">
        <CardContent className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2
              id={id}
              tabIndex={-1}
              className="scroll-mt-4 rounded-sm text-base font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              {title}
            </h2>
            {action}
          </div>
          {children}
        </CardContent>
      </Card>
    </section>
  );
}

/** 表格是否比可视区宽。系统可能不显示滚动条，放不下时要写明可以左右滚动。 */
export function useOverflow() {
  const [overflows, setOverflows] = useState(false);
  const area = useCallback((box: HTMLDivElement) => {
    const observer = new ResizeObserver(() =>
      setOverflows(box.scrollWidth > box.clientWidth),
    );
    // 内容变宽时可视区不变，所以里面的表格也要看。
    observer.observe(box);
    observer.observe(box.firstElementChild!);
    return () => {
      observer.disconnect();
      setOverflows(false);
    };
  }, []);
  return [area, overflows] as const;
}

export const scrollHint = (
  <span className="font-normal text-muted-foreground">
    （窗口较窄时可左右滚动）
  </span>
);

/** 整页同一时间只开一个表单。 */
export interface Editor {
  form: string;
  /** 正在读取或上次刷新失败，旧内容只供查看。 */
  readOnly: boolean;
  open: (form: string, opener: HTMLElement) => void;
  close: () => void;
  /** 写入成功后调用：收起表单并重读。刷新失败返回 false，不再重复提交。 */
  saved: (reportId?: string) => Promise<boolean>;
  /** 重读当前这一版，表单和已填的内容不动。刷新失败返回 false。 */
  reload: () => Promise<boolean>;
}

export function EditButton({
  editor,
  form,
  blocked = false,
  children,
  "aria-label": label,
}: {
  editor: Editor;
  form: string;
  blocked?: boolean;
  children: ReactNode;
  "aria-label"?: string;
}) {
  // 保存后焦点会回到这里，此时仍在重读，不能用 disabled 让焦点丢失。
  const disabled = editor.readOnly || blocked;
  return (
    <Button
      size="sm"
      variant="outline"
      className="aria-disabled:opacity-50"
      aria-label={label}
      aria-expanded={editor.form === form}
      aria-disabled={disabled}
      onClick={(event) => {
        if (!disabled) editor.open(form, event.currentTarget);
      }}
    >
      {children}
    </Button>
  );
}

/** 不能保存的原因。每次都是新对象，同一句连续出现时也会重新聚焦。 */
interface Problem {
  message: string;
  /** 出错输入框的 id，用 FieldProblem 把原因写在它下面；没有指明时写在表单底部。 */
  field?: string;
  /** 等平台回答之后才知道，用户可能已经在对话栏里输入，那时不移动焦点。 */
  late?: boolean;
}

/** 页面上没有对应的输入框时不指明，原因写在表单底部。 */
const located = (field?: string) =>
  field && document.getElementById(field) ? field : undefined;

/** 报告页各表单共用的提交：校验、写入、收起并重读。 */
export function useReportForm<T>({
  id,
  dirty,
  check,
  submit,
  editor,
  onSaved = () => editor.saved(),
}: {
  /** 输入框 id 的前缀，后面是「-」和提交的参数名，平台拒绝时按这个名字找到输入框。 */
  id: string;
  dirty: boolean;
  /** 返回要提示的问题，没有问题返回空字符串。 */
  check: () => string | Problem;
  submit: () => Promise<T>;
  editor: Editor;
  onSaved?: (result: T) => Promise<boolean>;
}) {
  const errorId = useId();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  // 选“保存后离开”时，要等上一张表单存完才打开这一张，用户可能已经在别处输入。
  const [autoFocus] = useState(() => !fillingOutside());
  /** 有问题时显示并返回 false。 */
  const valid = () => {
    const found = check();
    const next = typeof found === "string" ? { message: found } : found;
    setProblem(next.message ? { ...next, field: located(next.field) } : null);
    return !next.message;
  };
  /**
   * leaving 表示选了“保存后离开”。没有存下时总要移到问题上：WebKit 会先把焦点还给
   * 上一个输入框，不代表用户在那里输入。
   */
  const save = async (leaving = false) => {
    if (busy || !valid()) return false;
    setBusy(true);
    let result: T;
    try {
      result = await submit();
    } catch (failure) {
      const field = (failure as { field?: string } | null)?.field;
      setProblem({
        message: errorText(failure),
        field: field && located(`${id}-${field}`),
        late: !leaving,
      });
      setBusy(false);
      return false;
    }
    return onSaved(result);
  };
  /** 标出出错的输入框，读屏时一并读出原因。 */
  const invalid = (field: string) =>
    problem?.field === field && {
      "aria-invalid": true,
      "aria-describedby": errorId,
    };
  return {
    busy,
    dirty,
    problem,
    /** 打开时能不能把焦点移进表单。 */
    autoFocus,
    errorId,
    invalid,
    valid,
    save,
    discard: editor.close,
  };
}

/** 出错输入框下面的原因。 */
export function FieldProblem({
  form,
  field,
}: {
  form: Pick<ReturnType<typeof useReportForm>, "problem" | "errorId">;
  field: string;
}) {
  if (form.problem?.field !== field) return null;
  return (
    <p id={form.errorId} role="alert" className="text-sm text-destructive">
      {form.problem.message}
    </p>
  );
}

export function ReportForm({
  form,
  title,
  submitLabel,
  confirmation,
  children,
}: {
  form: Omit<ReturnType<typeof useReportForm>, "invalid">;
  title: string;
  submitLabel: string;
  confirmation?: { title: string; description: string; confirmLabel: string };
  children: ReactNode;
}) {
  const id = useId();
  const area = useRef<HTMLFormElement>(null);
  const alert = useRef<HTMLParagraphElement>(null);
  const submitRef = useRef<HTMLButtonElement>(null);
  const [question, setQuestion] = useState<{
    leaving: boolean;
    resolve: (saved: boolean | PromiseLike<boolean>) => void;
  } | null>(null);
  const answer = (confirmed: boolean) => {
    setQuestion(null);
    // 确认时立即进入保存状态，同时禁用离开页面的操作。
    question?.resolve(confirmed && form.save(question.leaving));
  };
  // “保存后离开”要等二次确认和写入都成功。取消、写入失败或重读失败都留在原页。
  const onSubmit = async (leaving = false) => {
    if (form.busy || question) return false;
    if (confirmation) {
      if (!form.valid()) return false;
      return new Promise<boolean>((resolve) =>
        setQuestion({ leaving, resolve }),
      );
    }
    return form.save(leaving);
  };
  const { problem } = form;
  // 保存时输入框会禁用而失去焦点，出错后要把人带回问题所在。
  useEffect(() => {
    if (!problem || (problem.late && fillingOutside(area.current))) return;
    const field = problem.field && document.getElementById(problem.field);
    (field || alert.current)?.focus();
  }, [problem]);
  useUnsavedChanges({
    dirty: form.dirty,
    busy: form.busy,
    save: () => onSubmit(true),
    discard: form.discard,
  });
  return (
    <form
      ref={area}
      aria-labelledby={id}
      noValidate
      className="space-y-3 rounded-md border bg-muted/30 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        void onSubmit();
      }}
    >
      <p id={id} className="text-sm font-medium">
        {title}
      </p>
      <fieldset
        disabled={form.busy}
        className="min-w-0 space-y-3 [&_textarea]:scroll-my-2"
        onFocus={({ target }) => {
          // 小窗口里 WebView 可能只滚到多行输入框的第一行，留出焦点框的空间。
          if (target instanceof HTMLTextAreaElement)
            target.scrollIntoView?.({ block: "nearest" });
        }}
      >
        {children}
      </fieldset>
      {problem && !problem.field && (
        <p
          ref={alert}
          tabIndex={-1}
          role="alert"
          className="rounded-sm text-sm text-destructive outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {problem.message}
        </p>
      )}
      <div className="flex gap-2">
        <Button
          ref={submitRef}
          type="submit"
          size="sm"
          aria-disabled={form.busy}
        >
          {form.busy ? "正在处理…" : submitLabel}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={form.busy}
          onClick={form.discard}
        >
          取消
        </Button>
      </div>
      {confirmation && (
        <ConfirmationDialog
          {...confirmation}
          open={!!question}
          returnFocus={submitRef}
          busy={false}
          onCancel={() => answer(false)}
          onConfirm={() => answer(true)}
        />
      )}
    </form>
  );
}
