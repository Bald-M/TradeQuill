import { useCallback, useEffect, useId, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { SelectField, type SelectOption } from "@/components/ui/select";
import { useGuardedNavigation } from "@/components/ui/unsaved-changes";
import {
  actorLabel,
  errorText,
  listBoard,
  stageLabels,
  type BoardCard,
  type Stage,
} from "@/lib/amazon-ops";
import {
  getReport,
  getReportOverview,
  REPORT_STAGES,
  type CandidateReports,
  type ReportOverview,
  type ReportView,
} from "@/lib/amazon-reports";
import { localDateValue } from "@/lib/business";
import type { ChatContext } from "@/lib/chat";
import { fillingOutside } from "@/lib/focus";
import type { FirstBatchTarget } from "@/lib/first-batch";
import type { ShortlistPreset } from "./Shortlist";
import { shortTime, type Focus } from "./shortlist/common";
import { Provenance } from "./shortlist/Provenance";
import {
  EditButton,
  originLabels,
  seasonLabels,
  verdictLabels,
  type Editor,
} from "./reports/common";
import { GateStrip } from "./reports/GateStrip";
import { GenerateForm } from "./reports/GenerateForm";
import { Reviews, VerdictPanel } from "./reports/ReviewPanel";
import { ScoreCard } from "./reports/ScoreCard";
import { Sections } from "./reports/Sections";
import { VersionDiff } from "./reports/VersionDiff";
import { HandoffPanel, Vetting } from "./reports/Vetting";

/** 还能生成新版本的阶段；砍掉和定款之后不再变化。 */
const OPEN_STAGES: readonly Stage[] = [
  "reviewing",
  "kept",
  "undecided",
  "vetting",
];

const candidateTasks = async () =>
  (await listBoard()).filter((card) => card.candidates > 0);

type Tasks =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | { kind: "ready"; tasks: BoardCard[] };

/** 为 null 的部分由平台返回的内容决定：第一个有报告的候选、它的最新版。 */
interface Selection {
  taskId: string;
  candidateId: string | null;
  reportId: string | null;
}

interface Loaded {
  overview: ReportOverview;
  candidateId: string | null;
  report: ReportView | null;
}

const pickTask = (tasks: BoardCard[], wanted?: string) =>
  tasks.find((task) => task.id === wanted) ??
  tasks.find((task) => REPORT_STAGES.includes(task.status)) ??
  tasks[0];

const pickCandidate = (list: CandidateReports[], wanted: string | null) =>
  list.find((item) => item.candidateId === wanted) ??
  list.find((item) => item.versions.length > 0) ??
  list.find((item) => !item.excluded) ??
  list[0];

export function Reports({
  initialTaskId,
  onSelect,
  onOpenShortlist,
  onOpenFirstBatch,
}: {
  /** 从任务看板打开时指定的任务。 */
  initialTaskId?: string;
  /** 正在看的任务和产品，供对话栏提示附带。 */
  onSelect?: (context: ChatContext) => void;
  onOpenShortlist: (preset: ShortlistPreset) => void;
  onOpenFirstBatch: (target: FirstBatchTarget) => void;
}) {
  const [tasks, setTasks] = useState<Tasks>({ kind: "loading" });
  const [selection, setSelection] = useState<Selection | null>(null);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");
  /** 写入成功之后还没有重新读到，刷新失败时要说明不用再提交一次。 */
  const [unread, setUnread] = useState(false);
  const [message, setMessage] = useState("");
  const request = useRef(0);
  /** 最近一次读取的选择。选「保存后离开」时刷新在保存之后才执行，点击时的 selection 可能是旧版。 */
  const latest = useRef<Selection | null>(null);
  const guard = useGuardedNavigation();

  const load = useCallback(
    async (
      target: Selection,
      { refreshTasks = false, saved = false } = {},
    ): Promise<boolean> => {
      const current = ++request.current;
      latest.current = target;
      setSelection(target);
      setLoading(true);
      setLoadError("");
      if (saved) setUnread(true);
      try {
        let wanted = target;
        if (refreshTasks) {
          const board = await candidateTasks();
          if (current !== request.current) return false;
          setTasks({ kind: "ready", tasks: board });
          const task = pickTask(board, target.taskId);
          if (!task) {
            setSelection(null);
            return false;
          }
          if (task.id !== target.taskId) {
            wanted = { taskId: task.id, candidateId: null, reportId: null };
            latest.current = wanted;
            setSelection(wanted);
          }
        }
        const overview = await getReportOverview(wanted.taskId);
        const candidate = pickCandidate(
          overview.candidates,
          wanted.candidateId,
        );
        const version =
          candidate?.versions.find((item) => item.id === wanted.reportId) ??
          candidate?.versions[0];
        const report = version ? await getReport(version.id) : null;
        if (current !== request.current) return false;
        setUnread(false);
        setLoaded({
          overview,
          candidateId: candidate?.candidateId ?? null,
          report,
        });
        // 阶段会随结论变化，任务列表不重读也要跟上。
        const { id, stage } = overview.task;
        setTasks((list) =>
          list.kind === "ready"
            ? {
                kind: "ready",
                tasks: list.tasks.map((task) =>
                  task.id === id ? { ...task, status: stage } : task,
                ),
              }
            : list,
        );
        return true;
      } catch (error) {
        if (current === request.current) setLoadError(errorText(error));
        return false;
      } finally {
        if (current === request.current) setLoading(false);
      }
    },
    [],
  );

  const loadTasks = useCallback(async () => {
    setTasks({ kind: "loading" });
    try {
      const board = await candidateTasks();
      setTasks({ kind: "ready", tasks: board });
      const task = pickTask(board, initialTaskId);
      if (task)
        void load({ taskId: task.id, candidateId: null, reportId: null });
    } catch (error) {
      setTasks({ kind: "failed", message: errorText(error) });
    }
  }, [initialTaskId, load]);

  useEffect(() => {
    void loadTasks();
    return () => {
      request.current++;
    };
  }, [loadTasks]);

  // 出处弹窗关闭后，焦点回到点开它的数字。
  const [focus, setFocus] = useState<Focus | null>(null);
  const focusOpener = useRef<HTMLElement | null>(null);
  const openFocus = useCallback((next: Focus) => {
    focusOpener.current = document.activeElement as HTMLElement | null;
    setFocus(next);
  }, []);
  useEffect(() => {
    if (!focus) focusOpener.current?.focus();
  }, [focus]);

  const [form, setForm] = useState("");
  const formOpener = useRef<HTMLElement | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const restoreFocus = useRef(false);
  // 写入或换到最新版之后，原来的按钮可能已经不在，这时把焦点放到报告标题。
  useEffect(() => {
    if (!restoreFocus.current) return;
    restoreFocus.current = false;
    if (document.activeElement === document.body) heading.current?.focus();
  }, [loaded]);
  const staleNote = useRef<HTMLParagraphElement>(null);
  // 写入后没有读到新内容时，说明在页面顶部，把焦点带过去，免得以为没有保存。
  // 用户已经在别处输入时不移动，说明照常播报。
  useEffect(() => {
    if (!loadError || !restoreFocus.current || !staleNote.current) return;
    restoreFocus.current = false;
    if (!fillingOutside()) staleNote.current.focus();
  }, [loadError]);

  // 旧内容只在与当前选择一致时显示，避免把上一个产品的数字当成这一个的。
  const overview =
    loaded && loaded.overview.task.id === selection?.taskId
      ? loaded.overview
      : null;
  const candidate =
    overview?.candidates.find(
      (item) =>
        item.candidateId === (selection?.candidateId ?? loaded?.candidateId),
    ) ?? null;
  const reportId = selection?.reportId ?? candidate?.versions[0]?.id ?? null;
  const task =
    tasks.kind === "ready"
      ? tasks.tasks.find((item) => item.id === selection?.taskId)
      : undefined;
  const { id: taskId, title: taskTitle } = task ?? {};
  const { candidateId = null, asin = null, title = null } = candidate ?? {};
  useEffect(() => {
    if (taskId && taskTitle)
      onSelect?.({
        taskId,
        taskTitle,
        candidateId,
        candidateAsin: asin,
        candidateTitle: title,
      });
  }, [taskId, taskTitle, candidateId, asin, title, onSelect]);
  const report =
    loaded?.report?.version.id === reportId ? loaded!.report : null;
  const readOnly = loading || !!loadError;

  const select = (next: Selection, focusReport = false) =>
    guard(() => {
      setMessage("");
      setForm("");
      restoreFocus.current = focusReport;
      void load(next);
    });
  const editor: Editor = {
    form,
    readOnly,
    open: (next, opener) => {
      if (next === form) return;
      guard(() => {
        formOpener.current = opener;
        setMessage("");
        setForm(next);
      });
    },
    close: () => {
      setForm("");
      const opener = formOpener.current;
      // 保存较慢时，用户可能已经在对话栏里输入，不抢焦点。
      if (!fillingOutside(opener?.closest("section"))) opener?.focus();
    },
    saved: (nextReportId) => {
      editor.close();
      restoreFocus.current = true;
      return load(
        {
          taskId: selection!.taskId,
          candidateId: candidate!.candidateId,
          reportId: nextReportId ?? reportId,
        },
        // 生成新版本另有自己的说明，内容相同时什么也没有保存。
        { saved: !nextReportId },
      );
    },
    reload: () =>
      load({
        taskId: selection!.taskId,
        candidateId: candidate!.candidateId,
        reportId,
      }),
  };

  if (tasks.kind === "loading")
    return (
      <p role="status" className="text-sm text-muted-foreground">
        正在读取选品任务…
      </p>
    );
  if (tasks.kind === "failed")
    return (
      <Failure
        text={`读取选品任务失败：${tasks.message}`}
        onRetry={() => void loadTasks()}
      />
    );
  if (!selection)
    return (
      <div className="space-y-3 rounded-md border border-dashed p-6 text-sm leading-6">
        <p className="text-muted-foreground">
          还没有带候选产品的选品任务。在任务看板新建任务，Agent
          提交候选产品并推进到「待评审」后，平台为未被风险规则排除的候选产品生成报告。
        </p>
        <Button variant="outline" onClick={() => void loadTasks()}>
          刷新
        </Button>
      </div>
    );

  const reviewing = !!overview && OPEN_STAGES.includes(overview.task.stage);
  const canGenerate =
    reviewing &&
    !!candidate &&
    !candidate.excluded &&
    !candidate.finalized &&
    overview.task.hold === null;
  const excluded =
    reviewing && candidate?.excluded && !candidate.finalized
      ? exclusionText(overview, candidate)
      : null;

  return (
    <div id="selection-report" className="space-y-5">
      <Selectors
        tasks={tasks.tasks}
        selection={selection}
        overview={overview}
        candidate={candidate}
        reportId={reportId}
        loading={loading}
        onSelect={select}
        onRefresh={() =>
          guard(() => {
            setMessage("");
            setForm("");
            void load(latest.current ?? selection, { refreshTasks: true });
          })
        }
      />
      {loading && report && (
        <p role="status" className="text-sm text-muted-foreground">
          正在刷新，下面是上次读取的内容。
        </p>
      )}
      {loadError && report && (
        <p
          ref={staleNote}
          tabIndex={-1}
          role="alert"
          className="rounded-sm text-sm text-destructive outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          {unread
            ? "已保存，但刷新失败。点「刷新」重新读取，不用再次提交。"
            : `刷新失败：${loadError.replace(/。$/, "")}。`}
          下面是上次读取的内容。
        </p>
      )}
      {message && !loading && (
        <p role="status" className="text-sm">
          {message}
        </p>
      )}
      {report && candidate ? (
        <Report
          key={report.version.id}
          report={report}
          candidate={candidate}
          canGenerate={canGenerate}
          excluded={excluded}
          editor={editor}
          heading={heading}
          onSelectLatest={() => select({ ...selection, reportId: null }, true)}
          onOpenShortlist={onOpenShortlist}
          onOpenFirstBatch={onOpenFirstBatch}
          onMessage={setMessage}
          onFocus={openFocus}
        />
      ) : loadError ? (
        <Failure
          text={`读取选品报告失败：${loadError}`}
          onRetry={() => select(selection, true)}
        />
      ) : loading || !overview ? (
        <p role="status" className="text-sm text-muted-foreground">
          正在读取报告…
        </p>
      ) : (
        <NoReport
          overview={overview}
          candidate={candidate}
          canGenerate={canGenerate}
          editor={editor}
          onOpenShortlist={onOpenShortlist}
          onMessage={setMessage}
        />
      )}
      {focus && <Provenance focus={focus} onClose={() => setFocus(null)} />}
    </div>
  );
}

