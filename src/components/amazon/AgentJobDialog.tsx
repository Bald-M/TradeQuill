import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Dialog } from "radix-ui";
import { Button } from "@/components/ui/button";
import { SelectField } from "@/components/ui/select";
import { jobError, type AgentJob } from "@/lib/agent-jobs";
import { getAiStatus, providerLabels, type AiStatus } from "@/lib/ai";
import { errorText } from "@/lib/amazon-ops";
import type { ModelChoice } from "@/lib/chat";
import {
  getModelUsage,
  type ModelPrice,
  type ModelUsage,
} from "@/lib/model-usage";

/** 厂商、密钥、单价和每月上限在设置页；内置 Agent 的启用和卖家精灵的联网在 Agent 接入页。 */
export type SettingsPage = "settings" | "ops-agents";

/** 要先改设置才能开始的错误，以及去哪里改。 */
const fixPages: Record<string, SettingsPage> = {
  AI_DISABLED: "settings",
  KEY_MISSING: "settings",
  AGENT_DISABLED: "ops-agents",
  MODEL_CAP_REQUIRED: "settings",
  MODEL_PRICE_MISSING: "settings",
  MODEL_BUDGET_EXCEEDED: "settings",
  SOURCE_NOT_ENABLED: "ops-agents",
};

type Setup =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | {
      kind: "ready";
      usage: ModelUsage;
      models: ModelPrice[];
      missing: string;
      /** 额度可能已经变了，正在重新读取。 */
      stale?: boolean;
    };

/** 能用的模型要有已保存的密钥和今天生效的单价；`missing` 写明还缺哪些设置。 */
function readSetup(status: AiStatus, usage: ModelUsage) {
  const stored = status.credentials.filter((c) => c.stored);
  const models = usage.prices.filter(
    (price) =>
      price.status === "active" &&
      stored.some((c) => c.provider === price.provider),
  );
  const missing = [
    status.settingsError ??
      (status.settings.enabled ? "" : "还没有启用 AI 模型服务。"),
    stored.length === 0
      ? (status.credentials.find((c) => c.error)?.error ??
        "还没有保存厂商的 API Key。")
      : models.length === 0
        ? "已保存密钥的厂商没有今天生效的单价。"
        : "",
    usage.policy.monthlyCap === null ? "还没有设置每月上限。" : "",
  ].join("");
  return { kind: "ready" as const, usage, models, missing };
}

