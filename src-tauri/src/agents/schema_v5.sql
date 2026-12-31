-- 内置 Agent 的后台任务（#70）。只属于本机，用来显示进度、结束原因和费用；
-- 任务的阶段、草稿和异常以业务库为准。补充资料和模型写的文字不保存。
-- 费用按 model_requests.reference = uid 合计，不在这里另存。
-- task_id、lease_id 指向业务库的任务和领取记录。两个库分开备份和恢复，指向的记录可能已不在，
-- 因此不登记逻辑关联，读取时也不依赖它们存在。
CREATE TABLE agent_jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    agent_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('task','quote')),
    -- 只有选品任务才有。
    task_id TEXT,
    lease_id TEXT,
    provider TEXT NOT NULL CHECK (provider IN ('deepseek','openai','anthropic')),
    model TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('running','succeeded','failed','cancelled','interrupted')),
    -- 已完成的模型请求。
    rounds INTEGER NOT NULL DEFAULT 0 CHECK (rounds >= 0),
    last_tool TEXT,
    error_code TEXT,
    -- 报价识别写入的待确认记录，每条为 {"id","version"}。
    records TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(records)),
    started_at TEXT NOT NULL,
    -- 应用退出而中断时为空，不知道准确时间。
    finished_at TEXT
);
CREATE INDEX agent_jobs_agent ON agent_jobs(agent_id);
CREATE INDEX agent_jobs_task ON agent_jobs(task_id);
