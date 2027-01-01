import { useEffect, useId, useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import {
  actorLabel,
  errorText,
  getCalculationSource,
  getEvidence,
  listParams,
  type Evidence,
  type CalculationSource,
  type LineView,
  type Metric,
  type P2Decision,
  type ParamVersion,
  type RuleCell,
  type ShortlistRow,
} from "@/lib/amazon-ops";
import {
  statusLabels,
  p2Labels,
  count,
  riskStatus,
  shortTime,
  type Focus,
  seasonText,
} from "./common";

type Source =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | { kind: "evidence"; evidence: Evidence }
  | { kind: "calculation"; calculation: CalculationSource }
  | { kind: "parameter"; parameter: ParamVersion | undefined };
type ParameterFocus = Extract<Focus, { kind: "parameter" }>["parameter"];

export function Provenance({
  focus,
  closed = false,
  onClose,
  children,
}: {
  focus: Focus;
  /** 任务已定款或已砍，不能再测算首批方案。只有成本的出处用得到。 */
  closed?: boolean;
  onClose: () => void;
  /** 打开的一方已经知道的内容，排在出处前面。 */
  children?: React.ReactNode;
}) {
  const heading = useRef<HTMLHeadingElement>(null);

  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-foreground/20" />
        <Dialog.Content
          aria-describedby={undefined}
          className="fixed top-1/2 left-1/2 z-50 max-h-[85vh] w-[min(40rem,90vw)] -translate-x-1/2 -translate-y-1/2 space-y-3 overflow-y-auto rounded-xl border bg-card px-5 pb-5 text-sm leading-6 wrap-anywhere text-card-foreground shadow-lg"
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            heading.current?.focus();
          }}
          onCloseAutoFocus={(event) => event.preventDefault()}
        >
          <div className="sticky top-0 flex items-center justify-between gap-3 border-b bg-card py-3">
            <Dialog.Title
              ref={heading}
              tabIndex={-1}
              className="text-base font-semibold outline-none"
            >
              出处：{focus.label}
            </Dialog.Title>
            <Dialog.Close asChild>
              <Button size="sm" variant="ghost">
                关闭
              </Button>
            </Dialog.Close>
          </div>
          {children}
          {focus.kind === "evidence" && (
            <>
              {focus.value && (
                <p className="font-medium tabular-nums">{focus.value}</p>
              )}
              <SourceDetail evidenceId={focus.evidenceId} />
            </>
          )}
          {focus.kind === "parameter" && (
            <SourceDetail parameter={focus.parameter} />
          )}
          {focus.kind === "tool" && (
            <p>
              {`平台工具当场计算：${focus.tool}，${shortTime(focus.at)}。没有单独存档，再次提问会重新计算。`}
            </p>
          )}
          {focus.kind === "metric" && <MetricSource metric={focus.metric} />}
          {focus.kind === "check" && (
            <>
              <p>
                {focus.check.passed ? "✓ 符合" : "✗ 不符合"}：
                {focus.check.reason}
              </p>
              <p className="text-muted-foreground">
                判断：{actorLabel(focus.check.updatedBy)} ·{" "}
                {shortTime(focus.check.updatedAt)}
              </p>
            </>
          )}
          {focus.kind === "risk" && (
            <>
              <p>
                {focus.risk.level ?? "未分级"} · {focus.risk.code}
                {focus.risk.note && `；备注：${focus.risk.note}`}
              </p>
              <p>状态：{riskStatus(focus.risk)}</p>
              {focus.risk.decidedReason && (
                <p>
                  判定：
                  {p2Labels[focus.risk.decision as P2Decision] ??
                    focus.risk.decision}
                  ，理由：
                  {focus.risk.decidedReason}
                </p>
              )}
              <p className="text-muted-foreground">
                最近更新：{actorLabel(focus.risk.updatedBy)} ·{" "}
                {shortTime(focus.risk.updatedAt)}
              </p>
              <SourceDetail evidenceId={focus.risk.evidenceId} />
              <Breakdown lines={focus.cell.lines} />
            </>
          )}
          {focus.kind === "rule" && (
            <>
              <RuleDetail cell={focus.cell} />
              <InputSources inputs={focus.inputs} />
            </>
          )}
          {focus.kind === "calculation" && (
            <>
              {focus.value && (
                <p className="font-medium tabular-nums">{focus.value}</p>
              )}
              {focus.calculationId && (
                <SourceDetail calculationId={focus.calculationId} />
              )}
              {focus.costCalculationId !== undefined && (
                <p>
                  {focus.costCalculationId
                    ? `单件成本取自成本试算 ${focus.costCalculationId}`
                    : "这一版没有记录单件成本取自哪次成本试算和用到的参数版本，可以看同一版「各渠道淡旺季成本与利润」里的单件完整成本。"}
                </p>
              )}
              <Breakdown lines={focus.lines ?? []} />
            </>
          )}
          {focus.kind === "gate" && (
            <>
              <p>结论：{focus.status}</p>
              {focus.reasons.length > 0 && (
                <ul className="list-disc pl-5">
                  {focus.reasons.map((reason) => (
                    <li key={reason}>{reason}</li>
                  ))}
                </ul>
              )}
              {focus.rules.map((rule) => (
                <section key={rule.label} className="space-y-2 border-t pt-3">
                  <h3 className="font-medium">{rule.label}</h3>
                  <RuleDetail cell={rule.cell} />
                  <InputSources inputs={rule.inputs} />
                </section>
              ))}
            </>
          )}
          {focus.kind === "cost" && (
            <>
              <p>
                计划发货日 {focus.asOf} ·{" "}
                {focus.row.cost.channel ?? "未选择渠道"} · 平台按生效参数试算
              </p>
              {focus.side.message && (
                <p
                  className={
                    focus.side.status === "expired"
                      ? "rounded bg-warning p-2 text-warning-foreground"
                      : "text-muted-foreground"
                  }
                >
                  {focus.side.message}
                </p>
              )}
              {focus.field && focus.side.values && (
                <p className="font-medium tabular-nums">
                  {exactValue(focus.side.values[focus.field], focus.field)}
                </p>
              )}
              {focus.field === "storage" && focus.side.values && (
                <div>
                  <p className="font-medium">整批逐月仓储费</p>
                  {focus.side.values.months.map((month) => (
                    <p key={month.month}>
                      {month.month} · {seasonText(month.total)}
                    </p>
                  ))}
                </div>
              )}
              <FirstBatchCost plan={focus.row.firstBatch} closed={closed} />
              <InputSources
                inputs={[
                  "weight",
                  "length",
                  "width",
                  "height",
                  "price",
                  "purchase_price",
                ]
                  .map((name) => focus.row.metrics[name])
                  .filter(Boolean)}
              />
              <Breakdown lines={focus.side.lines} />
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** 按推荐的分批方案算出，和上面这次试算的渠道、发货日无关，所以单列并附自己的出处。 */
function FirstBatchCost({
  plan,
  closed,
}: {
  plan: ShortlistRow["firstBatch"];
  closed: boolean;
}) {
  const id = useId();
  return (
    <div
      role="group"
      aria-labelledby={id}
      className="space-y-1 rounded-lg border p-3"
    >
      <p id={id} className="font-medium">
        首批方案单件完整成本（含预计在库仓储费）
      </p>
      {plan ? (
        <>
          <p className="tabular-nums">
            {plan.completePerUnit.amount} {plan.completePerUnit.currency}
          </p>
          <p className="text-muted-foreground">
            {count(String(plan.units))} 件，分 {plan.batches} 批 ·{" "}
            {shortTime(plan.calculatedAt)} 保存
          </p>
          {closed ? (
            // 补货计划不列已结束任务的候选，不指过去。
            <p>
              任务已结束，这是最后保存的方案
              {plan.finalizable ? "" : "，不可定款"}。
            </p>
          ) : plan.stale ? (
            <p className="rounded bg-warning p-2 text-warning-foreground">
              方案已过期，请到「补货计划」查看原因并重新测算。
            </p>
          ) : (
            !plan.finalizable && <p>这个方案不可定款，原因见「补货计划」。</p>
          )}
          <Collapsible>
            <CollapsibleTrigger asChild>
              <Button variant="outline" size="sm">
                查看方案出处
              </Button>
            </CollapsibleTrigger>
            <CollapsibleContent className="mt-2">
              <SourceDetail calculationId={plan.calculationId} />
            </CollapsibleContent>
          </Collapsible>
        </>
      ) : (
        <p className="text-muted-foreground">尚未测算首批方案</p>
      )}
    </div>
  );
}

function exactValue(
  value:
    | string
    | {
        amount: string;
        currency: string;
        equivalent?: { amount: string; currency: string } | null;
      },
  field: string,
) {
  if (typeof value === "string")
    return field === "sizeTier" ? value : `原始比率 ${value}`;
  return `${value.amount} ${value.currency}${value.equivalent ? ` · ${value.equivalent.amount} ${value.equivalent.currency}` : ""}`;
}

function InputSources({ inputs }: { inputs: Metric[] }) {
  if (!inputs.length) return null;
  // 同一条证据可同时提供重量与三边等多个数值。只取一次出处，逐项保留写入信息。
  const groups = new Map<string, Metric[]>();
  for (const metric of inputs) {
    const id = metric.evidenceId ?? metric.calculationId ?? metric.id;
    const group = groups.get(id) ?? [];
    group.push(metric);
    groups.set(id, group);
  }
  return (
    <div className="space-y-3">
      <p className="font-medium">输入数据</p>
      {[...groups].map(([id, group]) => (
        <div key={id} className="border-l-2 pl-3">
          {group.map((metric) => (
            <p key={metric.id}>
              <span className="font-mono text-xs">{metric.name}</span> ·{" "}
              {metric.value} {metric.unit} · {actorLabel(metric.updatedBy)} ·{" "}
              {shortTime(metric.updatedAt)}
            </p>
          ))}
          <SourceDetail
            evidenceId={group[0].evidenceId}
            calculationId={group[0].calculationId}
          />
        </div>
      ))}
    </div>
  );
}

function MetricSource({ metric }: { metric: Metric }) {
  return (
    <>
      <p>
        数值：{metric.value}
        {metric.unit && ` ${metric.unit}`}；写入：
        {actorLabel(metric.updatedBy)} · {shortTime(metric.updatedAt)}
      </p>
      <SourceDetail
        evidenceId={metric.evidenceId}
        calculationId={metric.calculationId}
      />
    </>
  );
}

export function SourceDetail({
  evidenceId = null,
  calculationId = null,
  parameter = null,
}: {
  evidenceId?: string | null;
  calculationId?: string | null;
  parameter?: ParameterFocus | null;
}) {
  const [source, setSource] = useState<Source | null>(null);
  const [attempt, retry] = useState(0);
  const parameterId = parameter?.id;
  const parameterVersion = parameter?.version;

  useEffect(() => {
    let active = true;
    if (!evidenceId && !calculationId && !parameterId) {
      setSource(null);
      return;
    }
    setSource({ kind: "loading" });
    const fetch = evidenceId
      ? getEvidence(evidenceId).then(
          (evidence) => ({ kind: "evidence", evidence }) as Source,
        )
      : calculationId
        ? getCalculationSource(calculationId).then(
            (calculation) => ({ kind: "calculation", calculation }) as Source,
          )
        : listParams().then(
            (all) =>
              ({
                kind: "parameter",
                parameter: all.find(
                  (p) => p.id === parameterId && p.version === parameterVersion,
                ),
              }) as Source,
          );
    fetch
      .then((next) => active && setSource(next))
      .catch(
        (error) =>
          active && setSource({ kind: "failed", message: errorText(error) }),
      );
    return () => {
      active = false;
    };
  }, [evidenceId, calculationId, parameterId, parameterVersion, attempt]);

  if (source?.kind === "loading")
    return (
      <p role="status" className="text-muted-foreground">
        正在读取出处…
      </p>
    );
  if (source?.kind === "failed")
    return (
      <p role="alert" className="text-destructive">
        读取出处失败：{source.message}{" "}
        <Button variant="outline" size="sm" onClick={() => retry(attempt + 1)}>
          重试
        </Button>
      </p>
    );
  if (source?.kind === "evidence")
    return (
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        <dt className="text-muted-foreground">来源</dt>
        <dd>
          {source.evidence.source} · {source.evidence.tool}
        </dd>
        <dt className="text-muted-foreground">取数时间</dt>
        <dd>{shortTime(source.evidence.fetchedAt)}</dd>
        <dt className="text-muted-foreground">执行</dt>
        <dd>
          {actorLabel(source.evidence.requestedBy)} · 电脑{" "}
          {source.evidence.device} · 消耗 {source.evidence.quotaUsed} 次
        </dd>
      </dl>
    );
  if (source?.kind === "calculation")
    return (
      <p>
        平台计算（{source.calculation.kind}，{source.calculation.asOf}）·{" "}
        {actorLabel(source.calculation.calculatedBy)} ·{" "}
        {shortTime(source.calculation.calculatedAt)} ·
        {source.calculation.paramRefs.map(paramText).join("；") || "未引用参数"}
      </p>
    );
  if (source?.kind === "parameter" && parameter) {
    const record = source.parameter;
    const name = `${parameter.table}/${parameter.key}`;
    if (!record)
      return (
        <p className="text-muted-foreground">
          找不到这个参数版本（{name} 第 {parameter.version} 版）。
        </p>
      );
    return (
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        <dt className="text-muted-foreground">参数</dt>
        <dd>{name}</dd>
        <dt className="text-muted-foreground">版本</dt>
        <dd>
          第 {record.version} 版{record.status === "voided" && "（已作废）"}
        </dd>
        <dt className="text-muted-foreground">生效期</dt>
        <dd>
          {record.effectiveFrom} 起
          {record.effectiveTo && `，至 ${record.effectiveTo} 前`}
        </dd>
        <dt className="text-muted-foreground">录入</dt>
        <dd>{actorLabel(record.enteredBy)}</dd>
        <dt className="text-muted-foreground">确认</dt>
        <dd>
          {record.confirmedBy && record.confirmedAt
            ? `${actorLabel(record.confirmedBy)} · ${shortTime(record.confirmedAt)}`
            : "未确认"}
        </dd>
      </dl>
    );
  }
  return !evidenceId && !calculationId ? (
    <p className="text-muted-foreground">没有关联的证据或计算记录。</p>
  ) : null;
}

export function paramText(param: LineView["params"][number]) {
  return `${param.table}/${param.key} 第 ${param.version} 版（${param.effectiveFrom} 起${param.effectiveTo ? `，至 ${param.effectiveTo} 前` : ""}）`;
}

function RuleDetail({ cell }: { cell: RuleCell }) {
  return (
    <div className="space-y-2">
      <p>
        结论：{statusLabels[cell.status]}
        {cell.override &&
          (cell.override.stale
            ? `（放行已失效：${cell.override.reason}）`
            : `（已放行：${cell.override.reason}）`)}
        {cell.reasons.length > 0 && `；${cell.reasons.join("；")}`}
      </p>
      {cell.missing.length > 0 && <p>缺少指标：{cell.missing.join("、")}</p>}
      <Breakdown lines={cell.lines} />
    </div>
  );
}

export function Breakdown({ lines }: { lines: LineView[] }) {
  const versions = [
    ...new Map(
      lines
        .flatMap((line) => line.params)
        .map((p) => [`${p.id}:${p.version}`, p]),
    ).values(),
  ];
  if (!lines.length) return null;
  return (
    <div className="space-y-2">
      <details open={lines.length <= 12}>
        <summary className="cursor-pointer font-medium">
          平台计算明细（{lines.length} 项）
        </summary>
        <ul className="list-disc pl-5">
          {lines.map((line, index) => (
            <li key={index}>
              {line.item}：{line.value}
              {line.unit && ` ${line.unit}`}
            </li>
          ))}
        </ul>
      </details>
      {versions.length > 0 && (
        <div className="space-y-1 text-muted-foreground">
          <p className="font-medium text-foreground">计算规则与参数版本</p>
          {versions.map((p) => (
            <p key={p.id + ":" + p.version}>{paramText(p)}</p>
          ))}
        </div>
      )}
    </div>
  );
}
