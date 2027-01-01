import { useId, useState } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Input, Textarea } from "@/components/ui/input";
import { actorLabel } from "@/lib/amazon-ops";
import {
  concludeReport,
  reviewReport,
  type Access,
  type ReportDecision,
  type ReportView,
  type Review,
  type Verdict,
} from "@/lib/amazon-reports";
import { NumberButton, shortTime, type OpenFocus } from "../shortlist/common";
import {
  Block,
  EditButton,
  FieldProblem,
  gateNames,
  ReportForm,
  useReportForm,
  verdictLabels,
  type Editor,
} from "./common";

/** 焦点框用 focus 画：方向键移来的焦点在 WebKit 里不算 :focus-visible，没有自带的焦点框。 */
const radio =
  "size-4 rounded-full accent-primary outline-offset-2 focus:outline-2 focus:outline-ring dark:scheme-dark";

/** 这台电脑不能给结论的原因；可以时为空。沿用费率库的负责人绑定。 */
export const accessReasons: Record<Access, string> = {
  owner: "",
  unbound: "",
  member: "本机不是绑定的负责人，不能给结论和定款。",
  unavailable: "读不到负责人身份，请检查系统钥匙串后刷新。",
};

/** 还没有绑定负责人时，提交人要自己确认。 */
export function OwnerConfirm({
  id,
  form,
  access,
  checked,
  onChange,
}: {
  id: string;
  form: Pick<
    ReturnType<typeof useReportForm>,
    "problem" | "errorId" | "invalid"
  >;
  access: Access;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  if (access !== "unbound") return null;
  return (
    <div className="space-y-1.5">
      <label className="flex items-center gap-2 text-sm">
        <Checkbox
          id={id}
          {...form.invalid(id)}
          checked={checked}
          onChange={(event) => onChange(event.target.checked)}
        />
        我是负责人（本机还没有绑定负责人）
      </label>
      <FieldProblem form={form} field={id} />
    </div>
  );
}

/** 平均分由平台按本版评审计算，报告正文和版本对比使用相同的依据。 */
export function ReviewAverage({
  averageRating,
  reviews,
  onFocus,
}: Pick<ReportView, "averageRating" | "reviews"> & { onFocus: OpenFocus }) {
  if (averageRating === null) return "本版还没有人评分。";
  const average = `平均 ${averageRating} 分（${reviews.length} 人）`;
  return (
    <NumberButton
      label={average}
      onClick={() =>
        onFocus({
          kind: "calculation",
          label: "团队评审 · 本版平均分",
          calculationId: null,
          value: `${average}。本版评分之和除以人数，姓名由评审人自填。`,
          lines: reviews.map((review) => ({
            item: `${review.reviewer} · ${shortTime(review.updatedAt)}`,
            value: String(review.rating),
            unit: "分",
            params: [],
          })),
        })
      }
    >
      {average}
    </NumberButton>
  );
}

export function Reviews({
  report,
  editor,
  onFocus,
}: {
  report: ReportView;
  editor: Editor;
  onFocus: OpenFocus;
}) {
  const { reviews, averageRating, lockedReason } = report;

  return (
    <Block
      id="report-reviews"
      title="团队评审"
      action={
        <EditButton editor={editor} form="review" blocked={!!lockedReason}>
          添加评分
        </EditButton>
      }
    >
      <p className="text-sm">
        <ReviewAverage
          averageRating={averageRating}
          reviews={reviews}
          onFocus={onFocus}
        />
        <span className="block text-xs leading-5 text-muted-foreground">
          姓名由填写人自填，未经登录核实。评分只属于这一版，只保存在本机。
        </span>
      </p>
      {editor.form === "review" && (
        <ReviewForm report={report} editor={editor} />
      )}
      {reviews.length > 0 && (
        <ul className="divide-y rounded-md border">
          {reviews.map((review) => (
            <li key={review.id} className="space-y-2 p-3 text-sm">
              <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
                <span className="font-medium wrap-anywhere">
                  {review.reviewer}
                </span>
                <span className="tabular-nums">{review.rating} 分</span>
                <span className="mr-auto text-xs text-muted-foreground">
                  {shortTime(review.updatedAt)}
                </span>
                <EditButton
                  editor={editor}
                  form={`review:${review.id}`}
                  blocked={!!lockedReason}
                  aria-label={`修改${review.reviewer}的评分`}
                >
                  修改
                </EditButton>
              </div>
              {review.comment && (
                <p className="leading-6 whitespace-pre-wrap wrap-anywhere">
                  {review.comment}
                </p>
              )}
              {editor.form === `review:${review.id}` && (
                <ReviewForm report={report} review={review} editor={editor} />
              )}
            </li>
          ))}
        </ul>
      )}
    </Block>
  );
}

function ReviewForm({
  report,
  review,
  editor,
}: {
  report: ReportView;
  review?: Review;
  editor: Editor;
}) {
  const id = useId();
  const [reviewer, setReviewer] = useState(review?.reviewer ?? "");
  const [rating, setRating] = useState(review?.rating ?? 0);
  const [comment, setComment] = useState(review?.comment ?? "");
  const name = reviewer.trim();
  const form = useReportForm({
    id,
    dirty:
      name !== (review?.reviewer ?? "") ||
      rating !== (review?.rating ?? 0) ||
      comment.trim() !== (review?.comment ?? ""),
    check: () => {
      if (!name)
        return { field: `${id}-reviewer`, message: "请填写评审人姓名。" };
      if (!rating)
        return { field: `${id}-rating`, message: "请选择 1 到 5 分。" };
      if (!review && report.reviews.some((item) => item.reviewer === name))
        return {
          field: `${id}-reviewer`,
          message: `「${name}」在本版已有评分，请在列表里修改。`,
        };
      return "";
    },
    submit: () =>
      reviewReport({
        reportId: report.version.id,
        reviewer: name,
        rating,
        comment: comment.trim(),
        version: review?.version ?? null,
      }),
    editor,
  });
  return (
    <ReportForm
      form={form}
      title={review ? `修改「${review.reviewer}」的评分` : "给本版报告评分"}
      submitLabel="保存"
    >
      <div className="max-w-sm space-y-1.5">
        <label htmlFor={`${id}-reviewer`} className="text-sm font-medium">
          评审人姓名（自填）
        </label>
        <Input
          id={`${id}-reviewer`}
          {...form.invalid(`${id}-reviewer`)}
          autoFocus={form.autoFocus && !review}
          readOnly={!!review}
          maxLength={80}
          value={reviewer}
          onChange={(event) => setReviewer(event.target.value)}
        />
        <FieldProblem form={form} field={`${id}-reviewer`} />
      </div>
      <fieldset
        role="radiogroup"
        {...form.invalid(`${id}-rating`)}
        className="space-y-1.5"
      >
        <legend className="text-sm font-medium">评分（1 最低，5 最高）</legend>
        <div className="flex flex-wrap gap-4">
          {[1, 2, 3, 4, 5].map((value) => (
            <label key={value} className="flex items-center gap-2 text-sm">
              <input
                type="radio"
                id={value === (rating || 1) ? `${id}-rating` : undefined}
                name={`${id}-rating`}
                autoFocus={form.autoFocus && value === review?.rating}
                className={radio}
                checked={rating === value}
                onChange={() => setRating(value)}
              />
              {value}
            </label>
          ))}
        </div>
        <FieldProblem form={form} field={`${id}-rating`} />
      </fieldset>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-comment`} className="text-sm font-medium">
          意见（选填）
        </label>
        <Textarea
          id={`${id}-comment`}
          {...form.invalid(`${id}-comment`)}
          maxLength={1000}
          value={comment}
          onChange={(event) => setComment(event.target.value)}
        />
        <FieldProblem form={form} field={`${id}-comment`} />
      </div>
    </ReportForm>
  );
}

function DecisionText({ decision }: { decision: ReportDecision }) {
  return (
    <div className="text-sm">
      <p>
        <span className="font-medium">{verdictLabels[decision.decision]}</span>
        <span className="text-muted-foreground">
          {" "}
          · 针对第 {decision.reportNo} 版 · {actorLabel(decision.decidedBy)} ·{" "}
          {shortTime(decision.decidedAt)}
        </span>
      </p>
      <p className="leading-6 whitespace-pre-wrap wrap-anywhere">
        {decision.reason}
      </p>
    </div>
  );
}

export function VerdictPanel({
  report,
  title,
  editor,
}: {
  report: ReportView;
  title: string;
  editor: Editor;
}) {
  const { access, decision, history, latest, lockedReason, version } = report;
  const denied = accessReasons[access];
  return (
    <Block
      id="report-verdict"
      title="负责人结论"
      action={
        <EditButton
          editor={editor}
          form="verdict"
          blocked={!!lockedReason || !!denied}
        >
          {decision ? "修改结论" : "给出结论"}
        </EditButton>
      }
    >
      {decision ? (
        <DecisionText decision={decision} />
      ) : (
        <p className="text-sm text-muted-foreground">还没有结论。</p>
      )}
      {latest && decision && decision.reportId !== version.id && (
        <p className="text-sm text-muted-foreground">
          这个结论不是针对本版给出的。数字有变化，请重新确认。
        </p>
      )}
      {denied && <p className="text-sm text-muted-foreground">{denied}</p>}
      <p className="text-xs leading-5 text-muted-foreground">
        选「留」会生成定款前排雷清单。任务里所有未被排除的产品都有结论之后，任务不能再重跑或取消，分析文字不再变化，之后的新版本只更新数字。
      </p>
      {editor.form === "verdict" && (
        <VerdictForm report={report} title={title} editor={editor} />
      )}
      {history.length > 0 && (
        <details className="text-sm">
          <summary className="cursor-pointer font-medium">
            历史结论（{history.length}）
          </summary>
          <ul className="mt-2 space-y-3 border-l-2 pl-3">
            {history.map((item) => (
              <li key={item.id}>
                <DecisionText decision={item} />
              </li>
            ))}
          </ul>
        </details>
      )}
    </Block>
  );
}

function VerdictForm({
  report,
  title,
  editor,
}: {
  report: ReportView;
  title: string;
  editor: Editor;
}) {
  const id = useId();
  const { gates, access, keepBlockers } = report;
  const [verdict, setVerdict] = useState<Verdict | "">("");
  const [reason, setReason] = useState("");
  const [ownerConfirmed, setOwnerConfirmed] = useState(false);
  /** 出错时焦点所在的选项：已选的，或第一个能选的。 */
  const target = verdict || (keepBlockers.length ? "undecided" : "keep");
  const open = gates.filter(
    ({ gate, status }) =>
      gate !== "G9" && (status === "review" || status === "pending"),
  );
  const form = useReportForm({
    id,
    dirty: verdict !== "" || reason.trim() !== "" || ownerConfirmed,
    check: () => {
      if (!verdict)
        return { field: `${id}-decision`, message: "请选择留、待定或砍。" };
      if (!reason.trim())
        return { field: `${id}-reason`, message: "请填写理由。" };
      if (access === "unbound" && !ownerConfirmed)
        return {
          field: `${id}-ownerConfirmed`,
          message: "请确认你是负责人，再保存结论。",
        };
      return "";
    },
    submit: () =>
      concludeReport({
        reportId: report.version.id,
        decision: verdict as Verdict,
        reason: reason.trim(),
        taskVersion: report.task.version,
        decisionId: report.decision?.id ?? null,
        ownerConfirmed,
      }),
    editor,
  });
  return (
    <ReportForm
      form={form}
      title={`「${title}」的结论`}
      submitLabel="保存结论"
      confirmation={
        verdict === "drop"
          ? {
              title: `确认砍掉「${title}」？`,
              description:
                "砍掉后不再排雷和定款。任务里的候选产品都砍掉时，任务进入「已砍」，结论不能再改。",
              confirmLabel: "确认砍掉",
            }
          : undefined
      }
    >
      <fieldset
        role="radiogroup"
        {...form.invalid(`${id}-decision`)}
        className="space-y-1.5"
      >
        <legend className="text-sm font-medium">结论</legend>
        <div className="flex flex-wrap gap-4">
          {(Object.keys(verdictLabels) as Verdict[]).map((value) => (
            <label key={value} className="flex items-center gap-2 text-sm">
              <input
                type="radio"
                id={value === target ? `${id}-decision` : undefined}
                name={`${id}-verdict`}
                autoFocus={
                  form.autoFocus &&
                  value === (keepBlockers.length ? "undecided" : "keep")
                }
                className={radio}
                disabled={value === "keep" && keepBlockers.length > 0}
                checked={verdict === value}
                onChange={() => setVerdict(value)}
              />
              {verdictLabels[value]}
            </label>
          ))}
        </div>
        <FieldProblem form={form} field={`${id}-decision`} />
        {keepBlockers.length > 0 && (
          <div className="text-xs leading-5 text-muted-foreground">
            <p>现在不能选「留」：</p>
            <ul className="list-disc pl-5">
              {keepBlockers.map(({ code, message }) => (
                <li key={code}>
                  {message}
                  {code === "gateFailed" &&
                    gates.some(
                      ({ gate, status }) =>
                        status === "exclude" && gate !== "G8",
                    ) &&
                    "硬门槛可在选品简化表写理由放行，再生成新版本。"}
                </li>
              ))}
            </ul>
          </div>
        )}
        {verdict === "keep" && open.length > 0 && (
          <p className="text-xs leading-5 text-muted-foreground">
            还没有通过：
            {gateNames(
              gates,
              open.map(({ gate }) => gate),
            )}
            。可以先留，定款前要处理。
            {report.task.stage === "reviewing" &&
              "缺 Agent 提交的资料时，请先在任务看板重跑补齐，任务离开待评审后不能再重跑。"}
          </p>
        )}
      </fieldset>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          理由（必填）
        </label>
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
