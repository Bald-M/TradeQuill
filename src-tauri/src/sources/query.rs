//! 数据源唯一的业务请求入口。调用方只提供白名单参数，不能指定 URL、凭据或计费数字。
use super::{
    budget::{self, Attempt},
    http_client, validate_key, ACCOUNT, HEADER, TEST_TIMEOUT,
};
use crate::{agents::store, ai::SecretStore};
use amazon_ops::tools::{Caller, SourceReply, SourceRequest, ToolError};
use chrono::Utc;
use http::{HeaderName, HeaderValue};
use rmcp::{
    model::{CallToolRequestParams, CallToolResult},
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport,
    },
    ServiceExt,
};
use rusqlite::Connection;
use serde_json::Value;
use std::{collections::HashMap, path::Path};
use tokio::{runtime::Handle, time::timeout};

type Result<T> = std::result::Result<T, ToolError>;
const NETWORK: &str = "卖家精灵连接失败，请检查授权和网络后重试。";
fn unavailable() -> ToolError {
    ToolError::new("source_unavailable", NETWORK)
}
fn invalid() -> ToolError {
    ToolError::new(
        "invalid_response",
        "卖家精灵返回格式异常，未写入证据。请核对用量。",
    )
}

struct Response {
    raw: String,
    units: u32,
    receipt: Option<Receipt>,
}

fn contains_key(v: &Value, key: &str) -> bool {
    match v {
        Value::String(s) => s.contains(key),
        Value::Array(values) => values.iter().any(|v| contains_key(v, key)),
        Value::Object(fields) => fields
            .iter()
            .any(|(k, v)| k.contains(key) || contains_key(v, key)),
        _ => false,
    }
}

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    charged_units: u32,
    remaining_units: Option<u32>,
}

/// v2 的回执可同时出现在 structuredContent 和单独的第二段文本。
/// 余额只显示在本机设置中，回执和请求编号都不交给 Agent 或写入证据。
fn billing(result: &CallToolResult) -> Result<Option<Receipt>> {
    let read =
        |v: &Value| -> Result<Receipt> { serde_json::from_value(v.clone()).map_err(|_| invalid()) };
    let structured = result
        .structured_content
        .as_ref()
        .and_then(|v| v.get("billing"))
        .map(read)
        .transpose()?;
    match result.content.as_slice() {
        [block] if result.is_error == Some(true) && structured.is_none() => {
            let text = &block.as_text().ok_or_else(invalid)?.text;
            if text.len() > 4096 {
                return Err(invalid());
            }
            let data: Value = serde_json::from_str(text).map_err(|_| invalid())?;
            data.get("billing").map(read).transpose()
        }
        [] | [_] => Ok(structured),
        [_, block] => {
            let text = &block.as_text().ok_or_else(invalid)?.text;
            if text.len() > 4096 {
                return Err(invalid());
            }
            let data: Value = serde_json::from_str(text).map_err(|_| invalid())?;
            if data.as_object().is_none_or(|fields| fields.len() != 1) {
                return Err(invalid());
            }
            let mut receipt = read(&data["billing"])?;
            if let Some(other) = structured {
                if receipt.charged_units != other.charged_units {
                    return Err(invalid());
                }
                receipt.remaining_units = receipt.remaining_units.or(other.remaining_units);
            }
            Ok(Some(receipt))
        }
        _ => Err(invalid()),
    }
}

