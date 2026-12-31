import { useCallback, useEffect, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { SelectField } from "@/components/ui/select";
import { errorText, type ParamRefView } from "@/lib/amazon-ops";
import {
  compareReports,
  getReport,
  type Assessment,
  type DiffValue,
  type Figure,
  type ReportContent,
  type ReportDiff,
  type ReportVersion,
  type ReportView,
} from "@/lib/amazon-reports";
import {
  NumberButton,
  ruleFocus,
  scroller,
  tdWrap,
  th,
  type OpenFocus,
} from "../shortlist/common";
import { ReviewAverage } from "./ReviewPanel";
import {
  bandLabels,
  Block,
  FigureValue,
  figureText,
  gateLabels,
  useOverflow,
} from "./common";

type State =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | {
      kind: "ready";
      /** 与哪一版对比的结果。 */
      otherId: string;
      /** 当前版本刚重新读取过，结果还没有跟上。 */
      updating: boolean;
      diff: ReportDiff;
      /** 另一版的完整内容，用来打开那一版数字的出处。 */
      content: ReportContent;
    };

const PANEL = "report-diff";

/** 与同一候选产品的另一版对比，旧版在左、新版在右。 */
export function VersionDiff({
  versions,
  report,
  onFocus,
}: {
  versions: ReportVersion[];
  report: ReportView;
  onFocus: OpenFocus;
}) {
  const id = useId();
  const current = report.version;
  const others = versions.filter((version) => version.id !== current.id);
  const [otherId, setOtherId] = useState(
    () =>
      (others.find((version) => version.reportNo < current.reportNo) ??
        others[0])!.id,
  );
  const other = others.find((version) => version.id === otherId) ?? others[0]!;
  const older = other.reportNo < current.reportNo;
  const [state, setState] = useState<State>({ kind: "loading" });
  const [attempt, retry] = useState(0);

  const read = useCallback(async (): Promise<State> => {
    try {
      const [diff, { content }] = await Promise.all([
        older
          ? compareReports(other.id, current.id)
          : compareReports(current.id, other.id),
        getReport(other.id),
      ]);
      return {
        kind: "ready",
        otherId: other.id,
        updating: false,
        diff,
        content,
      };
    } catch (error) {
      return { kind: "failed", message: errorText(error) };
    }
  }, [older, other.id, current.id]);

  // 评分、放行和刷新都会重新读取当前版本，对比也要跟着重读。
  useEffect(() => {
    let active = true;
    setState((last) =>
      last.kind === "ready" && last.otherId === other.id
        ? { ...last, updating: true }
        : { kind: "loading" },
    );
    void read().then((next) => {
      if (active) setState(next);
    });
    return () => {
      active = false;
    };
  }, [read, other.id, report, attempt]);

  return (
    <Block id={PANEL} title="版本对比">
      <div className="max-w-sm space-y-1.5">
        <label id={`${id}-other`} className="text-sm font-medium">
          与哪一版对比
        </label>
        <SelectField
          aria-labelledby={`${id}-other`}
          value={other.id}
          options={others.map((version) => ({
            value: version.id,
            label: `第 ${version.reportNo} 版 · ${version.shipOn} 发货`,
          }))}
          onValueChange={setOtherId}
        />
      </div>
      {state.kind === "loading" && (
        <p role="status" className="text-sm text-muted-foreground">
          正在对比…
        </p>
      )}
      {state.kind === "failed" && (
        <p role="alert" className="text-sm text-destructive">
          对比失败：{state.message}{" "}
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              // 重读时这个按钮会消失，焦点先移到面板标题。
              document.getElementById(PANEL)?.focus();
              retry(attempt + 1);
            }}
          >
            重新对比
          </Button>
        </p>
      )}
      {state.kind === "ready" && state.updating && (
        <p role="status" className="text-sm text-muted-foreground">
          正在更新对比，下面是上次的结果。
        </p>
      )}
      {state.kind === "ready" && (
        <Changes
          diff={state.diff}
          contents={
            older
              ? [state.content, report.content]
              : [report.content, state.content]
          }
          onFocus={onFocus}
        />
      )}
    </Block>
  );
}

