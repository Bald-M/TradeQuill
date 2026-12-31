import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { providerLabels } from "@/lib/ai";
import { errorText } from "@/lib/amazon-ops";
import {
  listModelRequests,
  type ModelRequest,
  type ModelRequestPage,
  type ModelUsage,
} from "@/lib/model-usage";

const purposeLabels: Record<ModelRequest["purpose"], string> = {
  chat: "对话",
  generation: "内容生成",
  test: "连接测试",
  task: "后台任务",
  quote: "报价识别",
};

const timeText = (at: string) =>
  new Date(at).toLocaleString("zh-CN", { hour12: false });

function modelText({ provider, model, reportedModel }: ModelRequest) {
  const chosen = `${providerLabels[provider]} · ${model}`;
  return reportedModel && reportedModel !== model
    ? `${chosen}（服务返回 ${reportedModel}）`
    : chosen;
}

/** 没有收到的用量写「未知」，不显示成 0。 */
export function tokenText({
  inputTokens,
  outputTokens,
}: Pick<ModelRequest, "inputTokens" | "outputTokens">) {
  if (inputTokens === null && outputTokens === null) return "用量未知";
  const count = (label: string, tokens: number | null) =>
    tokens === null
      ? `${label}未知`
      : `${label} ${tokens.toLocaleString("en-US")}`;
  const [input, output] = [
    count("输入", inputTokens),
    count("输出", outputTokens),
  ];
  return outputTokens === null
    ? `${input} tokens · ${output}`
    : `${input} · ${output} tokens`;
}

/** 金额只来自平台。没有结算金额时写明原因，不显示成 0 元。 */
function costText({ status, estimatedUsd, costUsd }: ModelRequest) {
  // 账本不区分这两种原因。内容发出前就停止的请求也在其中。
  if (status === "released") return "未计费：没有连上服务，或被服务商拒绝";
  if (status === "pending") return "进行中";
  if (costUsd !== null) return `估算 $${costUsd}`;
  if (estimatedUsd !== null) return `待核实，暂按 $${estimatedUsd} 计入`;
  return "费用未知（未填单价）";
}

/** 逐次列出模型请求，展开后才读取。`usage` 每次刷新都是新对象，列表随它重新读取。 */
export function ModelRequests({ usage }: { usage: ModelUsage }) {
  const [open, setOpen] = useState(false);
  return (
    <details
      className="space-y-3"
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary className="cursor-pointer font-medium">最近调用</summary>
      {open && <RequestPages usage={usage} />}
    </details>
  );
}

function RequestPages({ usage }: { usage: ModelUsage }) {
  const [data, setData] = useState<ModelRequestPage | null>(null);
  const [failure, setFailure] = useState("");
  // 每次点按都换成新对象，读取失败的那一页可以再读。
  const [wanted, setWanted] = useState({ page: 1 });

  useEffect(() => {
    let current = true;
    listModelRequests(wanted.page).then(
      (next) => {
        if (!current) return;
        setData(next);
        setFailure("");
      },
      (error) => {
        if (current) setFailure(errorText(error));
      },
    );
    return () => {
      current = false;
    };
  }, [wanted, usage]);

  const retry = (
    <Button
      size="sm"
      variant="outline"
      onClick={() => setWanted({ page: wanted.page })}
    >
      重试
    </Button>
  );
  if (!data)
    return failure ? (
      <div className="space-y-3">
        <p role="alert" className="break-words text-destructive">
          {failure}
        </p>
        {retry}
      </div>
    ) : (
      <p role="status" className="text-muted-foreground">
        正在读取最近调用…
      </p>
    );

  const pages = Math.ceil(data.total / data.pageSize);
  const turning = wanted.page !== data.page && !failure;
  // 用 aria-disabled 而不是 disabled：翻到头时焦点留在按钮上，WebKit 不会丢失位置。
  const turn = (label: string, page: number) => {
    const off = turning || page < 1 || page > pages;
    return (
      <Button
        size="sm"
        variant="outline"
        className="aria-disabled:opacity-50"
        aria-disabled={off}
        onClick={() => {
          if (off) return;
          setFailure("");
          setWanted({ page });
        }}
      >
        {label}
      </Button>
    );
  };
  return (
    <div className="space-y-3">
      {failure && (
        <div className="space-y-3">
          <p role="alert" className="break-words text-destructive">
            {wanted.page === data.page
              ? "刷新失败"
              : `第 ${wanted.page} 页读取失败`}
            ：{failure.replace(/。$/, "")}。以下为上次读取结果。
          </p>
          {retry}
        </div>
      )}
      {/* 放在列表上方：各页高度不同，按钮不会因翻页移出视线。 */}
      {pages > 1 && (
        <div className="flex flex-wrap items-center justify-end gap-3">
          {turn("上一页", data.page - 1)}
          <span role="status">
            {turning
              ? `正在读取第 ${wanted.page} 页…`
              : `第 ${data.page} 页，共 ${pages} 页`}
          </span>
          {turn("下一页", data.page + 1)}
        </div>
      )}
      {data.total === 0 ? (
        <p className="text-muted-foreground">还没有模型请求。</p>
      ) : (
        <ul aria-label="最近调用" className="divide-y tabular-nums">
          {data.entries.map((row) => (
            <li key={row.id} className="grid gap-x-4 py-2 sm:grid-cols-2">
              <div className="min-w-0">
                <p className="text-muted-foreground">
                  {timeText(row.startedAt)} · {purposeLabels[row.purpose]}
                </p>
                <p className="wrap-anywhere">{modelText(row)}</p>
              </div>
              <div className="min-w-0">
                <p className="text-muted-foreground">{tokenText(row)}</p>
                <p>{costText(row)}</p>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
