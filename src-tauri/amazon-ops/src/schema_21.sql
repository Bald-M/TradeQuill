-- 请求可能在租约结束后才收到扣次回执。旧账没有可靠的运行编号，保留 NULL。
ALTER TABLE ops_usage ADD COLUMN run_id TEXT;
CREATE INDEX ops_usage_run_idx ON ops_usage(run_id);
