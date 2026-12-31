import { Fragment, useRef, useState } from "react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  CHECKS,
  type Metric,
  type ShortlistRow,
  type ShortlistView,
} from "@/lib/amazon-ops";
import {
  failing,
  productName,
  share,
  ruleFocus,
  count,
  type Focus,
  NumberButton,
  missingCell,
  uncalculated,
  th,
  td,
  tdWrap,
  pinned,
  scroller,
  type OpenFocus,
  ColumnJumps,
  displayMoney,
  seasonText,
  ConclusionText,
} from "./common";

/** 数值带单位：用写入时记录的单位；没写单位时按指标约定的写法，`{}` 为数值。 */
function withUnit(metric: Metric, fallback: string, value = metric.value) {
  return metric.unit
    ? `${value} ${metric.unit}`
    : fallback.replace("{}", value);
}

function MetricCell({
  row,
  name,
  label,
  unit = "{}",
  format = (value: string) => value,
  danger = false,
  onFocus,
}: {
  row: ShortlistRow;
  name: string;
  label: string;
  /** 没写单位时的约定写法，`{}` 为数值。 */
  unit?: string;
  format?: (value: string) => string;
  danger?: boolean;
  onFocus: (focus: Focus) => void;
}) {
  const metric = row.metrics[name];
  if (!metric) return missingCell;
  const text = withUnit(metric, unit, format(metric.value));
  return (
    <NumberButton
      danger={danger}
      label={`${productName(row)} ${label} ${text}`}
      onClick={() =>
        onFocus({
          kind: "metric",
          label: `${productName(row)} · ${label}`,
          metric,
        })
      }
    >
      {text}
    </NumberButton>
  );
}

const COST_COLUMNS = [
  ["freight", "头程"],
  ["fulfillment", "FBA 配送费"],
  ["storage", "月仓储费"],
  ["duty", "关税"],
  ["landed", "到岸成本"],
  ["grossMargin", "毛利率"],
  ["roi", "ROI"],
  ["cashTied", "压款估算"],
  ["purchaseCeiling", "采购价上限"],
] as const;
const SEASONS = [
  ["offPeak", "淡季"],
  ["peak", "旺季"],
] as const;

export function OfferLink({ url }: { url: string }) {
  const [state, setState] = useState<"idle" | "ok" | "failed">("idle");
  return (
    <div>
      <button
        type="button"
        className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
        title={url}
        aria-label="复制 1688 商品链接"
        onClick={async () => {
          try {
            await writeText(url);
            setState("ok");
          } catch {
            setState("failed");
          }
        }}
      >
        复制链接
      </button>
      {state === "ok" && (
        <span role="status" className="ml-1 text-xs">
          已复制
        </span>
      )}
      {state === "failed" && (
        <p
          role="alert"
          className="max-w-40 text-xs whitespace-normal wrap-anywhere select-text"
        >
          复制失败，请手动复制 {url}
        </p>
      )}
    </div>
  );
}

function ProductImage({ row }: { row: ShortlistRow }) {
  const [failed, setFailed] = useState(false);
  return row.product.image && !failed ? (
    <img
      alt={`${productName(row)} 主图`}
      className="size-12 rounded-md border object-contain"
      src={row.product.image}
      onError={() => setFailed(true)}
    />
  ) : (
    missingCell
  );
}

