import { Button } from "@/components/ui/button";
import type { Mapping, Sheet } from "@/lib/logistics-rates";
import { Field, PickField } from "./controls";
import { autoMap, columnNames } from "./import";

export function ExcelMapping({
  mapping,
  mappings,
  sheet,
  update,
  apply,
}: {
  mapping: Mapping;
  mappings: Mapping[];
  sheet: Sheet;
  update: (next: Mapping) => void;
  apply: () => void;
}) {
  const options = [
    { label: "不导入", value: "" },
    ...sheet.headers.map((value) => ({ label: value, value })),
  ];
  const selected = mappings.find(
    (m) => m.forwarder === mapping.forwarder && m.columns === mapping.columns,
  );
  return (
    <section className="grid min-w-0 gap-4">
      <h3 className="font-medium">Excel 列映射 · {sheet.rows.length} 行</h3>
      <p className="text-muted-foreground">
        每份表格对应一家货代。请核对渠道和单价列，其余信息也可生成后补全。保存时会记住这家货代的表头名称。
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        <PickField
          label="货代模板"
          value={selected?.forwarder ?? ""}
          options={[
            { value: "", label: "手动对应" },
            ...mappings.map((m) => ({
              label: m.forwarder,
              value: m.forwarder,
            })),
          ]}
          change={(name) =>
            update(
              mappings.find((m) => m.forwarder === name) ?? {
                forwarder: "",
                columns: autoMap(sheet.headers),
              },
            )
          }
        />
        <Field
          label="模板货代"
          value={mapping.forwarder}
          change={(forwarder) => update({ ...mapping, forwarder })}
        />
      </div>
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {Object.entries(columnNames).map(([key, name]) => {
          const value = mapping.columns[key] ?? "";
          return (
            <PickField
              key={key}
              label={name + "列"}
              value={value}
              options={
                value && !sheet.headers.includes(value)
                  ? [
                      ...options,
                      { value, label: "缺少 " + value, disabled: true },
                    ]
                  : options
              }
              change={(header) => {
                const columns = { ...mapping.columns };
                if (header) columns[key] = header;
                else delete columns[key];
                update({ ...mapping, columns });
              }}
            />
          );
        })}
      </div>
      <Button
        variant="outline"
        className="justify-self-start"
        type="button"
        onClick={apply}
      >
        按列生成草稿
      </Button>
    </section>
  );
}
