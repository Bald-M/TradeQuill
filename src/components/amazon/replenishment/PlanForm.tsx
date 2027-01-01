import {
  useEffect,
  useId,
  useRef,
  type ComponentProps,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type {
  FirstBatchDetail,
  FirstBatchOptions,
  PlanInput,
  SalesPhase,
} from "@/lib/first-batch";
import { percent } from "../shortlist/common";
import { money, units } from "./format";

/** 空文本表示沿用平台默认值，`sales` 为 `null` 时沿用默认日销。 */
export interface Draft {
  orderUnits: string;
  productionDays: string;
  minimumOrder: string;
  depositPercent: string;
  adCostUsd: string;
  sales: { fromDay: string; dailyUnits: string }[] | null;
}

export const emptyDraft: Draft = {
  orderUnits: "",
  productionDays: "",
  minimumOrder: "",
  depositPercent: "",
  adCostUsd: "",
  sales: null,
};

/** 平台给人工填写的项起的名称，与 amazon-ops 的 `replenish/input.rs` 一致。 */
const manualFields: Record<string, Exclude<keyof Draft, "sales">> = {
  下单件数: "orderUnits",
  起订量: "minimumOrder",
  生产天数: "productionDays",
  定金比例: "depositPercent",
  单件广告费: "adCostUsd",
};

/** 上次人工填写的一项在表单里是否已经重新填写：填回原值，或者换成了别的数。 */
export function refilled(
  { label, value }: PlanInput,
  draft: Draft,
  /** 正在输入的控件名。 */
  typing: string,
  sales: {
    /** 「自定义日销」先填好的默认值。 */
    defaults: SalesPhase[] | null;
    /** 已经用表单里的日销试算过。 */
    tried: boolean;
  },
) {
  // 正在输入时，只填了旧值的开头几位还不算，方便对照着填。
  const filled = (text: string, control: string) =>
    !!text && (text === value || control !== typing || !value.startsWith(text));
  const field = manualFields[label];
  if (field) return filled(draft[field], field);
  if (!draft.sales) return false;
  if (sales.tried) return true;
  return draft.sales.some(
    ({ fromDay, dailyUnits }, index) =>
      label === `上架后第 ${fromDay} 天起日销` &&
      (Number(dailyUnits) === Number(value) ||
        // 还是默认值的，看不出是有意不沿用还是没留意。
        (filled(dailyUnits, `units-${index}`) &&
          !sales.defaults?.some(
            (phase) =>
              phase.fromDay === Number(fromDay) &&
              phase.dailyUnits === dailyUnits,
          ))),
  );
}

type Errors = Record<string, string>;

/** 百分数按文本左移两位变成比例，不经过浮点。 */
function toShare(text: string) {
  const [whole, fraction = ""] = text.split(".");
  const digits = whole.padStart(3, "0");
  return `${digits.slice(0, -2)}.${digits.slice(-2)}${fraction}`.replace(
    /\.?0+$/,
    "",
  );
}

/** 只检查格式和范围（与平台一致），件数、日期和资金是否可行由平台判断。 */
export function readDraft(draft: Draft): {
  options: FirstBatchOptions;
  errors: Errors;
} {
  const errors: Errors = {};
  const text = (
    name: Exclude<keyof Draft, "sales">,
    valid: (value: string) => boolean,
    message: string,
  ) => {
    const value = draft[name];
    if (!value) return null;
    if (!valid(value)) errors[name] = message;
    return value;
  };
  const positive = (value: string) =>
    /^\d{1,7}$/.test(value) && Number(value) > 0;
  const integer = (value: string | null) => (value ? Number(value) : null);
  const deposit = text(
    "depositPercent",
    (value) => /^\d{1,3}(\.\d{1,2})?$/.test(value) && Number(value) <= 100,
    "请填写 0 到 100 之间的比例，最多两位小数。",
  );
  let previous = 0;
  const sales = draft.sales?.map((phase, index) => {
    if (index > 0) {
      const day = Number(phase.fromDay);
      if (!/^\d{1,3}$/.test(phase.fromDay) || day > 729)
        errors[`day-${index}`] = "请填写不超过 729 的整数天数。";
      else if (day <= previous)
        errors[`day-${index}`] = "要晚于上一段的起始天数。";
      else previous = day;
    }
    if (
      !/^\d{1,6}(\.\d{1,3})?$/.test(phase.dailyUnits) ||
      Number(phase.dailyUnits) === 0
    )
      errors[`units-${index}`] = "请填写大于 0 的日销，最多三位小数。";
    return { fromDay: Number(phase.fromDay), dailyUnits: phase.dailyUnits };
  });
  return {
    errors,
    options: {
      orderUnits: integer(
        text("orderUnits", positive, "请填写大于 0 的整数件数。"),
      ),
      productionDays: integer(
        text(
          "productionDays",
          (value) => /^\d{1,3}$/.test(value) && Number(value) <= 365,
          "请填写 0 到 365 之间的整数天数。",
        ),
      ),
      minimumOrder: integer(
        text("minimumOrder", positive, "请填写大于 0 的整数件数。"),
      ),
      depositShare: deposit && toShare(deposit),
      adCostUsd: text(
        "adCostUsd",
        (value) => /^\d{1,6}(\.\d{1,4})?$/.test(value),
        "请填写不小于 0 的金额，最多四位小数。",
      ),
      sales: sales ?? null,
    },
  };
}

function Field({
  label,
  hint,
  error,
  ...input
}: { label: string; hint?: string; error?: string } & ComponentProps<
  typeof Input
>) {
  const id = useId();
  return (
    <div className="grid min-w-0 content-start gap-1.5">
      <label htmlFor={id} className="font-medium">
        {label}
      </label>
      <Input
        id={id}
        autoComplete="off"
        aria-invalid={error ? true : undefined}
        aria-describedby={hint || error ? `${id}-note` : undefined}
        {...input}
      />
      {(hint || error) && (
        <p id={`${id}-note`} className="text-xs leading-5">
          {error && <span className="block text-destructive">{error}</span>}
          {hint && <span className="text-muted-foreground">{hint}</span>}
        </p>
      )}
    </div>
  );
}

const byDefault = (value: string | null, fallback: string) =>
  value === null ? fallback : `留空用默认值 ${value}`;

export function PlanForm({
  form,
  draft,
  defaults,
  pending,
  errors,
  busy,
  notice,
  problem,
  onChange,
  onTyping,
  onTry,
  onSave,
}: {
  form: RefObject<HTMLFormElement | null>;
  draft: Draft;
  defaults: FirstBatchDetail["defaults"];
  /** 上次人工填写、还没有重新填写的项数。 */
  pending: number;
  errors: Errors;
  busy: "" | "preview" | "save";
  notice: string;
  problem: string;
  onChange: (draft: Draft) => void;
  /** 正在输入的控件名，离开时为空。 */
  onTyping: (control: string) => void;
  onTry: () => void;
  onSave: () => void;
}) {
  const field = (name: Exclude<keyof Draft, "sales">) => ({
    name,
    value: draft[name],
    error: errors[name],
    onChange: (event: { target: { value: string } }) =>
      onChange({ ...draft, [name]: event.target.value.trim() }),
  });
  const byRule = "留空由平台按参数计算";
  // 默认件数是按默认日销和起订量算的，改了其中一项就不适用了。
  const defaultUnits =
    draft.sales || draft.minimumOrder ? null : defaults.orderUnits;
  return (
    <form
      ref={form}
      noValidate
      aria-label="首批方案输入"
      className="space-y-4 rounded-xl border bg-card p-4"
      // 事件从输入框冒泡上来，target 是那个输入框。
      onChange={({ target }) => onTyping(target.name)}
      onBlur={() => onTyping("")}
      onSubmit={(event) => {
        event.preventDefault();
        onTry();
      }}
    >
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        <Field
          label="下单件数（件）"
          inputMode="numeric"
          hint={byDefault(
            defaultUnits === null ? null : units(defaultUnits),
            "留空由平台按预测销量计算",
          )}
          {...field("orderUnits")}
        />
        <Field
          label="起订量（件）"
          inputMode="numeric"
          hint={byDefault(
            defaults.minimumOrder === null
              ? null
              : units(defaults.minimumOrder),
            "留空表示没有起订量要求",
          )}
          {...field("minimumOrder")}
        />
        <Field
          label="生产天数（天）"
          inputMode="numeric"
          hint={byDefault(
            defaults.productionDays === null
              ? null
              : `${defaults.productionDays} 天`,
            byRule,
          )}
          {...field("productionDays")}
        />
        <Field
          label="定金比例（%）"
          inputMode="decimal"
          hint={byDefault(
            defaults.depositShare === null
              ? null
              : percent(defaults.depositShare),
            byRule,
          )}
          {...field("depositPercent")}
        />
        <Field
          label="单件广告费（USD）"
          inputMode="decimal"
          hint={byDefault(
            defaults.adCostUsd === null
              ? null
              : money({ amount: defaults.adCostUsd, currency: "USD" }),
            byRule,
          )}
          {...field("adCostUsd")}
        />
      </div>
      <SalesPhases
        sales={draft.sales}
        defaults={defaults}
        errors={errors}
        onChange={(sales) => onChange({ ...draft, sales })}
      />
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" data-try aria-disabled={busy !== ""}>
          {busy === "preview" ? "正在试算…" : "试算"}
        </Button>
        <Button
          type="button"
          variant="outline"
          aria-disabled={busy === "save"}
          onClick={onSave}
        >
          {busy === "save" ? "正在保存…" : "保存方案"}
        </Button>
        <p
          role="status"
          className={`min-w-0 flex-1 basis-80 ${notice ? "leading-6" : "text-xs leading-5 text-muted-foreground"}`}
        >
          {notice ||
            (pending
              ? `上次人工填写的值还有 ${pending} 项没有填回，留空的项会按默认值计算。`
              : "试算不写入记录。保存时平台会按最新的证据和参数重新计算。")}
        </p>
      </div>
      {problem && (
        <p role="alert" className="leading-6 text-destructive">
          {problem}
        </p>
      )}
    </form>
  );
}

function SalesPhases({
  sales,
  defaults,
  errors,
  onChange,
}: {
  sales: Draft["sales"];
  defaults: FirstBatchDetail["defaults"];
  errors: Errors;
  onChange: (sales: Draft["sales"]) => void;
}) {
  const box = useRef<HTMLFieldSetElement>(null);
  // 增删阶段会换掉当前按钮，更新后把焦点放到下一步要用的控件上。
  const focusNext = useRef("");
  useEffect(() => {
    if (!focusNext.current) return;
    box.current?.querySelector<HTMLElement>(focusNext.current)?.focus();
    focusNext.current = "";
  });
  const update = (next: Draft["sales"], focus = "") => {
    focusNext.current = focus;
    onChange(next);
  };
  const edit = (index: number, fields: object) =>
    update(
      sales!.map((phase, i) => (i === index ? { ...phase, ...fields } : phase)),
    );
  return (
    <fieldset ref={box} className="min-w-0 space-y-3 rounded-lg border p-4">
      <legend className="px-1 font-medium">预测日销（正常销量）</legend>
      {sales === null ? (
        <>
          {defaults.sales && (
            <p className="leading-6">
              默认：
              {defaults.sales
                .map(
                  ({ fromDay, dailyUnits }) =>
                    `${fromDay === 0 ? "上架当天起" : `第 ${fromDay} 天起`}每天 ${dailyUnits} 件`,
                )
                .join("，")}
              。
            </p>
          )}
          <p className="text-xs leading-5 text-muted-foreground">
            依据：{defaults.salesSource}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            data-customize
            onClick={() =>
              update(
                defaults.sales?.map(({ fromDay, dailyUnits }) => ({
                  fromDay: String(fromDay),
                  dailyUnits,
                })) ?? [{ fromDay: "0", dailyUnits: "" }],
                '[name="units-0"]',
              )
            }
          >
            自定义日销
          </Button>
        </>
      ) : (
        <>
          {sales.map((phase, index) => (
            <div
              key={index}
              className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_7rem] items-start gap-3"
            >
              {index === 0 ? (
                <div className="grid gap-1.5">
                  <p className="font-medium">第 1 段</p>
                  <p className="flex min-h-10 items-center">从上架当天起</p>
                </div>
              ) : (
                <Field
                  label={`第 ${index + 1} 段从第几天起`}
                  inputMode="numeric"
                  name={`day-${index}`}
                  value={phase.fromDay}
                  error={errors[`day-${index}`]}
                  onChange={(event) =>
                    edit(index, { fromDay: event.target.value.trim() })
                  }
                />
              )}
              <Field
                label={`第 ${index + 1} 段日销（件/天）`}
                inputMode="decimal"
                name={`units-${index}`}
                value={phase.dailyUnits}
                error={errors[`units-${index}`]}
                onChange={(event) =>
                  edit(index, { dailyUnits: event.target.value.trim() })
                }
              />
              {index > 0 && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="mt-8 justify-self-start"
                  onClick={() =>
                    update(
                      sales.filter((_, i) => i !== index),
                      "[data-add]",
                    )
                  }
                >
                  移除第 {index + 1} 段
                </Button>
              )}
            </div>
          ))}
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              data-add
              onClick={() =>
                update(
                  [...sales, { fromDay: "", dailyUnits: "" }],
                  `[name="day-${sales.length}"]`,
                )
              }
            >
              添加一段
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => update(null, "[data-customize]")}
            >
              恢复默认日销
            </Button>
          </div>
        </>
      )}
    </fieldset>
  );
}
