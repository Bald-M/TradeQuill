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
  type FirstBatchEntry,
} from "@/lib/first-batch";
import { DefaultRulesButton } from "../Shortlist";
import { PlanForm, emptyDraft, readDraft, type Draft } from "./PlanForm";
import { PlanResult } from "./PlanResult";
import { units } from "./format";

const sameDraft = (a: Draft, b: Draft) =>
  JSON.stringify(a) === JSON.stringify(b);

export function PlanDetail({
  entry,
  onBack,
}: {
  entry: FirstBatchEntry;
  onBack: () => void;
}) {
  const { candidateId } = entry;
  const [detail, setDetail] = useState<FirstBatchDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [draft, setDraft] = useState(emptyDraft);
  const [savedDraft, setSavedDraft] = useState(emptyDraft);
  const [shown, setShown] = useState<{
    result: FirstBatch;
    /** 得出这份结果的输入；重新打开的已存方案没有。 */
    draft: Draft | null;
  } | null>(null);
  const [busy, setBusy] = useState<"" | "preview" | "save">("");
  const [attempts, setAttempts] = useState(0);
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const form = useRef<HTMLFormElement>(null);
  const request = useRef(0);
  const guard = useGuardedNavigation();

  const load = useCallback(async () => {
    const current = ++request.current;
    setLoading(true);
    setLoadError("");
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

  const { options, errors } = readDraft(draft);
  // 平台不返回上次保存的表单，空表单会让人工填写的项悄悄变回默认值，所以要提示。
  const forgotten = sameDraft(draft, emptyDraft)
    ? (detail?.latest?.inputs.filter(({ origin }) => origin === "manual") ?? [])
    : [];
  useEffect(() => {
    if (attempts)
      form.current
        ?.querySelector<HTMLElement>('[aria-invalid="true"]')
        ?.focus();
  }, [attempts]);

  async function run(kind: "preview" | "save") {
    if (busy) return false;
    setAttempts((count) => count + 1);
    setNotice("");
    setProblem("");
    if (Object.keys(errors).length) return false;
    setBusy(kind);
    try {
      const result = await (
        kind === "save" ? saveFirstBatch : previewFirstBatch
      )(candidateId, options);
      setShown({ result, draft });
      if (kind === "save") {
        setSavedDraft(draft);
        setDetail((current) => current && { ...current, latest: result });
      }
      setNotice(
        `${kind === "save" ? "方案已保存" : "试算完成"}，${result.finalizable ? "可定款" : "不可定款"}。结果在下方${kind === "save" ? "" : "，尚未保存"}。`,
      );
      return true;
    } catch (error) {
      setProblem(
        kind === "save"
          ? `保存失败：${errorText(error).replace(/。$/, "")}。输入已保留。`
          : `试算失败：${errorText(error)}`,
      );
      return false;
    } finally {
      setBusy("");
    }
  }

  useUnsavedChanges({
    dirty: !sameDraft(draft, savedDraft),
    busy: busy === "save",
    save: () => run("save"),
    discard: () => setDraft(savedDraft),
  });

  return (
    <div className="grid min-w-0 gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 leading-6">
          <h2 className="text-lg font-semibold wrap-anywhere">
            {entry.title ?? entry.asin}
          </h2>
          <p className="text-muted-foreground wrap-anywhere">
            {entry.asin} · {entry.taskTitle} · {stageLabels[entry.stage]}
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
                if (!loading) guard(() => void load());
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
            <Button variant="outline" onClick={() => void load()}>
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
              刷新失败：{loadError.replace(/。$/, "")}。下面是上次读取的内容。
            </p>
          )}
          {detail.missing.length > 0 ? (
            <Missing detail={detail} onLoaded={load} />
          ) : (
            <>
              {forgotten.length > 0 && (
                <p className="rounded-lg bg-warning px-3 py-2 leading-6 text-warning-foreground">
                  上次保存时人工填写了
                  {forgotten
                    .map(
                      ({ label, value, unit }) => `${label} ${value} ${unit}`,
                    )
                    .join("、")}
                  。表单不会带回这些值，要沿用请重新填写，否则按默认值计算。
                </p>
              )}
              <PlanForm
                form={form}
                draft={draft}
                defaults={detail.defaults}
                errors={attempts ? errors : {}}
                busy={busy}
                notice={notice}
                problem={problem}
                onChange={setDraft}
                onTry={() => void run("preview")}
                onSave={() => void run("save")}
              />
            </>
          )}
          {shown ? (
            <PlanResult
              result={shown.result}
              outdated={shown.draft !== null && !sameDraft(shown.draft, draft)}
              onFill={
                // 资料不全时没有表单可填。
                detail.missing.length > 0
                  ? null
                  : (count) => {
                      setDraft({ ...draft, orderUnits: String(count) });
                      setNotice(`已填入 ${units(count)}，请重新试算。`);
                      form.current
                        ?.querySelector<HTMLElement>("[data-try]")
                        ?.focus();
                    }
              }
            />
          ) : (
            detail.missing.length === 0 && (
              <p className="rounded-md border border-dashed p-6 leading-6 text-muted-foreground">
                还没有保存过方案。点「试算」查看分几批发、走哪个渠道、最多占用多少资金，满意后再保存。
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
  onLoaded,
}: {
  detail: FirstBatchDetail;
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
      {detail.canLoadRules && (
        <DefaultRulesButton label="载入默认参数" onLoaded={onLoaded} />
      )}
    </div>
  );
}
