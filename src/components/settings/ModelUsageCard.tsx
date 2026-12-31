import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { DateTimeField } from "@/components/ui/date-time-field";
import { Input } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import { providerLabels, providers, type AiProvider } from "@/lib/ai";
import { errorText } from "@/lib/amazon-ops";
import { localDateValue } from "@/lib/business";
import type { ModelChoice } from "@/lib/chat";
import { isDateValue } from "@/lib/date-input";
import {
  getModelUsage,
  saveModelPolicy,
  saveModelPrice,
  type ModelPolicy,
  type ModelPrice,
  type ModelPriceInput,
  type ModelUsage,
  type ModelUsageRow,
} from "@/lib/model-usage";
import { ModelRequests } from "./ModelRequests";

const UNPRICED = "费用未知（未填单价）";
const field = "grid min-w-0 content-start gap-1.5";

const isZero = (amount: string) => !/[1-9]/.test(amount);
const isAmount = (text: string) =>
  /^\d+(\.\d{1,6})?$/.test(text) && !isZero(text);
const modelName = ({ provider, model }: ModelChoice) =>
  `${providerLabels[provider]} · ${model}`;

/** 没有收到的用量写「未知」，不显示成 0。 */
function tokenText({
  inputTokens,
  outputTokens,
}: Pick<ModelUsageRow, "inputTokens" | "outputTokens">) {
  if (inputTokens === null && outputTokens === null) return "用量未知";
  const count = (label: string, tokens: number | null) =>
    tokens === null
      ? `${label}未知`
      : `${label} ${tokens.toLocaleString("en-US")}`;
  const [input, output] = [
    count("输入", inputTokens),
    count("输出", outputTokens),
  ];
  return outputTokens === null
    ? `${input} tokens · ${output}`
    : `${input} · ${output} tokens`;
}

/** 合计只含已收到的用量，缺了几次要写明。只有一次请求时，「未知」已经说清。 */
function rowTokens(row: ModelUsageRow) {
  const received = (row.inputTokens ?? row.outputTokens) !== null;
  return received && row.missingUsageCount > 0 && row.requests > 1
    ? `${tokenText(row)}（其中 ${row.missingUsageCount} 次没有收到完整用量）`
    : tokenText(row);
}

/** 费用未知、待核实和进行中的请求单独写明，不显示成 0 元。 */
function rowCost(row: ModelUsageRow) {
  if (row.unpricedCount === row.requests) return UNPRICED;
  const parts = [
    !isZero(row.used) && `估算 $${row.used}`,
    row.unknownCount > 0 && `${row.unknownCount} 次待核实`,
    row.unpricedCount > 0 && `${row.unpricedCount} 次${UNPRICED}`,
  ].filter(Boolean);
  return parts.join(" · ") || "费用待结算";
}

function period({ effectiveFrom, effectiveTo, status }: ModelPrice) {
  const range = effectiveTo
    ? `${effectiveFrom} 至 ${effectiveTo}（不含结束日）`
    : `${effectiveFrom} 起`;
  if (status === "active") return range;
  return `${range} · ${status === "upcoming" ? "未生效" : "已结束"}`;
}

const blankPrice = (): ModelPriceInput => ({
  provider: "deepseek",
  model: "",
  input: "",
  output: "",
  effectiveFrom: localDateValue(),
});

/** 填错的项和原因，按表单顺序。两个单价填的是同一种数字，要写明是哪一个。 */
function priceErrors({ model, input, output, effectiveFrom }: ModelPriceInput) {
  const errors: Partial<Record<keyof ModelPriceInput, string>> = {};
  const amount = "须为大于 0 的数字，最多 6 位小数。";
  if (!model.trim()) errors.model = "请填写模型 ID。";
  if (!isAmount(input.trim())) errors.input = `输入单价${amount}`;
  if (!isAmount(output.trim())) errors.output = `输出单价${amount}`;
  if (!isDateValue(effectiveFrom))
    errors.effectiveFrom = "请填写有效的生效日期（YYYY-MM-DD）。";
  return errors;
}

