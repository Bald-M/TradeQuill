-- 内置 Agent 身份（#70）。重建只为放宽 client 的取值，本机编号、业务编号、令牌引用和哈希保持原值。
CREATE TABLE ops_agents_v4 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    client TEXT NOT NULL CHECK (client IN ('claude-code','codex','dsh','builtin')),
    platform TEXT NOT NULL CHECK (platform IN ('macos','windows')),
    permission TEXT NOT NULL CHECK (permission IN ('read','read-submit')),
    status TEXT NOT NULL CHECK (status IN ('active','disabled')),
    token_ref TEXT NOT NULL,
    token_hash TEXT NOT NULL,
    last_call_at TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
INSERT INTO ops_agents_v4 (id, uid, name, client, platform, permission, status, token_ref, token_hash,
                            last_call_at, version, updated_by, updated_at, created_at, deleted)
SELECT id, uid, name, client, platform, permission, status, token_ref, token_hash,
       last_call_at, version, updated_by, updated_at, created_at, deleted
FROM ops_agents;
DROP TABLE ops_agents;
ALTER TABLE ops_agents_v4 RENAME TO ops_agents;
-- 内置身份只能有一行。多个实例同时登记时，后来的插入失败并改用已有的一行。
CREATE UNIQUE INDEX ops_agents_builtin ON ops_agents(client) WHERE client = 'builtin';

-- 模型费用的每月上限和用量账本。只属于本机，恢复旧的业务备份不会退回已用金额。
-- 金额一律为整数微美元（百万分之一美元）。
CREATE TABLE model_policy (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id = 1),
    -- NULL 表示未设上限。
    monthly_cap_micros INTEGER CHECK (monthly_cap_micros > 0),
    revision INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);

-- 发请求前先按最高可能费用预留。没有收到用量的请求保留预留金额，状态为 unknown。
-- 没有连上服务，或被厂商拒绝（HTTP 4xx）的请求退回预留，状态为 released。
-- 没有单价时金额为 NULL，仍登记用量。单价原样抄进每一行，之后改价或恢复业务库都不影响历史。
-- price_uid 指向业务库的 ops_params，reference 对应业务库的一条对话回复。两个库分开备份和恢复，
-- 指向的记录可能已不在，因此不登记逻辑关联，读取时也不依赖它们存在。
CREATE TABLE model_requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    purpose TEXT NOT NULL CHECK (purpose IN ('chat','task','quote','generation','test')),
    reference TEXT,
    provider TEXT NOT NULL CHECK (provider IN ('deepseek','openai','anthropic')),
    model TEXT NOT NULL,
    reported_model TEXT,
    started_at TEXT NOT NULL,
    local_date TEXT NOT NULL,
    finished_at TEXT,
    estimated_micros INTEGER CHECK (estimated_micros >= 0),
    charged_micros INTEGER CHECK (charged_micros >= 0),
    input_tokens INTEGER,
    output_tokens INTEGER,
    input_price TEXT,
    output_price TEXT,
    price_uid TEXT,
    price_version INTEGER,
    status TEXT NOT NULL CHECK (status IN ('pending','settled','unknown','released'))
);
CREATE INDEX model_requests_date ON model_requests(local_date);
CREATE INDEX model_requests_reference ON model_requests(reference);
