import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input, Textarea } from "@/components/ui/input";
import {
  useDraftChanged,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import {
  productError,
  type Attribute,
  type CodeInput,
  type CodeRow,
  type ProductError,
} from "@/lib/product-archive";

export const specText = (attributes: Attribute[]) =>
  attributes.map(({ name, value }) => name + "：" + value).join("，") ||
  "单一规格";
export const variantText = (variant: {
  code: string;
  attributes: Attribute[];
}) => variant.code + "（" + specText(variant.attributes) + "）";
export const codeText = (code: CodeInput) =>
  code.kind === "storeSku"
    ? code.sku
    : [code.articleNo, code.spec].filter(Boolean).join(" / ");
/** 起止同一天的映射不对应任何日期，只能按编号找回。 */
export const voided = (row: CodeRow) => row.effectiveFrom === row.effectiveTo;

type ReadOptions = {
  fallback: string;
  /** 变化后重新读取，例如页码和筛选内容。 */
  query?: string;
  delay?: number;
  /** 首次读取成功后显示的提示。 */
  opening?: string;
};
/** 读取一份页面数据。写入成功而刷新失败时，提示已保存并只重试读取。 */
export function useReading<T>(
  read: () => Promise<T>,
  { fallback, query = "", delay = 0, opening = "" }: ReadOptions,
) {
  const [data, setData] = useState<T>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const seq = useRef(0);
  const latest = useRef(read);
  latest.current = read;
  const load = useCallback(
    async (message = "") => {
      const request = ++seq.current;
      setLoading(true);
      setError("");
      setNotice(message);
      try {
        const next = await latest.current();
        if (request !== seq.current) return false;
        setData(next);
        return true;
      } catch (e) {
        if (request === seq.current)
          setError(
            (message ? message + " 刷新失败，请重试读取。" : "") +
              productError(e, fallback).message,
          );
        return false;
      } finally {
        if (request === seq.current) setLoading(false);
      }
    },
    [fallback],
  );
  useEffect(() => {
    const timer = window.setTimeout(() => void load(opening), delay);
    return () => {
      window.clearTimeout(timer);
      seq.current++;
    };
    // 延迟和提示只在开始读取时取一次。
  }, [load, query]);
  return {
    data,
    loading,
    error,
    notice,
    setNotice,
    load,
    blocked: loading || !!error,
  };
}

export function ReadingStatus({
  error,
  notice,
  loading,
  load,
}: Pick<
  ReturnType<typeof useReading>,
  "error" | "notice" | "loading" | "load"
>) {
  if (error)
    return (
      <div
        role="alert"
        className="flex flex-wrap items-center gap-3 rounded-md bg-destructive/10 p-4 text-destructive"
      >
        {error}
        <Button
          type="button"
          variant="outline"
          onClick={() => void load(notice)}
        >
          重试
        </Button>
      </div>
    );
  return notice && !loading ? (
    <p role="status" className="rounded-lg bg-muted p-3">
      {notice}
    </p>
  ) : null;
}

/** 切换视图后，把焦点移到新内容。它的开头被滚出窗口时滚回来。 */
export function reveal(
  container: RefObject<HTMLElement | null>,
  variantId?: string,
) {
  requestAnimationFrame(() => {
    const variant =
      variantId &&
      container.current?.querySelector<HTMLElement>(
        `[data-variant-id="${variantId}"]`,
      );
    const target = variant || container.current;
    if (!target) return;
    target.focus({ preventScroll: true });
    const { top } = target.getBoundingClientRect();
    if (top < 0 || top > window.innerHeight / 2) target.scrollIntoView();
  });
}

/** 等错误显示后，把焦点移到出错字段；没有对应字段时移到错误说明。 */
export function focusError(form: HTMLElement | null) {
  requestAnimationFrame(() =>
    form
      ?.querySelector<HTMLElement>('[aria-invalid="true"], [role="alert"]')
      ?.focus(),
  );
}

/** 按表单顺序找出第一个没填的字段。 */
export function missing(
  draft: Record<string, unknown>,
  messages: Record<string, string>,
): ProductError | undefined {
  const field = Object.keys(messages).find((key) => !String(draft[key]).trim());
  return field ? { field, message: messages[field] } : undefined;
}

type FormOptions<T, R> = {
  initial: T;
  check: (draft: T) => ProductError | undefined;
  write: (draft: T) => Promise<R>;
  /** 写入成功后刷新页面，返回是否刷新成功。 */
  saved: (result: R) => Promise<boolean>;
  fallback: string;
};
/** 一份可保存的草稿。失败时保留输入，离开前由未保存保护询问。 */
export function useDraftForm<T extends object, R>({
  initial,
  check,
  write,
  saved,
  fallback,
}: FormOptions<T, R>) {
  const ref = useRef<HTMLFormElement>(null);
  const [draft, setDraft] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ProductError>();
  const dirty = useDraftChanged(draft);
  function fail(problem: ProductError) {
    setError(problem);
    focusError(ref.current);
    return false;
  }
  async function save() {
    if (busy) return false;
    const problem = check(draft);
    if (problem) return fail(problem);
    setBusy(true);
    setError(undefined);
    try {
      return await saved(await write(draft));
    } catch (e) {
      return fail(productError(e, fallback));
    } finally {
      setBusy(false);
    }
  }
  useUnsavedChanges({ dirty, busy, save });
  return {
    ref,
    draft,
    set: (fields: Partial<T>) => {
      setDraft((current) => ({ ...current, ...fields }));
      setError(undefined);
    },
    busy,
    error,
    save,
  };
}

/** 表单外壳。fields 是本表单会就地显示错误的字段，其余错误显示在底部。 */
export function DraftForm({
  form,
  title,
  back,
  fields,
  submit,
  children,
}: {
  form: Pick<
    ReturnType<typeof useDraftForm>,
    "ref" | "busy" | "error" | "save"
  >;
  title: string;
  back: { label: string; go: () => void };
  fields: string[];
  submit: string;
  children: ReactNode;
}) {
  const id = useId();
  const { ref, busy, error } = form;
  return (
    <Card className="min-w-0">
      <CardContent>
        <form
          ref={ref}
          aria-labelledby={id}
          noValidate
          className="grid min-w-0 gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void form.save();
          }}
        >
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h2 id={id} className="min-w-0 text-base font-medium wrap-anywhere">
              {title}
            </h2>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={back.go}
            >
              {back.label}
            </Button>
          </div>
          <fieldset disabled={busy} className="grid min-w-0 gap-4">
            {children}
          </fieldset>
          {error && !fields.includes(error.field ?? "") && (
            <p
              role="alert"
              tabIndex={-1}
              className="rounded-md bg-destructive/10 p-3 text-destructive"
            >
              {error.message}
            </p>
          )}
          <Button
            type="submit"
            className="justify-self-end"
            aria-disabled={busy}
          >
            {busy ? "正在保存…" : submit}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}

