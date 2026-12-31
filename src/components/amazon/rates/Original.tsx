import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import { BUILTIN_AGENT } from "@/lib/agent-jobs";
import { getAgentOverview } from "@/lib/agents";
import { actorLabel } from "@/lib/amazon-ops";
import {
  inspectOriginal,
  exportOriginal,
  rateError,
  type RateEntry,
  type Inspection,
} from "@/lib/logistics-rates";
import { toolNames } from "./controls";

export function SourceView({ view }: { view: Inspection }) {
  const { sheet, text, image, warning } = view;
  return (
    <div className="grid min-w-0 gap-2">
      {warning && (
        <p role="status" className="rounded-md bg-muted p-3">
          {warning}
        </p>
      )}
      {image && (
        <img
          className="max-h-80 max-w-full rounded-md border object-contain"
          src={image}
          alt="报价原件"
        />
      )}
      {text && (
        <div
          role="region"
          tabIndex={0}
          aria-label="原件文字"
          className="max-h-56 overflow-auto rounded-md border bg-muted/40 p-3 leading-6 break-words whitespace-pre-wrap focus-visible:ring-2 focus-visible:ring-ring"
        >
          {text}
        </div>
      )}
      {sheet && (
        <div
          className="max-h-56 overflow-auto rounded-md border focus-visible:ring-2 focus-visible:ring-ring"
          role="region"
          aria-label="Excel 原始数据"
          tabIndex={0}
        >
          <table className="w-full text-left text-sm tabular-nums">
            <caption className="sr-only">
              首个可见工作表 · {sheet.rows.length} 条数据
            </caption>
            <thead className="sticky top-0 bg-muted">
              <tr>
                {sheet.headers.map((h) => (
                  <th
                    className="px-3 py-2 font-medium whitespace-nowrap"
                    key={h}
                    scope="col"
                  >
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {sheet.rows.map((row, i) => (
                <tr key={i} className="border-t">
                  {row.map((v, j) => (
                    <td key={j} className="min-w-24 px-3 py-2 break-words">
                      {v}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

export function SavedOriginal({
  entry,
  onText,
  children,
}: {
  entry: RateEntry;
  onText?: (text: string) => void;
  children?: ReactNode;
}) {
  const { source: s } = entry;
  const [view, setView] = useState<Inspection | null>(null);
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [exporting, setExporting] = useState(false);
  const [message, setMessage] = useState("");
  const [exportError, setExportError] = useState("");
  const [byBuiltin, setByBuiltin] = useState(false);
  useUnsavedChanges({ dirty: false, busy: exporting, save: async () => false });
  useEffect(() => {
    let current = true;
    setError("");
    setView(null);
    inspectOriginal(s.id).then(
      (v) => {
        if (!current) return;
        setView(v);
        onText?.(v.text ?? "");
      },
      (e) => {
        if (current) setError(rateError(e, "读取失败，请检查原件或重试。"));
      },
    );
    return () => {
      current = false;
    };
  }, [s.id, attempt, onText]);
  useEffect(() => {
    if (!s.enteredBy.startsWith("agent:")) return;
    getAgentOverview().then(
      ({ agents }) => {
        const builtin = agents.find((a) => a.client === "builtin");
        setByBuiltin(s.enteredBy === "agent:" + builtin?.id);
      },
      () => {
        // 读不到接入列表时照常显示编号。
      },
    );
  }, [s.enteredBy]);
  async function saveCopy() {
    if (exporting) return;
    setExporting(true);
    setMessage("");
    setExportError("");
    try {
      if (await exportOriginal(s.id)) setMessage("原件已另存。");
    } catch (e) {
      setExportError(rateError(e, "另存失败，请换一个新文件名后重试。"));
    } finally {
      setExporting(false);
    }
  }
  return (
    <>
      <section className="grid min-w-0 gap-3 rounded-lg border p-4 text-sm">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h3 className="min-w-0 font-medium break-all">原件 · {s.name}</h3>
          <Button
            type="button"
            variant="outline"
            aria-disabled={exporting}
            onClick={() => void saveCopy()}
          >
            {exporting ? "正在另存…" : "另存原件"}
          </Button>
        </div>
        <p className="break-words text-muted-foreground">
          {toolNames[s.tool]} ·{" "}
          {byBuiltin ? BUILTIN_AGENT : actorLabel(s.enteredBy)} 录入 ·{" "}
          {s.enteredAt}
        </p>
        {s.name.toLowerCase().endsWith(".pdf") && (
          <p className="text-muted-foreground">
            此处展示从 PDF 提取的文字。请另存原件核对表格、图片和版式。
          </p>
        )}
        {exportError && (
          <p role="alert" className="text-destructive">
            {exportError}
          </p>
        )}
        {message && <p role="status">{message}</p>}
        {view ? (
          <SourceView view={view} />
        ) : error ? (
          <div
            role="alert"
            className="flex flex-wrap items-center gap-3 text-destructive"
          >
            {error}
            <Button
              variant="outline"
              type="button"
              onClick={() => setAttempt((a) => a + 1)}
            >
              重试原件
            </Button>
          </div>
        ) : (
          <p role="status">正在校验并读取原件…</p>
        )}
        <details>
          <summary className="cursor-pointer rounded-sm text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring">
            原件校验与版本记录
          </summary>
          <div className="mt-2 space-y-1 break-all">
            <p>原件编号 {s.id}</p>
            <p>SHA-256 {s.sha256}</p>
            <p>
              记录 {entry.id} · v{entry.version}
            </p>
            {entry.confirmedBy && (
              <p>
                {actorLabel(entry.confirmedBy)} 确认 · {entry.confirmedAt}
              </p>
            )}
            {entry.params.map((p) => (
              <p key={p.id}>
                参数 {p.id} · v{p.version}
              </p>
            ))}
          </div>
        </details>
      </section>
      {view && children}
    </>
  );
}
