// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { UnsavedChangesProvider } from "@/components/ui/unsaved-changes";
import type {
  CodeRow,
  Lookup,
  ProductPage,
  StyleDetail,
  Variant,
} from "@/lib/product-archive";
import { chooseSelectOption } from "@/test/select";
import { ProductArchive } from "./ProductArchive";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

// eslint-style any is limited to the mocked IPC boundary.
type Handler = (args: any) => unknown;
let backend: Record<string, Handler>;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date(2026, 11, 12, 9, 30) });
  backend = {
    list_ops_products: () => listing(),
    get_ops_product: () => detail(),
  };
  invoke.mockImplementation(async (command: string, args: unknown) => {
    if (!backend[command]) throw new Error("unexpected " + command);
    return backend[command](args);
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  invoke.mockReset();
  vi.useRealTimers();
});

const at = "2026-12-01T08:00:00.000Z";
const owners = {
  stores: [
    { id: "store-a", version: 1, name: "示例店铺 A" },
    { id: "store-b", version: 3, name: "示例店铺 B" },
  ],
  factories: [{ id: "factory-1", version: 2, name: "示例厂家" }],
};

function listing(fields: Partial<ProductPage> = {}): ProductPage {
  return {
    items: [
      {
        id: "style-1",
        version: 1,
        code: "SAMPLE-01",
        name: "示例硅胶垫",
        variantCount: 2,
        skuCount: 1,
        factoryCount: 1,
        updatedAt: at,
      },
    ],
    page: 1,
    pageSize: 30,
    total: 1,
    today: "2026-12-12",
    ...owners,
    ...fields,
  };
}
function sku(
  fields: Partial<CodeRow> = {},
  code: Partial<Extract<CodeRow["code"], { kind: "storeSku" }>> = {},
): CodeRow {
  return {
    id: "map-1",
    version: 1,
    variantId: "red",
    styleId: "style-1",
    styleCode: "SAMPLE-01",
    variantCode: "SAMPLE-01-RED",
    code: {
      kind: "storeSku",
      storeId: "store-a",
      ownerName: "示例店铺 A",
      sku: "SAMPLE-RED",
      asin: null,
      fnsku: null,
      ...code,
    },
    source: "店铺后台",
    effectiveFrom: "2026-11-01",
    effectiveTo: null,
    endedReason: null,
    replacesId: null,
    enteredBy: "human:local",
    enteredAt: at,
    updatedBy: "human:local",
    updatedAt: at,
    ...fields,
  };
}
function article(fields: Partial<CodeRow> = {}): CodeRow {
  return {
    ...sku({ id: "map-9", source: "厂家报价单", ...fields }),
    code: {
      kind: "factory",
      factoryId: "factory-1",
      ownerName: "示例厂家",
      articleNo: "F-88",
      spec: "红",
    },
  };
}
function variant(color: "RED" | "BLUE", codes: CodeRow[] = []): Variant {
  return {
    id: color.toLowerCase(),
    version: 1,
    code: "SAMPLE-01-" + color,
    attributes: [{ name: "颜色", value: color === "RED" ? "红" : "蓝" }],
    codes,
  };
}
function detail(
  variants: Variant[] = [variant("RED", [sku()]), variant("BLUE")],
  style: Partial<StyleDetail["style"]> = {},
): StyleDetail {
  return {
    style: {
      id: "style-1",
      version: 4,
      code: "SAMPLE-01",
      name: "示例硅胶垫",
      notes: "",
      updatedBy: "human:local",
      updatedAt: at,
      ...style,
    },
    variants,
    earlier: {},
    ...owners,
  };
}

/** Delays a reply, so the page really renders its saving and reading states. */
const later =
  (reply: Handler): Handler =>
  (args) =>
    new Promise((resolve, reject) =>
      setTimeout(() => {
        try {
          resolve(reply(args));
        } catch (error) {
          reject(error);
        }
      }, 2),
    );
/** Holds a command back until the returned function is called. */
function hold(command: string) {
  const reply = backend[command];
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  backend[command] = (args) => gate.then(() => reply(args));
  return () => {
    backend[command] = reply;
    return act(async () => release());
  };
}
const reject = (error: object) => () => {
  throw error;
};

function mount() {
  render(
    <UnsavedChangesProvider>
      <ProductArchive />
    </UnsavedChangesProvider>,
  );
  return userEvent.setup({ delay: null });
}
type User = ReturnType<typeof mount>;
// Views move focus to their container one frame after they open.
const settled = () =>
  act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
async function fill(user: User, label: string, text: string) {
  await settled();
  await user.clear(screen.getByLabelText(label));
  await user.paste(text);
}
async function press(user: User, name: string | RegExp) {
  await waitFor(() => expect(button(name)).toBeEnabled());
  await user.click(button(name));
}
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const calls = (command: string) =>
  invoke.mock.calls
    .filter(([name]) => name === command)
    .map(([, args]) => args);
const inVariant = async (color: string) =>
  within(
    await screen.findByRole("region", { name: "子款 SAMPLE-01-" + color }),
  );
async function openStyle(user: User) {
  await user.click(await screen.findByRole("button", { name: "SAMPLE-01" }));
}

it("hides raw read errors, retries by keyboard and explains an empty archive", async () => {
  backend.list_ops_products = vi
    .fn()
    .mockImplementationOnce(() => {
      throw new Error("/private/workspace");
    })
    .mockImplementation(() => listing({ items: [], total: 0 }));
  const user = mount();
  expect(screen.getByText("正在读取商品档案…")).toBeVisible();
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("无法读取商品档案，请重试。");
  expect(alert).not.toHaveTextContent("private");
  button("重试").focus();
  await user.keyboard("{Enter}");
  expect(await screen.findByText("还没有款式")).toBeVisible();
  expect(screen.queryByText("没有匹配的款式。")).toBeNull();
});

it("pages and filters on the server and clears a filter that matches nothing", async () => {
  backend.list_ops_products = ({ query }) =>
    query.filter
      ? listing({ items: [], total: 0 })
      : listing({ page: query.page, total: 31 });
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "下一页" }));
  expect(await screen.findByText("第 2 页")).toBeVisible();
  expect(button("下一页")).toHaveAttribute("aria-disabled", "true");
  expect(screen.getByLabelText("筛选款式")).toHaveAttribute(
    "placeholder",
    expect.stringContaining("映射编号"),
  );
  await user.type(screen.getByLabelText("筛选款式"), "50%");
  expect(await screen.findByText("没有匹配的款式。")).toBeVisible();
  expect(invoke).toHaveBeenLastCalledWith("list_ops_products", {
    query: { page: 1, filter: "50%" },
  });
  // Until the full list arrives, "no match" must not turn into "no styles yet".
  let reply!: (value: ProductPage) => void;
  backend.list_ops_products = () =>
    new Promise<ProductPage>((resolve) => {
      reply = resolve;
    });
  await user.click(button("清除筛选"));
  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith("list_ops_products", {
      query: { page: 1, filter: "" },
    }),
  );
  expect(screen.queryByText("还没有款式")).toBeNull();
  await act(async () => reply(listing()));
  expect(
    await screen.findByRole("button", { name: "SAMPLE-01" }),
  ).toBeVisible();
  expect(screen.getByLabelText("筛选款式")).toHaveFocus();
});