fn parse(tool: &str, result: &CallToolResult, key: &str) -> Result<Response> {
    if result.is_error == Some(true) {
        return Err(ToolError::new(
            "source_rejected",
            "卖家精灵未完成此次查询，请核对参数、授权和账号余额。",
        ));
    }
    let receipt = billing(result)?;
    let raw = &result
        .content
        .first()
        .and_then(|part| part.as_text())
        .ok_or_else(invalid)?
        .text;
    if raw.len() > 1024 * 1024 || raw.contains(key) {
        return Err(invalid());
    }
    let data: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    if contains_key(&data, key) || data.get("billing").is_some() || data.get("error").is_some() {
        return Err(invalid());
    }
    let field = if tool == "asin_review_list" {
        "reviews"
    } else {
        "items"
    };
    let rows = data[field].as_array().ok_or_else(invalid)?;
    if rows.len() > 100 || rows.iter().any(|v| !v.is_object()) {
        return Err(invalid());
    }
    let units = if let Some(receipt) = receipt {
        receipt.charged_units
    } else if tool == "asin_review_list" {
        (rows.len() as u32).div_ceil(20)
    } else {
        u32::from(!rows.is_empty())
    };
    Ok(Response {
        raw: raw.clone(),
        units,
        receipt,
    })
}

pub(crate) struct Proxy<'a> {
    pub dir: &'a Path,
    pub caller: &'a Caller,
    pub token_hash: &'a str,
    pub job_revision: Option<i64>,
    pub store: &'a dyn SecretStore,
    pub endpoint: &'a str,
}

