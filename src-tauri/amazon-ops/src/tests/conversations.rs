use super::*;
use crate::conversations::{
    attach, detach, list, AttachedMessage, Error, NewConversation, TaskConversation,
};

pub(super) fn message(content: &str) -> AttachedMessage {
    AttachedMessage {
        role: "assistant".into(),
        content: content.into(),
        status: "complete".into(),
        provider: Some("deepseek".into()),
        model: Some("sample-chat".into()),
        created_at: "2026-12-31T08:00:00+00:00".into(),
        citations: vec![json!({ "start": 0, "end": 2, "text": "12", "state": "unverified" })],
    }
}

pub(super) fn conversation(task_id: &str, contents: &[&str]) -> NewConversation {
    NewConversation {
        task_id: task_id.into(),
        title: "示例会话".into(),
        messages: contents.iter().map(|text| message(text)).collect(),
    }
}

/// 附上并提交；出错时整个事务回滚。
pub(super) fn save(
    conn: &mut Connection,
    actor: &Actor,
    input: NewConversation,
) -> Result<TaskConversation, Error> {
    let tx = conn.transaction()?;
    let saved = attach(&tx, actor, input)?;
    tx.commit()?;
    Ok(saved)
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code, code, "{}", error.message);
    assert!(error.message.ends_with('。'), "{}", error.message);
}

fn rows(conn: &Connection) -> i64 {
    count(conn, "SELECT count(*) FROM ops_task_conversations")
}

#[test]
fn copies_are_listed_newest_first_and_withdrawn_once_by_version() {
    let mut conn = db();
    let task_id = task(&mut conn);
    let other = task(&mut conn);
    let first = save(
        &mut conn,
        &human(),
        conversation(&task_id, &["问题", "回答 12"]),
    )
    .unwrap();
    let second = save(&mut conn, &human(), conversation(&task_id, &["另一段"])).unwrap();
    save(&mut conn, &human(), conversation(&other, &["别的任务"])).unwrap();
    assert_eq!(
        (
            first.version,
            first.updated_by.as_str(),
            first.task_id.as_str()
        ),
        (1, "human:local", task_id.as_str())
    );
    assert_eq!(first.messages, [message("问题"), message("回答 12")]);
    assert_eq!(first.created_at, first.updated_at);
    let listed = list(&conn, &task_id).unwrap();
    assert_eq!(listed, [second.clone(), first.clone()]);

    // 版本不符、编号不存在都不改动。
    let changes = conn.total_changes();
    refused(
        detach(&mut conn, &human(), &first.id, 2),
        "CONVERSATION_CHANGED",
    );
    refused(
        detach(&mut conn, &human(), "missing", 1),
        "CONVERSATION_CHANGED",
    );
    assert_eq!(conn.total_changes(), changes);
    detach(&mut conn, &human(), &first.id, 1).unwrap();
    assert_eq!(list(&conn, &task_id).unwrap(), [second]);
    for version in [1, 2] {
        refused(
            detach(&mut conn, &human(), &first.id, version),
            "CONVERSATION_CHANGED",
        );
    }
    assert_eq!(rows(&conn), 3, "撤回是软删除");
    let kept: (i64, i64) = conn
        .query_row(
            "SELECT version, deleted FROM ops_task_conversations WHERE uid = ?1",
            [&first.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, (2, 1));

    // 附上和撤回各一条审计，只记去留，不重复存正文。
    let entries: Vec<_> = audit::list(&conn)
        .unwrap()
        .into_iter()
        .filter(|e| e.entity == "ops_task_conversations" && e.entity_id == first.id)
        .collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (entries[1].action.as_str(), entries[1].entity_version),
        ("create", 1)
    );
    assert_eq!(
        (entries[0].action.as_str(), entries[0].entity_version),
        ("update", 2)
    );
    assert_eq!(
        entries[0].detail,
        Some(json!({ "before": { "deleted": false }, "after": { "deleted": true } }))
    );
    assert!(entries.iter().all(|e| e.actor == "human:local"));
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM ops_audit_log WHERE detail LIKE '%回答%'"
        ),
        0
    );
}

