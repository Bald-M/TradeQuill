import { useCallback, useEffect, useState, type FormEvent } from "react";
import { LoaderCircle } from "lucide-react";
import { SourceBudget } from "./SourceBudget";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { errorText } from "@/lib/ai";
import {
  clearSourceCredential,
  getSourceStatus,
  setSourceCredential,
  testSourceConnection,
  type SourceStatus,
  type ToolsReport,
} from "@/lib/agents";

type TestState =
  | { kind: "idle" | "running" }
  | { kind: "success"; report: ToolsReport }
  | { kind: "error"; message: string };

export function SourceSettingsSection() {
  const [status, setStatus] = useState<SourceStatus | null>(null);
  const [key, setKey] = useState("");
  const [editingBudget, setEditingBudget] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [test, setTest] = useState<TestState>({ kind: "idle" });

  const load = useCallback(async () => {
    setStatus(null);
    setError("");
    try {
      const next = await getSourceStatus();
      if (next.credentialError) throw new Error(next.credentialError);
      setStatus(next);
    } catch (failure) {
      setError(errorText(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const write = async (operation: () => Promise<void>, success: string) => {
    setBusy(true);
    setError("");
    setMessage("");
    setTest({ kind: "idle" });
    try {
      await operation();
      setKey("");
      setMessage(success);
      await load();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy || editingBudget || !key.trim()) return;
    void write(
      () => setSourceCredential(key),
      "卖家精灵授权已保存到系统钥匙串。",
    );
  };

  const run = async () => {
    const pending = { kind: "running" } as const;
    setTest(pending);
    let result: TestState;
    try {
      result = { kind: "success", report: await testSourceConnection() };
    } catch (failure) {
      result = { kind: "error", message: errorText(failure) };
    }
    // Updating or clearing the credential invalidates this specific test.
    setTest((current) => (current === pending ? result : current));
  };

  const stored = status?.credentialStored ?? false;

  return (
    <section className="space-y-3" aria-labelledby="source-heading">
      <div className="flex flex-wrap items-center gap-2">
        <h3 id="source-heading" className="text-sm font-medium">
          数据源 · 卖家精灵
        </h3>
        {status && (
          <Badge variant={stored ? "secondary" : "outline"}>
            {stored ? "已保存授权" : "未保存授权"}
          </Badge>
        )}
      </div>
      {error && (
        <p role="alert" className="break-words text-sm text-destructive">
          {error}
        </p>
      )}
      {message && (
        <p role="status" className="text-sm text-muted-foreground">
          {message}
        </p>
      )}
      {!status ? (
        error ? (
          <Button variant="outline" onClick={() => void load()}>
            重新读取数据源设置
          </Button>
        ) : (
          <p role="status" className="text-sm text-muted-foreground">
            正在读取数据源设置…
          </p>
        )
      ) : (
        <>
          <dl className="grid gap-2 text-sm sm:grid-cols-[6rem_1fr]">
            <dt className="text-muted-foreground">端点</dt>
            <dd className="break-all font-mono text-xs leading-5">
              {status.endpoint}
            </dd>
          </dl>
          <form className="space-y-2" onSubmit={submit}>
            <label htmlFor="source-key" className="text-sm font-medium">
              卖家精灵授权
            </label>
            <Input
              id="source-key"
              type="password"
              autoComplete="off"
              spellCheck={false}
              disabled={busy}
              value={key}
              onChange={(event) => setKey(event.target.value)}
              aria-describedby="source-key-hint"
            />
            <p
              id="source-key-hint"
              className="text-xs leading-5 text-muted-foreground"
            >
              授权只存系统钥匙串，更新或清除授权会关闭联网。缓存命中不扣次。
            </p>
            <div className="flex flex-wrap gap-2">
              <Button
                type="submit"
                variant="outline"
                disabled={busy || editingBudget || !key.trim()}
              >
                {stored ? "更新授权" : "保存授权"}
              </Button>
              {stored && (
                <Button
                  type="button"
                  variant="ghost"
                  disabled={busy || editingBudget}
                  onClick={() =>
                    void write(clearSourceCredential, "卖家精灵授权已清除。")
                  }
                >
                  清除授权
                </Button>
              )}
              <Button
                type="button"
                variant="outline"
                disabled={busy || !stored || test.kind === "running"}
                onClick={() => void run()}
              >
                {test.kind === "running" && (
                  <LoaderCircle
                    className="animate-spin motion-reduce:animate-none"
                    aria-hidden="true"
                  />
                )}
                {test.kind === "running" ? "正在测试…" : "测试卖家精灵连接"}
              </Button>
            </div>
            <p className="text-xs leading-5 text-muted-foreground">
              测试只列出工具清单，不消耗查询次数。
            </p>
          </form>
          {test.kind === "success" && (
            <p role="status" className="break-words text-sm">
              连接成功 · {test.report.toolCount} 个工具 ·{" "}
              {test.report.elapsedMs} ms
              {test.report.sample.length > 0 &&
                `：${test.report.sample.join("、")}`}
            </p>
          )}
          {test.kind === "error" && (
            <p role="alert" className="break-words text-sm text-destructive">
              卖家精灵连接失败：{test.message}
            </p>
          )}
          <SourceBudget
            stored={stored}
            busy={busy}
            onEditing={setEditingBudget}
          />
        </>
      )}
    </section>
  );
}