function CostCells({
  row,
  asOf,
  onFocus,
}: {
  row: ShortlistRow;
  asOf: string;
  onFocus: OpenFocus;
}) {
  const cost = row.cost;
  return (
    <>
      <td className={`${tdWrap} min-w-32 max-w-52 text-xs`}>
        <span className="mr-1">{cost.channel ?? "无方案"}</span>
        {cost.dailySales && (
          <NumberButton
            label={`${productName(row)} 目标日销`}
            onClick={() =>
              onFocus({
                kind: "cost",
                label: `${productName(row)} · 目标日销`,
                side: cost[cost.plannedSeason ?? "offPeak"],
                row,
                asOf,
              })
            }
          >
            {cost.dailySales} 件/日
          </NumberButton>
        )}
        {cost.plannedSeason && (
          <p className="text-muted-foreground">
            计划发货在{cost.plannedSeason === "peak" ? "旺季" : "淡季"}
          </p>
        )}
        {cost.warnings.map((warning) => (
          <p
            key={warning}
            className="mt-1 rounded bg-warning p-1 text-warning-foreground"
          >
            {warning}
          </p>
        ))}
      </td>
      {COST_COLUMNS.map(([field, title]) =>
        SEASONS.map(([season, label]) => {
          const side = cost[season];
          const value = side.values?.[field];
          const number = value !== undefined ? seasonText(value) : null;
          const equivalent =
            typeof value === "object" && value.equivalent
              ? displayMoney(value.equivalent)
              : null;
          const planned = season === cost.plannedSeason;
          const expired = side.status === "expired";
          return (
            <td
              key={season + field}
              className={`${td} ${season === "offPeak" ? "border-l" : ""} ${expired ? "bg-warning text-warning-foreground" : planned ? "bg-muted/40 font-medium" : ""}`}
            >
              <NumberButton
                label={`${productName(row)} ${label} ${title} ${number ?? (expired ? "报价过期" : "未计算")}${equivalent ? " / " + equivalent : ""}`}
                onClick={() =>
                  onFocus({
                    kind: "cost",
                    label: `${productName(row)} · ${label}${title}`,
                    field,
                    side,
                    row,
                    asOf,
                  })
                }
              >
                {number ?? (expired ? "报价过期" : uncalculated)}
                {equivalent && (
                  <span className="block text-xs font-normal text-muted-foreground">
                    {equivalent}
                  </span>
                )}
              </NumberButton>
              {field === "storage" && side.values && (
                <p className="text-xs text-muted-foreground">
                  单件分摊 · 点看各月
                </p>
              )}
            </td>
          );
        }),
      )}
    </>
  );
}

