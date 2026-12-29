-- #189 在工作区的 IMMEDIATE 事务中先重建子表，再重建父表。
-- 沿用旧 rowid（简化表为 local_id），保留审计、重算的先后次序。对外编号仍是原 UUID。
-- 明确列出复制的字段，引用列和包含编号的 JSON 均不改写。

CREATE TABLE ops_candidate_checks_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    code TEXT NOT NULL CHECK (code IN ('essential','lowPrice','niche','lightSmall',
                                       'singleFunction','imagination')),
    passed INTEGER NOT NULL CHECK (passed IN (0,1)),
    reason TEXT NOT NULL CHECK (trim(reason) <> ''),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (candidate_id, code)
);
INSERT INTO ops_candidate_checks_v20 (
    id, uid, candidate_id, code, passed, reason, version, updated_by, updated_at, deleted
)
SELECT local_id, id, candidate_id, code, passed, reason, version, updated_by, updated_at, deleted
FROM ops_candidate_checks;
DROP TABLE ops_candidate_checks;
ALTER TABLE ops_candidate_checks_v20 RENAME TO ops_candidate_checks;

CREATE TABLE ops_candidate_risks_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    code TEXT NOT NULL,
    note TEXT,
    evidence_id TEXT NOT NULL,
    suggestion_id TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (candidate_id, code)
);
INSERT INTO ops_candidate_risks_v20 (
    id, uid, candidate_id, code, note, evidence_id, suggestion_id, version, updated_by,
    updated_at, deleted
)
SELECT local_id, id, candidate_id, code, note, evidence_id, suggestion_id, version, updated_by,
    updated_at, deleted
FROM ops_candidate_risks;
DROP TABLE ops_candidate_risks;
ALTER TABLE ops_candidate_risks_v20 RENAME TO ops_candidate_risks;
CREATE INDEX ops_candidate_risks_evidence_idx ON ops_candidate_risks(evidence_id);
CREATE INDEX ops_candidate_risks_suggestion_idx ON ops_candidate_risks(suggestion_id);

CREATE TABLE ops_rule_overrides_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    rule TEXT NOT NULL CHECK (rule IN ('market','concentration','cpc','amazonRetail','risk',
                                       'finance')),
    reason TEXT NOT NULL CHECK (trim(reason) <> ''),
    released TEXT NOT NULL CHECK (json_valid(released)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
INSERT INTO ops_rule_overrides_v20 (
    id, uid, candidate_id, rule, reason, released, version, updated_by, updated_at, deleted
)
SELECT local_id, id, candidate_id, rule, reason, released, version, updated_by, updated_at, deleted
FROM ops_rule_overrides;
DROP TABLE ops_rule_overrides;
ALTER TABLE ops_rule_overrides_v20 RENAME TO ops_rule_overrides;
CREATE UNIQUE INDEX ops_rule_overrides_active ON ops_rule_overrides(candidate_id, rule)
WHERE deleted = 0;
CREATE INDEX ops_rule_overrides_candidate_idx ON ops_rule_overrides(candidate_id);

CREATE TABLE ops_metrics_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    unit TEXT NOT NULL,
    evidence_id TEXT,
    calculation_id TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((evidence_id IS NULL) <> (calculation_id IS NULL)),
    UNIQUE (candidate_id, name)
);
INSERT INTO ops_metrics_v20 (
    id, uid, candidate_id, name, value, unit, evidence_id, calculation_id, version, updated_by,
    updated_at, deleted
)
SELECT rowid, id, candidate_id, name, value, unit, evidence_id, calculation_id, version,
    updated_by, updated_at, deleted
FROM ops_metrics;
DROP TABLE ops_metrics;
ALTER TABLE ops_metrics_v20 RENAME TO ops_metrics;
CREATE INDEX ops_metrics_evidence_idx ON ops_metrics(evidence_id);
CREATE INDEX ops_metrics_calculation_idx ON ops_metrics(calculation_id);

CREATE TABLE ops_usage_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT,
    evidence_id TEXT,
    source TEXT NOT NULL,
    tool TEXT NOT NULL,
    used_by TEXT NOT NULL,
    quota_used INTEGER NOT NULL CHECK (quota_used >= 0),
    cached INTEGER NOT NULL CHECK (cached IN (0,1)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK (cached = 0 OR quota_used = 0)
);
INSERT INTO ops_usage_v20 (
    id, uid, task_id, evidence_id, source, tool, used_by, quota_used, cached, version,
    updated_by, updated_at, deleted
)
SELECT rowid, id, task_id, evidence_id, source, tool, used_by, quota_used, cached, version,
    updated_by, updated_at, deleted
