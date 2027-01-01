use super::*;
use crate::agents::{
    registry::{self, TokenIndex},
    store, AgentStatus,
};
use amazon_ops::{audit, candidates, tasks, workflow};
use serde_json::{json, Value};

/// 真实迁移出来的业务库，里面有一个会话、两个任务，第一个任务下有一个候选。
struct Desk {
    dir: tempfile::TempDir,
    db: Connection,
    runtime: AiRuntime,
    session: i64,
    task: String,
    other_task: String,
    candidate: String,
}

fn choice() -> ModelChoice {
    ModelChoice {
        provider: Provider::Deepseek,
        model: "sample-chat".into(),
    }
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut db = storage::open(dir.path().into()).unwrap();
        let human = Actor::local_human();
        let mut task = |value: &str| {
            let input = json!({
                "module": "selection", "title": "", "assignee": null, "agent": null,
                "input": { "source": "keyword", "value": value },
            });
            let task = serde_json::from_value(input).unwrap();
            tasks::create(&mut db, &human, task).unwrap().id
        };
        let (task, other_task) = (task("sample one"), task("sample two"));
        let candidate = candidates::NewCandidate {
            task_id: task.clone(),
            marketplace: "US".into(),
            asin: "B0TEST0001".into(),
            title: "SAMPLE 收纳盒".into(),
        };
        let candidate = candidates::create(&mut db, &human, candidate).unwrap();
        let session = create_session(&db, choice()).unwrap().id;
        Self {
            dir,
            db,
            runtime: AiRuntime::default(),
            session,
            task,
            other_task,
            candidate,
        }
    }

    fn set(&mut self, task: Option<&str>, candidate: Option<&str>) -> Result<Session> {
        let (runtime, dir) = (&self.runtime, self.dir.path());
        set(runtime, dir, &mut self.db, self.session, task, candidate)
    }

    fn session(&self) -> Session {
        super::super::session(&self.db, self.session).unwrap()
    }

    fn ready(&self) -> Result<Session> {
        ready(self.dir.path(), &self.db, self.session)
    }

    fn agent(&self, status: AgentStatus) {
        let conn = store::open(self.dir.path()).unwrap();
        let id = registry::builtin(&conn).unwrap().id;
        registry::set_status(&conn, &TokenIndex::default(), &id, status).unwrap();
    }

    fn ask(&mut self, text: &str) -> Message {
        add_user_message(&mut self.db, self.session, text, &choice()).unwrap()
    }

    /// 回答最后一条提问。`regenerate` 时替换上一条回复。
    fn answer(
        &mut self,
        regenerate: bool,
        text: &str,
        trail: Trail,
    ) -> std::result::Result<Option<Message>, String> {
        let (_, target) = history(&self.db, self.session, regenerate)?;
        let outcome = Outcome {
            reply: Some(Reply {
                provider: Provider::Deepseek,
                model: "sample-chat".into(),
                text: text.into(),
                status: Status::Complete,
                reported_model: None,
                input_tokens: None,
                output_tokens: None,
            }),
            trail,
            ..Outcome::default()
        };
        Ok(save_outcome(&mut self.db, target, outcome)?.message)
    }

    fn attach(&mut self, ids: &[i64]) -> Result<TaskConversation> {
        let title = find(&self.db, self.session)?
            .map(|session| session.title)
            .unwrap_or_default();
        attach(&mut self.db, self.session, &self.task, ids, &title)
    }

    fn count(&self, sql: &str) -> i64 {
        self.db.query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

fn call(tool: &str, error_code: Option<&str>) -> ToolCall {
    ToolCall {
        tool: tool.into(),
        ok: error_code.is_none(),
        error_code: error_code.map(Into::into),
        called_at: "2026-12-31T08:00:00.000Z".into(),
    }
}

fn trail(tools: Vec<ToolCall>) -> Trail {
    let citation = json!({
        "start": 3, "end": 8, "text": "12.50", "state": "sourced",
        "source": { "kind": "evidence", "id": "e1" }, "tool": "data_query",
        "at": "2026-12-31T08:00:00.000Z", "value": "12.50", "unit": "USD", "path": "price",
    });
    Trail {
        citations: vec![citation],
        tools,
    }
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code, code, "{}", error.message);
    assert!(error.message.ends_with('。'), "{}", error.message);
}

