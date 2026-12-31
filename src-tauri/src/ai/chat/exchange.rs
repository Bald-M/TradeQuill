//! 一次发送或重新生成：检查附带的资料，保存提问，请求模型，保存回复（#70）。
//! 没有附带资料的是普通对话，不提供工具，也不核对数字。

use super::{context::access, *};
use crate::ai::agent::{self, host::ScopedHost, provenance::Citation};
use crate::storage::Workspace;
use serde_json::json;

/// 界面上已展示的模型和资料范围。后台不能静默使用用户没看到的另一份资料。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReplyChoice {
    #[serde(flatten)]
    pub model: ModelChoice,
    pub task_id: Option<String>,
    pub candidate_id: Option<String>,
}

impl ReplyChoice {
    fn check(&self, dir: &Path, db: &Connection, session_id: i64) -> Result<Session, Error> {
        let session = context::ready(dir, db, session_id)?;
        if self.task_id != session.task_id || self.candidate_id != session.candidate_id {
            return Err(Error::new(
                "CHAT_CONTEXT_CHANGED",
                "会话附带的资料已变化，本次没有发送。请核对资料后再试。",
            ));
        }
        Ok(session)
    }
}

fn check_workspace(dir: &Path, workspace: Workspace) -> Result<std::fs::File, Error> {
    let (current, guard) = Workspace::read(dir).map_err(failed)?;
    if workspace == current {
        return Ok(guard);
    }
    Err(Error::new(
        "CHAT_WORKSPACE_CHANGED",
        "本地数据已被替换，本次请求已停止。请重新打开会话。",
    ))
}

/// 会话附带的资料，回复由模型经平台工具取数后写成。
pub struct Material {
    host: ScopedHost,
    /// 只保存在本机的出处记录中，供以后核对复述的数字。
    scope: serde_json::Value,
    /// 同一会话之前的回复里核对过的数字，被替换的那条不算。
    earlier: Vec<Citation>,
}

impl Material {
    pub(super) async fn reply(
        self,
        plan: &TestPlan,
        turns: &[Turn],
        cancelled: &mut oneshot::Receiver<()>,
        on_event: &mut impl FnMut(Event),
    ) -> Outcome {
        let answer = agent::reply(plan, turns, &self.host, cancelled, on_event).await;
        let citations = answer.citations(self.earlier, turns);
        let tools = answer.tools.into_iter().map(|run| ToolCall {
            tool: run.tool,
            ok: run.error_code.is_none(),
            error_code: run.error_code.map(Into::into),
            called_at: run.called_at,
        });
        Outcome {
            reply: answer.reply,
            error: answer.error,
            requests: answer.requests,
            trail: Trail {
                citations: citations
                    .iter()
                    .map(|citation| {
                        let mut item = json!(citation);
                        if citation.source.is_some() {
                            item["scope"] = self.scope.clone();
                        }
                        item
                    })
                    .collect(),
                tools: tools.collect(),
            },
        }
    }
}

/// 发送 `content`，没有内容时重新生成最后一条回复。返回错误表示提问没有保存，也没有发送，
/// 只有最后写入回复失败例外。提问保存后，出错和停止的原因随结果返回，已收到的正文照样保存。
pub async fn respond(
    runtime: &AiRuntime,
    dir: PathBuf,
    plan: impl FnOnce(&Path, ModelChoice) -> Result<TestPlan, String> + Send + 'static,
    session_id: i64,
    content: Option<String>,
    choice: ReplyChoice,
    on_event: impl FnMut(Event),
) -> Result<SendResult, Error> {
    let data_dir = dir.clone();
    // 占用请求槽之后才执行，期间停止、改设置或替换数据都能拦下这次发送。
    let prepare = async move {
        // 资料已经不能用时，不必读取密钥。
        let shown = choice.clone();
        let workspace = access(data_dir.clone(), move |dir, db| {
            let (workspace, _guard) = Workspace::read(dir).map_err(failed)?;
            shown.check(dir, db, session_id)?;
            Ok(workspace)
        })
        .await?;
        let (dir, planned) = (data_dir.clone(), choice.model.clone());
        let plan = tauri::async_runtime::spawn_blocking(move || plan(&dir, planned))
            .await
            .map_err(|_| failed("服务设置任务未完成，请重试。"))?
            .map_err(failed)?;
        let (turns, material, target) = access(data_dir, move |dir, db| {
            // 等待密钥期间可能已换库，或在另一个窗口改动了附带的资料。
            let _guard = check_workspace(dir, workspace)?;
            let session = choice.check(dir, db, session_id)?;
            let choice = choice.model;
            let scope = json!({ "taskId": session.task_id, "candidateId": session.candidate_id });
            let candidate = session.candidate_id.as_deref();
            let host = session
                .task_id
                .map(|task| ScopedHost::open(dir, &task, candidate))
                .transpose()?;
            let regenerate = content.is_none();
            match content {
                Some(content) => add_user_message(db, session_id, &content, &choice).map(drop),
                None => set_session_model(db, session_id, choice).map(drop),
            }
            .map_err(failed)?;
            let (turns, mut target) = history(db, session_id, regenerate).map_err(failed)?;
            let material = host.map(|host| Material {
                host,
                earlier: checked(std::mem::take(&mut target.earlier), &scope),
                scope,
            });
            Ok((turns, material, target))
        })
        .await?;
        Ok((plan, turns, material, (target, workspace)))
    };
    let (outcome, (target, workspace)) = run(runtime, prepare, on_event).await?;
    access(dir, move |dir, db| {
        let _guard = check_workspace(dir, workspace)?;
        save_reply(dir, db, target, outcome).map_err(failed)
    })
    .await
}

/// 只复用仍在资料范围内的数字。附带整个任务时包含它的候选，反过来不成立。
/// 没有范围记录的旧出处保留显示，不再拿来核对新回复。
fn checked(earlier: Vec<serde_json::Value>, scope: &serde_json::Value) -> Vec<Citation> {
    earlier
        .into_iter()
        .filter(|item| {
            let original = &item["scope"];
            original["taskId"] == scope["taskId"]
                && (scope["candidateId"].is_null()
                    || original["candidateId"] == scope["candidateId"])
        })
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect()
}
