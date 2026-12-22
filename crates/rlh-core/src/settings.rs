//! 用户设置（`settings.json`，与其他状态文件同目录）：界面和 A2A 回复的语言，以及本地 agent 用的模型（BYOK）。
//!
//! 本地 agent 模型没配置时用 Radeon Arena 在线模型（凭据就是登录得到的 Arena 设备 token）。
//! 自带模型的 API Key 只存在本机这个文件里，不发给 Radeon Arena，接口返回时只给末尾几位。

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentLlm {
    /// OpenAI 兼容地址（含 /v1）
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    pub model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// `zh` 或 `en`；空按 `zh`
    #[serde(default)]
    pub language: String,
    /// 本地 agent 用的模型；None 表示用 Radeon Arena 在线模型
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_llm: Option<AgentLlm>,
    /// 用户在 Radeon Arena 的在线模型列表里选的模型；空表示用它的默认模型（列表的第一个）。
    /// 选的模型后来不在列表里了，就按默认模型用（见 `cloud::pick`）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arena_model: String,
    /// 给 Radeon Arena 的备注（自由文本），随状态文件每次发出
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arena_notes: String,
}

fn file() -> std::path::PathBuf {
    crate::paths::home().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = file();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(tmp, p)?;
        Ok(())
    }

    pub fn lang(&self) -> &'static str {
        if self.language == "en" {
            "en"
        } else {
            "zh"
        }
    }
}

/// 当前语言（`zh` / `en`），发给 A2A 的 `language` 也用它。
pub fn language() -> &'static str {
    Settings::load().lang()
}

/// API Key 只显示末尾 4 位。
pub fn key_hint(key: &str) -> String {
    let k = key.trim();
    if k.is_empty() {
        return String::new();
    }
    let tail: String = k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}
