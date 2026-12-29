-- #188：在工作区升级事务中按子表到父表的顺序重建。每次只复制一张表，
-- 旧表删除后立即按历史定义恢复索引，避免执行导入库中提供的 SQL。
-- DROP TABLE 会同时移除自增序列。即便最大编号已删除，也不能再分配给新记录。
CREATE TEMP TABLE business_sequences_v19 AS
SELECT name, seq FROM main.sqlite_sequence
WHERE name IN (
    'order_history', 'orders', 'quote_records', 'supplier_offers', 'follow_up_tasks',
    'sample_progress', 'samples', 'inquiries', 'knowledge_documents', 'chat_messages'
);

-- 工作区与设置
CREATE TABLE app_metadata_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL UNIQUE,
    value TEXT NOT NULL
);
INSERT INTO app_metadata_v19 (key, value)
SELECT key, value
FROM app_metadata;
DROP TABLE app_metadata;
ALTER TABLE app_metadata_v19 RENAME TO app_metadata;

CREATE TABLE reminder_deliveries_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    local_date TEXT NOT NULL UNIQUE,
    sent_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO reminder_deliveries_v19 (local_date, sent_at)
SELECT local_date, sent_at
FROM reminder_deliveries;
DROP TABLE reminder_deliveries;
ALTER TABLE reminder_deliveries_v19 RENAME TO reminder_deliveries;

CREATE TABLE commerce_settings_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL UNIQUE,
    value TEXT NOT NULL
);
INSERT INTO commerce_settings_v19 (key, value)
SELECT key, value
FROM commerce_settings;
DROP TABLE commerce_settings;
ALTER TABLE commerce_settings_v19 RENAME TO commerce_settings;

-- 订单和报价
CREATE TABLE order_history_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    order_id INTEGER NOT NULL,
    occurred_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    action TEXT NOT NULL,
    data TEXT NOT NULL
);
INSERT INTO order_history_v19 (id, order_id, occurred_at, action, data)
SELECT id, order_id, occurred_at, action, data
FROM order_history;
DROP TABLE order_history;
ALTER TABLE order_history_v19 RENAME TO order_history;
CREATE INDEX order_history_order_idx ON order_history(order_id);

CREATE TABLE order_quote_sources_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    quote_id INTEGER NOT NULL UNIQUE,
    order_id INTEGER NOT NULL
);
INSERT INTO order_quote_sources_v19 (quote_id, order_id)
SELECT quote_id, order_id
FROM order_quote_sources;
DROP TABLE order_quote_sources;
ALTER TABLE order_quote_sources_v19 RENAME TO order_quote_sources;
CREATE INDEX order_quote_sources_order_idx ON order_quote_sources(order_id);

CREATE TABLE orders_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_quote_id INTEGER NOT NULL UNIQUE,
    series_id INTEGER NOT NULL,
    customer_id INTEGER NOT NULL,
    ordered_on TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('draft', 'confirmed', 'cancelled')),
    version INTEGER NOT NULL,
    data TEXT NOT NULL
);
INSERT INTO orders_v19 (id, source_quote_id, series_id, customer_id, ordered_on, status, version, data)
SELECT id, source_quote_id, series_id, customer_id, ordered_on, status, version, data
FROM orders;
DROP TABLE orders;
ALTER TABLE orders_v19 RENAME TO orders;
CREATE UNIQUE INDEX active_order_series_idx ON orders(series_id) WHERE status != 'cancelled';
CREATE INDEX orders_date_customer_idx ON orders(ordered_on, customer_id, status);
CREATE INDEX orders_series_idx ON orders(series_id);
CREATE INDEX orders_customer_idx ON orders(customer_id);

