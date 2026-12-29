import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import {
  useNavigationSaving,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import { actorLabel } from "@/lib/amazon-ops";
import { isDateValue } from "@/lib/date-input";
import {
  rateError,
  previewImpact,
  recalculateRates,
  rateCalculation,
  type RateEntry,
  type RateImpactData,
  type Calculation,
} from "@/lib/logistics-rates";
import { DayField, PickField, entryName, kinds, periodNames } from "./controls";

function Trace({ id, label }: { id: string; label: string }) {
  const [record, setRecord] = useState<Calculation>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);
  async function load() {
    if (loading) return;
    if (record) {
      setRecord(undefined);
      return;
    }
    setError(false);
    setLoading(true);
    try {
      setRecord(await rateCalculation(id));
    } catch {
      setError(true);
    } finally {
      setLoading(false);
    }
  }
  return (
    <div className="min-w-0">
      <Button
        type="button"
        variant="link"
        className="px-0"
        aria-expanded={!!record}
        aria-disabled={loading}
        onClick={() => void load()}
      >
        {record ? "收起" : loading ? "读取中…" : "查看"}
        {label}
      </Button>
      {error && (
        <p role="alert" className="text-destructive">
          试算记录读取失败，请重试。
        </p>
      )}
      {record && (
        <section className="grid min-w-0 gap-2 rounded-md border p-3 text-xs">
          <p>
            {record.kind} · {actorLabel(record.calculatedBy)} ·{" "}
            {record.calculatedAt}
          </p>
          <p>
            记录 {record.id} · 参数日期 {record.asOf}
          </p>
          {[
            ["输入与证据", record.input],
            ["引用参数", record.paramRefs],
            ["计算明细", record.breakdown],
            ["完整矩阵", record.output],
          ].map(([title, data]) => (
            <details key={String(title)}>
              <summary className="cursor-pointer focus-visible:ring-2 focus-visible:ring-ring">
                {String(title)}
              </summary>
              <pre
                tabIndex={0}
                className="mt-2 max-h-60 overflow-auto rounded-md bg-muted p-3 break-all whitespace-pre-wrap"
              >
                {JSON.stringify(data, null, 2)}
              </pre>
            </details>
          ))}
        </section>
      )}
    </div>
  );
}

function defaultDay(rate: RateEntry, today: string) {
  const { effectiveFrom: start, effectiveTo: end } = rate.draft;
  return today >= start && end && today < end ? today : start;
}

