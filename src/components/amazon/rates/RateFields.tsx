import { Textarea } from "@/components/ui/input";
import type { Period } from "@/lib/logistics-rates";
import { DayField, Field, PickField, Rows, periodNames } from "./controls";
import { newDeliveryBand, type RateForm, type StorageFields } from "./forms";
import type { FreightFields } from "./import";

export function RateFields({
  form: f,
  update,
  validDays,
}: {
  form: RateForm;
  update: (form: RateForm) => void;
  validDays: number;
}) {
  return (
    <>
      <div className="grid min-w-0 gap-3 sm:grid-cols-2 @4xl:grid-cols-3">
        <DayField
          label="生效日"
          value={f.effectiveFrom}
          required
          change={(effectiveFrom) => update({ ...f, effectiveFrom })}
        />
        <DayField
          label="结束日（不含当天）"
          value={f.effectiveTo}
          required={f.kind !== "freight"}
          change={(effectiveTo) => update({ ...f, effectiveTo })}
        />
        {f.kind !== "storage" && (
          <PickField
            label="适用时段"
            value={f.period}
            options={Object.entries(periodNames).map(([value, label]) => ({
              value,
              label,
            }))}
            change={(p) => update({ ...f, period: p as Period })}
          />
        )}
      </div>
      {f.kind === "freight" && (
        <>
          <p className="text-sm text-muted-foreground">
            结束日可留空。当前默认有效期为 {validDays}{" "}
            天，保存时按生效日对应的参数补齐。
          </p>
          <FreightInputs f={f} update={update} />
        </>
      )}
      {f.kind === "fulfillment" && (
        <>
          <p className="text-sm text-muted-foreground">
            填写与商品和包装参数一致的费组、尺寸档编码。按计费重上限升序填写，每件美元价分三个售价档。续重费可选。
          </p>
          <div className="grid grid-cols-2 gap-3">
            <Field
              label="配送费组"
              value={f.group}
              change={(group) => update({ ...f, group })}
            />
            <Field
              label="尺寸档"
              value={f.tier}
              change={(tier) => update({ ...f, tier })}
            />
          </div>
          <Rows
            label="配送重量档"
            items={f.bands}
            empty={newDeliveryBand}
            update={(bands) => update({ ...f, bands })}
          >
            {(b, set) => (
              <>
                <Field
                  decimal
                  label="上限（lb）"
                  value={b.max_lb}
                  change={(max_lb) => set({ max_lb })}
                />
                <Field
                  decimal
                  label="低价档（USD）"
                  value={b.low_usd}
                  change={(low_usd) => set({ low_usd })}
                />
                <Field
                  decimal
                  label="常规档（USD）"
                  value={b.regular_usd}
                  change={(regular_usd) => set({ regular_usd })}
                />
                <Field
                  decimal
                  label="高价档（USD）"
                  value={b.high_usd}
                  change={(high_usd) => set({ high_usd })}
                />
                <PickField
                  label="续重收费"
                  value={b.step ? "yes" : "no"}
                  options={[
                    { value: "no", label: "不收取" },
                    { value: "yes", label: "按步长收取" },
                  ]}
                  change={(v) =>
                    set({
                      step:
                        v === "yes"
                          ? { above_lb: "", every_lb: "", usd: "" }
                          : undefined,
                    })
                  }
                />
                {b.step && (
                  <>
                    <Field
                      decimal
                      label="超过（lb）"
                      value={b.step.above_lb}
                      change={(above_lb) =>
                        set({ step: { ...b.step!, above_lb } })
                      }
                    />
                    <Field
                      decimal
                      label="每增加（lb）"
                      value={b.step.every_lb}
                      change={(every_lb) =>
                        set({ step: { ...b.step!, every_lb } })
                      }
                    />
                    <Field
                      decimal
                      label="加收（USD）"
                      value={b.step.usd}
                      change={(usd) => set({ step: { ...b.step!, usd } })}
                    />
                  </>
                )}
              </>
            )}
          </Rows>
        </>
      )}
      {f.kind === "storage" && <StorageInputs f={f} update={update} />}
    </>
  );
}

