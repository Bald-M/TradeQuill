//! schema 24：会话附带的资料、工具调用记录与附到任务的对话（#70）。
use super::{
    schema_19::assert_preserved,
    schema_23::{
        archive_workspace, assert_ops_unchanged, released_workspace, restored, user_version,
    },
    *,
};
use crate::ai::{
    chat::{self, context, ModelChoice, ToolCall, Trail},
    AiRuntime, Provider,
};
use amazon_ops::{candidates, conversations, tasks, workflow, Actor};
use serde_json::json;

/// 已升级到 schema 24 的库：在含流程任务和商品档案的库上执行 #70 的迁移，再写入附带候选的对话。
/// 返回店铺编号。
pub(super) fn chat_workspace() -> (TempData, String) {
    let (root, store) = archive_workspace();
    let mut db = Connection::open(root.0.join(DATABASE)).unwrap();
    let tx = db.transaction().unwrap();
    context::migrate(&tx).unwrap();
    amazon_ops::migrate_conversations(&tx).unwrap();
    tx.pragma_update(None, "user_version", 24).unwrap();
    tx.commit().unwrap();
    write_chat(&root, &mut db);
    (root, store)
}

fn converse(root: &TempData) -> (i64, String) {
    write_chat(root, &mut open(root.0.clone()).unwrap())
}

/// 新建一个附带候选的会话：一问一答，回复有出处和两次工具调用，再把提问附到任务。
fn write_chat(root: &TempData, db: &mut Connection) -> (i64, String) {
    let human = Actor::local_human();
    let task = json!({
        "module": "selection", "title": "", "assignee": null, "agent": null,
        "input": { "source": "keyword", "value": "sample" },
    });
    let task = serde_json::from_value(task).unwrap();
    let task = tasks::create(db, &human, task).unwrap().id;
    let candidate = candidates::NewCandidate {
        task_id: task.clone(),
        marketplace: "US".into(),
        asin: "B0TEST0001".into(),
        title: "SAMPLE".into(),
    };
    let candidate = candidates::create(db, &human, candidate).unwrap();
    let choice = ModelChoice {
        provider: Provider::Deepseek,
        model: "sample-chat".into(),
    };
    let id = chat::create_session(db, choice.clone()).unwrap().id;
    let runtime = AiRuntime::default();
    context::set(&runtime, &root.0, db, id, Some(&task), Some(&candidate)).unwrap();
    let question = chat::add_user_message(db, id, "公开的提问", &choice).unwrap();
    let (_, target) = chat::history(db, id, false).unwrap();
    let call = |tool: &str, error: Option<&str>| ToolCall {
        tool: tool.into(),
        ok: error.is_none(),
        error_code: error.map(Into::into),
        called_at: "2026-12-31T08:00:00.000Z".into(),
    };
    let trail = Trail {
        citations: vec![json!({ "start": 6, "end": 11, "text": "12.50", "state": "unverified" })],
        tools: vec![
            call("data_query", None),
            call("cost_estimate", Some("rate_unavailable")),
        ],
    };
    let outcome = chat::Outcome {
        reply: Some(chat::Reply {
            provider: Provider::Deepseek,
            model: "sample-chat".into(),
            text: "私有的回复 12.50".into(),
            status: chat::Status::Complete,
            reported_model: None,
            input_tokens: None,
            output_tokens: None,
        }),
        trail,
        ..chat::Outcome::default()
    };
    chat::save_outcome(db, target, outcome).unwrap();
    context::attach(db, id, &task, &[question.id], "公开的提问").unwrap();
    (id, task)
}

/// 从 `from` 升级：失败时退回原来的版本，重试成功后旧数据不变，升级前的备份可以恢复。
fn upgrade(root: TempData, from: i64) -> TempData {
    let path = root.0.join(DATABASE);
    let safety = root.0.join(backup::SAFETY_BACKUPS);
    // 最后建的表名已被占用，对话表的新列和新表都做完后才失败。从 21 升级时，22 和 23 的改动也要撤销。
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE ops_task_conversations(blocker TEXT);")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().unwrap();
    assert!(
        message.contains("重试") && !message.contains("ops_task_conversations"),
        "{message}"
    );
    assert!(fs::read(&path).unwrap() == before, "升级失败改动了原库");
    assert_eq!(user_version(&path), from);
    assert!(!safety.exists() || folder_listing(&safety).is_empty());

    db.execute_batch("DROP TABLE ops_task_conversations;")
        .unwrap();
    drop(db);
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    let old_chat = |root: &TempData| {
        let db = open(root.0.clone()).unwrap();
        let session = chat::list_sessions(&db).unwrap().remove(0);
        assert_eq!((session.id, session.context_missing), (111, false));
        assert_eq!((session.task_id, session.candidate_id), (None, None));
        let message = chat::messages(&db, 111).unwrap().remove(0);
        assert_eq!(message.id, 112);
        assert!(message.citations.is_empty() && message.tools.is_empty());
    };
    for _ in 0..2 {
        let status = initialize(root.0.clone()).unwrap();
        assert_eq!(status.schema_version, SCHEMA_VERSION);
        assert_eq!(user_version(&path), SCHEMA_VERSION);
        assert_preserved(&original, &path);
        assert_ops_unchanged(&original, &path);
        old_chat(&root);
    }

    // 只有成功的那次留下升级前备份。恢复它时再走同样的迁移，待确认的导入预览不进备份。
    let archives = folder_listing(&safety);
    assert_eq!(archives.len(), 1);
    let (target, version) = restored(&safety.join(&archives[0]));
    assert_eq!(version, from);
    Connection::open(&original)
        .unwrap()
        .execute_batch("DELETE FROM knowledge_import_previews;")
        .unwrap();
    assert_preserved(&original, &target.0.join(DATABASE));
    assert_ops_unchanged(&original, &target.0.join(DATABASE));
    old_chat(&target);
    converse(&target);
    target
}