/** 开始后台任务前的确认框：选模型、看额度和发送范围。默认焦点在「取消」。 */
export function AgentJobDialog({
  title,
  description,
  blocked,
  invalidId,
  unsaved,
  start,
  onStarted,
  onFailed,
  onOpenSettings,
  onClose,
  children,
}: {
  title: string;
  description: string;
  /** 正在运行别的后台任务时写明是哪个，空文本表示没有。 */
  blocked: string;
  /** 输入有问题时，写明原因的元素。 */
  invalidId?: string;
  /** 去设置会丢掉的输入，空文本表示没有。 */
  unsaved?: string;
  start: (choice: ModelChoice) => Promise<AgentJob>;
  onStarted: (job: AgentJob) => void;
  onFailed: () => void;
  onOpenSettings: (page: SettingsPage) => void;
  onClose: () => void;
  /** 发送范围和其他输入。`vendor` 是选中的厂商，还没读到时为「所选厂商」。 */
  children: (vendor: string) => ReactNode;
}) {
  const id = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const [setup, setSetup] = useState<Setup>({ kind: "loading" });
  const [attempt, setAttempt] = useState(0);
  const [priceId, setPriceId] = useState("");
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<ReturnType<typeof jobError> | null>(null);

  // 别的后台任务结束、开始失败后重新读取额度，已选的模型不变。
  const waiting = blocked !== "";
  useEffect(() => {
    let active = true;
    setSetup((setup) =>
      setup.kind === "ready" ? { ...setup, stale: true } : { kind: "loading" },
    );
    Promise.all([getAiStatus(), getModelUsage()]).then(
      ([status, usage]) => {
        if (!active) return;
        const next = readSetup(status, usage);
        const { provider, model } = status.settings;
        const usual = next.models.find(
          (m) => m.provider === provider && m.model === model,
        );
        setPriceId(
          (chosen) =>
            (
              next.models.find((m) => m.id === chosen) ??
              usual ??
              next.models[0]
            )?.id ?? "",
        );
        setSetup(next);
      },
      (failure) =>
        active && setSetup({ kind: "failed", message: errorText(failure) }),
    );
    return () => {
      active = false;
    };
  }, [attempt, waiting]);

  const ready = setup.kind === "ready" ? setup : null;
  const choice = ready?.models.find((m) => m.id === priceId);
  const unavailable =
    !choice ||
    !!ready?.missing ||
    !!ready?.stale ||
    waiting ||
    invalidId !== undefined;
  const fixPage = error?.code ? fixPages[error.code] : undefined;

  async function begin() {
    if (starting || unavailable) return;
    setStarting(true);
    setError(null);
    try {
      const { provider, model } = choice;
      onStarted(await start({ provider, model }));
    } catch (failure) {
      setError(jobError(failure));
      setStarting(false);
      setAttempt(attempt + 1);
      onFailed();
    }
  }
  const close = () => {
    if (!starting) onClose();
  };
  const settingsButton = (page: SettingsPage) => (
    <div className="flex flex-wrap items-center gap-2">
      <Button
        size="sm"
        variant="outline"
        onClick={() => {
          onClose();
          // 等焦点回到打开它的按钮，未保存提示里选「继续编辑」时才能回到那里。
          requestAnimationFrame(() => onOpenSettings(page));
        }}
      >
        去设置
      </Button>
      {unsaved && <span className="text-muted-foreground">{unsaved}</span>}
    </div>
  );

  return (
    <Dialog.Root open onOpenChange={(open) => !open && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-background/80 backdrop-blur-sm" />
        <Dialog.Content
          className="fixed top-1/2 left-1/2 z-50 flex max-h-[85vh] w-[min(40rem,90vw)] -translate-x-1/2 -translate-y-1/2 flex-col gap-3 rounded-xl border bg-card p-5 text-sm text-card-foreground shadow-lg focus:outline-none"
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            cancel.current?.focus();
          }}
          // 卡片可能已经重建，焦点由打开它的页面取回。
          onCloseAutoFocus={(event) => event.preventDefault()}
        >
          <Dialog.Title className="text-base font-medium wrap-anywhere">
            {title}
          </Dialog.Title>
          <div className="-mx-1 min-h-0 flex-1 space-y-4 overflow-y-auto px-1 pb-1 dark:scheme-dark">
            <Dialog.Description className="leading-6 text-muted-foreground">
              {description}
            </Dialog.Description>
            {setup.kind === "loading" && (
              <p role="status" className="text-muted-foreground">
                正在读取模型和额度…
              </p>
            )}
            {setup.kind === "failed" && (
              <div role="alert" className="flex flex-wrap items-center gap-2">
                <span className="min-w-0 flex-1 text-destructive">
                  读取模型和额度失败：{setup.message}
                </span>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => setAttempt(attempt + 1)}
                >
                  重试
                </Button>
              </div>
            )}
            <fieldset disabled={starting} className="min-w-0 space-y-4">
              {ready && choice && (
                <div className="space-y-1.5">
                  <label id={`${id}-model`} className="block font-medium">
                    厂商与模型
                  </label>
                  <SelectField
                    aria-labelledby={`${id}-model`}
                    value={priceId}
                    disabled={starting}
                    options={ready.models.map((m) => ({
                      value: m.id,
                      label: `${providerLabels[m.provider]} · ${m.model}`,
                    }))}
                    onValueChange={setPriceId}
                  />
                </div>
              )}
              {ready && <Budget usage={ready.usage} />}
              {children(choice ? providerLabels[choice.provider] : "所选厂商")}
            </fieldset>
          </div>

          <div className="space-y-3 border-t pt-3">
            {ready?.missing && (
              <div
                role="alert"
                className="space-y-2 rounded-md bg-warning px-3 py-2 leading-6 text-warning-foreground"
              >
                <p id={`${id}-missing`}>还不能开始：{ready.missing}</p>
                {settingsButton("settings")}
              </div>
            )}
            {blocked && (
              <p id={`${id}-blocked`} role="status" className="leading-6">
                {blocked}一次只运行一个后台任务，结束后可以开始。
              </p>
            )}
            {error && (
              <div role="alert" className="space-y-2 leading-6">
                <p className="wrap-anywhere text-destructive">
                  没有开始：{error.message}
                  {error.code === "no_task" &&
                    "任务可能已被其他 Agent 领取、改派或暂停。领取最长锁定 15 分钟，到期后可再试。"}
                </p>
                {fixPage && settingsButton(fixPage)}
              </div>
            )}
            <div className="flex justify-end gap-2">
              <Button
                ref={cancel}
                variant="outline"
                className="aria-disabled:opacity-50"
                aria-disabled={starting}
                onClick={close}
              >
                取消
              </Button>
              <Button
                className="aria-disabled:opacity-50"
                aria-disabled={starting || unavailable}
                aria-describedby={
                  [
                    ready?.missing && `${id}-missing`,
                    blocked && `${id}-blocked`,
                    invalidId,
                  ]
                    .filter(Boolean)
                    .join(" ") || undefined
                }
                onClick={() => void begin()}
              >
                {starting ? "正在开始…" : "开始"}
              </Button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** 金额是平台给出的文本，只显示，不换算。 */
function Budget({
  usage: { policy, used, pending, remaining },
}: {
  usage: ModelUsage;
}) {
  if (policy.monthlyCap === null) return <p>每月上限：未设置</p>;
  return (
    <div className="space-y-1">
      <p>
        本月剩余 ${remaining} · 上限 ${policy.monthlyCap} · 估算已用 ${used}
        {/[1-9]/.test(pending) && ` · 预留 $${pending}`}
      </p>
      <p className="text-xs leading-5 text-muted-foreground">
        费用按你填写的单价估算，以厂商账单为准。达到上限时停止。
      </p>
    </div>
  );
}
