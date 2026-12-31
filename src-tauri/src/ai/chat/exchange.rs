//! 一次发送或重新生成：检查附带的资料，保存提问，请求模型，保存回复（#70）。
//! 没有附带资料的是普通对话，不提供工具，也不核对数字。

use super::{context::access, *};
use crate::ai::agent::{self, host::ScopedHost, provenance::Citation};
use serde_json::json;

/// 会话附带的资料，回复由模型经平台工具取数后写成。
pub struct Material {
    host: ScopedHost,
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
                citations: citations.iter().map(|citation| json!(citation)).collect(),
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
    choice: ModelChoice,
    on_event: impl FnMut(Event),
) -> Result<SendResult, Error> {
    let data_dir = dir.clone();
    // 占用请求槽之后才执行，期间停止、改设置或替换数据都能拦下这次发送。
    let prepare = async move {
        // 资料已经不能用时，不必读取密钥。
        access(data_dir.clone(), move |dir, db| {
            context::ready(dir, db, session_id).map(drop)
        })
        .await?;
        let (dir, planned) = (data_dir.clone(), choice.clone());
        let plan = tauri::async_runtime::spawn_blocking(move || plan(&dir, planned))
            .await
            .map_err(|_| failed("服务设置任务未完成，请重试。"))?
            .map_err(failed)?;
        let (turns, material, target) = access(data_dir, move |dir, db| {
            // 读取密钥期间资料可能被更换或删除，以保存提问时的为准。
            let session = context::ready(dir, db, session_id)?;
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
            let (turns, target) = history(db, session_id, regenerate).map_err(failed)?;
            let material = match host {
                Some(host) => Some(Material {
                    host,
                    earlier: checked(db, &target).map_err(failed)?,
                }),
                None => None,
            };
            Ok((turns, material, target))
        })
        .await?;
        Ok((plan, turns, material, target))
    };
    let (outcome, target) = run(runtime, prepare, on_event).await?;
    access(dir, move |dir, db| {
        save_reply(dir, db, target, outcome).map_err(failed)
    })
    .await
}

/// 会话里保存过的数字核对结果。
fn checked(connection: &Connection, target: &Target) -> Result<Vec<Citation>, String> {
    let mut messages = messages(connection, target.session_id)?;
    messages.retain(|message| Some(message.id) != target.replace);
    let citations = messages.into_iter().flat_map(|message| message.citations);
    // 认不出的记录只是不能再作为出处。
    let citations = citations.filter_map(|citation| serde_json::from_value(citation).ok());
    Ok(citations.collect())
}
