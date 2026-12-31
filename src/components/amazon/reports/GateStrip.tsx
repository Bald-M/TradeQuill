import { Check, CircleAlert, Clock3, Minus, X } from "lucide-react";
import { ruleLabels } from "@/lib/amazon-ops";
import type { GateStatus, GateView, ReportContent } from "@/lib/amazon-reports";
import { ruleFocus, type OpenFocus } from "../shortlist/common";
import { Block, gateLabels } from "./common";

const icons: Record<GateStatus, typeof Check> = {
  pass: Check,
  review: CircleAlert,
  pending: Clock3,
  exclude: X,
  notStarted: Minus,
};

const tones: Record<GateStatus, string> = {
  pass: "",
  review: "bg-warning text-warning-foreground",
  pending: "text-muted-foreground",
  // 浅色主题下红字配浅红底只有 3.97:1，文字用正常颜色，图标仍是红的。
  exclude: "border-destructive/40 bg-destructive/10 [&_svg]:text-destructive",
  notStarted: "border-dashed text-muted-foreground",
};

export function GateStrip({
  gates,
  content,
  onFocus,
}: {
  gates: GateView[];
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  return (
    <Block id="report-gates" title="门禁 G1–G9">
      {/* 按可用宽度分列，滚动条和停靠的对话栏都会占掉窗口的一部分。不到 58rem 时，九列放不下「需人工判断」。 */}
      <div className="@container">
        <ol className="grid grid-cols-3 gap-2 @min-[58rem]:grid-cols-9">
          {gates.map(({ gate, label, status, reasons, rules }) => {
            const Icon = icons[status];
            return (
              <li key={gate} className="min-w-0">
                <button
                  type="button"
                  aria-label={`${gate} ${label} ${gateLabels[status]}：查看依据`}
                  className={`flex h-full w-full flex-col items-start gap-1 rounded-md border p-2 text-left text-xs outline-none hover:border-ring focus-visible:ring-2 focus-visible:ring-ring ${tones[status]}`}
                  onClick={(event) => {
                    event.currentTarget.focus();
                    onFocus({
                      kind: "gate",
                      label: `${gate} ${label}`,
                      status: gateLabels[status],
                      reasons,
                      rules: rules.map((rule) => {
                        const { cell, inputs } = ruleFocus(content, rule, "");
                        return {
                          // 简化表里的名称只说 P0/P1，准入门禁看的是 P2。
                          label:
                            rule === "risk" ? "风险分级" : ruleLabels[rule],
                          cell,
                          inputs,
                        };
                      }),
                    });
                  }}
                >
                  <span className="font-mono">{gate}</span>
                  <span className="text-foreground">{label}</span>
                  <span className="flex items-center gap-1 font-medium">
                    <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                    {gateLabels[status]}
                  </span>
                </button>
              </li>
            );
          })}
        </ol>
      </div>
      <p className="text-xs leading-5 text-muted-foreground">
        点开看依据。任何一项未通过都判为淘汰，综合评分不能抵消。G9
        在定款采购之后才开始，不影响定款。
      </p>
    </Block>
  );
}
