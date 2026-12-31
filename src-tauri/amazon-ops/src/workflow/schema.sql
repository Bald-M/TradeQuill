-- schema 22：事件与流程任务（#168）。
-- ops_tasks 只为 module 增加 workflow 而重建，其余列、约束和行内容不变。
-- DROP TABLE 会同时移除自增序列，先记下已发出的最大编号。
CREATE TEMP TABLE workflow_task_sequence AS
SELECT name, seq FROM main.sqlite_sequence WHERE name = 'ops_tasks';
CREATE TABLE ops_tasks_rebuilt (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    module TEXT NOT NULL
        CHECK (module IN ('selection','cost','competitor','replenishment','workflow')),
    title TEXT NOT NULL,
    input TEXT NOT NULL CHECK (json_valid(input)),
    status TEXT NOT NULL,
    assignee TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    agent TEXT,
    hold TEXT CHECK (hold IS NULL OR hold IN ('paused','cancelled','exception')),
    hold_reason TEXT
        CHECK (hold_reason IS NULL OR hold_reason IN ('sourceError','quotaExhausted','dataMissing','rateExpired')),
    hold_note TEXT
);
INSERT INTO ops_tasks_rebuilt (
    id, uid, module, title, input, status, assignee, version, updated_by, updated_at, deleted,
    agent, hold, hold_reason, hold_note
)
SELECT id, uid, module, title, input, status, assignee, version, updated_by, updated_at, deleted,
    agent, hold, hold_reason, hold_note
FROM ops_tasks;
DROP TABLE ops_tasks;
ALTER TABLE ops_tasks_rebuilt RENAME TO ops_tasks;
UPDATE main.sqlite_sequence AS current
SET seq = previous.seq
FROM temp.workflow_task_sequence AS previous
WHERE current.name = previous.name AND current.seq < previous.seq;
DROP TABLE temp.workflow_task_sequence;

-- 先落库再派发：pending 行就是待处理队列，写入中断后按 id 顺序继续。
-- UNIQUE 是投递级幂等键，不含 rule_version：应用升级后重投的仍是同一个事件。
-- 对象的列排在前面，读取一条任务链时可以走这个索引。
CREATE TABLE ops_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    team_id TEXT NOT NULL CHECK (trim(team_id) <> ''),
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('store','launchPool')),
    scope_id TEXT NOT NULL CHECK (trim(scope_id) <> ''),
    object_type TEXT NOT NULL CHECK (trim(object_type) <> ''),
    object_id TEXT NOT NULL CHECK (trim(object_id) <> ''),
    object_version TEXT NOT NULL CHECK (trim(object_version) <> ''),
    rule_version INTEGER NOT NULL CHECK (rule_version >= 1),
    source_kind TEXT NOT NULL
        CHECK (source_kind IN ('schedule','externalMessage','manual','upstreamCompleted')),
    source_key TEXT NOT NULL CHECK (trim(source_key) <> ''),
    event_type TEXT NOT NULL CHECK (trim(event_type) <> ''),
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    occurred_at TEXT NOT NULL,
    received_at TEXT NOT NULL,
    cause_task_id TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','processed')),
    outcome TEXT CHECK (outcome IS NULL OR json_valid(outcome)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((source_kind = 'upstreamCompleted') = (cause_task_id IS NOT NULL)),
    CHECK ((status = 'processed') = (outcome IS NOT NULL)),
    UNIQUE (team_id, scope_kind, scope_id, object_type, object_id, object_version,
            source_kind, source_key, event_type)
);
CREATE INDEX ops_events_cause_idx ON ops_events(cause_task_id);

-- 每个由事件生成的任务一行。UNIQUE 是任务级幂等键：不同来源的事件指向同一对象版本时只建一次。
CREATE TABLE ops_task_origins (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT NOT NULL UNIQUE,
    event_id TEXT NOT NULL,
    team_id TEXT NOT NULL,
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('store','launchPool')),
    scope_id TEXT NOT NULL,
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    object_version TEXT NOT NULL,
    rule_version INTEGER NOT NULL CHECK (rule_version >= 1),
    step TEXT NOT NULL CHECK (trim(step) <> ''),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (team_id, scope_kind, scope_id, object_type, object_id, object_version, rule_version,
            step)
);
CREATE INDEX ops_task_origins_event_idx ON ops_task_origins(event_id);
