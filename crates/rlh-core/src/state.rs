//! 已部署服务的记录。

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Deployment {
    pub framework: String,
    pub model: String,
    /// 客户端请求时用的模型名
    pub served_model: String,
    pub port: u16,
    pub pid: u32,
    /// OpenAI 兼容地址（含 /v1）
    pub base_url: String,
    pub started_at: u64,
    pub log_file: String,
    /// 来源：空为本程序内置路径；`arena` 为 Assistant 对话里按 A2A 方案部署（pid 为 0，停止时按端口找进程）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// 显示名（A2A 方案里的框架名）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// 调用这个地址要带的 API Key（方案里给的，只保护本机服务）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// 登记时占着这个端口的进程名；停止时只结束同名进程，防止误杀后来占端口的程序
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// 部署记录（按 A2A 方案部署的）：方案、它创建或改动的东西（footprint）、实际执行过的步骤和修复、
    /// 服务进程、下载源。移除时交给 A2A，按用户选的项目写移除步骤。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub deployments: Vec<Deployment>,
}

impl State {
    pub fn load() -> Result<Self> {
        let p = crate::paths::state_file();
        if !p.exists() {
            return Ok(Self::default());
        }
        Ok(serde_json::from_str(&std::fs::read_to_string(p)?)?)
    }

    pub fn save(&self) -> Result<()> {
        let p = crate::paths::state_file();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn upsert(&mut self, d: Deployment) {
        self.deployments.retain(|x| x.framework != d.framework);
        self.deployments.push(d);
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
