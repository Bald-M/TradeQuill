import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { useGuardedNavigation } from "@/components/ui/unsaved-changes";
import { localDateValue } from "@/lib/business";
import {
  lookupCode,
  productError,
  type Candidate,
  type CodeInput,
  type Lookup,
  type OwnerKind,
  type Owners,
  type ProductError,
} from "@/lib/product-archive";
import { PickField } from "../rates/controls";
import { CodeForm } from "./CodeForm";
import {
  blankCode,
  CodeFields,
  codeFields,
  codeNames,
  DayField,
  invalidDay,
  missingCode,
  ownerNames,
  ownersOf,
  toCode,
} from "./CodeFields";
import { codeText, focusError, reveal, specText } from "./common";

type Answer = Lookup & { code: CodeInput; on: string };

function Candidates({
  answer,
  pick,
}: {
  answer: Answer;
  pick: (candidate: Candidate) => void;
}) {
  return (
    <>
      <p role="status">
        {answer.on} 没有映射。下面的子款只供核对，不会自动关联。
      </p>
      <ul className="grid min-w-0 gap-3">
        {answer.candidates.map((candidate) => (
          <li
            key={candidate.variantId}
            className="flex flex-wrap items-start justify-between gap-3 rounded-lg border p-3"
          >
            <div className="grid min-w-0 flex-1 basis-64 gap-1 leading-6 wrap-anywhere">
              <span>
                <strong className="font-medium">
                  {candidate.styleCode} / {candidate.variantCode}
                </strong>{" "}
                · {candidate.styleName} · {specText(candidate.attributes)}
              </span>
              <ul className="list-disc pl-5 text-muted-foreground">
                {candidate.reasons.map(({ code, text }) => (
                  <li key={code}>{text}</li>
                ))}
              </ul>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-label={"选择此子款 " + candidate.variantCode}
              onClick={() => pick(candidate)}
            >
              选择此子款
            </Button>
          </li>
        ))}
      </ul>
    </>
  );
}

/** 按日期查一个编码当时对应的子款。查不到时列出可核对的子款和依据，由人选定。 */
export function CodeLookup({
  owners,
  open,
  openOwners,
}: {
  owners: Owners;
  open: (styleId: string, opening?: string) => void;
  openOwners: () => void;
}) {
  const [kind, setKind] = useState<OwnerKind>("store");
  const [text, setText] = useState(blankCode);
  const [on, setOn] = useState(() => localDateValue());
  const [answer, setAnswer] = useState<Answer>();
  const [picked, setPicked] = useState<Candidate>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ProductError>();
  const seq = useRef(0);
  const form = useRef<HTMLFormElement>(null);
  const container = useRef<HTMLElement>(null);
  const result = useRef<HTMLDivElement>(null);
  const guard = useGuardedNavigation();

  // 窗口较矮时结果在表单下方看不到，查到后和从关联表单返回时都滚到它。
  useEffect(() => {
    if (answer && !picked) result.current?.scrollIntoView({ block: "nearest" });
  }, [answer, picked]);

  // 问题一改，旧答案和还没返回的答案都不再适用。
  function reset() {
    seq.current++;
    setBusy(false);
    setAnswer(undefined);
    setError(undefined);
  }
  function fail(problem: ProductError) {
    setError(problem);
    focusError(form.current);
  }
  async function ask() {
    if (busy) return;
    reset();
    const problem = missingCode(kind, text) ?? invalidDay("on", on);
    if (problem) return fail(problem);
    const request = seq.current;
    const code = toCode(kind, text);
    setBusy(true);
    try {
      const found = await lookupCode(code, on);
      if (request === seq.current) setAnswer({ ...found, code, on });
    } catch (e) {
      if (request === seq.current) fail(productError(e, "查询失败，请重试。"));
    } finally {
      if (request === seq.current) setBusy(false);
    }
  }
  function pick(candidate: Candidate) {
    setPicked(candidate);
    reveal(container);
  }
  function unpick() {
    setPicked(undefined);
    requestAnimationFrame(() =>
      container.current?.focus({ preventScroll: true }),
    );
  }
  const errorOf = (field: string) =>
    error?.field === field ? error.message : undefined;
  const row = answer?.resolved;
  return (
    <section
      ref={container}
      tabIndex={-1}
      aria-label="编码查询"
      className="grid min-w-0 gap-4 outline-none"
    >
      {picked && answer ? (
        <CodeForm
          variantId={picked.variantId}
          target={
            picked.styleCode +
            " / " +
            picked.variantCode +
            "（" +
            specText(picked.attributes) +
            "）"
          }
          code={answer.code}
          from={answer.on}
          owners={owners}
          back={{ label: "返回查询结果", go: () => guard(unpick) }}
          open={(styleId) => guard(() => open(styleId))}
          openOwners={openOwners}
          saved={async () => {
            open(picked.styleId, "已保存关联。");
            return true;
          }}
        />
      ) : (
        <>
          <form
            ref={form}
            noValidate
            className="grid min-w-0 gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              void ask();
            }}
          >
            <p className="leading-6 text-muted-foreground">
              查一个编码在某一天对应哪个子款。只按同一店铺或同一厂家的完整编码匹配。
              {!ownersOf(owners, kind).length &&
                `还没有${ownerNames[kind]}，请先在「店铺与厂家」中添加。`}
            </p>
            <div className="grid gap-4 sm:grid-cols-2">
              <PickField
                label="编码类型"
                value={kind}
                change={(value) => {
                  reset();
                  setKind(value as OwnerKind);
                }}
                options={(["store", "factory"] as const).map((value) => ({
                  value,
                  label: codeNames[value],
                }))}
              />
              <DayField
                label="日期"
                value={on}
                change={(value) => {
                  reset();
                  setOn(value);
                }}
                error={errorOf("on")}
              />
              <CodeFields
                kind={kind}
                owners={owners}
                text={text}
                set={(fields) => {
                  reset();
                  setText((current) => ({ ...current, ...fields }));
                }}
                errorOf={errorOf}
              />
            </div>
            {error &&
              ![...codeFields(kind), "on"].includes(error.field ?? "") && (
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
              {busy ? "正在查询…" : "查询"}
            </Button>
          </form>
          {answer && (
            <Card ref={result} className="min-w-0">
              <CardContent className="grid min-w-0 gap-3">
                <h2 className="text-base font-medium">查询结果</h2>
                {row ? (
                  <>
                    <p role="status">
                      {`${answer.on} 对应 ${row.styleCode} / ${row.variantCode}。`}
                    </p>
                    <p className="leading-6 text-muted-foreground wrap-anywhere">
                      {row.code.ownerName} · {codeText(row.code)}，
                      {row.effectiveTo
                        ? `${row.effectiveFrom} 至 ${row.effectiveTo}（不含结束日）`
                        : row.effectiveFrom + " 起"}
                      。来源：{row.source}。映射编号 {row.id}
                    </p>
                    <Button
                      type="button"
                      variant="outline"
                      className="justify-self-start"
                      onClick={() => open(row.styleId)}
                    >
                      打开款式
                    </Button>
                  </>
                ) : answer.candidates.length ? (
                  <Candidates answer={answer} pick={pick} />
                ) : (
                  <p role="status">
                    {answer.on}{" "}
                    没有映射，也没有可参考的子款。请在「商品」中打开对应子款后关联。
                  </p>
                )}
              </CardContent>
            </Card>
          )}
        </>
      )}
    </section>
  );
}
