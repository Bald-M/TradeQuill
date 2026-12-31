import type { ReactNode } from "react";
import { DateTimeField } from "@/components/ui/date-time-field";
import { SelectField } from "@/components/ui/select";
import { dateInputError } from "@/lib/date-input";
import type {
  CodeInput,
  Owner,
  OwnerKind,
  Owners,
  ProductError,
} from "@/lib/product-archive";
import { Field, missing, TextField } from "./common";

export const ownerNames: Record<OwnerKind, string> = {
  store: "店铺",
  factory: "厂家",
};
export const codeNames: Record<OwnerKind, string> = {
  store: "店铺 SKU",
  factory: "厂家款号",
};
export const ownersOf = (owners: Owners, kind: OwnerKind) =>
  kind === "store" ? owners.stores : owners.factories;
export const kindOf = (code: CodeInput): OwnerKind =>
  code.kind === "storeSku" ? "store" : "factory";

/** 编码的输入草稿。两类编码共用，键名与平台返回的出错字段一致。 */
export type CodeText = {
  storeId: string;
  sku: string;
  asin: string;
  fnsku: string;
  factoryId: string;
  articleNo: string;
  spec: string;
};
export const blankCode: CodeText = {
  storeId: "",
  sku: "",
  asin: "",
  fnsku: "",
  factoryId: "",
  articleNo: "",
  spec: "",
};
export function toText(code: CodeInput): CodeText {
  return code.kind === "storeSku"
    ? {
        ...blankCode,
        storeId: code.storeId,
        sku: code.sku,
        asin: code.asin ?? "",
        fnsku: code.fnsku ?? "",
      }
    : {
        ...blankCode,
        factoryId: code.factoryId,
        articleNo: code.articleNo,
        spec: code.spec,
      };
}
export const toCode = (kind: OwnerKind, text: CodeText): CodeInput =>
  kind === "store"
    ? {
        kind: "storeSku",
        storeId: text.storeId,
        sku: text.sku,
        asin: text.asin.trim() || null,
        fnsku: text.fnsku.trim() || null,
      }
    : {
        kind: "factory",
        factoryId: text.factoryId,
        articleNo: text.articleNo,
        spec: text.spec,
      };
/** 是否同一编码。ASIN 和 FNSKU 只是附带登记，不算在内。 */
export function sameCode(code: CodeInput, text: CodeText) {
  const saved = toText(code);
  return (["storeId", "sku", "factoryId", "articleNo", "spec"] as const).every(
    (key) => saved[key] === text[key].trim(),
  );
}
export const codeFields = (kind: OwnerKind) =>
  kind === "store"
    ? ["storeId", "sku", "asin", "fnsku"]
    : ["factoryId", "articleNo", "spec"];
export const missingCode = (kind: OwnerKind, text: CodeText) =>
  missing(
    text,
    kind === "store"
      ? { storeId: "请选择店铺。", sku: "请填写 SKU。" }
      : { factoryId: "请选择厂家。", articleNo: "请填写厂家款号。" },
  );
export function invalidDay(
  field: string,
  value: string,
): ProductError | undefined {
  const message = dateInputError(value);
  return message ? { field, message } : undefined;
}

export function DayField({
  name,
  label,
  value,
  change,
  error,
}: {
  name: string;
  label: string;
  value: string;
  change: (value: string) => void;
  error?: ReactNode;
}) {
  return (
    <Field name={name} label={label} error={error}>
      {(props) => (
        <DateTimeField
          {...props}
          label={label}
          value={value}
          required
          onChange={change}
        />
      )}
    </Field>
  );
}

function OwnerField({
  name,
  kind,
  owners,
  value,
  change,
  error,
}: {
  name: string;
  kind: OwnerKind;
  owners: Owner[];
  value: string;
  change: (value: string) => void;
  error?: ReactNode;
}) {
  const label = ownerNames[kind];
  return (
    <Field name={name} label={label} error={error}>
      {(props) => (
        <SelectField
          {...props}
          value={value}
          onValueChange={change}
          options={[
            { value: "", label: "请选择" + label },
            ...owners.map(({ id, name }) => ({ value: id, label: name })),
          ]}
        />
      )}
    </Field>
  );
}

// 编码不限制输入长度：粘贴过长时浏览器会悄悄截断，改由平台拒绝并说明。
export function CodeFields({
  kind,
  owners,
  text,
  set,
  errorOf,
}: {
  kind: OwnerKind;
  owners: Owners;
  text: CodeText;
  set: (fields: Partial<CodeText>) => void;
  errorOf: (field: string) => ReactNode;
}) {
  return kind === "store" ? (
    <>
      <OwnerField
        name="storeId"
        kind="store"
        owners={owners.stores}
        value={text.storeId}
        change={(storeId) => set({ storeId })}
        error={errorOf("storeId")}
      />
      <TextField
        name="sku"
        label="SKU"
        hint="区分大小写，与店铺后台完全一致。"
        value={text.sku}
        change={(sku) => set({ sku })}
        error={errorOf("sku")}
      />
      <TextField
        name="asin"
        label="ASIN（选填）"
        hint="10 位字母或数字。还没有就留空。"
        value={text.asin}
        change={(asin) => set({ asin })}
        error={errorOf("asin")}
      />
      <TextField
        name="fnsku"
        label="FNSKU（选填）"
        hint="10 位字母或数字。"
        value={text.fnsku}
        change={(fnsku) => set({ fnsku })}
        error={errorOf("fnsku")}
      />
    </>
  ) : (
    <>
      <OwnerField
        name="factoryId"
        kind="factory"
        owners={owners.factories}
        value={text.factoryId}
        change={(factoryId) => set({ factoryId })}
        error={errorOf("factoryId")}
      />
      <TextField
        name="articleNo"
        label="厂家款号"
        hint="区分大小写，按厂家的写法填写。"
        value={text.articleNo}
        change={(articleNo) => set({ articleNo })}
        error={errorOf("articleNo")}
      />
      <TextField
        name="spec"
        label="厂家规格（选填）"
        hint="几个规格共用一个款号时填写，例如红色 / 大号。"
        value={text.spec}
        change={(spec) => set({ spec })}
        error={errorOf("spec")}
      />
    </>
  );
}