#[test]
fn a_session_carries_a_task_or_one_candidate_until_it_is_removed() {
    let mut desk = Desk::new();
    let (task, candidate) = (desk.task.clone(), desk.candidate.clone());
    let other = create_session(&desk.db, choice()).unwrap().id;
    let before = desk.session();
    assert_eq!((&before.task_id, &before.candidate_id), (&None, &None));

    let whole = desk.set(Some(&task), None).unwrap();
    assert_eq!(whole.task_id.as_deref(), Some(task.as_str()));
    let title = tasks::get(&desk.db, &task).unwrap().title;
    assert_eq!(whole.task_title, Some(title.clone()));
    assert_eq!(
        (
            &whole.candidate_id,
            &whole.candidate_asin,
            &whole.candidate_title
        ),
        (&None, &None, &None)
    );

    let one = desk.set(Some(&task), Some(&candidate)).unwrap();
    assert_eq!(one.task_title, Some(title));
    assert_eq!(one.candidate_id.as_deref(), Some(candidate.as_str()));
    assert_eq!(one.candidate_asin.as_deref(), Some("B0TEST0001"));
    assert_eq!(one.candidate_title.as_deref(), Some("SAMPLE 收纳盒"));
    assert!(!one.context_missing);
    // 更换资料不算新消息，列表顺序不变；别的会话不受影响。
    assert_eq!(one.updated_at, before.updated_at);
    assert_eq!(desk.ready().unwrap().candidate_id, one.candidate_id);
    let listed = list_sessions(&desk.db).unwrap();
    for item in &listed {
        assert_eq!(item.task_id.is_some(), item.id == desk.session);
        assert!(!item.context_missing);
    }
    assert_eq!(listed.len(), 2);
    // 改名、换模型、发消息都保留资料。
    rename_session(&desk.db, desk.session, "改名").unwrap();
    set_session_model(&desk.db, desk.session, choice()).unwrap();
    desk.ask("成本多少");
    assert_eq!(desk.session().candidate_id, one.candidate_id);

    let cleared = desk.set(None, None).unwrap();
    assert_eq!((cleared.task_id, cleared.task_title), (None, None));
    assert_eq!((cleared.candidate_id, cleared.candidate_asin), (None, None));
    assert_eq!(
        super::super::session(&desk.db, other).unwrap().task_id,
        None
    );
}

#[test]
fn material_that_is_absent_or_belongs_elsewhere_is_refused_without_a_change() {
    let mut desk = Desk::new();
    let (task, other, candidate) = (
        desk.task.clone(),
        desk.other_task.clone(),
        desk.candidate.clone(),
    );
    desk.set(Some(&task), Some(&candidate)).unwrap();
    for (task, candidate) in [
        (Some("missing"), None),
        (Some(task.as_str()), Some("missing")),
        // 候选属于另一个任务，或没有写任务。
        (Some(other.as_str()), Some(candidate.as_str())),
        (None, Some(candidate.as_str())),
    ] {
        refused(desk.set(task, candidate), "CONTEXT_NOT_FOUND");
    }
    desk.db
        .execute("UPDATE ops_tasks SET deleted = 1 WHERE uid = ?1", [&other])
        .unwrap();
    refused(desk.set(Some(&other), None), "CONTEXT_NOT_FOUND");
    // 流程任务（#168）没有选品资料，不能附带。
    let sample = serde_json::from_value(json!({ "sample": "manual", "objectVersion": "1" }));
    let human = Actor::local_human();
    let flow = workflow::replay_sample(&mut desk.db, &human, sample.unwrap()).unwrap();
    refused(desk.set(Some(&flow.created[0]), None), "CONTEXT_NOT_FOUND");
    let kept = desk.session();
    assert_eq!(
        (kept.task_id, kept.candidate_id),
        (Some(task), Some(candidate))
    );

    desk.session = 999;
    refused(desk.set(None, None), "CHAT_SESSION_NOT_FOUND");
    refused(desk.ready(), "CHAT_SESSION_NOT_FOUND");
}

