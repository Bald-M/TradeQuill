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
  const [list, setList] = useState<TaskConversation[] | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const request = useRef(0);

  const load = useCallback(async () => {
    const current = ++request.current;
    setLoading(true);
    setError("");
    try {
      const next = await listTaskConversations(task.id);
      if (current === request.current) setList(next);
    } catch (failure) {
      if (current === request.current) setError(errorText(failure));
    } finally {
      if (current === request.current) setLoading(false);
    }
  }, [task.id]);
  useEffect(() => {
    void load();
  }, [load]);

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
              {list && (
                <Button
                  size="sm"
                  variant="outline"
                  className="aria-disabled:opacity-50"
                  aria-disabled={loading}
                  onClick={() => !loading && void load()}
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

          {list === null ? (
            error ? (
              <div role="alert" className="flex flex-wrap items-center gap-2">
                <span className="min-w-0 flex-1 text-destructive">
                  读取已附对话失败：{error}
                </span>
                <Button size="sm" variant="outline" onClick={() => void load()}>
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
                  刷新失败：{error.replace(/。$/, "")}。下面是上次读取的内容。
                </p>
              )}
              {list.length === 0 ? (
                <p className="rounded-md border border-dashed p-4 leading-6 text-muted-foreground">
                  还没有附上对话。在「AI
                  对话」的回复下点「附到任务」，可以把选定的内容附到这里。
                </p>
              ) : (
                <ul className="min-h-0 flex-1 space-y-3 overflow-y-auto dark:scheme-dark">
                  {list.map((item) => (
                    // 按版本区分，刷新后清掉旧记录上的错误。
                    <li key={`${item.id}:${item.version}`}>
                      <Conversation
                        item={item}
                        readOnly={loading || !!error}
                        onWithdrawn={() => {
                          heading.current?.focus();
                          void load();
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
  onWithdrawn,
}: {
  item: TaskConversation;
  readOnly: boolean;
  onWithdrawn: () => void;
}) {
  const id = useId();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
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
    setError("");
    try {
      await detachTaskConversation(item.id, item.version);
      onWithdrawn();
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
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
      <details>
        <summary className="cursor-pointer text-muted-foreground">
          查看内容
        </summary>
        <ul className="mt-2 space-y-3">
          {item.messages.map((message, index) => (
            <li key={index}>
              <AttachedText message={message} />
            </li>
          ))}
        </ul>
      </details>
    </article>
  );
}
