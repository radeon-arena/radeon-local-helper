//! AMD RadeonCloud 账号与在线模型。
//!
//! 用户在 RadeonCloud 注册或登录后拿到 rc-key（OpenAI 兼容接口的 API Key）。
//! rc-key 只存在本机程序目录下（以后改 Windows 凭据管理器），不打印、不写日志。
//! 用途：调用在线模型做部署排障；经 Lemonade Cloud Offload 让本机地址也能用云端模型。

use crate::plan::CloudSpec;
use crate::paths;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::time::Duration;

pub const ENV_KEY: &str = "ALH_RC_KEY";

pub fn key_file() -> std::path::PathBuf {
    paths::home().join("secrets").join("rc-key")
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    Env,
    File,
}

pub fn load_key() -> Option<(String, KeySource)> {
    if let Ok(k) = std::env::var(ENV_KEY) {
        let k = k.trim().to_string();
        if !k.is_empty() {
            return Some((k, KeySource::Env));
        }
    }
    let k = std::fs::read_to_string(key_file()).ok()?.trim().to_string();
    (!k.is_empty()).then_some((k, KeySource::File))
}

pub fn save_key(key: &str) -> Result<()> {
    let p = key_file();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, key.trim())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, p)?;
    Ok(())
}

pub fn clear_key() -> Result<()> {
    let p = key_file();
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

fn client(timeout: Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("AMDLocalLLMHelper/", env!("CARGO_PKG_VERSION")))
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
        .context("连不上 RadeonCloud")?;
    let status = r.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!("RadeonCloud Key 无效或已失效（HTTP {status}）");
    }
    if !status.is_success() {
        bail!("RadeonCloud 返回 HTTP {status}");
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
        .context("连不上 RadeonCloud")?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        bail!("RadeonCloud 返回 HTTP {status}：{}", v["error"]["message"].as_str().unwrap_or(""));
    }
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        bail!("RadeonCloud 返回为空");
    }
    Ok(text)
}
