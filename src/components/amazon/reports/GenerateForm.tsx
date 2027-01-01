import { useId, useState } from "react";
import { DateTimeField } from "@/components/ui/date-time-field";
import { Input } from "@/components/ui/input";
import { SelectField } from "@/components/ui/select";
import { useDraftChanged } from "@/components/ui/unsaved-changes";
import { localDateValue } from "@/lib/business";
import { dateInputError } from "@/lib/date-input";
import { generateReport, type ReportView } from "@/lib/amazon-reports";
import { FieldProblem, ReportForm, useReportForm, type Editor } from "./common";

export function GenerateForm({
  candidateId,
  report,
  editor,
  onGenerated,
}: {
  candidateId: string;
  /** 当前显示的版本，带入它的发货日和方案；还没有报告时为 null。 */
  report: ReportView | null;
  editor: Editor;
  onGenerated: (result: { reportNo: number; created: boolean }) => void;
}) {
  const id = useId();
  // 本版的发货日已过时，按原日期只会得到同一版，改填今天。
  // 旧版的 shipPassed 恒为 false，所以直接比较日期。
  const today = localDateValue();
  const [shipOn, setShipOn] = useState(
    report && report.version.shipOn > today ? report.version.shipOn : today,
  );
  const [channel, setChannel] = useState(report?.version.channel ?? "");
  const [daily, setDaily] = useState(report?.version.dailySales ?? "");
  const [peakStartOn, setPeakStartOn] = useState(
    report?.content.peakStartOn ?? "",
  );
  const channels = [
    ...new Set([
      ...(channel ? [channel] : []),
      ...(report?.content.cost.rows.map((row) => row.channel) ?? []),
    ]),
  ];
  const form = useReportForm({
    id,
    dirty: useDraftChanged([shipOn, channel, daily, peakStartOn]),
    check: () => {
      const problem = dateInputError(shipOn);
      if (problem)
        return { field: `${id}-shipOn`, message: `计划发货日期：${problem}` };
      if (
        daily &&
        (!/^\d{1,9}(\.\d{1,3})?$/.test(daily) || !/[1-9]/.test(daily))
      )
        return {
          field: `${id}-dailySales`,
          message: "目标日销应为正数，整数最多 9 位，小数最多 3 位。",
        };
      const peakProblem = peakStartOn && dateInputError(peakStartOn);
      return peakProblem
        ? {
            field: `${id}-peakStartOn`,
            message: `旺季开始日期：${peakProblem}`,
          }
        : "";
    },
    submit: () =>
      generateReport(candidateId, {
        shipOn,
        channel: channel || null,
        dailySales: daily || null,
        peakStartOn: peakStartOn || null,
      }),
    editor,
    onSaved: (result) => {
      onGenerated(result);
      return editor.saved(result.id);
    },
  });
  return (
    <ReportForm
      form={form}
      title={report ? "生成新版本" : "生成报告"}
      submitLabel="生成"
    >
      <p className="text-xs leading-5 text-muted-foreground">
        {report
          ? "按现有数据和计划发货日生效的参数重算，旧版保留不变。评分和结论要在新版重新填写。"
          : "按现有数据和计划发货日生效的参数计算。生成后再评分、评审和给出结论。"}
      </p>
      <div className="grid grid-cols-2 gap-3">
        <div className="space-y-1.5">
          <label htmlFor={`${id}-shipOn`} className="text-sm font-medium">
            计划发货日期
          </label>
          <DateTimeField
            id={`${id}-shipOn`}
            {...form.invalid(`${id}-shipOn`)}
            label="计划发货日期"
            value={shipOn}
            required
            onChange={setShipOn}
          />
          <FieldProblem form={form} field={`${id}-shipOn`} />
        </div>
        <div className="space-y-1.5">
          <label id={`${id}-channel-label`} className="text-sm font-medium">
            头程渠道
          </label>
          <SelectField
            id={`${id}-channel`}
            {...form.invalid(`${id}-channel`)}
            aria-labelledby={`${id}-channel-label`}
            value={channel}
            options={[
              { value: "", label: "按产品方案" },
              ...channels.map((value) => ({ value, label: value })),
            ]}
            onValueChange={setChannel}
          />
          <FieldProblem form={form} field={`${id}-channel`} />
        </div>
        <div className="space-y-1.5">
          <label htmlFor={`${id}-dailySales`} className="text-sm font-medium">
            目标日销
          </label>
          <Input
            id={`${id}-dailySales`}
            {...form.invalid(`${id}-dailySales`)}
            inputMode="decimal"
            placeholder="按产品方案"
            value={daily}
            onChange={(event) => setDaily(event.target.value)}
          />
          <FieldProblem form={form} field={`${id}-dailySales`} />
        </div>
        <div className="space-y-1.5">
          <label htmlFor={`${id}-peakStartOn`} className="text-sm font-medium">
            旺季开始日期（选填）
          </label>
          <DateTimeField
            id={`${id}-peakStartOn`}
            {...form.invalid(`${id}-peakStartOn`)}
            label="旺季开始日期"
            value={peakStartOn}
            onChange={setPeakStartOn}
          />
          <FieldProblem form={form} field={`${id}-peakStartOn`} />
        </div>
      </div>
      <p className="text-xs leading-5 text-muted-foreground">
        季节型产品填旺季开始日期后，货要在这天或之前上架，平台按收货上架天数和各渠道时效倒推最晚发货日。
      </p>
    </ReportForm>
  );
}