#[test]
fn only_a_person_attaches_or_withdraws() {
    let mut conn = db();
    let task_id = task(&mut conn);
    let saved = save(&mut conn, &human(), conversation(&task_id, &["内容"])).unwrap();
    let changes = conn.total_changes();
    for actor in [agent(), Actor::Platform] {
        refused(
            save(&mut conn, &actor, conversation(&task_id, &["内容"])),
            "HUMAN_REQUIRED",
        );
        refused(detach(&mut conn, &actor, &saved.id, 1), "HUMAN_REQUIRED");
    }
    assert_eq!(conn.total_changes(), changes);
}

#[test]
fn a_missing_or_deleted_task_takes_no_conversation() {
    let mut conn = db();
    let task_id = task(&mut conn);
    conn.execute("UPDATE ops_tasks SET deleted = 1", [])
        .unwrap();
    for id in ["missing", &task_id] {
        refused(
            save(&mut conn, &human(), conversation(id, &["内容"])),
            "CONTEXT_NOT_FOUND",
        );
    }
    assert_eq!(rows(&conn), 0);
}

#[test]
fn text_that_looks_like_a_credential_is_refused_wherever_it_sits() {
    let mut conn = db();
    let task_id = task(&mut conn);
    for text in [
        "用 sk-sample0000 调用",
        "第一行\nsk-sample0000",
        "Authorization: Basic c2FtcGxl",
        // 粘贴的 JSON 里，转义会把令牌和前面的字符连在一起。
        r#"{"note":"第一行\nsk-sample0000"}"#,
    ] {
        refused(
            save(&mut conn, &human(), conversation(&task_id, &["前文", text])),
            "ATTACH_CREDENTIAL",
        );
        let mut titled = conversation(&task_id, &["内容"]);
        titled.title = text.into();
        refused(save(&mut conn, &human(), titled), "ATTACH_CREDENTIAL");
    }
    let mut model = conversation(&task_id, &["内容"]);
    model.messages[0].model = Some("sk-sample0000".into());
    refused(save(&mut conn, &human(), model), "ATTACH_CREDENTIAL");
    assert_eq!(rows(&conn), 0);
    // 普通商品词不受影响。
    let words = conversation(&task_id, &["mask-holder 和 ring bearer pillow"]);
    save(&mut conn, &human(), words).unwrap();
}

#[test]
fn a_conversation_over_the_size_limit_is_refused_whole() {
    let mut conn = db();
    let task_id = task(&mut conn);
    // 上限按存入的 JSON 计：两条消息，正好 256 KiB 时可以附上，多一个字节就拒绝。
    let sized = |bytes: usize| {
        let empty = serde_json::to_string(&conversation(&task_id, &["", ""]).messages).unwrap();
        conversation(&task_id, &["", &"x".repeat(bytes - empty.len())])
    };
    let limit = 256 * 1024;
    refused(
        save(&mut conn, &human(), sized(limit + 1)),
        "ATTACH_TOO_LARGE",
    );
    assert_eq!(rows(&conn), 0);
    save(&mut conn, &human(), sized(limit)).unwrap();
    assert_eq!(
        count(
            &conn,
            "SELECT length(CAST(messages AS BLOB)) FROM ops_task_conversations"
        ),
        limit as i64
    );
    let nothing = conversation(&task_id, &[]);
    refused(save(&mut conn, &human(), nothing), "ATTACH_EMPTY");
    assert_eq!(rows(&conn), 1);
}

#[test]
fn stored_messages_must_be_a_json_array() {
    let conn = db();
    let insert = |messages: &str| {
        conn.execute(
            "INSERT INTO ops_task_conversations(uid,task_id,title,messages,created_at,updated_by,updated_at)
             VALUES (?1,'t','x',?1,'t','u','t')",
            [messages],
        )
    };
    for text in ["", "{}", "null", "[", "文字"] {
        assert!(insert(text).is_err(), "{text}");
    }
    insert("[]").unwrap();
}
