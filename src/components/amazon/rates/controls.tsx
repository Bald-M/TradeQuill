import { useId, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SelectField, type SelectOption } from "@/components/ui/select";
import { DateTimeField } from "@/components/ui/date-time-field";
import type {
  Period,
  RateEntry,
  RateKind,
  RateStatus,
  Tool,
} from "@/lib/logistics-rates";

export const kinds: Record<RateKind, string> = {
  freight: "头程报价",
  fulfillment: "FBA 配送费",
  storage: "仓储费",
};
export const periodNames: Record<Period, string> = {
  both: "淡旺季通用",
  offPeak: "淡季",
  peak: "旺季",
};
export const statusNames: Record<RateStatus, string> = {
  pending: "待确认",
  active: "生效中",
  upcoming: "即将生效",
  expiring: "即将到期",
  expired: "已过期",
};
export const toolNames: Record<Tool, string> = {
  text: "文字",
  xlsx: "Excel 列映射",
  pdf: "PDF 文字提取",
  pdfOcr: "扫描件本机识别",
  image: "图片本机识别",
  manual: "对照原件手录",
};
export function entryName({ draft: { detail: d } }: RateEntry) {
  if (d.kind === "freight")
    return [d.channel, d.destination, d.forwarder].join(" · ");
  if (d.kind === "fulfillment")
    return [d.group, d.tier, periodNames[d.period]].join(" · ");
  return d.storageClass;
}

type FieldProps = { label: string; value: string; change: (v: string) => void };
export function Field({
  label,
  value,
  change,
  decimal,
  placeholder,
}: { decimal?: boolean; placeholder?: string } & FieldProps) {
  return (
    <label className="grid min-w-0 content-start gap-1.5 text-sm">
      {label}
      <Input
        value={value}
        inputMode={decimal ? "decimal" : undefined}
        placeholder={placeholder}
        onChange={(e) => change(e.target.value)}
      />
    </label>
  );
}

export function PickField({
  label,
  value,
  change,
  options,
  disabled,
}: FieldProps & { options: SelectOption[]; disabled?: boolean }) {
  const id = useId();
  return (
    <div className="grid min-w-0 content-start gap-1.5 text-sm">
      <label htmlFor={id}>{label}</label>
      <SelectField
        id={id}
        options={options}
        disabled={disabled}
        value={value}
        onValueChange={change}
      />
    </div>
  );
}

export function DayField({
  label,
  value,
  change,
  required = false,
  disabled = false,
}: FieldProps & { required?: boolean; disabled?: boolean }) {
  const id = useId();
  return (
    <div className="grid min-w-0 content-start gap-1.5 text-sm">
      <label htmlFor={id}>{label}</label>
      <DateTimeField
        id={id}
        label={label}
        value={value}
        required={required}
        disabled={disabled}
        onChange={change}
      />
    </div>
  );
}

export function Rows<T>({
  label,
  items,
  empty,
  update,
  children,
  optional = false,
}: {
  label: string;
  items: T[];
  empty: () => T;
  update: (v: T[]) => void;
  children: (item: T, set: (fields: Partial<T>) => void) => ReactNode;
  optional?: boolean;
}) {
  return (
    <fieldset className="min-w-0 space-y-3 rounded-lg border p-4">
      <legend className="px-1 font-medium">{label}</legend>
      {items.map((item, i) => (
        <fieldset key={i} className="grid min-w-0 gap-3 border-b pb-3">
          <legend className="sr-only">
            第 {i + 1} 条{label}
          </legend>
          <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
            {children(item, (fields) =>
              update(items.map((v, j) => (i === j ? { ...v, ...fields } : v))),
            )}
          </div>
          {(optional || items.length > 1) && (
            <Button
              className="justify-self-end"
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => update(items.filter((_, j) => i !== j))}
            >
              移除第 {i + 1} 条{label}
            </Button>
          )}
        </fieldset>
      ))}
      <Button
        type="button"
        variant="outline"
        onClick={() => update([...items, empty()])}
      >
        添加{label}
      </Button>
    </fieldset>
  );
}
