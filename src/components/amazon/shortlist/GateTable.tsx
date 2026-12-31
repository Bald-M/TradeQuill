import { Fragment, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  useGuardedNavigation,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import {
  actorLabel,
  errorText,
  revokeOverride,
  ruleLabels,
  type P2Decision,
  type RuleKey,
  type ShortlistRow,
  type ShortlistView,
  type ShortlistOptions,
} from "@/lib/amazon-ops";
import { fillingOutside } from "@/lib/focus";
import {
  statusLabels,
  tierLabels,
  p2Labels,
  failing,
  productName,
  share,
  ruleFocus,
  count,
  percent,
  shortTime,
  type Focus,
  NumberButton,
  missingCell,
  th,
  td,
  tdWrap,
  pinned,
  scroller,
  ColumnJumps,
  ConclusionText,
} from "./common";
import { OverrideForm, P2Form } from "./ReviewForms";

function RuleButton({
  row,
  rule,
  children,
  onFocus,
}: {
  row: ShortlistRow;
  rule: RuleKey;
  children: ReactNode;
  onFocus: (focus: Focus) => void;
}) {
  const cell = row.rules[rule];
  const plain =
    cell.status === "missing" ||
    cell.status === "error" ||
    cell.status === "unavailable";
  return (
    <div className="space-y-0.5">
      <NumberButton
        label={`${productName(row)} ${ruleLabels[rule]}`}
        danger={rule !== "concentration" && failing(cell)}
        onClick={() =>
          onFocus(
            ruleFocus(row, rule, `${productName(row)} · ${ruleLabels[rule]}`),
          )
        }
      >
        {plain ? statusLabels[cell.status] : children}
      </NumberButton>
      {cell.override && (
        <p className="text-xs text-muted-foreground">
          {cell.override.stale ? "放行已失效" : "已放行"}
        </p>
      )}
    </div>
  );
}

type Editing =
  | { kind: "override"; rowId: string }
  | { kind: "legacy"; reviewId: string; rowId?: never }
  | { kind: "p2"; rowId: string; riskId: string }
  | null;

export function GateTable({
  view,
  options,
  readOnly,
  onFocus,
  onChanged,
}: {
  view: ShortlistView;
  options: ShortlistOptions;
  readOnly: boolean;
  onFocus: (focus: Focus) => void;
  onChanged: () => Promise<boolean>;
}) {
  const [editing, setEditing] = useState<Editing>(null);
  const table = useRef<HTMLDivElement>(null);
  const guard = useGuardedNavigation();
  const opener = useRef<HTMLElement | null>(null);
  const edit = (next: Editing, button: HTMLButtonElement) =>
    guard(() => {
      opener.current = button;
      setRowError(null);
      setEditing(next);
    });
  const close = () => {
    setEditing(null);
    const button = opener.current;
    if (button?.isConnected && !fillingOutside(button.closest("section")))
      button.focus();
  };
  const [rowError, setRowError] = useState<{
    rowId: string;
    message: string;
  } | null>(null);
  const [busyId, setBusyId] = useState("");
  useUnsavedChanges({ dirty: false, busy: !!busyId, save: async () => false });
  const afterSave = () => {
    // 写入已完成，刷新失败时留在本页重试读取，不能再次提交。
    close();
    return onChanged();
  };
  return (
    <section aria-labelledby="shortlist-gates" className="space-y-2">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 id="shortlist-gates" className="text-base font-semibold">
          市场与竞争硬门槛
        </h2>
        <ColumnJumps
          groups={["市场", "竞争", "风险", "判定与放行"]}
          table={table}
        />
      </div>
      <p className="text-xs text-muted-foreground">
        表中按计划发货日试算，进入报告时按当天的风险规则复核。P2
        风险须逐条判定，待判定和补资料期间不能进入报告。
      </p>
      {view.legacyP2.map((review) => {
        const candidate = view.rows.find((r) => r.id === review.candidateId);
        const source = review.evidenceId;
        const canDecide = !review.inconsistent && !review.decision;
        return (
          <div
            key={review.id}
            className="space-y-2 rounded-md border p-3 text-sm"
          >
            <div className="flex flex-wrap items-center gap-3">
              <span className="font-medium">历史 P2 · {review.label}</span>
              {review.inconsistent ? (
                <span className="text-destructive">
                  候选归属或判定记录有误，暂时不能进入报告。请核对原始数据。
                </span>
              ) : (
                <span>
                  {candidate
                    ? `${productName(candidate)} · ${candidate.asin}`
                    : "尚未关联候选"}
                </span>
              )}
              {source && (
                <NumberButton
                  label="历史 P2 依据"
                  onClick={() =>
                    onFocus({
                      kind: "evidence",
                      label: "历史 P2 依据",
                      evidenceId: source,
                    })
                  }
                >
                  查看依据
                </NumberButton>
              )}
              {review.decision && (
                <span
                  className={
                    review.decision === "exclude" ? "text-destructive" : ""
                  }
                >
                  {p2Labels[review.decision]} · {review.reason}
                </span>
              )}
              {canDecide && (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={readOnly || !!busyId}
                  onClick={(e) =>
                    edit(
                      { kind: "legacy", reviewId: review.id },
                      e.currentTarget,
                    )
                  }
                >
                  去判定历史 P2
                </Button>
              )}
            </div>
            {editing?.kind === "legacy" &&
              editing.reviewId === review.id &&
              canDecide && (
                <fieldset disabled={readOnly}>
                  <P2Form
                    row={candidate}
                    risk={review}
                    legacyRows={view.rows}
                    asOf={view.asOf}
                    onClose={close}
                    onSaved={afterSave}
                  />
                </fieldset>
              )}
          </div>
        );
      })}
      <div
        ref={table}
        role="region"
        tabIndex={0}
        aria-labelledby="shortlist-gates"
        className={scroller}
      >
        <table className="w-full border-collapse text-sm">
          <thead className="bg-muted/60">
            <tr className="border-b">
              <th scope="col" className={`${th} ${pinned}`}>
                品名
              </th>
              <th scope="col" data-group="0" className={th}>
                市场分层（Top100 月销）
              </th>
              <th scope="col" className={th}>
                Top5 目标月销
              </th>
              <th scope="col" data-group="1" className={th}>
                垄断 L / 品牌 / 卖家
              </th>
              <th scope="col" className={th}>
                CPC×倍数 vs 售价
              </th>
              <th scope="col" className={th}>
                自营 Top5
              </th>
              <th scope="col" className={th}>
                微小市场财务
              </th>
              <th scope="col" data-group="2" className={th}>
                风险分级
              </th>
              <th scope="col" data-group="3" className={th}>
                结论与处理
              </th>
            </tr>
          </thead>
          <tbody>
            {view.rows.map((row) => {
              const r = row.rules;
              const market = r.market.details;
              const conc = r.concentration.details;
              const cpc = r.cpc.details;
              const retail = r.amazonRetail.details;
              const pendingP2 = row.risks.filter(
                (risk) =>
                  risk.level === "P2" &&
                  (risk.decision === "undecided" ||
                    risk.decision === "needMoreInfo"),
              );
              // 一条门槛同时只有一条放行；失效的放行须先撤销。
              const releasable = (Object.keys(ruleLabels) as RuleKey[]).filter(
                (rule) =>
                  !r[rule].override &&
                  (rule === "risk"
                    ? row.risks.some(
                        (risk) =>
                          (risk.level === "P0" || risk.level === "P1") &&
                          risk.status === "exclude",
                      )
                    : failing(r[rule])),
              );
              const overrides = (Object.keys(ruleLabels) as RuleKey[])
                .map((rule) => r[rule].override)
                .filter((o): o is NonNullable<typeof o> => o !== null);
              const open =
                editing?.rowId === row.id &&
                (editing.kind === "override"
                  ? releasable.length > 0
                  : pendingP2.some((risk) => risk.id === editing.riskId));
              return (
                <Fragment key={row.id}>
                  <tr className="border-b">
                    <th
                      scope="row"
                      className={`${tdWrap} ${pinned} text-left font-medium`}
                    >
                      {productName(row)}
                      <span
                        className="block font-mono text-xs font-normal text-muted-foreground"
                        aria-label={row.asin}
                      >
                        {row.marketplace} · {row.asin}
                      </span>
                    </th>
                    <td className={td}>
                      <RuleButton row={row} rule="market" onFocus={onFocus}>
                        {market &&
                          `${tierLabels[market.tier]} · ${count(market.top100Units)}`}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      {market?.targetUnits ? (
                        <NumberButton
                          label={`${productName(row)} Top5 目标月销`}
                          onClick={() =>
                            onFocus(
                              ruleFocus(
                                row,
                                "market",
                                `${productName(row)} · Top5 目标与情景`,
                              ),
                            )
                          }
                        >
                          {count(market.targetUnits)} 件
                        </NumberButton>
                      ) : (
                        missingCell
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-44`}>
                      <RuleButton
                        row={row}
                        rule="concentration"
                        onFocus={onFocus}
                      >
                        {conc &&
                          [conc.listing, conc.brand, conc.seller].map(
                            (part, index) => (
                              <Fragment key={index}>
                                {index > 0 && " / "}
                                <span
                                  className={
                                    failing(r.concentration) &&
                                    ["review", "exclude"].includes(part.band)
                                      ? "text-destructive"
                                      : ""
                                  }
                                >
                                  {share(part)}
                                </span>
                              </Fragment>
                            ),
                          )}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      <RuleButton row={row} rule="cpc" onFocus={onFocus}>
                        {cpc &&
                          `$${cpc.cpc} × ${cpc.multiplier} = $${cpc.cpcMultiple} ${cpc.withinPrice ? "<" : "≥"} $${cpc.price}`}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      <RuleButton
                        row={row}
                        rule="amazonRetail"
                        onFocus={onFocus}
                      >
                        {retail &&
                          `${retail.retailInTop5}${r.amazonRetail.status === "pass" ? "" : ` · ${statusLabels[r.amazonRetail.status]}`}`}
                      </RuleButton>
                    </td>
                    <td className={`${tdWrap} min-w-48`}>
                      {r.finance.status === "notApplicable" ? (
                        missingCell
                      ) : (
                        <RuleButton row={row} rule="finance" onFocus={onFocus}>
                          {r.finance.details ? (
                            <>
                              <span className="block">
                                流程毛利 / 净利{" "}
                                {percent(r.finance.details.workflowGross)} /{" "}
                                {percent(r.finance.details.workflowNet)}
                              </span>
                              <span className="block">
                                盈亏平衡{" "}
                                {percent(r.finance.details.breakEvenGross)} /{" "}
                                {percent(r.finance.details.breakEvenNet)}
                              </span>
                              <span className="block">
                                {r.finance.details.paybackDays} 天 ·{" "}
                                {r.finance.details.investmentCny} CNY
                              </span>
                            </>
                          ) : (
                            statusLabels[r.finance.status]
                          )}
                        </RuleButton>
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-40`}>
                      {row.risks.length === 0 ? (
                        r.risk.status === "pass" ? (
                          "—"
                        ) : (
                          statusLabels[r.risk.status]
                        )
                      ) : (
                        <ul className="space-y-0.5">
                          {row.risks.map((risk) => (
                            <li key={risk.id}>
                              <NumberButton
                                label={`${productName(row)} 风险 ${risk.label}`}
                                danger={
                                  risk.status === "exclude" ||
                                  risk.status === "pending"
                                }
                                onClick={() =>
                                  onFocus({
                                    kind: "risk",
                                    label: `${productName(row)} · 风险 ${risk.label}`,
                                    risk,
                                    cell: r.risk,
                                  })
                                }
                              >
                                {risk.level ?? "未知级别"} {risk.label}
                                {risk.level === "P2" &&
                                risk.decision !== "undecided"
                                  ? ` · ${p2Labels[risk.decision as P2Decision]}`
                                  : ""}
                              </NumberButton>
                            </li>
                          ))}
                        </ul>
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-72 max-w-96`}>
                      <div className="space-y-1">
                        <p>
                          <ConclusionText row={row} />
                          {row.conclusion.reasons.length > 0 && (
                            <span className="text-xs leading-5 text-muted-foreground">
                              · {row.conclusion.reasons.join("，")}
                            </span>
                          )}
                        </p>
                        <div className="flex flex-wrap gap-1.5">
                          {pendingP2.map((risk) => (
                            <Button
                              key={risk.id}
                              size="sm"
                              variant="outline"
                              disabled={readOnly || !!busyId}
                              aria-expanded={
                                editing?.kind === "p2" &&
                                editing.riskId === risk.id
                              }
                              onClick={(event) =>
                                edit(
                                  {
                                    kind: "p2",
                                    rowId: row.id,
                                    riskId: risk.id,
                                  },
                                  event.currentTarget,
                                )
                              }
                            >
                              {risk.decision === "needMoreInfo"
                                ? "重新判定"
                                : "去判定"}{" "}
                              {risk.label}
                            </Button>
                          ))}
                          {releasable.length > 0 && (
                            <Button
                              size="sm"
                              variant="outline"
                              disabled={readOnly || !!busyId}
                              aria-expanded={
                                open && editing.kind === "override"
                              }
                              onClick={(event) =>
                                edit(
                                  { kind: "override", rowId: row.id },
                                  event.currentTarget,
                                )
                              }
                            >
                              放行
                            </Button>
                          )}
                        </div>
                        {overrides.map((o) => (
                          <p
                            key={o.id}
                            className="text-xs text-muted-foreground"
                          >
                            {o.stale
                              ? `放行已失效（数据或规则已变化，撤销后重新判断）·${ruleLabels[o.rule]}`
                              : `已放行${ruleLabels[o.rule]}`}
                            ：{o.reason}（{actorLabel(o.updatedBy)} ·{" "}
                            {shortTime(o.updatedAt)}）{" "}
                            <button
                              type="button"
                              className="underline underline-offset-4 hover:text-foreground aria-disabled:opacity-50"
                              aria-disabled={!!busyId}
                              disabled={readOnly && !busyId}
                              aria-label={`撤销放行${ruleLabels[o.rule]}`}
                              onClick={() =>
                                guard(async () => {
                                  if (busyId || readOnly) return;
                                  setEditing(null);
                                  setBusyId(o.id);
                                  setRowError(null);
                                  try {
                                    await revokeOverride(o);
                                    await onChanged();
                                  } catch (error) {
                                    setRowError({
                                      rowId: row.id,
                                      message: errorText(error),
                                    });
                                  } finally {
                                    setBusyId("");
                                  }
                                })
                              }
                            >
                              撤销
                            </button>
                          </p>
                        ))}
                        {rowError?.rowId === row.id && (
                          <p role="alert" className="text-xs text-destructive">
                            {rowError.message}
                          </p>
                        )}
                      </div>
                    </td>
                  </tr>
                  {open && (
                    <tr className="border-b bg-muted/30">
                      <td colSpan={9} className="p-3">
                        <fieldset
                          disabled={readOnly}
                          className="sticky left-3 w-[min(30rem,55vw)]"
                        >
                          {editing.kind === "override" ? (
                            <OverrideForm
                              key={releasable.join(",")}
                              options={options}
                              row={row}
                              rules={releasable}
                              asOf={view.asOf}
                              onClose={close}
                              onSaved={afterSave}
                            />
                          ) : (
                            <P2Form
                              key={editing.riskId}
                              row={row}
                              risk={row.risks.find(
                                (risk) => risk.id === editing.riskId,
                              )!}
                              asOf={view.asOf}
                              onClose={close}
                              onSaved={afterSave}
                            />
                          )}
                        </fieldset>
                      </td>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