CREATE TABLE quote_versions_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    quote_id INTEGER NOT NULL UNIQUE,
    series_id INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    previous_quote_id INTEGER,
    request_key TEXT NOT NULL UNIQUE,
    data TEXT NOT NULL,
    UNIQUE(series_id, revision)
);
INSERT INTO quote_versions_v19 (quote_id, series_id, revision, previous_quote_id, request_key, data)
SELECT quote_id, series_id, revision, previous_quote_id, request_key, data
FROM quote_versions;
DROP TABLE quote_versions;
ALTER TABLE quote_versions_v19 RENAME TO quote_versions;
CREATE INDEX quote_versions_previous_idx ON quote_versions(previous_quote_id);

CREATE TABLE quote_records_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_id INTEGER NOT NULL,
    inquiry_id INTEGER,
    quoted_on TEXT NOT NULL,
    content TEXT NOT NULL,
    amount_minor INTEGER NOT NULL,
    currency TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO quote_records_v19 (id, customer_id, inquiry_id, quoted_on, content, amount_minor, currency,
    notes, created_at, updated_at)
SELECT id, customer_id, inquiry_id, quoted_on, content, amount_minor, currency, notes, created_at,
    updated_at
FROM quote_records;
DROP TABLE quote_records;
ALTER TABLE quote_records_v19 RENAME TO quote_records;
CREATE INDEX quotes_customer_idx ON quote_records(customer_id, quoted_on DESC);
CREATE INDEX quotes_inquiry_idx ON quote_records(inquiry_id);

CREATE TABLE supplier_offers_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    product_id INTEGER NOT NULL,
    supplier_id INTEGER NOT NULL,
    data TEXT NOT NULL,
    UNIQUE(product_id, supplier_id)
);
INSERT INTO supplier_offers_v19 (id, product_id, supplier_id, data)
SELECT id, product_id, supplier_id, data
FROM supplier_offers;
DROP TABLE supplier_offers;
ALTER TABLE supplier_offers_v19 RENAME TO supplier_offers;
CREATE INDEX supplier_offers_supplier_idx ON supplier_offers(supplier_id);

-- 客户跟进与样品
CREATE TABLE follow_up_tasks_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_id INTEGER NOT NULL,
    inquiry_id INTEGER,
    due_at TEXT NOT NULL,
    content TEXT NOT NULL,
    completed INTEGER NOT NULL DEFAULT 0,
    completed_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO follow_up_tasks_v19 (id, customer_id, inquiry_id, due_at, content, completed, completed_at,
    created_at, updated_at)
SELECT id, customer_id, inquiry_id, due_at, content, completed, completed_at, created_at, updated_at
FROM follow_up_tasks;
DROP TABLE follow_up_tasks;
ALTER TABLE follow_up_tasks_v19 RENAME TO follow_up_tasks;
CREATE INDEX tasks_due_idx ON follow_up_tasks(completed, due_at);
CREATE INDEX tasks_customer_idx ON follow_up_tasks(customer_id);
CREATE INDEX tasks_inquiry_idx ON follow_up_tasks(inquiry_id);

CREATE TABLE sample_progress_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sample_id INTEGER NOT NULL,
    stage TEXT NOT NULL,
    occurred_on TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO sample_progress_v19 (id, sample_id, stage, occurred_on, notes, created_at)
SELECT id, sample_id, stage, occurred_on, notes, created_at
FROM sample_progress;
DROP TABLE sample_progress;
ALTER TABLE sample_progress_v19 RENAME TO sample_progress;
CREATE INDEX sample_progress_sample_idx ON sample_progress(sample_id, occurred_on, id);

CREATE TABLE samples_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_id INTEGER NOT NULL,
    inquiry_id INTEGER,
    product TEXT NOT NULL,
    quantity INTEGER NOT NULL,
    requested_on TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    carrier TEXT NOT NULL DEFAULT '',
    tracking_number TEXT NOT NULL DEFAULT '',
    current_stage TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO samples_v19 (id, customer_id, inquiry_id, product, quantity, requested_on, notes, carrier,
    tracking_number, current_stage, created_at, updated_at)
SELECT id, customer_id, inquiry_id, product, quantity, requested_on, notes, carrier, tracking_number,
    current_stage, created_at, updated_at
