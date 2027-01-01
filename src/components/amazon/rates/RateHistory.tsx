import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import {
  confirmRate,
  rateError,
  type Draft,
  type Freight,
  type RateEntry,
  type RateLibraryData,
} from "@/lib/logistics-rates";
import { RatePages } from "./RatePages";
import { SavedOriginal } from "./Original";
import { entryName, periodNames, PickField, statusNames } from "./controls";
import { mentionsTax } from "./import";

const unit = (f: Freight) => (f.quote.billing === "m3" ? "m³" : "kg");
const basis = (f: Freight) => {
  const billing = f.quote.billing;
  return billing === "m3"
    ? "按体积"
    : billing === "actual_kg"
      ? "实重（不计抛）"
      : "实重与体积重取大，除数 " + billing.kg.divisor_cm3;
};

// 草稿只有包税和不包税两种，原文没写时要另外标出，免得和写明不包税的分不清。
function Tax({ included, unstated }: { included: boolean; unstated: boolean }) {
  return (
    <>
      {included ? "包税" : "不包税"}
      {unstated && (
        <>
          {" "}
          <span className="rounded bg-warning px-1 text-warning-foreground">
            原文没写是否包税，请核对
          </span>
        </>
      )}
    </>
  );
}

export function RateSummary({
  detail: d,
  taxUnstated = false,
}: {
  detail: Draft["detail"];
  taxUnstated?: boolean;
}) {
  if (d.kind === "freight")
    return (
      <>
        {d.quote.bands[0].rate} {d.quote.currency}/{unit(d)} ·{" "}
        {d.quote.bands.length} 档<br />
        {d.quote.transit_days} 天 ·{" "}
        <Tax included={d.quote.tax_included} unstated={taxUnstated} />
      </>
    );
  if (d.kind === "fulfillment") return <>{d.bands.length} 个重量档 · USD/件</>;
  return <>{Object.keys(d.schedule.per_ft3_usd).length} 个月 · USD/ft³</>;
}

function Terms({
  detail: d,
  taxUnstated,
}: {
  detail: Draft["detail"];
  taxUnstated: boolean;
}) {
  if (d.kind === "freight") {
    const q = d.quote;
    return (
      <div className="grid gap-2">
        <p>
          {d.forwarder} · {d.contact || "未填联系人"} · {periodNames[d.period]}{" "}
          · {q.transit_days} 天 ·{" "}
          <Tax included={q.tax_included} unstated={taxUnstated} />
        </p>
        <p>
          {basis(d)} · 最低计费 {q.minimum} {unit(d)}
        </p>
        <ul className="flex flex-wrap gap-2">
          {q.bands.map((b) => (
            <li key={b.from} className="rounded-md border px-3 py-2">
              {b.from} {unit(d)} 起 · <strong>{b.rate}</strong> {q.currency}/
              {unit(d)}
            </li>
          ))}
        </ul>
        <p>
          固定附加费 {q.extra_flat} {q.currency} · 每箱加收 {q.extra_per_carton}{" "}
          {q.currency} · 附加费率（小数） {q.extra_rate}
        </p>
      </div>
    );
  }
  if (d.kind === "fulfillment")
    return (
      <div className="space-y-2">
        <p>按计费重上限匹配 · 每件美元价</p>
        {d.bands.map((b) => (
          <p key={b.max_lb}>
            ≤ {b.max_lb} lb · 低价 {b.low_usd} · 常规 {b.regular_usd} · 高价{" "}
            {b.high_usd}
            {b.step && (
              <>
                {" "}
                · 超过 {b.step.above_lb} lb 后每 {b.step.every_lb} lb 加收{" "}
                {b.step.usd} USD
              </>
            )}
          </p>
        ))}
      </div>
    );
  const s = d.schedule;
  const u = s.utilization;
  return (
    <div className="space-y-2">
      <ul className="flex flex-wrap gap-2">
        {Object.entries(s.per_ft3_usd).map(([month, price]) => (
          <li className="rounded-md border p-2" key={month}>
            {month} · {price} USD/ft³
          </li>
        ))}
      </ul>
      <p>
        卖家天数门槛 {u.after_seller_days} 天 · 在库门槛 {u.after_stock_days} 天
        · 最低体积 {u.min_ft3} ft³
      </p>
      {u.bands.length ? (
        u.bands.map((b) => (
          <p key={b.over_weeks}>
            超过 {b.over_weeks} 周加收 {b.per_ft3_usd} USD/ft³
          </p>
        ))
      ) : (
        <p>无利用率附加费</p>
      )}
      <p>每月 {s.assessment_day} 日评估超龄费</p>
      {s.aged.length ? (
        s.aged.map((b) => (
          <p key={b.from_days}>
            从 {b.from_days} 天起 · {b.per_ft3_usd} USD/ft³ · 每件最低{" "}
            {b.min_item_usd} USD · 豁免类目{" "}
            {b.exempt_categories?.join("、") || "无"}
          </p>
        ))
      ) : (
        <p>无超龄附加费</p>
      )}
    </div>
  );
}

