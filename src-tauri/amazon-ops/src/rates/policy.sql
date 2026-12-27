-- 需求 02 §2 的建议期限是可替换、有出处的参数，不预置任何业务报价。
INSERT INTO ops_params
    (id, version, table_name, param_key, value_kind, value, effective_from, status, document,
     entered_by, confirmed_by, confirmed_at, updated_by, updated_at)
SELECT ?1, 1, 'logistics_policy', 'quote_window',
       'json', '{"validDays":14,"remindDays":3}', '0001-01-01', 'active',
       '需求-02 §2 · 默认有效期和提前提醒（建议）', 'platform', 'platform',
       strftime('%Y-%m-%dT%H:%M:%f','now'), 'platform', strftime('%Y-%m-%dT%H:%M:%fZ','now')
WHERE NOT EXISTS (SELECT 1 FROM ops_params WHERE table_name='logistics_policy' AND param_key='quote_window');