it("keeps the last list readable but locked when a refresh fails", async () => {
  const user = mount();
  await screen.findByRole("button", { name: "SAMPLE-01" });
  backend.list_ops_products = () => {
    throw new Error("/private/workspace");
  };
  await user.click(button("刷新"));
  expect(await screen.findByRole("alert")).not.toHaveTextContent("private");
  expect(button("SAMPLE-01")).toBeDisabled();
  expect(button("新建款式")).toBeDisabled();
  expect(screen.getByText(/以下是上次读取的记录/)).toBeVisible();
});

it("says that a detail or owner list left over from a failed refresh is old", async () => {
  const user = mount();
  await openStyle(user);
  const red = await inVariant("RED");
  backend.get_ops_product = reject(new Error("/private/workspace"));
  await user.click(button("刷新"));
  expect(await screen.findByRole("alert")).not.toHaveTextContent("private");
  expect(screen.getByText(/以下是上次读取的记录/)).toBeVisible();
  expect(red.getByText("SAMPLE-RED")).toBeVisible();
  expect(red.getByRole("button", { name: /^更正/ })).toBeDisabled();

  await press(user, "店铺与厂家");
  expect(screen.queryByText(/以下是上次读取的记录/)).toBeNull();
  backend.list_ops_products = reject(new Error("/private/workspace"));
  await user.click(button("刷新"));
  expect(await screen.findByText(/以下是上次读取的记录/)).toBeVisible();
  expect(screen.getByText("示例店铺 A")).toBeVisible();
  expect(button("改名 示例店铺 A")).toBeDisabled();
});

// WebKit drops focus from a button that becomes disabled, and the next Tab
// starts from the top of the page.
it("keeps focus on refresh and paging buttons while reading and ignores repeats", async () => {
  backend.list_ops_products = ({ query }) =>
    listing({ page: query.page, total: 61 });
  const user = mount();
  await screen.findByText("第 1 页");
  async function reads(name: string, command: string, then: () => unknown) {
    await settled();
    const release = hold(command);
    const before = calls(command).length;
    button(name).focus();
    // The second press comes before the read has even started.
    await user.keyboard("{Enter}{Enter}");
    await waitFor(() => expect(calls(command)).toHaveLength(before + 1));
    await user.keyboard("{Enter}");
    expect(button(name)).toHaveAttribute("aria-disabled", "true");
    expect(button(name)).toBeEnabled();
    expect(button(name)).toHaveFocus();
    await release();
    await then();
    expect(button(name)).toHaveFocus();
    expect(calls(command)).toHaveLength(before + 1);
  }
  const unlocked = (name: string) => () =>
    waitFor(() =>
      expect(button(name)).toHaveAttribute("aria-disabled", "false"),
    );
  await reads("刷新", "list_ops_products", unlocked("刷新"));
  await reads("下一页", "list_ops_products", unlocked("下一页"));
  await reads("下一页", "list_ops_products", () =>
    screen.findByText("第 3 页"),
  );
  // The last page has no next one, but the button still keeps its focus.
  expect(button("下一页")).toHaveAttribute("aria-disabled", "true");
  await user.keyboard("{Enter}");
  expect(screen.getByText("第 3 页")).toBeVisible();
  await reads("上一页", "list_ops_products", unlocked("上一页"));

  await openStyle(user);
  await inVariant("RED");
  await reads("刷新", "get_ops_product", unlocked("刷新"));
});

it("archives a first product without an ASIN and binds each variant separately", async () => {
  const saved = detail([]);
  backend.list_ops_products = () => listing({ items: [], total: 0 });
  backend.get_ops_product = () => structuredClone(saved);
  backend.save_ops_style = () => ({ id: "style-1", version: 1 });
  backend.save_ops_variant = ({ input }) => {
    const color = input.code.endsWith("RED") ? "RED" : "BLUE";
    saved.variants.push(variant(color));
    return { id: color.toLowerCase(), version: 1 };
  };
  backend.bind_ops_product_code = ({ input }) => {
    saved.variants
      .find((v) => v.id === input.variantId)!
      .codes.push(sku({}, input.code));
    return { id: "map-1", version: 1 };
  };
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "新建款式" }));
  await fill(user, "款式编号", "SAMPLE-01");
  await fill(user, "款式名称", "示例硅胶垫");
  await user.click(button("保存款式"));
  expect(await screen.findByText("已新建款式。")).toBeVisible();
  expect(calls("save_ops_style")).toEqual([
    {
      input: {
        revision: null,
        code: "SAMPLE-01",
        name: "示例硅胶垫",
        notes: "",
      },
    },
  ]);
  expect(screen.getByText("还没有子款")).toBeVisible();

  for (const [code, value] of [
    ["SAMPLE-01-RED", "红"],
    ["SAMPLE-01-BLUE", "蓝"],
  ]) {
    await press(user, "新建子款");
    await fill(user, "子款编号", code);
    await user.click(button("添加规格"));
    await fill(user, "名称", "颜色");
    await fill(user, "内容", value);
    await user.click(button("保存子款"));
    await screen.findByRole("region", { name: "子款 " + code });
  }
  expect(calls("save_ops_variant")[0]).toEqual({
    input: {
      revision: null,
      styleId: "style-1",
      code: "SAMPLE-01-RED",
      attributes: [{ name: "颜色", value: "红" }],
    },
  });

  await press(user, "为 SAMPLE-01-RED 关联店铺 SKU");
  await chooseSelectOption("店铺", "示例店铺 A");
  await fill(user, "SKU", "SK-RED-001");
  await fill(user, "来源", "店铺后台");
  await user.click(button("保存关联"));
  const red = await inVariant("RED");
  expect(red.getByText("SK-RED-001")).toBeVisible();
  expect(red.getByText(/未填 ASIN/)).toBeVisible();
  expect(calls("bind_ops_product_code")).toEqual([
    {
      input: {
        variantId: "red",
        code: {
          kind: "storeSku",
          storeId: "store-a",
          sku: "SK-RED-001",
          asin: null,
          fnsku: null,
        },
        effectiveFrom: "2026-12-12",
        source: "店铺后台",
      },
    },
  ]);
  expect(
    (await inVariant("BLUE")).queryByText("SK-RED-001"),
  ).not.toBeInTheDocument();
});

it("binds a factory article with its spec and lists it under the variant", async () => {
  backend.bind_ops_product_code = () => ({ id: "map-9", version: 1 });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("BLUE")).getByRole("button", { name: /关联厂家款号/ }),
  );
  await chooseSelectOption("厂家", "示例厂家");
  await fill(user, "厂家款号", "F-88");
  await fill(user, "厂家规格（选填）", "蓝");
  await fill(user, "来源", "厂家报价单");
  await user.click(button("保存关联"));
  await screen.findByText("已保存关联。");
  expect(calls("bind_ops_product_code")).toEqual([
    {
      input: {
        variantId: "blue",
        code: {
          kind: "factory",
          factoryId: "factory-1",
          articleNo: "F-88",
          spec: "蓝",
        },
        effectiveFrom: "2026-12-12",
        source: "厂家报价单",
      },
    },
  ]);
  // Several variants are usually bound in a row, so the page returns to this one.
  await waitFor(() =>
    expect(
      screen.getByRole("region", { name: "子款 SAMPLE-01-BLUE" }),
    ).toHaveFocus(),
  );
});

