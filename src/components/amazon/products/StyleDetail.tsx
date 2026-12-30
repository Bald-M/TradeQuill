import { useEffect, useRef, useState } from "react";
import { ChevronRight, Pencil, Plus, RefreshCw } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import {
  useGuardedNavigation,
  useNavigationSaving,
} from "@/components/ui/unsaved-changes";
import { actorLabel } from "@/lib/amazon-ops";
import {
  getProduct,
  type CodeRow,
  type OwnerKind,
  type Variant,
} from "@/lib/product-archive";
import { shortTime } from "../shortlist/common";
import { CodeForm, EndForm } from "./CodeForm";
import { blankCode, codeNames, kindOf, toCode } from "./CodeFields";
import {
  codeText,
  ReadingStatus,
  reveal,
  specText,
  useReading,
  variantText,
  voided,
} from "./common";
import { StyleForm, VariantForm } from "./StyleForm";

type View =
  | { page: "detail" | "style" }
  | { page: "variant"; variant?: Variant }
  | { page: "bind"; variant: Variant; kind: OwnerKind }
  | { page: "correct" | "end"; row: CodeRow };

const asinText = ({ code }: CodeRow) =>
  code.kind === "storeSku"
    ? (code.asin ? "ASIN " + code.asin : "未填 ASIN") +
      (code.fnsku ? " · FNSKU " + code.fnsku : "")
    : "";

