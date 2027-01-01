import { actorLabel, CHECKS } from "@/lib/amazon-ops";
import type {
  Competitor,
  Figure,
  Handoff,
  ReportContent,
  ReportSection,
} from "@/lib/amazon-reports";
import {
  NumberButton,
  riskStatus,
  shortTime,
  td,
  tdWrap,
  th,
  type OpenFocus,
} from "../shortlist/common";
import { OfferLink } from "../shortlist/MainTable";
import { Block, FigureValue, PlanFigure } from "./common";
import { CostMatrix, Scenarios } from "./CostTables";

const tiers: Record<Competitor["tier"], string> = {
  head: "头部",
  mid: "腰部",
  tail: "尾部",
};

/** 按固定模板显示六部分。数字来自平台，文字来自 Agent，按纯文本显示。 */
export function Sections({
  content,
  handoff,
  onFocus,
}: {
  content: ReportContent;
  handoff: Handoff;
  onFocus: OpenFocus;
}) {
  return (
    <div data-testid="report-sections" className="space-y-5">
      {content.sections.map((section, index) => (
        <Block
          key={section.code}
          id={`report-section-${section.code}`}
          title={`${index + 1}. ${section.title}`}
        >
          {section.code === "product" && (
            <Product content={content} onFocus={onFocus} />
          )}
          {section.code === "cost" ? (
            <>
              <CostMatrix content={content} onFocus={onFocus} />
              <BatchCost handoff={handoff} onFocus={onFocus} />
              <div className="space-y-2">
                <h3 className="text-sm font-medium">竞品价格区间</h3>
                <Figures
                  figures={[...content.sample.prices, ...section.figures]}
                  title={section.title}
                  content={content}
                  onFocus={onFocus}
                />
              </div>
              <Scenarios content={content} onFocus={onFocus} />
            </>
          ) : (
            <Figures
              figures={section.figures}
              title={section.title}
              content={content}
              onFocus={onFocus}
            />
          )}
          {section.code === "competition" && (
            <Sample content={content} onFocus={onFocus} />
          )}
          {section.code === "ip" && (
            <Risks content={content} onFocus={onFocus} />
          )}
          {section.notices.map((notice) => (
            <p
              key={notice}
              className="border-l-2 pl-3 text-sm leading-6 text-muted-foreground"
            >
              {notice}
            </p>
          ))}
          <Analysis section={section} onFocus={onFocus} />
        </Block>
      ))}
    </div>
  );
}

