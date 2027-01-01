import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { FileInput } from "@/components/ui/file-input";
import { Textarea } from "@/components/ui/input";
import {
  useDraftChanged,
  useUnsavedChanges,
} from "@/components/ui/unsaved-changes";
import type { AgentJob } from "@/lib/agent-jobs";
import { fillingOutside } from "@/lib/focus";
import {
  previewRateFile,
  rateError,
  releaseRateFile,
  reviseRate,
  submitRates,
  type Mapping,
  type Original,
  type Prepared,
  type RateEntry,
  type RateKind,
  type RateLibraryData,
} from "@/lib/logistics-rates";
import type { SettingsPage } from "../AgentJobDialog";
import type { useAgentJobs } from "../useAgentJobs";
import { ExcelMapping } from "./ExcelMapping";
import { SavedOriginal, SourceView } from "./Original";
import { QuoteDialog } from "./QuoteAgent";
import { RateFields } from "./RateFields";
import { PickField, kinds, toolNames } from "./controls";
import { asDraft, formFor, type RateForm } from "./forms";
import {
  autoMap,
  blankFreight,
  extractFields,
  FieldError,
  fromSheet,
  type FreightFields,
} from "./import";

async function readFile(file: File) {
  if (!file.size || file.size > 5 * 1024 * 1024)
    throw new FieldError("请选择非空且不超过 5 MiB 的文件。");
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1]);
    reader.onerror = reader.onabort = () =>
      reject(new FieldError("读取失败，请重新选择原件。"));
    reader.readAsDataURL(file);
  });
  return previewRateFile(file.name, data);
}

type Props = {
  kind: RateKind;
  entry?: RateEntry;
  lib: RateLibraryData;
  saved: () => Promise<boolean>;
  back: () => void;
  jobs: ReturnType<typeof useAgentJobs>;
  onQuoteStarted: (job: AgentJob) => void;
  onOpenSettings: (page: SettingsPage) => void;
};