// 比较时消去十进制文本中无意义的零，展示和提交保留原文。
function decimalKey(value: string) {
  const [integer, fraction = ""] = value.split(".");
  return integer.replace(/^0+(?=\d)/, "") + "." + fraction.replace(/0+$/, "");
}
function billingKey({ quote: { billing } }: Freight) {
  return typeof billing === "string"
    ? billing
    : "kg:" + decimalKey(billing.kg.divisor_cm3);
}

// 金额按平台返回的原文展示。数值转换仅用于条形宽度，不参与报价比较或成本试算。
function Trend({ rows, freight }: { rows: RateEntry[]; freight: Freight }) {
  const q = freight.quote;
  const [threshold, setThreshold] = useState(q.bands[0].from);
  const points = rows.flatMap(({ draft }) => {
    const d = draft.detail;
    if (
      d.kind !== "freight" ||
      d.period !== freight.period ||
      billingKey(d) !== billingKey(freight) ||
      d.quote.currency !== q.currency ||
      d.quote.tax_included !== q.tax_included
    )
      return [];
    const band = d.quote.bands.find(
      (b) => decimalKey(b.from) === decimalKey(threshold),
    );
    return band ? [{ date: draft.effectiveFrom, rate: band.rate }] : [];
  });
  const max = points.reduce((v, p) => Math.max(v, Number(p.rate)), 0);
  return (
    <figure
      aria-label="价格走势"
      className="grid min-w-0 gap-3 rounded-lg border p-4"
    >
      <figcaption className="font-medium">
        价格走势 · {q.currency}/{unit(freight)}
      </figcaption>
      <p className="text-muted-foreground">
        仅比较同一计费方式、币种、时段、包税条件与档位起点的已确认单价，不含附加费。
      </p>
      {q.bands.length > 1 && (
        <PickField
          label="档位起点"
          value={threshold}
          change={setThreshold}
          options={q.bands.map((b) => ({
            value: b.from,
            label: b.from + " " + unit(freight) + " 起",
          }))}
        />
      )}
      {points.map((p) => (
        <div key={p.date} className="flex items-center gap-3 tabular-nums">
          <time>{p.date}</time>
          <div
            className="h-2 min-w-8 flex-1 rounded-full bg-muted"
            aria-hidden="true"
          >
            <div
              className="h-full rounded-full bg-primary"
              style={{ width: (Number(p.rate) / max) * 100 + "%" }}
            />
          </div>
          <strong className="min-w-14 text-right break-all">{p.rate}</strong>
        </div>
      ))}
      {points.length < 2 && (
        <p className="text-muted-foreground">
          至少需要两期可比的已确认报价才能观察走势。
        </p>
      )}
    </figure>
  );
}