type FormProps = {
  usage: ModelUsage;
  /** 上次读取失败，显示的是旧数据：不保存。 */
  stale: boolean;
  /** 卡片里有表单正在写入。只停用按钮，离开时两张表单要能依次保存。 */
  writing: boolean;
  /** 成功返回空字符串，失败返回可显示的原因。 */
  write: (operation: () => Promise<ModelUsage>) => Promise<string>;
};

export function ModelUsageCard() {
  const [usage, setUsage] = useState<ModelUsage | null>(null);
  const [failure, setFailure] = useState("");
  const [writing, setWriting] = useState(false);
  const generation = useRef(0);

  const refresh = useCallback(async () => {
    const id = ++generation.current;
    try {
      const next = await getModelUsage();
      if (id !== generation.current) return;
      setUsage(next);
      setFailure("");
    } catch (error) {
      if (id === generation.current) setFailure(errorText(error));
    }
  }, []);
  useEffect(() => {
    void refresh();
  }, [refresh]);
  useEffect(() => {
    // 写入期间不轮询，并丢弃写入前发出的读取，避免旧结果盖住新设置。
    if (writing) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) void refresh();
    }, 10000);
    return () => {
      generation.current++;
      window.clearInterval(timer);
    };
  }, [refresh, writing]);

  const write: FormProps["write"] = async (operation) => {
    setWriting(true);
    try {
      setUsage(await operation());
      return "";
    } catch (error) {
      return errorText(error);
    } finally {
      setWriting(false);
    }
  };

  const form = usage && { usage, stale: !!failure, writing, write };
  return (
    <Card className="shadow-none" aria-labelledby="model-usage-heading">
      <CardHeader>
        <CardTitle id="model-usage-heading">模型用量与费用</CardTitle>
        <CardDescription className="leading-6">
          对话、AI
          生成和连接测试都计入，记录只存本机。费用按你填写的单价估算，未计缓存优惠，以厂商账单为准。
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-5 text-sm">
        {!form ? (
          failure ? (
            <div className="space-y-3">
              <p role="alert" className="break-words text-destructive">
                {failure}
              </p>
              <Button variant="outline" onClick={() => void refresh()}>
                重试
              </Button>
            </div>
          ) : (
            <p role="status" className="text-muted-foreground">
              正在读取模型用量…
            </p>
          )
        ) : (
          <>
            {failure && (
              <p role="alert" className="break-words text-destructive">
                刷新失败：{failure.replace(/。$/, "")}。以下为上次读取结果。
              </p>
            )}
            <MonthSummary
              usage={form.usage}
              onRefresh={() => {
                if (!writing) void refresh();
              }}
            />
            <ModelRequests usage={form.usage} />
            <Separator />
            <CapForm {...form} />
            <Separator />
            <Prices {...form} />
          </>
        )}
      </CardContent>
    </Card>
  );
}