FROM samples;
DROP TABLE samples;
ALTER TABLE samples_v19 RENAME TO samples;
CREATE INDEX samples_customer_idx ON samples(customer_id, requested_on DESC);
CREATE INDEX samples_inquiry_idx ON samples(inquiry_id);

CREATE TABLE inquiries_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    customer_id INTEGER NOT NULL,
    received_on TEXT NOT NULL,
    content TEXT NOT NULL,
    source TEXT NOT NULL,
    country TEXT NOT NULL,
    products_json TEXT NOT NULL,
    stage TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO inquiries_v19 (id, customer_id, received_on, content, source, country, products_json, stage,
    created_at, updated_at)
SELECT id, customer_id, received_on, content, source, country, products_json, stage, created_at,
    updated_at
FROM inquiries;
DROP TABLE inquiries;
ALTER TABLE inquiries_v19 RENAME TO inquiries;
CREATE INDEX inquiries_customer_idx ON inquiries(customer_id, received_on DESC);

-- 知识库
CREATE TABLE knowledge_import_previews_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    token TEXT NOT NULL UNIQUE,
    file_name TEXT NOT NULL,
    format TEXT NOT NULL,
    digest TEXT NOT NULL,
    file_bytes BLOB NOT NULL,
    pages_json TEXT NOT NULL,
    expires_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now','+15 minutes'))
);
INSERT INTO knowledge_import_previews_v19 (token, file_name, format, digest, file_bytes, pages_json,
    expires_at)
SELECT token, file_name, format, digest, file_bytes, pages_json, expires_at
FROM knowledge_import_previews;
DROP TABLE knowledge_import_previews;
ALTER TABLE knowledge_import_previews_v19 RENAME TO knowledge_import_previews;

CREATE TABLE knowledge_content_pages_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_id INTEGER NOT NULL,
    page INTEGER NOT NULL,
    text TEXT NOT NULL,
    UNIQUE(content_id,page)
);
INSERT INTO knowledge_content_pages_v19 (content_id, page, text)
SELECT content_id, page, text
FROM knowledge_content_pages;
DROP TABLE knowledge_content_pages;
ALTER TABLE knowledge_content_pages_v19 RENAME TO knowledge_content_pages;

CREATE TABLE knowledge_versions_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    document_id INTEGER NOT NULL,
    version INTEGER NOT NULL,
    format TEXT NOT NULL,
    file_name TEXT NOT NULL,
    digest TEXT NOT NULL,
    content_id INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    UNIQUE(document_id,version)
);
INSERT INTO knowledge_versions_v19 (document_id, version, format, file_name, digest, content_id,
    created_at)
SELECT document_id, version, format, file_name, digest, content_id, created_at
FROM knowledge_versions;
DROP TABLE knowledge_versions;
ALTER TABLE knowledge_versions_v19 RENAME TO knowledge_versions;
CREATE INDEX knowledge_digest_idx ON knowledge_versions(digest);
CREATE INDEX knowledge_content_idx ON knowledge_versions(content_id);

CREATE TABLE knowledge_documents_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    product_id INTEGER,
    tags_json TEXT NOT NULL,
    source TEXT NOT NULL,
    kind TEXT NOT NULL,
    conflict_note TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    visibility TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0,
    deleted INTEGER NOT NULL DEFAULT 0,
    current_version INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
INSERT INTO knowledge_documents_v19 (id, title, product_id, tags_json, source, kind, conflict_note,
    status, visibility, archived, deleted, current_version, created_at, updated_at)
SELECT id, title, product_id, tags_json, source, kind, conflict_note, status, visibility, archived,
    deleted, current_version, created_at, updated_at
FROM knowledge_documents;
DROP TABLE knowledge_documents;
ALTER TABLE knowledge_documents_v19 RENAME TO knowledge_documents;
CREATE INDEX knowledge_products_idx ON knowledge_documents(product_id,deleted,archived);

