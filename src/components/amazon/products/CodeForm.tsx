import { useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import { localDateValue } from "@/lib/business";
import { isDateValue } from "@/lib/date-input";
import {
  bindCode,
  correctCode,
  endCode,
  getProduct,
  listProducts,
  productError,
  type CodeInput,
  type CodeRow,
  type Owners,
  type ProductPage,
  type StyleDetail,
} from "@/lib/product-archive";
import {
  CodeFields,
  codeFields,
  codeNames,
  DayField,
  invalidDay,
  kindOf,
  missingCode,
  ownerNames,
  ownersOf,
  sameCode,
  toCode,
  toText,
} from "./CodeFields";
import {
  canMoveFocus,
  codeText,
  DraftForm,
  Field,
  missing,
  TextField,
  useDraftForm,
  variantText,
  voided,
} from "./common";

type Family = Pick<StyleDetail, "style" | "variants">;
type Back = { label: string; go: () => void };

// 日期早于今天时，按日期查到的归属会和当时处理时用的不同。
const backdated = (day: string) =>
  isDateValue(day) && day < localDateValue()
    ? "今天之前已经处理过的，可用映射编号查回当时的归属。"
    : "";

/** 保存前写明更正会改动哪些已有映射。范围与平台一致：同一编码更正前的旧映射。 */
function Impact({
  row,
  earlier,
  day,
}: {
  row: CodeRow;
  earlier: CodeRow[];
  day: string;
}) {
  const changed = earlier.filter(
    (old) => !voided(old) && old.effectiveTo! > day,
  );
  return (
    <div className="grid gap-1 rounded-md bg-muted p-3 leading-6 wrap-anywhere">
      <p>
        {day <= row.effectiveFrom
          ? "原映射会作废，以后按日期查不到它。"
          : `原映射用到 ${day}（不含当天），此日期之前的记录仍使用原映射。一开始就录错时，请选更早的生效日期。`}
        {backdated(day)}
      </p>
      {changed.length > 0 && (
        <>
          <p>同一编码更早的历史也会改动：</p>
          <ul className="list-disc pl-5">
            {changed.map((old) => (
              <li key={old.id}>
                {old.effectiveFrom} 至 {old.effectiveTo} 对应 {old.styleCode} /{" "}
                {old.variantCode}，
                {day <= old.effectiveFrom
                  ? "会作废。"
                  : `改为只用到 ${day}（不含当天）。`}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

/** 更正时重新选择子款。原映射可能关联错了款式，所以也能查找其他款式。 */
function VariantField({
  value,
  change,
  current,
  error,
}: {
  value: string;
  change: (variantId: string) => void;
  current: Family;
  error?: ReactNode;
}) {
  const [family, setFamily] = useState(current);
  const [finding, setFinding] = useState(false);
  const [text, setText] = useState("");
  const [found, setFound] = useState<ProductPage>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const area = useRef<HTMLDivElement>(null);
  const select = useRef<HTMLButtonElement>(null);
  async function run(read: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setProblem("");
    try {
      await read();
    } catch (e) {
      setProblem(productError(e, "无法读取款式，请重试。").message);
    } finally {
      setBusy(false);
    }
  }
  const find = () => run(async () => setFound(await listProducts(1, text)));
  const pick = (styleId: string) =>
    run(async () => {
      setFamily(await getProduct(styleId));
      change("");
      setFinding(false);
      setFound(undefined);
      requestAnimationFrame(() => {
        if (canMoveFocus(area.current)) select.current?.focus();
      });
    });
  return (
    <div ref={area} className="grid min-w-0 gap-3">
      <Field
        name="variantId"
        label="对应子款"
        hint={
          "正在列出 " +
          family.style.code +
          " " +
          family.style.name +
          (family.variants.length ? " 的子款。" : "，它还没有子款。")
        }
        error={error}
      >
        {(props) => (
          <SelectField
            {...props}
            ref={select}
            value={value}
            onValueChange={change}
            options={[
              { value: "", label: "请选择子款" },
              ...family.variants.map((variant) => ({
                value: variant.id,
                label: variantText(variant),
              })),
            ]}
          />
        )}
      </Field>
      {!finding ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="justify-self-start"
          onClick={() => setFinding(true)}
        >
          改到其他款式
        </Button>
      ) : (
        <div className="grid min-w-0 gap-3 rounded-lg border p-3">
          <Field
            label="查找款式"
            hint="输入款式、子款、SKU、ASIN 或厂家款号。"
            error={problem}
          >
            {(props) => (
              <div className="flex gap-2">
                <Input
                  {...props}
                  autoFocus
                  value={text}
                  maxLength={200}
                  onChange={(event) => setText(event.target.value)}
                  onKeyDown={(event) => {
                    // 回车只查找，不提交外层的更正。
                    if (event.key !== "Enter" || event.nativeEvent.isComposing)
                      return;
                    event.preventDefault();
                    void find();
                  }}
                />
                <Button
                  type="button"
                  variant="outline"
                  className="h-10"
                  aria-disabled={busy}
                  onClick={() => void find()}
                >
                  查找
                </Button>
              </div>
            )}
          </Field>
          {found && (
            <>
              <p role="status" className="text-muted-foreground">
                {!found.total
                  ? "没有匹配的款式。"
                  : found.total > found.items.length
                    ? `共 ${found.total} 款，只列出前 ${found.items.length} 款，请输入更完整的内容。`
                    : `找到 ${found.total} 款，选择后列出它的子款。`}
              </p>
              <ul className="flex max-h-60 flex-wrap gap-2 overflow-y-auto p-1 dark:scheme-dark">
                {found.items.map(({ id, code, name }) => (
                  <li key={id} className="min-w-0">
                    <Button
                      type="button"
                      variant="outline"
                      className="h-auto min-h-8 max-w-full py-1 text-left whitespace-normal wrap-anywhere"
                      onClick={() => void pick(id)}
                    >
                      {code} {name}
                    </Button>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}
    </div>
  );
}

/** 关联或更正一条编码。更正会关闭原映射并新增一条，原映射仍可按日期和编号查到。 */
export function CodeForm({
  variantId,
  target,
  code,
  from = localDateValue(),
  correcting,
  owners,
  back,
  open,
  openOwners,
  saved,
}: {
  variantId: string;
  /** 新关联的子款名称。 */
  target?: string;
  code: CodeInput;
  from?: string;
  correcting?: { row: CodeRow; family: Family; earlier: CodeRow[] };
  owners: Owners;
  back: Back;
  open: (styleId: string) => void;
  openOwners: () => void;
  saved: () => Promise<boolean>;
}) {
  const kind = kindOf(code);
  const row = correcting?.row;
  const form = useDraftForm({
    initial: {
      variantId,
      ...toText(code),
      effectiveFrom: from,
      source: "",
      reason: "",
    },
    check: (draft) =>
      missing(draft, { variantId: "请选择对应子款。" }) ??
      missingCode(kind, draft) ??
      invalidDay("effectiveFrom", draft.effectiveFrom) ??
      missing(draft, {
        source: "请填写来源。",
        ...(row && { reason: "请填写更正原因。" }),
      }),
    write: (draft) => {
      const mapping = {
        variantId: draft.variantId,
        code: toCode(kind, draft),
        effectiveFrom: draft.effectiveFrom,
        source: draft.source,
      };
      return row ? correctCode(row, mapping, draft.reason) : bindCode(mapping);
    },
    saved,
    fallback: "保存编码失败，请重试。",
  });
  const { draft, set, error } = form;
  const title = (row ? "更正" : "关联") + codeNames[kind];
  if (!ownersOf(owners, kind).length)
    return (
      <Card>
        <CardContent className="grid gap-3">
          <h2 className="text-base font-medium">{title}</h2>
          <p>还没有{ownerNames[kind]}，请先添加。</p>
          <div className="flex flex-wrap justify-end gap-3">
            <Button type="button" variant="outline" onClick={back.go}>
              {back.label}
            </Button>
            <Button type="button" onClick={openOwners}>
              去添加{ownerNames[kind]}
            </Button>
          </div>
        </CardContent>
      </Card>
    );
  const errorOf = (field: string) => {
    if (error?.field !== field) return undefined;
    const { message, styleId } = error;
    return (
      <>
        <span>{message}</span>
        {styleId && (
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="text-foreground"
            onClick={() => open(styleId)}
          >
            查看现有映射
          </Button>
        )}
      </>
    );
  };
  return (
    <DraftForm
      form={form}
      title={title}
      back={back}
      fields={[
        ...codeFields(kind),
        ...(row ? ["variantId", "reason"] : []),
        "effectiveFrom",
        "source",
      ]}
      submit={row ? "保存更正" : "保存关联"}
    >
      {row ? (
        <p className="wrap-anywhere">
          原映射：{row.code.ownerName} · {codeText(row.code)} 对应{" "}
          {row.styleCode} / {row.variantCode}，{row.effectiveFrom} 起。
        </p>
      ) : (
        <p className="wrap-anywhere">关联到 {target}。</p>
      )}
      {correcting && (
        <VariantField
          value={draft.variantId}
          change={(id) => set({ variantId: id })}
          current={correcting.family}
          error={errorOf("variantId")}
        />
      )}
      <div className="grid gap-4 sm:grid-cols-2">
        <CodeFields
          kind={kind}
          owners={owners}
          text={draft}
          set={set}
          errorOf={errorOf}
        />
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <DayField
          name="effectiveFrom"
          label="生效日期"
          value={draft.effectiveFrom}
          change={(effectiveFrom) => set({ effectiveFrom })}
          error={errorOf("effectiveFrom")}
        />
        <TextField
          name="source"
          label="来源"
          hint="从哪里得知，例如店铺后台、厂家报价单、实物核对。"
          value={draft.source}
          change={(source) => set({ source })}
          maxLength={200}
          error={errorOf("source")}
        />
      </div>
      {correcting && (
        <>
          {isDateValue(draft.effectiveFrom) && (
            <Impact
              row={correcting.row}
              earlier={correcting.earlier.filter((old) =>
                sameCode(old.code, draft),
              )}
              day={draft.effectiveFrom}
            />
          )}
          <TextField
            name="reason"
            label="更正原因"
            value={draft.reason}
            change={(reason) => set({ reason })}
            maxLength={200}
            error={errorOf("reason")}
          />
        </>
      )}
    </DraftForm>
  );
}

export function EndForm({
  row,
  back,
  saved,
}: {
  row: CodeRow;
  back: Back;
  saved: () => Promise<boolean>;
}) {
  const form = useDraftForm({
    initial: { effectiveTo: localDateValue(), reason: "" },
    check: (draft) =>
      invalidDay("effectiveTo", draft.effectiveTo) ??
      missing(draft, { reason: "请填写停用原因。" }),
    write: (draft) => endCode(row, draft.effectiveTo, draft.reason),
    saved,
    fallback: "停用映射失败，请重试。",
  });
  const { draft, set, error } = form;
  const errorOf = (field: string) =>
    error?.field === field ? error.message : undefined;
  return (
    <DraftForm
      form={form}
      title={"停用" + codeNames[kindOf(row.code)]}
      back={back}
      fields={["effectiveTo", "reason"]}
      submit="确认停用"
    >
      <p className="wrap-anywhere">
        {row.code.ownerName} · {codeText(row.code)} 对应 {row.styleCode} /{" "}
        {row.variantCode}，{row.effectiveFrom} 起。
      </p>
      <p className="rounded-md bg-muted p-3 leading-6">
        停用日期当天起不再对应这个子款，之前的记录仍使用它。选择{" "}
        {row.effectiveFrom} 表示录错作废，以后按日期查不到它。
        {backdated(draft.effectiveTo)}
      </p>
      <div className="grid gap-4 sm:grid-cols-2">
        <DayField
          name="effectiveTo"
          label="停用日期"
          value={draft.effectiveTo}
          change={(effectiveTo) => set({ effectiveTo })}
          error={errorOf("effectiveTo")}
        />
        <TextField
          name="reason"
          label="停用原因"
          value={draft.reason}
          change={(reason) => set({ reason })}
          maxLength={200}
          error={errorOf("reason")}
        />
      </div>
    </DraftForm>
  );
}
