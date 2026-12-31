import { Badge } from "@/components/ui/badge";
import { providerLabels } from "@/lib/ai";
import type { AttachedMessage } from "@/lib/chat";
import { CitedText } from "./CitedText";

/** One message as it is stored with a task: who wrote it, whether it was cut off, and its text. */
export function AttachedText({ message }: { message: AttachedMessage }) {
  const { role, status, provider, model } = message;
  return (
    <div className="min-w-0 flex-1 space-y-1">
      <p className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        {role === "user"
          ? "提问"
          : `${provider ? providerLabels[provider] : "未知服务"} · ${model ?? "未知模型"}`}
        {status === "interrupted" && <Badge variant="outline">已中断</Badge>}
        {status === "truncated" && (
          <Badge variant="outline">已达输出上限</Badge>
        )}
      </p>
      <CitedText content={message.content} citations={message.citations} />
    </div>
  );
}
