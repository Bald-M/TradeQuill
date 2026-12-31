import { useEffect, useId, useRef, useState, type RefObject } from "react";
import { Dialog } from "radix-ui";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { SelectField } from "@/components/ui/select";
import { errorText, listBoard, type BoardCard } from "@/lib/amazon-ops";
import { attachChat, type ChatMessage, type ChatSession } from "@/lib/chat";
import { AttachedText } from "./AttachedText";

type Tasks =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | { kind: "ready"; cards: BoardCard[] };

/** The user's own chat stays private; this copies the ticked messages to a task the team can see. */
export function AttachDialog({
  session,
  messages,
  replyId,
  taskId,
  returnFocus,
  onClose,
  onAttached,
}: {
  session: ChatSession;
  messages: ChatMessage[];
  /** Ticked at first, together with the question it answers. */
  replyId: number;
  taskId: string | null;
  returnFocus: RefObject<HTMLElement | null>;
  onClose: () => void;
  onAttached: (taskTitle: string, messageIds: number[]) => void;
}) {
  const id = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const [tasks, setTasks] = useState<Tasks>({ kind: "loading" });
  const [attempt, setAttempt] = useState(0);
  const [target, setTarget] = useState(taskId ?? "");
  const [chosen, setChosen] = useState<number[]>(() => {
    const question =
      messages[messages.findIndex((message) => message.id === replyId) - 1];
    return question?.role === "user" ? [question.id, replyId] : [replyId];
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    setTasks({ kind: "loading" });
    listBoard().then(
      (cards) => active && setTasks({ kind: "ready", cards }),
      (failure) =>
        active && setTasks({ kind: "failed", message: errorText(failure) }),
    );
    return () => {
      active = false;
    };
  }, [attempt]);

  const cards = tasks.kind === "ready" ? tasks.cards : [];
  // 同一关键词可以开多个任务。重名时给出负责人和编号，避免把私有消息附到另一条。
  const titles = new Set<string>();
  const repeated = new Set<string>();
  for (const { title } of cards) {
    if (titles.has(title)) repeated.add(title);
    titles.add(title);
  }
  const label = (card: BoardCard) =>
    repeated.has(card.title)
      ? `${card.title} · ${card.assignee || "未指派"} · ${card.id}`
      : card.title;
  const task = cards.find((card) => card.id === target);
  const selected = new Set(chosen);
  const ids = messages.map((m) => m.id).filter((id) => selected.has(id));
  // 旧回复可能已被重新生成，不能默默只复制还找得到的那几条。
  const changed = ids.length !== selected.size;
  const tooMany = ids.length > 2048;
  const blocked = busy || !task || ids.length === 0 || tooMany || changed;

  async function attach() {
    if (blocked) return;
    setBusy(true);
    setError("");
    try {
      await attachChat(session.id, task.id, ids, session.title);
      onAttached(label(task), ids);
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  }
  const close = () => {
    if (!busy) onClose();
  };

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
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            returnFocus.current?.focus();
          }}
        >
          <Dialog.Title className="text-base font-medium">
            附到任务
          </Dialog.Title>
          <Dialog.Description className="rounded-md bg-warning px-3 py-2 leading-6 text-warning-foreground">
            将写入团队运营数据，请勿包含客户资料、报价对象或密钥。团队同步尚未接入，目前仅保存在本机。
          </Dialog.Description>

          {tasks.kind === "loading" && (
            <p role="status" className="text-muted-foreground">
              正在读取任务…
            </p>
          )}
          {tasks.kind === "failed" && (
            <div role="alert" className="flex flex-wrap items-center gap-2">
              <span className="min-w-0 flex-1 text-destructive">
                读取任务失败：{tasks.message}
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
          {tasks.kind === "ready" &&
            (cards.length === 0 ? (
              <p className="text-muted-foreground">
                还没有选品任务，请先在任务看板新建。
              </p>
            ) : (
              <div className="space-y-1.5">
                <label id={`${id}-task`} className="font-medium">
                  附到哪个任务
                </label>
                <SelectField
                  aria-labelledby={`${id}-task`}
                  value={task ? target : ""}
                  disabled={busy}
                  options={[
                    ...(task
                      ? []
                      : [{ value: "", label: "请选择任务", disabled: true }]),
                    ...cards.map((card) => ({
                      value: card.id,
                      label: label(card),
                    })),
                  ]}
                  onValueChange={setTarget}
                />
                {task && repeated.has(task.title) && (
                  <p className="wrap-anywhere text-xs text-muted-foreground">
                    将附到 {label(task)}
                  </p>
                )}
              </div>
            ))}

          <div className="flex items-center justify-between gap-2">
            <p id={`${id}-preview`} className="min-w-0 font-medium">
              将附上的内容 · 已选 {ids.length} / {messages.length} 条
            </p>
            <Button
              size="xs"
              variant="ghost"
              className="aria-disabled:opacity-50"
              aria-disabled={busy}
              onClick={() => !busy && setChosen(messages.map((m) => m.id))}
            >
              全选
            </Button>
          </div>
          {changed && (
            <p role="alert" className="text-destructive">
              已选消息已变化，请重新勾选并核对预览。
            </p>
          )}
          {tooMany && (
            <p role="alert" className="text-destructive">
              一次最多选择 2048 条消息，请减少后重试。
            </p>
          )}
          <div
            role="group"
            aria-labelledby={`${id}-preview`}
            tabIndex={0}
            className="min-h-0 flex-1 space-y-3 overflow-y-auto rounded-md border p-3 outline-none focus-visible:ring-2 focus-visible:ring-ring dark:scheme-dark"
          >
            <p className="wrap-anywhere text-muted-foreground">
              标题：{session.title}
            </p>
            <ul className="space-y-3">
              {messages.map((message, index) => (
                <li key={message.id} className="flex gap-3">
                  <Checkbox
                    className="mt-0.5"
                    aria-label={`附上第 ${index + 1} 条`}
                    checked={selected.has(message.id)}
                    disabled={busy}
                    onChange={(event) =>
                      setChosen(
                        event.target.checked
                          ? [...ids, message.id]
                          : ids.filter((m) => m !== message.id),
                      )
                    }
                  />
                  <AttachedText message={message} />
                </li>
              ))}
            </ul>
          </div>
          <p className="text-xs leading-5 text-muted-foreground">
            附上的是现在的副本，之后修改或删除这段对话不影响它。可在任务看板撤回。
          </p>

          {error && (
            <p role="alert" className="text-destructive">
              没有附上：{error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button
              ref={cancel}
              variant="outline"
              className="aria-disabled:opacity-50"
              aria-disabled={busy}
              onClick={close}
            >
              取消
            </Button>
            <Button
              className="aria-disabled:opacity-50"
              aria-disabled={blocked}
              onClick={() => void attach()}
            >
              {busy ? "正在附上…" : "附到任务"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
