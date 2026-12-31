import type { ReportContent, Scenario } from "@/lib/amazon-reports";
import { scroller, td, tdWrap, th, type OpenFocus } from "../shortlist/common";
import { FigureValue, scrollHint, seasonLabels, useOverflow } from "./common";

const firstColumn =
  "sticky left-0 z-10 w-32 min-w-32 max-w-32 border-r bg-card text-left font-medium wrap-anywhere";
/** 单元格收窄一点，两个渠道的四列在最小窗口里一般不用滚动。 */
const table = "w-full border-collapse text-sm [&_td]:px-1.5 [&_th]:px-1.5";
const seasons = ["offPeak", "peak"] as const;

/** 费用项 × 渠道淡旺季。费用项多，放在行上，窄窗口里也能并排比较各渠道。 */
export function CostMatrix({
  content,
  onFocus,
}: {
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const { cost, channel: plannedChannel, plannedSeason } = content;
  const [area, overflows] = useOverflow();
  const columns = cost.rows.flatMap((row) =>
    seasons.map((season) => ({
      name: `${row.channel} ${seasonLabels[season]}`,
      season,
      planned: row.channel === plannedChannel && season === plannedSeason,
      cell: row[season],
    })),
  );
  const items =
    columns.find(({ cell }) => cell.figures.length)?.cell.figures ?? [];
  // 所有格都算不出时，仍留一行写各格的原因。
  const height = Math.max(items.length, 1);
  return (
    <div className="space-y-2">
      <h3 className="text-sm font-medium">
        各渠道淡旺季成本与利润
        {overflows && scrollHint}
      </h3>
      {cost.reason && (
        <p className="text-sm text-muted-foreground">未计算：{cost.reason}</p>
      )}
      {cost.warnings.map((warning) => (
        <p
          key={warning}
          className="rounded bg-warning px-2 py-1 text-sm text-warning-foreground"
        >
          {warning}
        </p>
      ))}
      {columns.length > 0 && (
        <div
          ref={area}
          role="region"
          aria-label="各渠道淡旺季成本与利润"
          tabIndex={0}
          className={`${scroller} dark:scheme-dark`}
        >
          <table className={table}>
            <thead className="bg-muted/60">
              <tr>
                <th
                  scope="col"
                  rowSpan={2}
                  className={`${th} ${firstColumn} text-xs`}
                >
                  费用项
                </th>
                {cost.rows.map((row) => (
                  <th
                    key={row.channel}
                    scope="colgroup"
                    colSpan={2}
                    className={th}
                  >
                    {row.channel}
                  </th>
                ))}
              </tr>
              <tr className="border-b">
                {columns.map(({ name, season, planned }) => (
                  <th key={name} scope="col" className={th}>
                    {seasonLabels[season]}
                    {planned && "（计划）"}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {Array.from({ length: height }, (_, index) => (
                <tr key={index} className="border-b last:border-b-0">
                  <th scope="row" className={`${tdWrap} ${firstColumn}`}>
                    {items[index]?.label ?? "全部费用"}
                  </th>
                  {columns.map(({ name, cell }) =>
                    cell.error === null ? (
                      <td key={name} className={td}>
                        <FigureValue
                          figure={cell.figures[index]}
                          name={`${name} ${cell.figures[index].label}`}
                          content={content}
                          lines={cell.lines}
                          onFocus={onFocus}
                        />
                      </td>
                    ) : (
                      index === 0 && (
                        <td
                          key={name}
                          rowSpan={height}
                          className={`${tdWrap} min-w-28 text-muted-foreground`}
                        >
                          未计算
                          <span className="block text-xs leading-5">
                            {cell.error}
                          </span>
                        </td>
                      )
                    ),
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

/** 保守、目标、上行三档，各有基准和七项同时冲击两行。 */
export function Scenarios({
  content,
  onFocus,
}: {
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const { reason, shocks, rows } = content.scenarios;
  const [area, overflows] = useOverflow();
  const columns = rows.find((row) => row.base.length)?.base ?? [];
  return (
    <div className="space-y-2">
      <h3 className="text-sm font-medium">
        <span id="report-scenarios">三档销售情景</span>
        {overflows && scrollHint}
      </h3>
      {shocks.length > 0 && (
        <p className="flex flex-wrap gap-x-3 gap-y-1 text-sm">
          <span className="text-muted-foreground">七项同时冲击：</span>
          {shocks.map((shock) => (
            <span key={shock.key}>
              {shock.label}{" "}
              <FigureValue
                figure={shock}
                name={`冲击 ${shock.label}`}
                content={content}
                signed
                onFocus={onFocus}
              />
            </span>
          ))}
        </p>
      )}
      {reason && (
        <p className="text-sm text-muted-foreground">利润未计算：{reason}</p>
      )}
      {rows.length > 0 && (
        <div
          ref={area}
          role="region"
          aria-labelledby="report-scenarios"
          tabIndex={0}
          className={`${scroller} dark:scheme-dark`}
        >
          {/* 放不下时先让「估算」换行，数字和单位不拆开。 */}
          <table
            className={`${table} [&_button]:whitespace-nowrap [&_td]:whitespace-normal`}
          >
            <thead className="bg-muted/60">
              <tr className="border-b">
                <th scope="col" className={`${th} ${firstColumn} text-xs`}>
                  情景
                </th>
                <th scope="col" className={th}>
                  月销量
                </th>
                {columns.map((figure) => (
                  <th key={figure.label} scope="col" className={th}>
                    {figure.label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.flatMap((row) => [
                <ScenarioRow
                  key={`${row.code}/base`}
                  row={row}
                  content={content}
                  onFocus={onFocus}
                />,
                row.stressed.length > 0 && (
                  <ScenarioRow
                    key={`${row.code}/stressed`}
                    row={row}
                    stressed
                    content={content}
                    onFocus={onFocus}
                  />
                ),
              ])}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

function ScenarioRow({
  row,
  stressed = false,
  content,
  onFocus,
}: {
  row: Scenario;
  stressed?: boolean;
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const variant = stressed ? "七项同时冲击" : "基准";
  const name = `${row.label} ${variant}`;
  return (
    <tr className="border-b last:border-b-0">
      <th scope="row" className={`${tdWrap} ${firstColumn}`}>
        {row.label}{" "}
        <span className="block text-xs font-normal text-muted-foreground">
          {variant}
        </span>
      </th>
      <td className={td}>
        {!stressed && (
          <FigureValue
            figure={row.units}
            name={`${row.label} ${row.units.label}`}
            content={content}
            onFocus={onFocus}
          />
        )}
      </td>
      {(stressed ? row.stressed : row.base).map((figure) => (
        <td key={figure.key} className={td}>
          <FigureValue
            figure={figure}
            name={`${name} ${figure.label}`}
            content={content}
            onFocus={onFocus}
          />
        </td>
      ))}
    </tr>
  );
}