function Changes({
  diff,
  contents,
  onFocus,
}: {
  diff: ReportDiff;
  /** 旧版和新版的内容。 */
  contents: [ReportContent, ReportContent];
  onFocus: OpenFocus;
}) {
  const { base, target, figures, gates, texts, params, unchanged } = diff;
  const [area, overflows] = useOverflow();
  const others = params.before.length + params.after.length > 0;
  const nothing =
    !figures.length &&
    !gates.length &&
    !texts.length &&
    !others &&
    !diff.assessments;
  return (
    <>
      <p className="text-sm font-medium">
        第 {base.reportNo} 版 → 第 {target.reportNo} 版
      </p>
      {diff.assessments && (
        <section
          aria-label="评分与评审变化"
          className="grid gap-3 text-sm @lg:grid-cols-2"
        >
          {diff.assessments.map((assessment, index) => (
            <AssessmentColumn
              key={index}
              version={index ? target : base}
              assessment={assessment}
              onFocus={onFocus}
            />
          ))}
        </section>
      )}
      {gates.length > 0 && (
        <ul className="space-y-2 text-sm">
          {gates.map(
            ({ gate, label, before, after, beforeReasons, afterReasons }) => (
              <li key={gate}>
                {gate} {label}：
                {before === after
                  ? `${gateLabels[after]}，原因有变化`
                  : `${gateLabels[before]} → ${gateLabels[after]}`}
                {[beforeReasons, afterReasons].map((reasons, index) => (
                  <span
                    key={index}
                    className="block text-xs leading-5 wrap-anywhere text-muted-foreground"
                  >
                    第 {index ? target.reportNo : base.reportNo} 版：
                    {reasons.length
                      ? reasons.map((reason) => (
                          <span key={reason} className="block">
                            {reason}
                          </span>
                        ))
                      : "没有说明"}
                  </span>
                ))}
              </li>
            ),
          )}
        </ul>
      )}
      {overflows && (
        <p className="text-sm text-muted-foreground">下面的表格可左右滚动。</p>
      )}
      {figures.length > 0 && (
        <div
          ref={area}
          role="region"
          aria-label="有变化的数字"
          tabIndex={0}
          className={scroller}
        >
          <table className="w-full border-collapse text-sm [&_button]:whitespace-nowrap [&_td]:px-1.5 [&_th]:px-1.5">
            <thead className="bg-muted/60">
              <tr className="border-b">
                {[
                  "数字",
                  `第 ${base.reportNo} 版`,
                  `第 ${target.reportNo} 版`,
                  "参数变化",
                ].map((label) => (
                  <th key={label} scope="col" className={th}>
                    {label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {figures.map(({ key, label, group, before, after }) => (
                <tr key={key} className="border-b last:border-b-0">
                  <th
                    scope="row"
                    className={`${tdWrap} min-w-30 text-left font-medium`}
                  >
                    {label}
                    <span className="block text-xs font-normal text-muted-foreground">
                      {group}
                    </span>
                  </th>
                  {[before, after].map((value, index) => (
                    <td key={index} className={`${tdWrap} min-w-28`}>
                      {value ? (
                        <Side
                          value={value}
                          figureKey={key}
                          name={`第 ${index ? target.reportNo : base.reportNo} 版 ${group} ${label}`}
                          content={contents[index]}
                          onFocus={onFocus}
                        />
                      ) : (
                        <span className="text-muted-foreground">
                          本版没有这一项
                        </span>
                      )}
                    </td>
                  ))}
                  <td className={`${tdWrap} min-w-42 text-xs leading-5`}>
                    {/* 只有一版有的数字没有可比的参数。 */}
                    {before && after && (
                      <ParamChanges
                        before={before.params}
                        after={after.params}
                        unrecorded={[
                          ...(before.paramsRecorded ? [] : [base.reportNo]),
                          ...(after.paramsRecorded ? [] : [target.reportNo]),
                        ]}
                      />
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {others && (
        <div className="space-y-1 text-sm">
          <h3 className="font-medium">其他有变化的参数版本</h3>
          <div className="space-y-1 text-xs leading-5">
            <ParamChanges before={params.before} after={params.after} />
          </div>
        </div>
      )}
      {texts.map(({ section, title, before, after }) => (
        <div key={section} className="space-y-2 text-sm">
          <h3 className="font-medium">{title}的文字有变化</h3>
          <div className="grid gap-3 lg:grid-cols-2">
            {[before, after].map((text, index) => (
              <div key={index} className="rounded-md border p-3">
                <p className="text-xs text-muted-foreground">
                  第 {index ? target.reportNo : base.reportNo} 版
                </p>
                <p className="leading-7 whitespace-pre-wrap wrap-anywhere">
                  {text ?? "没有对应的文字"}
                </p>
              </div>
            ))}
          </div>
        </div>
      ))}
      <p className="text-sm text-muted-foreground">
        {!nothing
          ? `另有 ${unchanged} 个数字没有变化。`
          : diff.identical
            ? "两版的数字、门禁和文字都相同。"
            : "两版的依据有变化，但没有影响这里对比的数字、门禁、文字和参数版本。"}
      </p>
    </>
  );
}

/** 评分与意见在生成报告之后写入，六部分相同的两个版本也要分别展示。 */
function AssessmentColumn({
  version,
  assessment: { score, reviews },
  onFocus,
}: {
  version: ReportVersion;
  assessment: Assessment;
  onFocus: OpenFocus;
}) {
  const source = (label: string, value: string) =>
    score && (
      <NumberButton
        label={`第 ${version.reportNo} 版 ${label} ${value}`}
        onClick={() =>
          onFocus({
            kind: "calculation",
            label: `第 ${version.reportNo} 版 · ${label}`,
            calculationId: score.calculationId,
            value,
            lines: score.lines,
          })
        }
      >
        {value}
      </NumberButton>
    );
  return (
    <div className="min-w-0 space-y-2 rounded-md border p-3 wrap-anywhere">
      <h3 className="font-medium">第 {version.reportNo} 版 · 评分与评审</h3>
      {score ? (
        <>
          {source(
            "综合评分",
            `${score.total} 分 · ${version.band ? bandLabels[version.band] : "待重新评分"}`,
          )}
          <ul className="space-y-1">
            {score.dimensions.map(
              ({ code, label, score: value, max, reason }) => (
                <li key={code}>
                  {label} {source(label, `${value} / ${max}`)}
                  <span className="block text-xs text-muted-foreground">
                    {reason}
                  </span>
                </li>
              ),
            )}
          </ul>
        </>
      ) : (
        "未评分"
      )}
      <div className="border-t pt-2">
        <ReviewAverage
          averageRating={version.averageRating}
          reviews={reviews}
          onFocus={onFocus}
        />
        {reviews.map((review) => (
          <p key={review.id} className="whitespace-pre-wrap">
            {review.reviewer} · {review.rating} 分
            {review.comment && ` · ${review.comment}`}
          </p>
        ))}
      </div>
    </div>
  );
}

function Side({
  value,
  figureKey,
  name,
  content,
  onFocus,
}: {
  value: DiffValue;
  figureKey: string;
  name: string;
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const found = findFigure(content, figureKey);
  if (found)
    return (
      <FigureValue
        figure={found.figure}
        lines={found.lines}
        name={name}
        content={content}
        onFocus={onFocus}
      />
    );
  const text = figureText(value);
  // 微小市场的财务数字不在正文里，出处是那一版的财务规则。
  return figureKey.startsWith("finance.") ? (
    <NumberButton
      label={`${name} ${text}`}
      onClick={() => onFocus(ruleFocus(content, "finance", name))}
    >
      {text}
    </NumberButton>
  ) : (
    text
  );
}

function findFigure(content: ReportContent, key: string) {
  const { sections, cost, scenarios, sample } = content;
  for (const row of cost.rows)
    for (const cell of [row.offPeak, row.peak]) {
      const figure = cell.figures.find((item) => item.key === key);
      if (figure) return { figure, lines: cell.lines };
    }
  const figure = [
    ...sections.flatMap((section) => section.figures),
    ...scenarios.shocks,
    ...scenarios.rows.flatMap((row) => [
      row.units,
      ...row.base,
      ...row.stressed,
    ]),
    ...sample.prices,
    ...sample.competitors.flatMap((item) => [item.price, item.monthlySales]),
  ].find((item: Figure) => item.key === key);
  return figure && { figure, lines: undefined };
}

/** 同一参数两版引用的版本不同，或只有一版引用。版本号按生效期各自计数，要带生效日期。 */
function ParamChanges({
  before: old,
  after: next,
  unrecorded = [],
}: {
  before: ParamRefView[];
  after: ParamRefView[];
  /** 没有记录单件成本用到哪些参数的版本，不能说参数没有变化。 */
  unrecorded?: number[];
}) {
  const names = [...new Set([...old, ...next].map(paramName))];
  if (!names.length && !unrecorded.length)
    return <span className="text-muted-foreground">参数版本没有变化</span>;
  const changes = names.map((name) => {
    const versions = (list: ParamRefView[]) => {
      const used = list.filter((param) => paramName(param) === name);
      return used.length
        ? used
            .map(
              ({ version, effectiveFrom }) =>
                `第 ${version} 版（${effectiveFrom} 起）`,
            )
            .join("、")
        : "未引用";
    };
    return (
      <span key={name} className="block wrap-anywhere">
        {name} <span className="block">{versions(old)} → </span>
        <span className="block">{versions(next)}</span>
      </span>
    );
  });
  return (
    <>
      {changes}
      {unrecorded.length > 0 && (
        <span className="block text-muted-foreground">
          第 {unrecorded.join("、")} 版没有记录单件成本用到的参数版本，不能对比
        </span>
      )}
    </>
  );
}

function paramName({ table, key }: ParamRefView) {
  return `${table}/${key}`;
}