it("leaves focus outside the style alone when a saved style is reread", async () => {
  backend.save_ops_variant = () => ({ id: "red", version: 2 });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /编辑子款/ }),
  );
  await fill(user, "内容", "正红");
  const release = hold("get_ops_product");
  await user.click(button("保存子款"));
  await waitFor(() => expect(calls("get_ops_product")).toHaveLength(2));
  await settled();
  button("编码查询").focus();
  await release();
  expect(await screen.findByText("已保存子款。")).toBeVisible();
  await settled();
  expect(button("编码查询")).toHaveFocus();
});

it("returns to the variant it came from when a form is left without saving", async () => {
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("BLUE")).getByRole("button", { name: /编辑子款/ }),
  );
  await settled();
  await user.click(button("返回款式"));
  await settled();
  expect(
    screen.getByRole("region", { name: "子款 SAMPLE-01-BLUE" }),
  ).toHaveFocus();
});

it("blocks a SKU already used in the same store and opens the existing mapping through the guard", async () => {
  backend.get_ops_product = ({ styleId }) =>
    styleId === "style-2"
      ? detail([], { id: "style-2", code: "SAMPLE-02" })
      : detail();
  backend.bind_ops_product_code = () => {
    throw {
      code: "product_code_conflict",
      message: "该店铺的 SKU 已关联其他记录，请核对后更正原映射。",
      field: "sku",
      styleId: "style-2",
    };
  };
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("BLUE")).getByRole("button", { name: /关联店铺 SKU/ }),
  );
  await chooseSelectOption("店铺", "示例店铺 A");
  await fill(user, "SKU", "SAMPLE-RED");
  await fill(user, "来源", "店铺后台");
  await user.click(button("保存关联"));
  const field = screen.getByLabelText("SKU");
  await waitFor(() => expect(field).toHaveFocus());
  expect(field).toHaveAttribute("aria-invalid", "true");
  expect(field).toHaveAccessibleDescription(/已关联其他记录/);
  expect(field).toHaveValue("SAMPLE-RED");

  await user.click(button("查看现有映射"));
  expect(screen.getByRole("dialog")).toHaveTextContent("有未保存的内容");
  await user.click(button("继续编辑"));
  expect(screen.getByLabelText("SKU")).toHaveValue("SAMPLE-RED");
  await user.click(button("查看现有映射"));
  await user.click(button("放弃并离开"));
  expect(
    await screen.findByRole("heading", { name: /SAMPLE-02/ }),
  ).toBeVisible();
  expect(calls("bind_ops_product_code")).toHaveLength(1);
});

it("keeps the same SKU in another store as a separate mapping", async () => {
  const other = sku(
    { id: "map-2", variantId: "blue", variantCode: "SAMPLE-01-BLUE" },
    { storeId: "store-b", ownerName: "示例店铺 B" },
  );
  backend.get_ops_product = () =>
    detail([variant("RED", [sku()]), variant("BLUE", [other])]);
  const user = mount();
  await openStyle(user);
  const red = await inVariant("RED");
  const blue = await inVariant("BLUE");
  expect(red.getByRole("listitem")).toHaveTextContent("示例店铺 A");
  expect(red.queryByText(/示例店铺 B/)).not.toBeInTheDocument();
  expect(blue.getByRole("listitem")).toHaveTextContent("示例店铺 B");
  expect(blue.queryByText(/示例店铺 A/)).not.toBeInTheDocument();
});

it("corrects from today, requires a reason and keeps the old mapping in the history", async () => {
  let corrected = false;
  backend.get_ops_product = () =>
    corrected
      ? detail([
          variant("RED", [
            sku({
              version: 2,
              effectiveTo: "2026-12-12",
              endedReason: "关联错颜色",
              updatedAt: "2026-12-12T01:30:00.000Z",
            }),
          ]),
          variant("BLUE", [
            sku({
              id: "map-2",
              variantId: "blue",
              variantCode: "SAMPLE-01-BLUE",
              effectiveFrom: "2026-12-12",
              replacesId: "map-1",
            }),
          ]),
        ])
      : detail();
  backend.correct_ops_product_code = () => {
    corrected = true;
    return { id: "map-2", version: 1 };
  };
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^更正/ }),
  );
  expect(screen.getByLabelText("生效日期")).toHaveValue("2026-12-12");
  expect(
    screen.getByText(/原映射用到 2026-12-12（不含当天）/),
  ).toHaveTextContent("此日期之前的记录仍使用原映射");
  expect(screen.queryByText(/用映射编号查回/)).toBeNull();
  expect(screen.queryByText(/更早的历史/)).toBeNull();
  await chooseSelectOption("对应子款", "SAMPLE-01-BLUE（颜色：蓝）");
  await fill(user, "来源", "实物核对");
  await user.click(button("保存更正"));
  await waitFor(() => expect(screen.getByLabelText("更正原因")).toHaveFocus());
  expect(screen.getByLabelText("更正原因")).toHaveAccessibleDescription(
    /请填写更正原因/,
  );
  expect(calls("correct_ops_product_code")).toEqual([]);

  await fill(user, "更正原因", "关联错颜色");
  await user.click(button("保存更正"));
  expect(await screen.findByText("已保存更正。")).toBeVisible();
  expect(calls("correct_ops_product_code")).toEqual([
    {
      input: {
        revision: { id: "map-1", version: 1 },
        variantId: "blue",
        code: {
          kind: "storeSku",
          storeId: "store-a",
          sku: "SAMPLE-RED",
          asin: null,
          fnsku: null,
        },
        effectiveFrom: "2026-12-12",
        source: "实物核对",
        reason: "关联错颜色",
      },
    },
  ]);
  const red = await inVariant("RED");
  expect(red.getByText("还没有关联店铺 SKU。")).toBeVisible();
  await user.click(red.getByRole("button", { name: /编码历史/ }));
  const history = red.getByRole("list", { name: "SAMPLE-01-RED 的编码历史" });
  expect(history).toHaveTextContent("2026-11-01 至 2026-12-12（不含结束日）");
  expect(history).toHaveTextContent("关联错颜色");
  expect(history).toHaveTextContent("映射编号 map-1");
});

it("explains a backdated correction and what happens to the old mapping", async () => {
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^更正/ }),
  );
  await fill(user, "生效日期", "2026-12-01");
  expect(screen.getByText(/此日期之前的记录仍使用原映射/)).toHaveTextContent(
    "今天之前已经处理过的，可用映射编号查回当时的归属。",
  );
  // From the old start day on, no date is left for the old mapping.
  for (const day of ["2026-11-01", "2026-10-01"]) {
    await fill(user, "生效日期", day);
    expect(screen.queryByText(/此日期之前的记录仍使用原映射/)).toBeNull();
    expect(screen.getByText(/原映射会作废/)).toBeVisible();
  }
});

