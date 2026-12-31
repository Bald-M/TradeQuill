import { useId, useRef, useState } from "react";
import { ConfirmationDialog } from "@/components/backup/ConfirmationDialog";
import { Checkbox } from "@/components/ui/checkbox";
import { Input, Textarea } from "@/components/ui/input";
import { actorLabel } from "@/lib/amazon-ops";
import {
  finalizeCandidate,
  updateVettingItem,
  type Finalization,
  type FirstBatch,
  type ReportView,
  type VettingItem,
} from "@/lib/amazon-reports";
import { displayMoney, shortTime, type OpenFocus } from "../shortlist/common";
import {
  Block,
  EditButton,
  gateNames,
  PlanMoney,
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
  const { vetting, lockedReason } = report;
  return (
    <Block id="report-vetting" title="定款前排雷清单">
      {vetting.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          结论为「留」之后，平台按清单参数自动生成。
        </p>
      ) : (
        <>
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
                    blocked={!!lockedReason}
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
    dirty: done !== item.done || note.trim() !== item.note,
    check: () =>
      recalculate && done && !note.trim()
        ? "请填写备注，写明按哪一版报告核对了利润。"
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
          maxLength={1000}
          value={note}
          onChange={(event) => setNote(event.target.value)}
        />
      </div>
    </ReportForm>
  );
}

export function HandoffPanel({
  report,
  title,
  editor,
  onFocus,
}: {
  report: ReportView;
  title: string;
  editor: Editor;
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
        <Stored finalization={finalization} onFocus={onFocus} />
      ) : (
        <>
          {denied && <p className="text-sm text-muted-foreground">{denied}</p>}
          {blockers.length > 0 && (
            <div className="space-y-1 text-sm">
              <p className="font-medium">还不能定款：</p>
              <ul className="list-disc space-y-1 pl-5">
                {blockers.map(({ code, message }) => (
                  <li key={code + message}>{message}</li>
                ))}
              </ul>
            </div>
          )}
          <Plan
            plan={handoff.plan}
            reason={handoff.planReason}
            onFocus={onFocus}
          />
          {editor.form === "finalize" && (
            <FinalizeForm report={report} title={title} editor={editor} />
          )}
        </>
      )}
      <p className="text-xs leading-5 text-muted-foreground">
        交接内容是对标竞品名单和首批备货方案。竞品跟踪和补货模块尚未接入，这里只保存内容，不会自动推送。
      </p>
    </Block>
  );
}

function Plan({
  plan,
  reason,
  onFocus,
}: {
  plan: FirstBatch | null;
  reason: string | null;
  onFocus: OpenFocus;
}) {
  return (
    <div className="space-y-1">
      <h3 className="text-sm font-medium">首批备货方案</h3>
      {plan ? (
        <>
          <dl className="flex flex-wrap gap-x-8 gap-y-2 text-sm">
            {(
              [
                ["peak", "资金占用最高点"],
                ["cap", "资金上限"],
                ["completePerUnit", "单件完整成本"],
              ] as const
            ).map(([field, label]) => (
              <div key={field}>
                <dt className="text-xs text-muted-foreground">{label}</dt>
                <dd>
                  <PlanMoney
                    plan={plan}
                    field={field}
                    label={label}
                    onFocus={onFocus}
                  />
                </dd>
              </div>
            ))}
          </dl>
          {plan.reasons.map((text) => (
            <p key={text} className="text-sm text-muted-foreground">
              {text}
            </p>
          ))}
        </>
      ) : (
        <p className="text-sm text-muted-foreground">
          缺数据{reason && `：${reason}`}
        </p>
      )}
    </div>
  );
}

function Stored({
  finalization,
  onFocus,
}: {
  finalization: Finalization;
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
      <Plan plan={finalization.plan} reason={null} onFocus={onFocus} />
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
  const { competitorMin: min, competitorMax: max, plan } = handoff;
  const judged = gates.filter((gate) => gate.status === "review");
  const { competitors } = report.content.sample;
  /** 已勾选的竞品和理由，键为 ASIN。 */
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [reason, setReason] = useState("");
  const [ownerConfirmed, setOwnerConfirmed] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const submit = useRef<HTMLButtonElement>(null);
  // 按样本排名提交，与勾选先后无关。
  const chosen = competitors.filter(({ asin }) => asin in picked);
  const form = useReportForm({
    dirty: chosen.length > 0 || reason.trim() !== "" || ownerConfirmed,
    check: () => {
      if (chosen.length < min || chosen.length > max)
        return `请选 ${min} 到 ${max} 个对标竞品，现在是 ${chosen.length} 个。`;
      const bare = chosen.find(({ asin }) => !picked[asin].trim());
      if (bare) return `请填写 ${bare.asin} 的入选理由。`;
      if (!reason.trim()) return "请填写定款理由。";
      if (access === "unbound" && !ownerConfirmed)
        return "请确认你是负责人，再提交定款。";
      return "";
    },
    submit: () =>
      finalizeCandidate({
        reportId: report.version.id,
        taskVersion: report.task.version,
        competitors: chosen.map(({ asin }) => ({
          asin,
          reason: picked[asin].trim(),
        })),
        reason: reason.trim(),
        ownerConfirmed,
      }),
    editor,
  });
  return (
    <ReportForm
      form={form}
      title={`定款「${title}」`}
      submitLabel="提交定款"
      submitRef={submit}
      onSubmit={async () => {
        if (form.valid()) setConfirming(true);
        return false;
      }}
    >
      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">
          对标竞品（选 {min} 到 {max} 个，每个写入选理由）
        </legend>
        {competitors.map(({ asin, rank, title: name }, index) => (
          <div key={asin} className="space-y-1">
            <label className="flex items-start gap-2 text-sm">
              <Checkbox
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
              <Input
                aria-label={`${asin} 入选理由`}
                placeholder="入选理由"
                className="ml-6 w-[calc(100%-1.5rem)]"
                maxLength={1000}
                value={picked[asin]}
                onChange={(event) =>
                  setPicked((current) => ({
                    ...current,
                    [asin]: event.target.value,
                  }))
                }
              />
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
          maxLength={1000}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
        />
      </div>
      <OwnerConfirm
        access={access}
        checked={ownerConfirmed}
        onChange={setOwnerConfirmed}
      />
      <ConfirmationDialog
        open={confirming}
        returnFocus={submit}
        title={`确认定款「${title}」？`}
        description={`定款后，结论、清单和竞品名单都不能再改。${plan ? `首批方案的资金占用最高点是 ${displayMoney(plan.peak)}，上限 ${displayMoney(plan.cap)}。` : ""}`}
        busy={false}
        confirmLabel="确认定款"
        onCancel={() => setConfirming(false)}
        onConfirm={() => {
          setConfirming(false);
          void form.save();
        }}
      />
    </ReportForm>
  );
}
