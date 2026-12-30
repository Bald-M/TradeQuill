import type { FirstBatch } from "@/lib/first-batch";
import { scroller, td, tdWrap, th } from "../shortlist/common";
import { decimal, money } from "./format";

const DAY = 86_400_000;
const dayNumber = (on: string) => Date.parse(on) / DAY;
const isoDay = (day: number) => new Date(day * DAY).toISOString().slice(0, 10);

/** 刻度取 1、2、5 的整十倍，上下都留到整刻度。 */
function scale(low: number, high: number) {
  const rough = (high - low) / 4;
  const unit = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((n) => n * unit).find((n) => n >= rough)!;
  const first = Math.floor(low / step);
  const last = Math.ceil(high / step);
  return Array.from(
    { length: last - first + 1 },
    (_, index) => (first + index) * step,
  );
}

/** 数字只在这里转成浮点用于定位，标注和表格都用平台返回的文本。 */
export function CashCurve({ result }: { result: FirstBatch }) {
  const { cash, events, cap, plan } = result;
  const over = plan.issues.some(({ code }) => code === "funding_cap");
  const start = dayNumber(cash[0].on);
  const span = Math.max(dayNumber(cash[cash.length - 1].on) - start, 1);
  const values = cash.map(({ occupied }) => Number(occupied));
  const ticks = scale(
    Math.min(0, ...values),
    Math.max(Number(cap.amount), Number(plan.peak.amount), 1),
  );
  const bottom = ticks[0];
  const top = ticks[ticks.length - 1];
  const x = (day: number) => ((day - start) / span) * 100;
  const y = (value: number) => ((top - value) / (top - bottom)) * 100;
  const steps = cash.map((point, index) => ({
    ...point,
    from: x(dayNumber(point.on)),
    to: index + 1 < cash.length ? x(dayNumber(cash[index + 1].on)) : 100,
  }));
  const line = `M0 ${y(0)}${steps
    .map(({ from }, index) => `H${from}V${y(values[index])}`)
    .join("")}`;
  const peakX = x(dayNumber(plan.peakOn));
  const peakY = y(Number(plan.peak.amount));
  const dates = [
    ...new Set([0, 1, 2, 3, 4].map((n) => Math.round((span * n) / 4))),
  ];
  const days = [...new Set([...cash, ...events].map(({ on }) => on))].sort();

  return (
    <div className="space-y-3">
      <div
        role="img"
        aria-label={`资金占用曲线：${cash[0].on} 至 ${cash[cash.length - 1].on}，最高 ${money(plan.peak)}（${plan.peakOn}），上限 ${money(cap)}`}
        className="rounded-lg border bg-card py-4 pr-6 pl-20 text-xs tabular-nums"
      >
        {/* 上限写在图外，曲线贴着上限走时也不会被文字盖住。 */}
        <p className="flex items-center gap-2 text-muted-foreground">
          <span className="w-6 border-t-2 border-dashed border-muted-foreground" />
          上限 {money(cap)}
        </p>
        <div className="relative mt-11 mb-6 h-56">
          <svg
            viewBox="0 0 100 100"
            preserveAspectRatio="none"
            className="absolute inset-0 size-full overflow-visible"
            fill="none"
          >
            {ticks.map((tick) => (
              <path
                key={tick}
                d={`M0 ${y(tick)}H100`}
                vectorEffect="non-scaling-stroke"
                className={
                  tick === 0 ? "stroke-muted-foreground" : "stroke-border"
                }
              />
            ))}
            <path
              d={`M0 ${y(Number(cap.amount))}H100`}
              vectorEffect="non-scaling-stroke"
              strokeWidth="1.5"
              strokeDasharray="6 4"
              className="stroke-muted-foreground"
            />
            <path
              d={`M${peakX} 0V${peakY}`}
              vectorEffect="non-scaling-stroke"
              className="stroke-muted-foreground"
            />
            <path
              d={line}
              vectorEffect="non-scaling-stroke"
              strokeWidth="2"
              strokeLinejoin="round"
              className="stroke-foreground"
            />
            {steps.map(({ on, occupied, from, to }) => (
              <rect
                key={on}
                x={from}
                y="0"
                width={to - from}
                height="100"
                pointerEvents="all"
              >
                <title>{`${on} 起占用 ${decimal(occupied)} CNY`}</title>
              </rect>
            ))}
          </svg>
          {ticks.map((tick) => (
            <span
              key={tick}
              className="absolute right-full -translate-y-1/2 pr-2 text-muted-foreground"
              style={{ top: `${y(tick)}%` }}
            >
              {tick.toLocaleString("en-US")}
            </span>
          ))}
          {dates.map((offset) => (
            <span
              key={offset}
              className={`absolute top-full pt-2 whitespace-nowrap text-muted-foreground ${offset === 0 ? "" : offset === span ? "-translate-x-full" : "-translate-x-1/2"}`}
              style={{ left: `${(offset / span) * 100}%` }}
            >
              {isoDay(start + offset)}
            </span>
          ))}
          <span
            className={`pointer-events-none absolute bottom-full pb-1 leading-4 font-medium whitespace-nowrap ${over ? "text-destructive" : ""} ${peakX <= 50 ? "" : "-translate-x-full text-right"}`}
            style={{ left: `${peakX}%` }}
          >
            最高 {money(plan.peak)}
            <br />
            {plan.peakOn}
            {over && "，超过上限"}
          </span>
          <span
            className={`pointer-events-none absolute size-2.5 -translate-1/2 rounded-full ring-2 ring-card ${over ? "bg-destructive" : "bg-foreground"}`}
            style={{ left: `${peakX}%`, top: `${peakY}%` }}
          />
        </div>
      </div>
      <details>
        <summary className="w-fit cursor-pointer rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring">
          查看每日资金进出
        </summary>
        <div
          role="region"
          aria-label="每日资金进出，可左右滚动"
          tabIndex={0}
          className={`mt-2 max-h-96 overflow-y-auto ${scroller}`}
        >
          <table className="w-full tabular-nums">
            <caption className="sr-only">每日资金进出</caption>
            <thead className="bg-muted/60">
              <tr>
                <th scope="col" className={th}>
                  日期
                </th>
                <th scope="col" className={th}>
                  事项
                </th>
                <th scope="col" className={`${th} text-right`}>
                  进出（CNY）
                </th>
                <th scope="col" className={`${th} text-right`}>
                  资金占用（CNY）
                </th>
              </tr>
            </thead>
            <tbody>
              {days.map((on) => {
                const items = events.filter((event) => event.on === on);
                const point = cash.find((entry) => entry.on === on);
                return (
                  <tr key={on} className="border-t">
                    <th scope="row" className={`${td} text-left font-normal`}>
                      {on}
                    </th>
                    <td className={tdWrap}>
                      {items.map((event, index) => (
                        <p key={index}>{event.label}</p>
                      ))}
                    </td>
                    <td className={`${td} text-right`}>
                      {items.map((event, index) => (
                        <p key={index}>
                          {event.amount.startsWith("-") ? "" : "+"}
                          {decimal(event.amount)}
                        </p>
                      ))}
                    </td>
                    <td className={`${td} text-right`}>
                      {point ? decimal(point.occupied) : "不变"}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </details>
    </div>
  );
}