#[test]
fn the_released_database_upgrades_and_old_chats_read_as_carrying_nothing() {
    let _serial = gate_serial();
    upgrade(released_workspace(), 21);
}

#[test]
fn flows_and_the_product_archive_are_kept_when_chats_gain_context() {
    let _serial = gate_serial();
    let target = upgrade(archive_workspace().0, 23);
    // 升级前没处理完的事件接着处理。
    let recovery = workflow::recover(&mut open(target.0.clone()).unwrap()).unwrap();
    assert_eq!((recovery.processed, recovery.remaining), (1, 0));
}

#[test]
fn context_records_and_attached_copies_survive_restart_backup_and_restore() {
    let _serial = gate_serial();
    let root = TempData::new();
    let (id, task) = converse(&root);
    let path = root.0.join(DATABASE);
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    let files = TempData::new();
    fs::create_dir_all(&files.0).unwrap();
    let archive = files.0.join("chats.tqbackup");
    backup::create_backup(&root.0, &archive).unwrap();
    let (target, version) = restored(&archive);
    assert_eq!(version, SCHEMA_VERSION);
    for root in [&root, &target] {
        assert_preserved(&original, &root.0.join(DATABASE));
        assert_ops_unchanged(&original, &root.0.join(DATABASE));
        // 每次 open 都会重新走一遍启动检查。
        let mut db = open(root.0.clone()).unwrap();
        let session = chat::list_sessions(&db).unwrap().remove(0);
        assert_eq!(session.id, id);
        assert_eq!(session.candidate_asin.as_deref(), Some("B0TEST0001"));
        let reply = chat::messages(&db, id).unwrap().remove(1);
        assert_eq!((reply.citations.len(), reply.tools.len()), (1, 2));
        assert_eq!(conversations::list(&mut db, &task, 1).unwrap().total, 1);
    }

    // 更高版本的库拒绝打开，文件不变。
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().unwrap();
    assert!(message.contains("更新版本"), "{message}");
    assert!(fs::read(&path).unwrap() == before);
}

#[test]
fn orphans_are_rejected_only_from_the_schema_that_adds_them() {
    let root = TempData::new();
    converse(&root);
    let mut db = open(root.0.clone()).unwrap();
    relations::check(&db, SCHEMA_VERSION).unwrap();
    for (table, column) in [
        ("chat_sessions", "task_id"),
        ("chat_sessions", "candidate_id"),
        ("chat_tool_calls", "message_id"),
        ("ops_task_conversations", "task_id"),
    ] {
        let tx = db.transaction().unwrap();
        // 每张表只改一行，避开 (message_id, position) 的唯一约束。
        let sql =
            format!("UPDATE {table} SET {column} = 999 WHERE id = (SELECT min(id) FROM {table})");
        assert_eq!(tx.execute(&sql, []).unwrap(), 1, "{table}");
        let error = relations::check(&tx, SCHEMA_VERSION).unwrap_err();
        assert_eq!(
            error.to_string(),
            "数据库存在无效的关联记录。",
            "{table}.{column}"
        );
        // 更早版本的备份没有这些列，按它自己的版本检查时不涉及。
        for version in [21, 23] {
            relations::check(&tx, version).unwrap();
        }
    }
}

/// 私有对话只留在本机。团队同步（#71）只收运营表，凭 uid 和同步列识别记录；
/// 对话内容只有经成员选定、确认后附到任务，才以副本进入运营表。
#[test]
fn private_chats_stay_out_of_ops_tables_and_anything_that_can_be_synced() {
    let root = TempData::new();
    converse(&root);
    let db = open(root.0.clone()).unwrap();
    for (child, column, parent, _) in relations::for_version(SCHEMA_VERSION) {
        assert!(
            !(child.starts_with("ops_") && parent.starts_with("chat_")),
            "{child}.{column}"
        );
    }
    let names = |sql: &str| -> Vec<String> {
        db.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let chats = names("SELECT name FROM sqlite_schema WHERE type='table' AND name GLOB 'chat_*'");
    assert_eq!(chats.len(), 3);
    for table in &chats {
        let columns = names(&format!("SELECT name FROM pragma_table_info('{table}')"));
        for sync in ["uid", "version", "updated_by", "deleted"] {
            assert!(!columns.iter().any(|name| name == sync), "{table}.{sync}");
        }
    }

    // 逐列找私有文字：回复和会话名称没有附上，任何运营表里都不该出现。
    let mut copies = 0;
    for table in names("SELECT name FROM sqlite_schema WHERE type='table' AND name GLOB 'ops_*'") {
        for column in names(&format!("SELECT name FROM pragma_table_info('{table}')")) {
            let holds = |text: &str| -> i64 {
                let sql =
                    format!("SELECT count(*) FROM {table} WHERE CAST({column} AS TEXT) LIKE ?1");
                db.query_row(&sql, [format!("%{text}%")], |r| r.get(0))
                    .unwrap()
            };
            assert_eq!(holds("私有的回复"), 0, "{table}.{column}");
            copies += holds("公开的提问");
        }
    }
    assert_eq!(copies, 2, "选定的提问在副本的标题和正文里各一次");
}
