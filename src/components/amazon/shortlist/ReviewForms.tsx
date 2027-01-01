import { useId, useState } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import { useUnsavedChanges } from "@/components/ui/unsaved-changes";
import {
  decideP2,
  errorText,
  overrideRule,
  ruleLabels,
  type P2Decision,
  type RiskView,
  type RuleKey,
  type ShortlistRow,
  type ShortlistOptions,
} from "@/lib/amazon-ops";
import { fillingOutside } from "@/lib/focus";
import { p2Labels, productName } from "./common";

/** 「保存后离开」保存较慢时，用户可能已在对话栏里输入，这时打开的表单不抢焦点。 */
function useOpenFocus() {
  return useState(() => !fillingOutside())[0];
}

export function OverrideForm({
  row,
  options,
  rules,
  asOf,
  onClose,
  onSaved,
}: {
  row: ShortlistRow;
  rules: RuleKey[];
  options: ShortlistOptions;
  asOf: string;
  onClose: () => void;
  onSaved: () => Promise<boolean>;
}) {
  const id = useId();
  const autoFocus = useOpenFocus();
  const [rule, setRule] = useState<RuleKey>(rules[0]);
  const [ownerConfirmed, setOwnerConfirmed] = useState(false);
  const [accessoryConfirmed, setAccessoryConfirmed] = useState(false);
  const needsAccessory =
    rule === "risk" && row.risks.some((r) => r.level === "P1");
  const needsOwner = rule === "risk" && row.risks.some((r) => r.level === "P0");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    if (busy) return false;
    if (!reason.trim()) {
      setError("请填写放行理由。");
      return false;
    }
    if (needsOwner && !ownerConfirmed) {
      setError("P0 风险须由负责人确认放行。");
      return false;
    }
    if (needsAccessory && !accessoryConfirmed) {
      setError("P1 仅可放行不带电的低认证配件。");
      return false;
    }
    setBusy(true);
    setError("");
    try {
      await overrideRule(
        row.id,
        rule,
        reason.trim(),
        asOf,
        options,
        row.rules[rule].reviewKey,
        {
          ownerConfirmed: needsOwner && ownerConfirmed,
          accessoryConfirmed: needsAccessory && accessoryConfirmed,
        },
      );
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
      return false;
    }
    return onSaved();
  };
  useUnsavedChanges({
    dirty: reason.trim() !== "" || ownerConfirmed || accessoryConfirmed,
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
        放行「{productName(row)}」的标红门槛
      </p>
      <div className="space-y-1.5">
        <label id={`${id}-rule`} className="text-sm font-medium">
          门槛
        </label>
        <SelectField
          aria-labelledby={`${id}-rule`}
          value={rule}
          options={rules.map((key) => ({ value: key, label: ruleLabels[key] }))}
          disabled={busy}
          onValueChange={(value) => {
            setRule(value as RuleKey);
            setOwnerConfirmed(false);
            setError("");
          }}
        />
        {rule === "risk" && (
          <p className="text-xs text-muted-foreground">
            本次放行{" "}
            {row.risks
              .filter((r) => r.level === "P0" || r.level === "P1")
              .map((r) => r.level + " " + r.label)
              .join("、")}
            。P2 风险仍须逐条判定。
          </p>
        )}
      </div>
      <div className="space-y-1.5">
        {needsOwner && (
          <label className="flex items-center gap-2 text-sm">
            <Checkbox
              checked={ownerConfirmed}
              disabled={busy}
              onChange={(event) => setOwnerConfirmed(event.target.checked)}
            />
            我是负责人，确认复核并放行上述 P0 风险
          </label>
        )}
        {needsAccessory && (
          <label className="flex items-center gap-2 text-sm">
            <Checkbox
              checked={accessoryConfirmed}
              disabled={busy}
              onChange={(event) => setAccessoryConfirmed(event.target.checked)}
            />
            已核实上述 P1 项均为不带电的低认证配件
          </label>
        )}
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          放行理由（必填，写入审计日志）
        </label>
        <Textarea
          disabled={busy}
          maxLength={1000}
          id={`${id}-reason`}
          autoFocus={autoFocus}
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

export function P2Form({
  row,
  risk,
  legacyRows,
  asOf,
  onClose,
  onSaved,
}: {
  row?: ShortlistRow;
  risk: Pick<RiskView, "id" | "version" | "label"> & { note?: string | null };
  legacyRows?: ShortlistRow[];
  asOf: string;
  onClose: () => void;
  onSaved: () => Promise<boolean>;
}) {
  const [assigned, setAssigned] = useState("");
  const candidateId = row?.id ?? assigned;
  const id = useId();
  const autoFocus = useOpenFocus();
  const [decision, setDecision] = useState<P2Decision | "">("");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    if (busy) return false;
    if (!candidateId) {
      setError("请选择历史判定单对应的候选产品。");
      return false;
    }
    if (!decision || !reason.trim()) {
      setError(!decision ? "请选择判定结果。" : "请填写判定理由。");
      return false;
    }
    setBusy(true);
    setError("");
    try {
      const target = legacyRows
        ? { id: risk.id, version: risk.version, legacyCandidateId: candidateId }
        : risk;
      await decideP2(target, decision, reason.trim(), asOf);
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
      return false;
    }
    return onSaved();
  };
  useUnsavedChanges({
    dirty: decision !== "" || reason.trim() !== "" || !!assigned,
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
        判定{row ? `「${productName(row)}」的` : "历史"} P2 风险 {risk.label}
      </p>
      {!row && legacyRows && (
        <div className="space-y-1">
          <label id={`${id}-candidate`} className="text-sm font-medium">
            对应候选产品
          </label>
          <SelectField
            aria-labelledby={`${id}-candidate`}
            value={assigned}
            disabled={busy}
            options={[
              { value: "", label: "请选择候选产品" },
              ...legacyRows.map((r) => ({
                value: r.id,
                label: `${productName(r)} · ${r.asin}`,
              })),
            ]}
            onValueChange={setAssigned}
          />
        </div>
      )}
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
                autoFocus={autoFocus && index === 0}
                disabled={busy}
                checked={decision === value}
                className="dark:scheme-dark"
                onChange={() => setDecision(value)}
              />
              {p2Labels[value]}
            </label>
          ))}
        </div>
        <p className="text-xs text-muted-foreground">
          「补资料」后仍不能进入报告，资料补齐后请在此重新判定。
        </p>
      </fieldset>
      <div className="space-y-1.5">
        <label htmlFor={`${id}-reason`} className="text-sm font-medium">
          判定理由（必填）
        </label>
        <Textarea
          disabled={busy}
          maxLength={1000}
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
