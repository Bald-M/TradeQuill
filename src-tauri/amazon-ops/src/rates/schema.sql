-- 自增主键只供本库使用。跨表关联、IPC 和审计用 UUIDv7，不带本机行号。
CREATE TABLE ops_rate_owner (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id = 1),
    uid TEXT NOT NULL UNIQUE,
    identity_ref TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted = 0)
);

-- 一次导入只保存一份原件；历史列映射随原件保留。
CREATE TABLE ops_rate_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    tool TEXT NOT NULL CHECK (tool IN ('text','xlsx','image','pdf','pdfOcr','manual')),
    content BLOB NOT NULL CHECK (length(content) BETWEEN 1 AND 5242880),
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    mapping TEXT CHECK (mapping IS NULL OR json_valid(mapping)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted = 0)
);

-- 待核对的草稿与计算参数分开，冲突草稿不阻碍其他报价确认。
CREATE TABLE ops_rate_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    source_uid TEXT NOT NULL,
    rate_table TEXT NOT NULL CHECK (rate_table IN ('freight_quote','fba_fulfillment_fee','storage_monthly')),
    rate_key TEXT NOT NULL,
    effective_from TEXT NOT NULL,
    effective_to TEXT NOT NULL CHECK (effective_from < effective_to),
    detail TEXT NOT NULL CHECK (json_valid(detail)),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','confirmed')),
    param_refs TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(param_refs)),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted = 0),
    CHECK ((status = 'confirmed') = (json_array_length(param_refs) > 0))
);
CREATE INDEX ops_rate_periods ON ops_rate_entries(rate_table, rate_key, status, effective_from);
CREATE INDEX ops_rate_sources_lookup ON ops_rate_entries(source_uid);
