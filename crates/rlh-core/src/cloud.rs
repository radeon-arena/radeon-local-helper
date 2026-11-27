//! 在线模型：Radeon Arena 的 OpenAI 兼容端点（`/api/llm/v1`，后端为 AMD 模型网关）。
//!
//! 用户用 GitHub 登录 Radeon Arena 后即可调用，凭据就是登录得到的 Arena 设备 token，
//! 不打印、不写日志。用途：部署排障；经 Lemonade Cloud Offload 让本机地址也能用在线模型。

use crate::plan::CloudSpec;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::time::Duration;

pub const ENV_KEY: &str = "RLH_RC_KEY";

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    /// 开发调试：环境变量直接给网关 Key
    Env,
    /// Radeon Arena 登录凭据（用户用 GitHub 登录后得到）
    Arena,
}

/// 在线模型的调用凭据：默认就是 Radeon Arena 的登录凭据（Arena 代理到 AMD 模型网关，
/// 用户不再单独申请 Key）；`RLH_RC_KEY` 仅供开发调试直连网关。
pub fn load_key() -> Option<(String, KeySource)> {
    if let Ok(k) = std::env::var(ENV_KEY) {
        let k = k.trim().to_string();
        if !k.is_empty() {
            return Some((k, KeySource::Env));
        }
    }
    crate::arena::token().map(|t| (t, KeySource::Arena))
}

fn client(timeout: Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("RadeonLocalHelper/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .build()?)
}

/// 用 key 列在线模型，顺便验证 key 是否可用。
pub async fn list_models(spec: &CloudSpec, key: &str) -> Result<Vec<String>> {
    let r = client(Duration::from_secs(30))?
        .get(format!("{}/models", spec.base_url))
        .bearer_auth(key)
        .send()
        .await
        .with_context(|| format!("连不上 {}", spec.name))?;
    let status = r.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!("{} 拒绝访问（HTTP {status}），请重新登录（rlh login）", spec.name);
    }
    if !status.is_success() {
        bail!("{} 返回 HTTP {status}", spec.name);
    }
    let v: serde_json::Value = r.json().await?;
    Ok(v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(str::to_string)).collect())
        .unwrap_or_default())
}

/// 调一次在线模型（非流式），返回回复正文。
pub async fn chat(spec: &CloudSpec, key: &str, model: &str, messages: serde_json::Value, max_tokens: u32) -> Result<String> {
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "max_tokens": max_tokens,
        "temperature": 0.2,
        "stream": false
    });
    let r = client(Duration::from_secs(180))?
        .post(format!("{}/chat/completions", spec.base_url))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .with_context(|| format!("连不上 {}", spec.name))?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        bail!("{} 返回 HTTP {status}：{}", spec.name, v["error"]["message"].as_str().unwrap_or(""));
    }
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        bail!("{} 返回为空", spec.name);
    }
    Ok(text)
}
