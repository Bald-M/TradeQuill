import { useRef, useState } from "react";
import { Plus, RefreshCw, Tags } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  useGuardedNavigation,
  useNavigationSaving,
} from "@/components/ui/unsaved-changes";
import { listProducts, type ProductPage } from "@/lib/product-archive";
import { shortTime } from "../shortlist/common";
import { CodeLookup } from "./CodeLookup";
import { ReadingStatus, reveal, useReading } from "./common";
import { OwnerList } from "./OwnerList";
import { StyleDetail } from "./StyleDetail";
import { StyleForm } from "./StyleForm";

const sections = {
  products: "商品",
  lookup: "编码查询",
  owners: "店铺与厂家",
};
type Section = keyof typeof sections;
type View =
  | { page: Section | "create" }
  // key 让每次打开都重新读取，包括从同一款式的冲突提示返回时。
  | { page: "detail"; styleId: string; opening: string; key: number };

function StyleTable({
  data,
  disabled,
  open,
}: {
  data: ProductPage;
  disabled: boolean;
  open: (styleId: string) => void;
}) {
  return (
    <div
      role="region"
      aria-label="款式列表"
      tabIndex={0}
      className="min-w-0 overflow-x-auto rounded-lg border focus-visible:ring-2 focus-visible:ring-ring"
    >
      <table className="w-full table-fixed text-left text-sm leading-6 tabular-nums">
        <caption className="sr-only">
          款式及 {data.today} 当天有效的编码数量
        </caption>
        <thead className="bg-muted/60">
          <tr>
            <th scope="col" className="px-3 py-2 font-medium">
              款式
            </th>
            <th scope="col" className="w-20 px-3 py-2 font-medium">
              子款
            </th>
            <th scope="col" className="w-24 px-3 py-2 font-medium">
              店铺 SKU
            </th>
            <th scope="col" className="w-20 px-3 py-2 font-medium">
              厂家
            </th>
            <th scope="col" className="w-32 px-3 py-2 font-medium">
              最近更新
            </th>
          </tr>
        </thead>
        <tbody>
          {data.items.map((style) => (
            <tr
              key={style.id}
              className="border-t align-top wrap-anywhere hover:bg-muted/30"
            >
              <th scope="row" className="p-3 font-normal">
                <Button
                  type="button"
                  variant="link"
                  className="h-auto max-w-full p-0 text-left whitespace-normal underline wrap-anywhere"
                  disabled={disabled}
                  onClick={() => open(style.id)}
                >
                  {style.code}
                </Button>
                <span className="block">{style.name}</span>
              </th>
              <td className="p-3">{style.variantCount}</td>
              <td className="p-3">{style.skuCount}</td>
              <td className="p-3">{style.factoryCount}</td>
              <td className="p-3">{shortTime(style.updatedAt)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function ProductArchive() {
  const [page, setPage] = useState(1);
  const [filter, setFilter] = useState("");
  const [view, setView] = useState<View>({ page: "products" });
  const opened = useRef(0);
  const container = useRef<HTMLElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const guard = useGuardedNavigation();
  const saving = useNavigationSaving();
  const reading = useReading(
    // 结果记下自己的筛选条件，重新读取期间不会把“无匹配”当成“没有款式”。
    async () => ({ ...(await listProducts(page, filter)), filter }),
    {
      fallback: "无法读取商品档案，请重试。",
      query: page + ":" + filter,
      delay: filter ? 200 : 0,
    },
  );
  const { data, loading, notice, blocked } = reading;
  const locked = blocked || saving;

  function show(next: View) {
    setView(next);
    reading.setNotice("");
    reveal(container);
  }
  // 款式里的保存会改变列表数量，回到列表时重新读取。
  function showSection(section: Section) {
    show({ page: section });
    if (section === "products") void reading.load();
  }
  const open = (styleId: string, opening = "") =>
    show({ page: "detail", styleId, opening, key: ++opened.current });
  const openOwners = () => guard(() => showSection("owners"));
  const toList = () => guard(() => showSection("products"));
  function changeFilter(value: string) {
    setFilter(value);
    setPage(1);
  }
  function reloadOwners(message: string) {
    show({ page: "owners" });
    return reading.load(message);
  }
  const current: Section =
    view.page === "create" || view.page === "detail" ? "products" : view.page;
  return (
    <section
      ref={container}
      tabIndex={-1}
      aria-label="商品档案"
      className="grid min-w-0 gap-4 text-sm outline-none"
    >
      {!data && loading && <p role="status">正在读取商品档案…</p>}
      <ReadingStatus {...reading} />
      {data && (
        <>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div
              role="group"
              aria-label="商品档案分区"
              className="flex flex-wrap gap-1"
            >
              {(Object.keys(sections) as Section[]).map((section) => (
                <Button
                  key={section}
                  type="button"
                  variant={current === section ? "secondary" : "ghost"}
                  aria-pressed={current === section}
                  disabled={locked}
                  onClick={() => guard(() => showSection(section))}
                >
                  {sections[section]}
                </Button>
              ))}
            </div>
            {view.page === current && (
              <Button
                type="button"
                variant="outline"
                disabled={locked}
                onClick={() => void reading.load()}
              >
                <RefreshCw aria-hidden="true" />
                刷新
              </Button>
            )}
          </div>
          {view.page === "detail" ? (
            <StyleDetail
              key={view.key}
              styleId={view.styleId}
              opening={view.opening}
              back={toList}
              open={(styleId) => guard(() => open(styleId))}
              openOwners={openOwners}
            />
          ) : view.page === "create" ? (
            <StyleForm
              back={{ label: "返回商品列表", go: toList }}
              saved={async (styleId) => {
                open(styleId, "已新建款式。");
                return true;
              }}
            />
          ) : view.page === "lookup" ? (
            <CodeLookup owners={data} open={open} openOwners={openOwners} />
          ) : view.page === "owners" ? (
            blocked && notice ? (
              <p className="text-muted-foreground">请在刷新完成后继续操作。</p>
            ) : (
              <div className="grid min-w-0 items-start gap-4 lg:grid-cols-2">
                <OwnerList
                  kind="store"
                  owners={data.stores}
                  note="目前只支持美国站店铺。同名 SKU 在不同店铺互不影响。"
                  disabled={locked}
                  reload={reloadOwners}
                />
                <OwnerList
                  kind="factory"
                  owners={data.factories}
                  note="团队的厂家名单，与个人业务里的供应商互不影响。"
                  disabled={locked}
                  reload={reloadOwners}
                />
              </div>
            )
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <span className="text-muted-foreground">
                  {data.today} · 仅本机
                </span>
                <Button
                  type="button"
                  disabled={locked}
                  onClick={() => show({ page: "create" })}
                >
                  <Plus aria-hidden="true" />
                  新建款式
                </Button>
              </div>
              {(filter || data.filter || data.total > 0) && (
                <div className="flex flex-wrap items-center gap-3">
                  <label htmlFor="product-filter">筛选款式</label>
                  <Input
                    id="product-filter"
                    ref={search}
                    className="max-w-sm flex-1"
                    value={filter}
                    maxLength={200}
                    placeholder="款式、子款、SKU、ASIN 或厂家款号"
                    onChange={(event) => changeFilter(event.target.value)}
                  />
                  <span role="status" className="text-muted-foreground">
                    {loading ? "正在读取…" : `共 ${data.total} 款`}
                  </span>
                </div>
              )}
              {reading.error && (
                <p className="text-muted-foreground">
                  以下是上次读取的记录，刷新成功后可继续操作。
                </p>
              )}
              {data.items.length ? (
                <StyleTable data={data} disabled={locked} open={open} />
              ) : data.filter ? (
                <div className="flex flex-wrap items-center gap-3">
                  <p>没有匹配的款式。</p>
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      changeFilter("");
                      search.current?.focus();
                    }}
                  >
                    清除筛选
                  </Button>
                </div>
              ) : (
                <Card>
                  <CardContent className="grid justify-items-center gap-2 py-5 text-center">
                    <Tags
                      aria-hidden="true"
                      className="size-6 text-muted-foreground"
                    />
                    <h2 className="text-base font-medium">还没有款式</h2>
                    <p className="max-w-lg leading-6 text-muted-foreground">
                      先新建款式，再按颜色、尺寸等规格建子款。首款产品还没有
                      ASIN 也可以建档，以后再补。
                    </p>
                  </CardContent>
                </Card>
              )}
              {(page > 1 || data.total > data.pageSize) && (
                <div className="flex flex-wrap items-center justify-end gap-3">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={locked || page === 1}
                    onClick={() => setPage(page - 1)}
                  >
                    上一页
                  </Button>
                  <span>第 {data.page} 页</span>
                  <Button
                    type="button"
                    variant="outline"
                    disabled={locked || data.page * data.pageSize >= data.total}
                    onClick={() => setPage(page + 1)}
                  >
                    下一页
                  </Button>
                </div>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
