import { Fragment, useId, useState } from "react";
import { Input, Textarea } from "@/components/ui/input";
import { useDraftChanged } from "@/components/ui/unsaved-changes";
import { actorLabel } from "@/lib/amazon-ops";
import { scoreReport, type ReportView } from "@/lib/amazon-reports";
import {
  missingCell,
  NumberButton,
  shortTime,
  td,
  tdWrap,
  th,
  type OpenFocus,
} from "../shortlist/common";
import {
  bandLabels,
  Block,
  EditButton,
  FieldProblem,
  gateLabels,
  gateNames,
  ReportForm,
  useReportForm,
  type Editor,
} from "./common";

export function ScoreCard({
  report,
  editor,
  onFocus,
}: {
  report: ReportView;
  editor: Editor;
  onFocus: OpenFocus;
}) {
  const { score, conclusion, dimensions, gates } = report;
  const failedGates = conclusion?.failedGates ?? [];
  // 测品在采购之后才开始，不算这里的待办。
  const openGates = conclusion?.openGates.filter((g) => g !== "G9") ?? [];
  const g8 = gates.find((view) => view.gate === "G8")!;
  // 已保存的评分按当时的满分和最低分显示，规则之后可能换了版本。
  const usedRule = score?.lines
    .flatMap((line) => line.params)
    .find((param) => param.key === "score_dimensions");
  const rows = score
    ? score.dimensions.map((item) => ({ ...item, item, param: usedRule }))
    : dimensions.map((dimension) => ({ ...dimension, item: null }));
  return (
    <Block
      id="report-score"
      title="综合评分"
      action={
        <EditButton
          editor={editor}
          form="score"
          blocked={!!report.lockedReason || !dimensions.length}
        >
          {score ? "重新评分" : "评分"}
        </EditButton>
      }
    >
      <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
        <p
          className={`text-2xl font-semibold tracking-tight ${conclusion?.band === "eliminated" ? "text-destructive" : ""}`}
        >
          {conclusion
            ? bandLabels[conclusion.band]
            : score
              ? "待重新评分"
              : "未评分"}
        </p>
        {score && (
          <p className="text-lg tabular-nums">
            <NumberButton
              label={`综合评分 ${score.total} 分`}
              onClick={() =>
                onFocus({
                  kind: "calculation",
                  label: "综合评分",
                  calculationId: score.calculationId,
                  value: `${score.total} 分`,
                  lines: score.lines,
                })
              }
            >
              {score.total} 分
            </NumberButton>
          </p>
        )}
        {score && (
          <p className="text-xs text-muted-foreground">
            G8 {gateLabels[g8.status]} · {actorLabel(score.scoredBy)} ·{" "}
            {shortTime(score.scoredAt)}
          </p>
        )}
      </div>
      {failedGates.length > 0 && (
        <p className="text-sm text-destructive">
          未通过：{gateNames(gates, failedGates)}。
          {failedGates.some((gate) => gate !== "G8") &&
            "硬门槛未通过，综合评分不能抵消。"}
        </p>
      )}
      {openGates.length > 0 && (
        <p className="text-sm text-muted-foreground">
          还没有通过：{gateNames(gates, openGates)}
        </p>
      )}
      {!score && (
        <p className="text-sm text-muted-foreground">
          六个维度由人打分并写理由，平台计算总分、档位和 G8。未评分不能定款。
        </p>
      )}
      {score && !conclusion && (
        <p className="text-sm text-muted-foreground">
          {g8.reasons.join("")}下面是评分时的满分和最低分。
        </p>
      )}
      {report.dimensionsReason && (
        <p role="alert" className="text-sm text-destructive">
          评分规则不可用：{report.dimensionsReason}
          。请在选品简化表载入默认规则，或核对参数的生效期。
        </p>
      )}
      {rows.length > 0 && (
        <div className="overflow-x-auto rounded-md border dark:scheme-dark">
          <table className="w-full border-collapse text-sm">
            <caption className="sr-only">六个维度的得分与最低分</caption>
            <thead className="bg-muted/60">
              <tr className="border-b">
                <th scope="col" className={th}>
                  维度
                </th>
                <th scope="col" className={th}>
                  得分 / 满分
                </th>
                <th scope="col" className={th}>
                  最低分
                </th>
                <th scope="col" className={th}>
                  理由
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.map(({ code, label, max, min, param, item }) => {
                const showLimits = () =>
                  onFocus({
                    kind: "calculation",
                    label: `${label} · 满分与最低分`,
                    calculationId: null,
                    value: `满分 ${max} 分，最低 ${min} 分`,
                    lines: [
                      {
                        item: `${label}满分`,
                        value: max,
                        unit: "分",
                        params: param ? [param] : [],
                      },
                      {
                        item: `${label}最低分`,
                        value: min,
                        unit: "分",
                        params: param ? [param] : [],
                      },
                    ],
                  });
                const points = `${item?.score ?? "—"} / ${max}`;
                return (
                  <tr key={code} className="border-b last:border-b-0">
                    <th scope="row" className={`${td} text-left font-medium`}>
                      {label}
                    </th>
                    <td className={`${td} w-44 tabular-nums`}>
                      <NumberButton
                        label={`${label} 得分 ${points}`}
                        onClick={
                          item && score
                            ? () =>
                                onFocus({
                                  kind: "calculation",
                                  label: `${label} · 维度得分`,
                                  calculationId: score.calculationId,
                                  value: `${points} 分 · ${item.reason}`,
                                  lines: score.lines,
                                })
                            : showLimits
                        }
                      >
                        {points}
                      </NumberButton>
                      <span
                        aria-hidden="true"
                        className="relative mt-1.5 block h-1.5 rounded-full bg-muted"
                      >
                        {item && (
                          <span
                            className={`block h-full rounded-full ${item.meetsMin ? "bg-primary" : "bg-destructive"}`}
                            style={{
                              width: `${(Number(item.score) / Number(max)) * 100}%`,
                            }}
                          />
                        )}
                        {/* 竖线是最低分的位置。 */}
                        <span
                          className="absolute -inset-y-0.5 w-0.5 bg-foreground"
                          style={{
                            left: `${(Number(min) / Number(max)) * 100}%`,
                          }}
                        />
                      </span>
                    </td>
                    <td className={`${td} tabular-nums`}>
                      <NumberButton
                        label={`${label} 最低分 ${min}`}
                        onClick={showLimits}
                      >
                        {min}
                      </NumberButton>
                      {item && (
                        <span
                          className={`block text-xs ${item.meetsMin ? "text-muted-foreground" : "text-destructive"}`}
                        >
                          {item.meetsMin ? "达标" : "低于最低分"}
                        </span>
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-44`}>
                      {item?.reason ?? missingCell}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {editor.form === "score" && <ScoreForm report={report} editor={editor} />}
    </Block>
  );
}

function ScoreForm({ report, editor }: { report: ReportView; editor: Editor }) {
  const id = useId();
  const { dimensions, previousScore } = report;
  const known = report.score?.dimensions ?? previousScore?.scores;
  const [scores, setScores] = useState(() =>
    dimensions.map(({ code }) => {
      const old = known?.find((item) => item.code === code);
      return { code, score: old?.score ?? "", reason: old?.reason ?? "" };
    }),
  );
  const change = (index: number, patch: { score?: string; reason?: string }) =>
    setScores((current) =>
      current.map((item, i) => (i === index ? { ...item, ...patch } : item)),
    );
  const form = useReportForm({
    id,
    dirty: useDraftChanged(scores),
    check: () => {
      for (const [index, { label, max }] of dimensions.entries()) {
        const { code, score, reason } = scores[index];
        if (
          !/^\d{1,3}(\.\d{1,2})?$/.test(score.trim()) ||
          Number(score) > Number(max)
        )
          return {
            field: `${id}-${code}-score`,
            message: `「${label}」的得分须在 0–${max} 之间，最多两位小数。`,
          };
        if (!reason.trim())
          return {
            field: `${id}-${code}-reason`,
            message: `请填写「${label}」的理由。`,
          };
      }
      return "";
    },
    submit: () =>
      scoreReport(
        report.version.id,
        scores.map(({ code, score, reason }) => ({
          code,
          score: score.trim(),
          reason: reason.trim(),
        })),
        report.score?.calculationId ?? null,
      ),
    editor,
  });
  return (
    <ReportForm form={form} title="给六个维度打分" submitLabel="保存评分">
      <p className="text-xs leading-5 text-muted-foreground">
        得分最多两位小数，每项都要写理由。
      </p>
      {!report.score && previousScore && (
        <p className="text-xs leading-5 text-muted-foreground">
          已带入第 {previousScore.reportNo} 版的评分，核对后保存才算本版评分。
        </p>
      )}
      <div className="grid grid-cols-[14rem_minmax(0,1fr)] items-start gap-3">
        {dimensions.map(({ code, label, max }, index) => (
          <Fragment key={code}>
            <div className="space-y-1.5">
              <label
                htmlFor={`${id}-${code}-score`}
                className="text-sm font-medium"
              >
                {label} 得分（0–{max}）
              </label>
              <Input
                id={`${id}-${code}-score`}
                autoFocus={form.autoFocus && index === 0}
                inputMode="decimal"
                {...form.invalid(`${id}-${code}-score`)}
                value={scores[index].score}
                onChange={(event) =>
                  change(index, { score: event.target.value })
                }
              />
              <FieldProblem form={form} field={`${id}-${code}-score`} />
            </div>
            <div className="space-y-1.5">
              <label
                htmlFor={`${id}-${code}-reason`}
                className="text-sm font-medium"
              >
                {label} 理由
              </label>
              <Textarea
                id={`${id}-${code}-reason`}
                rows={1}
                maxLength={1000}
                {...form.invalid(`${id}-${code}-reason`)}
                value={scores[index].reason}
                onChange={(event) =>
                  change(index, { reason: event.target.value })
                }
              />
              <FieldProblem form={form} field={`${id}-${code}-reason`} />
            </div>
          </Fragment>
        ))}
      </div>
    </ReportForm>
  );
}
