import { Rows } from "../rates/controls";
import {
  saveStyle,
  saveVariant,
  type Attribute,
  type Style,
  type Variant,
} from "@/lib/product-archive";
import { DraftForm, missing, TextField, useDraftForm } from "./common";

type Back = { label: string; go: () => void };

export function StyleForm({
  style,
  back,
  saved,
}: {
  style?: Style;
  back: Back;
  saved: (styleId: string) => Promise<boolean>;
}) {
  const form = useDraftForm({
    initial: {
      code: style?.code ?? "",
      name: style?.name ?? "",
      notes: style?.notes ?? "",
    },
    check: (draft) =>
      missing(draft, { code: "请填写款式编号。", name: "请填写款式名称。" }),
    write: (draft) => saveStyle(style, draft),
    saved: ({ id }) => saved(id),
    fallback: "保存款式失败，请重试。",
  });
  const { draft, set, error } = form;
  const errorOf = (field: string) =>
    error?.field === field ? error.message : undefined;
  return (
    <DraftForm
      form={form}
      title={style ? "编辑款式 " + style.code : "新建款式"}
      back={back}
      fields={["code", "name", "notes"]}
      submit="保存款式"
    >
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField
          name="code"
          label="款式编号"
          hint="内部编号，自己定，不能重复。"
          value={draft.code}
          change={(code) => set({ code })}
          error={errorOf("code")}
        />
        <TextField
          name="name"
          label="款式名称"
          value={draft.name}
          change={(name) => set({ name })}
          maxLength={200}
          error={errorOf("name")}
        />
      </div>
      <TextField
        name="notes"
        label="备注（选填）"
        value={draft.notes}
        change={(notes) => set({ notes })}
        maxLength={2000}
        multiline
        error={errorOf("notes")}
      />
    </DraftForm>
  );
}

export function VariantForm({
  styleId,
  variant,
  back,
  saved,
}: {
  styleId: string;
  variant?: Variant;
  back: Back;
  saved: (variantId: string) => Promise<boolean>;
}) {
  const form = useDraftForm({
    initial: {
      code: variant?.code ?? "",
      attributes: variant?.attributes ?? ([] as Attribute[]),
    },
    check: ({ code }) => missing({ code }, { code: "请填写子款编号。" }),
    write: (draft) => saveVariant(styleId, variant, draft),
    saved: ({ id }) => saved(id),
    fallback: "保存子款失败，请重试。",
  });
  const { draft, set, error } = form;
  return (
    <DraftForm
      form={form}
      title={variant ? "编辑子款 " + variant.code : "新建子款"}
      back={back}
      fields={["code", "attributes"]}
      submit="保存子款"
    >
      {variant && <p>仅用于改正文字。若是另一种货，请新建子款并更正编码。</p>}
      <TextField
        name="code"
        label="子款编号"
        hint="内部编号，自己定，不能重复。"
        value={draft.code}
        change={(code) => set({ code })}
        error={error?.field === "code" ? error.message : undefined}
      />
      <Rows
        label="规格"
        items={draft.attributes}
        empty={(): Attribute => ({ name: "", value: "" })}
        update={(attributes) => set({ attributes })}
        optional
      >
        {(attribute, change) => (
          <>
            <TextField
              label="名称"
              value={attribute.name}
              change={(name) => change({ name })}
              maxLength={40}
            />
            <TextField
              label="内容"
              value={attribute.value}
              change={(value) => change({ value })}
              maxLength={80}
            />
          </>
        )}
      </Rows>
      {error?.field === "attributes" && (
        <p role="alert" tabIndex={-1} className="text-destructive">
          {error.message}
        </p>
      )}
      <p className="text-muted-foreground">
        例如名称填颜色，内容填红。不添加规格表示单一规格，每个款式只能有一个。
      </p>
    </DraftForm>
  );
}
