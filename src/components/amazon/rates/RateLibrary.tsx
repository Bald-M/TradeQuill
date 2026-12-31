import { useCallback, useEffect, useRef, useState } from "react";
import { CalendarClock, Plus, RefreshCw, Truck } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { RatePages } from "./RatePages";
import {
  useGuardedNavigation,
  useNavigationSaving,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import { jobResult } from "@/lib/agent-jobs";
import { fillingOutside } from "@/lib/focus";
import {
  bindRateOwner,
  inspectOriginal,
  listRates,
  rateError,
  type RateLibraryData,
  type RateEntry,
  type RateKind,
} from "@/lib/logistics-rates";
import type { SettingsPage } from "../AgentJobDialog";
import { AgentReadError } from "../AgentProgress";
import { useAgentJobs } from "../useAgentJobs";
import { entryName, kinds, statusNames } from "./controls";
import { mentionsTax } from "./import";
import { QuoteRun } from "./QuoteAgent";
import { RateEditor } from "./RateEditor";
import { RateHistory, RateSummary } from "./RateHistory";
import { RateImpact } from "./RateImpact";
import { LegacyRates, RetireLegacy } from "./LegacyRates";

type Tab = RateKind | "pending" | "impact" | "expiring" | "legacy";
type View =
  | { page: "list"; rateId?: string }
  | {
      page: "legacy";
      rate: RateLibraryData["legacy"][number];
      action: "end" | "void";
    }
  | { page: "detail"; entry: RateEntry }
  | { page: "edit"; kind: RateKind; entry?: RateEntry };
const sections: Tab[] = [
  "freight",
  "pending",
  "fulfillment",
  "storage",
  "impact",
];
const labels = {
  ...kinds,
  pending: "待确认",
  impact: "变动影响",
  expiring: "即将到期",
  legacy: "旧版费率",
};
const empty = {
  freight: "还没有已确认的头程报价",
  pending: "暂无待确认报价或费率",
  fulfillment: "还没有已确认的 FBA 配送费",
  storage: "还没有已确认的仓储费",
  expiring: "没有即将到期的报价或费率",
};
const accessLabel = {
  unbound: "尚未绑定负责人",
  owner: "本机负责人",
  member: "本机可录入，由负责人确认",
  unavailable: "钥匙串不可用，暂时无法确认",
};

/** 待确认的头程报价里，哪些原件没有提到税。扫描件要重新识别，所以逐份读取。 */
function useTaxUnstated(rows: RateEntry[]) {
  const [checked, setChecked] = useState<Record<string, boolean>>({});
  const next = rows.find(
    ({ status, draft, source: s }) =>
      status === "pending" &&
      draft.detail.kind === "freight" &&
      s.tool !== "xlsx" &&
      s.tool !== "manual" &&
      !(s.id in checked),
  )?.source.id;
  useEffect(() => {
    if (!next) return;
    async function read(id: string) {
      let unstated = false;
      try {
        const { text } = await inspectOriginal(id);
        unstated = !!text && !mentionsTax(text);
      } catch {
        // 读取失败的原因在核对页显示。
      }
      setChecked((all) => ({ ...all, [id]: unstated }));
    }
    void read(next);
  }, [next]);
  return checked;
}

function RateTable({
  rows,
  pending,
  disabled,
  open,
}: {
  rows: RateEntry[];
  pending: boolean;
  disabled: boolean;
  open: (row: RateEntry) => void;
}) {
  const taxUnstated = useTaxUnstated(rows);
  return (
    <div
      role="region"
      aria-label="报价与费率明细"
      tabIndex={0}
      className="min-w-0 overflow-x-auto rounded-lg border focus-visible:ring-2 focus-visible:ring-ring"
    >
      <table className="w-full table-fixed text-left text-sm leading-6 tabular-nums">
        <caption className="sr-only">
          {pending ? "待确认报价与费率" : "已确认报价与费率"}
        </caption>
        <thead className="bg-muted/60">
          <tr>
            <th scope="col" className="px-3 py-2 font-medium">
              渠道或费率
            </th>
            <th scope="col" className="px-3 py-2 font-medium">
              计费与时效
            </th>
            <th scope="col" className="px-3 py-2 font-medium">
              生效期
            </th>
            <th scope="col" className="w-28 px-3 py-2 font-medium">
              核对与追溯
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr
              key={r.id}
              className="border-t align-top break-words hover:bg-muted/30"
            >
              <th scope="row" className="p-3 font-medium">
                {entryName(r)}
                <span className="block text-xs font-normal break-all text-muted-foreground">
                  {r.source.name}
                </span>
              </th>
              <td className="p-3">
                <RateSummary
                  detail={r.draft.detail}
                  taxUnstated={taxUnstated[r.source.id]}
                />
              </td>
              <td className="p-3">
                <time className="inline-block">{r.draft.effectiveFrom}</time> 至{" "}
                <time className="inline-block">{r.draft.effectiveTo}</time>
              </td>
              <td className="p-3">
                <div className="grid justify-items-start gap-2">
                  <Badge
                    variant={
                      r.status === "active"
                        ? "default"
                        : r.status === "expiring"
                          ? "secondary"
                          : "outline"
                    }
                  >
                    {statusNames[r.status]}
                  </Badge>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={disabled}
                    onClick={() => open(r)}
                  >
                    {pending ? "核对报价" : "查看详情"}
                  </Button>
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function RateLibrary({
  onOpenSettings,
}: {
  onOpenSettings: (page: SettingsPage) => void;
}) {
  const [lib, setLib] = useState<RateLibraryData>();
  const [tab, setTab] = useState<Tab>("freight");
  const [view, setView] = useState<View>({ page: "list" });
  const [loading, setLoading] = useState(true);
  const [binding, setBinding] = useState(false);
  const [bindPrompt, setBindPrompt] = useState(false);
  const [error, setError] = useState("");
  const [bindError, setBindError] = useState("");
  const [notice, setNotice] = useState("");
  const [announcement, setAnnouncement] = useState("");
  /** 最近一次写入草稿的识别，录入页据此换成空白，避免同一份原文再存一次。 */
  const [drafted, setDrafted] = useState("");
  /** 识别写入了草稿，但当时不能重新读取，等回到列表再读。 */
  const unread = useRef(false);
  const seq = useRef(0);
  const container = useRef<HTMLElement>(null);
  /** 识别报价的「停止」，结束后是结果文字。 */
  const run = useRef<HTMLElement>(null);
  const focusRun = useRef(false);
  const guard = useGuardedNavigation();
  const saving = useNavigationSaving();
  useUnsavedChanges({ dirty: false, busy: binding, save: async () => false });

  const load = useCallback(async (message = "") => {
    const request = ++seq.current;
    unread.current = false;
    setLoading(true);
    setError("");
    setNotice(message);
    try {
      const data = await listRates();
      if (request !== seq.current) return false;
      setLib(data);
      return true;
    } catch (e) {
      if (request === seq.current)
        setError(
          (message ? message + " 刷新失败，请重试读取。" : "") +
            rateError(e, "无法读取费率库，请重试。"),
        );
      return false;
    } finally {
      if (request === seq.current) setLoading(false);
    }
  }, []);
  useEffect(() => {
    void load();
    return () => {
      seq.current++;
    };
  }, [load]);

  function show(next: View, section: Tab = tab) {
    setView(next);
    setTab(section);
    setBindPrompt(false);
    setBindError("");
    setNotice("");
    if (unread.current && next.page === "list" && section !== "impact")
      void load();
    requestAnimationFrame(() => {
      if (!fillingOutside(container.current)) container.current?.focus();
    });
  }
  async function reload(section: Tab, message: string) {
    unread.current = false; // 下面就会读取，不用读两次。
    show({ page: "list" }, section);
    return load(message);
  }
  const jobs = useAgentJobs([], (job) => {
    if (job.kind !== "quote") return;
    setAnnouncement(`报价识别：${jobResult(job)}。`);
    focusRun.current = !!container.current?.contains(document.activeElement);
    // 重新读取会清空正在填的内容，只在列表和识别期间锁住的录入页自动读取。
    const idle =
      view.page === "list"
        ? tab !== "impact"
        : view.page === "edit" && !view.entry;
    if (job.status !== "succeeded") return;
    if (idle) {
      setDrafted(job.id);
      void load();
    } else unread.current = true;
  });
  // 原来的焦点随对话框、停止按钮或录入页消失时，交给识别状态。
  useEffect(() => {
    if (!focusRun.current) return;
    focusRun.current = false;
    if (document.activeElement === document.body) run.current?.focus();
  });

  async function bind() {
    if (binding) return;
    setBinding(true);
    setBindError("");
    try {
      await bindRateOwner();
      await reload(tab, "已绑定本机负责人。");
    } catch (e) {
      setBindError(rateError(e, "绑定失败，请检查系统钥匙串权限后重试。"));
    } finally {
      setBinding(false);
    }
  }

  const pending = lib?.pendingCount ?? 0;
  const expiring = lib?.expiringCount ?? 0;
  const legacyExpiring =
    lib?.legacy.filter((r) => r.windowStatus === "expiring").length ?? 0;
  const open = (entry: RateEntry) => show({ page: "detail", entry });
  const back = () => guard(() => show({ page: "list" }));
  const blocked = !!error || loading;
  return (
    <section
      ref={container}
      tabIndex={-1}
      aria-label="物流费率库"
      className="grid min-w-0 gap-4 text-sm outline-none"
    >
      <p aria-live="polite" className="sr-only">
        {announcement}
      </p>
      {jobs.running?.kind !== "quote" && <AgentReadError jobs={jobs} />}
      <QuoteRun
        jobs={jobs}
        showResult={!!lib && (tab === "freight" || tab === "pending")}
        focusRef={run}
        openDrafts={
          view.page === "list" && tab === "pending"
            ? undefined
            : () => guard(() => void reload("pending", ""))
        }
      />
      {loading && <p role="status">正在读取费率库…</p>}
      {error && (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-3 rounded-md bg-destructive/10 p-4 text-destructive"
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
      )}
      {notice && !blocked && (
        <p role="status" className="rounded-lg bg-muted p-3">
          {notice}
        </p>
      )}
      {lib && (
        <>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div
              role="group"
              aria-label="费率分区"
              className="flex flex-wrap gap-1"
            >
              {sections
                .concat(lib.legacy.length || tab === "legacy" ? ["legacy"] : [])
                .map((section) => (
                  <Button
                    key={section}
                    type="button"
                    variant={tab === section ? "secondary" : "ghost"}
                    aria-pressed={tab === section}
                    disabled={saving || blocked}
                    onClick={() => guard(() => show({ page: "list" }, section))}
                  >
                    {labels[section]}
                    {section === "pending" && (
                      <Badge variant={pending ? "default" : "outline"}>
                        {pending}
                      </Badge>
                    )}
                  </Button>
                ))}
            </div>
            {view.page === "list" && (
              <Button
                type="button"
                variant="outline"
                disabled={blocked || saving}
                onClick={() => void load()}
              >
                <RefreshCw aria-hidden="true" />
                刷新
              </Button>
            )}
          </div>
          {view.page === "list" && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-muted-foreground">
                    {lib.today} · 仅本机
                  </span>
                  <Badge variant="outline">{accessLabel[lib.access]}</Badge>
                  {lib.access === "unbound" && !bindPrompt && (
                    <Button
                      type="button"
                      variant="link"
                      className="px-1"
                      disabled={blocked}
                      onClick={() => setBindPrompt(true)}
                    >
                      绑定负责人
                    </Button>
                  )}
                </div>
                {(tab === "freight" ||
                  tab === "pending" ||
                  tab === "fulfillment" ||
                  tab === "storage") && (
                  <Button
                    type="button"
                    disabled={blocked || saving}
                    onClick={() =>
                      show({
                        page: "edit",
                        kind: tab === "pending" ? "freight" : tab,
                      })
                    }
                  >
                    <Plus aria-hidden="true" />
                    {tab === "freight" || tab === "pending"
                      ? "录入报价"
                      : "新增费率"}
                  </Button>
                )}
              </div>
              {bindPrompt && lib.access === "unbound" && (
                <div className="grid gap-3 rounded-lg border p-4">
                  <p>
                    仅限物流负责人操作。确认后，此库只接受当前系统账户钥匙串中的凭据。复制数据库不会转移确认权限。当前不支持自行换绑，请妥善保管系统账户。
                  </p>
                  {bindError && (
                    <p role="alert" className="text-destructive">
                      {bindError}
                    </p>
                  )}
                  <div className="flex flex-wrap gap-3">
                    <Button
                      variant="outline"
                      type="button"
                      disabled={binding}
                      onClick={() => {
                        setBindPrompt(false);
                        setBindError("");
                      }}
                    >
                      取消
                    </Button>
                    <Button
                      type="button"
                      disabled={blocked}
                      aria-disabled={binding}
                      onClick={() => void bind()}
                    >
                      {binding ? "绑定中…" : "确认绑定本机"}
                    </Button>
                  </div>
                </div>
              )}
              {legacyExpiring > 0 && tab !== "legacy" && (
                <div className="flex flex-wrap items-center gap-2 rounded-lg border bg-muted/40 px-4 py-2">
                  <CalendarClock className="size-4" aria-hidden="true" />有{" "}
                  {legacyExpiring} 条旧版费率将在 {lib.policy.remindDays}{" "}
                  天内到期。
                  <Button
                    type="button"
                    variant="link"
                    disabled={blocked || saving}
                    onClick={() => show({ page: "list" }, "legacy")}
                  >
                    查看即将到期的旧版费率
                  </Button>
                </div>
              )}
              {expiring > 0 && tab !== "expiring" && (
                <div className="flex flex-wrap items-center gap-2 rounded-lg border bg-muted/40 px-4 py-2">
                  <CalendarClock className="size-4" aria-hidden="true" />
                  <span>
                    有 {expiring} 条报价或费率将在 {lib.policy.remindDays}{" "}
                    天内到期。
                  </span>
                  <Button
                    type="button"
                    variant="link"
                    disabled={blocked || saving}
                    onClick={() => show({ page: "list" }, "expiring")}
                  >
                    查看即将到期
                  </Button>
                </div>
              )}
            </>
          )}
          {view.page === "list" && tab === "legacy" && !(blocked && notice) ? (
            <LegacyRates
              lib={lib}
              disabled={blocked || saving}
              open={(rate, action) => show({ page: "legacy", rate, action })}
            />
          ) : view.page === "list" &&
            tab !== "impact" &&
            tab !== "legacy" &&
            !(blocked && notice) ? (
            <RatePages
              key={tab}
              lib={lib}
              scope={tab}
              disabled={blocked || saving}
            >
              {(rows) => (
                <Listing
                  tab={tab}
                  rows={rows}
                  open={open}
                  disabled={blocked || saving}
                />
              )}
            </RatePages>
          ) : blocked ? (
            <p className="text-muted-foreground">请在刷新完成后继续操作。</p>
          ) : view.page === "legacy" ? (
            <RetireLegacy
              rate={view.rate}
              action={view.action}
              back={back}
              saved={() =>
                reload(
                  "legacy",
                  view.action === "void"
                    ? "已作废旧版费率。"
                    : "已缩短旧版费率生效期。",
                )
              }
            />
          ) : view.page === "edit" ? (
            <RateEditor
              key={drafted}
              kind={view.kind}
              entry={view.entry}
              lib={lib}
              back={back}
              saved={() => reload("pending", "已保存到待确认。")}
              jobs={jobs}
              onQuoteStarted={(job) => {
                jobs.started(job);
                setAnnouncement("内置 Agent 已开始识别报价。");
                focusRun.current = true;
              }}
              onOpenSettings={onOpenSettings}
            />
          ) : view.page === "detail" ? (
            <RateHistory
              key={view.entry.id + ":" + view.entry.version}
              entry={view.entry}
              lib={lib}
              back={back}
              open={open}
              edit={() =>
                show({
                  page: "edit",
                  kind: view.entry.draft.detail.kind,
                  entry: view.entry,
                })
              }
              impact={() =>
                show({ page: "list", rateId: view.entry.id }, "impact")
              }
              confirmed={() =>
                reload(
                  view.entry.draft.detail.kind,
                  "已确认，按生效期参与计算。可在变动影响中查看引用旧版本的产品。",
                )
              }
            />
          ) : (
            <RatePages
              lib={lib}
              scope="impact"
              rateId={view.rateId}
              disabled={saving}
            >
              {(entries) => (
                <RateImpact
                  entries={entries}
                  today={lib.today}
                  initialId={view.rateId}
                />
              )}
            </RatePages>
          )}
        </>
      )}
    </section>
  );
}

function Listing({
  tab,
  rows,
  open,
  disabled,
}: {
  tab: Exclude<Tab, "impact" | "legacy">;
  rows: RateEntry[];
  disabled: boolean;
  open: (entry: RateEntry) => void;
}) {
  return rows.length ? (
    <div className="grid min-w-0 gap-3">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-base font-medium">{labels[tab]}</h2>
        <p className="text-muted-foreground">
          {tab === "pending"
            ? "请对照原件核对，未确认的记录不参与成本试算。"
            : "结束日不计入生效期，详情中可追溯原件与历史。"}
        </p>
      </div>
      {disabled && (
        <p className="text-muted-foreground">
          以下是上次读取的记录，刷新成功后可继续操作。
        </p>
      )}
      <RateTable
        rows={rows}
        pending={tab === "pending"}
        disabled={disabled}
        open={open}
      />
    </div>
  ) : (
    <Card>
      <CardContent className="grid justify-items-center gap-2 py-5 text-center">
        <Truck aria-hidden="true" className="size-6 text-muted-foreground" />
        <h2 className="text-base font-medium">{empty[tab]}</h2>
        <p className="max-w-lg leading-6 text-muted-foreground">
          {tab === "freight"
            ? "录入 Excel、图片、PDF 或粘贴报价文字。负责人核对后，这里会显示各渠道的报价、生效期和价格走势。"
            : tab === "pending"
              ? "录入的报价和费率会先保存在这里。"
              : tab === "expiring"
                ? "可以返回各类费率查看历史。"
                : "新增费率并由负责人核对，确认后才参与成本计算。"}
        </p>
      </CardContent>
    </Card>
  );
}
