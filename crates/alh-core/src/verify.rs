//! 部署后的验收：等服务就绪，并做一次真实推理。

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyResult {
    pub reply: String,
    pub completion_tokens: u64,
    pub seconds: f64,
    pub tokens_per_second: Option<f64>,
}

/// 轮询某个 URL 直到返回 2xx。
pub async fn wait_ready(url: &str, timeout: Duration) -> Result<()> {
    wait_ready_auth(url, None, timeout).await
}

/// 同 [`wait_ready`]，可带 Bearer key（按 A2A 方案部署的服务可能设了 API Key）。
pub async fn wait_ready_auth(url: &str, key: Option<&str>, timeout: Duration) -> Result<()> {
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build()?;
    let t = Instant::now();
    while t.elapsed() < timeout {
        let mut req = client.get(url);
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            req = req.bearer_auth(k);
        }
        if let Ok(r) = req.send().await {
            if r.status().is_success() {
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    bail!("{} 秒内服务未就绪：{url}", timeout.as_secs())
}

/// 对 OpenAI 兼容地址发一次聊天请求（关闭思考），返回回复和速度。
pub async fn chat_once(base_url: &str, model: &str) -> Result<VerifyResult> {
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(300)).build()?;
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": "用一句话介绍你自己。"}],
        "max_tokens": 128,
        "temperature": 0.2,
        "chat_template_kwargs": {"enable_thinking": false}
    });
    let t = Instant::now();
    let r = client
        .post(format!("{base_url}/chat/completions"))
        .json(&body)
        .send()
        .await?;
    let status = r.status();
    let v: serde_json::Value = r.json().await?;
    if !status.is_success() {
        bail!("推理请求失败 HTTP {status}：{v}");
    }
    let secs = t.elapsed().as_secs_f64();
    let msg = &v["choices"][0]["message"];
    let reply = msg["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| msg["reasoning_content"].as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if reply.is_empty() {
        bail!("推理返回为空：{v}");
    }
    Ok(VerifyResult {
        reply,
        completion_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0),
        seconds: secs,
        tokens_per_second: v["timings"]["predicted_per_second"].as_f64(),
    })
}