#[test]
fn a_session_whose_material_is_gone_still_opens_but_does_not_send() {
    let gone = [
        "UPDATE ops_candidates SET deleted = 1",
        "UPDATE ops_tasks SET deleted = 1",
        "UPDATE ops_candidates SET task_id = 'elsewhere'",
    ];
    for sql in gone {
        let mut desk = Desk::new();
        desk.ask("成本多少");
        let (task, candidate) = (desk.task.clone(), desk.candidate.clone());
        desk.set(Some(&task), Some(&candidate)).unwrap();
        desk.db.execute_batch(sql).unwrap();
        let session = list_sessions(&desk.db).unwrap().remove(0);
        assert!(session.context_missing, "{sql}");
        // 名称仍能显示，用户看得出失效的是哪一份。
        assert_eq!(session.candidate_asin.as_deref(), Some("B0TEST0001"));
        assert!(session.task_title.is_some());
        assert_eq!(messages(&desk.db, desk.session).unwrap().len(), 1);
        rename_session(&desk.db, desk.session, "改名").unwrap();
        refused(desk.ready(), "CONTEXT_NOT_FOUND");
        assert!(!desk.set(None, None).unwrap().context_missing);
        desk.ready().unwrap();
    }

    // 记录本身也不在时没有名称可显示，仍然能打开和移除。
    let mut desk = Desk::new();
    let task = desk.task.clone();
    desk.set(Some(&task), None).unwrap();
    desk.db.execute_batch("DELETE FROM ops_tasks").unwrap();
    let session = desk.session();
    assert_eq!((session.task_id, session.task_title), (Some(task), None));
    assert!(session.context_missing);
    refused(desk.ready(), "CONTEXT_NOT_FOUND");
    desk.set(None, None).unwrap();
}

#[test]
fn a_disabled_built_in_agent_only_stops_sessions_with_material() {
    let mut desk = Desk::new();
    let task = desk.task.clone();
    desk.agent(AgentStatus::Disabled);
    refused(desk.set(Some(&task), None), "AGENT_DISABLED");
    assert_eq!(desk.session().task_id, None);
    desk.ready().unwrap();

    desk.agent(AgentStatus::Active);
    desk.set(Some(&task), None).unwrap();
    desk.agent(AgentStatus::Disabled);
    refused(desk.ready(), "AGENT_DISABLED");
    // 停用时仍可移除资料，之后按普通对话发送。
    desk.set(None, None).unwrap();
    desk.ready().unwrap();
}

#[test]
fn material_cannot_change_while_a_reply_is_being_generated() {
    let mut desk = Desk::new();
    let task = desk.task.clone();
    desk.set(Some(&task), None).unwrap();
    let (run, mut cancelled) = desk.runtime.begin().unwrap();
    refused(desk.set(None, None), "CHAT_REPLY_RUNNING");
    assert_eq!(desk.session().task_id, Some(task.clone()));
    // 被拒绝的修改不会停掉正在生成的回复。
    assert!(desk.runtime.is_running() && cancelled.try_recv().is_err());
    desk.runtime.finish(run);

    // 成功或失败后都让出请求槽。
    refused(desk.set(Some("missing"), None), "CONTEXT_NOT_FOUND");
    assert!(!desk.runtime.is_running());
    desk.set(None, None).unwrap();
    assert!(!desk.runtime.is_running());
}