CREATE TABLE knowledge_contents_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    fingerprint TEXT NOT NULL UNIQUE,
    file_bytes BLOB
);
INSERT INTO knowledge_contents_v19 (id, fingerprint, file_bytes)
SELECT id, fingerprint, file_bytes
FROM knowledge_contents;
DROP TABLE knowledge_contents;
ALTER TABLE knowledge_contents_v19 RENAME TO knowledge_contents;

-- 线索
CREATE TABLE lead_evaluations_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    candidate_id INTEGER NOT NULL UNIQUE,
    profile TEXT NOT NULL,
    evidence_hash TEXT NOT NULL,
    rule_version TEXT NOT NULL,
    result TEXT NOT NULL,
    evaluated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
INSERT INTO lead_evaluations_v19 (candidate_id, profile, evidence_hash, rule_version, result,
    evaluated_at)
SELECT candidate_id, profile, evidence_hash, rule_version, result, evaluated_at
FROM lead_evaluations;
DROP TABLE lead_evaluations;
ALTER TABLE lead_evaluations_v19 RENAME TO lead_evaluations;

CREATE TABLE lead_reviews_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    candidate_id INTEGER NOT NULL UNIQUE,
    priority TEXT NOT NULL CHECK (priority IN ('high','normal','low')),
    reason TEXT NOT NULL,
    note TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
INSERT INTO lead_reviews_v19 (candidate_id, priority, reason, note, updated_at)
SELECT candidate_id, priority, reason, note, updated_at
FROM lead_reviews;
DROP TABLE lead_reviews;
ALTER TABLE lead_reviews_v19 RENAME TO lead_reviews;

CREATE TABLE lead_customer_links_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    candidate_id INTEGER NOT NULL UNIQUE,
    customer_id INTEGER NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('created','linked')),
    linked_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
INSERT INTO lead_customer_links_v19 (candidate_id, customer_id, mode, linked_at)
SELECT candidate_id, customer_id, mode, linked_at
FROM lead_customer_links;
DROP TABLE lead_customer_links;
ALTER TABLE lead_customer_links_v19 RENAME TO lead_customer_links;
CREATE INDEX lead_customer_links_customer_idx ON lead_customer_links(customer_id);

CREATE TABLE lead_briefs_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    candidate_id INTEGER NOT NULL UNIQUE,
    body TEXT NOT NULL,
    generation TEXT NOT NULL,
    evaluated_at TEXT NOT NULL,
    adopted_digest TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
INSERT INTO lead_briefs_v19 (candidate_id, body, generation, evaluated_at, adopted_digest, updated_at)
SELECT candidate_id, body, generation, evaluated_at, adopted_digest, updated_at
FROM lead_briefs;
DROP TABLE lead_briefs;
ALTER TABLE lead_briefs_v19 RENAME TO lead_briefs;

-- 对话
CREATE TABLE chat_messages_v19 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    content TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('complete', 'interrupted', 'truncated')),
    provider TEXT CHECK (provider IN ('deepseek', 'openai', 'anthropic')),
    model TEXT,
    reported_model TEXT,
    input_tokens INTEGER,
    output_tokens INTEGER,
    created_at TEXT NOT NULL
);
INSERT INTO chat_messages_v19 (id, session_id, role, content, status, provider, model, reported_model,
    input_tokens, output_tokens, created_at)
SELECT id, session_id, role, content, status, provider, model, reported_model, input_tokens,
    output_tokens, created_at
FROM chat_messages;
DROP TABLE chat_messages;
ALTER TABLE chat_messages_v19 RENAME TO chat_messages;
CREATE INDEX chat_messages_by_session ON chat_messages(session_id, id);

-- 显式复制的 id 已建立新序列，只把曾经发出的更大编号补回去。
UPDATE main.sqlite_sequence AS current
SET seq = previous.seq
FROM temp.business_sequences_v19 AS previous
WHERE current.name = previous.name AND current.seq < previous.seq;
DROP TABLE temp.business_sequences_v19;
