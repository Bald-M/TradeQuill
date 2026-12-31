//! 会话附带资料与附到任务的 IPC（#70）。失败时返回 `{code, message}`，文字可以直接显示。

use crate::{
    ai::chat::{context, Session},
    amazon_ops_commands, app_data_dir, storage, ChatRuntime,
};
pub(crate) use amazon_ops::conversations::Error;
use amazon_ops::{
    conversations::{self, TaskConversation},
    Actor,
};
use std::path::Path;
use tauri::Manager;

type Response<T> = Result<T, Error>;

fn unavailable() -> Error {
    Error::new(
        "CHAT_UNAVAILABLE",
        "无法访问本地对话数据，请重试。仍然失败时请重启应用。",
    )
}

async fn task<T: Send + 'static>(
    app: &tauri::AppHandle,
    operation: impl FnOnce(&Path, &mut rusqlite::Connection) -> Response<T> + Send + 'static,
) -> Response<T> {
    let dir = app_data_dir(app).map_err(|_| unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        // 正在备份、恢复或需要重启时，原因可以直接告诉用户。
        let _access =
            storage::shared_access().map_err(|reason| Error::new("CHAT_UNAVAILABLE", reason))?;
        let mut db = storage::open(dir.clone()).map_err(|_| unavailable())?;
        operation(&dir, &mut db)
    })
    .await
    .map_err(|_| unavailable())?
}

fn check_id(id: &str) -> Response<()> {
    amazon_ops_commands::check_id(id).map_err(|error| Error::new(error.code, error.message))
}

fn check_attach(task_id: &str, confirmed: bool) -> Response<()> {
    check_id(task_id)?;
    if !confirmed {
        return Err(Error::new(
            "ATTACH_NOT_CONFIRMED",
            "请在预览里确认要附上的内容。",
        ));
    }
    Ok(())
}

/// 发送前确认会话附带的资料仍然可用，不可用时不保存也不发送。
pub(crate) async fn check_context(app: &tauri::AppHandle, session_id: i64) -> Response<()> {
    task(app, move |dir, db| {
        context::ready(dir, db, session_id).map(drop)
    })
    .await
}

#[tauri::command]
pub(crate) async fn set_chat_context(
    app: tauri::AppHandle,
    session_id: i64,
    task_id: Option<String>,
    candidate_id: Option<String>,
) -> Response<Session> {
    for id in [&task_id, &candidate_id].into_iter().flatten() {
        check_id(id)?;
    }
    let handle = app.clone();
    task(&app, move |dir, db| {
        let runtime = handle.state::<ChatRuntime>();
        let (task_id, candidate_id) = (task_id.as_deref(), candidate_id.as_deref());
        context::set(&runtime.0, dir, db, session_id, task_id, candidate_id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn attach_chat(
    app: tauri::AppHandle,
    session_id: i64,
    task_id: String,
    message_ids: Vec<i64>,
    confirmed: bool,
) -> Response<TaskConversation> {
    check_attach(&task_id, confirmed)?;
    task(&app, move |_, db| {
        context::attach(db, session_id, &task_id, &message_ids)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_task_conversations(
    app: tauri::AppHandle,
    task_id: String,
) -> Response<Vec<TaskConversation>> {
    check_id(&task_id)?;
    task(&app, move |_, db| conversations::list(db, &task_id)).await
}

#[tauri::command]
pub(crate) async fn detach_task_conversation(
    app: tauri::AppHandle,
    id: String,
    version: i64,
) -> Response<()> {
    check_id(&id)?;
    task(&app, move |_, db| {
        conversations::detach(db, &Actor::local_human(), &id, version)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attaching_needs_a_valid_task_and_an_explicit_confirmation() {
        let id = "019b7000-0000-7000-8000-000000000001";
        check_attach(id, true).unwrap();
        assert_eq!(
            check_attach(id, false).unwrap_err().code,
            "ATTACH_NOT_CONFIRMED"
        );
        for id in ["", "1", "关键词", "{019b7000-0000-7000-8000-000000000001}"] {
            assert_eq!(
                check_attach(id, true).unwrap_err().code,
                "OPS_INVALID_ID",
                "{id}"
            );
        }
    }
}
