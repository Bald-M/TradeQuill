import { useCallback, useEffect, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { SelectField } from "@/components/ui/select";
import { errorText, type ParamRefView } from "@/lib/amazon-ops";
import {
  compareReports,
  getReport,
  type DiffValue,
  type Figure,
  type ReportContent,
  type ReportDiff,
  type ReportVersion,
  type ReportView,
} from "@/lib/amazon-reports";
import { scroller, tdWrap, th, type OpenFocus } from "../shortlist/common";
import { Block, FigureValue, figureText, gateLabels } from "./common";

type State =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | {
      kind: "ready";
      diff: ReportDiff;
      /** 另一版的完整内容，用来打开那一版数字的出处。 */
      content: ReportContent;
    };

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
      return { kind: "ready", diff, content };
    } catch (error) {
      return { kind: "failed", message: errorText(error) };
    }
  }, [older, other.id, current.id]);

  useEffect(() => {
    let active = true;
    setState({ kind: "loading" });
    void read().then((next) => {
      if (active) setState(next);
    });
    return () => {
      active = false;
    };
  }, [read, attempt]);

  return (
    <Block id="report-diff" title="版本对比">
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
            onClick={() => retry(attempt + 1)}
          >
            重新对比
          </Button>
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
  const { base, target, figures, gates, texts, unchanged } = diff;
  const nothing = !figures.length && !gates.length && !texts.length;
  return (
    <>
      <p className="text-sm font-medium">
        第 {base.reportNo} 版 → 第 {target.reportNo} 版
      </p>
      {gates.length > 0 && (
        <ul className="space-y-1 text-sm">
          {gates.map(({ gate, label, before, after }) => (
            <li key={gate}>
              {gate} {label}：{gateLabels[before]} → {gateLabels[after]}
            </li>
          ))}
        </ul>
      )}
      {figures.length > 0 && (
        <div
          role="region"
          aria-label="有变化的数字"
          tabIndex={0}
          className={`${scroller} dark:scheme-dark`}
        >
          <table className="w-full border-collapse text-sm [&_button]:whitespace-nowrap [&_td]:px-2 [&_th]:px-2">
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
                    className={`${tdWrap} min-w-32 text-left font-medium`}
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
                  <td className={`${tdWrap} min-w-44 text-xs leading-5`}>
                    {/* 只有一版有的数字没有可比的参数。 */}
                    {before && after && (
                      <ParamChanges before={before} after={after} />
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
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
        {nothing
          ? "两版的数字、门禁和文字都相同。"
          : `另有 ${unchanged} 个数字没有变化。`}
      </p>
    </>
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
  return found ? (
    <FigureValue
      figure={found.figure}
      lines={found.lines}
      name={name}
      content={content}
      onFocus={onFocus}
    />
  ) : (
    figureText(value)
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
  before: { params: old },
  after: { params: next },
}: {
  before: DiffValue;
  after: DiffValue;
}) {
  const names = [...new Set([...old, ...next].map(paramName))];
  if (!names.length)
    return <span className="text-muted-foreground">参数版本没有变化</span>;
  return names.map((name) => {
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
}

function paramName({ table, key }: ParamRefView) {
  return `${table}/${key}`;
}
