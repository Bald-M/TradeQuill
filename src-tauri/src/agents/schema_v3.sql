-- 本机联网授权和请求预留不随业务备份回滚。设备号随机生成，不采集硬件或系统用户名。
CREATE TABLE source_policy (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id = 1),
    device_uid TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    daily_limit INTEGER NOT NULL CHECK (daily_limit >= 0),
    monthly_limit INTEGER NOT NULL CHECK (monthly_limit >= 0),
    last_remaining INTEGER CHECK (last_remaining >= 0),
    last_receipt_at TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL,
    CHECK ((last_remaining IS NULL) = (last_receipt_at IS NULL)),
    CHECK (enabled = 0 OR (daily_limit > 0 AND monthly_limit > 0))
);

-- 先占用上限再发业务请求。未收到可靠结果的预留仍然计入预算，单列为待核实。
CREATE TABLE source_requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    agent_id TEXT NOT NULL,
    usage_hash TEXT NOT NULL UNIQUE,
    task_hash TEXT NOT NULL,
    query_hash TEXT NOT NULL,
    tool TEXT NOT NULL,
    started_at TEXT NOT NULL,
    local_date TEXT NOT NULL,
    estimated_units INTEGER NOT NULL CHECK (estimated_units > 0),
    charged_units INTEGER CHECK (charged_units >= 0),
    receipt INTEGER NOT NULL DEFAULT 0 CHECK (receipt IN (0,1)),
    finished_at TEXT
);
CREATE INDEX source_requests_start ON source_requests(started_at);
CREATE INDEX source_requests_date ON source_requests(local_date);
CREATE INDEX source_requests_task ON source_requests(task_hash);
CREATE INDEX source_requests_query ON source_requests(query_hash);
CREATE INDEX source_requests_agent ON source_requests(agent_id);
