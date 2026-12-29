import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import {
  getSourceUsage,
  saveSourcePolicy,
  type SourceUsage,
  type SourcePolicy,
} from "@/lib/agents";

function message(error: unknown) {
  return error &&
    typeof error === "object" &&
    "message" in error &&
    typeof error.message === "string"
    ? error.message
    : "无法读取或保存卖家精灵用量，请重试。";
}
function fields(policy: SourcePolicy) {
  return {
    enabled: policy.enabled,
    daily: String(policy.dailyLimit || ""),
    monthly: String(policy.monthlyLimit || ""),
    revision: policy.revision,
  };
}

export function SourceBudget({
  stored,
  busy,
  onEditing,
}: {
  stored: boolean;
  busy: boolean;
  onEditing: (editing: boolean) => void;
}) {
  const [data, setData] = useState<SourceUsage | null>(null);
  const [draft, setDraft] = useState<ReturnType<typeof fields> | null>(null);
  const [failure, setFailure] = useState("");
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);
  const generation = useRef(0);
  const refresh = useCallback(async () => {
    const id = ++generation.current;
    try {
      const next = await getSourceUsage();
      if (id !== generation.current) return;
      setData((current) =>
        current && current.policy.revision > next.policy.revision
          ? current
          : next,
      );
      setFailure("");
    } catch (e) {
      if (id === generation.current) setFailure(message(e));
    }
  }, []);
  useEffect(() => {
    // 钥匙串写入失败时联网也已关闭，操作结束后立即同步最新策略。
    if (!busy) void refresh();
  }, [busy, refresh]);
  useEffect(() => {
    if (saving) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) void refresh();
    }, 10000);
    return () => {
      generation.current++;
      window.clearInterval(timer);
    };
  }, [refresh, saving]);
  const dirty = draft !== null;
  useEffect(() => {
    onEditing(dirty || saving);
    return () => onEditing(false);
  }, [dirty, saving, onEditing]);
  const form = draft ?? (data && fields(data.policy));
  const changed = !!form && form.revision !== data?.policy.revision;
  function edit(value: Partial<NonNullable<typeof draft>>) {
    if (!form || !data) return;
    setSaved(false);
    setError("");
    const updated = { ...form, ...value };
    setDraft(
      JSON.stringify(updated) === JSON.stringify(fields(data.policy))
        ? null
        : updated,
    );
  }
  async function save() {
    if (!draft || changed || saving || busy || failure) return false;
    const valid = (text: string) =>
      /^\d{1,10}$/.test(text) && Number(text) > 0 && Number(text) <= 4294967295;
    if (
      [draft.daily, draft.monthly].some(
        (v) => (draft.enabled || v !== "") && !valid(v),
      )
    ) {
      setError("每日和每月上限须为 1 至 4294967295 的整数。");
      return false;
    }
    generation.current++;
    setSaving(true);
    setError("");
    try {
      const next = await saveSourcePolicy({
        enabled: draft.enabled,
        revision: draft.revision,
        dailyLimit: Number(draft.daily),
        monthlyLimit: Number(draft.monthly),
      });
      setData(next);
      setDraft(null);
      setSaved(true);
      setFailure("");
      return true;
    } catch (e) {
      setError(message(e));
      return false;
    } finally {
      setSaving(false);
    }
  }
  useUnsavedChanges({ dirty, busy: saving, save });
  if (!data || !form)
    return failure ? (
      <div role="alert" className="space-y-2 text-sm">
        <p>{failure}</p>
        <Button variant="outline" onClick={() => void refresh()}>
          重试读取用量
        </Button>
      </div>
    ) : (
      <p role="status" className="text-sm">
        正在读取用量…
      </p>
    );
  const { policy } = data;
  const remaining = Math.max(0, policy.monthlyLimit - data.used - data.pending);
  const exhausted =
    policy.enabled &&
    (data.today + data.todayPending >= policy.dailyLimit || remaining === 0);
  return (
    <section
      aria-labelledby="source-budget"
      className="space-y-3 border-t pt-4 text-sm"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="font-medium" id="source-budget">
          本机查询用量 · {data.month}
        </h4>
        <Button
          size="sm"
          variant="ghost"
          disabled={saving}
          onClick={() => void refresh()}
        >
          <RefreshCw aria-hidden="true" />
          刷新用量
        </Button>
      </div>
      {failure && (
        <p role="alert" className="text-destructive">
          {failure} 以下为上次读取结果。
        </p>
      )}
      <div className="space-y-1 rounded-lg bg-muted/60 p-3 tabular-nums">
        <p className="font-medium">
          本月已用 {data.used} · 剩余{" "}
          {policy.monthlyLimit ? remaining : "未设置"}
        </p>
        <p>
          今日已用 {data.today} · 上限 {policy.dailyLimit || "未设置"} ·{" "}
          {policy.enabled ? "联网已启用" : "仅使用缓存"}
        </p>
        {data.balance && (
          <p>
            上次回执（{new Date(data.balance.at).toLocaleString("zh-CN")}
            ）显示账号剩余 {data.balance.remaining} 次
          </p>
        )}
        {data.pending > 0 && (
          <p>
            本月预留 {data.pending}，其中今日 {data.todayPending}
            。查询中或扣次待核实，已从剩余预算扣除。
          </p>
        )}
        {data.inferred > 0 && (
          <p>其中 {data.inferred} 次未收到扣次回执，按返回条数推算。</p>
        )}
        {exhausted && (
          <p role="alert" className="font-medium text-destructive">
            {remaining === 0 ? "本月" : "今日"}
            已达上限，请负责人核对预算和异常任务。
          </p>
        )}
      </div>
      {data.agents.length ? (
        <ul className="divide-y">
          {data.agents.map((agent) => (
            <li
              key={agent.id}
              className="flex flex-wrap justify-between gap-1 py-1"
            >
              <span className="break-all">{agent.name}</span>
              <span className="tabular-nums">
                已用 {agent.used} · 预留 {agent.pending}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-muted-foreground">本月暂无联网查询</p>
      )}
      <p className="text-xs leading-5 text-muted-foreground">
        按本机日历统计，月度剩余指本机预算。卖家精灵账号的实时余额请在官网核对。
      </p>
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <label className="flex items-center gap-2">
          <Checkbox
            checked={form.enabled}
            disabled={busy || saving || (!stored && !form.enabled)}
            onChange={(e) => edit({ enabled: e.target.checked })}
          />
          允许联网查询并消耗卖家精灵额度
        </label>
        <p className="text-xs leading-5 text-muted-foreground">
          启用后，持有任务租约的 Agent（含只读）可发送美国站类目、关键词或
          ASIN。仅缓存未命中时查询。一次评论查询最多消耗 5 次。
        </p>
        <div className="grid max-w-md grid-cols-2 gap-3">
          {(["daily", "monthly"] as const).map((key) => (
            <label key={key} className="space-y-1">
              <span>{key === "daily" ? "每日上限" : "每月上限"}</span>
              <Input
                type="number"
                min={1}
                step={1}
                value={form[key]}
                disabled={busy || saving}
                onChange={(e) => edit({ [key]: e.target.value })}
              />
            </label>
          ))}
        </div>
        {error && (
          <p role="alert" className="text-destructive">
            {error}
          </p>
        )}
        {changed && (
          <p role="alert">设置已变更，请取消草稿后按最新限额重新填写。</p>
        )}
        {saved && <p role="status">查询设置已保存。</p>}
        <div className="flex flex-wrap gap-2">
          <Button
            type="submit"
            aria-disabled={saving}
            disabled={!dirty || changed || busy || !!failure}
          >
            {saving ? "正在保存…" : "保存查询设置"}
          </Button>
          {dirty && (
            <Button
              type="button"
              variant="ghost"
              disabled={saving}
              onClick={() => {
                setDraft(null);
                setError("");
              }}
            >
              取消修改
            </Button>
          )}
        </div>
      </form>
    </section>
  );
}