export function MainTable({
  view,
  onFocus,
  onAsk,
}: {
  view: ShortlistView;
  onFocus: OpenFocus;
  onAsk?: (row: ShortlistRow, opener: HTMLElement) => void;
}) {
  const table = useRef<HTMLDivElement>(null);
  return (
    <section aria-labelledby="shortlist-main" className="min-w-0 space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="shortlist-main" className="text-base font-semibold">
          选品简化表
        </h2>
        <ColumnJumps
          groups={["基本信息", "六项", "硬指标", "成本", "结论"]}
          table={table}
        />
      </div>
      <div
        ref={table}
        role="region"
        aria-labelledby="shortlist-main"
        tabIndex={0}
        className={scroller}
      >
        <table className="w-full border-collapse text-sm tabular-nums">
          <thead className="bg-muted/60">
            <tr className="border-b">
              <th scope="colgroup" data-group="0" colSpan={5} className={th}>
                基本信息
              </th>
              <th scope="colgroup" data-group="1" colSpan={6} className={th}>
                手册六项
              </th>
              <th scope="colgroup" data-group="2" colSpan={7} className={th}>
                硬指标
              </th>
              <th scope="col" data-group="3" rowSpan={2} className={th}>
                成本试算
              </th>
              {COST_COLUMNS.map(([field, label]) => (
                <th
                  key={field}
                  scope="colgroup"
                  colSpan={2}
                  className={`${th} border-l text-center`}
                >
                  {label}
                </th>
              ))}
              <th scope="colgroup" data-group="4" colSpan={3} className={th}>
                结论
              </th>
            </tr>
            <tr className="border-b">
              <th scope="col" className={`${th} ${pinned}`}>
                序号 · 中英文品名
              </th>
              {[
                "主图",
                "ASIN",
                "类目",
                "1688 采购价",
                ...CHECKS.map(([, label]) => label),
                "月销",
                "售价",
                "重量",
                "尺寸（长 × 宽 × 高）",
                "尺寸分段",
                "垄断 · Listing",
                "核心词 CPC",
              ].map((label) => (
                <th key={label} scope="col" className={th}>
                  {label}
                </th>
              ))}
              {COST_COLUMNS.map(([field]) =>
                SEASONS.map(([season, label]) => (
                  <th
                    key={season + field}
                    scope="col"
                    className={`${th} ${season === "offPeak" ? "border-l" : ""}`}
                  >
                    {label}
                  </th>
                )),
              )}
              {["是否通过", "未通过原因", "备注"].map((label) => (
                <th scope="col" key={label} className={th}>
                  {label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {view.rows.map((row, index) => {
              const concentration = row.rules.concentration;
              const product = row.product;
              const zh = productName(row);
              const side = row.cost.offPeak.values
                ? row.cost.offPeak
                : row.cost.peak;
              return (
                <tr key={row.id} className="border-b last:border-0">
                  <th
                    scope="row"
                    className={`${tdWrap} ${pinned} text-left font-medium`}
                  >
                    <span className="mr-2 text-muted-foreground">
                      {index + 1}
                    </span>
                    {zh}
                    {product.titleEn && product.titleEn !== zh && (
                      <p className="mt-0.5 text-xs font-normal text-muted-foreground">
                        {product.titleEn}
                      </p>
                    )}
                  </th>
                  <td className={`${td} min-w-16`}>
                    <ProductImage row={row} key={product.image} />
                  </td>
                  <td className={`${td} font-mono text-xs`}>
                    {row.asin}
                    {onAsk && (
                      <button
                        type="button"
                        className="mt-0.5 block font-sans text-muted-foreground underline underline-offset-2 hover:text-foreground"
                        aria-label={`在对话里问「${zh}」`}
                        onClick={(event) => onAsk(row, event.currentTarget)}
                      >
                        在对话里问
                      </button>
                    )}
                  </td>
                  <td className={`${tdWrap} min-w-28 max-w-52`}>
                    {product.category ?? missingCell}
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="purchase_price"
                      label="1688 价"
                      unit="¥{}"
                      onFocus={onFocus}
                    />
                    {product.offerUrl && (
                      <OfferLink
                        key={product.offerUrl}
                        url={product.offerUrl}
                      />
                    )}
                  </td>
                  {CHECKS.map(([code, label]) => {
                    const check = row.checks.find((c) => c.code === code);
                    return (
                      <td key={code} className={td}>
                        {check ? (
                          <NumberButton
                            label={`${zh} ${label} ${check.passed ? "符合" : "不符合"}`}
                            onClick={() =>
                              onFocus({
                                kind: "check",
                                label: `${zh} · ${label}`,
                                check,
                              })
                            }
                          >
                            {check.passed ? "✓" : "✗"}
                          </NumberButton>
                        ) : (
                          missingCell
                        )}
                      </td>
                    );
                  })}
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="monthly_units"
                      label="月销"
                      format={count}
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="price"
                      label="售价"
                      unit="${}"
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="weight"
                      label="重量"
                      unit="{}g"
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    {["length", "width", "height"].map((name, i) => (
                      <Fragment key={name}>
                        {i > 0 && " × "}
                        <MetricCell
                          row={row}
                          name={name}
                          label={["长", "宽", "高"][i]}
                          unit="{} cm"
                          onFocus={onFocus}
                        />
                      </Fragment>
                    ))}
                  </td>
                  <td className={td}>
                    <NumberButton
                      label={`${zh} 尺寸分段`}
                      onClick={() =>
                        onFocus({
                          kind: "cost",
                          label: `${zh} · 尺寸分段`,
                          side,
                          row,
                          asOf: view.asOf,
                        })
                      }
                    >
                      {side.values?.sizeTier ?? uncalculated}
                    </NumberButton>
                  </td>
                  <td className={td}>
                    {concentration.details?.listing ? (
                      <NumberButton
                        label={`${zh} Listing 口径垄断系数`}
                        danger={
                          failing(concentration) &&
                          ["exclude", "review"].includes(
                            concentration.details.listing.band,
                          )
                        }
                        onClick={() =>
                          onFocus(
                            ruleFocus(row, "concentration", `${zh} · 垄断系数`),
                          )
                        }
                      >
                        {share(concentration.details.listing)}
                      </NumberButton>
                    ) : (
                      missingCell
                    )}
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="core_keyword_cpc"
                      label="核心词 CPC"
                      unit="${}"
                      danger={failing(row.rules.cpc)}
                      onFocus={onFocus}
                    />
                  </td>
                  <CostCells row={row} asOf={view.asOf} onFocus={onFocus} />
                  <td className={td}>
                    <ConclusionText row={row} />
                  </td>
                  <td
                    className={`${tdWrap} min-w-64 max-w-80 text-xs leading-5`}
                  >
                    {row.conclusion.reasons.join("，") || missingCell}
                  </td>
                  <td className={`${tdWrap} min-w-40 max-w-64`}>
                    {[product.notes, ...row.risks.map((r) => r.note)]
                      .filter(Boolean)
                      .join("，") || missingCell}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
