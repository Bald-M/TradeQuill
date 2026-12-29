-- 只迁移本机标识。令牌引用、哈希及审计中的 Agent 业务编号均保持原值。
CREATE TABLE ops_agents_v2 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    client TEXT NOT NULL CHECK (client IN ('claude-code','codex','dsh')),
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
INSERT INTO ops_agents_v2 (id, uid, name, client, platform, permission, status, token_ref, token_hash,
                            last_call_at, version, updated_by, updated_at, created_at, deleted)
SELECT rowid, id, name, client, platform, permission, status, token_ref, token_hash,
       last_call_at, version, updated_by, updated_at, created_at, deleted
FROM ops_agents;
DROP TABLE ops_agents;
ALTER TABLE ops_agents_v2 RENAME TO ops_agents;

CREATE TABLE ops_audit_log_v2 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    at TEXT NOT NULL,
    agent_id TEXT,
    tool TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result IN ('ok','denied','error')),
    reason TEXT,
    duration_ms INTEGER NOT NULL
);
INSERT INTO ops_audit_log_v2 (id, uid, at, agent_id, tool, result, reason, duration_ms)
SELECT rowid, id, at, agent_id, tool, result, reason, duration_ms FROM ops_audit_log;
DROP TABLE ops_audit_log;
ALTER TABLE ops_audit_log_v2 RENAME TO ops_audit_log;

CREATE INDEX ops_audit_log_at ON ops_audit_log(at);
CREATE INDEX ops_audit_log_agent ON ops_audit_log(agent_id);
CREATE TRIGGER ops_audit_log_no_update BEFORE UPDATE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER ops_audit_log_no_delete BEFORE DELETE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
-- REPLACE 可以隐式删除旧行，两个唯一键都要保护。
CREATE TRIGGER ops_audit_log_no_replace BEFORE INSERT ON ops_audit_log
WHEN EXISTS (SELECT 1 FROM ops_audit_log WHERE uid = NEW.uid OR id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
