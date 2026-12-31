import { invoke } from "@tauri-apps/api/core";
import type { Revision } from "@/lib/logistics-rates";

export type OwnerKind = "store" | "factory";
export type Owner = Revision & { name: string };
export type Owners = { stores: Owner[]; factories: Owner[] };
export type Attribute = { name: string; value: string };
export type CodeInput =
  | {
      kind: "storeSku";
      storeId: string;
      sku: string;
      asin: string | null;
      fnsku: string | null;
    }
  | { kind: "factory"; factoryId: string; articleNo: string; spec: string };
/** 一条编码映射。有效区间含开始日、不含结束日，结束日为空表示当前有效。 */
export type CodeRow = Revision & {
  variantId: string;
  styleId: string;
  styleCode: string;
  variantCode: string;
  code: CodeInput & { ownerName: string };
  source: string;
  effectiveFrom: string;
  effectiveTo: string | null;
  endedReason: string | null;
  replacesId: string | null;
  enteredBy: string;
  enteredAt: string;
  updatedBy: string;
  updatedAt: string;
};
export type Style = Revision & {
  code: string;
  name: string;
  notes: string;
  updatedBy: string;
  updatedAt: string;
};
export type Variant = Revision & {
  code: string;
  attributes: Attribute[];
  codes: CodeRow[];
};
export type StyleDetail = Owners & {
  style: Style;
  variants: Variant[];
  /** 更正过的当前映射，按编号列出它更正前的旧映射，由近到远，含其他款式的。 */
  earlier: Record<string, CodeRow[]>;
};
export type ProductPage = Owners & {
  items: (Revision & {
    code: string;
    name: string;
    variantCount: number;
    skuCount: number;
    factoryCount: number;
    updatedAt: string;
  })[];
  page: number;
  pageSize: number;
  total: number;
  today: string;
};
export type Candidate = {
  variantId: string;
  styleId: string;
  styleCode: string;
  styleName: string;
  variantCode: string;
  attributes: Attribute[];
  reasons: { code: string; text: string }[];
};
export type Lookup = { resolved: CodeRow | null; candidates: Candidate[] };
export type Mapping = {
  variantId: string;
  code: CodeInput;
  effectiveFrom: string;
  source: string;
};

// Rust 拒绝多余的键，整行数据只取编号和版本。
const revision = ({ id, version }: Revision) => ({ id, version });

export const listProducts = (page: number, filter: string) =>
  invoke<ProductPage>("list_ops_products", { query: { page, filter } });
export const getProduct = (styleId: string) =>
  invoke<StyleDetail>("get_ops_product", { styleId });
export const saveOwner = (
  kind: OwnerKind,
  owner: Owner | undefined,
  name: string,
) =>
  invoke<Revision>("save_ops_product_owner", {
    input: { kind, revision: owner ? revision(owner) : null, name },
  });
export const saveStyle = (
  style: Style | undefined,
  input: Pick<Style, "code" | "name" | "notes">,
) =>
  invoke<Revision>("save_ops_style", {
    input: { revision: style ? revision(style) : null, ...input },
  });
export const saveVariant = (
  styleId: string,
  variant: Variant | undefined,
  input: Pick<Variant, "code" | "attributes">,
) =>
  invoke<Revision>("save_ops_variant", {
    input: { revision: variant ? revision(variant) : null, styleId, ...input },
  });
export const bindCode = (input: Mapping) =>
  invoke<Revision>("bind_ops_product_code", { input });
export const correctCode = (row: CodeRow, input: Mapping, reason: string) =>
  invoke<Revision>("correct_ops_product_code", {
    input: { revision: revision(row), ...input, reason },
  });
export const endCode = (row: CodeRow, effectiveTo: string, reason: string) =>
  invoke<void>("end_ops_product_code", {
    input: {
      kind: row.code.kind === "storeSku" ? "store" : "factory",
      revision: revision(row),
      effectiveTo,
      reason,
    },
  });
export const lookupCode = (code: CodeInput, on: string) =>
  invoke<Lookup>("lookup_ops_product_code", { code, on });

export type ProductError = {
  message: string;
  field?: string;
  styleId?: string;
};

// 只回显业务错误。系统和 IPC 的原始错误可能带本机路径。
export function productError(error: unknown, fallback: string): ProductError {
  if (
    error &&
    typeof error === "object" &&
    "code" in error &&
    "message" in error &&
    typeof error.message === "string" &&
    typeof error.code === "string" &&
    /^[a-z_]+$/.test(error.code)
  )
    return error as ProductError;
  return { message: fallback };
}