function CurrentCodes({
  variant,
  kind,
  disabled,
  show,
}: {
  variant: Variant;
  kind: OwnerKind;
  disabled: boolean;
  show: (view: View) => void;
}) {
  const rows = variant.codes.filter(
    (row) => kindOf(row.code) === kind && row.effectiveTo === null,
  );
  return (
    <div className="grid min-w-0 content-start gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="font-medium">{codeNames[kind]}</h4>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={disabled}
          aria-label={"为 " + variant.code + " 关联" + codeNames[kind]}
          onClick={() => show({ page: "bind", variant, kind })}
        >
          <Plus aria-hidden="true" />
          关联{codeNames[kind]}
        </Button>
      </div>
      {rows.length ? (
        <ul className="grid min-w-0 divide-y rounded-md border">
          {rows.map((row) => {
            const name = row.code.ownerName + " " + codeText(row.code);
            return (
              <li
                key={row.id}
                className="flex flex-wrap items-start justify-between gap-2 p-3"
              >
                <div className="grid min-w-0 flex-1 basis-48 gap-0.5 leading-6 wrap-anywhere">
                  <span>
                    {row.code.ownerName} ·{" "}
                    <strong className="font-medium">
                      {codeText(row.code)}
                    </strong>
                  </span>
                  {kind === "store" && <span>{asinText(row)}</span>}
                  <span className="text-muted-foreground">
                    {row.effectiveFrom} 起 · 来源：{row.source}
                  </span>
                </div>
                <div className="flex gap-1">
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={disabled}
                    aria-label={"更正 " + name}
                    onClick={() => show({ page: "correct", row })}
                  >
                    更正
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={disabled}
                    aria-label={"停用 " + name}
                    onClick={() => show({ page: "end", row })}
                  >
                    停用
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-muted-foreground">还没有关联{codeNames[kind]}。</p>
      )}
    </div>
  );
}

function CodeHistory({ variant }: { variant: Variant }) {
  if (!variant.codes.length) return null;
  return (
    <Collapsible className="group/history border-t pt-3">
      <CollapsibleTrigger className="flex items-center gap-2 rounded-md text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <ChevronRight
          aria-hidden="true"
          className="size-4 text-muted-foreground transition-transform group-data-[state=open]/history:rotate-90"
        />
        编码历史（{variant.codes.length} 条）
      </CollapsibleTrigger>
      <CollapsibleContent className="pt-3">
        <ol
          aria-label={variant.code + " 的编码历史"}
          className="ml-2 border-l leading-6"
        >
          {variant.codes.map((row) => (
            <li
              key={row.id}
              className="relative grid min-w-0 gap-0.5 pb-4 pl-5 wrap-anywhere"
            >
              <span
                aria-hidden="true"
                className="absolute top-2 -left-1.5 size-3 rounded-full border-2 border-background bg-primary"
              />
              <div className="flex flex-wrap items-center gap-2">
                <span>
                  {row.effectiveTo && !voided(row)
                    ? `${row.effectiveFrom} 至 ${row.effectiveTo}（不含结束日）`
                    : row.effectiveFrom + " 起"}
                </span>
                <Badge variant={row.effectiveTo ? "outline" : "secondary"}>
                  {!row.effectiveTo
                    ? "当前有效"
                    : voided(row)
                      ? "已作废"
                      : "已结束"}
                </Badge>
              </div>
              <span>
                {row.code.ownerName} · {codeNames[kindOf(row.code)]}{" "}
                {codeText(row.code)}
                {row.code.kind === "storeSku" && " · " + asinText(row)}
              </span>
              {voided(row) && (
                <span>按日期查不到这条映射，已处理订单按映射编号还原。</span>
              )}
              {row.endedReason && <span>结束原因：{row.endedReason}</span>}
              <span className="text-muted-foreground">来源：{row.source}</span>
              <span className="text-xs text-muted-foreground">
                {actorLabel(row.enteredBy)} {shortTime(row.enteredAt)} 录入
                {row.effectiveTo &&
                  ` · ${actorLabel(row.updatedBy)} ${shortTime(row.updatedAt)} 结束`}{" "}
                · 映射编号 {row.id}
              </span>
            </li>
          ))}
        </ol>
      </CollapsibleContent>
    </Collapsible>
  );
}

/** 一个款式的子款、当前编码和编码历史。每次打开都重新读取。 */
export function StyleDetail({
  styleId,
  opening,
  back,
  open,
  openOwners,
}: {
  styleId: string;
  /** 打开后显示的提示，例如刚完成的保存。 */
  opening: string;
  back: () => void;
  open: (styleId: string) => void;
  openOwners: () => void;
}) {
  const [view, setView] = useState<View>({ page: "detail" });
  const container = useRef<HTMLElement>(null);
  const guard = useGuardedNavigation();
  const saving = useNavigationSaving();
  const reading = useReading(() => getProduct(styleId), {
    fallback: "无法读取款式，请重试。",
    opening,
  });
  const { data, loading, notice, blocked } = reading;
  function show(next: View, variantId?: string) {
    setView(next);
    reading.setNotice("");
    reveal(container, variantId);
  }
  // 保存后回到刚才处理的子款，连续关联多个子款时不用重新找位置。
  const target = useRef<string>(undefined);
  useEffect(() => {
    if (blocked || !target.current) return;
    reveal(container, target.current);
    target.current = undefined;
  }, [blocked, data]);
  function saved(message: string, variantId?: string) {
    show({ page: "detail" });
    target.current = variantId;
    return reading.load(message);
  }
  const from =
    view.page === "variant" || view.page === "bind"
      ? view.variant?.id
      : view.page === "correct" || view.page === "end"
        ? view.row.variantId
        : undefined;
  const toDetail = {
    label: "返回款式",
    go: () => guard(() => show({ page: "detail" }, from)),
  };
  return (
    <section
      ref={container}
      tabIndex={-1}
      aria-label={"款式 " + (data?.style.code ?? "")}
      className="grid min-w-0 gap-4 outline-none"
    >
      {view.page === "detail" && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <Button type="button" variant="outline" onClick={back}>
            返回商品列表
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={blocked || saving}
            onClick={() => void reading.load()}
          >
            <RefreshCw aria-hidden="true" />
            刷新
          </Button>
        </div>
      )}
      <ReadingStatus {...reading} />
      {!data || (blocked && notice) ? (
        loading && <p role="status">正在读取款式…</p>
      ) : view.page === "style" ? (
        <StyleForm
          style={data.style}
          back={toDetail}
          saved={() => saved("已保存款式。")}
        />
      ) : view.page === "variant" ? (
        <VariantForm
          styleId={styleId}
          variant={view.variant}
          back={toDetail}
          saved={(id) =>
            saved(view.variant ? "已保存子款。" : "已新建子款。", id)
          }
        />
      ) : view.page === "bind" ? (
        <CodeForm
          variantId={view.variant.id}
          target={data.style.code + " / " + variantText(view.variant)}
          code={toCode(view.kind, blankCode)}
          owners={data}
          back={toDetail}
          open={open}
          openOwners={openOwners}
          saved={() => saved("已保存关联。", from)}
        />
      ) : view.page === "correct" ? (
        <CodeForm
          variantId={view.row.variantId}
          code={view.row.code}
          correcting={{ row: view.row, family: data }}
          owners={data}
          back={toDetail}
          open={open}
          openOwners={openOwners}
          saved={() => saved("已保存更正。", from)}
        />
      ) : view.page === "end" ? (
        <EndForm
          row={view.row}
          back={toDetail}
          saved={() => saved("已停用映射。", from)}
        />
      ) : (
        <>
          <Card className="min-w-0">
            <CardContent className="grid min-w-0 gap-2 leading-6">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <h2 className="min-w-0 flex-1 text-base font-medium wrap-anywhere">
                  {data.style.code} {data.style.name}
                </h2>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={blocked || saving}
                  onClick={() => show({ page: "style" })}
                >
                  <Pencil aria-hidden="true" />
                  编辑款式
                </Button>
              </div>
              {data.style.notes && (
                <p className="whitespace-pre-wrap wrap-anywhere">
                  {data.style.notes}
                </p>
              )}
              <p className="text-muted-foreground">
                {actorLabel(data.style.updatedBy)}{" "}
                {shortTime(data.style.updatedAt)} 更新
              </p>
            </CardContent>
          </Card>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h2 className="text-base font-medium">
              子款（{data.variants.length}）
            </h2>
            <Button
              type="button"
              disabled={blocked || saving}
              onClick={() => show({ page: "variant" })}
            >
              <Plus aria-hidden="true" />
              新建子款
            </Button>
          </div>
          {!data.variants.length && (
            <Card>
              <CardContent className="grid justify-items-center gap-2 py-5 text-center">
                <h3 className="text-base font-medium">还没有子款</h3>
                <p className="max-w-lg leading-6 text-muted-foreground">
                  每种颜色、尺寸或数量建一个子款，再分别关联厂家款号和店铺
                  SKU。没有规格区分时，建一个单一规格的子款。
                </p>
              </CardContent>
            </Card>
          )}
          {data.variants.map((variant) => (
            <section
              key={variant.id}
              data-variant-id={variant.id}
              tabIndex={-1}
              aria-label={"子款 " + variant.code}
              className="grid min-w-0 gap-4 rounded-xl border p-4 outline-none"
            >
              <div className="flex flex-wrap items-start justify-between gap-3">
                <h3 className="min-w-0 flex-1 leading-6 font-medium wrap-anywhere">
                  {variant.code}
                  <span className="block font-normal text-muted-foreground">
                    {specText(variant.attributes)}
                  </span>
                </h3>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={blocked || saving}
                  aria-label={"编辑子款 " + variant.code}
                  onClick={() => show({ page: "variant", variant })}
                >
                  <Pencil aria-hidden="true" />
                  编辑子款
                </Button>
              </div>
              <div className="grid min-w-0 gap-4 xl:grid-cols-2">
                {(["store", "factory"] as const).map((kind) => (
                  <CurrentCodes
                    key={kind}
                    variant={variant}
                    kind={kind}
                    disabled={blocked || saving}
                    show={show}
                  />
                ))}
              </div>
              <CodeHistory variant={variant} />
            </section>
          ))}
        </>
      )}
    </section>
  );
}