const RULED_OUT = "P2 判为「排除」后不能改判，也不能放行。";
const RELEASE = "在选品简化表写理由放行后可以继续评审";

/** 有报告之后才被排除的产品：现在的限制，和接下来能做什么。 */
function exclusionText(
  { task, candidates }: ReportOverview,
  { decision, versions, ruledOut }: CandidateReports,
) {
  const all = candidates.every((item) => item.excluded && !item.finalized);
  const text = `${all ? "所有产品都" : "这个产品"}已被风险规则排除，不能选「留」，也不再生成新版本。`;
  if (decision?.decision === "drop" && decision.reportId === versions[0]?.id)
    return { text, next: "" };
  if (all) {
    const cancel = task.stage === "reviewing" ? "，或在任务看板取消任务" : "";
    return {
      text,
      next: `${ruledOut ? RULED_OUT : `${RELEASE}。`}任务不会自动结束，确定都不做就选「砍」${cancel}。`,
    };
  }
  return {
    text,
    next: ruledOut
      ? `${RULED_OUT}任务不等这个产品，不用再处理。`
      : `${RELEASE}；确定不做就选「砍」，任务不用再等它。`,
  };
}

/** 平台给出的排除原因，逐条写明是哪条风险。 */
function ExclusionReasons({ reasons }: { reasons: string[] }) {
  return (
    <>
      <p>这个产品的排除原因（风险分级规则）：</p>
      <ul className="list-disc pl-5 wrap-anywhere">
        {reasons.map((reason) => (
          <li key={reason}>{reason}</li>
        ))}
      </ul>
    </>
  );
}

