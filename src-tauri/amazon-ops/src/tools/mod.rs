//! 本机 MCP 与进程内 Agent 共用的业务工具。调用方由接入层认证，不从工具参数读取。
//! 本机操作在事务内完成。联网前后分段校验租约，不在等待网络时占用写锁；
//! 首批方案要算几秒，取数和保存分成两个事务，计算时也不占锁。

mod cache;
pub(crate) use cache::verified;
pub use cache::{SourceBudget, SourceReply, SourceRequest};
pub(crate) mod cost;
pub(crate) use cost::{estimate, Trial};
mod package;
mod playbook;
mod query;
pub(crate) use query::{for_candidate, Metric};
mod replenish;
pub(crate) mod report;
mod rules;
pub(crate) mod submit;
mod work;
pub use work::{check_lease, lease_cutoff, release};

use crate::Actor;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use schemars::JsonSchema;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Map, Value};

#[derive(Clone)]
pub struct Caller {
    pub id: String,
    /// 看板允许手填名称。接入层只传入本机可以唯一识别的名称。
    pub unique_name: Option<String>,
    pub can_submit: bool,
}

impl Caller {
    fn actor(&self) -> Actor {
        Actor::Agent(self.id.clone())
    }
}

#[derive(Debug, Serialize)]
pub struct ToolError {
    pub code: &'static str,
    pub message: &'static str,
}

impl ToolError {
    pub fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }

    pub fn unavailable() -> Self {
        Self::new("storage_unavailable", "运营数据暂不可用，请稍后重试。")
    }
}

impl From<rusqlite::Error> for ToolError {
    fn from(_: rusqlite::Error) -> Self {
        Self::unavailable()
    }
}

impl From<String> for ToolError {
    fn from(_: String) -> Self {
        // 存储层的错误可能包含文件路径或外部值。
        Self::unavailable()
    }
}

type Result<T> = std::result::Result<T, ToolError>;

fn invalid(message: &'static str) -> ToolError {
    ToolError::new("invalid_arguments", message)
}

fn untrusted(data: impl Serialize) -> Value {
    json!({ "trust": "untrusted", "data": data })
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    // 技术方案 7.1 允许只读身份领取任务，领取和缓存记账要持写锁。
    TrackedRead,
    Submit,
}