function MonthSummary({
  usage,
  onRefresh,
}: {
  usage: ModelUsage;
  onRefresh: () => void;
}) {
  const { policy } = usage;
  return (
    <section aria-labelledby="model-usage-month" className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 id="model-usage-month" className="font-medium">
          本月用量 · {usage.month}
        </h3>
        <Button size="sm" variant="ghost" onClick={onRefresh}>
          <RefreshCw aria-hidden="true" />
          刷新用量
        </Button>
      </div>
      <div className="space-y-1 rounded-lg bg-muted/60 p-3 break-words tabular-nums">
        <p className="font-medium">
          {isZero(usage.used) && usage.unpricedCount > 0
            ? `已用${UNPRICED}`
            : `估算已用 $${usage.used}`}
          {policy.monthlyCap === null
            ? " · 未设上限"
            : ` · 上限 $${policy.monthlyCap} · 剩余 $${usage.remaining}`}
        </p>
        {!isZero(usage.pending) && (
          <p>
            预留 ${usage.pending}：请求进行中或用量待核实
            {usage.remaining !== null && "，已从剩余额度扣除"}。
          </p>
        )}
        {usage.unknownCount > 0 && (
          <p>
            {usage.unknownCount}{" "}
            次请求待核实：没有收到用量，按预留金额计入，不会自动退回。
          </p>
        )}
        {usage.unpricedCount > 0 && (
          <p>
            {usage.unpricedCount} 次请求{UNPRICED}，不在已用金额里。
          </p>
        )}
        {usage.remaining !== null && isZero(usage.remaining) ? (
          <p role="alert" className="font-medium text-destructive">
            已达每月上限，不再发送新的模型请求。请核对用量，或调高上限。
          </p>
        ) : (
          usage.shortfall && (
            <p role="alert" className="font-medium text-destructive">
              剩余额度不够用 {modelName(usage.shortfall)} 再发一次对话或 AI
              生成，发送前至少要预留 ${usage.shortfall.minimum}
              。请核对用量，或调高上限。
            </p>
          )
        )}
      </div>
      {usage.byModel.length ? (
        <ul className="divide-y">
          {usage.byModel.map((row) => (
            <li
              key={`${row.provider}/${row.model}`}
              className="flex flex-wrap justify-between gap-x-4 gap-y-1 py-1.5"
            >
              <span className="min-w-0 break-all">{modelName(row)}</span>
              <span className="tabular-nums">
                {row.requests} 次 · {rowTokens(row)} · {rowCost(row)}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-muted-foreground">本月还没有模型请求。</p>
      )}
    </section>
  );
}

function CapForm({ usage: { policy }, stale, writing, write }: FormProps) {
  const [draft, setDraft] = useState<{ cap: string; revision: number } | null>(
    null,
  );
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const [saving, setSaving] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const stored = policy.monthlyCap ?? "";
  const dirty = draft !== null;
  const changed = dirty && draft.revision !== policy.revision;
  const invalid = dirty && !!draft.cap.trim() && !isAmount(draft.cap.trim());

  const edit = (next: ModelPolicy["monthlyCap"]) => {
    if (saving) return;
    setSaved("");
    setError("");
    setDraft(
      next === null || next === stored
        ? null
        : { cap: next, revision: draft?.revision ?? policy.revision },
    );
  };
  const save = async () => {
    if (!draft || changed || stale || saving) return false;
    if (invalid) {
      setError("每月上限须大于 0，最多 6 位小数；不设上限请留空。");
      return false;
    }
    const cap = draft.cap.trim();
    setSaving(true);
    setError("");
    const failed = await write(() =>
      saveModelPolicy({ monthlyCap: cap || null, revision: draft.revision }),
    );
    setSaving(false);
    setError(failed);
    if (failed) return false;
    setDraft(null);
    setSaved(cap ? "每月上限已保存。" : "已取消每月上限。");
    return true;
  };
  useUnsavedChanges({ dirty, busy: saving, save });

  // 用 aria-disabled 而不是 disabled：保存后焦点留在按钮上，WebKit 不会丢失位置。
  const off = !dirty || changed || stale || writing;
  return (
    <form
      aria-label="每月上限"
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!off) void save();
      }}
    >
      <div className={`${field} max-w-md`}>
        <label htmlFor="model-cap" className="font-medium">
          每月上限（美元）
        </label>
        <Input
          ref={input}
          id="model-cap"
          inputMode="decimal"
          placeholder="留空表示不设上限"
          value={draft?.cap ?? stored}
          aria-invalid={!!error && invalid}
          aria-describedby="model-cap-hint"
          onChange={(event) => edit(event.target.value)}
        />
        <p
          id="model-cap-hint"
          className="text-xs leading-5 text-muted-foreground"
        >
          发送前按单价预留最高可能费用，剩余额度不够就不发送。设上限后，没有单价的模型也不能发送。
        </p>
      </div>
      {error && !changed && (
        <p role="alert" className="break-words text-destructive">
          {error}
        </p>
      )}
      {changed && (
        <p role="alert">上限已在别处变更，请取消修改后按最新上限重填。</p>
      )}
      {saved && <p role="status">{saved}</p>}
      <div className="flex flex-wrap gap-2">
        <Button
          type="submit"
          className="aria-disabled:opacity-50"
          aria-disabled={off}
        >
          {saving ? "正在保存…" : "保存上限"}
        </Button>
        {dirty && !saving && (
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              edit(null);
              input.current?.focus();
            }}
          >
            取消修改
          </Button>
        )}
      </div>
    </form>
  );
}

