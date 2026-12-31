import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { ChevronRight, RefreshCw } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { Textarea } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import {
  useGuardedNavigation,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import {
  actOnTask,
  actorLabel,
  errorText,
  exceptionLabels,
  type ExceptionKind,
  type TaskAction,
} from "@/lib/amazon-ops";
import {
  completeFlowTask,
  eventSourceLabels,
  eventTypeLabels,
  failFlowTask,
  listFlows,
  objectLabels,
  replaySample,
  resumeEvents,
  scopeLabels,
  type EventSource,
  type Flow,
  type FlowEvent,
  type FlowPage,
  type FlowTask,
  type Receipt,
} from "@/lib/workflow";
import { cn } from "@/lib/utils";
import { shortTime } from "./shortlist/common";

type Notice = { text: string; tone?: "warning" | "error" };

/** 写入一次再重新读取。写入成功并读到最新内容才返回 true；只有读取失败时另行提示，不重复写入。 */
type Run = (
  operation: () => Promise<Notice>,
  options?: {
    onError?: (text: string) => void;
    /** 写在错误前面，说明哪一份草稿没有保存。 */
    draft?: string;
    /** 由「保存后离开」发起。 */
    leaving?: boolean;
    focusId?: string;
    page?: number;
  },
) => Promise<boolean>;

const noticeId = "flow-notice";
const countId = "flow-count";
const taskRowId = (id: string) => `flow-task-${id}`;

/** 焦点所在的元素。展开的选项挂在页面末尾，按打开它的选择框算。 */
function focused() {
  const active = document.activeElement;
  const list = active?.closest("[role=listbox]");
  return list ? document.querySelector(`[aria-controls="${list.id}"]`) : active;
}

/** 用户正在 area 以外填写：焦点在输入框、选择框或展开的选项里。这时不抢焦点，也不滚动页面。 */
function fillingOutside(area?: Element | null) {
  const field = focused()?.closest("input, textarea, [role=combobox]");
  return field != null && !area?.contains(field);
}

/** 处理中的按钮保留焦点、忽略点击：WebKit 会让被禁用的焦点按钮失去焦点。 */
function ActionButton({
  blocked,
  onClick,
  className,
  ...props
}: Omit<ComponentProps<typeof Button>, "onClick"> & {
  blocked: boolean;
  onClick?: () => void;
}) {
  return (
    <Button
      type="button"
      {...props}
      aria-disabled={blocked || undefined}
      className={cn(
        "aria-disabled:pointer-events-none aria-disabled:opacity-50",
        className,
      )}
      onClick={() => {
        if (!blocked) onClick?.();
      }}
    />
  );
}

export function WorkflowPanel() {
  const [data, setData] = useState<FlowPage | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const guard = useGuardedNavigation();
  useUnsavedChanges({ dirty: false, busy, save: async () => false });

  const container = useRef<HTMLDivElement>(null);
  // 操作后原按钮可能消失，写入和读取都结束后把焦点放到结果上，后提出的去向覆盖先提出的。
  // 去向要和 busy、loading 在同一次渲染里判断，所以放在 state，不用 ref。
  const [focusNext, setFocusNext] = useState<{
    id: string;
    /** 焦点已在别处就不抢，例如下一份草稿的出错字段、弹窗还给的按钮或正在写的内容。 */
    ifLost?: boolean;
    /** 「保存后离开」没有完成，总是停在这里。WebKit 会先把焦点还给上一个输入框，不代表用户在填写。 */
    leaving?: boolean;
  } | null>(null);
  useEffect(() => {
    if (busy || loading || !focusNext) return;
    setFocusNext(null);
    const target =
      document.getElementById(focusNext.id) ??
      document.getElementById(noticeId);
    const active = document.activeElement;
    const elsewhere =
      active && active !== document.body && !target?.contains(active);
    if (focusNext.ifLost && elsewhere) return;
    if (!focusNext.leaving && fillingOutside(target)) return;
    target?.focus();
    // WebKit 点按钮后焦点本来就在任务上，再聚焦不会滚动，而流程可能已排到最前。
    target?.scrollIntoView?.({ block: "nearest" });
    // 任务比窗口高时，里面的错误可能还看不到。
    const alert = target?.querySelector("[role=alert]");
    alert?.scrollIntoView?.({ block: "nearest" });
  }, [busy, loading, focusNext]);

  // 「保存后离开」会接连写入，中间不一定重新渲染，所以不能用渲染时的 busy 和 loading 判断。
  const writing = useRef(false);
  const reading = useRef(Promise.resolve(true));
  const load = useCallback((page: number) => {
    const read = async () => {
      setLoading(true);
      try {
        setData(await listFlows(page));
        setLoadError("");
        return true;
      } catch (error) {
        setLoadError(errorText(error));
        return false;
      } finally {
        setLoading(false);
      }
    };
    reading.current = read();
    return reading.current;
  }, []);
  useEffect(() => {
    void load(1);
  }, [load]);

  const waiting = busy || loading;
  // 上次读取失败时内容可能过期，先刷新再操作。
  const stale = loadError !== "";
  const blocked = waiting || stale;
  const page = data?.page ?? 1;

  const run: Run = async (operation, options = {}) => {
    if (writing.current) return false;
    const { onError, draft = "", leaving, focusId = "" } = options;
    const warn = (text: string) => setNotice({ text, tone: "error" });
    writing.current = true;
    setBusy(true);
    try {
      // 正在读取时等它结束；上次没读到最新内容就不写入。
      if (!(await reading.current)) {
        warn(`${draft}现在显示的内容可能已过期，请先刷新。`);
        setFocusNext({ id: noticeId, leaving });
        return false;
      }
      setNotice(null);
      onError?.("");
      setNotice(await operation());
    } catch (error) {
      (onError ?? warn)(draft + errorText(error));
      // 「保存后离开」时焦点不在这份草稿上，移到它所在的任务。
      const row = document.getElementById(focusId);
      if (draft && !row?.contains(focused()))
        setFocusNext({ id: focusId, leaving });
      return false;
    } finally {
      writing.current = false;
      setBusy(false);
    }
    if (focusId) setFocusNext({ id: focusId, ifLost: focusId !== noticeId });
    if (await load(options.page ?? page)) return true;
    // 任务还显示旧状态，看不出已经写入。结果提示的下面就是刷新失败的原因。
    if (focusId) setFocusNext({ id: noticeId, leaving });
    return false;
  };

  function refresh() {
    setNotice(null);
    void load(page);
  }

  async function retry() {
    if (await load(1)) container.current?.focus();
  }

  function turn(next: number) {
    guard(() => {
      setNotice(null);
      setFocusNext({ id: countId });
      void load(next);
    });
  }

  /** 完成任务后流程排到第 1 页。从后面的页过去之前，先处理没保存的失败说明。 */
  const toFirstPage = (action: () => void) =>
    page > 1 ? guard(action) : action();
  const resume = () =>
    void run(async () => resumeNotice(await resumeEvents()), {
      focusId: noticeId,
      page: 1,
    });

  return (
    <div ref={container} tabIndex={-1} className="space-y-5 outline-none">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <p className="max-w-2xl text-sm leading-6 text-muted-foreground">
          平台收到事件后按规则生成任务，每个任务都能查到来自哪个事件。真实的定时、消息来源和团队同步尚未接入，这里只显示本机数据，也不会向店铺发送内容。
        </p>
        <div className="flex flex-wrap gap-2">
          {data && data.pendingEvents > 0 && (
            <ActionButton
              blocked={blocked}
              // 处理后流程会重新排序，有多页时草稿所在的流程可能换页。
              onClick={() =>
                data.total > data.pageSize ? guard(resume) : resume()
              }
            >
              继续处理 {data.pendingEvents} 条未完成事件
            </ActionButton>
          )}
          {data && (
            <ActionButton variant="outline" blocked={waiting} onClick={refresh}>
              <RefreshCw
                aria-hidden="true"
                className={waiting ? "animate-spin" : ""}
              />
              刷新
            </ActionButton>
          )}
        </div>
      </div>

      {data && <Samples blocked={blocked} run={run} />}

      {notice && (
        <p
          id={noticeId}
          role={notice.tone === "error" ? "alert" : "status"}
          tabIndex={-1}
          className={cn(
            "rounded-md bg-muted p-3 text-sm leading-6 wrap-anywhere outline-none",
            notice.tone === "warning" && "bg-warning text-warning-foreground",
            notice.tone === "error" && "bg-destructive/10",
          )}
        >
          {notice.text}
        </p>
      )}

      {data === null ? (
        <>
          {loadError && (
            <div
              role="alert"
              className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm"
            >
              <p>读取流程任务失败：{loadError}</p>
              <ActionButton
                variant="outline"
                blocked={loading}
                onClick={() => void retry()}
              >
                重试
              </ActionButton>
            </div>
          )}
          {loading && (
            <p role="status" className="text-sm text-muted-foreground">
              正在读取流程任务…
            </p>
          )}
        </>
      ) : (
        <>
          {loadError && (
            <p role="alert" className="text-sm text-destructive">
              刷新失败：{loadError.replace(/。$/, "")}。下面是上次读取的内容。
            </p>
          )}
          {data.entries.length === 0 ? (
            <p className="rounded-md border border-dashed p-6 text-sm leading-6 text-muted-foreground">
              还没有流程任务。目前没有接入真实消息源，可以展开「合成样例」回放一条事件，查看任务怎样生成。
            </p>
          ) : (
            <>
              <p
                id={countId}
                tabIndex={-1}
                className="text-sm text-muted-foreground outline-none"
              >
                {data.total > data.pageSize && `第 ${data.page} 页，`}共{" "}
                {data.total}{" "}
                条流程。有未完成事件的排在最前，其余按最近的事件排序。
              </p>
              {data.entries.map((flow) => (
                <FlowCard
                  key={JSON.stringify([
                    flow.scope,
                    flow.object,
                    flow.ruleVersion,
                  ])}
                  flow={flow}
                  busy={busy}
                  blocked={blocked}
                  stale={stale}
                  run={run}
                  toFirstPage={toFirstPage}
                />
              ))}
            </>
          )}
          {data.total > data.pageSize && (
            <div className="flex justify-end gap-2">
              <ActionButton
                variant="outline"
                blocked={waiting || page === 1}
                onClick={() => turn(page - 1)}
              >
                上一页
              </ActionButton>
              <ActionButton
                variant="outline"
                blocked={waiting || page * data.pageSize >= data.total}
                onClick={() => turn(page + 1)}
              >
                下一页
              </ActionButton>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function resumeNotice({
  processed,
  remaining,
}: {
  processed: number;
  remaining: number;
}): Notice {
  const done = processed > 0 ? `已处理 ${processed} 条未完成事件。` : "";
  return remaining === 0
    ? { text: done || "没有未完成的事件。" }
    : {
        text: `${done}还有 ${remaining} 条未能处理，事件仍保存在本机。请稍后重试，或把应用升级到最新版本。`,
        tone: "warning",
      };
}

function replayNotice(receipt: Receipt): Notice {
  if (receipt.pending)
    return {
      text: "事件已保存，任务尚未生成。请点「继续处理」。",
      tone: "warning",
    };
  if (receipt.created.length > 0)
    return { text: `已生成 ${receipt.created.length} 个任务。` };
  return {
    text: receipt.duplicate
      ? "这个事件已经处理过，没有重复生成任务。"
      : `沿用已有的 ${receipt.existing.length} 个任务，没有重复生成。`,
  };
}

const samples: { value: EventSource; label: string }[] = [
  { value: "schedule", label: "定时：厂家批次到期核对" },
  { value: "externalMessage", label: "外部消息：收到厂家批次" },
  { value: "manual", label: "人工操作：商品定款" },
  { value: "upstreamCompleted", label: "上游完成：图片和文案完成后汇总" },
];
const sampleStores = ["sample-store-a", "sample-store-b"];
const sampleVersions = ["1", "2"];

/** 接入真实消息源之前，只能靠回放合成事件产生流程任务。 */
function Samples({ blocked, run }: { blocked: boolean; run: Run }) {
  const guard = useGuardedNavigation();
  const [sample, setSample] = useState<EventSource>("schedule");
  const [store, setStore] = useState(sampleStores[0]);
  const [version, setVersion] = useState(sampleVersions[0]);
  const replay = () =>
    // 回放后回到第一页，离开当前页前先处理没保存的失败说明。
    guard(
      () =>
        void run(
          async () =>
            replayNotice(
              await replaySample({
                sample,
                storeId: sample === "manual" ? store : null,
                objectVersion: version,
              }),
            ),
          { page: 1 },
        ),
    );
  return (
    <Collapsible className="group/samples rounded-md border p-3 text-sm">
      <CollapsibleTrigger className="flex w-full items-center gap-2 rounded-sm text-left font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <ChevronRight
          aria-hidden="true"
          className="size-4 shrink-0 text-muted-foreground transition-transform group-data-[state=open]/samples:rotate-90"
        />
        合成样例
      </CollapsibleTrigger>
      <CollapsibleContent className="space-y-4 pt-3">
        <p className="max-w-2xl leading-6 text-muted-foreground">
          用固定的合成数据演示四类事件。回放会写入本机数据库并一直保留，生成的流程带「合成样例」标记。同一事件重复回放不会多建任务。
        </p>
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          <SampleSelect
            label="样例"
            value={sample}
            options={samples}
            onChange={(value) => setSample(value as EventSource)}
          />
          {sample === "manual" && (
            <SampleSelect
              label="店铺"
              value={store}
              options={sampleStores.map((value) => ({ value, label: value }))}
              onChange={setStore}
            />
          )}
          <SampleSelect
            label="对象版本"
            value={version}
            options={sampleVersions.map((value) => ({ value, label: value }))}
            onChange={setVersion}
          />
        </div>
        <ActionButton blocked={blocked} onClick={replay}>
          回放样例
        </ActionButton>
      </CollapsibleContent>
    </Collapsible>
  );
}

function SampleSelect({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  onChange: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="space-y-1.5">
      <label id={id} className="block font-medium">
        {label}
      </label>
      <SelectField
        aria-labelledby={id}
        value={value}
        options={options}
        onValueChange={onChange}
      />
    </div>
  );
}

type FlowProps = {
  busy: boolean;
  blocked: boolean;
  stale: boolean;
  run: Run;
  toFirstPage: (action: () => void) => void;
};

function FlowCard({ flow, ...props }: { flow: Flow } & FlowProps) {
  const id = useId();
  const { scope, object } = flow;
  const title = `${objectLabels[object.kind] ?? object.kind} ${object.id} · 版本 ${object.version}`;
  const scopeName = `${scopeLabels[scope.kind]} ${scope.id}`;
  const label = (taskId: string) =>
    flow.tasks.find((task) => task.id === taskId)?.label ?? taskId;
  return (
    <section aria-labelledby={`${id}-title ${id}-scope`}>
      <Card className="gap-0 py-0 shadow-none">
        <CardContent className="space-y-4 p-4">
          <div className="flex flex-wrap items-center gap-2">
            <h2 id={`${id}-title`} className="font-medium wrap-anywhere">
              {title}
            </h2>
            <Badge
              id={`${id}-scope`}
              variant="outline"
              className="h-auto shrink whitespace-normal wrap-anywhere"
            >
              {scopeName}
            </Badge>
            <Badge variant="outline">规则第 {flow.ruleVersion} 版</Badge>
            {flow.synthetic && <Badge variant="secondary">合成样例</Badge>}
          </div>
          <div className="grid gap-5 lg:grid-cols-2">
            <div className="min-w-0 space-y-3">
              <h3 id={`${id}-events`} className="text-xs text-muted-foreground">
                事件
              </h3>
              <ol
                aria-labelledby={`${id}-events`}
                className="space-y-4 border-l pl-4"
              >
                {flow.events.map((event) => (
                  <EventItem key={event.id} event={event} label={label} />
                ))}
              </ol>
            </div>
            <div className="min-w-0 space-y-3">
              <h3 id={`${id}-tasks`} className="text-xs text-muted-foreground">
                任务
              </h3>
              {flow.tasks.length === 0 ? (
                <p className="text-muted-foreground">还没有生成任务。</p>
              ) : (
                <ul aria-labelledby={`${id}-tasks`} className="space-y-3">
                  {flow.tasks.map((task) => (
                    <TaskRow
                      key={task.id}
                      task={task}
                      flowName={`${title}（${scopeName}）`}
                      {...props}
                    />
                  ))}
                </ul>
              )}
              {flow.joins.length > 0 && (
                <>
                  <h3 className="text-xs text-muted-foreground">待汇总</h3>
                  {flow.joins.map((join) => (
                    <div
                      key={join.step}
                      className="space-y-1 rounded-md border border-dashed p-3"
                    >
                      <p className="font-medium">{join.label}</p>
                      {join.blockers.length === 0 ? (
                        <p className="leading-6">
                          上游任务已全部完成，这个任务尚未生成。请点「继续处理」。
                        </p>
                      ) : (
                        <ul
                          aria-label={`${join.label}的阻塞原因`}
                          className="list-disc space-y-1 pl-5 leading-6 wrap-anywhere"
                        >
                          {join.blockers.map((blocker) => (
                            <li key={blocker.step}>{blocker.reason}</li>
                          ))}
                        </ul>
                      )}
                    </div>
                  ))}
                </>
              )}
            </div>
          </div>
        </CardContent>
      </Card>
    </section>
  );
}

function EventItem({
  event,
  label,
}: {
  event: FlowEvent;
  label: (taskId: string) => string;
}) {
  const upstream = event.causeTaskId;
  const names = (ids: string[]) => ids.map(label).join("、");
  const outcome = [
    event.created.length > 0 && `生成 ${names(event.created)}`,
    event.existing.length > 0 && `沿用已有任务 ${names(event.existing)}`,
  ].filter(Boolean);
  return (
    <li className="space-y-1">
      <p className="flex flex-wrap items-center gap-2 font-medium">
        <span className="min-w-0 wrap-anywhere">
          {eventSourceLabels[event.source]} ·{" "}
          {upstream
            ? label(upstream)
            : (eventTypeLabels[event.eventType] ?? event.eventType)}
        </span>
        {event.status === "pending" && (
          <Badge variant="destructive">未完成</Badge>
        )}
      </p>
      <p className="text-xs leading-5 text-muted-foreground wrap-anywhere">
        触发 {shortTime(event.occurredAt)} · 记录 {shortTime(event.receivedAt)}
        {!upstream && <> · 来源编号 {event.sourceKey}</>}
      </p>
      <p className="leading-6">
        {event.status === "pending"
          ? "事件已保存，尚未处理。"
          : outcome.join("；") || "未生成新任务"}
      </p>
    </li>
  );
}

const actionResults: Record<
  Exclude<TaskAction["action"], "assign">,
  (label: string) => string
> = {
  pause: (label) => `已暂停「${label}」。`,
  resume: (label) => `已继续「${label}」。`,
  cancel: (label) => `已取消「${label}」。`,
  rerun: (label) => `「${label}」已放回待处理。`,
  resolveException: (label) => `「${label}」已放回待处理。`,
};

function TaskStatus({ task }: { task: FlowTask }) {
  if (task.hold === "exception")
    return (
      <Badge variant="destructive">
        失败{task.exception && `：${exceptionLabels[task.exception]}`}
      </Badge>
    );
  return (
    <Badge variant={task.hold ? "secondary" : "outline"}>
      {task.hold === "paused"
        ? "已暂停"
        : task.hold === "cancelled"
          ? "已取消"
          : task.status === "done"
            ? "已完成"
            : "待处理"}
    </Badge>
  );
}

function TaskRow({
  task,
  flowName,
  busy,
  blocked,
  stale,
  run,
  toFirstPage,
}: { task: FlowTask; flowName: string } & FlowProps) {
  const [open, setOpen] = useState<"fail" | "cancel" | null>(null);
  const [error, setError] = useState({ text: "", version: 0 });
  const triggers = {
    fail: useRef<HTMLButtonElement>(null),
    cancel: useRef<HTMLButtonElement>(null),
  };
  const returnTo = useRef<keyof typeof triggers | null>(null);

  // 关闭填写框或确认框后，焦点回到打开它的按钮。
  useEffect(() => {
    if (open || !returnTo.current) return;
    triggers[returnTo.current].current?.focus();
    returnTo.current = null;
  });

  // 读到新版本后，针对旧版本的错误不再显示。等待读取期间版本可能已经变了，按最新的记。
  const version = useRef(task.version);
  version.current = task.version;
  const report = (text: string) => setError({ text, version: version.current });
  // 出错字段已在视口内时，聚焦它不会滚动，下面的错误可能还看不到。
  const alertRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    const alert = alertRef.current;
    if (!fillingOutside(alert?.closest("li")))
      alert?.scrollIntoView?.({ block: "nearest" });
  }, [error]);
  function show(next: typeof open) {
    returnTo.current = next ? null : open;
    report("");
    setOpen(next);
  }
  const save = (
    operation: () => Promise<Notice>,
    options?: { draft?: string; leaving?: boolean; page?: number },
  ) =>
    run(
      async () => {
        const notice = await operation();
        setOpen(null);
        return notice;
      },
      { onError: report, focusId: taskRowId(task.id), ...options },
    );
  const act = (action: keyof typeof actionResults) =>
    void save(async () => {
      await actOnTask(task, { action });
      return { text: actionResults[action](task.label) };
    });
  const complete = () =>
    void save(
      async () => {
        const receipt = await completeFlowTask(task);
        if (receipt.pending)
          return {
            text: `「${task.label}」已完成，但后续任务还没有处理。请点「继续处理」。`,
            tone: "warning",
          };
        return {
          text: receipt.created.length
            ? `「${task.label}」已完成，生成了 ${receipt.created.length} 个后续任务。`
            : `「${task.label}」已完成。`,
        };
      },
      { page: 1 },
    );

  const alert = error.version === task.version && error.text && (
    <p
      ref={alertRef}
      id={`${taskRowId(task.id)}-error`}
      role="alert"
      className="leading-6 wrap-anywhere text-destructive"
    >
      {error.text}
    </p>
  );
  return (
    <li
      id={taskRowId(task.id)}
      tabIndex={-1}
      className="space-y-2 rounded-md border p-3 outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h4 className="font-medium">{task.label}</h4>
        <TaskStatus task={task} />
      </div>
      {task.holdNote && (
        <p className="leading-6 wrap-anywhere">{task.holdNote}</p>
      )}
      <p className="text-xs text-muted-foreground">
        最近更新 {actorLabel(task.updatedBy)} · {shortTime(task.updatedAt)}
      </p>
      {open !== "fail" && alert}
      {task.status === "done" ? null : open === "fail" ? (
        <FailForm
          task={task}
          busy={busy}
          blocked={blocked}
          stale={stale}
          onClose={() => show(null)}
          onDiscard={() => {
            show(null);
            // 「放弃并离开」由弹窗把焦点还给触发它的按钮，不回到「报告失败」。
            returnTo.current = null;
          }}
          onError={report}
          onSave={(reason, note, leaving) =>
            save(
              async () => {
                await failFlowTask(task, reason, note);
                return { text: `已记录「${task.label}」失败。` };
              },
              {
                draft: `${flowName}的「${task.label}」失败说明没有保存：`,
                leaving,
              },
            )
          }
        >
          {alert}
        </FailForm>
      ) : open === "cancel" ? (
        <div className="space-y-2 rounded-md border p-3">
          <p className="leading-6">
            取消后这个任务不再处理，依赖它的后续任务也不会生成。之后可以重跑。
          </p>
          <div className="flex flex-wrap gap-2">
            <ActionButton
              size="sm"
              variant="destructive"
              blocked={blocked}
              onClick={() => act("cancel")}
            >
              确认取消
            </ActionButton>
            <ActionButton
              size="sm"
              variant="outline"
              autoFocus
              blocked={busy}
              onClick={() => show(null)}
            >
              保留
            </ActionButton>
          </div>
        </div>
      ) : (
        <div
          role="group"
          aria-label={`操作：${task.label}`}
          className="flex flex-wrap gap-1.5"
        >
          {task.hold === null && (
            <>
              <ActionButton
                size="sm"
                blocked={blocked}
                onClick={() => toFirstPage(complete)}
              >
                标记完成
              </ActionButton>
              <ActionButton
                size="sm"
                variant="outline"
                ref={triggers.fail}
                blocked={blocked}
                onClick={() => show("fail")}
              >
                报告失败
              </ActionButton>
              <ActionButton
                size="sm"
                variant="outline"
                blocked={blocked}
                onClick={() => act("pause")}
              >
                暂停
              </ActionButton>
            </>
          )}
          {task.hold === "paused" && (
            <ActionButton
              size="sm"
              variant="outline"
              blocked={blocked}
              onClick={() => act("resume")}
            >
              继续
            </ActionButton>
          )}
          {task.hold === "exception" && (
            <ActionButton
              size="sm"
              blocked={blocked}
              onClick={() => act("resolveException")}
            >
              已处理
            </ActionButton>
          )}
          {task.hold === "cancelled" ? (
            <ActionButton
              size="sm"
              variant="outline"
              blocked={blocked}
              onClick={() => act("rerun")}
            >
              重跑
            </ActionButton>
          ) : (
            <ActionButton
              size="sm"
              variant="ghost"
              ref={triggers.cancel}
              blocked={blocked}
              onClick={() => show("cancel")}
            >
              取消任务
            </ActionButton>
          )}
        </div>
      )}
    </li>
  );
}

function FailForm({
  task,
  busy,
  blocked,
  stale,
  onClose,
  onDiscard,
  onError,
  onSave,
  children,
}: {
  task: FlowTask;
  busy: boolean;
  blocked: boolean;
  stale: boolean;
  onClose: () => void;
  onDiscard: () => void;
  onError: (text: string) => void;
  onSave: (
    reason: ExceptionKind,
    note: string,
    leaving: boolean,
  ) => Promise<boolean>;
  children: ReactNode;
}) {
  const id = useId();
  const errorId = `${taskRowId(task.id)}-error`;
  const [reason, setReason] = useState<ExceptionKind | "">("");
  const [note, setNote] = useState("");
  /** 校验没通过的次数。 */
  const [checked, setChecked] = useState(0);
  const reasonField = useRef<HTMLButtonElement>(null);
  const noteField = useRef<HTMLTextAreaElement>(null);
  // 前一份草稿刚保存时，新内容还没显示。等显示后再报错和聚焦，错误才对应新版本，字段才留在视口内。
  useEffect(() => {
    if (!checked) return;
    onError(reason ? "请填写失败说明。" : "请选择失败原因。");
    (reason ? noteField : reasonField).current?.focus();
  }, [checked]);

  async function save(leaving = false) {
    const text = note.trim();
    if (!reason || !text) {
      setChecked((times) => times + 1);
      return false;
    }
    return onSave(reason, text, leaving);
  }
  const missingReason = checked > 0 && !reason;
  const missingNote = checked > 0 && !note.trim();
  useUnsavedChanges({
    dirty: reason !== "" || note.trim() !== "",
    busy,
    save: () => save(true),
    discard: onDiscard,
  });

  return (
    <form
      aria-label={`报告失败：${task.label}`}
      className="space-y-3 rounded-md border p-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!blocked) void save();
      }}
    >
      <div className="space-y-1.5">
        <label id={`${id}-reason`} className="block font-medium">
          失败原因
        </label>
        <SelectField
          ref={reasonField}
          autoFocus
          aria-labelledby={`${id}-reason`}
          aria-invalid={missingReason || undefined}
          aria-describedby={missingReason ? errorId : undefined}
          value={reason}
          options={[
            { value: "", label: "请选择", disabled: true },
            ...Object.entries(exceptionLabels).map(([value, label]) => ({
              value,
              label,
            })),
          ]}
          onValueChange={(value) => setReason(value as ExceptionKind)}
        />
      </div>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-note`} className="block font-medium">
          失败说明（必填，最多 500 字）
        </label>
        <Textarea
          id={`${id}-note`}
          ref={noteField}
          maxLength={500}
          value={note}
          aria-invalid={missingNote || undefined}
          aria-describedby={missingNote ? errorId : undefined}
          onChange={(event) => setNote(event.target.value)}
        />
      </div>
      {children}
      {/* 刷新失败的提示在页面顶部，在这里填写时看不到。 */}
      {stale && (
        <p id={`${id}-stale`} className="leading-6">
          内容可能已过期，请先刷新。
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <ActionButton
          type="submit"
          size="sm"
          blocked={blocked}
          aria-describedby={stale ? `${id}-stale` : undefined}
        >
          确认失败
        </ActionButton>
        <ActionButton
          size="sm"
          variant="outline"
          blocked={busy}
          onClick={onClose}
        >
          取消
        </ActionButton>
      </div>
    </form>
  );
}