type Props = {
  entry: RateEntry;
  lib: RateLibraryData;
  back: () => void;
  edit: () => void;
  impact: () => void;
  open: (entry: RateEntry) => void;
  confirmed: () => Promise<boolean>;
};
export function RateHistory({
  entry,
  lib,
  back,
  edit,
  impact,
  open,
  confirmed,
}: Props) {
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [text, setText] = useState("");
  const pending = entry.status === "pending";
  const { draft } = entry;
  useUnsavedChanges({ dirty: false, busy, save: async () => false });
  async function confirm() {
    if (busy || !checked) return;
    setBusy(true);
    setError("");
    try {
      await confirmRate(entry);
      await confirmed();
    } catch (e) {
      setError(rateError(e, "确认失败，请重新核对或刷新费率库。"));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="min-w-0">
      <CardContent className="grid min-w-0 gap-5 text-sm leading-6 break-words tabular-nums">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-base font-medium">
            {entryName(entry)}{" "}
            <Badge variant="secondary">{statusNames[entry.status]}</Badge>
          </h2>
          <Button
            type="button"
            variant="outline"
            onClick={back}
            disabled={busy}
          >
            返回费率库
          </Button>
        </div>
        <div className="space-y-2">
          <p>
            {draft.effectiveFrom} 至 {draft.effectiveTo}（不含结束日）
          </p>
          <Terms
            detail={draft.detail}
            taxUnstated={pending && !!text && !mentionsTax(text)}
          />
          <p className="text-muted-foreground">参数键 · {entry.key}</p>
        </div>
        <SavedOriginal entry={entry} onText={setText}>
          {pending && lib.access === "owner" && (
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex items-center gap-2">
                <Checkbox
                  checked={checked}
                  disabled={busy}
                  onChange={(e) => setChecked(e.target.checked)}
                />
                已对照原件核对金额、计费条件和生效期
              </label>
              <Button
                type="button"
                disabled={!checked}
                aria-disabled={busy}
                onClick={() => void confirm()}
              >
                {busy ? "正在确认…" : "确认生效"}
              </Button>
            </div>
          )}
        </SavedOriginal>
        {error && (
          <p
            role="alert"
            className="rounded-md bg-destructive/10 p-3 text-destructive"
          >
            {error}
          </p>
        )}
        {pending ? (
          <div className="flex flex-wrap items-center gap-3">
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={edit}
            >
              修订草稿
            </Button>
            {lib.access !== "owner" && (
              <span className="text-muted-foreground">
                仅绑定的负责人可确认。
              </span>
            )}
          </div>
        ) : (
          <Button type="button" className="justify-self-start" onClick={impact}>
            查看变动影响
          </Button>
        )}
        <RatePages scope="history" lib={lib} rateId={entry.id} disabled={busy}>
          {(entries) => {
            const rows = entries
              .filter(
                (e) =>
                  e.status !== "pending" &&
                  e.key === entry.key &&
                  e.draft.detail.kind === draft.detail.kind,
              )
              .sort((a, b) =>
                a.draft.effectiveFrom.localeCompare(b.draft.effectiveFrom),
              );
            return (
              <div className="grid min-w-0 items-start gap-4 xl:grid-cols-2">
                <section className="min-w-0">
                  <h3 className="mb-3 font-medium">生效期时间轴</h3>
                  {rows.length ? (
                    <ol aria-label="生效期时间轴" className="ml-2 border-l">
                      {rows.map((e) => (
                        <li
                          key={e.id}
                          className="relative grid gap-1 pb-4 pl-5"
                        >
                          <span
                            aria-hidden="true"
                            className="absolute top-2 -left-1.5 size-3 rounded-full border-2 border-background bg-primary"
                          />
                          <div>
                            {e.draft.effectiveFrom} 至 {e.draft.effectiveTo} ·{" "}
                            {statusNames[e.status]}
                          </div>
                          <div className="text-muted-foreground">
                            <RateSummary detail={e.draft.detail} />
                          </div>
                          {e.id === entry.id ? (
                            <span className="font-medium">当前查看</span>
                          ) : (
                            <Button
                              type="button"
                              disabled={busy}
                              className="justify-self-start px-0"
                              variant="link"
                              onClick={() => open(e)}
                            >
                              查看该期原件
                            </Button>
                          )}
                        </li>
                      ))}
                    </ol>
                  ) : (
                    <p className="text-muted-foreground">
                      还没有已确认的生效期。
                    </p>
                  )}
                </section>
                {draft.detail.kind === "freight" && (
                  <Trend rows={rows} freight={draft.detail} />
                )}
              </div>
            );
          }}
        </RatePages>
      </CardContent>
    </Card>
  );
}
