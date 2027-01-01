import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useGuardedNavigation } from "@/components/ui/unsaved-changes";
import { errorText, stageLabels } from "@/lib/amazon-ops";
import type { ChatContext } from "@/lib/chat";
import {
  listFirstBatches,
  type FirstBatchEntry,
  type FirstBatchPage,
  type FirstBatchTarget,
} from "@/lib/first-batch";
import { fillingOutside } from "@/lib/focus";
import { scroller, shortTime, td, tdWrap, th } from "../shortlist/common";
import { PlanDetail } from "./PlanDetail";
import { money, units } from "./format";

/** 补货计划目前只有首批备货方案，动态补货由 #73 实现。 */
export function Replenishment({
  initialTarget,
  onSelect,
}: {
  /** 从选品报告打开时直接进入的候选。 */
  initialTarget?: FirstBatchTarget;
  /** 正在看的候选，供对话栏提示附带；清单里没有选定候选，为 null。 */
  onSelect?: (context: ChatContext | null) => void;
}) {
  const [list, setList] = useState<FirstBatchPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [open, setOpen] = useState<FirstBatchTarget | null>(
    initialTarget ?? null,
  );
  const request = useRef(0);
  const wanted = useRef(1);
  const container = useRef<HTMLElement>(null);
  const switched = useRef(!!initialTarget);
  const guard = useGuardedNavigation();

  const load = useCallback(async (page = wanted.current) => {
    const current = ++request.current;
    wanted.current = page;
    setLoading(true);
    setError("");
    try {
      const next = await listFirstBatches(page);
      if (current === request.current) setList(next);
    } catch (failure) {
      if (current === request.current) setError(errorText(failure));
    } finally {
      if (current === request.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    // 直接进入候选时先不读列表，返回列表时再读。
    if (!initialTarget) void load();
    return () => {
      request.current++;
    };
  }, [initialTarget, load]);

  // 列表和详情互换后原按钮已不在，焦点交给当前视图。保存后离开时用户可能正在对话栏里输入，不打断。
  useEffect(() => {
    if (switched.current && !fillingOutside(container.current))
      container.current?.focus();
  }, [open]);
  useEffect(() => {
    onSelect?.(
      open && {
        taskId: open.taskId,
        taskTitle: open.taskTitle,
        candidateId: open.candidateId,
        candidateAsin: open.asin,
        candidateTitle: open.title,
      },
    );
  }, [open, onSelect]);
  function show(entry: FirstBatchTarget | null) {
    switched.current = true;
    setOpen(entry);
  }

  return (
    <section
      ref={container}
      tabIndex={-1}
      aria-label="首批备货方案"
      className="grid min-w-0 gap-4 text-sm outline-none"
    >
      {open ? (
        <PlanDetail
          key={open.candidateId}
          entry={open}
          reportTitle={open === initialTarget ? open.title : null}
          onRetry={() => container.current?.focus()}
          onBack={() =>
            guard(() => {
              show(null);
              void load();
            })
          }
        />
      ) : list === null ? (
        error ? (
          <div
            role="alert"
            className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4"
          >
            <p>读取候选产品失败：{error}</p>
            <Button
              variant="outline"
              onClick={() => {
                // 按钮随提示移除，先把焦点交给当前视图。再次失败时不会丢，用户中途移开也不会被拉回来。
                container.current?.focus();
                void load();
              }}
            >
              重试
            </Button>
          </div>
        ) : (
          <p role="status" className="text-muted-foreground">
            正在读取候选产品…
          </p>
        )
      ) : (
        <>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="text-muted-foreground">
              只列未淘汰、未定款的候选。仅本机数据，团队同步尚未接入。
            </p>
            <Button
              variant="outline"
              aria-disabled={loading}
              onClick={() => {
                if (!loading) void load();
              }}
            >
              <RefreshCw
                aria-hidden="true"
                className={loading ? "animate-spin" : ""}
              />
              刷新
            </Button>
          </div>
          {error && (
            <p role="alert" className="text-destructive">
              刷新失败：{error.replace(/。$/, "")}。下面是上次读取的内容。
            </p>
          )}
          {list.entries.length > 0 ? (
            <CandidateTable entries={list.entries} onOpen={show} />
          ) : (
            <p className="rounded-md border border-dashed p-6 leading-6 text-muted-foreground">
              {list.page > 1
                ? "这一页没有候选产品，请返回上一页。"
                : "还没有可以测算的候选产品。请先在「任务看板」建立选品任务，由 Agent 提交候选和成本证据后再回到这里。"}
            </p>
          )}
          {(list.page > 1 || list.total > list.pageSize) && (
            <div className="flex flex-wrap items-center justify-end gap-3">
              <Button
                variant="outline"
                disabled={list.page === 1}
                onClick={() => void load(list.page - 1)}
              >
                上一页
              </Button>
              <span>
                第 {list.page} 页，共 {list.total} 个候选
              </span>
              <Button
                variant="outline"
                disabled={list.page * list.pageSize >= list.total}
                onClick={() => void load(list.page + 1)}
              >
                下一页
              </Button>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function CandidateTable({
  entries,
  onOpen,
}: {
  entries: FirstBatchEntry[];
  onOpen: (entry: FirstBatchEntry) => void;
}) {
  return (
    <div
      role="region"
      aria-label="候选产品，可左右滚动"
      tabIndex={0}
      className={scroller}
    >
      <table className="w-full leading-5 tabular-nums">
        <caption className="sr-only">候选产品与最近的首批方案</caption>
        <thead className="bg-muted/60">
          <tr>
            {["候选产品", "任务与阶段", "最近方案与结论", "操作"].map(
              (label) => (
                <th key={label} scope="col" className={th}>
                  {label}
                </th>
              ),
            )}
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => {
            const { latest } = entry;
            const name = entry.title ?? entry.asin;
            return (
              <tr key={entry.candidateId} className="border-t">
                {/* 标题常有一两百个字符，列太窄时一个候选就占满一屏。 */}
                <th
                  scope="row"
                  className={`${tdWrap} min-w-56 text-left font-medium`}
                >
                  {name}
                  {entry.title && (
                    <span className="block text-xs font-normal text-muted-foreground">
                      {entry.asin}
                    </span>
                  )}
                </th>
                <td className={`${tdWrap} min-w-28`}>
                  {entry.taskTitle}
                  <span className="block text-xs text-muted-foreground">
                    {stageLabels[entry.stage]}
                  </span>
                </td>
                <td className={`${tdWrap} min-w-36`}>
                  {latest ? (
                    <>
                      <span
                        className={
                          latest.stale
                            ? "rounded bg-warning px-1 text-warning-foreground"
                            : latest.finalizable
                              ? ""
                              : "text-destructive"
                        }
                      >
                        {latest.stale
                          ? "已过期"
                          : latest.finalizable
                            ? "可定款"
                            : "不可定款"}
                      </span>
                      <span className="block">
                        {units(latest.units)} · {latest.batches} 批
                      </span>
                      <span className="block text-xs text-muted-foreground">
                        资金最高占用 {money(latest.peak)}
                      </span>
                      <span className="block text-xs text-muted-foreground">
                        单件完整成本 {money(latest.completePerUnit)}
                      </span>
                      <span className="block text-xs text-muted-foreground">
                        {shortTime(latest.calculatedAt)} 保存
                      </span>
                    </>
                  ) : (
                    <span className="text-muted-foreground">尚未测算</span>
                  )}
                </td>
                <td className={td}>
                  <Button
                    size="sm"
                    variant="outline"
                    aria-label={`${latest ? "查看方案" : "测算"}：${name}`}
                    onClick={() => onOpen(entry)}
                  >
                    {latest ? "查看方案" : "测算"}
                  </Button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