#[test]
fn a_reply_keeps_its_numbers_and_tools_until_it_is_replaced_or_deleted() {
    let mut desk = Desk::new();
    let question = desk.ask("成本多少");
    assert_eq!((question.citations.len(), question.tools.len()), (0, 0));
    let calls = vec![
        call("data_query", None),
        call("cost_estimate", Some("rate_unavailable")),
        call("cost_estimate", None),
    ];
    let first = desk
        .answer(false, "到岸 12.50 美元", trail(calls.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(first.tools, calls);
    assert_eq!(first.citations, trail(vec![]).citations);
    let stored = messages(&desk.db, desk.session).unwrap();
    assert!(stored[0].tools.is_empty() && stored[0].citations.is_empty());
    assert_eq!(
        (&stored[1].tools, &stored[1].citations),
        (&calls, &first.citations)
    );

    // 重新生成没有收到文字时，不论有没有执行过工具，旧回复和它的记录都不动。
    let (_, target) = history(&desk.db, desk.session, true).unwrap();
    let failed = Outcome {
        error: Some("凭据无效".into()),
        ..Outcome::default()
    };
    save_outcome(&mut desk.db, target, failed).unwrap();
    let ran = trail(vec![call("rules_get", None)]);
    assert!(desk.answer(true, "", ran).unwrap().is_none());
    assert_eq!(messages(&desk.db, desk.session).unwrap()[1].tools, calls);

    let again = vec![call("rules_get", None)];
    let second = desk
        .answer(true, "请补充重量", trail(again.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(messages(&desk.db, desk.session).unwrap()[1].tools, again);
    assert_eq!(desk.count("SELECT count(*) FROM chat_tool_calls"), 1);
    assert_ne!(second.id, first.id);

    // 新的回复没有文字但执行过工具时，记录照样保存；什么都没有就不保存。
    desk.ask("再查一次");
    let nothing = desk.answer(false, "", Trail::default());
    assert!(nothing.unwrap().is_none());
    let ran = Trail {
        tools: again.clone(),
        ..Trail::default()
    };
    let silent = desk.answer(false, "", ran).unwrap().unwrap();
    assert_eq!((silent.content.as_str(), &silent.tools), ("", &again));
    let third = desk.answer(true, "查到了", trail(vec![])).unwrap().unwrap();
    let stored = messages(&desk.db, desk.session).unwrap();
    assert_eq!((stored.len(), stored[3].id), (4, third.id));

    // 删除会话只删它自己的记录。
    let kept = desk.session;
    desk.session = create_session(&desk.db, choice()).unwrap().id;
    desk.ask("另一个会话");
    desk.answer(false, "好", trail(calls)).unwrap();
    assert_eq!(desk.count("SELECT count(*) FROM chat_tool_calls"), 4);
    delete_session(&mut desk.db, desk.session).unwrap();
    assert_eq!(messages(&desk.db, kept).unwrap()[1].tools, again);
    assert_eq!(desk.count("SELECT count(*) FROM chat_tool_calls"), 1);
    delete_session(&mut desk.db, kept).unwrap();
    assert_eq!(desk.count("SELECT count(*) FROM chat_tool_calls"), 0);
}

#[test]
fn a_reply_its_numbers_and_its_tools_are_saved_or_removed_together() {
    let mut desk = Desk::new();
    desk.ask("成本多少");
    let calls = vec![call("data_query", None), call("cost_estimate", None)];
    let saved = desk
        .answer(false, "到岸 12.50 美元", trail(calls.clone()))
        .unwrap()
        .unwrap();
    let block = |table: &str, action: &str| {
        format!(
            "CREATE TEMP TRIGGER block BEFORE {action} ON {table}
             BEGIN SELECT RAISE(ABORT, 'blocked'); END;"
        )
    };
    // 重新生成时先删旧记录、再写新回复，最后一步失败要全部退回。
    desk.db
        .execute_batch(&block("chat_tool_calls", "INSERT"))
        .unwrap();
    let new = trail(vec![call("rules_get", None)]);
    assert!(desk.answer(true, "新回复", new).is_err());
    desk.db.execute_batch("DROP TRIGGER block").unwrap();
    let unchanged = |desk: &Desk| {
        let stored = messages(&desk.db, desk.session).unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!((stored[1].id, &stored[1].tools), (saved.id, &calls));
    };
    unchanged(&desk);
    desk.db
        .execute_batch(&block("chat_sessions", "DELETE"))
        .unwrap();
    assert!(delete_session(&mut desk.db, desk.session).is_err());
    unchanged(&desk);
}

#[test]
fn stored_numbers_and_tool_records_are_checked_by_the_database() {
    let mut desk = Desk::new();
    let message = desk.ask("成本多少").id;
    for text in ["", "{}", "null", "[", "12.50"] {
        let update = "UPDATE chat_messages SET citations = ?2 WHERE id = ?1";
        assert!(
            desk.db.execute(update, params![message, text]).is_err(),
            "{text}"
        );
    }
    let insert = |position: i64, ok: i64, code: Option<&str>| {
        desk.db.execute(
            "INSERT INTO chat_tool_calls(message_id,position,tool,ok,error_code,called_at)
             VALUES (?1,?2,'data_query',?3,?4,'t')",
            params![message, position, ok, code],
        )
    };
    insert(0, 0, Some("scope_denied")).unwrap();
    assert!(insert(0, 1, None).is_err(), "同一位置只有一条");
    assert!(insert(-1, 1, None).is_err());
    assert!(
        insert(1, 1, Some("scope_denied")).is_err(),
        "成功的调用没有错误码"
    );
    assert!(insert(1, 2, None).is_err());
    let orphan = "UPDATE chat_sessions SET candidate_id = 'c'";
    assert!(desk.db.execute(orphan, []).is_err(), "候选必须带任务");
}

#[test]
fn only_the_chosen_messages_are_copied_and_later_changes_do_not_reach_the_copy() {
    let mut desk = Desk::new();
    let secret = desk.ask("不要附上的提问").id;
    desk.answer(false, "不要附上的回复", Trail::default())
        .unwrap();
    let question = desk.ask("成本多少").id;
    let reply = desk
        .answer(
            false,
            "到岸 12.50 美元",
            trail(vec![call("data_query", None)]),
        )
        .unwrap()
        .unwrap();
    rename_session(&desk.db, desk.session, "SAMPLE 成本").unwrap();

    // 顺序按对话，不按传入的次序；重复的编号只算一条。
    let saved = desk.attach(&[reply.id, question, reply.id]).unwrap();
    assert_eq!(
        (saved.task_id.as_str(), saved.title.as_str(), saved.version),
        (desk.task.as_str(), "SAMPLE 成本", 1)
    );
    assert_eq!(saved.updated_by, "human:local");
    let texts: Vec<_> = saved.messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(texts, ["成本多少", "到岸 12.50 美元"]);
    assert_eq!(saved.messages[1].citations, reply.citations);
    assert_eq!(saved.messages[1].created_at, reply.created_at);

    // 只有提问也可以附。
    let only_question = desk.attach(&[question]).unwrap();
    assert_eq!(only_question.messages.len(), 1);
    let entries = audit::list(&desk.db).unwrap();
    assert_eq!(entries[0].entity, "ops_task_conversations");
    assert_eq!(entries[0].entity_id, only_question.id);

    rename_session(&desk.db, desk.session, "改名").unwrap();
    desk.answer(true, "新的回复", Trail::default()).unwrap();
    refused(desk.attach(&[reply.id]), "ATTACH_MESSAGE_NOT_FOUND");
    delete_session(&mut desk.db, desk.session).unwrap();
    let listed = conversations::list(&mut desk.db, &desk.task, 1).unwrap();
    assert_eq!(listed.entries, [only_question, saved]);
    refused(desk.attach(&[question]), "CHAT_SESSION_NOT_FOUND");
    assert_eq!(
        desk.count("SELECT count(*) FROM ops_task_conversations WHERE messages LIKE '%不要附上%'"),
        0,
        "{secret}"
    );
}

#[test]
fn a_refused_attachment_writes_nothing() {
    let mut desk = Desk::new();
    let plain = desk.ask("成本多少").id;
    let mine = desk.session;
    desk.session = create_session(&desk.db, choice()).unwrap().id;
    let foreign = desk.ask("另一个会话").id;
    desk.session = mine;
    let key = desk.ask("我的密钥是 sk-sample0000").id;
    let long: Vec<i64> = (0..5).map(|_| desk.ask(&"字".repeat(20_000)).id).collect();
    let audits = "SELECT count(*) FROM ops_audit_log";
    let before = desk.count(audits);

    refused(
        attach(&mut desk.db, desk.session, &desk.task, &[plain], "旧标题"),
        "ATTACH_TITLE_CHANGED",
    );
    refused(desk.attach(&[]), "ATTACH_EMPTY");
    refused(desk.attach(&vec![plain; 2049]), "ATTACH_TOO_MANY");
    for ids in [&[foreign][..], &[plain, foreign], &[plain, 999_999]] {
        refused(desk.attach(ids), "ATTACH_MESSAGE_NOT_FOUND");
    }
    refused(desk.attach(&[plain, key]), "ATTACH_CREDENTIAL");
    // 单条最多 60,000 字节，五条合计超过 256 KiB。
    refused(desk.attach(&long), "ATTACH_TOO_LARGE");
    let task = std::mem::replace(&mut desk.task, "missing".into());
    refused(desk.attach(&[plain]), "CONTEXT_NOT_FOUND");
    desk.task = task;
    assert_eq!(desk.count("SELECT count(*) FROM ops_task_conversations"), 0);
    assert_eq!(desk.count(audits), before);
    desk.attach(&long[..4]).unwrap();
}

fn json_of(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

/// 与 `src/lib/chat.ts` 的类型逐项一致：字段名、null 和空数组都不能省略。
#[test]
fn json_matches_the_interface_field_by_field() {
    let mut desk = Desk::new();
    let plain = desk.session();
    assert_eq!(
        json_of(&plain),
        json!({
            "id": plain.id, "title": "新对话", "provider": "deepseek", "model": "sample-chat",
            "taskId": null, "taskTitle": null, "candidateId": null, "candidateAsin": null,
            "candidateTitle": null, "contextMissing": false,
            "createdAt": plain.created_at, "updatedAt": plain.updated_at,
        })
    );
    let (task, candidate) = (desk.task.clone(), desk.candidate.clone());
    let attached = desk.set(Some(&task), Some(&candidate)).unwrap();
    assert_eq!(
        json_of(&attached),
        json!({
            "id": plain.id, "title": "新对话", "provider": "deepseek", "model": "sample-chat",
            "taskId": task, "taskTitle": "关键词：sample one", "candidateId": candidate,
            "candidateAsin": "B0TEST0001", "candidateTitle": "SAMPLE 收纳盒",
            "contextMissing": false,
            "createdAt": plain.created_at, "updatedAt": plain.updated_at,
        })
    );

    let question = desk.ask("成本多少");
    assert_eq!(
        json_of(&question),
        json!({
            "id": question.id, "sessionId": plain.id, "role": "user", "content": "成本多少",
            "status": "complete", "provider": null, "model": null, "reportedModel": null,
            "inputTokens": null, "outputTokens": null, "citations": [], "tools": [],
            "createdAt": question.created_at,
        })
    );
    let calls = vec![
        call("data_query", None),
        call("cost_estimate", Some("scope_denied")),
    ];
    let reply = desk
        .answer(false, "到岸 12.50 美元", trail(calls))
        .unwrap()
        .unwrap();
    let citation = json!({
        "start": 3, "end": 8, "text": "12.50", "state": "sourced",
        "source": { "kind": "evidence", "id": "e1" }, "tool": "data_query",
        "at": "2026-12-31T08:00:00.000Z", "value": "12.50", "unit": "USD", "path": "price",
    });
    assert_eq!(
        json_of(&reply),
        json!({
            "id": reply.id, "sessionId": plain.id, "role": "assistant",
            "content": "到岸 12.50 美元", "status": "complete", "provider": "deepseek",
            "model": "sample-chat", "reportedModel": null, "inputTokens": null,
            "outputTokens": null, "citations": [citation],
            "tools": [
                { "tool": "data_query", "ok": true, "errorCode": null },
                { "tool": "cost_estimate", "ok": false, "errorCode": "scope_denied" },
            ],
            "createdAt": reply.created_at,
        })
    );

    let saved = desk.attach(&[question.id, reply.id]).unwrap();
    assert_eq!(
        json_of(&saved),
        json!({
            "id": saved.id, "taskId": task, "title": "成本多少", "version": 1,
            "updatedBy": "human:local", "updatedAt": saved.updated_at,
            "createdAt": saved.created_at,
            "messages": [
                { "role": "user", "content": "成本多少", "status": "complete", "provider": null,
                  "model": null, "createdAt": question.created_at, "citations": [] },
                { "role": "assistant", "content": "到岸 12.50 美元", "status": "complete",
                  "provider": "deepseek", "model": "sample-chat",
                  "createdAt": reply.created_at, "citations": [citation] },
            ],
        })
    );
    let error = desk.set(Some("missing"), None).unwrap_err();
    assert_eq!(
        json_of(&error),
        json!({ "code": "CONTEXT_NOT_FOUND", "message": error.message })
    );
}