it("lists the earlier history of the same code that a correction changes", async () => {
  const from = (id: string, start: string, end: string, text = "SAMPLE-RED") =>
    sku({ id, effectiveFrom: start, effectiveTo: end }, { sku: text });
  backend.get_ops_product = () => ({
    ...detail([
      variant("RED", [
        sku({ id: "map-5", effectiveFrom: "2026-12-05", replacesId: "map-4" }),
      ]),
    ]),
    earlier: {
      "map-5": [
        from("map-4", "2026-11-20", "2026-12-05"),
        // Voided before, so nothing changes for it.
        from("map-3", "2026-11-20", "2026-11-20"),
        from("map-2", "2026-11-10", "2026-11-20", "SAMPLE-TYPO"),
        from("map-1", "2026-11-01", "2026-11-10"),
        from("map-0", "2026-10-01", "2026-11-01"),
      ],
    },
  });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^更正/ }),
  );
  const affected = () =>
    screen.queryAllByRole("listitem").map((item) => item.textContent);
  expect(affected()).toEqual([]);
  await fill(user, "生效日期", "2026-11-05");
  expect(affected()).toEqual([
    "2026-11-20 至 2026-12-05 对应 SAMPLE-01 / SAMPLE-01-RED，会作废。",
    "2026-11-01 至 2026-11-10 对应 SAMPLE-01 / SAMPLE-01-RED，改为只用到 2026-11-05（不含当天）。",
  ]);
  // Only the code being saved is shortened, not the one it replaces.
  await fill(user, "SKU", " SAMPLE-TYPO ");
  expect(affected()).toEqual([
    "2026-11-10 至 2026-11-20 对应 SAMPLE-01 / SAMPLE-01-RED，会作废。",
  ]);
});

it("corrects a mapping to a variant of another style", async () => {
  backend.list_ops_products = ({ query }) =>
    query.filter
      ? listing({
          items: [
            {
              ...listing().items[0],
              id: "style-2",
              code: "SAMPLE-02",
              name: "示例刮刀",
            },
          ],
        })
      : listing();
  backend.get_ops_product = ({ styleId }) =>
    styleId === "style-2"
      ? detail(
          [{ ...variant("RED"), id: "other", code: "SAMPLE-02-A", codes: [] }],
          { id: "style-2", code: "SAMPLE-02", name: "示例刮刀" },
        )
      : detail();
  backend.correct_ops_product_code = () => ({ id: "map-2", version: 1 });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^更正/ }),
  );
  await user.click(button("改到其他款式"));
  // Enter searches; it must not submit the correction around it.
  await user.type(screen.getByLabelText("查找款式"), "刮刀{Enter}");
  const match = await screen.findByRole("button", { name: /SAMPLE-02/ });
  // Windows draws the scrollbar from color-scheme; it must not stay white in dark mode.
  expect(match.closest("ul")).toHaveClass("dark:scheme-dark");
  await user.click(match);
  await waitFor(() =>
    expect(screen.getByRole("combobox", { name: "对应子款" })).toHaveFocus(),
  );
  expect(calls("correct_ops_product_code")).toEqual([]);

  // Typing in another field while the style is read is not interrupted.
  await user.click(button("改到其他款式"));
  await user.type(screen.getByLabelText("查找款式"), "刮刀{Enter}");
  const release = hold("get_ops_product");
  await user.click(await screen.findByRole("button", { name: /SAMPLE-02/ }));
  await user.type(screen.getByLabelText("更正原因"), "关联错");
  await release();
  await settled();
  expect(screen.queryByLabelText("查找款式")).toBeNull();
  await user.keyboard("款式");
  expect(screen.getByLabelText("更正原因")).toHaveValue("关联错款式");

  await chooseSelectOption("对应子款", "SAMPLE-02-A（颜色：红）");
  await fill(user, "来源", "实物核对");
  await fill(user, "更正原因", "关联错款式");
  await user.click(button("保存更正"));
  await screen.findByText("已保存更正。");
  expect(calls("correct_ops_product_code")[0].input.variantId).toBe("other");
});

it("marks rows that no date can resolve in the history", async () => {
  backend.get_ops_product = () =>
    detail([
      variant("RED", [
        article(),
        sku({
          version: 2,
          effectiveTo: "2026-11-01",
          endedReason: "录错 SKU",
        }),
      ]),
    ]);
  const user = mount();
  await openStyle(user);
  const red = await inVariant("RED");
  await user.click(red.getByRole("button", { name: /编码历史/ }));
  const voided = within(
    red.getByRole("list", { name: "SAMPLE-01-RED 的编码历史" }),
  )
    .getAllByRole("listitem")
    .find((item) => item.textContent!.includes("录错 SKU"))!;
  expect(voided).toHaveTextContent("已作废");
  expect(voided).toHaveTextContent(
    "按日期查不到这条映射，只能用映射编号找回。",
  );
});

it.each([
  { kind: "store", row: sku() },
  { kind: "factory", row: article() },
])("ends a $kind mapping from today with a reason", async ({ kind, row }) => {
  backend.end_ops_product_code = () => null;
  backend.get_ops_product = () => detail([variant("RED", [row])]);
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^停用/ }),
  );
  expect(screen.getByLabelText("停用日期")).toHaveValue("2026-12-12");
  await fill(user, "停用原因", "不再销售");
  await user.click(button("确认停用"));
  await screen.findByText("已停用映射。");
  expect(calls("end_ops_product_code")).toEqual([
    {
      input: {
        kind,
        revision: { id: row.id, version: 1 },
        effectiveTo: "2026-12-12",
        reason: "不再销售",
      },
    },
  ]);
});

it("sends a pending save only once and rereads the counts back in the list", async () => {
  let saved!: (value: null) => void;
  backend.end_ops_product_code = () =>
    new Promise<null>((resolve) => {
      saved = resolve;
    });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^停用/ }),
  );
  await fill(user, "停用原因", "不再销售");
  await user.click(button("确认停用"));
  await user.click(button("正在保存…"));
  expect(calls("end_ops_product_code")).toHaveLength(1);

  const [style] = listing().items;
  backend.list_ops_products = () =>
    listing({ items: [{ ...style, skuCount: 0 }] });
  await act(async () => saved(null));
  await screen.findByText("已停用映射。");
  await press(user, "返回商品列表");
  const skuCount = () =>
    within(screen.getByRole("row", { name: /SAMPLE-01/ })).getAllByRole(
      "cell",
    )[1];
  await waitFor(() => expect(skuCount()).toHaveTextContent("0"));
});

it("shows an error that belongs to no field and keeps the input", async () => {
  backend.end_ops_product_code = () => {
    throw { code: "product_changed", message: "档案已变更，请刷新后重试。" };
  };
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^停用/ }),
  );
  await fill(user, "停用原因", "不再销售");
  await user.click(button("确认停用"));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("档案已变更，请刷新后重试。");
  await waitFor(() => expect(alert).toHaveFocus());
  expect(screen.getByLabelText("停用原因")).toHaveValue("不再销售");
});

