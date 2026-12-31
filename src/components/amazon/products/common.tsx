import {
  createContext,
  useCallback,
  useContext,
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
import { fillingOutside } from "@/lib/focus";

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
/** 店铺 SKU 登记的 ASIN 和 FNSKU。厂家款号没有这两项。 */
export const listingText = ({ code }: CodeRow) =>
  code.kind === "storeSku"
    ? (code.asin ? "ASIN " + code.asin : "未填 ASIN") +
      (code.fnsku ? " · FNSKU " + code.fnsku : "")
    : "";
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
          // 已经保存时只说刷新失败，不接后台的「读取或写入失败」，以免误以为没有保存。
          setError(
            message
              ? `${message}刷新失败，请重试。`
              : productError(e, fallback).message,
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
        className="flex flex-wrap items-center gap-3 rounded-md bg-destructive/10 p-4"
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

/** 刷新失败时，放在仍显示的旧内容前面。 */
export const StaleNote = () => (
  <p className="text-muted-foreground">
    以下是上次读取的记录，刷新成功后可继续操作。
  </p>
);

/** 刷新和翻页按钮。读取期间不设 disabled，否则 WebKit 会让它失去焦点。 */
export function ReadButton({
  locked,
  onClick,
  children,
}: {
  locked: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Button
      type="button"
      variant="outline"
      className="aria-disabled:pointer-events-none aria-disabled:opacity-50"
      aria-disabled={locked}
      onClick={() => {
        if (!locked) onClick();
      }}
    >
      {children}
    </Button>
  );
}

let revealing = 0;
/**
 * 切换视图后，把焦点移到新内容。它的开头被滚出窗口时滚回来。
 * 保存完成也会切换视图，那时用户可能已经在对话栏里输入，不移动。
 */
export function reveal(
  container: RefObject<HTMLElement | null>,
  variantId?: string,
) {
  cancelAnimationFrame(revealing);
  if (fillingOutside(container.current)) return;
  revealing = requestAnimationFrame(() => {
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

/** 聚焦已经显示的控件。取消还没执行的 reveal，免得它随后把焦点抢走。 */
export function focusOn(target: HTMLElement | null | undefined) {
  cancelAnimationFrame(revealing);
  target?.focus();
}

/**
 * 保存或读取完成后能不能移动焦点。焦点已经丢失、停在外层容器上或还在 area 里时才移动；
 * 在别处说明用户已经开始下一步，不打断。正在关闭的对话框马上卸载，里面的焦点算已经丢失。
 */
export function canMoveFocus(area: HTMLElement | null) {
  const active = document.activeElement;
  return (
    !active ||
    active.contains(area) ||
    !!area?.contains(active) ||
    !!active.closest('[role="dialog"][data-state="closed"]')
  );
}

/** 为真时，表单里的字段错误由 role=alert 播报。取值来自 useErrorFocus。 */
export const AnnounceErrors = createContext(false);

/**
 * 错误显示出来、表单恢复可用之后，把焦点移到出错的字段；没有对应字段时移到错误说明。
 * 由错误本身触发，不能只等一帧：平台返回得快时，那一帧常早于错误的渲染。
 * 焦点已经在另一张表单或对话栏的输入框里时不移动，否则接着输入的内容会进到出错的字段，按回车就存下去了。
 * 选“保存后离开”（leaving）时，焦点可能是对话框放回另一张表单的，仍要移动。
 * 没有移动焦点时返回 true，错误要播报；移到字段后，读屏会随字段读出错误，不再播报一次。
 */
export function useErrorFocus(
  form: RefObject<HTMLElement | null>,
  error: ProductError | undefined,
  busy: boolean,
  leaving?: RefObject<boolean>,
) {
  const [unfocused, setUnfocused] = useState<ProductError>();
  useEffect(() => {
    if (!error || busy) return;
    const other = document.activeElement?.closest("form");
    const elsewhere =
      (other && other !== form.current) || fillingOutside(form.current);
    if (elsewhere && !leaving?.current) return setUnfocused(error);
    const find = (selector: string) =>
      form.current?.querySelector<HTMLElement>(selector);
    const target =
      find(`[data-field="${error.field}"] [aria-invalid="true"]`) ??
      find('[role="alert"][tabindex]') ??
      find('[aria-invalid="true"]');
    // 焦点本来就在这个字段上，读屏不会重新读它。
    if (target === document.activeElement) setUnfocused(error);
    focusOn(target);
  }, [error, busy]);
  return !!error && error === unfocused;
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
  const leaving = useRef(false);
  const dirty = useDraftChanged(draft);
  const announce = useErrorFocus(ref, error, busy, leaving);
  function set(fields: Partial<T>) {
    setDraft((current) => ({ ...current, ...fields }));
    setError(undefined);
  }
  function fail(problem: ProductError) {
    setError(problem);
    return false;
  }
  async function save(leave = false) {
    if (busy) return false;
    leaving.current = leave;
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
  // 选“放弃并离开”后，另一张卡片里的表单还在页面上，它的输入也要清掉。
  useUnsavedChanges({
    dirty,
    busy,
    save: () => save(true),
    discard: () => set(initial),
  });
  return {
    ref,
    draft,
    set,
    busy,
    error,
    announce,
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
    "ref" | "busy" | "error" | "announce" | "save"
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
          <AnnounceErrors.Provider value={form.announce}>
            <fieldset disabled={busy} className="grid min-w-0 gap-4">
              {children}
            </fieldset>
          </AnnounceErrors.Provider>
          {error && !fields.includes(error.field ?? "") && (
            <p
              role="alert"
              tabIndex={-1}
              className="rounded-md bg-destructive/10 p-3"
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
/** 字段外壳。说明和错误都在字段下方，并关联给读屏。name 与平台返回的出错字段一致。 */
export function Field({
  name,
  label,
  hint,
  error,
  children,
}: {
  name?: string;
  label: string;
  hint?: string;
  error?: ReactNode;
  children: (props: ControlProps) => ReactNode;
}) {
  const id = useId();
  // 没有 name 的字段不属于表单本身，它的错误与这次保存无关。
  const announce = useContext(AnnounceErrors) && !!name;
  return (
    <div data-field={name} className="grid min-w-0 content-start gap-1.5">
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
          // 换成新节点，读屏才会播报。
          key={announce ? "alert" : "text"}
          role={announce ? "alert" : undefined}
          id={id + "-error"}
          className="flex flex-wrap items-center gap-2 text-destructive wrap-anywhere"
        >
          {error}
        </div>
      )}
      {hint && (
        <p
          id={id + "-hint"}
          className="text-xs leading-5 text-muted-foreground wrap-anywhere"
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
