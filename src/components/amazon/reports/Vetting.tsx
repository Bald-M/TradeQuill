import { useEffect, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input, Textarea } from "@/components/ui/input";
import { useNavigationSaving } from "@/components/ui/unsaved-changes";
import { actorLabel, errorText } from "@/lib/amazon-ops";
import {
  finalizeCandidate,
  updateVettingItem,
  type Finalization,
  type ReportFirstBatch,
  type ReportView,
  type VettingItem,
} from "@/lib/amazon-reports";
import { units } from "../replenishment/format";
import { NumberButton, shortTime, type OpenFocus } from "../shortlist/common";
import {
  Block,
  EditButton,
  FieldProblem,
  gateNames,
  PlanFigure,
  planText,
  ReportForm,
  useReportForm,
  type Editor,
} from "./common";
import { accessReasons, OwnerConfirm } from "./ReviewPanel";

export function Vetting({
  report,
  editor,
}: {
  report: ReportView;
  editor: Editor;
}) {
  const { vetting, lockedReason, decision } = report;
  const otherVersion = decision && decision.reportId !== report.version.id;
  return (
    <Block id="report-vetting" title="定款前排雷清单">
      {vetting.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          结论为「留」之后，平台按清单参数自动生成。
        </p>
      ) : (
        <>
          {otherVersion && (
            <p className="text-sm text-muted-foreground">
              这份清单针对第 {decision.reportNo} 版，只供查看。
              {report.latest && "请在本版重新确认「留」后再更新清单。"}
            </p>
          )}
          <p className="text-sm">
            已完成 {vetting.filter((item) => item.done).length} /{" "}
            {vetting.length}
          </p>
          <ul className="divide-y rounded-md border">
            {vetting.map((item) => (
              <li key={item.id} className="space-y-2 p-3 text-sm">
                <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
                  <span className="mr-auto font-medium">
                    {item.done ? "✓ 已完成" : "○ 未完成"} · {item.label}
                  </span>
                  <EditButton
                    editor={editor}
                    form={`vetting:${item.id}`}
                    blocked={!!lockedReason || !!otherVersion}
                    aria-label={`更新「${item.label}」`}
                  >
                    更新
                  </EditButton>
                </div>
                {item.note && (
                  <p className="leading-6 whitespace-pre-wrap wrap-anywhere">
                    {item.note}
                  </p>
                )}
                <p className="text-xs text-muted-foreground">
                  {actorLabel(item.updatedBy)} · {shortTime(item.updatedAt)}
                </p>
                {editor.form === `vetting:${item.id}` && (
                  <VettingForm item={item} editor={editor} />
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </Block>
  );
}

function VettingForm({ item, editor }: { item: VettingItem; editor: Editor }) {
  const id = useId();
  const [done, setDone] = useState(item.done);
  const [note, setNote] = useState(item.note);
  const recalculate = item.code === "recalculate";
  const form = useReportForm({
    id,
    dirty: done !== item.done || note.trim() !== item.note,
    check: () =>
      recalculate && done && !note.trim()
        ? {
            field: `${id}-note`,
            message: "请填写备注，写明按哪一版报告核对了利润。",
          }
        : "",
    submit: () =>
      updateVettingItem({
        id: item.id,
        version: item.version,
        done,
        note: note.trim(),
      }),
    editor,
  });
  return (
    <ReportForm form={form} title={item.label} submitLabel="保存">
      {recalculate && (
        <p className="text-xs leading-5 text-muted-foreground">
          拿样后如报价或费率有变，先用「生成新版本」重算，再在备注写明核对的版本。样品实重和新报价目前不能在这里录入。
        </p>
      )}
      <label className="flex items-center gap-2 text-sm">
        <Checkbox
          autoFocus={form.autoFocus}
          checked={done}
          onChange={(event) => setDone(event.target.checked)}
        />
        已完成
      </label>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-note`} className="text-sm font-medium">
          备注
        </label>
        <Textarea
          id={`${id}-note`}
          {...form.invalid(`${id}-note`)}
          maxLength={1000}
          value={note}
          onChange={(event) => setNote(event.target.value)}
        />
        <FieldProblem form={form} field={`${id}-note`} />
      </div>
    </ReportForm>
  );
}

/** 平台把方案的原因合成一句，方案下面已经逐条列出，这里只指过去。 */
const planBlockers: Record<string, string> = {
  planStale: "首批方案已过期，原因见下方。",
  planNotFinalizable: "首批方案有阻止项，原因见下方。",
};

export function HandoffPanel({
  report,
  title,
  editor,
  onOpenPlan,
  onFocus,
}: {
  report: ReportView;
  title: string;
  editor: Editor;
  onOpenPlan: () => void;
  onFocus: OpenFocus;
}) {
  const { access, blockers, finalization, handoff } = report;
  const denied = accessReasons[access];
  return (
    <Block
      id="report-handoff"
      title="定款交接"
      action={
        !finalization && (
          <EditButton
            editor={editor}
            form="finalize"
            blocked={blockers.length > 0 || !!denied}
          >
            定款
          </EditButton>
        )
      }
    >
      {finalization ? (
        <Stored
          finalization={finalization}
          onOpenPlan={onOpenPlan}
          onFocus={onFocus}
        />
      ) : (
        <>
          {denied && <p className="text-sm text-muted-foreground">{denied}</p>}
          {blockers.length > 0 && (
            <div className="space-y-1 text-sm">
              <p className="font-medium">还不能定款：</p>
              <ul className="list-disc space-y-1 pl-5">
                {blockers.map(({ code, message }) => (
                  <li key={code + message}>{planBlockers[code] ?? message}</li>
                ))}
              </ul>
            </div>
          )}
          <Plan
            plan={handoff.plan}
            closed={handoff.closed}
            onOpen={onOpenPlan}
            onFocus={onFocus}
          />
          {editor.form === "finalize" && (
            <FinalizeForm report={report} title={title} editor={editor} />
          )}
        </>
      )}
      <p className="text-xs leading-5 text-muted-foreground">
        交接内容是对标竞品名单和首批备货方案。竞品跟踪和动态补货尚未实现，这里只保存内容，不会自动推送。
      </p>
    </Block>
  );
}

function Plan({
  plan,
  closed = false,
  onOpen,
  onFocus,
}: {
  plan: ReportFirstBatch | null;
  /** 任务已结束，不能再保存新方案。 */
  closed?: boolean;
  /** 打开补货计划页的这个候选。 */
  onOpen: () => void;
  onFocus: OpenFocus;
}) {
  const id = useId();
  // 写入期间不能离开这一页；定款要重算，可能要几秒。
  const saving = useNavigationSaving();
  return (
    <div className="space-y-2">
      <h3 className="text-sm font-medium">首批备货方案</h3>
      {plan ? (
        <>
          {closed && (
            <p className="text-sm">任务已结束，这是最后保存的方案。</p>
          )}
          {(plan.stale || !plan.finalizable) && (
            <div className="space-y-1 text-sm">
              <p id={id}>
                {plan.stale ? "方案已过期，需要重新测算：" : "方案不可定款："}
              </p>
              <ul aria-labelledby={id} className="list-disc space-y-1 pl-5">
                {plan.reasons.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            </div>
          )}
          <dl className="flex flex-wrap gap-x-8 gap-y-2 text-sm">
            {(
              [
                ["units", "总件数"],
                ["batches", "批次"],
                ["peak", "资金占用最高点"],
                ["cap", "资金上限"],
                ["completePerUnit", "单件完整成本"],
              ] as const
            ).map(([field, label]) => (
              <div key={field}>
                <dt className="text-xs text-muted-foreground">{label}</dt>
                <dd>
                  <PlanFigure
                    plan={plan}
                    field={field}
                    label={label}
                    onFocus={onFocus}
                  />
                </dd>
              </div>
            ))}
          </dl>
          {plan.shipments ? (
            <ul
              aria-label="分批发货"
              className="space-y-1 text-sm tabular-nums"
            >
              {plan.shipments.map((batch) => {
                const route = `第 ${batch.number} 批 · ${batch.channel} · ${units(batch.units)} · ${batch.shipOn} 发货`;
                return (
                  <li key={batch.number} className="wrap-anywhere">
                    <NumberButton
                      label={route}
                      onClick={() =>
                        onFocus({
                          kind: "calculation",
                          label: "首批备货方案 · 分批发货",
                          calculationId: plan.calculationId,
                          value: route,
                          lines: plan.lines,
                        })
                      }
                    >
                      {route}
                    </NumberButton>
                  </li>
                );
              })}
            </ul>
          ) : (
            <p className="text-sm text-muted-foreground">
              这份交接没有记录各批次的发货明细。
            </p>
          )}
          <p className="text-xs text-muted-foreground">
            {shortTime(plan.savedAt)} · {actorLabel(plan.savedBy)}保存
          </p>
        </>
      ) : (
        <p className="text-sm text-muted-foreground">
          {closed
            ? "任务已结束，没有保存首批方案。"
            : "还没有保存首批方案，请到「补货计划」测算并保存。"}
        </p>
      )}
      {(plan || !closed) && (
        <Button size="sm" variant="outline" disabled={saving} onClick={onOpen}>
          {plan ? "打开补货计划" : "去补货计划测算"}
        </Button>
      )}
    </div>
  );
}

function Stored({
  finalization,
  onOpenPlan,
  onFocus,
}: {
  finalization: Finalization;
  onOpenPlan: () => void;
  onFocus: OpenFocus;
}) {
  return (
    <>
      <div className="text-sm">
        <p>
          <span className="font-medium">已定款</span>
          <span className="text-muted-foreground">
            {" "}
            · 按第 {finalization.reportNo} 版 ·{" "}
            {actorLabel(finalization.finalizedBy)} ·{" "}
            {shortTime(finalization.finalizedAt)}
          </span>
        </p>
        <p className="leading-6 whitespace-pre-wrap wrap-anywhere">
          {finalization.reason}
        </p>
      </div>
      <Plan plan={finalization.plan} onOpen={onOpenPlan} onFocus={onFocus} />
      <div className="space-y-1">
        <h3 className="text-sm font-medium">对标竞品</h3>
        <ul className="space-y-2 text-sm">
          {finalization.competitors.map(({ asin, title, reason }) => (
            <li key={asin}>
              <span className="font-mono text-xs">{asin}</span> {title}
              <span className="block leading-6 text-muted-foreground wrap-anywhere">
                入选理由：{reason}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </>
  );
}

function FinalizeForm({
  report,
  title,
  editor,
}: {
  report: ReportView;
  title: string;
  editor: Editor;
}) {
  const id = useId();
  const { access, gates, handoff } = report;
  // 选「保存后离开」时，刚保存的内容可能让本版不能定款了，这时不打开，回到「定款」，原因就在下面。
  // 只在打开时判断：已经填到一半的表单不收起，免得丢掉内容。
  const blocked = accessReasons[access] || report.blockers[0]?.message;
  const [canOpen] = useState(() => !blocked);
  useEffect(() => {
    if (!canOpen) editor.close();
  }, [canOpen, editor]);
  const { competitorMin: min, competitorMax: max, plan } = handoff;
  const judged = gates.filter((gate) => gate.status === "review");
  const { competitors } = report.content.sample;
  /** 已勾选的竞品和理由，键为 ASIN。 */
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [reason, setReason] = useState("");
  const [ownerConfirmed, setOwnerConfirmed] = useState(false);
  // 按样本排名提交，与勾选先后无关。
  const chosen = competitors.filter(({ asin }) => asin in picked);
  const form = useReportForm({
    id,
    dirty: chosen.length > 0 || reason.trim() !== "" || ownerConfirmed,
    check: () => {
      // 另存后重新读到的方案可能超限。保留草稿，但不再要求确认无法提交的定款。
      if (blocked) return blocked;
      if (chosen.length < min || chosen.length > max)
        return {
          field: `${id}-competitors`,
          message: `请选 ${min} 到 ${max} 个对标竞品，现在是 ${chosen.length} 个。`,
        };
      const bare = chosen.find(({ asin }) => !picked[asin].trim());
      if (bare)
        return {
          field: `${id}-${bare.asin}-reason`,
          message: `请填写 ${bare.asin} 的入选理由。`,
        };
      if (!reason.trim())
        return { field: `${id}-reason`, message: "请填写定款理由。" };
      if (access === "unbound" && !ownerConfirmed)
        return {
          field: `${id}-ownerConfirmed`,
          message: "请确认你是负责人，再提交定款。",
        };
      return "";
    },
    submit: async () => {
      try {
        return await finalizeCandidate({
          reportId: report.version.id,
          taskVersion: report.task.version,
          planCalculationId: plan?.calculationId ?? "",
          competitors: chosen.map(({ asin }) => ({
            asin,
            reason: picked[asin].trim(),
          })),
          reason: reason.trim(),
          ownerConfirmed,
        });
      } catch (failure) {
        // 打开页面之后方案或任务变了：先换成最新内容，填过的留着，由负责人核对后再确认一次。
        const code = (failure as { code?: string } | null)?.code;
        if (code === "OPS_REPORT_CHANGED" && (await editor.reload()))
          throw new Error(`${errorText(failure)}已重新读取，填写的内容还在。`);
        throw failure;
      }
    },
    editor,
  });
  if (!canOpen) return null;
  return (
    <ReportForm
      form={form}
      title={`定款「${title}」`}
      submitLabel="提交定款"
      confirmation={{
        title: `确认定款「${title}」？`,
        description: `定款后，结论、清单和竞品名单都不能再改。${plan ? `首批方案的资金占用最高点是 ${planText(plan, "peak")}，上限 ${planText(plan, "cap")}。` : ""}`,
        confirmLabel: "确认定款",
      }}
    >
      <fieldset {...form.invalid(`${id}-competitors`)} className="space-y-2">
        <legend className="text-sm font-medium">
          对标竞品（选 {min} 到 {max} 个，每个写入选理由）
        </legend>
        {/* 名单可能比窗口高，个数不对时焦点在第一个竞品上，原因要写在它旁边。 */}
        <FieldProblem form={form} field={`${id}-competitors`} />
        {competitors.map(({ asin, rank, title: name }, index) => (
          <div key={asin} className="space-y-1">
            <label className="flex items-start gap-2 text-sm">
              <Checkbox
                id={index === 0 ? `${id}-competitors` : undefined}
                className="mt-0.5"
                autoFocus={form.autoFocus && index === 0}
                checked={asin in picked}
                onChange={(event) =>
                  setPicked((current) => {
                    const { [asin]: _, ...rest } = current;
                    return event.target.checked
                      ? { ...rest, [asin]: "" }
                      : rest;
                  })
                }
              />
              <span className="min-w-0 wrap-anywhere">
                第 {rank} 名 · {asin} · {name}
              </span>
            </label>
            {asin in picked && (
              <div className="ml-6 space-y-1">
                <Input
                  id={`${id}-${asin}-reason`}
                  {...form.invalid(`${id}-${asin}-reason`)}
                  aria-label={`${asin} 入选理由`}
                  placeholder="入选理由"
                  maxLength={1000}
                  value={picked[asin]}
                  onChange={(event) =>
                    setPicked((current) => ({
                      ...current,
                      [asin]: event.target.value,
                    }))
                  }
                />
                <FieldProblem form={form} field={`${id}-${asin}-reason`} />
              </div>
            )}
          </div>
        ))}
      </fieldset>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          定款理由（必填）
        </label>
        {judged.length > 0 && (
          <p className="text-xs leading-5 text-muted-foreground">
            {gateNames(
              gates,
              judged.map(({ gate }) => gate),
            )}{" "}
            需人工判断，请在理由里写明为什么可以定款。
          </p>
        )}
        <Textarea
          id={`${id}-reason`}
          {...form.invalid(`${id}-reason`)}
          maxLength={1000}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
        />
        <FieldProblem form={form} field={`${id}-reason`} />
      </div>
      <OwnerConfirm
        id={`${id}-ownerConfirmed`}
        form={form}
        access={access}
        checked={ownerConfirmed}
        onChange={setOwnerConfirmed}
      />
    </ReportForm>
  );
}
