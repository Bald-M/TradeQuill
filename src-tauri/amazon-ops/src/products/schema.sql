-- schema 22：商品档案（#170）。店铺与厂家是团队资料，不引用个人业务表的产品和供应商。
-- 关联列存父记录的 uid，在写事务内校验。名称和编号忽略英文大小写判重。
CREATE TABLE ops_stores (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    marketplace TEXT NOT NULL CHECK (marketplace = 'US'),
    name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (trim(name) <> ''),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);

CREATE TABLE ops_factories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (trim(name) <> ''),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);

-- notes 为空字符串表示未填写。
CREATE TABLE ops_styles (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    code TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (trim(code) <> ''),
    name TEXT NOT NULL CHECK (trim(name) <> ''),
    notes TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);

-- attributes 形如 [{"name":"颜色","value":"红"}]，空数组表示单一规格。
-- spec_key 由 Rust 去掉顺序和大小写差异后写入，防止同款重复规格。
CREATE TABLE ops_variants (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    style_id TEXT NOT NULL,
    code TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (trim(code) <> ''),
    attributes TEXT NOT NULL CHECK (json_valid(attributes)),
    spec_key TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (style_id, spec_key)
);

-- 编码映射。生效区间含起始日、不含结束日，结束日为空表示当前有效。
-- 更正时关闭旧行并新增一行，不改写旧行的编码和子款。更正到更早的日期时，
-- 同一编码沿 replaces_id 往回的旧行一起缩短到新的生效日。
-- 起始日等于结束日表示录入后被更正或作废，不匹配任何日期，仅供追溯。
-- spec 为空字符串表示厂家的款号本身已区分规格。
CREATE TABLE ops_factory_codes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    factory_id TEXT NOT NULL,
    variant_id TEXT NOT NULL,
    article_no TEXT NOT NULL CHECK (trim(article_no) <> ''),
    spec TEXT NOT NULL,
    source TEXT NOT NULL CHECK (trim(source) <> ''),
    effective_from TEXT NOT NULL,
    effective_to TEXT CHECK (effective_to IS NULL OR effective_to >= effective_from),
    ended_reason TEXT CHECK (ended_reason IS NULL OR trim(ended_reason) <> ''),
    replaces_id TEXT,
    entered_by TEXT NOT NULL,
    entered_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((effective_to IS NULL) = (ended_reason IS NULL))
);
-- 同一编码只能有一条当前有效的映射。历史区间是否重叠在写事务内检查。
CREATE UNIQUE INDEX ops_factory_codes_open ON ops_factory_codes(factory_id, article_no, spec)
WHERE effective_to IS NULL AND deleted = 0;
CREATE INDEX ops_factory_codes_lookup ON ops_factory_codes(factory_id, article_no, spec, effective_from);
CREATE INDEX ops_factory_codes_variant ON ops_factory_codes(variant_id);
CREATE INDEX ops_factory_codes_replaces ON ops_factory_codes(replaces_id);

-- asin、fnsku 为空表示尚未填写，以后补录按更正处理。
CREATE TABLE ops_store_skus (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    store_id TEXT NOT NULL,
    variant_id TEXT NOT NULL,
    sku TEXT NOT NULL CHECK (trim(sku) <> ''),
    asin TEXT CHECK (asin IS NULL OR length(asin) = 10),
    fnsku TEXT CHECK (fnsku IS NULL OR length(fnsku) = 10),
    source TEXT NOT NULL CHECK (trim(source) <> ''),
    effective_from TEXT NOT NULL,
    effective_to TEXT CHECK (effective_to IS NULL OR effective_to >= effective_from),
    ended_reason TEXT CHECK (ended_reason IS NULL OR trim(ended_reason) <> ''),
    replaces_id TEXT,
    entered_by TEXT NOT NULL,
    entered_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((effective_to IS NULL) = (ended_reason IS NULL))
);
CREATE UNIQUE INDEX ops_store_skus_open ON ops_store_skus(store_id, sku)
WHERE effective_to IS NULL AND deleted = 0;
CREATE INDEX ops_store_skus_lookup ON ops_store_skus(store_id, sku, effective_from);
CREATE INDEX ops_store_skus_variant ON ops_store_skus(variant_id);
CREATE INDEX ops_store_skus_replaces ON ops_store_skus(replaces_id);