function FreightInputs({
  f,
  update,
}: {
  f: FreightFields;
  update: (f: FreightFields) => void;
}) {
  const unit = f.billing === "m3" ? "m³" : "kg";
  return (
    <>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <Field
          label="货代"
          value={f.forwarder}
          change={(forwarder) => update({ ...f, forwarder })}
        />
        <Field
          label="联系人（选填）"
          value={f.contact}
          change={(contact) => update({ ...f, contact })}
        />
        <Field
          label="渠道"
          placeholder="如海运快船"
          value={f.channel}
          change={(channel) => update({ ...f, channel })}
        />
        <Field
          label="目的地"
          placeholder="区域或仓库代码"
          value={f.destination}
          change={(destination) => update({ ...f, destination })}
        />
        <PickField
          label="计费方式"
          value={f.billing}
          options={[
            { value: "actual_kg", label: "实重 kg（不计抛）" },
            { value: "kg", label: "实重与体积重取大" },
            { value: "m3", label: "按体积 m³" },
          ]}
          change={(v) =>
            update({ ...f, billing: v as FreightFields["billing"] })
          }
        />
        {f.billing === "kg" && (
          <Field
            decimal
            label="体积重除数（cm³/kg）"
            value={f.divisor}
            change={(divisor) => update({ ...f, divisor })}
          />
        )}
        <Field
          decimal
          label={"最低计费（" + unit + "）"}
          value={f.minimum}
          change={(minimum) => update({ ...f, minimum })}
        />
        <Field
          decimal
          label="承诺时效（天）"
          value={f.days}
          change={(days) => update({ ...f, days })}
        />
        <PickField
          label="包税"
          value={f.tax}
          options={[
            { value: "", label: "请核对" },
            { value: "yes", label: "包税" },
            { value: "no", label: "不包税" },
          ]}
          change={(tax) => update({ ...f, tax })}
        />
        <PickField
          label="币种"
          options={[
            { value: "CNY", label: "CNY 人民币" },
            { value: "USD", label: "USD 美元" },
          ]}
          value={f.currency}
          change={(currency) =>
            update({ ...f, currency: currency as FreightFields["currency"] })
          }
        />
        <Field
          decimal
          label="固定附加费"
          value={f.extraFlat}
          change={(extraFlat) => update({ ...f, extraFlat })}
        />
        <Field
          decimal
          label="每箱附加费"
          value={f.extraPerCarton}
          change={(extraPerCarton) => update({ ...f, extraPerCarton })}
        />
        <Field
          decimal
          label="附加费率（小数）"
          value={f.extraRate}
          change={(extraRate) => update({ ...f, extraRate })}
        />
      </div>
      <p className="text-sm text-muted-foreground">
        各项费用使用同一币种，费率按小数填写（如 1% 填
        0.01）。按起点升序录入，首档须覆盖最低计费量。
      </p>
      <Rows
        label="阶梯单价"
        items={f.bands}
        empty={() => ({ from: "", rate: "" })}
        update={(bands) => update({ ...f, bands })}
      >
        {(b, set) => (
          <>
            <Field
              decimal
              label={"起点（" + unit + "）"}
              value={b.from}
              change={(from) => set({ from })}
            />
            <Field
              decimal
              label={"单价（" + f.currency + "/" + unit + "）"}
              value={b.rate}
              change={(rate) => set({ rate })}
            />
          </>
        )}
      </Rows>
    </>
  );
}

function StorageInputs({
  f,
  update,
}: {
  f: StorageFields;
  update: (f: StorageFields) => void;
}) {
  return (
    <>
      <p className="text-sm text-muted-foreground">
        按实际在库年月填写美元费率。使用与包装参数相同的仓储类型编码，阶梯按起点升序排列。无附加费时，可不添加对应档位。
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field
          label="仓储类型"
          value={f.storageClass}
          change={(storageClass) => update({ ...f, storageClass })}
        />
        <Field
          decimal
          label="超龄评估日（每月 1–28 日）"
          value={f.assessmentDay}
          change={(assessmentDay) => update({ ...f, assessmentDay })}
        />
      </div>
      <Rows
        label="月仓储费"
        items={f.months}
        empty={() => ({ month: "", rate: "" })}
        update={(months) => update({ ...f, months })}
      >
        {(b, set) => (
          <>
            <Field
              label="月份（YYYY-MM）"
              value={b.month}
              change={(month) => set({ month })}
            />
            <Field
              decimal
              label="月费（USD/ft³）"
              value={b.rate}
              change={(rate) => set({ rate })}
            />
          </>
        )}
      </Rows>
      <h4 className="font-medium">利用率附加费条件</h4>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
        <Field
          decimal
          label="卖家天数门槛"
          value={f.afterSellerDays}
          change={(afterSellerDays) => update({ ...f, afterSellerDays })}
        />
        <Field
          decimal
          label="在库天数门槛"
          value={f.afterStockDays}
          change={(afterStockDays) => update({ ...f, afterStockDays })}
        />
        <Field
          decimal
          label="最低体积（ft³）"
          value={f.minFt3}
          change={(minFt3) => update({ ...f, minFt3 })}
        />
      </div>
      <Rows
        label="利用率档"
        optional
        items={f.utilization}
        empty={() => ({ over_weeks: "", per_ft3_usd: "" })}
        update={(utilization) => update({ ...f, utilization })}
      >
        {(b, set) => (
          <>
            <Field
              decimal
              label="超过（周）"
              value={b.over_weeks}
              change={(over_weeks) => set({ over_weeks })}
            />
            <Field
              decimal
              label="加收（USD/ft³）"
              value={b.per_ft3_usd}
              change={(per_ft3_usd) => set({ per_ft3_usd })}
            />
          </>
        )}
      </Rows>
      <Rows
        label="超龄档"
        optional
        items={f.aged}
        empty={() => ({ from: "", volume: "", minimum: "", exempt: "" })}
        update={(aged) => update({ ...f, aged })}
      >
        {(b, set) => (
          <>
            <Field
              decimal
              label="库龄起点（天）"
              value={b.from}
              change={(from) => set({ from })}
            />
            <Field
              decimal
              label="加收（USD/ft³）"
              value={b.volume}
              change={(volume) => set({ volume })}
            />
            <Field
              decimal
              label="每件最低（USD）"
              value={b.minimum}
              change={(minimum) => set({ minimum })}
            />
            <label className="grid gap-1.5">
              豁免类目（选填，每行一项）
              <Textarea
                value={b.exempt}
                onChange={(e) => set({ exempt: e.target.value })}
              />
            </label>
          </>
        )}
      </Rows>
    </>
  );
}
