-- schema 17：选品简化表（#67）。六项打勾和风险标记由 Agent 提交，人工放行由人写入。
-- 门槛结论不存表，读取时按参数快照现算。
CREATE TABLE ops_candidate_checks (
    id TEXT PRIMARY KEY NOT NULL,
    candidate_id TEXT NOT NULL REFERENCES ops_candidates(id),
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

-- 风险代码属于 P0–P3 哪一级由参数 screen_rule/risk_levels 决定；P2 标记同时生成一条
-- selection.p2Review 建议，由人判定。
CREATE TABLE ops_candidate_risks (
    id TEXT PRIMARY KEY NOT NULL,
    candidate_id TEXT NOT NULL REFERENCES ops_candidates(id),
    code TEXT NOT NULL,
    note TEXT,
    evidence_id TEXT NOT NULL REFERENCES ops_evidence(id),
    suggestion_id TEXT REFERENCES ops_suggestions(id),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (candidate_id, code)
);

-- 人对标红的门槛手动放行，必须写理由；撤销时标记删除，审计保留前后内容。
-- released 记下放行时看到的内容：门槛明细，或风险门槛放行的风险行 id。
-- 数据变化后放行失效，新标记的风险不在放行之内。
CREATE TABLE ops_rule_overrides (
    id TEXT PRIMARY KEY NOT NULL,
    candidate_id TEXT NOT NULL REFERENCES ops_candidates(id),
    rule TEXT NOT NULL CHECK (rule IN ('market','concentration','cpc','amazonRetail','risk',
                                       'finance')),
    reason TEXT NOT NULL CHECK (trim(reason) <> ''),
    released TEXT NOT NULL CHECK (json_valid(released)),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
CREATE UNIQUE INDEX ops_rule_overrides_active ON ops_rule_overrides(candidate_id, rule)
WHERE deleted = 0;