// A fast reply is rendered after the next frame, not before it. Running frame
// callbacks at once gives the same order on every machine.
it("focuses the rejected field when the frame comes before the error", async () => {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((run) => {
    run(0);
    return 0;
  });
  backend.save_ops_variant = later(
    reject({
      code: "product_duplicate",
      message: "子款编号已被使用，请换一个。",
      field: "code",
    }),
  );
  const user = mount();
  await openStyle(user);
  await user.click(await screen.findByRole("button", { name: "新建子款" }));
  await fill(user, "子款编号", "SAMPLE-01-RED");
  await user.click(button("添加规格"));
  for (let round = 1; round <= 3; round++) {
    await user.click(screen.getByLabelText("内容"));
    await user.keyboard("{Enter}");
    await waitFor(() => expect(calls("save_ops_variant")).toHaveLength(round));
    await waitFor(() =>
      expect(screen.getByLabelText("子款编号")).toHaveFocus(),
    );
    expect(screen.getByLabelText("子款编号")).toHaveAccessibleDescription(
      /已被使用/,
    );
  }
  // An error about the whole spec has no single input; its text gets the focus.
  backend.save_ops_variant = later(
    reject({
      code: "product_duplicate",
      message: "该款式已有相同规格的子款。",
      field: "attributes",
    }),
  );
  await user.click(button("保存子款"));
  await waitFor(() => expect(screen.getByRole("alert")).toHaveFocus());

  await user.click(button("返回款式"));
  await user.click(button("放弃并离开"));
  backend.lookup_ops_product_code = later(
    reject({
      code: "product_invalid",
      message: "ASIN 应为 10 位字母或数字。",
      field: "asin",
    }),
  );
  await press(user, "编码查询");
  await chooseSelectOption("店铺", "示例店铺 A");
  await fill(user, "ASIN（选填）", "B0");
  await fill(user, "SKU", "SAMPLE-RED");
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(screen.getByLabelText("ASIN（选填）")).toHaveFocus(),
  );
});

it("focuses the field that is wrong now, not an older error above it", async () => {
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /^更正/ }),
  );
  await user.click(button("改到其他款式"));
  backend.list_ops_products = reject(new Error("/private/workspace"));
  await user.type(screen.getByLabelText("查找款式"), "刮刀{Enter}");
  await waitFor(() =>
    expect(screen.getByLabelText("查找款式")).toHaveAttribute(
      "aria-invalid",
      "true",
    ),
  );
  await user.click(button("保存更正"));
  await waitFor(() => expect(screen.getByLabelText("来源")).toHaveFocus());
  expect(screen.getByLabelText("来源")).toHaveAccessibleDescription(
    /请填写来源/,
  );
});

it("retries only the read when the refresh after a saved write fails", async () => {
  backend.save_ops_variant = () => {
    backend.get_ops_product = vi
      .fn()
      .mockImplementationOnce(() => {
        throw new Error("/private/workspace");
      })
      .mockImplementation(() => detail());
    return { id: "blue", version: 1 };
  };
  const user = mount();
  await openStyle(user);
  await user.click(await screen.findByRole("button", { name: "新建子款" }));
  await fill(user, "子款编号", "SAMPLE-01-BLUE");
  await user.click(button("保存子款"));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("已新建子款。刷新失败，请重试。");
  expect(alert).not.toHaveTextContent("private");
  // The stale detail must not be offered for another edit.
  expect(screen.queryByRole("button", { name: "新建子款" })).toBeNull();
  await user.click(button("重试"));
  expect(await screen.findByText("已新建子款。")).toBeVisible();
  await inVariant("BLUE");
  expect(calls("save_ops_variant")).toHaveLength(1);
});

it("keeps a rejected style form and shows the message under its field", async () => {
  backend.save_ops_style = () => {
    throw {
      code: "product_duplicate",
      message: "款式编号已存在。",
      field: "code",
    };
  };
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "新建款式" }));
  await user.click(button("保存款式"));
  await waitFor(() => expect(screen.getByLabelText("款式编号")).toHaveFocus());
  expect(calls("save_ops_style")).toEqual([]);
  await fill(user, "款式编号", "SAMPLE-01");
  await fill(user, "款式名称", "示例硅胶垫");
  await user.click(button("保存款式"));
  await waitFor(() =>
    expect(screen.getByLabelText("款式编号")).toHaveAccessibleDescription(
      /款式编号已存在/,
    ),
  );
  expect(screen.getByLabelText("款式名称")).toHaveValue("示例硅胶垫");
  // Focus went to the field, which reads the error out; an alert would repeat it.
  await waitFor(() => expect(screen.getByLabelText("款式编号")).toHaveFocus());
  expect(screen.queryByRole("alert")).toBeNull();
  await fill(user, "款式编号", "B");
  expect(screen.queryByText("款式编号已存在。")).toBeNull();
  await user.click(button("返回商品列表"));
  expect(screen.getByRole("dialog")).toHaveTextContent("有未保存的内容");
});

// The chat is open beside the archive, so a save can return while a message is
// being typed there.
it.each<[string, string, string, string, (user: User) => Promise<void>]>([
  [
    "style",
    "save_ops_style",
    "name",
    "保存款式",
    async (user) => {
      await openStyle(user);
      await press(user, "编辑款式");
      await fill(user, "款式名称", "新名称");
    },
  ],
  [
    "variant",
    "save_ops_variant",
    "code",
    "保存子款",
    async (user) => {
      await openStyle(user);
      await press(user, "编辑子款 SAMPLE-01-RED");
      await fill(user, "子款编号", "SAMPLE-01-BLUE");
    },
  ],
  [
    "code",
    "correct_ops_product_code",
    "sku",
    "保存更正",
    async (user) => {
      await openStyle(user);
      await press(user, "更正 示例店铺 A SAMPLE-RED");
      await fill(user, "SKU", "SAMPLE-RED-2");
      await fill(user, "来源", "店铺后台");
      await fill(user, "更正原因", "录错");
      // A failed search in the same form is not part of what gets rejected.
      backend.list_ops_products = reject({ code: "x", message: "查找失败。" });
      await press(user, "改到其他款式");
      await press(user, "查找");
      expect(await screen.findByText("查找失败。")).toBeVisible();
    },
  ],
  [
    "end date",
    "end_ops_product_code",
    "effectiveTo",
    "确认停用",
    async (user) => {
      await openStyle(user);
      await press(user, "停用 示例店铺 A SAMPLE-RED");
      await fill(user, "停用原因", "不再销售");
    },
  ],
  [
    "lookup",
    "lookup_ops_product_code",
    "sku",
    "查询",
    async (user) => {
      await press(user, "编码查询");
      await chooseSelectOption("店铺", "示例店铺 A");
      await fill(user, "SKU", "SAMPLE-RED");
    },
  ],
])(
  "announces a rejected %s once when the user is typing outside the archive",
  async (_, command, field, submit, prepare) => {
    const message = "平台拒绝了这次请求。";
    backend[command] = reject({ code: "x", message, field });
    const user = mount();
    render(<textarea aria-label="消息" />);
    await prepare(user);
    for (const typed of ["前", "后"]) {
      const release = hold(command);
      await press(user, submit);
      await settled();
      await user.type(screen.getByLabelText("消息"), typed);
      await release();
      await settled();
      expect(screen.getByLabelText("消息")).toHaveFocus();
      expect(screen.getAllByText(message)).toHaveLength(1);
      expect(screen.getByRole("alert")).toHaveTextContent(message);
    }
    expect(screen.getByLabelText("消息")).toHaveValue("前后");
  },
);