impl Proxy<'_> {
    /// 只从 blocking pool 调用。等待服务及排队期间两库均不持写事务。
    pub fn send(&self, db: &mut Connection, query: &SourceRequest) -> Result<SourceReply> {
        let mut local = store::open(self.dir)?;
        let attempt = Attempt {
            agent: &self.caller.id,
            token_hash: self.token_hash,
            job_revision: self.job_revision,
            query,
        };
        let revision = attempt
            .check(&local, Utc::now(), &query.check(db, self.caller)?)?
            .revision;
        let recheck = |db: &mut Connection| {
            attempt.recheck(&local, revision, Utc::now(), &query.check(db, self.caller)?)
        };
        if let Some(delay) = budget::wait_for_slot(&local, Utc::now())? {
            std::thread::sleep(delay);
            recheck(db)?;
        }
        let key = self
            .store
            .get(ACCOUNT)
            .map_err(|_| unavailable())?
            .ok_or_else(|| {
                ToolError::new(
                    "source_credential_missing",
                    "请先在「Agent 与数据源」保存卖家精灵授权。",
                )
            })?;
        validate_key(&key).map_err(|_| unavailable())?;
        if contains_key(&query.arguments, &key) {
            return Err(ToolError::new(
                "invalid_arguments",
                "请检查查询参数，不得包含授权信息。",
            ));
        }
        let mut value = HeaderValue::from_str(&key).map_err(|_| unavailable())?;
        value.set_sensitive(true);
        let headers = HashMap::from([(HeaderName::from_static(HEADER), value)]);
        let config = StreamableHttpClientTransportConfig::with_uri(self.endpoint)
            .custom_headers(headers)
            .reinit_on_expired_session(false);
        let transport = StreamableHttpClientTransport::with_client(
            http_client().map_err(|_| unavailable())?,
            config,
        );
        let rt = Handle::current();
        // 钥匙串可能弹窗等待，此间 Agent、联网授权和任务租约都可能已失效。
        recheck(db)?;
        let client = rt
            .block_on(async { timeout(TEST_TIMEOUT, ().serve(transport)).await })
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
        let args = query.arguments.as_object().ok_or_else(invalid)?.clone();
        let request = CallToolRequestParams::new(query.tool).with_arguments(args);
        let budget = query.check(db, self.caller)?;
        let reservation = attempt.reserve(&mut local, revision, Utc::now(), &budget)?;
        let reply = rt.block_on(async {
            let reply = timeout(TEST_TIMEOUT, client.call_tool(request)).await;
            let _ = timeout(std::time::Duration::from_secs(2), client.cancel()).await;
            reply
        });
        let Ok(Ok(result)) = reply else {
            reservation.finish(&mut local, None, false, None)?;
            return Err(ToolError::new(
                "charge_unknown",
                "未收到完整回执，已保留预算。请核实用量，不要重复发起请求。",
            ));
        };
        let response = match parse(query.tool, &result, &key) {
            Ok(response) => response,
            Err(error) => {
                // 正文不可用时，单独的有效回执仍然是实际消费的依据。
                let receipt = billing(&result).ok().flatten();
                let charged = receipt.map(|r| r.charged_units);
                reservation.finish(
                    &mut local,
                    charged,
                    receipt.is_some(),
                    receipt.and_then(|r| r.remaining_units),
                )?;
                if let Some(units) = charged {
                    query.record_rejected(db, self.caller, units)?;
                }
                return Err(error);
            }
        };
        reservation.finish(
            &mut local,
            Some(response.units),
            response.receipt.is_some(),
            response.receipt.and_then(|r| r.remaining_units),
        )?;
        Ok(SourceReply {
            raw: response.raw,
            units: response.units,
            device: reservation.device,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const KEY: &str = "sample-credential";
    fn response(data: Value) -> CallToolResult {
        CallToolResult::structured(data)
    }
    #[test]
    fn replay_standard_reviews_rounds_by_twenty_or_uses_separate_receipt() {
        for (count, expected) in [(0, 0), (1, 1), (20, 1), (21, 2), (100, 5)] {
            let review = json!({"asin":"B0TEST0001","content":"test","country":"United States"});
            let data = json!({"allStarsDone":true,"reviews":vec![review;count],"totalReviewCount":190,"totalReviewsAllStars":190,"translated":false});
            let result = parse("asin_review_list", &response(data.clone()), KEY).unwrap();
            assert_eq!(result.units, expected);
            assert!(result.receipt.is_none());
            let mut receipt = response(data);
            receipt.structured_content.as_mut().unwrap()["billing"] =
                json!({"chargedUnits":0,"remainingUnits":20,"requestId":"private"});
            let result = parse("asin_review_list", &receipt, KEY).unwrap();
            assert!(result.receipt.is_some());
            assert_eq!(result.units, 0);
            assert!(!result.raw.contains("private"));
        }
    }
    #[test]
    fn replay_does_not_store_account_metadata_errors_or_escaped_secrets() {
        for data in [
            json!({"items":[{"title":KEY}]}),
            json!({"items":[],"billing":{"chargedUnits":0}}),
            json!({"error":"rejected"}),
            json!({"items":[null]}),
        ] {
            assert!(parse("asin_list", &response(data), KEY).is_err());
        }
        let mut result = response(json!({"items":[]}));
        result.content[0] =
            rmcp::model::ContentBlock::text(r#"{"items":[{"title":"sample-\u0063redential"}]}"#);
        assert!(parse("asin_list", &result, KEY).is_err());
        let mut result = response(json!({"items":[]}));
        result.is_error = Some(true);
        assert!(parse("asin_list", &result, KEY).is_err());
    }

    #[test]
    fn seller_returns_billing_as_a_second_text_block_outside_the_business_json() {
        let data = json!({"dataMode":"NEAR_30_DAYS","dataMonth":null,"items":[{"asin":"B0TEST0001"}],"page":{"cursor":0,"size":100}});
        let mut reply = response(data.clone());
        let bill = json!({"chargedUnits":0,"remainingUnits":22,"requestId":"fixture-only"});
        reply.structured_content.as_mut().unwrap()["billing"] = bill.clone();
        reply.content.push(rmcp::model::ContentBlock::text(
            json!({"billing":bill}).to_string(),
        ));
        let accepted = parse("asin_list", &reply, KEY).unwrap();
        assert_eq!(accepted.raw, data.to_string());
        assert_eq!(accepted.units, 0);
        assert!(accepted.receipt.is_some());
        reply.structured_content = None;
        let accepted = parse("asin_list", &reply, KEY).unwrap();
        assert_eq!(accepted.units, 0);
        assert!(accepted.receipt.is_some());
        reply.content[1] = rmcp::model::ContentBlock::text(r#"{"items":[]}"#);
        assert!(parse("asin_list", &reply, KEY).is_err());
    }
}
