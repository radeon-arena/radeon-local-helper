//! Radeon 部署助手（Radeon Deploy Helper）核心：硬件检测、部署方案、下载校验、Lemonade 与 llama.cpp 两条部署路径。
//!
//! 部署知识（版本、下载地址、校验值、推荐顺序）全部来自方案文件（以后由 A2A 下发），
//! 本 crate 只负责按方案执行。

pub mod agent;
pub mod arena;
pub mod assist;
pub mod cloud;
pub mod deploy;
pub mod download;
pub mod hw;
pub mod lemonade;
pub mod llamacpp;
pub mod local_agent;
pub mod net;
pub mod paths;
pub mod plan;
pub mod proc;
pub mod settings;
pub mod state;
pub mod verify;

/// 部署过程中报给前端的事件。JSON 形如 `{"type":"step","data":"..."}`、
/// `{"type":"progress","data":{"what":..,"done":..,"total":..}}`。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    Step(String),
    Progress { what: String, done: u64, total: u64 },
    Log(String),
}

pub type Reporter = std::sync::Arc<dyn Fn(Event) + Send + Sync>;

pub fn noop_reporter() -> Reporter {
    std::sync::Arc::new(|_| {})
}
