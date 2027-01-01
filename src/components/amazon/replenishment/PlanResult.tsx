import { useId, useState, type ReactNode } from "react";
import {
  ChevronDown,
  CircleCheck,
  CircleX,
  Lock,
  TriangleAlert,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { actorLabel } from "@/lib/amazon-ops";
import type { BatchPlan, FirstBatch, PlanInput } from "@/lib/first-batch";
import {
  count,
  displayMoney,
  scroller,
  shortTime,
  td,
  tdWrap,
  th,
} from "../shortlist/common";
import { Breakdown, SourceDetail, paramText } from "../shortlist/Provenance";
import { CashCurve } from "./CashCurve";
import { decimal, money, planName, units } from "./format";

export function PlanResult({
  result,
  closedReason,
  outdated,
  onFill,
}: {
  result: FirstBatch;
  /** 不能再保存方案的原因，这时只写保存时的结论。 */
  closedReason: string | null;
  /** 表单在这次计算之后又改过。 */
  outdated: boolean;
  onFill: ((units: number) => void) | null;
}) {
  const id = useId();
  const { plan } = result;
  const reminders = plan.issues.filter(({ blocking }) => !blocking);
  return (
    <section aria-labelledby={id} className="grid min-w-0 gap-6">
      <div className="space-y-3">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h3 id={id} className="text-base font-medium">
            {result.calculationId ? "已保存的方案" : "试算结果（未保存）"}
          </h3>
          {result.calculatedAt && result.calculatedBy && (
            <p className="text-muted-foreground">
              {shortTime(result.calculatedAt)} ·{" "}
              {actorLabel(result.calculatedBy)}保存
            </p>
          )}
        </div>
        {outdated && (
          <p className="rounded-lg bg-warning px-3 py-2 text-warning-foreground">
            表单已改动，下面仍是改动前的结果，请重新试算。
          </p>
        )}
        {closedReason ? (
          <LastPlan plan={plan} reason={closedReason} />
        ) : (
          <Conclusion result={result} onFill={onFill} />
        )}
        <dl className="grid grid-cols-2 gap-3 xl:grid-cols-4">
          <Figure label="总件数" value={units(plan.units)}>
            {result.orderOn} 下单，{result.readyOn} 备齐
          </Figure>
          <Figure label="批次" value={`${plan.batches.length} 批`}>
            {planName(plan)}
          </Figure>
          <Figure label="资金占用最高点" value={money(plan.peak)}>
            {plan.peakOn}，上限 {money(result.cap)}
            <br />
            保守销量下最高 {money(plan.conservativePeak)}
          </Figure>
          <Figure label="单件完整成本" value={money(plan.completePerUnit)}>
            含预计在库仓储费 {money(plan.storagePerUnit)}
          </Figure>
        </dl>
      </div>

      <Part title="提醒">
        {reminders.length === 0 ? (
          <p className="text-muted-foreground">没有需要留意的提醒。</p>
        ) : (
          <ul className="list-disc space-y-1 pl-5 leading-6">
            {reminders.map((issue, index) => (
              <li key={index}>{issue.message}</li>
            ))}
          </ul>
        )}
      </Part>

      <Part title="分批发货计划">
        <BatchTable result={result} />
      </Part>

      <Part title="资金占用曲线（CNY，正常销量）">
        <CashCurve result={result} />
      </Part>

      <Part title="方案对比">
        <Comparison result={result} />
      </Part>

      <Sources result={result} />
    </section>
  );
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="grid min-w-0 gap-2">
      <h4 className="font-medium">{title}</h4>
      {children}
    </div>
  );
}

function Figure({
  label,
  value,
  children,
}: {
  label: string;
  value: string;
  children: ReactNode;
}) {
  return (
    <div className="min-w-0 rounded-lg border p-3">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="mt-1 text-lg font-semibold tabular-nums">{value}</dd>
      <dd className="mt-1 text-xs leading-5 text-muted-foreground tabular-nums">
        {children}
      </dd>
    </div>
  );
}