FROM ops_usage;
DROP TABLE ops_usage;
ALTER TABLE ops_usage_v20 RENAME TO ops_usage;
CREATE INDEX ops_usage_task_idx ON ops_usage(task_id);
CREATE INDEX ops_usage_evidence_idx ON ops_usage(evidence_id);

CREATE TABLE ops_task_runs_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT NOT NULL,
    runner TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    outcome TEXT NOT NULL CHECK (outcome IN ('running','succeeded','failed')),
    quota_used INTEGER NOT NULL DEFAULT 0 CHECK (quota_used >= 0),
    error TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((outcome = 'running') = (ended_at IS NULL)),
    CHECK ((outcome = 'failed') = (error IS NOT NULL))
);
INSERT INTO ops_task_runs_v20 (
    id, uid, task_id, runner, started_at, ended_at, outcome, quota_used, error, version,
    updated_by, updated_at, deleted
)
SELECT rowid, id, task_id, runner, started_at, ended_at, outcome, quota_used, error, version,
    updated_by, updated_at, deleted
FROM ops_task_runs;
DROP TABLE ops_task_runs;
ALTER TABLE ops_task_runs_v20 RENAME TO ops_task_runs;
CREATE INDEX ops_task_runs_task ON ops_task_runs(task_id);

CREATE TABLE ops_suggestions_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT,
    kind TEXT NOT NULL,
    params TEXT NOT NULL CHECK (json_valid(params)),
    basis TEXT NOT NULL CHECK (json_valid(basis)),
    status TEXT NOT NULL CHECK (status IN ('pending','accepted','modified','rejected')),
    final_params TEXT CHECK (final_params IS NULL OR json_valid(final_params)),
    decided_by TEXT,
    decided_at TEXT,
    reason TEXT,
    review_7d TEXT,
    review_14d TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    CHECK ((status = 'pending') = (decided_by IS NULL)),
    CHECK ((status = 'modified') = (final_params IS NOT NULL))
);
INSERT INTO ops_suggestions_v20 (
    id, uid, task_id, kind, params, basis, status, final_params, decided_by, decided_at, reason,
    review_7d, review_14d, version, updated_by, updated_at, deleted
)
SELECT rowid, id, task_id, kind, params, basis, status, final_params, decided_by, decided_at,
    reason, review_7d, review_14d, version, updated_by, updated_at, deleted
FROM ops_suggestions;
DROP TABLE ops_suggestions;
ALTER TABLE ops_suggestions_v20 RENAME TO ops_suggestions;
CREATE INDEX ops_suggestions_task_idx ON ops_suggestions(task_id);

CREATE TABLE ops_candidates_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT NOT NULL,
    marketplace TEXT NOT NULL,
    asin TEXT NOT NULL,
    title TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (task_id, marketplace, asin)
);
INSERT INTO ops_candidates_v20 (
    id, uid, task_id, marketplace, asin, title, version, updated_by, updated_at, deleted
)
SELECT rowid, id, task_id, marketplace, asin, title, version, updated_by, updated_at, deleted
FROM ops_candidates;
DROP TABLE ops_candidates;
ALTER TABLE ops_candidates_v20 RENAME TO ops_candidates;

