import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  useGuardedNavigation,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import { errorText, stageLabels } from "@/lib/amazon-ops";
import {
  getFirstBatch,
  previewFirstBatch,
  saveFirstBatch,
  type FirstBatch,
  type FirstBatchDetail,
  type FirstBatchTarget,
} from "@/lib/first-batch";
import { DefaultRulesButton } from "../Shortlist";
import {
  PlanForm,
  emptyDraft,
  readDraft,
  refilled,
  type Draft,
} from "./PlanForm";
import { PlanResult } from "./PlanResult";
import { units } from "./format";

const sameDraft = (a: Draft, b: Draft) =>
  JSON.stringify(a) === JSON.stringify(b);

export function PlanDetail({
  entry,
  reportTitle,
  onBack,
  onRetry,
}: {
  entry: FirstBatchTarget;
  /** 从报告直接打开时沿用报告品名，候选原名可能只有英文。 */
  reportTitle: string | null;
  onBack: () => void;
  /** 点「重试」时先调用：按钮随提示移除，焦点要交给整个视图。 */
  onRetry: () => void;
}) {
  const { candidateId } = entry;
  const [detail, setDetail] = useState<FirstBatchDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [draft, setDraft] = useState(emptyDraft);
  const [typing, setTyping] = useState("");
  const [savedDraft, setSavedDraft] = useState(emptyDraft);
  const [shown, setShown] = useState<{
    result: FirstBatch;
    /** 得出这份结果的输入；读回来的已存方案没有，按已保存的表单比较。 */
    draft: Draft | null;
  } | null>(null);
  const [busy, setBusy] = useState<"" | "preview" | "save">("");
  const [attempts, setAttempts] = useState(0);
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const [rulesNotice, setRulesNotice] = useState("");
  const rulesTip = useRef<HTMLParagraphElement>(null);
  const form = useRef<HTMLFormElement>(null);
  // 读取、试算和保存共用一个序号，只有最后一次操作的结果才显示。
  const request = useRef(0);
  const guard = useGuardedNavigation();

  const load = useCallback(async () => {
    const current = ++request.current;
    setBusy("");
    setLoading(true);
    setLoadError("");
    setNotice("");
    setProblem("");
    try {
      const next = await getFirstBatch(candidateId);
      if (current !== request.current) return false;
      setDetail(next);
      setShown(next.latest && { result: next.latest, draft: null });
      return true;
    } catch (error) {
      if (current === request.current) setLoadError(errorText(error));
      return false;
    } finally {
      if (current === request.current) setLoading(false);
    }
  }, [candidateId]);

  useEffect(() => {
    void load();
    return () => {
      request.current++;
    };
  }, [load]);

  // 「确认载入」已经移除，焦点交给提示。用户移到了别的控件时不动。
  useEffect(() => {
    if (rulesNotice && document.activeElement?.contains(rulesTip.current))
      rulesTip.current?.focus();
  }, [rulesNotice]);

  const { options, errors } = readDraft(draft);
  const { title, asin, taskTitle, stage } = detail?.entry ?? entry;
  // 产品已定款或任务已结束：只看最后保存的方案，不再出现表单。
  const closedReason = detail?.closedReason ?? null;
  // 平台不返回上次保存的表单，留空的项会悄悄变回默认值，所以列出还没有填回的人工值，直到重新保存。
  const manual = sameDraft(savedDraft, emptyDraft)
    ? (detail?.latest?.inputs.filter(({ origin }) => origin === "manual") ?? [])
    : [];
  const unfilled = (next: Draft, control: string) =>
    manual.filter(
      (input) =>
        !refilled(input, next, control, {
          defaults: detail?.defaults.sales ?? null,
          tried: !!shown?.draft?.sales,
        }),
    );
  const pending = unfilled(draft, typing);
  useEffect(() => {
    if (attempts)
      form.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
  }, [attempts]);

  async function run(kind: "preview" | "save") {
    // 保存不用等试算，平台保存时会重新计算。
    if (busy === "save" || busy === kind) return false;
    setAttempts((count) => count + 1);
    // 按回车提交时焦点还在输入框里，填的也算定了。
    setTyping("");
    setRulesNotice("");
    setNotice("");
    setProblem("");
    if (Object.keys(errors).length) return false;
    const current = ++request.current;
    setLoading(false);
    setBusy(kind);
    try {
      const result = await (
        kind === "save" ? saveFirstBatch : previewFirstBatch
      )(candidateId, options);
      if (current !== request.current) return false;
      setLoadError("");
      setShown({ result, draft });
      if (kind === "save") {
        setSavedDraft(draft);
        setDetail((previous) => previous && { ...previous, latest: result });
      }
      setNotice(
        `${kind === "save" ? "方案已保存" : "试算完成"}，${result.finalizable ? "可定款" : "不可定款"}。结果在下方${kind === "save" ? "" : "，尚未保存"}。`,
      );
      return true;
    } catch (error) {
      if (current === request.current)
        setProblem(
          kind === "save"
            ? `保存失败：${errorText(error).replace(/。$/, "")}。输入已保留。`
            : `试算失败：${errorText(error)}`,
        );
      return false;
    } finally {
      if (current === request.current) setBusy("");
    }
  }

  useUnsavedChanges({
    dirty: !closedReason && !sameDraft(draft, savedDraft),
    busy: busy === "save",
    save: () => run("save"),
    discard: () => {
      setDraft(savedDraft);
      setNotice("");
      setProblem("");
    },
  });

  return (
    <div className="grid min-w-0 gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 leading-6">
          <h2 className="text-lg font-semibold wrap-anywhere">
            {reportTitle ?? title ?? asin}
          </h2>
          <p className="text-muted-foreground wrap-anywhere">
            {asin} · {taskTitle} · {stageLabels[stage]}
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="outline" onClick={onBack}>
            返回列表
          </Button>
          {detail && (
            <Button
              variant="outline"
              aria-disabled={loading}
              onClick={() => {
                if (!loading)
                  guard(() => {
                    setRulesNotice("");
                    void load();
                  });
              }}
            >
              <RefreshCw
                aria-hidden="true"
                className={loading ? "animate-spin" : ""}
              />
              刷新
            </Button>
          )}
        </div>
      </div>

      {!detail ? (
        loadError ? (
          <div
            role="alert"
            className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4"
          >
            <p>读取首批方案失败：{loadError}</p>
            <Button
              variant="outline"
              onClick={() => {
                onRetry();
                void load();
              }}
            >
              重试
            </Button>
          </div>
        ) : (
          <p role="status" className="text-muted-foreground">
            正在读取首批方案…
          </p>
        )
      ) : (
        <>
          {loadError && (
            <p role="alert" className="text-destructive">
              刷新失败：{loadError.replace(/。$/, "")}。
              {shown && !shown.result.calculationId
                ? "下面仍是刷新前的试算结果，尚未保存。"
                : "下面是上次读取的内容。"}
            </p>
          )}
          {rulesNotice && (
            <p
              ref={rulesTip}
              role="status"
              tabIndex={-1}
              className="outline-none"
            >
              {rulesNotice}
            </p>
          )}
          {closedReason ? null : detail.missing.length > 0 ? (
            <Missing
              detail={detail}
              canLoad={detail.canLoadRules && !rulesNotice}
              onMessage={setRulesNotice}
              onLoaded={load}
            />
          ) : (
            <>
              {manual.length > 0 && (
                <div
                  role="group"
                  aria-label="上次人工填写的值"
                  className="rounded-lg bg-warning px-3 py-2 leading-6 text-warning-foreground"
                >
                  <p>
                    {pending.length
                      ? "上次保存时人工填写的这些值还没有填回。要沿用请重新填写，留空的项按默认值计算。"
                      : "上次保存时人工填写的值都已重新填写。"}
                  </p>
                  {/* 填好的项只隐藏，仍占位置，正在填的输入框才不会跳。 */}
                  <ul className="flex flex-wrap gap-x-6">
                    {manual.map((input) => (
                      <li
                        key={input.label}
                        style={{
                          visibility: pending.includes(input)
                            ? undefined
                            : "hidden",
                        }}
                      >
                        {input.label} {input.value} {input.unit}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <PlanForm
                form={form}
                draft={draft}
                defaults={detail.defaults}
                pending={pending.length}
                errors={attempts ? errors : {}}
                busy={busy}
                notice={notice}
                problem={problem}
                onChange={setDraft}
                onTyping={setTyping}
                onTry={() => void run("preview")}
                onSave={() => void run("save")}
              />
            </>
          )}
          {shown ? (
            <PlanResult
              result={shown.result}
              closedReason={closedReason}
              outdated={
                !closedReason && !sameDraft(shown.draft ?? savedDraft, draft)
              }
              onFill={
                // 资料不全时没有表单可填。
                detail.missing.length > 0
                  ? null
                  : (count) => {
                      const next = { ...draft, orderUnits: String(count) };
                      setDraft(next);
                      // 已存方案的件数是按上次的人工值算的，要和那些值一起用。
                      const incomplete =
                        shown.result === detail.latest &&
                        unfilled(next, "").length > 0;
                      setNotice(
                        incomplete
                          ? `已填入 ${units(count)}。这个件数是按上次人工填写的值算出的，请先填回表单上方列出的值，再试算。`
                          : `已填入 ${units(count)}，请重新试算。`,
                      );
                      form.current
                        ?.querySelector<HTMLElement>("[data-try]")
                        ?.focus();
                    }
              }
            />
          ) : (
            (closedReason || detail.missing.length === 0) && (
              <p className="rounded-md border border-dashed p-6 leading-6 text-muted-foreground">
                {closedReason
                  ? `${closedReason}没有保存过首批方案。`
                  : "还没有保存过方案。点「试算」查看分几批发、走哪个渠道、最多占用多少资金，满意后再保存。"}
              </p>
            )
          )}
        </>
      )}
    </div>
  );
}

function Missing({
  detail,
  canLoad,
  onMessage,
  onLoaded,
}: {
  detail: FirstBatchDetail;
  canLoad: boolean;
  onMessage: (message: string) => void;
  onLoaded: () => Promise<boolean>;
}) {
  return (
    <div className="space-y-3 rounded-md border border-dashed p-6 leading-6">
      <p className="font-medium">资料不全，暂时不能测算首批方案</p>
      <ul className="list-disc pl-5">
        {detail.missing.map((reason) => (
          <li key={reason}>{reason}</li>
        ))}
      </ul>
      <p className="text-muted-foreground">
        商品尺寸、重量、售价和采购价由 Agent
        在「任务看板」的选品任务里提交证据；渠道报价和 FBA
        费率在「物流费率库」录入并确认；装箱、渠道方案和补货参数由负责人在参数表维护，应用内暂无编辑页面。补齐后点「刷新」。
      </p>
      {canLoad && (
        <DefaultRulesButton
          label="载入默认参数"
          onMessage={onMessage}
          onLoaded={onLoaded}
        />
      )}
    </div>
  );
}