/** 产品已定款或任务已结束后，不再说能不能定款，也不给调整方向。 */
function LastPlan({ plan, reason }: { plan: BatchPlan; reason: string }) {
  const id = useId();
  const blocking = plan.issues.filter((issue) => issue.blocking);
  return (
    <div className="flex gap-3 rounded-lg border p-4">
      <Lock className="mt-0.5 size-5 shrink-0" aria-hidden="true" />
      <div className="min-w-0 space-y-1 leading-6">
        <p className="font-medium">{reason}</p>
        <p id={id} className="text-muted-foreground">
          这是最后保存的方案，保存时
          {blocking.length ? "有阻止定款的问题：" : "没有阻止定款的问题。"}
        </p>
        {blocking.length > 0 && (
          <ul aria-labelledby={id} className="list-disc space-y-1 pl-5">
            {blocking.map((issue, index) => (
              <li key={index}>{issue.message}</li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

function Conclusion({
  result,
  onFill,
}: {
  result: FirstBatch;
  onFill: ((units: number) => void) | null;
}) {
  if (result.stale)
    return (
      <div className="flex gap-3 rounded-lg bg-warning p-4 text-warning-foreground">
        <TriangleAlert className="mt-0.5 size-5 shrink-0" aria-hidden="true" />
        <div className="space-y-1 leading-6">
          <p className="font-medium">已过期，需要重新测算</p>
          <p>{result.staleReason}</p>
          <p>保存时的结论：{result.finalizable ? "可定款" : "不可定款"}。</p>
        </div>
      </div>
    );
  if (result.finalizable)
    return (
      <div className="flex gap-3 rounded-lg border p-4">
        <CircleCheck className="mt-0.5 size-5 shrink-0" aria-hidden="true" />
        <div className="space-y-1 leading-6">
          <p className="font-medium">可定款</p>
          <p className="text-muted-foreground">
            没有阻止定款的问题。是否定款仍由人决定。
          </p>
        </div>
      </div>
    );
  const { affordableUnits, suggestions } = result;
  return (
    <div className="flex gap-3 rounded-lg border border-destructive/30 bg-destructive/10 p-4">
      <CircleX
        className="mt-0.5 size-5 shrink-0 text-destructive"
        aria-hidden="true"
      />
      <div className="min-w-0 space-y-2 leading-6">
        <p className="font-medium text-destructive">不可定款</p>
        <ul className="list-disc space-y-1 pl-5">
          {result.plan.issues
            .filter(({ blocking }) => blocking)
            .map((issue, index) => (
              <li key={index}>{issue.message}</li>
            ))}
        </ul>
        {suggestions.length > 0 && (
          <>
            <p>可以这样调整：</p>
            <ul className="list-disc space-y-1 pl-5">
              {suggestions.map((text) => (
                <li key={text}>{text}</li>
              ))}
            </ul>
          </>
        )}
        {affordableUnits !== null && (
          <div className="flex flex-wrap items-center gap-3">
            <span>
              不超上限最多可下 {units(affordableUnits)}
              {affordableUnits === result.plan.units && "，需调整拆法或渠道"}。
            </span>
            {onFill && affordableUnits !== result.plan.units && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => onFill(affordableUnits)}
              >
                填入 {units(affordableUnits)}
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

const small = "text-xs leading-5 text-muted-foreground";
const dash = <span className="text-muted-foreground">—</span>;

function BatchTable({ result }: { result: FirstBatch }) {
  const { plan } = result;
  const paid = result.events.filter(
    ({ on, amount }) => on === result.orderOn && amount.startsWith("-"),
  );
  return (
    <div
      role="region"
      aria-label="分批发货计划，可左右滚动"
      tabIndex={0}
      className={scroller}
    >
      <table className="w-full tabular-nums">
        <caption className="sr-only">分批发货计划</caption>
        <thead className="bg-muted/60">
          <tr>
            {[
              "批次",
              "下单 / 发出",
              "最晚发出",
              "渠道",
              "件数",
              "预计上架",
              "覆盖",
              "本批资金",
            ].map((label) => (
              <th key={label} scope="col" className={th}>
                {label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          <tr className="border-t">
            <th scope="row" className={`${td} text-left font-medium`}>
              采购下单
            </th>
            <td className={td}>{result.orderOn}</td>
            <td className={td}>{dash}</td>
            <td className={td}>{dash}</td>
            <td className={td}>
              {units(plan.units)}
              <p className={small}>先到自己仓库</p>
            </td>
            <td className={td}>{dash}</td>
            <td className={td}>{dash}</td>
            <td className={td}>
              {paid.length
                ? paid.map((event, index) => (
                    <p key={index}>
                      {event.label}{" "}
                      {money({
                        amount: event.amount.slice(1),
                        currency: "CNY",
                      })}
                    </p>
                  ))
                : dash}
            </td>
          </tr>
          {plan.batches.map((batch) => (
            <tr key={batch.number} className="border-t">
              <th scope="row" className={`${td} text-left font-medium`}>
                第 {batch.number} 批
              </th>
              <td className={td}>
                {batch.shipOn}
                <p className={small}>
                  {batch.labelBy ? `${batch.labelBy} 前贴完标` : "工厂已贴标"}
                </p>
              </td>
              <td className={td}>
                {batch.latestShipOn ?? (batch.number === 1 ? "备齐即发" : dash)}
              </td>
              <td className={`${tdWrap} min-w-28`}>{batch.channel}</td>
              <td className={td}>
                {units(batch.units)}
                <p className={small}>
                  {batch.cartons} 箱 · 计费 {count(batch.billable.value)}{" "}
                  {batch.billable.unit}
                </p>
              </td>
              <td className={td}>
                {batch.shelfOn}
                <p className={small}>{batch.arriveOn} 签收</p>
              </td>
              <td className={td}>
                够卖 {Number(Number(batch.coverDays).toFixed(1))} 天
                <p className={small}>上架后 {batch.daysToSell} 天卖完</p>
                <p className={small}>{batch.soldOutOn} 售罄</p>
              </td>
              <td className={`${tdWrap} min-w-64 xl:min-w-44`}>
                {money(batch.funds)}
                <p className={`${small} flex flex-wrap gap-x-2`}>
                  {(
                    [
                      ["货款", batch.purchase],
                      ["国内处理", batch.handling],
                      ["头程", batch.freight],
                      ["关税", batch.duty],
                      ["入库配置", batch.placement],
                    ] as const
                  ).map(([label, { amount }]) => (
                    <span key={label} className="whitespace-nowrap">
                      {label} {decimal(amount)}
                    </span>
                  ))}
                </p>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Comparison({ result }: { result: FirstBatch }) {
  const { plan, alternatives, baseline, skipped } = result;
  // 推荐方案和一次全部发出也可能出现在各拆法的最佳方案里，同一方案只列一行。
  const same = (a: BatchPlan, b: BatchPlan) =>
    JSON.stringify(a) === JSON.stringify(b);
  const rows = [
    plan,
    ...alternatives.filter(
      (row) => !same(row, plan) && (!baseline || !same(row, baseline)),
    ),
    ...(baseline && !same(plan, baseline) ? [baseline] : []),
  ];
  return (
    <>
      <div
        role="region"
        aria-label="方案对比，可左右滚动"
        tabIndex={0}
        className={scroller}
      >
        <table className="w-full tabular-nums">
          <caption className="sr-only">方案对比</caption>
          <thead className="bg-muted/60">
            <tr>
              {[
                "方案",
                "各批件数与渠道",
                "单件完整成本",
                "单件在库仓储费",
                "资金占用最高点",
                "断货天数",
                "检查",
              ].map((label) => (
                <th key={label} scope="col" className={th}>
                  {label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, index) => {
              const blocking = row.issues.filter((issue) => issue.blocking);
              // 同一种提醒会逐批重复，平台排序只算一次，这里跟着算。
              const kinds = new Set(
                row.issues
                  .filter((issue) => !issue.blocking)
                  .map((issue) => issue.code),
              ).size;
              return (
                <tr key={index} className="border-t">
                  <th
                    scope="row"
                    className={`${tdWrap} min-w-36 text-left font-medium`}
                  >
                    {planName(row)}
                    {row === plan ? (
                      <Badge className="mt-1 flex">
                        {result.finalizable ? "推荐" : "相对最优"}
                      </Badge>
                    ) : (
                      row === baseline && (
                        <Badge variant="outline" className="mt-1 flex">
                          对比
                        </Badge>
                      )
                    )}
                  </th>
                  <td className={`${tdWrap} min-w-64 xl:min-w-40`}>
                    {row.batches.map((batch) => (
                      <p key={batch.number}>
                        {units(batch.units)} · {batch.channel}
                      </p>
                    ))}
                  </td>
                  <td className={td}>{money(row.completePerUnit)}</td>
                  <td className={td}>{money(row.storagePerUnit)}</td>
                  <td className={td}>
                    {money(row.peak)}
                    <p className={small}>{row.peakOn}</p>
                  </td>
                  <td className={td}>
                    正常 {row.stockOutDays.expected} 天
                    <p className={small}>
                      乐观 {row.stockOutDays.optimistic} 天 · 保守{" "}
                      {row.stockOutDays.conservative} 天
                    </p>
                  </td>
                  <td className={`${tdWrap} min-w-64 xl:min-w-48`}>
                    {blocking.length ? (
                      <>
                        <p className="text-destructive">
                          {blocking.length} 项阻止定款
                        </p>
                        <ul className="list-disc pl-5">
                          {blocking.map((issue, index) => (
                            <li key={index}>{issue.message}</li>
                          ))}
                        </ul>
                      </>
                    ) : (
                      "没有阻止项"
                    )}
                    <p className={small}>
                      {kinds ? `${kinds} 种提醒` : "没有提醒"}
                    </p>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <p className={small}>
        选方案时先比阻止项个数，少的优先。个数相同时，不超资金上限的优先，都超上限时最高占用低的优先。再依次比提醒种类数和单件完整成本，取低的。仍相同时取批次少的。
      </p>
      {skipped.length > 0 && (
        <div className={small}>
          <p>没有参与比较的渠道或拆法：</p>
          <ul className="list-disc pl-5">
            {skipped.map((reason) => (
              <li key={reason}>{reason}</li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

const origins: Record<PlanInput["origin"], string> = {
  evidence: "证据",
  param: "参数表",
  rule: "按规则推算",
  manual: "人工填写",
};

/** 日销和倍数常常除不尽，存档留完整的商，显示沿用「≈」写法。 */
function shorten<Row extends { value: string; unit: string }>(row: Row): Row {
  if (!["倍", "件/天", "件"].includes(row.unit)) return row;
  const value = displayMoney({ amount: row.value, currency: "" }).trim();
  return { ...row, value };
}

function Sources({ result }: { result: FirstBatch }) {
  const [open, setOpen] = useState(false);
  // 同一份证据可同时提供重量、尺寸和售价，只取一次出处。
  const byEvidence = new Map<string, PlanInput[]>();
  for (const input of result.inputs)
    if (input.evidenceId)
      byEvidence.set(input.evidenceId, [
        ...(byEvidence.get(input.evidenceId) ?? []),
        input,
      ]);
  const row = (input: PlanInput, index: number) => (
    <p key={index}>
      {input.label}：{shorten(input).value} {input.unit} ·{" "}
      {origins[input.origin]}
      {input.reference && ` · ${paramText(input.reference)}`}
    </p>
  );
  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <CollapsibleTrigger asChild>
        <Button variant="outline">
          <ChevronDown
            aria-hidden="true"
            className={open ? "rotate-180" : undefined}
          />
          输入与来源（{result.inputs.length} 项输入，{result.lines.length}{" "}
          行计算明细）
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent className="mt-3 space-y-4 rounded-lg border p-4 leading-6 wrap-anywhere">
        <div role="group" aria-label="输入数据" className="space-y-3">
          <p className="font-medium">输入数据</p>
          {[...byEvidence].map(([evidenceId, inputs]) => (
            <div key={evidenceId} className="border-l-2 pl-3">
              {inputs.map(row)}
              <SourceDetail evidenceId={evidenceId} />
            </div>
          ))}
          <div>
            {result.inputs.filter((input) => !input.evidenceId).map(row)}
          </div>
        </div>
        <Breakdown lines={result.lines.map(shorten)} />
      </CollapsibleContent>
    </Collapsible>
  );
}