CREATE TABLE ops_calculations_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT,
    kind TEXT NOT NULL,
    input TEXT NOT NULL CHECK (json_valid(input)),
    as_of TEXT NOT NULL,
    param_refs TEXT NOT NULL CHECK (json_valid(param_refs)),
    output TEXT NOT NULL CHECK (json_valid(output)),
    breakdown TEXT NOT NULL CHECK (json_valid(breakdown)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
INSERT INTO ops_calculations_v20 (
    id, uid, task_id, kind, input, as_of, param_refs, output, breakdown, version, updated_by,
    updated_at, deleted
)
SELECT rowid, id, task_id, kind, input, as_of, param_refs, output, breakdown, version, updated_by,
    updated_at, deleted
FROM ops_calculations;
DROP TABLE ops_calculations;
ALTER TABLE ops_calculations_v20 RENAME TO ops_calculations;
CREATE INDEX ops_calculations_task_idx ON ops_calculations(task_id);

CREATE TABLE ops_evidence_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT,
    source TEXT NOT NULL,
    tool TEXT NOT NULL,
    arguments TEXT NOT NULL CHECK (json_valid(arguments)),
    response TEXT NOT NULL,
    response_hash TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    device TEXT NOT NULL,
    requested_by TEXT NOT NULL,
    quota_used INTEGER NOT NULL CHECK (quota_used >= 0),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
INSERT INTO ops_evidence_v20 (
    id, uid, task_id, source, tool, arguments, response, response_hash, fetched_at, device,
    requested_by, quota_used, version, updated_by, updated_at, deleted
)
SELECT rowid, id, task_id, source, tool, arguments, response, response_hash, fetched_at, device,
    requested_by, quota_used, version, updated_by, updated_at, deleted
FROM ops_evidence;
DROP TABLE ops_evidence;
ALTER TABLE ops_evidence_v20 RENAME TO ops_evidence;
CREATE INDEX ops_evidence_task_idx ON ops_evidence(task_id);

CREATE TABLE ops_tasks_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    module TEXT NOT NULL CHECK (module IN ('selection','cost','competitor','replenishment')),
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
INSERT INTO ops_tasks_v20 (
    id, uid, module, title, input, status, assignee, version, updated_by, updated_at, deleted,
    agent, hold, hold_reason, hold_note
)
SELECT rowid, id, module, title, input, status, assignee, version, updated_by, updated_at, deleted,
    agent, hold, hold_reason, hold_note
FROM ops_tasks;
DROP TABLE ops_tasks;
ALTER TABLE ops_tasks_v20 RENAME TO ops_tasks;

CREATE TABLE ops_params_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1),
    table_name TEXT NOT NULL,
    param_key TEXT NOT NULL,
    value_kind TEXT NOT NULL CHECK (value_kind IN ('number','json')),
    value TEXT NOT NULL,
    effective_from TEXT NOT NULL,
    effective_to TEXT,
    status TEXT NOT NULL CHECK (status IN ('draft','pending','active','voided')),
    document TEXT,
    entered_by TEXT NOT NULL,
    confirmed_by TEXT,
    confirmed_at TEXT,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (uid, version)
);
INSERT INTO ops_params_v20 (
    id, uid, version, table_name, param_key, value_kind, value, effective_from, effective_to,
    status, document, entered_by, confirmed_by, confirmed_at, updated_by, updated_at,
    deleted
)
SELECT rowid, id, version, table_name, param_key, value_kind, value, effective_from, effective_to,
    status, document, entered_by, confirmed_by, confirmed_at, updated_by, updated_at,
    deleted
FROM ops_params;
DROP TABLE ops_params;
ALTER TABLE ops_params_v20 RENAME TO ops_params;
CREATE INDEX ops_params_key ON ops_params(table_name, param_key);

CREATE TABLE ops_audit_log_v20 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    action TEXT NOT NULL CHECK (action IN ('create','update')),
    entity TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    entity_version INTEGER NOT NULL,
    detail TEXT CHECK (detail IS NULL OR json_valid(detail)),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version = 1),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted = 0)
);
INSERT INTO ops_audit_log_v20 (
    id, uid, action, entity, entity_id, entity_version, detail, version, updated_by, updated_at,
    deleted
)
SELECT rowid, id, action, entity, entity_id, entity_version, detail, version, updated_by,
    updated_at, deleted
FROM ops_audit_log;
DROP TABLE ops_audit_log;
ALTER TABLE ops_audit_log_v20 RENAME TO ops_audit_log;
CREATE INDEX ops_audit_log_entity ON ops_audit_log(entity, entity_id);
CREATE INDEX ops_audit_log_entity_idx ON ops_audit_log(entity_id);
CREATE TRIGGER ops_audit_log_no_update BEFORE UPDATE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER ops_audit_log_no_delete BEFORE DELETE ON ops_audit_log
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
-- REPLACE 会隐式删除旧行，两个唯一键都要保护。
CREATE TRIGGER ops_audit_log_no_replace BEFORE INSERT ON ops_audit_log
WHEN EXISTS (SELECT 1 FROM ops_audit_log WHERE uid = NEW.uid OR id = NEW.id)
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