function Failure({ text, onRetry }: { text: string; onRetry: () => void }) {
  return (
    <div
      role="alert"
      className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm"
    >
      <p>{text}</p>
      <Button variant="outline" onClick={onRetry}>
        重试
      </Button>
    </div>
  );
}

function Selectors({
  tasks,
  selection,
  overview,
  candidate,
  reportId,
  loading,
  onSelect,
  onRefresh,
}: {
  tasks: BoardCard[];
  selection: Selection;
  overview: ReportOverview | null;
  candidate: CandidateReports | null;
  reportId: string | null;
  loading: boolean;
  onSelect: (next: Selection) => void;
  onRefresh: () => void;
}) {
  const state = ({
    finalized,
    excluded,
    decision,
    versions,
  }: CandidateReports) => {
    // 定款之后才被排除的产品，结论不再变。
    if (finalized) return "（已定款）";
    if (excluded) return "（已排除）";
    if (!decision) return "";
    const outdated = decision.reportId !== versions[0]?.id;
    return `（${verdictLabels[decision.decision]}${outdated ? "，待重新确认" : ""}）`;
  };
  return (
    <Card className="shadow-none">
      <CardContent className="@container">
        <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] items-end gap-3 @2xl:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_minmax(0,1.1fr)_auto]">
          <Picker
            label="选品任务"
            value={selection.taskId}
            options={tasks.map((task) => ({
              value: task.id,
              label: `${task.title}（${stageLabels[task.status]}）`,
            }))}
            onChange={(taskId) =>
              onSelect({ taskId, candidateId: null, reportId: null })
            }
          />
          <Picker
            label="候选产品"
            value={candidate?.candidateId ?? ""}
            options={(overview?.candidates ?? []).map((item) => ({
              value: item.candidateId,
              label: `${item.title} · ${item.asin}${state(item)}`,
            }))}
            onChange={(candidateId) =>
              onSelect({ ...selection, candidateId, reportId: null })
            }
          />
          <div className="col-span-2 @2xl:col-span-1">
            <Picker
              label="版本"
              value={reportId ?? ""}
              options={(candidate?.versions ?? []).map((version, index) => ({
                value: version.id,
                label: `第 ${version.reportNo} 版 · ${version.shipOn} 发货${index === 0 ? "（最新）" : ""}`,
              }))}
              onChange={(id) =>
                onSelect({
                  ...selection,
                  candidateId: candidate!.candidateId,
                  reportId: id,
                })
              }
            />
          </div>
          <Button
            variant="outline"
            aria-disabled={loading}
            onClick={() => {
              if (!loading) onRefresh();
            }}
          >
            <RefreshCw
              aria-hidden="true"
              className={loading ? "animate-spin" : ""}
            />
            刷新
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