function Comparison({ rate, today }: { rate: RateEntry; today: string }) {
  const [shipOn, setDay] = useState(() => defaultDay(rate, today));
  const [preview, setPreview] = useState<RateImpactData>();
  const [results, setResults] = useState<string[]>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useUnsavedChanges({ dirty: false, busy, save: async () => false });
  const inRange =
    isDateValue(shipOn) &&
    shipOn >= rate.draft.effectiveFrom &&
    !!rate.draft.effectiveTo &&
    shipOn < rate.draft.effectiveTo;
  useEffect(() => {
    if (!inRange) return;
    let current = true;
    previewImpact({ rateId: rate.id, shipOn }).then(
      (v) => {
        if (current) setPreview(v);
      },
      (e) => {
        if (current) setError(rateError(e, "读取影响清单失败，请刷新预览。"));
      },
    );
    return () => {
      current = false;
    };
  }, [rate.id, shipOn, attempt, inRange]);

  function refresh(next: string) {
    if (busy) return;
    setPreview(undefined);
    setResults(undefined);
    setError("");
    setDay(next);
    setAttempt((a) => a + 1);
  }
  const priced = preview?.items.filter((item) => item.change) ?? [];
  async function run() {
    if (!preview || !inRange || busy || error || results) return;
    setBusy(true);
    try {
      setResults(
        await recalculateRates({ rateId: rate.id, shipOn }, preview.token),
      );
    } catch (e) {
      setError(rateError(e, "重算未完成，请刷新预览后重试。"));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <div className="flex flex-wrap items-end gap-3">
        <DayField
          label="计划发货日"
          required
          disabled={busy}
          value={shipOn}
          change={refresh}
        />
        <Button
          type="button"
          variant="outline"
          onClick={() => refresh(shipOn)}
          disabled={busy || !inRange}
        >
          刷新预览
        </Button>
        {priced.length > 0 && !results && !error && (
          <Button type="button" aria-disabled={busy} onClick={() => void run()}>
            {busy ? "重算中…" : "一键重算 " + priced.length + " 个产品"}
          </Button>
        )}
      </div>
      <p className="text-muted-foreground">
        对比引用旧参数的最近一次成本试算和所选日期的完整单件成本。按绝对变化从大到小排列，每个产品展示变化最大的可比渠道与时段。其他参数和证据也可能变化。重算会新增记录，保留原试算。
      </p>
      {!inRange ? (
        <p role="alert" className="text-destructive">
          请选择生效期内的发货日，不含结束日。
        </p>
      ) : error ? (
        <p className="text-destructive" role="alert">
          {error}
        </p>
      ) : !preview ? (
        <p role="status">正在试算变动影响…</p>
      ) : !preview.items.length ? (
        <p role="status">暂无引用旧版本的产品。</p>
      ) : results ? (
        <p role="status">
          已重算 {results.length} 个产品，可展开新旧试算记录核对。
        </p>
      ) : (
        <p role="status">
          共 {preview.items.length} 个产品，{priced.length}{" "}
          个可重算。缺少证据的产品将跳过。
        </p>
      )}
      {preview?.items.map((item) => {
        const c = item.change;
        const id = results?.[priced.indexOf(item)];
        return (
          <section
            key={item.previousId}
            className="grid min-w-0 gap-2 rounded-lg border p-4 break-words tabular-nums"
          >
            <div className="flex flex-wrap justify-between gap-2">
              <h3 className="font-medium">{item.title}</h3>
              <span>{item.asin}</span>
            </div>
            {c ? (
              <p>
                {c.channel} · {periodNames[c.period]} · {c.beforeUsd} →{" "}
                {c.afterUsd} USD/件 · 变化 <strong>{c.deltaUsd} USD</strong>
              </p>
            ) : (
              <p>{item.reason}</p>
            )}
            <p className="text-xs text-muted-foreground">
              原试算日 {item.previousOn} · 旧参数{" "}
              {item.previousParams
                .map((p) => p.id + " v" + p.version)
                .join("、")}
            </p>
            <Trace id={item.previousId} label="原试算" />
            {id && <Trace id={id} label="新试算" />}
          </section>
        );
      })}
    </>
  );
}

export function RateImpact({
  entries,
  today,
  initialId,
}: {
  entries: RateEntry[];
  today: string;
  initialId?: string;
}) {
  const [selected, setSelected] = useState(initialId);
  const saving = useNavigationSaving();
  const rates = entries.filter((e) => e.status !== "pending");
  const current =
    rates.find((r) => r.id === selected) ??
    rates.find((r) => r.status === "expiring" || r.status === "active") ??
    rates[0];
  return (
    <Card className="min-w-0">
      <CardContent className="grid min-w-0 gap-4 text-sm leading-6">
        <h2 className="text-base font-medium">报价与费率变动影响</h2>
        {!current ? (
          <p>确认首条报价或费率后，可在这里查看引用旧版本的产品。</p>
        ) : (
          <>
            <PickField
              label="已确认报价或费率"
              disabled={saving}
              value={current.id}
              change={setSelected}
              options={rates.map((r) => ({
                value: r.id,
                label:
                  kinds[r.draft.detail.kind] +
                  " · " +
                  entryName(r) +
                  " · " +
                  r.draft.effectiveFrom +
                  " 至 " +
                  r.draft.effectiveTo,
              }))}
            />
            <p className="text-xs break-all text-muted-foreground">
              新参数{" "}
              {current.params.map((p) => p.id + " v" + p.version).join("、")}
            </p>
            <Comparison
              key={current.id + ":" + current.version}
              rate={current}
              today={today}
            />
          </>
        )}
      </CardContent>
    </Card>
  );
}
