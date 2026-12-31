-- schema 25：附到任务的对话（#70）。messages 是成员选定并确认的消息副本，形如
-- [{"role","content","status","provider","model","createdAt","citations"}]。
-- 只关联任务，不引用私有的 chat_* 表。撤回时标记删除，created_at 是附上的时间。
CREATE TABLE ops_task_conversations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    task_id TEXT NOT NULL,
    title TEXT NOT NULL,
    messages TEXT NOT NULL CHECK (json_valid(messages) AND json_type(messages) = 'array'),
    created_at TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0,1))
);
CREATE INDEX ops_task_conversations_task_idx ON ops_task_conversations(task_id);