function Picker({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="min-w-0 space-y-1.5">
      <label id={id} className="text-sm font-medium">
        {label}
      </label>
      <SelectField
        aria-labelledby={id}
        value={value}
        options={options}
        disabled={!options.length}
        onValueChange={onChange}
      />
    </div>
  );
}

const generated =
  (onMessage: (text: string) => void) =>
  ({ reportNo, created }: { reportNo: number; created: boolean }) =>
    onMessage(
      created
        ? `已生成第 ${reportNo} 版。`
        : `内容与第 ${reportNo} 版相同，没有新增版本。`,
    );

function NoReport({
  overview: { task },
  candidate,
  canGenerate,
  editor,
  onOpenShortlist,
  onMessage,
}: {
  overview: ReportOverview;
  candidate: CandidateReports | null;
  canGenerate: boolean;
  editor: Editor;
  onOpenShortlist: (preset: ShortlistPreset) => void;
  onMessage: (text: string) => void;
}) {
  const { stage } = task;
  const reviewed = REPORT_STAGES.includes(stage);
  const text = !candidate
    ? // 有评审结论的任务不能重跑。
      `这个任务已没有候选产品。${reviewed && stage !== "reviewing" ? "要重新筛选，请在任务看板新建任务。" : "在任务看板重跑，由 Agent 重新提交候选产品。"}`
    : candidate.excluded
      ? "这个候选产品被风险规则排除，不生成报告。"
      : !reviewed
        ? `任务还在「${stageLabels[stage]}」。Agent 提交六段分析并推进到「待评审」后，平台自动生成报告。`
        : canGenerate
          ? "这个候选产品还没有报告。平台可以按现有数据和 Agent 已提交的文字生成。"
          : "这个候选产品没有报告，任务当前的状态也不能生成。";
  const closed = stage === "dropped" || stage === "finalized";
  return (
    <div className="space-y-3 rounded-md border border-dashed p-6 text-sm leading-6">
      <div className="text-muted-foreground">
        <p>{text}</p>
        {candidate?.excluded && (
          <>
            <ExclusionReasons reasons={candidate.exclusionReasons} />
            {candidate.ruledOut ? (
              <p>{RULED_OUT}</p>
            ) : (
              !closed && <p>在选品简化表写理由放行后，才能生成报告。</p>
            )}
          </>
        )}
      </div>
      {candidate?.excluded && (
        <Button
          size="sm"
          variant="outline"
          onClick={() =>
            onOpenShortlist({
              taskId: task.id,
              asOf: localDateValue(),
              channel: null,
              dailySales: null,
            })
          }
        >
          打开选品简化表
        </Button>
      )}
      {candidate && canGenerate && (
        <>
          <EditButton editor={editor} form="generate">
            生成报告
          </EditButton>
          {editor.form === "generate" && (
            <GenerateForm
              candidateId={candidate.candidateId}
              report={null}
              editor={editor}
              onGenerated={generated(onMessage)}
            />
          )}
        </>
      )}
    </div>
  );
}

