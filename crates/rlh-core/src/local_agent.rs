//! 本地 agent 用的模型：用户自带的 OpenAI 兼容模型（BYOK），没配置时用 Radeon Arena 在线模型。
//!
//! 本地 agent 只负责对话和判断该调用 A2A 的哪个动作；部署知识、方案和排障都来自 A2A，
//! 本地服务用用户原话调用 A2A（模型改写不了），命令要用户在界面上确认方案后才执行。
//!
//! Radeon Arena 在线模型用哪一个，由它的模型列表决定（`cloud::models`），本程序不写死模型名。

use crate::plan::{CloudSpec, Plan};
use crate::settings::Settings;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    /// `byok`：用户自带；`arena`：Radeon Arena 在线模型
    pub source: &'static str,
    pub base_url: String,
    /// 模型名。`arena` 时可能为空：列表还没读到、用户也没选过，请求里不带模型名，由 Radeon Arena 用它的默认模型
    pub model: String,
    #[serde(skip)]
    pub key: String,
    /// `arena`：用户在设置里选的在线模型（没选过为空）。列表变了要重新决定用哪个模型时用
    #[serde(skip)]
    pub choice: String,
}

impl Target {
    /// 用户自带的模型（BYOK）。
    pub fn byok(base_url: String, model: String, key: String) -> Self {
        Target { source: "byok", base_url, model, key, choice: String::new() }
    }

    /// Radeon Arena 在线模型。`models` 是它的列表（还没读到为 `None`），`choice` 是用户选的；用哪个见 `cloud::pick`。
    pub fn arena(spec: &CloudSpec, key: String, models: Option<&[String]>, choice: &str) -> Self {
        Target { source: "arena", base_url: spec.base_url.clone(), model: crate::cloud::pick(models, choice), key, choice: choice.trim().to_string() }
    }
}

fn own_model(s: &Settings) -> Option<Target> {
    let b = s.agent_llm.as_ref().filter(|b| !b.base_url.trim().is_empty() && !b.model.trim().is_empty())?;
    Some(Target::byok(b.base_url.trim().trim_end_matches('/').into(), b.model.trim().into(), b.api_key.clone()))
}

fn arena_parts(plan: &Plan) -> Result<(&CloudSpec, String)> {
    let spec = plan.cloud.as_ref().context("方案里没有在线模型配置")?;
    let (key, _) = crate::cloud::load_key().context("还没有登录 Radeon Arena")?;
    Ok((spec, key))
}

/// 当前生效的模型。用 Radeon Arena 在线模型时，模型名取自它的列表：十分钟内读过就不重读；
/// 列表读不到不算失败（按用户选过的模型，或让 Radeon Arena 用它的默认模型）。
pub async fn target(plan: &Plan) -> Result<Target> {
    let s = Settings::load();
    if let Some(t) = own_model(&s) {
        return Ok(t);
    }
    let (spec, key) = arena_parts(plan)?;
    let models = crate::cloud::models(spec, &key, crate::cloud::MODELS_FRESH).await.ok();
    Ok(Target::arena(spec, key, models.as_deref(), &s.arena_model))
}

/// 同 [`target`]，但不联网：只用上次读到的列表（设置页显示用）。
pub fn target_known(plan: &Plan) -> Result<Target> {
    let s = Settings::load();
    if let Some(t) = own_model(&s) {
        return Ok(t);
    }
    let (spec, key) = arena_parts(plan)?;
    Ok(Target::arena(spec, key, crate::cloud::known_models(&spec.base_url).as_deref(), &s.arena_model))
}

fn http(timeout: Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("RadeonLocalHelper/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .build()?)
}

/// 本机地址（127.0.0.1、localhost）不走系统代理。
fn client_for(base_url: &str, timeout: Duration) -> Result<reqwest::Client> {
    let local = base_url.contains("://127.0.0.1") || base_url.contains("://localhost") || base_url.contains("://[::1]");
    if local {
        return Ok(reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).timeout(timeout).build()?);
    }
    http(timeout)
}

/// 发一次 chat/completions，返回状态码和响应体。`model` 为空时不带模型名。
async fn post(t: &Target, model: &str, body: &Value) -> Result<(reqwest::StatusCode, Value)> {
    let mut body = body.clone();
    if !model.is_empty() {
        body["model"] = json!(model);
    }
    let mut req = client_for(&t.base_url, Duration::from_secs(120))?.post(format!("{}/chat/completions", t.base_url)).json(&body);
    if !t.key.is_empty() {
        req = req.bearer_auth(&t.key);
    }
    let r = req.send().await.with_context(|| format!("连不上本地 agent 模型 {}", t.base_url))?;
    let status = r.status();
    Ok((status, r.json().await.unwrap_or_default()))
}