it("announces an error in the field that already has the focus", async () => {
  const user = mount();
  await press(user, "店铺与厂家");
  await settled();
  await user.type(screen.getByLabelText("店铺名称"), "{Enter}");
  expect(screen.getByRole("alert")).toHaveTextContent("请填写店铺名称。");
  await press(user, "商品");
  await press(user, "新建款式");
  await settled();
  await user.type(screen.getByLabelText("款式编号"), "{Enter}");
  expect(screen.getByRole("alert")).toHaveTextContent("请填写款式编号。");
  expect(screen.getByLabelText("款式编号")).toHaveFocus();
});

it("edits a style with the version it read", async () => {
  backend.save_ops_style = () => ({ id: "style-1", version: 5 });
  const user = mount();
  await openStyle(user);
  await user.click(await screen.findByRole("button", { name: "编辑款式" }));
  await fill(user, "备注（选填）", "第一行\n第二行");
  await user.click(button("保存款式"));
  await screen.findByText("已保存款式。");
  expect(calls("save_ops_style")).toEqual([
    {
      input: {
        revision: { id: "style-1", version: 4 },
        code: "SAMPLE-01",
        name: "示例硅胶垫",
        notes: "第一行\n第二行",
      },
    },
  ]);
});

it("edits a variant only to fix its text and sends the version it read", async () => {
  backend.save_ops_variant = () => ({ id: "red", version: 2 });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("RED")).getByRole("button", { name: /编辑子款/ }),
  );
  expect(screen.getByText(/若是另一种货，请新建子款并更正编码/)).toBeVisible();
  await user.clear(screen.getByLabelText("内容"));
  await fill(user, "内容", "正红");
  await user.click(button("保存子款"));
  await screen.findByText("已保存子款。");
  expect(calls("save_ops_variant")).toEqual([
    {
      input: {
        revision: { id: "red", version: 1 },
        styleId: "style-1",
        code: "SAMPLE-01-RED",
        attributes: [{ name: "颜色", value: "正红" }],
      },
    },
  ]);
});

const card = () =>
  screen.getByRole("heading", { name: "查询结果" }).closest("[data-slot=card]");
async function ask(user: User, code = "SAMPLE-RED") {
  await user.click(await screen.findByRole("button", { name: "编码查询" }));
  await chooseSelectOption("店铺", "示例店铺 A");
  await fill(user, "SKU", code);
  await fill(user, "日期", "2026-11-20");
  await user.click(button("查询"));
}

it("looks up the mapping of a past date and opens its style", async () => {
  const past = sku({ effectiveTo: "2026-12-12", endedReason: "关联错颜色" });
  backend.lookup_ops_product_code = () => ({ resolved: past, candidates: [] });
  const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
  const user = mount();
  await ask(user);
  expect(
    await screen.findByText("2026-11-20 对应 SAMPLE-01 / SAMPLE-01-RED。"),
  ).toBeVisible();
  // At 900x600 the answer starts below the window.
  expect(scroll.mock.contexts).toContain(card());
  scroll.mockRestore();
  expect(calls("lookup_ops_product_code")).toEqual([
    {
      code: {
        kind: "storeSku",
        storeId: "store-a",
        sku: "SAMPLE-RED",
        asin: null,
        fnsku: null,
      },
      on: "2026-11-20",
    },
  ]);
  expect(screen.getByText(/映射编号 map-1/)).toBeVisible();
  await user.click(button("打开款式"));
  expect(
    await screen.findByRole("heading", { name: /SAMPLE-01 / }),
  ).toBeVisible();
});

it("shows the listing codes of a found mapping and points out different ones", async () => {
  let saved = sku({}, { asin: "B0TEST0001", fnsku: "X0TEST0001" });
  backend.lookup_ops_product_code = () => ({ resolved: saved, candidates: [] });
  const user = mount();
  await ask(user);
  await waitFor(() =>
    expect(card()).toHaveTextContent("ASIN B0TEST0001 · FNSKU X0TEST0001"),
  );
  async function again(asin: string, fnsku: string) {
    await fill(user, "ASIN（选填）", asin);
    await fill(user, "FNSKU（选填）", fnsku);
    await user.click(button("查询"));
    await waitFor(() => expect(card()).toBeVisible());
  }
  // Codes are saved in upper case; typing them differently is no difference.
  await again(" b0test0001 ", "X0TEST0001");
  expect(card()).not.toHaveTextContent("请核对");
  await again("B0TEST0009", "X0TEST0001");
  const answer = screen.getByText(/对应 SAMPLE-01/).closest("[role=status]");
  expect(answer).toHaveTextContent(
    "填写的 ASIN B0TEST0009 与登记的 B0TEST0001 不同，请核对。",
  );
  expect(card()).not.toHaveTextContent("填写的 FNSKU");
  saved = sku();
  await again("", "X0TEST0009");
  expect(card()).toHaveTextContent("未填 ASIN");
  expect(card()).toHaveTextContent(
    "填写的 FNSKU X0TEST0009 没有登记在这条映射上，请核对。",
  );
});

it("lists candidates with reasons, selects none and only prefills the form", async () => {
  backend.lookup_ops_product_code = (): Lookup => ({
    resolved: null,
    candidates: [
      {
        variantId: "blue",
        styleId: "style-1",
        styleCode: "SAMPLE-01",
        styleName: "示例硅胶垫",
        variantCode: "SAMPLE-01-BLUE",
        attributes: [{ name: "颜色", value: "蓝" }],
        reasons: [
          {
            code: "otherStoreSku",
            text: "其他店铺有同名 SKU，不代表同一商品",
          },
        ],
      },
    ],
  });
  backend.bind_ops_product_code = () => ({ id: "map-3", version: 1 });
  const user = mount();
  await ask(user);
  expect(
    await screen.findByText("其他店铺有同名 SKU，不代表同一商品"),
  ).toBeVisible();
  expect(calls("bind_ops_product_code")).toEqual([]);
  await user.click(button(/选择此子款/));
  expect(calls("bind_ops_product_code")).toEqual([]);
  expect(screen.getByLabelText("SKU")).toHaveValue("SAMPLE-RED");
  expect(screen.getByRole("combobox", { name: "店铺" })).toHaveTextContent(
    "示例店铺 A",
  );
  expect(screen.getByLabelText("生效日期")).toHaveValue("2026-11-20");
  // Going back keeps the question and shows its answer again.
  const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
  await user.click(button("返回查询结果"));
  await settled();
  expect(screen.getByLabelText("SKU")).toHaveValue("SAMPLE-RED");
  expect(scroll.mock.contexts).toContain(card());
  expect(document.body).not.toHaveFocus();
  scroll.mockRestore();
  await user.click(button(/选择此子款/));
  await fill(user, "来源", "店铺后台");
  await user.click(button("保存关联"));
  expect(await screen.findByText("已保存关联。")).toBeVisible();
  expect(calls("bind_ops_product_code")[0].input).toMatchObject({
    variantId: "blue",
    code: { storeId: "store-a", sku: "SAMPLE-RED" },
  });
  expect(screen.getByRole("heading", { name: /SAMPLE-01 / })).toBeVisible();
});

