import {
  Fragment,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { DateTimeField } from "@/components/ui/date-time-field";
import { Input, Textarea } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import {
  useGuardedNavigation,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import { localDateValue } from "@/lib/business";
import { isDateValue } from "@/lib/date-input";
import {
  CHECKS,
  actorLabel,
  decideP2,
  errorText,
  getCalculation,
  getEvidence,
  getShortlist,
  listBoard,
  loadDefaultRules,
  overrideRule,
  revokeOverride,
  ruleLabels,
  type BoardCard,
  type Check,
  type Evidence,
  type CalculationRecord,
  type LineView,
  type Metric,
  type P2Decision,
  type RiskView,
  type RuleCell,
  type RuleKey,
  type ShortlistRow,
  type ShortlistView,
} from "@/lib/amazon-ops";

const statusLabels: Record<RuleCell["status"], string> = {
  pass: "通过",
  review: "人工判断",
  pending: "待处理",
  exclude: "排除",
  missing: "缺数据",
  error: "数据有误",
  unavailable: "规则不可用",
  notApplicable: "不适用",
};

const conclusionLabels: Record<ShortlistRow["conclusion"]["status"], string> = {
  pass: "硬门槛通过",
  review: "需人工判断",
  pending: "待处理",
  exclude: "排除",
};

const tierLabels: Record<string, string> = {
  midLarge: "中大市场",
  small: "小市场",
  micro: "微小市场",
};

const p2Labels: Record<P2Decision, string> = {
  exclude: "排除",
  continueWithConditions: "有条件继续",
  needMoreInfo: "补资料",
};

/** 标红的门槛：规则排除或须人工判断，且没有生效的放行。 */
function failing(cell: RuleCell) {
  return (
    (cell.status === "exclude" || cell.status === "review") &&
    (!cell.override || cell.override.stale)
  );
}

const bandLabels: Record<string, string> = {
  review: "需人工判断",
  exclude: "超上限",
};

/** 垄断系数带区间文字，不只靠颜色区分。 */
function share(value: { ratio: string; band: string }) {
  const band = bandLabels[value.band];
  return band ? `${percent(value.ratio)}（${band}）` : percent(value.ratio);
}

/** 各门槛读取的指标，出处面板逐条列出它们的来源。 */
const RULE_INPUTS: Record<RuleKey, string[]> = {
  market: ["top100_monthly_units", "rank5_monthly_units"],
  concentration: [
    "listing_top3_units",
    "listing_top100_units",
    "brand_top3_units",
    "brand_top100_units",
    "seller_top3_units",
    "seller_top100_units",
  ],
  cpc: ["price", "core_keyword_cpc"],
  amazonRetail: ["amazon_retail_top5", "amazon_basics_in_head", "vc_in_head"],
  risk: [],
  finance: [],
};

function ruleFocus(row: ShortlistRow, rule: RuleKey, label: string): Focus {
  return {
    kind: "rule",
    label,
    cell: row.rules[rule],
    inputs: RULE_INPUTS[rule]
      .map((name) => row.metrics[name])
      .filter((metric): metric is Metric => Boolean(metric)),
  };
}

/** 数值带单位：用写入时记录的单位；没写单位时按指标约定的写法，`{}` 为数值。 */
function withUnit(metric: Metric, fallback: string, value = metric.value) {
  return metric.unit
    ? `${value} ${metric.unit}`
    : fallback.replace("{}", value);
}

function count(text: string) {
  const value = Number(text);
  return Number.isFinite(value) ? value.toLocaleString("en-US") : text;
}

function percent(text: string) {
  const value = Number(text) * 100;
  return Number.isFinite(value) ? `${Number(value.toFixed(1))}%` : text;
}

function shortTime(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

type Focus =
  | { kind: "metric"; label: string; metric: Metric }
  | { kind: "rule"; label: string; cell: RuleCell; inputs: Metric[] }
  | { kind: "check"; label: string; check: Check }
  | { kind: "risk"; label: string; risk: RiskView };

/** 选品任务：只列出已有候选产品的任务。 */
type Tasks =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | {
      kind: "ready";
      tasks: BoardCard[];
    };

export function Shortlist() {
  const [tasks, setTasks] = useState<Tasks>({ kind: "loading" });
  const [taskId, setTaskId] = useState("");
  const [asOf, setAsOf] = useState(localDateValue());
  const [view, setView] = useState<ShortlistView | null>(null);
  const [loadError, setLoadError] = useState("");
  const [loading, setLoading] = useState(false);
  const [focus, setFocus] = useState<Focus | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const openFocus = useCallback((next: Focus) => {
    opener.current = document.activeElement as HTMLElement | null;
    setFocus(next);
  }, []);
  const closeFocus = () => {
    setFocus(null);
    if (opener.current?.isConnected) opener.current.focus();
  };
  const guard = useGuardedNavigation();
  const request = useRef(0);

  const loadTasks = useCallback(async () => {
    setTasks({ kind: "loading" });
    try {
      const board = (await listBoard()).filter((card) => card.candidates > 0);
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

  const load = useCallback(async () => {
    const current = ++request.current;
    if (!taskId || !isDateValue(asOf)) {
      setLoading(false);
      return;
    }
    setLoading(true);
    setLoadError("");
    try {
      const next = await getShortlist(taskId, asOf);
      if (current !== request.current) return;
      setView(next);
    } catch (error) {
      if (current !== request.current) return;
      setLoadError(errorText(error));
    } finally {
      if (current === request.current) setLoading(false);
    }
  }, [taskId, asOf]);

  useEffect(() => {
    void loadTasks();
  }, [loadTasks]);

  useEffect(() => {
    void load();
  }, [load]);

  const selected =
    tasks.kind === "ready"
      ? tasks.tasks.find((t) => t.id === taskId)
      : undefined;
  const current = view && view.taskId === taskId ? view : null;

  return (
    <div className="space-y-5">
      <p className="max-w-3xl text-sm leading-6 text-muted-foreground">
        按选品约束初筛。打勾由 Agent
        判断并附理由，市场分层和竞争硬指标由平台按参数表计算；点任一数字可查看出处。标红项不会删除，人可以写理由放行；数据变化后放行自动失效。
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
        </div>
      ) : (
        <>
          <ParamBar
            tasks={tasks.tasks}
            taskId={taskId}
            asOf={asOf}
            loading={loading}
            onTask={(id) =>
              guard(() => {
                setFocus(null);
                setTaskId(id);
              })
            }
            onAsOf={(value) =>
              guard(() => {
                setFocus(null);
                setAsOf(value);
              })
            }
            onRefresh={() => guard(() => void load())}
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
                {isDateValue(asOf)
                  ? `正在读取「${selected?.title ?? ""}」的简化表…`
                  : "请填写有效的计划发货日期。"}
              </p>
            )
          ) : (
            <>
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
                <RulesUnavailable view={current} onLoaded={load} />
              )}
              <Legend />
              <MainTable view={current} onFocus={openFocus} />
              <GateTable view={current} onFocus={openFocus} onChanged={load} />
              {focus && <Provenance focus={focus} onClose={closeFocus} />}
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
  onTask,
  onAsOf,
  onRefresh,
}: {
  tasks: BoardCard[];
  taskId: string;
  asOf: string;
  loading: boolean;
  onTask: (id: string) => void;
  onAsOf: (value: string) => void;
  onRefresh: () => void;
}) {
  const id = useId();
  return (
    <Card className="shadow-none">
      <CardContent className="space-y-3">
        <div className="grid gap-3 lg:grid-cols-[minmax(0,2fr)_minmax(15rem,1fr)_minmax(0,1fr)_minmax(0,1fr)_auto] lg:items-end">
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
          <div className="space-y-1.5">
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
              value=""
              options={[{ value: "", label: "暂无头程报价" }]}
              disabled
              onValueChange={() => {}}
            />
          </div>
          <div className="space-y-1.5">
            <label htmlFor={`${id}-daily`} className="text-sm font-medium">
              目标日销（算压款）
            </label>
            <Input
              id={`${id}-daily`}
              aria-describedby={`${id}-cost`}
              inputMode="numeric"
              disabled
              placeholder="—"
            />
          </div>
          <Button variant="outline" onClick={onRefresh} disabled={loading}>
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
          门槛按计划发货日期当天生效的规则参数计算。头程渠道和目标日销只用于成本列，成本引擎（#59）接入前不可选，成本列显示「未计算」。
        </p>
      </CardContent>
    </Card>
  );
}

function RulesUnavailable({
  view,
  onLoaded,
}: {
  view: ShortlistView;
  onLoaded: () => Promise<void>;
}) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (confirming) keep.current?.focus();
  }, [confirming]);
  const shown = view.rulesUnavailable.slice(0, 3);
  const more = view.rulesUnavailable.length - shown.length;
  return (
    <div
      role="alert"
      className="space-y-3 rounded-md border border-destructive/30 bg-destructive/10 p-4 text-sm leading-6"
    >
      <p className="font-medium">
        {view.asOf} 没有可用的选品规则参数，门槛暂不判断。
      </p>
      <ul className="list-disc pl-5">
        {shown.map((reason) => (
          <li key={reason}>{reason}</li>
        ))}
        {more > 0 && <li>另有 {more} 条参数同样不可用。</li>}
      </ul>
      {view.canLoadDefaults ? (
        confirming ? (
          <div className="space-y-2">
            <p>
              将把选品约束 V1.1
              的默认值以「已生效」写入参数表，自今天起长期有效，只补还没有的参数，记录为本机确认。之后可按生效期修改。
            </p>
            <div className="flex flex-wrap gap-2">
              <Button
                ref={keep}
                variant="outline"
                disabled={busy}
                onClick={() => setConfirming(false)}
              >
                取消
              </Button>
              <Button
                aria-disabled={busy}
                onClick={async () => {
                  if (busy) return;
                  setBusy(true);
                  setError("");
                  try {
                    await loadDefaultRules();
                    await onLoaded();
                  } catch (failure) {
                    setError(errorText(failure));
                    setBusy(false);
                  }
                }}
              >
                {busy ? "正在载入…" : "确认载入"}
              </Button>
            </div>
          </div>
        ) : (
          <Button onClick={() => setConfirming(true)}>
            载入 V1.1 默认规则
          </Button>
        )
      ) : (
        <p>
          参数表里已有这些键，但在该日期过期、尚未生效或有冲突，请调整计划发货日期或修正参数。
        </p>
      )}
      {error && <p className="text-destructive">载入失败：{error}</p>}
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
      <span>✓ / ✗ = Agent 打勾，点开看理由</span>
      <span>成本列在成本引擎（#59）接入前显示「未计算」，不填假数</span>
    </p>
  );
}

