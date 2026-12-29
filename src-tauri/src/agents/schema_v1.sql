CREATE TABLE ops_agents (
    id TEXT PRIMARY KEY,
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
CREATE TABLE ops_audit_log (
    id TEXT PRIMARY KEY,
    at TEXT NOT NULL,
    agent_id TEXT,
    tool TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result IN ('ok','denied','error')),
    reason TEXT,
    duration_ms INTEGER NOT NULL
);
CREATE INDEX ops_audit_log_at ON ops_audit_log(at);
CREATE TRIGGER ops_audit_log_no_update BEFORE UPDATE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER ops_audit_log_no_delete BEFORE DELETE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
PRAGMA user_version = 1;
