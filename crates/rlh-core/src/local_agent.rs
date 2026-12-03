//! 本地 agent 用的模型：用户自带的 OpenAI 兼容模型（BYOK），没配置时用 Radeon Arena 在线模型。
//!
//! 本地 agent 只负责对话和判断该调用 A2A 的哪个动作；部署知识、方案和排障都来自 A2A，
//! 本地服务用用户原话调用 A2A（模型改写不了），命令要用户在界面上确认方案后才执行。

use crate::plan::Plan;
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
    pub model: String,
    #[serde(skip)]
    pub key: String,
}

/// 当前生效的模型。
pub fn target(plan: &Plan) -> Result<Target> {
    if let Some(b) = Settings::load().agent_llm.filter(|b| !b.base_url.trim().is_empty() && !b.model.trim().is_empty()) {
        return Ok(Target { source: "byok", base_url: b.base_url.trim().trim_end_matches('/').into(), model: b.model.trim().into(), key: b.api_key });
    }
    let spec = plan.cloud.as_ref().context("方案里没有在线模型配置")?;
    let (key, _) = crate::cloud::load_key().context("还没有登录 Radeon Arena")?;
    Ok(Target { source: "arena", base_url: spec.base_url.clone(), model: spec.assistant_model.clone(), key })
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

/// 调一次 chat/completions（可带工具），返回 assistant 消息。
pub async fn complete(t: &Target, messages: &[Value], tools: Option<&Value>, tool_choice: Option<&str>, max_tokens: u32) -> Result<Value> {
    complete_with(t, messages, tools, tool_choice, max_tokens, false).await
}

/// 同 `complete`；`think` 为真时让 Radeon Arena 的模型先思考（执行方案时的判断用，不赶时间）。
pub async fn complete_with(t: &Target, messages: &[Value], tools: Option<&Value>, tool_choice: Option<&str>, max_tokens: u32, think: bool) -> Result<Value> {
    let mut body = json!({"model": t.model, "messages": messages, "max_tokens": max_tokens, "temperature": 0.2, "stream": false});
    if let Some(tools) = tools {
        body["tools"] = tools.clone();
        if let Some(c) = tool_choice {
            body["tool_choice"] = json!(c);
        }
    }
    if t.source == "arena" && !think {
        // Radeon Arena 的模型默认会先思考，本地 agent 只做路由和简短回复，关掉
        body["chat_template_kwargs"] = json!({"enable_thinking": false});
    }
    let mut req = client_for(&t.base_url, Duration::from_secs(if think { 300 } else { 120 }))?.post(format!("{}/chat/completions", t.base_url)).json(&body);
    if !t.key.is_empty() {
        req = req.bearer_auth(&t.key);
    }
    let r = req.send().await.with_context(|| format!("连不上本地 agent 模型 {}", t.base_url))?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        let msg = v["error"]["message"].as_str().or(v["error"].as_str()).unwrap_or("").chars().take(300).collect::<String>();
        bail!("本地 agent 模型返回 HTTP {status}：{msg}");
    }
    let m = v["choices"][0]["message"].clone();
    if m.is_null() {
        bail!("本地 agent 模型返回格式不对");
    }
    Ok(m)
}

/// 测试一个模型配置：列模型（不一定支持），再发一句话。返回 `{ok, models?, reply?, seconds}`。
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
    let m = complete(t, &[json!({"role": "user", "content": "Reply with: ok"})], None, None, 200).await?;
    let reply = m["content"].as_str().filter(|x| !x.trim().is_empty()).or(m["reasoning_content"].as_str()).unwrap_or_default().trim().chars().take(80).collect::<String>();
    Ok(json!({"ok": true, "models": models, "reply": reply, "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0}))
}
