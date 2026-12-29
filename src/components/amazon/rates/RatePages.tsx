import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  listRatePage,
  rateError,
  type RateEntry,
  type RateLibraryData,
  type RatePage,
  type RateScope,
} from "@/lib/logistics-rates";
import { statusNames } from "./controls";

function localRows(entries: RateEntry[], scope: RateScope, filter: string) {
  const text = filter.trim().toLowerCase();
  return entries.filter((r) => {
    const match =
      scope === "pending" || scope === "expiring"
        ? r.status === scope
        : r.status !== "pending" &&
          (scope === "history" ||
            scope === "impact" ||
            r.draft.detail.kind === scope);
    return (
      match &&
      [r.key, r.source.name, statusNames[r.status]].some((s) =>
        s.toLowerCase().includes(text),
      )
    );
  });
}

type Props = {
  lib: RateLibraryData;
  scope: RateScope;
  disabled: boolean;
  rateId?: string;
  children: (entries: RateEntry[]) => ReactNode;
};

export function RatePages({ lib, scope, rateId, disabled, children }: Props) {
  const [page, setPage] = useState(1);
  const [filter, setFilter] = useState("");
  const [retry, setRetry] = useState(0);
  const [remote, setRemote] = useState<RatePage>();
  const [error, setError] = useState("");
  const paged = lib.total > lib.entries.length;
  const history = scope === "history";
  useEffect(() => {
    if (!paged) return;
    let current = true;
    setRemote(undefined);
    setError("");
    async function load() {
      const query = { scope, page, filter, ...(rateId ? { rateId } : {}) };
      const result = await listRatePage(query);
      // 只在展开某一渠道的详情时取回该渠道其他页，避免把半段历史当成完整走势。
      if (history) {
        const seen = new Set(result.entries.map((e) => e.id));
        for (
          let next = 2;
          current && result.entries.length < result.total;
          next++
        ) {
          const more = await listRatePage({ ...query, page: next });
          if (
            more.total !== result.total ||
            !more.entries.length ||
            more.entries.some((e) => seen.has(e.id))
          )
            throw Error();
          more.entries.forEach((e) => seen.add(e.id));
          result.entries.push(...more.entries);
        }
      }
      if (current) setRemote(result);
    }
    const timer = window.setTimeout(
      () =>
        void load().catch((e) => {
          if (current)
            setError(rateError(e, "读取费率失败或数据已变化，请重试。"));
        }),
      filter ? 200 : 0,
    );
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [lib, paged, scope, history, rateId, page, filter, retry]);
  const entries = paged
    ? remote?.entries
    : localRows(lib.entries, scope, filter);
  const count = paged ? remote?.total : entries?.length;
  const searchable = !history && (scope !== "impact" || paged);
  return (
    <div className="grid min-w-0 gap-3">
      {searchable && (filter || paged || !!count) && (
        <div className="flex flex-wrap items-center gap-3">
          <label htmlFor="rate-filter">筛选</label>
          <Input
            id="rate-filter"
            className="max-w-sm flex-1"
            value={filter}
            maxLength={200}
            placeholder="渠道、货代、目的地、费组或状态"
            disabled={scope === "impact" && disabled}
            onChange={(e) => {
              setFilter(e.target.value);
              setPage(1);
            }}
          />
          {count !== undefined && (
            <span className="text-muted-foreground">共 {count} 条</span>
          )}
        </div>
      )}
      {error ? (
        <div role="alert" className="flex items-center gap-3 text-destructive">
          {error}
          <Button
            type="button"
            variant="outline"
            disabled={disabled}
            onClick={() => setRetry((n) => n + 1)}
          >
            重试分页
          </Button>
        </div>
      ) : !entries ? (
        <p role="status">
          {history ? "正在读取历史费率…" : "正在读取费率明细…"}
        </p>
      ) : !entries.length && (filter || page > 1) ? (
        <p>没有匹配记录，请调整筛选或返回上一页。</p>
      ) : (
        children(entries)
      )}
      {paged &&
        !history &&
        remote &&
        (page > 1 || remote.total > remote.pageSize) && (
          <div className="flex flex-wrap items-center justify-end gap-3">
            <Button
              variant="outline"
              type="button"
              disabled={disabled || page === 1}
              onClick={() => setPage(page - 1)}
            >
              上一页
            </Button>
            <span>第 {page} 页</span>
            <Button
              variant="outline"
              type="button"
              disabled={disabled || page * remote.pageSize >= remote.total}
              onClick={() => setPage(page + 1)}
            >
              下一页
            </Button>
          </div>
        )}
    </div>
  );
}
