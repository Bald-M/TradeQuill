import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import { isDateValue } from "@/lib/date-input";
import {
  rateError,
  retireLegacyRate,
  type LegacyRate,
  type LegacyAction,
  type RateLibraryData,
} from "@/lib/logistics-rates";
import { DayField, kinds, statusNames } from "./controls";

const tables = {
  freight_quote: kinds.freight,
  fba_fulfillment_fee: kinds.fulfillment,
  storage_monthly: kinds.storage,
};
const states = { active: "已确认", pending: "待确认", draft: "草稿" };
type Action = LegacyAction["kind"];

function Summary({ rate }: { rate: LegacyRate }) {
  return (
    <>
      <h3 className="font-medium break-all">
        {tables[rate.table]} · {rate.key}
      </h3>
      <p>
        {rate.windowStatus
          ? statusNames[rate.windowStatus]
          : states[rate.status]}{" "}
        · {rate.effectiveFrom} 至 {rate.effectiveTo ?? "长期有效"} · 版本{" "}
        {rate.version}
      </p>
      <details className="min-w-0">
        <summary className="cursor-pointer text-muted-foreground">
          旧版内容与来源
        </summary>
        <div className="mt-2 grid gap-1 break-all">
          <p>
            {rate.document || "未记录来源文档"} · {rate.enteredBy} 录入
          </p>
          {rate.confirmedBy && (
            <p>
              {rate.confirmedBy} 确认 · {rate.confirmedAt}
            </p>
          )}
          <p>参数编号 {rate.id}</p>
          <pre className="max-h-64 overflow-auto rounded-md bg-muted p-3 whitespace-pre-wrap">
            {JSON.stringify(rate.content.value, null, 2)}
          </pre>
        </div>
      </details>
    </>
  );
}

export function LegacyRates({
  lib,
  disabled,
  open,
}: {
  lib: RateLibraryData;
  disabled: boolean;
  open: (rate: LegacyRate, action: Action) => void;
}) {
  return (
    <div className="grid min-w-0 gap-3">
      <h2 className="text-base font-medium">旧版费率</h2>
      <p className="text-muted-foreground">
        升级前的参数没有费率库原件。已确认的版本仍按原生效期参与计算。若与新报价重叠，请负责人核对后缩短旧生效期或作废旧版。
      </p>
      {!lib.legacy.length && <p>没有待处理的旧版费率。</p>}
      {lib.legacy.map((rate) => (
        <Card key={rate.id} className="min-w-0">
          <CardContent className="grid min-w-0 gap-2">
            <Summary rate={rate} />
            {lib.access === "owner" && (
              <div className="flex flex-wrap justify-end gap-2">
                {rate.status === "active" && (
                  <Button
                    type="button"
                    variant="outline"
                    disabled={disabled}
                    onClick={() => open(rate, "end")}
                  >
                    缩短生效期
                  </Button>
                )}
                <Button
                  type="button"
                  variant="outline"
                  disabled={disabled}
                  onClick={() => open(rate, "void")}
                >
                  作废旧版
                </Button>
              </div>
            )}
          </CardContent>
        </Card>
      ))}
    </div>
  );
}

export function RetireLegacy({
  rate,
  action,
  back,
  saved,
}: {
  rate: LegacyRate;
  action: Action;
  back: () => void;
  saved: () => Promise<boolean>;
}) {
  const [end, setEnd] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const shorten = action === "end";
  useUnsavedChanges({ dirty: !!end, busy, save });
  async function save() {
    if (busy) return false;
    if (
      shorten &&
      (!isDateValue(end) ||
        end <= rate.effectiveFrom ||
        (rate.effectiveTo && end >= rate.effectiveTo))
    ) {
      setError("新结束日须晚于开始日，且早于原结束日。");
      return false;
    }
    setBusy(true);
    setError("");
    try {
      await retireLegacyRate(
        rate,
        shorten ? { kind: "end", effectiveTo: end } : { kind: "void" },
      );
      return await saved();
    } catch (e) {
      setError(rateError(e, "无法更新旧版费率，请刷新后重试。"));
      return false;
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="min-w-0">
      <CardContent className="grid min-w-0 gap-3">
        <Summary rate={rate} />
        <p>
          {shorten
            ? "新结束日当天起不再使用该参数。"
            : "作废后，今后试算任何日期都不会使用该参数。此操作无法撤销。"}{" "}
          已保存的试算与引用会保留。
        </p>
        {shorten && (
          <DayField
            label="新结束日（不含当天）"
            value={end}
            change={setEnd}
            required
            disabled={busy}
          />
        )}
        {error && (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={back}
          >
            返回费率库
          </Button>
          <Button
            type="button"
            variant={shorten ? "default" : "destructive"}
            disabled={busy}
            onClick={() => void save()}
          >
            {shorten ? "确认缩短生效期" : "确认作废"}
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}
