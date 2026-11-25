//! 已部署服务的记录。

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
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