export function RateEditor({
  kind,
  entry,
  lib,
  saved,
  back,
  jobs,
  onQuoteStarted,
  onOpenSettings,
}: Props) {
  const [forms, setForms] = useState<RateForm[]>(() => [
    formFor(kind, lib.today, entry?.draft),
  ]);
  const [index, setIndex] = useState(0);
  const [file, setFile] = useState<Prepared | null>(null);
  const [text, setText] = useState("");
  const [mapping, setMapping] = useState<Mapping | null>(null);
  const [mapped, setMapped] = useState(false);
  const [reading, setReading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [fileAttempt, setFileAttempt] = useState(0);
  const [identifying, setIdentifying] = useState(false);
  const modelButton = useRef<HTMLButtonElement>(null);
  const auto = useRef<{
    initial: FreightFields;
    values: Partial<FreightFields>;
  } | null>(null);
  const alert = useRef<HTMLParagraphElement>(null);
  const form = forms[index];
  const busy = reading || saving;
  const dirty = useDraftChanged({ forms, text, token: file?.token, mapping });
  const showFields = !file?.sheet || mapped || kind !== "freight";
  const token = file?.token;
  // 平台只留一份预览，识别任务写入草稿时还要用它：结束前不释放，也不能再选文件或保存。
  const quoting = jobs.running?.kind === "quote";
  const locked = quoting && !entry;
  const inUse = useRef(quoting);
  inUse.current = quoting;
  useEffect(
    () => () => {
      if (token && !inUse.current) void releaseRateFile(token).catch(() => {});
    },
    [token],
  );
  // 「结束后才能保存」只在识别期间成立。
  useEffect(() => setError(""), [locked]);
  useUnsavedChanges({ dirty, busy, save });
  function change(next: RateForm) {
    if (
      mapped &&
      mapping &&
      next.kind === "freight" &&
      next.forwarder !== mapping.forwarder
    ) {
      setMapping({ ...mapping, forwarder: next.forwarder });
      setForms((prev) =>
        prev.map((v, i) =>
          i === index
            ? next
            : v.kind === "freight"
              ? { ...v, forwarder: next.forwarder }
              : v,
        ),
      );
      return;
    }
    setForms((prev) => prev.map((v, i) => (i === index ? next : v)));
  }
  function fail(e: unknown, fallback: string) {
    setError(e instanceof FieldError ? e.message : rateError(e, fallback));
    requestAnimationFrame(() => {
      if (!fillingOutside(alert.current?.parentElement)) alert.current?.focus();
    });
  }
  // 手动修改会替换对应字段（包括整组阶梯）。仅撤回仍等于识别结果的字段。
  function withoutExtraction(current: FreightFields) {
    const previous = auto.current;
    if (!previous) return current;
    const next = { ...current };
    for (const key of Object.keys(previous.values) as (keyof FreightFields)[]) {
      if (current[key] === previous.values[key])
        Object.assign(next, { [key]: previous.initial[key] });
    }
    return next;
  }
  function clearExtraction() {
    if (auto.current && form.kind === "freight")
      change(withoutExtraction(form));
    auto.current = null;
  }
  function extract(value: string) {
    if (form.kind !== "freight") return;
    const fields = extractFields(value);
    const initial = withoutExtraction(form);
    auto.current = { initial, values: fields };
    change({ ...initial, ...fields });
    setError("");
    setNote(
      Object.keys(fields).length
        ? "已填入可识别字段。请逐项核对计费方式、金额、附加费和日期。"
        : "未识别到明确的报价字段，请对照原件填写。",
    );
  }
  async function choose(file: File) {
    if (busy) return;
    setReading(true);
    setError("");
    setNote("");
    try {
      const prepared = await readFile(file);
      setFile(prepared);
      if (kind === "freight") {
        if (prepared.sheet)
          setMapping({
            forwarder: "",
            columns: autoMap(prepared.sheet.headers),
          });
        else if (prepared.text) extract(prepared.text);
      }
    } catch (e) {
      setFileAttempt((a) => a + 1);
      fail(e, "无法预览原件，请检查文件后重试。");
    } finally {
      setReading(false);
    }
  }
  function applyColumns() {
    if (!mapping || !file?.sheet) return;
    try {
      const rows = fromSheet(file.sheet, mapping, blankFreight(lib.today));
      setForms(rows);
      setIndex(0);
      setMapped(true);
      setError("");
      setNote(
        "已生成 " +
          rows.length +
          " 条报价，请逐条核对。修改货代名称会同时更新整批报价和模板。相同渠道、日期和计费条件的多档价格会合并。",
      );
    } catch (e) {
      fail(e, "无法匹配报价列，请核对表头。");
    }
  }
  function clearFile() {
    clearExtraction();
    setFile(null);
    setFileAttempt((a) => a + 1);
    setMapping(null);
    setMapped(false);
    setNote("");
    setError("");
    if (mapped) {
      setForms([blankFreight(lib.today)]);
      setIndex(0);
    }
  }
  async function save() {
    if (busy) return false;
    if (locked) {
      fail(new FieldError("正在用模型识别，结束后才能保存。"), "");
      return false;
    }
    setSaving(true);
    setError("");
    try {
      if (!entry && !file && !text.trim())
        throw new FieldError("请粘贴原文或选择一份原件。");
      if (!showFields) throw new FieldError("请先按列生成草稿。");
      const drafts = forms.map((f, i) => {
        try {
          if (
            mapping &&
            f.kind === "freight" &&
            f.forwarder.trim() !== mapping.forwarder.trim()
          )
            throw new FieldError("货代与原件模板不一致，请核对。");
          return asDraft(f);
        } catch (e) {
          setIndex(i);
          if (forms.length > 1 && e instanceof FieldError)
            throw new FieldError("第 " + (i + 1) + " 条 · " + e.message);
          throw e;
        }
      });
      if (entry) await reviseRate(entry, drafts[0]);
      else {
        const original: Original = file
          ? { kind: "file", token: file.token, mapping }
          : { kind: "text", text };
        await submitRates(original, drafts);
      }
      return await saved();
    } catch (e) {
      fail(e, "保存失败，请检查报价字段或重试。");
      return false;
    } finally {
      setSaving(false);
    }
  }
  const newQuote = kind === "freight" && !entry;
  const source = file ? file.text : text;
  const modelHint = !file
    ? `${text.trim() ? "" : "粘贴原文后可用。"}「提取报价」只在本机处理，「用模型识别」会把全文发给你选的模型厂商。`
    : file.sheet
      ? "表格请按列生成草稿，没有可发送给模型的文字。"
      : file.text?.trim()
        ? "会把上面的原件文字发给你选的模型厂商。"
        : "没有从原件提取出文字，不能用模型识别。请对照原件填写。";
  const recognize = (
    <Button
      type="button"
      ref={modelButton}
      disabled={!source?.trim()}
      aria-describedby="rate-model-hint"
      variant="outline"
      onClick={() => setIdentifying(true)}
    >
      用模型识别
    </Button>
  );
  return (
    <Card className="min-w-0">
      {/* 日期行按可用宽度分列：停靠的对话栏会让这里比窗口窄得多。 */}
      <CardContent className="@container grid min-w-0 gap-4 text-sm">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-base font-medium">
            {entry ? "修订草稿" : "录入" + kinds[kind]}
          </h2>
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={back}
          >
            返回费率库
          </Button>
        </div>
        <p className="text-muted-foreground">
          {newQuote
            ? "原件在本机读取和提取，点「用模型识别」并确认后才会把文字发给你选的模型厂商。"
            : "仅在本机处理。"}
          请勿导入客户或订单资料。保存后进入待确认，负责人对照原件确认后才参与成本计算。
        </p>
        {locked && (
          <p className="rounded-md bg-muted p-3">
            内置 Agent 正在识别报价，结束前不能录入新的报价或费率。
          </p>
        )}
        <fieldset disabled={busy || locked} className="grid min-w-0 gap-4">
          {entry ? (
            <SavedOriginal entry={entry} />
          ) : (
            <>
              {!text && (
                <div className="grid gap-2">
                  <label htmlFor="rate-file">报价文件</label>
                  <FileInput
                    key={fileAttempt}
                    id="rate-file"
                    disabled={busy || !!file}
                    accept=".xlsx,.pdf,.png,.jpg,.jpeg,.txt"
                    onFileSelect={(f) => void choose(f)}
                  />
                  <span className="text-muted-foreground">
                    Excel（.xlsx）、PNG、JPEG、PDF 最多 5 MiB，UTF-8 文本最多
                    256 KiB。表格读取第一个可见工作表，最多 200 行数据。
                  </span>
                </div>
              )}
              {reading && <p role="status">正在本机读取并识别原件…</p>}
              {file ? (
                <div className="grid min-w-0 gap-3 rounded-lg border p-4">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <h3 className="font-medium">
                      {toolNames[file.tool]} · 原件预览
                    </h3>
                    {!mapped && (
                      <Button
                        type="button"
                        variant="outline"
                        onClick={clearFile}
                      >
                        移除原件
                      </Button>
                    )}
                  </div>
                  <SourceView view={file} />
                  {mapping && file.sheet && !mapped && (
                    <ExcelMapping
                      mapping={mapping}
                      sheet={file.sheet}
                      mappings={lib.mappings}
                      update={setMapping}
                      apply={applyColumns}
                    />
                  )}
                  {newQuote && !mapped && (
                    <div className="grid justify-items-start gap-2">
                      {recognize}
                      <p id="rate-model-hint" className="text-muted-foreground">
                        {modelHint}
                      </p>
                    </div>
                  )}
                </div>
              ) : (
                <div className="grid gap-2">
                  <label htmlFor="rate-source">
                    {kind === "freight" ? "报价原文" : "费率原文与出处"}
                  </label>
                  <Textarea
                    id="rate-source"
                    rows={3}
                    placeholder={
                      kind === "freight"
                        ? "可粘贴微信文字，包含货代、渠道、目的地、包税、时效和带单位单价。"
                        : "粘贴费率表原文、文档名称和出处，供负责人核对。"
                    }
                    value={text}
                    onChange={(e) => {
                      clearExtraction();
                      setText(e.target.value);
                      setNote("");
                    }}
                  />
                  {kind === "freight" && (
                    <>
                      <div className="flex flex-wrap gap-2">
                        <Button
                          type="button"
                          disabled={!text.trim()}
                          variant="outline"
                          onClick={() => extract(text)}
                        >
                          提取报价
                        </Button>
                        {recognize}
                      </div>
                      <p id="rate-model-hint" className="text-muted-foreground">
                        {modelHint}
                      </p>
                    </>
                  )}
                </div>
              )}
            </>
          )}
          {note && (
            <p role="status" className="rounded-md bg-muted p-3">
              {note}
            </p>
          )}
          {showFields && (
            <>
              {forms.length > 1 && (
                <PickField
                  label="逐条核对"
                  value={String(index)}
                  change={(v) => setIndex(Number(v))}
                  options={forms.map((v, i) => ({
                    value: String(i),
                    label:
                      i +
                      1 +
                      " / " +
                      forms.length +
                      (v.kind === "freight"
                        ? " · " + v.channel + " · " + v.destination
                        : ""),
                  }))}
                />
              )}
              <p className="text-muted-foreground">
                除标明可留空或选填的字段外，其余请填写完整。金额用非负十进制数。
              </p>
              <RateFields
                form={form}
                update={change}
                validDays={lib.policy.validDays}
              />
            </>
          )}
        </fieldset>
        {error && (
          <p
            ref={alert}
            tabIndex={-1}
            role="alert"
            className="rounded-md bg-destructive/10 p-3 text-destructive"
          >
            {error}
          </p>
        )}
        {showFields && (
          <div className="flex flex-wrap justify-end gap-3">
            <Button
              type="button"
              disabled={reading || locked}
              aria-disabled={saving}
              onClick={() => void save()}
            >
              {saving
                ? "保存中…"
                : entry
                  ? "保存修订"
                  : forms.length > 1
                    ? "保存 " + forms.length + " 条到待确认"
                    : "保存到待确认"}
            </Button>
          </div>
        )}
        {identifying && source && (
          <QuoteDialog
            text={source}
            original={
              file
                ? { kind: "file", token: file.token, mapping: null }
                : { kind: "text", text }
            }
            blocked={
              !jobs.running
                ? ""
                : quoting
                  ? "内置 Agent 正在识别报价。"
                  : "内置 Agent 正在处理选品任务。"
            }
            onStarted={(job) => {
              setIdentifying(false);
              onQuoteStarted(job);
            }}
            onFailed={() => void jobs.refresh()}
            onOpenSettings={onOpenSettings}
            onClose={() => {
              setIdentifying(false);
              requestAnimationFrame(() => modelButton.current?.focus());
            }}
          />
        )}
      </CardContent>
    </Card>
  );
}