it("lists every reason when a variant has several of the same kind", async () => {
  const texts = [
    "同厂家的款号曾关联此子款，2026-05-01 起停用",
    "同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-06-01 起停用",
  ];
  backend.lookup_ops_product_code = (): Lookup => ({
    resolved: null,
    candidates: [
      {
        variantId: "red",
        styleId: "style-1",
        styleCode: "SAMPLE-01",
        styleName: "示例硅胶垫",
        variantCode: "SAMPLE-01-RED",
        attributes: [{ name: "颜色", value: "红" }],
        reasons: texts.map((text) => ({
          code: "sameFactoryArticlePast",
          text,
        })),
      },
    ],
  });
  const complaint = vi.spyOn(console, "error");
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "编码查询" }));
  await chooseSelectOption("编码类型", "厂家款号");
  await chooseSelectOption("厂家", "示例厂家");
  await fill(user, "厂家款号", "F-88");
  await user.click(button("查询"));
  for (const text of texts) expect(await screen.findByText(text)).toBeVisible();
  // React reports repeated keys, and may then drop or repeat a line.
  expect(
    complaint.mock.calls.filter(([text]) => String(text).includes("same key")),
  ).toEqual([]);
});

it("says when nothing matches and drops an answer after the question changes", async () => {
  let answer!: (value: Lookup) => void;
  backend.lookup_ops_product_code = () =>
    new Promise<Lookup>((resolve) => {
      answer = resolve;
    });
  const user = mount();
  await ask(user);
  await user.click(button("正在查询…"));
  expect(calls("lookup_ops_product_code")).toHaveLength(1);
  await fill(user, "SKU", "-2");
  await act(async () => answer({ resolved: sku(), candidates: [] }));
  expect(screen.queryByText(/映射编号/)).toBeNull();
  await user.click(button("查询"));
  await act(async () => answer({ resolved: null, candidates: [] }));
  expect(await screen.findByText(/没有映射，也没有可参考的子款/)).toBeVisible();
});

it("adds and renames stores and factories without resubmitting", async () => {
  backend.save_ops_product_owner = vi
    .fn()
    .mockImplementationOnce(() => {
      throw {
        code: "product_duplicate",
        message: "店铺名称已存在。",
        field: "name",
      };
    })
    .mockImplementation(() => ({ id: "x", version: 1 }));
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "店铺与厂家" }));
  await fill(user, "店铺名称", "示例店铺 A");
  await user.click(button("添加店铺"));
  await waitFor(() =>
    expect(screen.getByLabelText("店铺名称")).toHaveAccessibleDescription(
      /店铺名称已存在/,
    ),
  );
  await fill(user, "店铺名称", "示例店铺 C");
  await user.click(button("添加店铺"));
  expect(await screen.findByText("已添加店铺。")).toBeVisible();
  expect(screen.getByLabelText("店铺名称")).toHaveValue("");
  // The saved form is gone, so focus goes to the page, which starts with the notice.
  await settled();
  expect(screen.getByRole("region", { name: "商品档案" })).toHaveFocus();

  await press(user, "改名 示例厂家");
  expect(screen.getByLabelText("厂家名称")).toHaveValue("示例厂家");
  await fill(user, "厂家名称", "示例厂家 二厂");
  await user.click(button("保存名称"));
  expect(await screen.findByText("已保存厂家名称。")).toBeVisible();
  expect(calls("save_ops_product_owner").slice(1)).toEqual([
    { input: { kind: "store", revision: null, name: "示例店铺 C" } },
    {
      input: {
        kind: "factory",
        revision: { id: "factory-1", version: 2 },
        name: "示例厂家 二厂",
      },
    },
  ]);
});

it("keeps the other card's input while a saved store is being reread", async () => {
  backend.save_ops_product_owner = later(() => ({ id: "x", version: 1 }));
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "店铺与厂家" }));
  await fill(user, "厂家名称", "示例厂家 C");
  const kept = () =>
    expect(screen.getByLabelText("厂家名称")).toHaveValue("示例厂家 C");
  await fill(user, "店铺名称", "示例店铺 C");
  const release = hold("list_ops_products");
  await user.click(button("添加店铺"));
  await waitFor(() => expect(calls("list_ops_products")).toHaveLength(2));
  kept();
  expect(screen.getByLabelText("店铺名称")).toHaveValue("");
  expect(button("添加厂家")).toBeDisabled();
  await release();
  expect(await screen.findByText("已添加店铺。")).toBeVisible();
  kept();

  const list = backend.list_ops_products;
  backend.list_ops_products = later(reject(new Error("/private/workspace")));
  await fill(user, "店铺名称", "示例店铺 D");
  await press(user, "添加店铺");
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "已添加店铺。刷新失败，请重试。",
  );
  kept();
  backend.list_ops_products = later(list);
  await user.click(button("重试"));
  expect(await screen.findByText("已添加店铺。")).toBeVisible();
  kept();
  expect(calls("save_ops_product_owner")).toHaveLength(2);
});

it("saves both cards, or neither, before leaving them", async () => {
  backend.save_ops_product_owner = later(() => ({ id: "x", version: 1 }));
  backend.list_ops_products = later(backend.list_ops_products);
  const names = () =>
    calls("save_ops_product_owner").map(({ input }) => input.name);
  const user = mount();
  async function type() {
    await press(user, "店铺与厂家");
    await fill(user, "店铺名称", "示例店铺 C");
    await fill(user, "厂家名称", "示例厂家 C");
  }
  await screen.findByRole("button", { name: "SAMPLE-01" });
  await type();
  await user.click(button("商品"));
  await user.click(button("保存后离开"));
  const styles = await screen.findByRole("region", { name: "款式列表" });
  expect(styles).toBeVisible();
  expect(styles).toHaveClass("dark:scheme-dark");
  expect(names()).toEqual(["示例店铺 C", "示例厂家 C"]);

  // Both cards stay on the page here, so giving up has to clear both.
  await type();
  await user.click(button("改名 示例店铺 B"));
  await user.click(button("放弃并离开"));
  expect(screen.getByLabelText("店铺名称")).toHaveValue("示例店铺 B");
  expect(screen.getByLabelText("厂家名称")).toHaveValue("");
  expect(names()).toHaveLength(2);
});

it("opens a rename after saving the name typed before it", async () => {
  backend.save_ops_product_owner = later(() => ({ id: "x", version: 1 }));
  backend.list_ops_products = later(backend.list_ops_products);
  const user = mount();
  await press(user, "店铺与厂家");
  await fill(user, "店铺名称", "示例店铺 C");
  await user.click(button("改名 示例店铺 B"));
  await user.click(button("保存后离开"));
  await screen.findByRole("form", { name: "修改店铺 示例店铺 B" });
  // The page also moves focus to the notice after saving; that must not win.
  await settled();
  expect(screen.getByLabelText("店铺名称")).toHaveFocus();
  expect(screen.getByLabelText("店铺名称")).toHaveValue("示例店铺 B");
  expect(calls("save_ops_product_owner")).toEqual([
    { input: { kind: "store", revision: null, name: "示例店铺 C" } },
  ]);
});

