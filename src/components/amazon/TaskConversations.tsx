import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Dialog } from "radix-ui";
import { AttachedText } from "@/components/chat/AttachedText";
import { Button } from "@/components/ui/button";
import { actorLabel, errorText, type BoardCard } from "@/lib/amazon-ops";
import {
  detachTaskConversation,
  listTaskConversations,
  type TaskConversation,
  type TaskConversationPage,
} from "@/lib/chat";
import { shortTime } from "./shortlist/common";

/** 任务的已附对话：成员从自己的「AI 对话」里选定后附上的副本。 */
export function TaskConversations({
  task,
  returnFocus,
  onClose,
}: {
  task: Pick<BoardCard, "id" | "title">;
  returnFocus: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
}) {
  const [data, setData] = useState<TaskConversationPage | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);
  const locked = loading || withdrawing;
  const heading = useRef<HTMLHeadingElement>(null);
  const request = useRef(0);

  // `failed` 写出这次读取失败时的说明，`reason` 不带句号。
  const load = useCallback(
    async (page: number, failed: (reason: string) => string) => {
      const current = ++request.current;
      setLoading(true);
      setError("");
      try {
        let next = await listTaskConversations(task.id, page);
        // 撤回以后这一页可能已经没有内容，改读最后一页。
        const last = Math.max(1, Math.ceil(next.total / next.pageSize));
        if (page > last) next = await listTaskConversations(task.id, last);
        if (current === request.current) setData(next);
      } catch (failure) {
        if (current === request.current)
          setError(failed(errorText(failure).replace(/。$/, "")));
      } finally {
        if (current === request.current) setLoading(false);
      }
    },
    [task.id],
  );
  const start = useCallback(
    () => load(1, (reason) => `读取已附对话失败：${reason}。`),
    [load],
  );
  useEffect(() => {
    void start();
  }, [start]);

  const pages = data ? Math.ceil(data.total / data.pageSize) : 0;
  // 用 aria-disabled 而不是 disabled：翻到头时焦点留在按钮上。
  const turn = (label: string, page: number) => {
    const off = locked || page < 1 || page > pages;
    return (
      <Button
        size="sm"
        variant="outline"
        className="aria-disabled:opacity-50"
        aria-disabled={off}
        onClick={() =>
          !off &&
          void load(
            page,
            (reason) =>
              `第 ${page} 页读取失败：${reason}。下面是上次读取的内容。`,
          )
        }
      >
        {label}
      </Button>
    );
  };

  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-background/80 backdrop-blur-sm" />
        <Dialog.Content
          className="fixed top-1/2 left-1/2 z-50 flex max-h-[85vh] w-[min(40rem,90vw)] -translate-x-1/2 -translate-y-1/2 flex-col gap-3 rounded-xl border bg-card p-5 text-sm text-card-foreground shadow-lg focus:outline-none"
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            heading.current?.focus();
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            returnFocus.current?.focus();
          }}
        >
          <div className="flex items-start justify-between gap-3">
            <Dialog.Title
              ref={heading}
              tabIndex={-1}
              className="min-w-0 text-base font-medium wrap-anywhere outline-none"
            >
              已附对话：{task.title}
            </Dialog.Title>
            <div className="flex shrink-0 gap-2">
              {data && (
                <Button
                  size="sm"
                  variant="outline"
                  className="aria-disabled:opacity-50"
                  aria-disabled={locked}
                  onClick={() =>
                    !locked &&
                    void load(
                      data.page,
                      (reason) => `刷新失败：${reason}。下面是上次读取的内容。`,
                    )
                  }
                >
                  刷新
                </Button>
              )}
              <Button size="sm" variant="ghost" onClick={onClose}>
                关闭
              </Button>
            </div>
          </div>
          <Dialog.Description className="leading-6 text-muted-foreground">
            成员从自己的「AI
            对话」里选定后附上的副本。团队同步尚未接入，目前仅保存在本机。
          </Dialog.Description>

          {data === null ? (
            error ? (
              <div role="alert" className="flex flex-wrap items-center gap-2">
                <span className="min-w-0 flex-1 text-destructive">{error}</span>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void start()}
                >
                  重试
                </Button>
              </div>
            ) : (
              <p role="status" className="text-muted-foreground">
                正在读取已附对话…
              </p>
            )
          ) : (
            <>
              {error && (
                <p role="alert" className="text-destructive">
                  {error}
                </p>
              )}
              {pages > 1 && (
                <div className="flex flex-wrap items-center justify-end gap-3">
                  {turn("上一页", data.page - 1)}
                  <span role="status">
                    {loading
                      ? "正在读取…"
                      : `第 ${data.page} 页，共 ${pages} 页`}
                  </span>
                  {turn("下一页", data.page + 1)}
                </div>
              )}
              {data.total === 0 ? (
                <p className="rounded-md border border-dashed p-4 leading-6 text-muted-foreground">
                  还没有附上对话。在「AI
                  对话」的回复下点「附到任务」，可以把选定的内容附到这里。
                </p>
              ) : (
                // 按页区分，翻页后从头看起。
                <ul
                  key={data.page}
                  className="min-h-0 flex-1 space-y-3 overflow-y-auto dark:scheme-dark"
                >
                  {data.entries.map((item) => (
                    // 按版本区分，刷新后清掉旧记录上的错误。
                    <li key={`${item.id}:${item.version}`}>
                      <Conversation
                        item={item}
                        readOnly={locked || !!error}
                        onBusy={setWithdrawing}
                        onWithdrawn={() => {
                          heading.current?.focus();
                          // 已经撤回，读不到新的列表也不能再显示。
                          setData({
                            ...data,
                            entries: data.entries.filter(
                              (kept) => kept !== item,
                            ),
                            total: data.total - 1,
                          });
                          void load(
                            data.page,
                            (reason) =>
                              `已撤回，但列表刷新失败，请刷新。原因：${reason}。`,
                          );
                        }}
                      />
                    </li>
                  ))}
                </ul>
              )}
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Conversation({
  item,
  readOnly,
  onBusy,
  onWithdrawn,
}: {
  item: TaskConversation;
  readOnly: boolean;
  onBusy: (value: boolean) => void;
  onWithdrawn: () => void;
}) {
  const id = useId();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const kept = useRef(false);
  // 收起确认后，焦点回到打开它的按钮。
  useEffect(() => {
    if (confirming || !kept.current) return;
    kept.current = false;
    trigger.current?.focus();
  }, [confirming]);

  async function withdraw() {
    if (busy || readOnly) return;
    setBusy(true);
    onBusy(true);
    setError("");
    try {
      await detachTaskConversation(item.id, item.version);
      onWithdrawn();
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    } finally {
      onBusy(false);
    }
  }

  return (
    <article
      aria-labelledby={id}
      className="space-y-2 rounded-md border p-3 leading-6"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 id={id} className="font-medium wrap-anywhere">
            {item.title}
          </h3>
          <p className="text-xs text-muted-foreground">
            {actorLabel(item.updatedBy)} · {shortTime(item.createdAt)} 附上 ·{" "}
            {item.messages.length} 条消息
          </p>
        </div>
        {!confirming && (
          <Button
            ref={trigger}
            size="sm"
            variant="ghost"
            className="aria-disabled:opacity-50"
            aria-disabled={readOnly}
            onClick={() => !readOnly && setConfirming(true)}
          >
            撤回
          </Button>
        )}
      </div>
      {confirming && (
        <div
          role="group"
          aria-label={`撤回「${item.title}」`}
          className="space-y-2 rounded-md border border-destructive/40 p-2"
        >
          <p>
            撤回后，这个任务里不再显示这段对话。你自己的「AI 对话」不受影响。
          </p>
          <div className="flex gap-2">
            <Button
              autoFocus
              size="sm"
              variant="outline"
              className="aria-disabled:opacity-50"
              aria-disabled={busy}
              onClick={() => {
                if (busy) return;
                kept.current = true;
                setConfirming(false);
              }}
            >
              保留
            </Button>
            <Button
              size="sm"
              variant="destructive"
              className="aria-disabled:opacity-50"
              aria-disabled={busy || readOnly}
              onClick={() => void withdraw()}
            >
              确认撤回
            </Button>
          </div>
        </div>
      )}
      {error && (
        <p role="alert" className="text-destructive">
          撤回失败：{error}
        </p>
      )}
      <details onToggle={(event) => setOpen(event.currentTarget.open)}>
        <summary className="cursor-pointer text-muted-foreground">
          查看内容
        </summary>
        {open && (
          <ul className="mt-2 space-y-3">
            {item.messages.map((message, index) => (
              <li key={index}>
                <AttachedText message={message} />
              </li>
            ))}
          </ul>
        )}
      </details>
    </article>
  );
}