const jumps = [
  ["report-gates", "门禁"],
  ["report-score", "综合评分"],
  ["report-section-product", "六部分报告"],
  ["report-reviews", "团队评审"],
  ["report-verdict", "结论"],
  ["report-vetting", "排雷清单"],
  ["report-handoff", "定款交接"],
] as const;

function Report({
  report,
  candidate,
  canGenerate,
  excluded,
  editor,
  heading,
  onSelectLatest,
  onOpenShortlist,
  onOpenFirstBatch,
  onMessage,
  onFocus,
}: {
  report: ReportView;
  candidate: CandidateReports;
  canGenerate: boolean;
  /** 产品在评审中被排除时的说明，没有被排除时为 null。 */
  excluded: ReturnType<typeof exclusionText> | null;
  editor: Editor;
  heading: React.RefObject<HTMLHeadingElement | null>;
  onSelectLatest: () => void;
  onOpenShortlist: (preset: ShortlistPreset) => void;
  onOpenFirstBatch: (target: FirstBatchTarget) => void;
  onMessage: (text: string) => void;
  onFocus: (focus: Focus) => void;
}) {
  const { version, content, task, latest, lockedReason, decision } = report;
  const [comparing, setComparing] = useState(false);
  const title = content.product.titleZh ?? content.candidate.title;
  const newest = candidate.versions[0];
  const checkRiskToday =
    version.shipOn !== localDateValue() &&
    [...report.keepBlockers, ...report.blockers].some(
      ({ code }) => code === "riskPending",
    );
  const openShortlist = (asOf: string) =>
    onOpenShortlist({
      taskId: task.id,
      asOf,
      channel: version.channel,
      dailySales: version.dailySales,
    });
  return (
    <>
      <section aria-labelledby="report-title" className="space-y-3">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0 space-y-1">
            <h2
              id="report-title"
              ref={heading}
              tabIndex={-1}
              className="rounded-sm text-xl font-semibold tracking-tight outline-none wrap-anywhere focus-visible:ring-2 focus-visible:ring-ring"
            >
              {title}
            </h2>
            <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
              <span className="font-mono text-xs">
                {content.candidate.marketplace} · {content.candidate.asin}
              </span>
              <Badge variant="outline">{stageLabels[task.stage]}</Badge>
              {decision && (
                <Badge variant="secondary">
                  结论：{verdictLabels[decision.decision]}
                  {decision.reportId !== version.id &&
                    `（针对第 ${decision.reportNo} 版）`}
                </Badge>
              )}
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            {candidate.versions.length > 1 && (
              <Button
                size="sm"
                variant="outline"
                aria-expanded={comparing}
                onClick={() => setComparing(!comparing)}
              >
                {comparing ? "收起对比" : "与其他版本对比"}
              </Button>
            )}
            {canGenerate && (
              <EditButton editor={editor} form="generate">
                生成新版本
              </EditButton>
            )}
          </div>
        </div>
        <p className="text-sm leading-6 text-muted-foreground">
          第 {version.reportNo} 版 · {originLabels[version.origin]} ·{" "}
          {actorLabel(version.createdBy)} · {shortTime(version.createdAt)}
          <br />
          计划 {content.shipOn} 发货
          {content.plannedSeason &&
            `（${seasonLabels[content.plannedSeason]}）`}{" "}
          · 渠道 {content.channel ?? "未定"} · 目标日销{" "}
          {content.dailySales ? `${content.dailySales} 件` : "未定"}
          {content.peakStartOn && ` · 旺季 ${content.peakStartOn} 开始`}
        </p>
        {!latest && newest && (
          <Notice>
            正在看第 {version.reportNo} 版，最新是第 {newest.reportNo}{" "}
            版。评分、评审和结论只能写在最新版。
            <Button size="sm" variant="outline" onClick={onSelectLatest}>
              看最新版
            </Button>
          </Notice>
        )}
        {excluded && (
          <>
            <Notice>
              <div className="min-w-0">
                <p>{excluded.text}</p>
                <ExclusionReasons reasons={candidate.exclusionReasons} />
                {excluded.next && <p>{excluded.next}</p>}
              </div>
            </Notice>
            <Notice>
              下面的门禁和数字仍是第 {version.reportNo}{" "}
              版生成时的结果，没有算入排除和之后的变化。
            </Notice>
          </>
        )}
        {!excluded && report.shipPassed && (
          <Notice>
            计划发货日 {version.shipOn}{" "}
            已过。选「留」和定款之前，要按新的发货日生成新版本。
          </Notice>
        )}
        {!excluded && report.stale && (
          <Notice>
            第 {version.reportNo}{" "}
            版生成之后，数据或参数有变化。下面仍是生成时的数字，选「留」和定款之前要生成新版本。
          </Notice>
        )}
        {latest && lockedReason && (
          <Notice>现在不能评分、评审和给结论：{lockedReason}</Notice>
        )}
        <div role="group" aria-label="跳转到" className="flex flex-wrap gap-1">
          {jumps.map(([target, label]) => (
            <Button
              key={target}
              size="xs"
              variant="outline"
              onClick={() => document.getElementById(target)?.focus()}
            >
              {label}
            </Button>
          ))}
        </div>
        {editor.form === "generate" && (
          <GenerateForm
            candidateId={candidate.candidateId}
            report={report}
            editor={editor}
            onGenerated={generated(onMessage)}
          />
        )}
      </section>
      {comparing && (
        <VersionDiff
          versions={candidate.versions}
          report={report}
          onFocus={onFocus}
        />
      )}
      <GateStrip gates={report.gates} content={content} onFocus={onFocus} />
      <p className="text-sm leading-6">
        <span className="text-muted-foreground">
          门禁按本版的发货日、渠道和日销判断。在其他方案下写的放行会显示为失效，可在选品简化表按本版方案重新判断，再生成新版本。
        </span>{" "}
        <Button
          size="sm"
          variant="outline"
          onClick={() => openShortlist(version.shipOn)}
        >
          打开选品简化表
        </Button>
      </p>
      {checkRiskToday && (
        <p className="text-sm leading-6">
          今天仍有待处理的风险。{" "}
          <Button
            size="sm"
            variant="outline"
            onClick={() => openShortlist(localDateValue())}
          >
            按今天的规则核对风险
          </Button>
        </p>
      )}
      <ScoreCard report={report} editor={editor} onFocus={onFocus} />
      <Sections content={content} handoff={report.handoff} onFocus={onFocus} />
      <Reviews report={report} editor={editor} onFocus={onFocus} />
      <VerdictPanel report={report} title={title} editor={editor} />
      <Vetting report={report} editor={editor} />
      <HandoffPanel
        report={report}
        title={title}
        editor={editor}
        onOpenPlan={() =>
          onOpenFirstBatch({
            candidateId: report.candidateId,
            taskId: task.id,
            asin: content.candidate.asin,
            title: content.candidate.title,
            taskTitle: task.title,
            stage: task.stage,
          })
        }
        onFocus={onFocus}
      />
    </>
  );
}

function Notice({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-md bg-warning px-3 py-2 text-sm leading-6 text-warning-foreground">
      {children}
    </div>
  );
}