function Prices({ usage, stale, writing, write }: FormProps) {
  const [base, setBase] = useState(blankPrice);
  const [draft, setDraft] = useState(base);
  /** 保存没有通过检查后才标出填错的项，改对时随即消失。 */
  const [checked, setChecked] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const [saving, setSaving] = useState(false);
  const inputPrice = useRef<HTMLInputElement>(null);
  const dirty = JSON.stringify(draft) !== JSON.stringify(base);
  const errors = checked ? priceErrors(draft) : {};
  const fieldProps = (name: keyof ModelPriceInput) => ({
    id: `model-price-${name}`,
    "aria-invalid": !!errors[name],
    "aria-describedby": errors[name] && `model-price-${name}-error`,
  });
  const fieldError = (name: keyof ModelPriceInput) =>
    errors[name] && (
      <p id={`model-price-${name}-error`} className="text-destructive">
        {errors[name]}
      </p>
    );

  const current = usage.prices.filter(({ status }) => status === "active");
  const others = usage.prices.filter(({ status }) => status !== "active");
  const unpriced = usage.byModel.filter(
    (row) =>
      !current.some(
        (price) => price.provider === row.provider && price.model === row.model,
      ),
  );

  const edit = (value: Partial<ModelPriceInput>) => {
    if (saving) return;
    setSaved("");
    setError("");
    setDraft((previous) => ({ ...previous, ...value }));
  };
  const fill = ({ provider, model }: ModelChoice) => {
    if (saving) return;
    setBase((previous) => ({ ...previous, provider, model }));
    edit({ provider, model });
    inputPrice.current?.focus();
  };
  const save = async () => {
    if (!dirty || stale || saving) return false;
    const [wrong] = Object.keys(priceErrors(draft));
    setChecked(!!wrong);
    setError("");
    if (wrong) {
      document.getElementById(`model-price-${wrong}`)?.focus();
      return false;
    }
    const next = {
      ...draft,
      model: draft.model.trim(),
      input: draft.input.trim(),
      output: draft.output.trim(),
    };
    setSaving(true);
    const failed = await write(() => saveModelPrice(next));
    setSaving(false);
    setError(failed);
    if (failed) return false;
    const blank = blankPrice();
    setBase(blank);
    setDraft(blank);
    setSaved(`${next.model} 自 ${next.effectiveFrom} 起的单价已保存。`);
    return true;
  };
  useUnsavedChanges({ dirty, busy: saving, save });

  const off = !dirty || stale || writing;
  return (
    <section aria-labelledby="model-prices-heading" className="space-y-3">
      <h3 id="model-prices-heading" className="font-medium">
        模型单价
      </h3>
      <p className="text-xs leading-5 text-muted-foreground">
        应用不带价格表，请按厂商官网填写，单位是美元 / 百万
        tokens。换价时填新的生效日期，之前的单价留在历史里；同一日期重填会更正原来那条。已记账的费用不变。
      </p>
      {current.length ? (
        <PriceTable label="当前单价" prices={current} />
      ) : (
        <p className="text-muted-foreground">
          还没有填写单价，费用会显示为未知。
        </p>
      )}
      {others.length > 0 && (
        <details className="space-y-2">
          <summary className="cursor-pointer">
            历史与未生效单价（{others.length}）
          </summary>
          <PriceTable label="历史与未生效单价" prices={others} />
        </details>
      )}
      {unpriced.length > 0 && (
        <div className="flex flex-wrap items-center gap-2">
          <span>本月用过但没有单价：</span>
          {unpriced.map((row) => (
            <Button
              key={`${row.provider}/${row.model}`}
              size="sm"
              variant="outline"
              className="h-auto min-h-7 max-w-full py-1 text-left break-all whitespace-normal"
              onClick={() => fill(row)}
            >
              为 {row.model} 填写单价
            </Button>
          ))}
        </div>
      )}
      <form
        aria-label="填写模型单价"
        className="space-y-3"
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          if (!off) void save();
        }}
      >
        <div className="grid gap-3 sm:grid-cols-2">
          <div className={field}>
            <label id="model-price-provider">模型服务</label>
            <SelectField
              aria-labelledby="model-price-provider"
              value={draft.provider}
              options={providers.map((value) => ({
                value,
                label: providerLabels[value],
              }))}
              onValueChange={(value) => edit({ provider: value as AiProvider })}
            />
          </div>
          <div className={field}>
            <label htmlFor="model-price-model">模型 ID</label>
            <Input
              {...fieldProps("model")}
              placeholder="与上方所选模型的 ID 一致"
              spellCheck={false}
              value={draft.model}
              onChange={(event) => edit({ model: event.target.value })}
            />
            {fieldError("model")}
          </div>
          <div className={field}>
            <label htmlFor="model-price-input">输入单价</label>
            <Input
              ref={inputPrice}
              {...fieldProps("input")}
              inputMode="decimal"
              value={draft.input}
              onChange={(event) => edit({ input: event.target.value })}
            />
            {fieldError("input")}
          </div>
          <div className={field}>
            <label htmlFor="model-price-output">输出单价</label>
            <Input
              {...fieldProps("output")}
              inputMode="decimal"
              value={draft.output}
              onChange={(event) => edit({ output: event.target.value })}
            />
            {fieldError("output")}
          </div>
          <div className={field}>
            <label htmlFor="model-price-effectiveFrom">生效日期</label>
            <DateTimeField
              {...fieldProps("effectiveFrom")}
              label="生效日期"
              required
              value={draft.effectiveFrom}
              onChange={(effectiveFrom) => edit({ effectiveFrom })}
            />
            {fieldError("effectiveFrom")}
          </div>
        </div>
        {error && (
          <p role="alert" className="break-words text-destructive">
            {error}
          </p>
        )}
        {saved && (
          <p role="status" className="break-words">
            {saved}
          </p>
        )}
        <Button
          type="submit"
          variant="outline"
          className="aria-disabled:opacity-50"
          aria-disabled={off}
        >
          {saving ? "正在保存…" : "保存单价"}
        </Button>
      </form>
    </section>
  );
}

function PriceTable({
  label,
  prices,
}: {
  label: string;
  prices: ModelPrice[];
}) {
  return (
    <div
      role="region"
      aria-label={label}
      tabIndex={0}
      className="overflow-x-auto rounded-md border outline-none focus-visible:ring-2 focus-visible:ring-ring dark:scheme-dark"
    >
      <table className="w-full text-left">
        <caption className="sr-only">{label}</caption>
        <thead className="bg-muted/60 text-xs">
          <tr>
            {["模型", "输入", "输出", "生效期"].map((name) => (
              <th
                key={name}
                scope="col"
                className="px-3 py-2 font-medium whitespace-nowrap"
              >
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {prices.map((price) => (
            <tr key={price.id} className="border-t align-top tabular-nums">
              <th
                scope="row"
                className="min-w-40 px-3 py-2 font-normal wrap-anywhere"
              >
                {modelName(price)}
              </th>
              <td className="px-3 py-2 whitespace-nowrap">${price.input}</td>
              <td className="px-3 py-2 whitespace-nowrap">${price.output}</td>
              <td className="min-w-32 px-3 py-2">{period(price)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