function NumberButton({
  children,
  label,
  danger = false,
  onClick,
}: {
  children: ReactNode;
  label: string;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={`${label}：查看出处`}
      className={`rounded-sm px-1 text-left underline decoration-dotted underline-offset-4 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring/40 ${danger ? "text-destructive" : ""}`}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

const missingCell = <span className="text-muted-foreground">—</span>;
const uncalculated = <span className="text-muted-foreground">未计算</span>;

function MetricCell({
  row,
  name,
  label,
  unit = "{}",
  format = (value: string) => value,
  onFocus,
}: {
  row: ShortlistRow;
  name: string;
  label: string;
  /** 没写单位时的约定写法，`{}` 为数值。 */
  unit?: string;
  format?: (value: string) => string;
  onFocus: (focus: Focus) => void;
}) {
  const metric = row.metrics[name];
  if (!metric) return missingCell;
  const text = withUnit(metric, unit, format(metric.value));
  return (
    <NumberButton
      label={`${row.title} ${label} ${text}`}
      onClick={() =>
        onFocus({ kind: "metric", label: `${row.title} · ${label}`, metric })
      }
    >
      {text}
    </NumberButton>
  );
}

const COST_COLUMNS = [
  "头程",
  "FBA 配送费",
  "月仓储费",
  "关税",
  "到岸成本",
  "毛利率",
  "ROI",
  "压款估算",
  "采购价上限",
];

const th = "px-3 py-2 text-left text-xs font-medium whitespace-nowrap";
const td = "px-3 py-2 align-top whitespace-nowrap";
/** 允许折行的单元格；不与 `td` 叠用，避免两条 white-space 规则互相覆盖。 */
const tdWrap = "px-3 py-2 align-top";

function MainTable({
  view,
  onFocus,
}: {
  view: ShortlistView;
  onFocus: (focus: Focus) => void;
}) {
  return (
    <section aria-labelledby="shortlist-main" className="space-y-2">
      <h2 id="shortlist-main" className="text-base font-semibold">
        选品简化表
      </h2>
      <div className="overflow-x-auto rounded-md border">
        <table className="w-full border-collapse text-sm">
          <thead className="bg-muted/60">
            <tr className="border-b">
              <th scope="colgroup" colSpan={4} className={`${th} text-center`}>
                基本信息
              </th>
              <th scope="colgroup" colSpan={6} className={`${th} text-center`}>
                手册六项
              </th>
              <th scope="colgroup" colSpan={7} className={`${th} text-center`}>
                硬指标（平台计算）
              </th>
              <th
                scope="colgroup"
                colSpan={COST_COLUMNS.length}
                className={`${th} text-center`}
              >
                成本（淡季 / 旺季）
              </th>
              <th scope="col" rowSpan={2} className={th}>
                结论
              </th>
            </tr>
            <tr className="border-b">
              <th scope="col" className={th}>
                #
              </th>
              <th scope="col" className={th}>
                品名
              </th>
              <th scope="col" className={th}>
                ASIN
              </th>
              <th scope="col" className={th}>
                1688 价
              </th>
              {CHECKS.map(([code, label]) => (
                <th key={code} scope="col" className={th}>
                  {label}
                </th>
              ))}
              <th scope="col" className={th}>
                月销
              </th>
              <th scope="col" className={th}>
                售价
              </th>
              <th scope="col" className={th}>
                重量
              </th>
              <th scope="col" className={th}>
                尺寸
              </th>
              <th scope="col" className={th}>
                尺寸分段
              </th>
              <th scope="col" className={th}>
                垄断·Listing
              </th>
              <th scope="col" className={th}>
                CPC×倍数
              </th>
              {COST_COLUMNS.map((label) => (
                <th key={label} scope="col" className={th}>
                  {label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {view.rows.map((row, index) => {
              const concentration = row.rules.concentration;
              const cpc = row.rules.cpc;
              const size = ["length", "width", "height"]
                .map((name) => row.metrics[name])
                .filter(Boolean);
              return (
                <tr key={row.id} className="border-b last:border-0">
                  <td className={td}>{index + 1}</td>
                  <td className={`${tdWrap} min-w-32 max-w-56`}>{row.title}</td>
                  <td className={`${td} font-mono text-xs`}>{row.asin}</td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="purchase_price"
                      label="1688 价"
                      unit="¥{}"
                      onFocus={onFocus}
                    />
                  </td>
                  {CHECKS.map(([code, label]) => {
                    const check = row.checks.find((c) => c.code === code);
                    return (
                      <td key={code} className={td}>
                        {check ? (
                          <NumberButton
                            label={`${row.title} ${label} ${check.passed ? "符合" : "不符合"}`}
                            onClick={() =>
                              onFocus({
                                kind: "check",
                                label: `${row.title} · ${label}`,
                                check,
                              })
                            }
                          >
                            {check.passed ? "✓" : "✗"}
                          </NumberButton>
                        ) : (
                          missingCell
                        )}
                      </td>
                    );
                  })}
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="monthly_units"
                      label="月销"
                      format={count}
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="price"
                      label="售价"
                      unit="${}"
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    <MetricCell
                      row={row}
                      name="weight"
                      label="重量"
                      unit="{}g"
                      onFocus={onFocus}
                    />
                  </td>
                  <td className={td}>
                    {size.length === 3 ? (
                      <NumberButton
                        label={`${row.title} 尺寸`}
                        onClick={() =>
                          onFocus({
                            kind: "metric",
                            label: `${row.title} · 尺寸（长）`,
                            metric: size[0],
                          })
                        }
                      >
                        {size.map((m) => m.value).join("×")}{" "}
                        {size[0].unit || "cm"}
                      </NumberButton>
                    ) : (
                      missingCell
                    )}
                  </td>
                  <td className={td}>{uncalculated}</td>
                  <td className={td}>
                    {concentration.details?.listing ? (
                      <NumberButton
                        label={`${row.title} Listing 口径垄断系数`}
                        danger={
                          failing(concentration) &&
                          ["exclude", "review"].includes(
                            concentration.details.listing.band,
                          )
                        }
                        onClick={() =>
                          onFocus(
                            ruleFocus(
                              row,
                              "concentration",
                              `${row.title} · 垄断系数`,
                            ),
                          )
                        }
                      >
                        {share(concentration.details.listing)}
                      </NumberButton>
                    ) : (
                      missingCell
                    )}
                  </td>
                  <td className={td}>
                    {cpc.details?.cpcMultiple ? (
                      <NumberButton
                        label={`${row.title} CPC×倍数`}
                        danger={failing(cpc)}
                        onClick={() =>
                          onFocus(ruleFocus(row, "cpc", `${row.title} · CPC`))
                        }
                      >
                        ${cpc.details.cpcMultiple}
                      </NumberButton>
                    ) : (
                      missingCell
                    )}
                  </td>
                  {COST_COLUMNS.map((label) => (
                    <td key={label} className={td}>
                      {uncalculated}
                    </td>
                  ))}
                  <td className={td}>
                    <ConclusionText row={row} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function ConclusionText({ row }: { row: ShortlistRow }) {
  const { status } = row.conclusion;
  return (
    <span
      className={
        status === "exclude" || status === "review"
          ? "text-destructive"
          : status === "pending"
            ? "text-muted-foreground"
            : ""
      }
    >
      {conclusionLabels[status]}
    </span>
  );
}

function RuleButton({
  row,
  rule,
  children,
  onFocus,
}: {
  row: ShortlistRow;
  rule: RuleKey;
  children: ReactNode;
  onFocus: (focus: Focus) => void;
}) {
  const cell = row.rules[rule];
  const plain =
    cell.status === "missing" ||
    cell.status === "error" ||
    cell.status === "unavailable";
  return (
    <div className="space-y-0.5">
      <NumberButton
        label={`${row.title} ${ruleLabels[rule]}`}
        danger={failing(cell)}
        onClick={() =>
          onFocus(ruleFocus(row, rule, `${row.title} · ${ruleLabels[rule]}`))
        }
      >
        {plain ? statusLabels[cell.status] : children}
      </NumberButton>
      {cell.override && (
        <p className="text-xs text-muted-foreground">
          {cell.override.stale ? "放行已失效" : "已放行"}
        </p>
      )}
    </div>
  );
}

type Editing =
  | { kind: "override"; rowId: string }
  | { kind: "p2"; rowId: string; riskId: string }
  | null;

function GateTable({
  view,
  onFocus,
  onChanged,
}: {
  view: ShortlistView;
  onFocus: (focus: Focus) => void;
  onChanged: () => Promise<void>;
}) {
  const [editing, setEditing] = useState<Editing>(null);
  const opener = useRef<HTMLElement | null>(null);
  const edit = (next: Editing) => {
    opener.current = document.activeElement as HTMLElement | null;
    setRowError(null);
    setEditing(next);
  };
  const close = () => {
    setEditing(null);
    if (opener.current?.isConnected) opener.current.focus();
  };
  const [rowError, setRowError] = useState<{
    rowId: string;
    message: string;
  } | null>(null);
  const [busyId, setBusyId] = useState("");
  return (
    <section aria-labelledby="shortlist-gates" className="space-y-2">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 id="shortlist-gates" className="text-base font-semibold">
          市场与竞争硬门槛
        </h2>
        <p className="text-xs text-muted-foreground">
          排除项不进入综合评分；需人工判断的项由人确认或放行；P2
          风险未判定前结论保持待处理。阈值取计划发货日期当天生效的规则参数。
        </p>
      </div>
      <div className="overflow-x-auto rounded-md border">
        <table className="w-full border-collapse text-sm">
          <thead className="bg-muted/60">
            <tr className="border-b">
              <th scope="col" className={th}>
                品名
              </th>
              <th scope="col" className={th}>
                市场分层（Top100 月销）
              </th>
              <th scope="col" className={th}>
                Top5 目标月销
              </th>
              <th scope="col" className={th}>
                垄断 L / 品牌 / 卖家
              </th>
              <th scope="col" className={th}>
                CPC×倍数 vs 售价
              </th>
              <th scope="col" className={th}>
                自营 Top5
              </th>
              <th scope="col" className={th}>
                风险分级
              </th>
              <th scope="col" className={th}>
                结论
              </th>
            </tr>
          </thead>
          <tbody>
            {view.rows.map((row) => {
              const r = row.rules;
              const market = r.market.details;
              const conc = r.concentration.details;
              const cpc = r.cpc.details;
              const retail = r.amazonRetail.details;
              const pendingP2 = row.risks.filter(
                (risk) =>
                  risk.level === "P2" &&
                  (risk.decision === "undecided" ||
                    risk.decision === "needMoreInfo"),
              );
              // 一条门槛同时只有一条放行；失效的放行须先撤销。
              const releasable = (Object.keys(ruleLabels) as RuleKey[]).filter(
                (rule) =>
                  !r[rule].override &&
                  (rule === "risk"
                    ? row.risks.some(
                        (risk) =>
                          (risk.level === "P0" || risk.level === "P1") &&
                          risk.status === "exclude",
                      )
                    : failing(r[rule])),
              );
              const overrides = (Object.keys(ruleLabels) as RuleKey[])
                .map((rule) => r[rule].override)
                .filter((o): o is NonNullable<typeof o> => o !== null);
              const open = editing?.rowId === row.id;
              return (
                <Fragment key={row.id}>
                  <tr className="border-b">
                    <td className={`${tdWrap} min-w-32 max-w-48`}>
                      {row.title}
                    </td>
                    <td className={td}>
                      <RuleButton row={row} rule="market" onFocus={onFocus}>
                        {market &&
                          `${tierLabels[market.tier]} · ${count(market.top100Units)}`}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      {market && r.market.status === "pass" ? (
                        <NumberButton
                          label={`${row.title} Top5 目标月销`}
                          onClick={() =>
                            onFocus(
                              ruleFocus(
                                row,
                                "market",
                                `${row.title} · Top5 目标与情景`,
                              ),
                            )
                          }
                        >
                          {count(market.targetUnits)} 件
                        </NumberButton>
                      ) : (
                        missingCell
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-44`}>
                      <RuleButton
                        row={row}
                        rule="concentration"
                        onFocus={onFocus}
                      >
                        {conc &&
                          `${share(conc.listing)} / ${share(conc.brand)} / ${share(conc.seller)}`}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      <RuleButton row={row} rule="cpc" onFocus={onFocus}>
                        {cpc &&
                          `$${cpc.cpcMultiple} ${cpc.withinPrice ? "<" : "≥"} $${cpc.price}${cpc.lowPriceCapApplies ? ` · CPC $${cpc.cpc}` : ""}`}
                      </RuleButton>
                    </td>
                    <td className={td}>
                      <RuleButton
                        row={row}
                        rule="amazonRetail"
                        onFocus={onFocus}
                      >
                        {retail &&
                          `${retail.retailInTop5}${r.amazonRetail.status === "pass" ? "" : ` · ${statusLabels[r.amazonRetail.status]}`}`}
                      </RuleButton>
                    </td>
                    <td className={`${tdWrap} min-w-40`}>
                      {row.risks.length === 0 ? (
                        r.risk.status === "pass" ? (
                          "—"
                        ) : (
                          statusLabels[r.risk.status]
                        )
                      ) : (
                        <ul className="space-y-0.5">
                          {row.risks.map((risk) => (
                            <li key={risk.id}>
                              <NumberButton
                                label={`${row.title} 风险 ${risk.code}`}
                                danger={
                                  risk.status === "exclude" ||
                                  risk.status === "pending"
                                }
                                onClick={() =>
                                  onFocus({
                                    kind: "risk",
                                    label: `${row.title} · 风险 ${risk.code}`,
                                    risk,
                                  })
                                }
                              >
                                {risk.level ?? "未知级别"} {risk.code}
                                {risk.level === "P2" &&
                                risk.decision !== "undecided"
                                  ? ` · ${p2Labels[risk.decision as P2Decision]}`
                                  : ""}
                              </NumberButton>
                            </li>
                          ))}
                        </ul>
                      )}
                    </td>
                    <td className={`${tdWrap} min-w-64 max-w-96`}>
                      <div className="space-y-1">
                        <p>
                          <ConclusionText row={row} />
                          {row.conclusion.reasons.length > 0 && (
                            <span className="text-muted-foreground">
                              ：{row.conclusion.reasons.join("；")}
                            </span>
                          )}
                        </p>
                        <div className="flex flex-wrap gap-1.5">
                          {pendingP2.map((risk) => (
                            <Button
                              key={risk.id}
                              size="sm"
                              variant="outline"
                              aria-expanded={
                                editing?.kind === "p2" &&
                                editing.riskId === risk.id
                              }
                              onClick={() =>
                                edit({
                                  kind: "p2",
                                  rowId: row.id,
                                  riskId: risk.id,
                                })
                              }
                            >
                              {risk.decision === "needMoreInfo"
                                ? "重新判定"
                                : "去判定"}{" "}
                              {risk.code}
                            </Button>
                          ))}
                          {releasable.length > 0 && (
                            <Button
                              size="sm"
                              variant="outline"
                              aria-expanded={
                                open && editing.kind === "override"
                              }
                              onClick={() =>
                                edit({ kind: "override", rowId: row.id })
                              }
                            >
                              放行
                            </Button>
                          )}
                        </div>
                        {overrides.map((o) => (
                          <p
                            key={o.id}
                            className="text-xs text-muted-foreground"
                          >
                            {o.stale
                              ? `放行已失效（数据或规则已变化，撤销后重新判断）·${ruleLabels[o.rule]}`
                              : `已放行${ruleLabels[o.rule]}`}
                            ：{o.reason}（{actorLabel(o.updatedBy)} ·{" "}
                            {shortTime(o.updatedAt)}）{" "}
                            <button
                              type="button"
                              className="underline underline-offset-4 hover:text-foreground aria-disabled:opacity-50"
                              aria-disabled={busyId === o.id}
                              aria-label={`撤销放行${ruleLabels[o.rule]}`}
                              onClick={async () => {
                                if (busyId) return;
                                setBusyId(o.id);
                                setRowError(null);
                                try {
                                  await revokeOverride(o);
                                  await onChanged();
                                } catch (error) {
                                  setRowError({
                                    rowId: row.id,
                                    message: errorText(error),
                                  });
                                } finally {
                                  setBusyId("");
                                }
                              }}
                            >
                              撤销
                            </button>
                          </p>
                        ))}
                        {rowError?.rowId === row.id && (
                          <p role="alert" className="text-xs text-destructive">
                            {rowError.message}
                          </p>
                        )}
                      </div>
                    </td>
                  </tr>
                  {open && (
                    <tr className="border-b bg-muted/30">
                      <td colSpan={8} className="p-3">
                        {editing.kind === "override" ? (
                          <OverrideForm
                            row={row}
                            rules={releasable}
                            asOf={view.asOf}
                            onClose={close}
                            onSaved={async () => {
                              close();
                              await onChanged();
                            }}
                          />
                        ) : (
                          <P2Form
                            row={row}
                            risk={row.risks.find(
                              (risk) => risk.id === editing.riskId,
                            )!}
                            asOf={view.asOf}
                            onClose={close}
                            onSaved={async () => {
                              close();
                              await onChanged();
                            }}
                          />
                        )}
                      </td>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function OverrideForm({
  row,
  rules,
  asOf,
  onClose,
  onSaved,
}: {
  row: ShortlistRow;
  rules: RuleKey[];
  asOf: string;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const id = useId();
  const [rule, setRule] = useState<RuleKey>(rules[0]);
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    if (busy) return false;
    if (!reason.trim()) {
      setError("请填写放行理由。");
      return false;
    }
    setBusy(true);
    setError("");
    try {
      await overrideRule(row.id, rule, reason.trim(), asOf);
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
      return false;
    }
    await onSaved();
    return true;
  };
  useUnsavedChanges({
    dirty: reason.trim() !== "",
    busy,
    save,
    discard: onClose,
  });
  return (
    <form
      aria-labelledby={`${id}-title`}
      className="max-w-xl space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <p id={`${id}-title`} className="text-sm font-medium">
        放行「{row.title}」的标红门槛
      </p>
      <div className="space-y-1.5">
        <label id={`${id}-rule`} className="text-sm font-medium">
          门槛
        </label>
        <SelectField
          aria-labelledby={`${id}-rule`}
          value={rule}
          options={rules.map((key) => ({ value: key, label: ruleLabels[key] }))}
          onValueChange={(value) => setRule(value as RuleKey)}
        />
        {rule === "risk" && (
          <p className="text-xs text-muted-foreground">
            只解除 P0 / P1 风险的默认排除；P2 风险仍须逐条判定。
          </p>
        )}
      </div>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          放行理由（必填，写入审计日志）
        </label>
        <Textarea
          id={`${id}-reason`}
          autoFocus
          value={reason}
          aria-invalid={error !== "" && !reason.trim()}
          aria-describedby={error ? `${id}-error` : undefined}
          onChange={(event) => setReason(event.target.value)}
        />
      </div>
      {error && (
        <p id={`${id}-error`} role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        <Button type="submit" size="sm" aria-disabled={busy}>
          {busy ? "正在放行…" : "确认放行"}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={onClose}
        >
          取消
        </Button>
      </div>
    </form>
  );
}

function P2Form({
  row,
  risk,
  asOf,
  onClose,
  onSaved,
}: {
  row: ShortlistRow;
  risk: RiskView;
  asOf: string;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const id = useId();
  const [decision, setDecision] = useState<P2Decision | "">("");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    if (busy) return false;
    if (!decision || !reason.trim()) {
      setError(!decision ? "请选择判定结果。" : "请填写判定理由。");
      return false;
    }
    setBusy(true);
    setError("");
    try {
      await decideP2(risk, decision, reason.trim(), asOf);
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
      return false;
    }
    await onSaved();
    return true;
  };
  useUnsavedChanges({
    dirty: decision !== "" || reason.trim() !== "",
    busy,
    save,
    discard: onClose,
  });
  return (
    <form
      aria-labelledby={`${id}-title`}
      className="max-w-xl space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <p id={`${id}-title`} className="text-sm font-medium">
        判定「{row.title}」的 P2 风险 {risk.code}
      </p>
      {risk.note && (
        <p className="text-sm text-muted-foreground">Agent 备注：{risk.note}</p>
      )}
      <fieldset className="space-y-1.5">
        <legend className="text-sm font-medium">判定结果</legend>
        <div className="flex flex-wrap gap-4">
          {(Object.keys(p2Labels) as P2Decision[]).map((value, index) => (
            <label key={value} className="flex items-center gap-2 text-sm">
              <input
                type="radio"
                name={`${id}-decision`}
                value={value}
                autoFocus={index === 0}
                checked={decision === value}
                className="dark:scheme-dark"
                onChange={() => setDecision(value)}
              />
              {p2Labels[value]}
            </label>
          ))}
        </div>
        <p className="text-xs text-muted-foreground">
          「补资料」后仍不能进入报告，资料补齐后需再判定（由后续流程提供）。
        </p>
      </fieldset>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          判定理由（必填）
        </label>
        <Textarea
          id={`${id}-reason`}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
        />
      </div>
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        <Button type="submit" size="sm" aria-disabled={busy}>
          {busy ? "正在保存…" : "保存判定"}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={onClose}
        >
          取消
        </Button>
      </div>
    </form>
  );
}

type Source =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | { kind: "evidence"; evidence: Evidence }
  | { kind: "calculation"; calculation: CalculationRecord };

function Provenance({ focus, onClose }: { focus: Focus; onClose: () => void }) {
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    heading.current?.focus();
  }, [focus]);

  return (
    <Card className="shadow-none">
      <CardContent className="space-y-3 text-sm leading-6">
        <div className="flex items-start justify-between gap-3">
          <h3
            ref={heading}
            tabIndex={-1}
            className="font-semibold outline-none"
          >
            出处：{focus.label}
          </h3>
          <Button size="sm" variant="ghost" onClick={onClose}>
            关闭
          </Button>
        </div>
        {focus.kind === "metric" && <MetricSource metric={focus.metric} />}
        {focus.kind === "check" && (
          <>
            <p>
              {focus.check.passed ? "✓ 符合" : "✗ 不符合"}：{focus.check.reason}
            </p>
            <p className="text-muted-foreground">
              判断：{actorLabel(focus.check.updatedBy)} ·{" "}
              {shortTime(focus.check.updatedAt)}
            </p>
          </>
        )}
        {focus.kind === "risk" && (
          <>
            <p>
              级别：{focus.risk.level ?? "参数里没有该风险代码"}
              {focus.risk.note && `；备注：${focus.risk.note}`}
            </p>
            {focus.risk.decidedReason && (
              <p>
                判定：
                {p2Labels[focus.risk.decision as P2Decision] ??
                  focus.risk.decision}
                ，理由：
                {focus.risk.decidedReason}
              </p>
            )}
            <p className="text-muted-foreground">
              标记：{actorLabel(focus.risk.updatedBy)} ·{" "}
              {shortTime(focus.risk.updatedAt)}
            </p>
            <SourceDetail evidenceId={focus.risk.evidenceId} />
          </>
        )}
        {focus.kind === "rule" && (
          <>
            <RuleDetail cell={focus.cell} />
            {focus.inputs.length > 0 && (
              <div className="space-y-3">
                <p className="font-medium">输入数据</p>
                {focus.inputs.map((metric) => (
                  <div key={metric.id} className="border-l-2 pl-3">
                    <p className="font-mono text-xs">{metric.name}</p>
                    <MetricSource metric={metric} />
                  </div>
                ))}
              </div>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}

function MetricSource({ metric }: { metric: Metric }) {
  return (
    <>
      <p>
        数值：{metric.value}
        {metric.unit && ` ${metric.unit}`}；写入：
        {actorLabel(metric.updatedBy)} · {shortTime(metric.updatedAt)}
      </p>
      <SourceDetail
        evidenceId={metric.evidenceId}
        calculationId={metric.calculationId}
      />
    </>
  );
}

function SourceDetail({
  evidenceId = null,
  calculationId = null,
}: {
  evidenceId?: string | null;
  calculationId?: string | null;
}) {
  const [source, setSource] = useState<Source | null>(null);

  useEffect(() => {
    let active = true;
    if (!evidenceId && !calculationId) {
      setSource(null);
      return;
    }
    setSource({ kind: "loading" });
    const fetch = evidenceId
      ? getEvidence(evidenceId).then(
          (evidence) => ({ kind: "evidence", evidence }) as Source,
        )
      : getCalculation(calculationId!).then(
          (calculation) => ({ kind: "calculation", calculation }) as Source,
        );
    fetch
      .then((next) => active && setSource(next))
      .catch(
        (error) =>
          active && setSource({ kind: "failed", message: errorText(error) }),
      );
    return () => {
      active = false;
    };
  }, [evidenceId, calculationId]);

  if (source?.kind === "loading")
    return (
      <p role="status" className="text-muted-foreground">
        正在读取出处…
      </p>
    );
  if (source?.kind === "failed")
    return (
      <p role="alert" className="text-destructive">
        读取出处失败：{source.message}
      </p>
    );
  if (source?.kind === "evidence")
    return (
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        <dt className="text-muted-foreground">来源</dt>
        <dd>
          {source.evidence.source} · {source.evidence.tool}
        </dd>
        <dt className="text-muted-foreground">取数时间</dt>
        <dd>{shortTime(source.evidence.fetchedAt)}</dd>
        <dt className="text-muted-foreground">执行</dt>
        <dd>
          {actorLabel(source.evidence.requestedBy)} · 电脑{" "}
          {source.evidence.device} · 消耗 {source.evidence.quotaUsed} 次
        </dd>
      </dl>
    );
  if (source?.kind === "calculation")
    return (
      <p>
        平台计算（{source.calculation.kind}，{source.calculation.asOf}）：
        {source.calculation.paramRefs.map(paramText).join("；") || "未引用参数"}
      </p>
    );
  return null;
}

function paramText(param: LineView["params"][number]) {
  return `${param.table}/${param.key} 第 ${param.version} 版（${param.effectiveFrom} 起${param.effectiveTo ? `，${param.effectiveTo} 止` : ""}）`;
}

function RuleDetail({ cell }: { cell: RuleCell }) {
  const versions = [
    ...new Map(
      cell.lines
        .flatMap((line) => line.params)
        .map((p) => [`${p.id}:${p.version}`, p]),
    ).values(),
  ];
  return (
    <div className="space-y-2">
      <p>
        结论：{statusLabels[cell.status]}
        {cell.override &&
          (cell.override.stale
            ? `（放行已失效：${cell.override.reason}）`
            : `（已放行：${cell.override.reason}）`)}
        {cell.reasons.length > 0 && `；${cell.reasons.join("；")}`}
      </p>
      {cell.missing.length > 0 && <p>缺少指标：{cell.missing.join("、")}</p>}
      {cell.lines.length > 0 && (
        <ul className="list-disc pl-5">
          {cell.lines.map((line) => (
            <li key={line.item}>
              {line.item}：{line.value}
              {line.unit && ` ${line.unit}`}
            </li>
          ))}
        </ul>
      )}
      {versions.length > 0 && (
        <p className="text-muted-foreground">
          计算规则：{versions.map(paramText).join("；")}
        </p>
      )}
    </div>
  );
}
