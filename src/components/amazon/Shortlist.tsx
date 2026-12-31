import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { DateTimeField } from "@/components/ui/date-time-field";
import { Input } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import {
  useGuardedNavigation,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import { localDateValue } from "@/lib/business";
import { isDateValue } from "@/lib/date-input";
import {
  errorText,
  getShortlist,
  listBoard,
  loadDefaultRules,
  type BoardCard,
  type ShortlistView,
  type ShortlistOptions,
} from "@/lib/amazon-ops";
import { taskContext, type ChatContext } from "@/lib/chat";
import { type Focus } from "./shortlist/common";
import { MainTable } from "./shortlist/MainTable";
import { GateTable } from "./shortlist/GateTable";
import { Provenance } from "./shortlist/Provenance";

const candidateTasks = async () =>
  (await listBoard()).filter((card) => card.candidates > 0);

/** 选品任务：只列出已有候选产品的任务。 */
type Tasks =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | {
      kind: "ready";
      tasks: BoardCard[];
    };

/** 从选品报告打开时沿用报告的任务、发货日、渠道和日销。 */
export interface ShortlistPreset extends ShortlistOptions {
  taskId: string;
  asOf: string;
}

export function Shortlist({
  preset,
  onSelect,
  onAsk,
}: {
  preset?: ShortlistPreset;
  /** 当前查看的任务，供对话栏提示附带。 */
  onSelect?: (context: ChatContext) => void;
  /** 在对话栏里提供一个候选；`opener` 是关闭对话栏后取回焦点的按钮。 */
  onAsk?: (context: ChatContext, opener: HTMLElement) => void;
}) {
  const [tasks, setTasks] = useState<Tasks>({ kind: "loading" });
  const [taskId, setTaskId] = useState(preset?.taskId ?? "");
  const [asOf, setAsOf] = useState(preset?.asOf ?? localDateValue());
  const [channel, setChannel] = useState(preset?.channel ?? "");
  const [daily, setDaily] = useState(preset?.dailySales ?? "");
  const validDaily =
    daily === "" ||
    (/^\d{1,9}(\.\d{1,3})?$/.test(daily) && /[1-9]/.test(daily));
  const valid = isDateValue(asOf) && validDaily;
  const options = useMemo<ShortlistOptions>(
    () => ({ channel: channel || null, dailySales: daily || null }),
    [channel, daily],
  );
  const [result, setResult] = useState<{
    view: ShortlistView;
    date: string;
    options: ShortlistOptions;
  } | null>(null);
  const [loadError, setLoadError] = useState("");
  const [loading, setLoading] = useState(false);
  const [focus, setFocus] = useState<Focus | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const openFocus = useCallback((next: Focus) => {
    opener.current = document.activeElement as HTMLElement | null;
    setFocus(next);
  }, []);
  const closeFocus = () => setFocus(null);
  useEffect(() => {
    if (!focus && opener.current?.isConnected) {
      opener.current.focus();
      opener.current = null;
    }
  }, [focus]);
  const guard = useGuardedNavigation();
  const request = useRef(0);

  const loadTasks = useCallback(async () => {
    setTasks({ kind: "loading" });
    try {
      const board = await candidateTasks();
      setTasks({ kind: "ready", tasks: board });
      setTaskId((current) =>
        board.some((card) => card.id === current)
          ? current
          : (board[0]?.id ?? ""),
      );
    } catch (error) {
      setTasks({ kind: "failed", message: errorText(error) });
    }
  }, []);

  const load = useCallback(
    async (refreshTasks = false): Promise<boolean> => {
      const current = ++request.current;
      setLoadError("");
      if (!taskId || !valid) {
        setLoading(false);
        return false;
      }
      setLoading(true);
      try {
        // 仅显式刷新时重读任务列表。试算过程中保持任务选择和已输入参数。
        if (refreshTasks) {
          const board = await candidateTasks();
          if (current !== request.current) return false;
          setTasks({ kind: "ready", tasks: board });
          if (!board.some((card) => card.id === taskId)) {
            setResult(null);
            setFocus(null);
            setChannel("");
            setDaily("");
            setTaskId(board[0]?.id ?? "");
            return false;
          }
        }
        const next = await getShortlist(taskId, asOf, options);
        if (current !== request.current) return false;
        setResult({ view: next, date: asOf, options });
        return true;
      } catch (error) {
        if (current === request.current) setLoadError(errorText(error));
        return false;
      } finally {
        if (current === request.current) setLoading(false);
      }
    },
    [taskId, asOf, options, valid],
  );

  useEffect(() => {
    void loadTasks();
  }, [loadTasks]);

  useEffect(() => {
    void load();
    return () => {
      request.current++;
    };
  }, [load]);

  const selected =
    tasks.kind === "ready"
      ? tasks.tasks.find((t) => t.id === taskId)
      : undefined;
  const selectedId = selected?.id;
  const selectedTitle = selected?.title;
  // 只在换任务时提示：刷新同一任务不能把正在问的候选改回整个任务。
  useEffect(() => {
    if (selectedId && selectedTitle)
      onSelect?.(taskContext(selectedId, selectedTitle));
  }, [selectedId, selectedTitle, onSelect]);
  const current = result?.view.taskId === taskId ? result.view : null;
  // 切换参数到下一次 IPC 成功之间只允许查阅，防止用旧结论写入判定。
  const readOnly =
    !valid ||
    loading ||
    !!loadError ||
    result?.date !== asOf ||
    result.options !== options;

  return (
    <div className="space-y-5">
      <p className="max-w-3xl text-sm leading-6 text-muted-foreground">
        点数字查看出处和计算明细。标红的门槛可以填写理由放行，数据或规则变化后需重新确认。
      </p>

      {tasks.kind === "loading" ? (
        <p role="status" className="text-sm text-muted-foreground">
          正在读取选品任务…
        </p>
      ) : tasks.kind === "failed" ? (
        <div
          role="alert"
          className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm"
        >
          <p>读取选品任务失败：{tasks.message}</p>
          <Button variant="outline" onClick={() => void loadTasks()}>
            重试
          </Button>
        </div>
      ) : tasks.tasks.length === 0 ? (
        <div className="rounded-md border border-dashed p-6 text-sm leading-6 text-muted-foreground">
          还没有带候选产品的选品任务。在任务看板新建任务后，由 Agent
          初筛写入候选产品，这里才会出现简化表。
          <p>首次提交带风险的候选前，请先确认选品规则。</p>
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <Button
              variant="outline"
              onClick={() => guard(() => void loadTasks())}
            >
              刷新
            </Button>
            <DefaultRulesButton />
          </div>
        </div>
      ) : (
        <>
          <ParamBar
            tasks={tasks.tasks}
            taskId={taskId}
            asOf={asOf}
            loading={loading}
            channels={current?.channels ?? []}
            channel={channel}
            daily={daily}
            validDaily={validDaily}
            onChannel={(value) => guard(() => setChannel(value))}
            onDaily={(value) => guard(() => setDaily(value))}
            onTask={(id) =>
              guard(() => {
                setFocus(null);
                setTaskId(id);
                setChannel("");
                setDaily("");
              })
            }
            onAsOf={(value) =>
              guard(() => {
                setFocus(null);
                setAsOf(value);
              })
            }
            onRefresh={() => guard(() => void load(true))}
          />

          {current === null ? (
            loadError ? (
              <div
                role="alert"
                className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm"
              >
                <p>读取选品简化表失败：{loadError}</p>
                <Button variant="outline" onClick={() => void load()}>
                  重试
                </Button>
              </div>
            ) : (
              <p role="status" className="text-sm text-muted-foreground">
                {valid
                  ? `正在读取「${selected?.title ?? ""}」的简化表…`
                  : !isDateValue(asOf)
                    ? "请填写有效的计划发货日期。"
                    : ""}
              </p>
            )
          ) : (
            <>
              {loading && (
                <p role="status" className="text-sm text-muted-foreground">
                  正在重新计算，下面是上次读取的内容。
                </p>
              )}
              {!isDateValue(asOf) && (
                <p role="alert" className="text-sm text-destructive">
                  计划发货日期无效，下面是 {current.asOf} 的结果。
                </p>
              )}
              {loadError && (
                <p role="alert" className="text-sm text-destructive">
                  刷新失败：{loadError.replace(/。$/, "")}
                  。下面是上次读取的内容。
                </p>
              )}
              {current.rulesUnavailable.length > 0 && (
                <fieldset disabled={readOnly} className="min-w-0">
                  <RulesUnavailable view={current} onLoaded={load} />
                </fieldset>
              )}
              {current.rows.length === 0 ? (
                <p role="status" className="text-sm text-muted-foreground">
                  当前任务已没有候选产品。
                </p>
              ) : (
                <>
                  <Legend />
                  <MainTable
                    view={current}
                    onFocus={openFocus}
                    onAsk={
                      onAsk &&
                      selected &&
                      ((row, opener) =>
                        onAsk(
                          {
                            taskId: selected.id,
                            taskTitle: selected.title,
                            candidateId: row.id,
                            candidateAsin: row.asin,
                            candidateTitle: row.title,
                          },
                          opener,
                        ))
                    }
                  />
                  <GateTable
                    readOnly={readOnly}
                    key={current.taskId}
                    view={current}
                    options={options}
                    onFocus={openFocus}
                    onChanged={load}
                  />
                </>
              )}
              {focus && (
                <Provenance
                  focus={focus}
                  closed={
                    selected?.status === "finalized" ||
                    selected?.status === "dropped"
                  }
                  onClose={closeFocus}
                />
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}

function ParamBar({
  tasks,
  taskId,
  asOf,
  loading,
  channels,
  channel,
  daily,
  validDaily,
  onChannel,
  onDaily,
  onTask,
  onAsOf,
  onRefresh,
}: {
  tasks: BoardCard[];
  taskId: string;
  asOf: string;
  loading: boolean;
  channels: string[];
  channel: string;
  daily: string;
  validDaily: boolean;
  onChannel: (value: string) => void;
  onDaily: (value: string) => void;
  onTask: (id: string) => void;
  onAsOf: (value: string) => void;
  onRefresh: () => void;
}) {
  const id = useId();
  return (
    <Card className="shadow-none">
      {/* 按可用宽度排列：停靠的对话栏会让这里比窗口窄得多。 */}
      <CardContent className="@container space-y-3">
        <div className="grid grid-cols-[minmax(0,1fr)_minmax(14rem,1fr)_auto] items-end gap-3 @4xl:grid-cols-[minmax(0,2fr)_minmax(14rem,1fr)_minmax(0,1.2fr)_minmax(0,1fr)_auto] [&>div]:min-w-0">
          <div className="space-y-1.5">
            <label id={`${id}-task`} className="text-sm font-medium">
              选品任务
            </label>
            <SelectField
              aria-labelledby={`${id}-task`}
              value={taskId}
              options={tasks.map((task) => ({
                value: task.id,
                label: `${task.title}（${task.candidates} 个候选）`,
              }))}
              onValueChange={onTask}
            />
          </div>
          <div className="col-span-2 space-y-1.5 @4xl:col-span-1">
            <label htmlFor={`${id}-date`} className="text-sm font-medium">
              计划发货日期
            </label>
            <DateTimeField
              id={`${id}-date`}
              label="计划发货日期"
              value={asOf}
              required
              onChange={onAsOf}
            />
          </div>
          <div className="space-y-1.5">
            <label id={`${id}-channel`} className="text-sm font-medium">
              头程渠道
            </label>
            <SelectField
              aria-labelledby={`${id}-channel`}
              aria-describedby={`${id}-cost`}
              value={channel}
              options={[
                { value: "", label: "按产品方案" },
                ...channels.map((value) => ({ value, label: value })),
              ]}
              disabled={!channel && !channels.length}
              onValueChange={onChannel}
            />
          </div>
          <div className="space-y-1.5">
            <label htmlFor={`${id}-daily`} className="text-sm font-medium">
              目标日销（算压款）
            </label>
            <Input
              id={`${id}-daily`}
              aria-describedby={`${id}-cost`}
              inputMode="decimal"
              aria-invalid={!validDaily}
              value={daily}
              onChange={(event) => onDaily(event.target.value)}
              placeholder="按产品方案"
            />
          </div>
          <Button
            variant="outline"
            onClick={() => {
              if (!loading) onRefresh();
            }}
            aria-disabled={loading}
            disabled={!validDaily || !isDateValue(asOf)}
          >
            <RefreshCw
              aria-hidden="true"
              className={loading ? "animate-spin" : ""}
            />
            刷新
          </Button>
        </div>
        <p
          id={`${id}-cost`}
          className="text-xs leading-5 text-muted-foreground"
        >
          按发货日选取有效参数。默认使用各产品已确认方案的首个渠道和日销，调整仅用于本次试算。
        </p>
        {!validDaily && (
          <p role="alert" className="text-sm text-destructive">
            目标日销应为正数，整数最多 9 位，小数最多 3 位。请更正后再判定。
          </p>
        )}
      </CardContent>
    </Card>
  );
}

function RulesUnavailable({
  view,
  onLoaded,
}: {
  view: ShortlistView;
  onLoaded: () => Promise<boolean>;
}) {
  const shown = view.rulesUnavailable.slice(0, 3);
  const more = view.rulesUnavailable.length - shown.length;
  return (
    <div
      role="alert"
      className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm leading-6"
    >
      <p className="font-medium">
        {view.asOf} 部分选品规则参数不可用，受影响的门槛暂不判断。
      </p>
      <ul className="list-disc pl-5">
        {shown.map((reason) => (
          <li key={reason}>{reason}</li>
        ))}
        {more > 0 && <li>另有 {more} 条参数同样不可用。</li>}
      </ul>
      {view.canLoadDefaults ? (
        <DefaultRulesButton onLoaded={onLoaded} />
      ) : (
        <p>
          参数表里已有这些键，但在该日期过期、尚未生效或有冲突，请调整计划发货日期或修正参数。
        </p>
      )}
    </div>
  );
}

export function DefaultRulesButton({
  label = "载入 V1.1 默认规则",
  onLoaded,
  onMessage,
}: {
  label?: string;
  onLoaded?: () => Promise<boolean>;
  /** 刷新后会移除这个按钮的页面，用它自己保存成功提示。 */
  onMessage?: (message: string) => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const keep = useRef<HTMLButtonElement>(null);
  const guard = useGuardedNavigation();
  useUnsavedChanges({ dirty: false, busy, save: async () => false });
  useEffect(() => {
    if (confirming) keep.current?.focus();
  }, [confirming]);

  async function loadDefaults() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const count = await loadDefaultRules();
      setConfirming(false);
      const text = count
        ? `已载入 ${count} 条默认规则。`
        : "已有规则，未重复写入。";
      setMessage(text);
      onMessage?.(text);
      await onLoaded?.();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  }

  if (!confirming) {
    return message ? (
      <p role="status">{message}</p>
    ) : (
      <Button onClick={() => guard(() => setConfirming(true))}>{label}</Button>
    );
  }
  return (
    <div className="space-y-2">
      <p>
        将把选品约束 V1.1
        和首批补货参数的默认值以「已生效」写入参数表，自今天起长期有效，只补还没有的参数，记录为本机确认。之后可按生效期修改。
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          ref={keep}
          variant="outline"
          disabled={busy}
          onClick={() => {
            setError("");
            setConfirming(false);
          }}
        >
          取消
        </Button>
        <Button
          aria-disabled={busy}
          onClick={() => guard(() => void loadDefaults())}
        >
          {busy ? "正在载入…" : "确认载入"}
        </Button>
      </div>
      {error && (
        <p role="alert" className="text-destructive">
          载入失败：{error}
        </p>
      )}
    </div>
  );
}

function Legend() {
  return (
    <p className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
      <span>
        <span className="text-destructive">红字</span> =
        排除或需人工判断（按参数表阈值）
      </span>
      <span>第三方销量为估算值</span>
      <span>✓ / ✗ = Agent 打勾，点开看理由</span>
      <span>
        <span className="rounded bg-warning px-1 text-warning-foreground">
          报价过期
        </span>{" "}
        = 需要更新报价
      </span>
      <span>— 缺数据 · 未计算可点开看原因</span>
    </p>
  );
}
