-- 选品报告、评审、排雷清单与定款（#68）。报告只追加，改动另存一版。
-- 综合评分存在 ops_calculations（kind = selection.score），不另建表。

CREATE TABLE ops_reports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    report_no INTEGER NOT NULL CHECK (report_no > 0),
    -- 段落草稿所属的轮次，重跑后加大。
    round INTEGER NOT NULL,
    template_version INTEGER NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('review','rateUpdate','manual')),
    ship_on TEXT NOT NULL,
    -- 为空表示按产品方案。
    channel TEXT,
    daily_sales TEXT,
    cost_calculation_id TEXT,
    scenario_calculation_id TEXT,
    content TEXT NOT NULL CHECK (json_valid(content)),
    content_hash TEXT NOT NULL CHECK (length(content_hash) = 64),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (candidate_id, report_no)
);
CREATE INDEX ops_reports_cost_idx ON ops_reports(cost_calculation_id);
CREATE INDEX ops_reports_scenario_idx ON ops_reports(scenario_calculation_id);
CREATE TRIGGER ops_reports_no_update BEFORE UPDATE ON ops_reports
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER ops_reports_no_delete BEFORE DELETE ON ops_reports
BEGIN SELECT RAISE(ABORT, 'append-only'); END;
-- REPLACE 会隐式删除旧行，三个唯一键都要保护。
CREATE TRIGGER ops_reports_no_replace BEFORE INSERT ON ops_reports
WHEN EXISTS (SELECT 1 FROM ops_reports WHERE uid = NEW.uid OR id = NEW.id
             OR (candidate_id = NEW.candidate_id AND report_no = NEW.report_no))
BEGIN SELECT RAISE(ABORT, 'append-only'); END;

-- 评审人是自填的名字，团队登录前不代表已验证的身份。
CREATE TABLE ops_report_reviews (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    report_id TEXT NOT NULL,
    reviewer TEXT NOT NULL CHECK (trim(reviewer) <> ''),
    rating INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
    comment TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (report_id, reviewer)
);

-- 改结论时旧行标记删除并另存一行，每个候选最多一条有效结论。
CREATE TABLE ops_report_decisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL,
    report_id TEXT NOT NULL,
    decision TEXT NOT NULL CHECK (decision IN ('keep','drop','undecided')),
    reason TEXT NOT NULL CHECK (trim(reason) <> ''),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
CREATE INDEX ops_report_decisions_candidate_idx ON ops_report_decisions(candidate_id);
CREATE INDEX ops_report_decisions_report_idx ON ops_report_decisions(report_id);
CREATE UNIQUE INDEX ops_report_decisions_active ON ops_report_decisions(candidate_id)
WHERE deleted = 0;

CREATE TABLE ops_vetting_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    decision_id TEXT NOT NULL,
    code TEXT NOT NULL CHECK (code IN ('trialListing','samples','negotiate','recalculate',
                                       'ipCheck')),
    label TEXT NOT NULL CHECK (trim(label) <> ''),
    done INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0,1)),
    note TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1)),
    UNIQUE (decision_id, code)
);

-- 定款交接：对标竞品清单和当时引用的首批备货方案。
CREATE TABLE ops_finalizations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    candidate_id TEXT NOT NULL UNIQUE,
    report_id TEXT NOT NULL,
    plan_calculation_id TEXT NOT NULL,
    competitors TEXT NOT NULL CHECK (json_valid(competitors)),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    reason TEXT NOT NULL CHECK (trim(reason) <> ''),
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
CREATE INDEX ops_finalizations_report_idx ON ops_finalizations(report_id);
CREATE INDEX ops_finalizations_plan_idx ON ops_finalizations(plan_calculation_id);