function Figures({
  figures,
  title,
  content,
  onFocus,
}: {
  figures: Figure[];
  /** 所在部分的名称，读屏时说明数字的来处。 */
  title: string;
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  if (!figures.length) return null;
  return (
    <dl className="grid grid-cols-2 gap-x-6 gap-y-3 text-sm lg:grid-cols-3">
      {figures.map((figure) => (
        <div key={figure.key} className="min-w-0">
          <dt className="text-xs text-muted-foreground">{figure.label}</dt>
          <dd className="wrap-anywhere">
            <FigureValue
              figure={figure}
              name={`${title} ${figure.label}`}
              content={content}
              onFocus={onFocus}
            />
          </dd>
        </div>
      ))}
    </dl>
  );
}

function Analysis({
  section: { analysis, title },
  onFocus,
}: {
  section: ReportSection;
  onFocus: OpenFocus;
}) {
  if (!analysis)
    return (
      <p className="text-sm text-muted-foreground">
        Agent 没有提交这一段文字。
      </p>
    );
  const basis = [
    ...analysis.evidenceIds.map((id, index) => ({
      id,
      name: `证据 ${index + 1}`,
      focus: { kind: "evidence" as const, evidenceId: id },
    })),
    ...analysis.calculationIds.map((id, index) => ({
      id,
      name: `计算 ${index + 1}`,
      focus: {
        kind: "calculation" as const,
        calculationId: id,
        value: "",
        lines: [],
      },
    })),
  ];
  return (
    <div className="space-y-1">
      <h3 className="text-sm font-medium">分析</h3>
      <p className="max-w-3xl text-sm leading-7 whitespace-pre-wrap wrap-anywhere">
        {analysis.text}
      </p>
      <p className="flex flex-wrap items-center gap-x-1 text-xs text-muted-foreground">
        {actorLabel(analysis.updatedBy)} · {shortTime(analysis.updatedAt)}
        {basis.length > 0 && " · 依据"}
        {basis.map(({ id, name, focus }) => (
          <NumberButton
            key={id}
            label={`${title} ${name}`}
            onClick={() => onFocus({ ...focus, label: `${title} · ${name}` })}
          >
            {name}
          </NumberButton>
        ))}
      </p>
    </div>
  );
}

function Product({
  content,
  onFocus,
}: {
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const { product } = content;
  return (
    <>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm">
        {(
          [
            ["中文名", product.titleZh],
            ["英文名", product.titleEn],
            ["类目", product.category],
            ["备注", product.notes],
          ] as const
        ).map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="wrap-anywhere">
              {value ?? <span className="text-muted-foreground">未填写</span>}
            </dd>
          </div>
        ))}
        {product.offerUrl && (
          <>
            <dt className="text-muted-foreground">1688 链接</dt>
            <dd>
              <OfferLink url={product.offerUrl} />
            </dd>
          </>
        )}
      </dl>
      <div className="space-y-1">
        <h3 className="text-sm font-medium">六项打勾</h3>
        <ul className="grid grid-cols-2 gap-x-6 gap-y-1 text-sm lg:grid-cols-3">
          {CHECKS.map(([code, label]) => {
            const check = content.checks.find((item) => item.code === code);
            return (
              <li key={code}>
                {check ? (
                  <NumberButton
                    danger={!check.passed}
                    label={`${label} ${check.passed ? "符合" : "不符合"}`}
                    onClick={() => onFocus({ kind: "check", label, check })}
                  >
                    {check.passed ? "✓" : "✗"} {label}
                  </NumberButton>
                ) : (
                  <span className="px-1 text-muted-foreground">
                    — {label}（未判断）
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      </div>
    </>
  );
}

function Risks({
  content,
  onFocus,
}: {
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  if (!content.risks.length)
    return (
      <p className="text-sm text-muted-foreground">Agent 没有报告风险项。</p>
    );
  return (
    <div className="space-y-1">
      <h3 className="text-sm font-medium">风险项</h3>
      <ul className="space-y-1 text-sm">
        {content.risks.map((risk) => {
          const text = `${risk.level ?? "未分级"} ${risk.label} · ${riskStatus(risk)}`;
          return (
            <li key={risk.id}>
              <NumberButton
                danger={risk.status === "exclude" || risk.status === "pending"}
                label={`风险 ${text}`}
                onClick={() =>
                  onFocus({
                    kind: "risk",
                    label: `风险 ${risk.label}`,
                    risk,
                    cell: content.rules.risk,
                  })
                }
              >
                {text}
              </NumberButton>
              {risk.decidedReason && (
                <span className="text-muted-foreground">
                  ：{risk.decidedReason}
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** 首批方案另行保存，不属于报告快照，所以单独取当前方案。 */
function BatchCost({
  handoff: { plan, planReason, closed },
  onFocus,
}: {
  handoff: Handoff;
  onFocus: OpenFocus;
}) {
  return (
    <div className="space-y-1 text-sm">
      <h3 className="font-medium">首批分批方案的单件完整成本</h3>
      {plan ? (
        <p>
          <PlanFigure
            plan={plan}
            field="completePerUnit"
            label="首批方案单件完整成本"
            onFocus={onFocus}
          />
          {(plan.stale || closed) && (
            <span className="text-xs text-muted-foreground">
              {closed ? "任务已结束，这是最后保存的方案" : "方案已过期"}
            </span>
          )}
        </p>
      ) : (
        <p className="text-muted-foreground">
          {closed
            ? "任务已结束，没有保存首批方案。"
            : `缺数据${planReason ? `：${planReason}` : ""}`}
        </p>
      )}
    </div>
  );
}

function Sample({
  content,
  onFocus,
}: {
  content: ReportContent;
  onFocus: OpenFocus;
}) {
  const { reason, competitors, evidenceId } = content.sample;
  return (
    <div className="space-y-2">
      <h3 id="report-sample" className="text-sm font-medium">
        头、腰、尾竞品抽样
      </h3>
      {competitors.length === 0 && (
        <p className="text-sm text-muted-foreground">
          缺数据{reason && `：${reason}`}
        </p>
      )}
      {competitors.length > 0 && (
        <div className="overflow-x-auto rounded-md border dark:scheme-dark">
          <table
            aria-labelledby="report-sample"
            className="w-full border-collapse text-sm"
          >
            <thead className="bg-muted/60">
              <tr className="border-b">
                {["排名", "竞品", "售价", "近 30 天销量"].map((label) => (
                  <th key={label} scope="col" className={th}>
                    {label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {competitors.map(
                ({ asin, title, rank, tier, price, monthlySales }) => (
                  <tr key={asin} className="border-b last:border-b-0">
                    <td className={td}>
                      {evidenceId ? (
                        <NumberButton
                          label={`${asin} 排名 ${rank}`}
                          onClick={() =>
                            onFocus({
                              kind: "evidence",
                              label: `${asin} · 排名`,
                              value: `月销量排名第 ${rank} 名`,
                              evidenceId,
                            })
                          }
                        >
                          {rank} · {tiers[tier]}
                        </NumberButton>
                      ) : (
                        `${rank} · ${tiers[tier]}`
                      )}
                    </td>
                    <th scope="row" className={`${tdWrap} text-left`}>
                      <span className="font-normal">{title}</span>
                      <span className="block font-mono text-xs font-normal text-muted-foreground">
                        {asin}
                      </span>
                    </th>
                    {[price, monthlySales].map((figure) => (
                      <td key={figure.key} className={td}>
                        <FigureValue
                          figure={figure}
                          name={`${asin} ${figure.label}`}
                          content={content}
                          onFocus={onFocus}
                        />
                      </td>
                    ))}
                  </tr>
                ),
              )}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