it("does not take the focus when a rename opens after a slow save", async () => {
  backend.save_ops_product_owner = () => ({ id: "x", version: 1 });
  const user = mount();
  render(<textarea aria-label="消息" />);
  await press(user, "店铺与厂家");
  await fill(user, "店铺名称", "示例店铺 C");
  const release = hold("save_ops_product_owner");
  await user.click(button("改名 示例店铺 B"));
  await user.click(button("保存后离开"));
  await waitFor(() => expect(calls("save_ops_product_owner")).toHaveLength(1));
  await user.type(screen.getByLabelText("消息"), "前");
  await release();
  await screen.findByRole("form", { name: "修改店铺 示例店铺 B" });
  await settled();
  await user.keyboard("后");
  expect(screen.getByLabelText("消息")).toHaveValue("前后");
  expect(screen.getByLabelText("店铺名称")).toHaveValue("示例店铺 B");
});

it("moves focus into a rename and back to its button", async () => {
  backend.save_ops_product_owner = later(() => ({ id: "store-b", version: 4 }));
  const user = mount();
  await user.click(await screen.findByRole("button", { name: "店铺与厂家" }));
  await settled();
  const rename = () => button("改名 示例店铺 B");
  const input = () => screen.getByLabelText("店铺名称");
  rename().focus();
  await user.keyboard("{Enter}");
  expect(input()).toHaveFocus();
  expect(input()).toHaveValue("示例店铺 B");
  await user.click(button("取消"));
  expect(rename()).toHaveFocus();

  await user.keyboard("{Enter}");
  await user.keyboard(" 新名");
  // The name being edited is not asked about; its button leads back to it.
  await user.click(rename());
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(input()).toHaveFocus();
  expect(input()).toHaveValue("示例店铺 B 新名");
  const release = hold("list_ops_products");
  await user.keyboard("{Enter}");
  await waitFor(() => expect(calls("list_ops_products")).toHaveLength(2));
  expect(rename()).toBeDisabled();
  await release();
  await waitFor(() => expect(rename()).toHaveFocus());
  expect(screen.getByText("已保存店铺名称。")).toBeVisible();

  // Also when the list is back within the same frame.
  await user.keyboard("{Enter}");
  await user.keyboard("{Enter}");
  await waitFor(() => expect(calls("list_ops_products")).toHaveLength(3));
  await settled();
  expect(rename()).toHaveFocus();
});

it.each([
  ["saved", "save_ops_product_owner"],
  ["reread", "list_ops_products"],
])(
  "keeps focus in the other card when it moved there before a rename was %s",
  async (_, command) => {
    backend.save_ops_product_owner = () => ({ id: "store-b", version: 4 });
    const user = mount();
    await press(user, "店铺与厂家");
    await press(user, "改名 示例店铺 B");
    await user.keyboard(" 新名");
    const release = hold(command);
    const before = calls(command).length;
    await user.keyboard("{Enter}");
    await waitFor(() => expect(calls(command)).toHaveLength(before + 1));
    await settled();
    const other = screen.getByLabelText("厂家名称");
    await user.type(other, "示例厂家");
    await release();
    expect(await screen.findByText("已保存店铺名称。")).toBeVisible();
    await waitFor(() => expect(button("改名 示例店铺 B")).toBeEnabled());
    await settled();
    await user.keyboard(" C");
    expect(other).toHaveValue("示例厂家 C");
  },
);

// Whatever is typed next would otherwise go into the rejected form, and Enter
// would save it under a name nobody asked for.
it.each([
  ["a rename", "改名 示例店铺 B"],
  ["a new store", ""],
])(
  "keeps focus in the other card when %s is rejected and announces the error",
  async (_, open) => {
    backend.save_ops_product_owner = ({ input }) => {
      if (input.kind === "factory") return { id: "factory-2", version: 1 };
      throw {
        code: "product_duplicate",
        message: "店铺名称已存在。",
        field: "name",
      };
    };
    const user = mount();
    await press(user, "店铺与厂家");
    if (open) await press(user, open);
    await fill(user, "店铺名称", "示例店铺 A");
    const release = hold("save_ops_product_owner");
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(calls("save_ops_product_owner")).toHaveLength(1),
    );
    await settled();
    await user.type(screen.getByLabelText("厂家名称"), "示例厂家");
    await release();
    expect(screen.getByRole("alert")).toHaveTextContent("店铺名称已存在。");
    await settled();
    await user.keyboard(" C{Enter}");
    await waitFor(() =>
      expect(calls("save_ops_product_owner")).toHaveLength(2),
    );
    expect(calls("save_ops_product_owner")[1]).toEqual({
      input: { kind: "factory", revision: null, name: "示例厂家 C" },
    });
    expect(screen.getByLabelText("店铺名称")).toHaveValue("示例店铺 A");
  },
);

it("focuses the rejected name when it was saved from the leave dialog", async () => {
  const user = mount();
  await press(user, "店铺与厂家");
  await fill(user, "店铺名称", "示例店铺 A");
  await fill(user, "厂家名称", "示例厂家 C");
  const store = screen.getByLabelText("店铺名称");
  const factory = screen.getByLabelText("厂家名称");
  for (const [field, message] of [
    [undefined, "数据库写入失败。"],
    ["name", "店铺名称已存在。"],
  ]) {
    backend.save_ops_product_owner = reject({ code: "x", message, field });
    factory.focus();
    // WebKit does not focus a clicked button, so the dialog puts focus back in
    // the other card. The user has not gone there to type.
    fireEvent.click(button("商品"));
    await user.click(button("保存后离开"));
    await waitFor(() => expect(store).toHaveAccessibleDescription(message));
    await settled();
    expect(store).toHaveFocus();
  }
  // Leaving is over; an ordinary save leaves the other card alone again.
  const release = hold("save_ops_product_owner");
  await user.keyboard("{Enter}");
  await user.click(factory);
  await release();
  await settled();
  expect(store).toHaveAccessibleDescription("店铺名称已存在。");
  expect(factory).toHaveFocus();
  expect(factory).toHaveValue("示例厂家 C");
});

it("goes back to the rename button from its own card and after giving up", async () => {
  backend.save_ops_product_owner = () => ({ id: "store-b", version: 4 });
  const user = mount();
  await press(user, "店铺与厂家");
  await press(user, "改名 示例店铺 B");
  const release = hold("list_ops_products");
  await user.keyboard("{Enter}");
  await waitFor(() => expect(calls("list_ops_products")).toHaveLength(2));
  await settled();
  await user.click(screen.getByLabelText("店铺名称"));
  await release();
  await waitFor(() => expect(button("改名 示例店铺 B")).toHaveFocus());

  await user.keyboard("{Enter}");
  await user.keyboard(" 新名");
  await user.click(button("取消"));
  await user.click(button("放弃并离开"));
  await settled();
  expect(button("改名 示例店铺 B")).toHaveFocus();
});

it("points to the owner list when no store exists yet", async () => {
  backend.get_ops_product = () => ({ ...detail(), stores: [] });
  const user = mount();
  await openStyle(user);
  await user.click(
    (await inVariant("BLUE")).getByRole("button", { name: /关联店铺 SKU/ }),
  );
  expect(screen.getByText(/还没有店铺/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "保存关联" })).toBeNull();
  await user.click(button("去添加店铺"));
  expect(screen.getByLabelText("店铺名称")).toBeVisible();
});