/// 调一次 chat/completions（可带工具），返回 assistant 消息和实际回答的模型名（不知道时为空）。
///
/// 用 Radeon Arena 在线模型时，如果它回复这个模型已不在列表里（列表在网站上改过了），就重读列表，
/// 换成现在该用的模型再试一次。
pub async fn complete(t: &Target, messages: &[Value], tools: Option<&Value>, tool_choice: Option<&str>, max_tokens: u32) -> Result<(Value, String)> {
    let mut body = json!({"messages": messages, "max_tokens": max_tokens, "temperature": 0.2, "stream": false});
    if let Some(tools) = tools {
        body["tools"] = tools.clone();
        if let Some(c) = tool_choice {
            body["tool_choice"] = json!(c);
        }
    }
    if t.source == "arena" {
        // Radeon Arena 的模型默认会先思考，本地 agent 只做路由和简短回复，关掉
        body["chat_template_kwargs"] = json!({"enable_thinking": false});
    }
    let mut sent = t.model.clone();
    let (mut status, mut v) = post(t, &sent, &body).await?;
    if t.source == "arena" && status == reqwest::StatusCode::NOT_FOUND && v["error"]["code"] == "model_not_found" {
        // 列表读不到时 pick 给出的还是用户选的那个（或空）：和刚才发的一样就不再试
        let models = crate::cloud::models_at(&t.base_url, "Radeon Arena", &t.key, Duration::ZERO).await.ok();
        let model = crate::cloud::pick(models.as_deref(), &t.choice);
        if model != sent {
            (status, v) = post(t, &model, &body).await?;
            sent = model;
        }
    }
    if !status.is_success() {
        let msg = v["error"]["message"].as_str().or(v["error"].as_str()).unwrap_or("").chars().take(300).collect::<String>();
        bail!("本地 agent 模型返回 HTTP {status}：{msg}");
    }
    let m = v["choices"][0]["message"].clone();
    if m.is_null() {
        bail!("本地 agent 模型返回格式不对");
    }
    // 没点名时（列表还没读到），以回复里写的模型名为准
    if sent.is_empty() {
        sent = v["model"].as_str().unwrap_or_default().to_string();
    }
    Ok((m, sent))
}

/// 测试一个模型配置：列模型（不一定支持），再发一句话。返回 `{ok, models?, model, reply?, seconds}`，
/// `model` 是实际回答的模型。
pub async fn test(t: &Target) -> Result<Value> {
    let started = std::time::Instant::now();
    let mut models = Value::Null;
    let mut req = client_for(&t.base_url, Duration::from_secs(20))?.get(format!("{}/models", t.base_url));
    if !t.key.is_empty() {
        req = req.bearer_auth(&t.key);
    }
    if let Ok(r) = req.send().await {
        if r.status().is_success() {
            if let Ok(v) = r.json::<Value>().await {
                models = json!(v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str()).take(50).collect::<Vec<_>>()).unwrap_or_default());
            }
        }
    }
    // 会先思考的模型可能把少量 token 用在思考上，正文为空也算连通
    let (m, model) = complete(t, &[json!({"role": "user", "content": "Reply with: ok"})], None, None, 200).await?;
    let reply = m["content"].as_str().filter(|x| !x.trim().is_empty()).or(m["reasoning_content"].as_str()).unwrap_or_default().trim().chars().take(80).collect::<String>();
    Ok(json!({"ok": true, "models": models, "model": model, "reply": reply, "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::fake::{list, serve};

    const REPLY: &str = r#"{"model":"served","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
    const GONE: &str = r#"{"error":{"message":"Model not available. Available: c, a.","type":"model_not_found","code":"model_not_found"}}"#;

    fn arena(base_url: &str, model: &str, choice: &str) -> Target {
        Target { source: "arena", base_url: base_url.into(), model: model.into(), key: "key".into(), choice: choice.into() }
    }

    fn user() -> Vec<Value> {
        vec![json!({"role": "user", "content": "hi"})]
    }

    #[tokio::test]
    async fn a_model_taken_off_the_list_is_replaced_and_the_request_sent_again() {
        // 用户选过 b；网站把列表改成了 c、a
        let web = serve(vec![(404, GONE.into()), (200, list(&["c", "a"])), (200, REPLY.into())]);
        let (m, answered) = complete(&arena(&web.base_url, "b", "b"), &user(), None, None, 50).await.unwrap();
        assert_eq!(m["content"], "ok");
        assert_eq!(web.lines(), vec!["POST /v1/chat/completions HTTP/1.1", "GET /v1/models HTTP/1.1", "POST /v1/chat/completions HTTP/1.1"]);
        assert_eq!(web.body(0)["model"], "b");
        // 选的已不在列表里：换成列表的第一个，界面上显示的也是它
        assert_eq!(web.body(2)["model"], "c");
        assert_eq!(answered, "c");
        assert_eq!(web.body(2)["messages"], web.body(0)["messages"]);
        assert_eq!(crate::cloud::known_models(&web.base_url), Some(vec!["c".to_string(), "a".to_string()]));
    }

    #[tokio::test]
    async fn the_request_is_not_repeated_when_nothing_else_can_be_used() {
        // 列表读不到：能用的还是选过的那个，和刚才发的一样，不再试
        let web = serve(vec![(404, GONE.into()), (500, "{}".into())]);
        let e = complete(&arena(&web.base_url, "b", "b"), &user(), None, None, 50).await.unwrap_err().to_string();
        assert!(e.contains("404") && e.contains("Model not available"), "{e}");
        assert_eq!(web.lines().len(), 2);
        // 自带模型：照原样报错，不读列表
        let own = serve(vec![(404, GONE.into())]);
        let t = Target::byok(own.base_url.clone(), "b".into(), String::new());
        assert!(complete(&t, &user(), None, None, 50).await.is_err());
        assert_eq!(own.lines(), vec!["POST /v1/chat/completions HTTP/1.1"]);
    }

    #[tokio::test]
    async fn no_model_is_named_before_the_list_is_known() {
        let web = serve(vec![(200, REPLY.into())]);
        let (_, answered) = complete(&arena(&web.base_url, "", ""), &user(), None, None, 50).await.unwrap();
        let sent = web.body(0);
        assert!(sent.get("model").is_none(), "{sent}");
        assert_eq!(sent["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(sent["max_tokens"], 50);
        // 没点名：显示的模型名取回复里写的
        assert_eq!(answered, "served");
    }
}