type ControlProps = {
  id: string;
  "aria-invalid": boolean;
  "aria-describedby"?: string;
};
/** 字段外壳。说明和错误都在字段下方，并关联给读屏。 */
export function Field({
  label,
  hint,
  error,
  children,
}: {
  label: string;
  hint?: string;
  error?: ReactNode;
  children: (props: ControlProps) => ReactNode;
}) {
  const id = useId();
  return (
    <div className="grid min-w-0 content-start gap-1.5">
      <label htmlFor={id}>{label}</label>
      {children({
        id,
        "aria-invalid": !!error,
        "aria-describedby":
          [error && id + "-error", hint && id + "-hint"]
            .filter(Boolean)
            .join(" ") || undefined,
      })}
      {error && (
        <div
          id={id + "-error"}
          className="flex flex-wrap items-center gap-2 text-destructive"
        >
          {error}
        </div>
      )}
      {hint && (
        <p
          id={id + "-hint"}
          className="text-xs leading-5 text-muted-foreground"
        >
          {hint}
        </p>
      )}
    </div>
  );
}

export function TextField({
  value,
  change,
  maxLength,
  multiline,
  ...field
}: Omit<Parameters<typeof Field>[0], "children"> & {
  value: string;
  change: (value: string) => void;
  maxLength?: number;
  multiline?: boolean;
}) {
  return (
    <Field {...field}>
      {(props) =>
        multiline ? (
          <Textarea
            {...props}
            rows={3}
            value={value}
            maxLength={maxLength}
            onChange={(event) => change(event.target.value)}
          />
        ) : (
          <Input
            {...props}
            value={value}
            maxLength={maxLength}
            autoComplete="off"
            onChange={(event) => change(event.target.value)}
          />
        )
      }
    </Field>
  );
}