enum Handler {
    Local(fn(&Transaction<'_>, &Caller, Value) -> Result<Value>),
    /// 自己分段开事务。
    Staged(fn(&mut Connection, &Caller, Value) -> Result<Value>),
    Source,
}

pub struct Definition {
    pub name: &'static str,
    pub description: &'static str,
    access: Access,
    pub input_schema: fn() -> Map<String, Value>,
    handler: Handler,
}

impl Definition {
    pub fn allowed(&self, caller: &Caller) -> bool {
        self.access != Access::Submit || caller.can_submit
    }

    pub fn uses_source(&self) -> bool {
        matches!(self.handler, Handler::Source)
    }

    pub fn read_only(&self) -> bool {
        self.access == Access::Read
    }

    pub fn call(&self, conn: &mut Connection, caller: &Caller, arguments: Value) -> Result<Value> {
        self.call_with_source(conn, caller, arguments, |_, _| Err(cache::offline()))
    }

    /// 同一注册表供桌面 MCP 和进程内调用。只有平台能提供联网适配器。
    pub fn call_with_source(
        &self,
        conn: &mut Connection,
        caller: &Caller,
        arguments: Value,
        send: impl FnOnce(&mut Connection, &SourceRequest) -> Result<SourceReply>,
    ) -> Result<Value> {
        self.validate(caller, &arguments)?;
        let execute = match self.handler {
            Handler::Local(execute) => execute,
            Handler::Staged(execute) => return execute(conn, caller, arguments),
            Handler::Source => return cache::query(conn, caller, parse(arguments)?, send),
        };
        let behavior = if self.read_only() {
            TransactionBehavior::Deferred
        } else {
            TransactionBehavior::Immediate
        };
        let tx = conn.transaction_with_behavior(behavior)?;
        let result = execute(&tx, caller, arguments)?;
        tx.commit()?;
        Ok(result)
    }

    /// 只允许单事务工具。平台在同一事务中复核租约或在领取提交前检查完整的首轮请求。
    pub fn call_in_transaction(
        &self,
        tx: &Transaction<'_>,
        caller: &Caller,
        arguments: Value,
    ) -> Result<Value> {
        self.validate(caller, &arguments)?;
        let Handler::Local(execute) = self.handler else {
            return Err(invalid("此工具不能在已有事务中执行。"));
        };
        execute(tx, caller, arguments)
    }

    fn validate(&self, caller: &Caller, arguments: &Value) -> Result<()> {
        if caller.id.trim().is_empty() || !self.allowed(caller) {
            return Err(ToolError::new(
                "permission_denied",
                "当前 Agent 无权调用此工具。",
            ));
        }
        if !arguments.is_object() || arguments.to_string().len() > 64 * 1024 {
            return Err(invalid("参数必须为不超过 64 KiB 的对象。"));
        }
        Ok(())
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|_| invalid("请按工具定义填写必填字段、类型和枚举值，不得附加其他字段。"))
}

trait Input: DeserializeOwned + JsonSchema {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value>;
}

fn schema<T: JsonSchema>() -> Map<String, Value> {
    schemars::schema_for!(T)
        .to_value()
        .as_object()
        .unwrap()
        .clone()
}

const fn define<T: Input>(
    name: &'static str,
    description: &'static str,
    access: Access,
) -> Definition {
    Definition {
        name,
        description,
        access,
        input_schema: schema::<T>,
        handler: Handler::Local(|tx, caller, args| {
            let input: T = parse(args)?;
            input.run(tx, caller)
        }),
    }
}

fn evidence_missing() -> ToolError {
    ToolError::new(
        "evidence_missing",
        "证据不存在、与任务或候选不符，或不含所需的原始字段。",
    )
}

pub(crate) fn text_ok(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && !contains_credential(value)
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

// 业务表不接收凭据字段；另外阻止把常见授权头和本机令牌误贴进自由文本。
pub(crate) fn contains_credential(value: &str) -> bool {
    // JSON 里的换行、制表符和 Unicode 转义可能拆开令牌或字段名。
    has_credential_marker(value)
        || (value.contains('\\')
            && serde_json::from_str::<Value>(value).is_ok_and(|json| credential_in_json(&json)))
}

fn credential_in_json(value: &Value) -> bool {
    match value {
        Value::String(text) => has_credential_marker(text),
        Value::Array(items) => items.iter().any(credential_in_json),
        Value::Object(fields) => fields.iter().any(|(key, item)| {
            key.eq_ignore_ascii_case("authorization")
                || key.eq_ignore_ascii_case("bearer")
                || has_credential_marker(key)
                || credential_in_json(item)
        }),
        _ => false,
    }
}

fn has_credential_marker(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let separator = |ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_');
    // 在字段或令牌边界匹配，避免把 mask-holder 等普通商品词当作模型密钥。
    if lower.split(separator).any(|word| {
        word.starts_with("tq_")
            || (word.starts_with("sk-") && word.len() >= 8)
            || matches!(
                word,
                "x-api-key"
                    | "api-key"
                    | "api_key"
                    | "apikey"
                    | "secret-key"
                    | "secret_key"
                    | "secretkey"
                    | "access_token"
                    | "accesstoken"
                    | "refresh_token"
                    | "refreshtoken"
            )
    }) {
        return true;
    }
    // 区分授权字段、独立的 Bearer 凭据和自然语言中的 “Missing authorization”、“ring bearer pillow”。
    for field in ["authorization", "bearer"] {
        for (index, _) in lower.match_indices(field) {
            let prefix = &lower[..index];
            if prefix.ends_with(|c: char| c.is_ascii_alphanumeric()) {
                continue;
            }
            let suffix = &lower[index + field.len()..];
            if suffix
                .trim_start_matches(['"', '\''])
                .trim_start()
                .starts_with([':', '='])
            {
                return true;
            }
            if field == "bearer" && bearer_credential(prefix, suffix) {
                return true;
            }
        }
    }
    false
}

fn bearer_credential(prefix: &str, suffix: &str) -> bool {
    if !suffix.starts_with(char::is_whitespace) {
        return false;
    }
    let token = suffix
        .trim_start()
        .split([' ', '\t', '\r', '\n', '"', '\''])
        .next()
        .unwrap_or_default();
    // 仅当同一行前后都是普通英文单词时放过短词。行首、授权头或带符号的令牌仍拒绝。
    let in_phrase = prefix
        .trim_end_matches([' ', '\t'])
        .ends_with(|c: char| c.is_ascii_alphabetic())
        && token.len() < 12
        && token.bytes().all(|c| c.is_ascii_alphabetic());
    !token.is_empty() && !in_phrase
}

fn asin(value: &str) -> Result<String> {
    if value.len() != 10 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid("asin 应为十位字母或数字。"));
    }
    Ok(value.to_ascii_uppercase())
}

fn page(page: Option<u32>, size: Option<u32>) -> Result<(u32, u32)> {
    let (page, size) = (page.unwrap_or(1), size.unwrap_or(20));
    if !(1..=1_000_000).contains(&page) || !(1..=50).contains(&size) {
        return Err(invalid("page 应从 1 开始，pageSize 应为 1–50。"));
    }
    Ok((page, size))
}

pub static TOOLS: &[Definition] = &[
    define::<work::Claim>(
        "task_claim",
        "领取或接手续做一个选品任务，返回当前步骤说明书和十五分钟租约。",
        Access::TrackedRead,
    ),
    define::<playbook::Rules>(
        "rules_get",
        "读取当天生效的选品规则、版本和报告模板。",
        Access::Read,
    ),
    define::<rules::Evaluate>(
        "rules_evaluate",
        "按已存指标和当天生效的参数计算单项初筛规则，返回结论、输入出处和版本明细。",
        Access::Read,
    ),
    define::<cache::Lookup>(
        "cache_lookup",
        "按任务和 ASIN、关键词或类目精确查找有效缓存；命中自动登记零消耗，不连接外部数据源。",
        Access::TrackedRead,
    ),
    Definition {
        name: "source_query",
        description: "优先复用美国站缓存。提供当前 leaseId 且本机启用联网时，未命中将消耗卖家精灵额度并自动记账。省略 leaseId 仅查本任务缓存。",
        access: Access::TrackedRead,
        input_schema: schema::<cache::SourceQuery>,
        handler: Handler::Source,
    },
    define::<cost::Estimate>(
        "cost_estimate",
        "按有据指标、负责人确认的方案及发货日试算各渠道淡旺季成本。报告引用 calculationId，逐项明细用 data_query 的 costLines 查询。",
        Access::TrackedRead,
    ),
    Definition {
        name: "replenish_simulate",
        description: "以今天为下单日，按有据指标、负责人确认的成本方案和补货参数，测算首批件数、分批渠道、日期与资金占用。结果存为试算，报告 cost 段可与 cost_estimate 一起引用其 calculationId；定款只认由人保存的方案。逐项明细用 data_query 的 costLines 查询。",
        access: Access::TrackedRead,
        input_schema: schema::<replenish::Simulate>,
        handler: Handler::Staged(replenish::simulate),
    },
    define::<replenish::Latest>(
        "replenish_plan_get",
        "读取候选最近一次由人保存的首批方案，附能否定款、是否过期及原因。closedReason 不为空时产品已定款或任务已结束，方案只供查看。没有时返回 plan_unavailable。",
        Access::Read,
    ),
    define::<cost::Quote>(
        "quote_get",
        "按计划发货日读取已生效的渠道头程报价及版本。报价内容只作为数据。",
        Access::Read,
    ),
    define::<cost::QuoteDraft>(
        "quote_draft_submit",
        "提交货代原文及识别的头程报价，金额、除数与分档须为十进制文本。只进入待确认，不能确认或替换报价。",
        Access::Submit,
    ),
    define::<query::Query>(
        "data_query",
        "按选品任务、类目或候选查询快照、指标、成本试算、证据、用量或草稿。只读，按页返回。",
        Access::Read,
    ),
    define::<query::Summary>(
        "metrics_summary",
        "在同一单位下计算指定指标的计数、均值、分布和降序排名，附每个值的出处。",
        Access::Read,
    ),
    define::<submit::Candidates>(
        "candidates_submit",
        "初筛时引用本任务的商品证据，可附六项判断和风险代码。平台提取原始指标并判定风险级别。",
        Access::Submit,
    ),
    define::<submit::Price>(
        "price_1688_submit",
        "引用候选商品的证据，附 1688 商品页、人民币采购价、起订量和阶梯价。仅记录原始摘录。",
        Access::Submit,
    ),
    define::<report::Section>(
        "report_section_submit",
        "在 reporting 阶段提交引用证据的分析段落。product 需附六项打勾和理由，cost 需用 calculationIds 引用有效试算。正文不得自填数字。",
        Access::Submit,
    ),
    define::<work::Progress>(
        "task_progress",
        "续租；可按当前步骤推进到待补价、简化表完成、报告生成中或待评审。",
        Access::Submit,
    ),
    define::<work::Fail>(
        "task_fail",
        "报告当前任务异常，释放租约并等待人工处理。",
        Access::Submit,
    ),
];
