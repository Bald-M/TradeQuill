import { useEffect, useRef, useState, type ReactNode } from "react";
import { NumberButton, type Focus } from "@/components/amazon/shortlist/common";
import { Provenance } from "@/components/amazon/shortlist/Provenance";
import { toolLabels, type Citation, type CitationSource } from "@/lib/chat";

type Sourced = Citation & { source: CitationSource };

function sourceFocus({ text, tool, at, source }: Sourced): Focus {
  const toolLabel = tool && (toolLabels[tool] ?? tool);
  const label = toolLabel ? `${text}（${toolLabel}）` : text;
  switch (source.kind) {
    case "evidence":
      return { kind: "evidence", label, evidenceId: source.id };
    case "calculation":
      return { kind: "calculation", label, calculationId: source.id };
    case "parameter":
      return { kind: "parameter", label, parameter: source };
    case "tool":
      return { kind: "tool", label, tool: toolLabel ?? "", at: at ?? "" };
  }
}

/** The number as the platform has it, to check the rounding and what it was said to be. */
function Original({ text, value, unit, place, others = [] }: Citation) {
  if (!value) return null;
  // A ratio is kept as a fraction, with the unit 比例 or none at all.
  const amount = (value: string, unit?: string | null) =>
    unit && unit !== "比例"
      ? `${value} ${unit}`
      : unit || /(?:%|％|percent|pct)\s*[)）]?$/i.test(text)
        ? `${value}（比率）`
        : value;
  return (
    <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
      <dt className="text-muted-foreground">平台原值</dt>
      <dd className="font-medium tabular-nums">{amount(value, unit)}</dd>
      {place && (
        <>
          <dt className="text-muted-foreground">位置</dt>
          <dd>{place}</dd>
        </>
      )}
      {others.length > 0 && (
        <>
          <dt className="text-muted-foreground">其他一致的位置</dt>
          <dd>
            <ul>
              {others.slice(0, 8).map((other) => (
                <li key={other.place}>
                  {other.place}
                  {(other.value !== value || other.unit !== unit) &&
                    `：${amount(other.value, other.unit)}`}
                </li>
              ))}
            </ul>
            {others.length > 8 && (
              <p className="text-muted-foreground">另有更多位置未列出</p>
            )}
          </dd>
        </>
      )}
    </dl>
  );
}

/** Message text in which every number the platform checked says where it came from. */
export function CitedText({
  content,
  citations,
}: {
  content: string;
  citations: Citation[];
}) {
  const [opened, setOpened] = useState<Sourced | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  // The source dialog leaves focus to its opener.
  useEffect(() => {
    if (opened) return;
    opener.current?.focus();
    opener.current = null;
  }, [opened]);

  // Stopped before any text came, but after tools ran.
  if (!content)
    return <p className="text-sm text-muted-foreground">没有收到正文</p>;

  const parts: ReactNode[] = [];
  let end = 0;
  for (const citation of [...citations].sort((a, b) => a.start - b.start)) {
    const { start, text, state, source } = citation;
    // A shifted offset would vouch for the wrong number, so it marks nothing.
    if (start < end || content.slice(start, citation.end) !== text) continue;
    parts.push(content.slice(end, start));
    end = citation.end;
    parts.push(
      state === "sourced" && source ? (
        <NumberButton
          key={start}
          label={text}
          onClick={() => {
            opener.current = document.activeElement as HTMLElement | null;
            setOpened({ ...citation, source });
          }}
        >
          {text}
        </NumberButton>
      ) : (
        <span key={start}>
          {text}
          {state === "user" ? (
            <span className="ml-1 text-xs whitespace-nowrap text-muted-foreground">
              你输入的
            </span>
          ) : (
            <span className="mx-1 rounded bg-warning px-1 text-xs whitespace-nowrap text-warning-foreground">
              未核实
            </span>
          )}
        </span>
      ),
    );
  }
  parts.push(content.slice(end));
  const unverified = citations.filter((c) => c.state === "unverified").length;

  return (
    <>
      <div className="text-sm leading-6 break-words whitespace-pre-wrap">
        {parts}
      </div>
      {unverified > 0 && (
        <p className="rounded-md bg-warning px-2 py-1 text-xs leading-5 text-warning-foreground">
          有 {unverified} 个数字没有平台出处，请勿直接采用。
        </p>
      )}
      {citations.some((c) => c.state === "sourced") && (
        <p className="text-xs leading-5 text-muted-foreground">
          带下划线的数字与平台给出的一致（可能经四舍五入），可点开看出处；不代表整句话正确。
        </p>
      )}
      {opened && (
        <Provenance focus={sourceFocus(opened)} onClose={() => setOpened(null)}>
          <Original {...opened} />
        </Provenance>
      )}
    </>
  );
}
