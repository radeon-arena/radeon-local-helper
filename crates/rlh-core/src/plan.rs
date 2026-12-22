//! 部署方案。以后由 A2A 按“设备 × 驱动 × 模型”下发；现在用内置的本地方案文件代替。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const BUILTIN_PLAN: &str = include_str!("../../../plans/local-plan.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub url: String,
    pub sha256: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Framework {
    pub id: String,
    pub name: String,
    pub description: String,
    /// supported / coming
    pub status: String,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub uses_lemonade: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LemonadeSpec {
    pub version: String,
    pub windows_x64: Artifact,
    pub default_port: u16,
    /// 写进 lemond config.json 的覆盖项
    #[serde(default)]
    pub config: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlamaCppSpec {
    pub version: String,
    pub default_port: u16,
    /// 变体名（vulkan、cpu）到 Windows 包
    pub windows_x64: std::collections::BTreeMap<String, Artifact>,
    #[serde(default)]
    pub default_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GgufFile {
    pub source: String,
    pub repo: String,
    pub file: String,
    pub sha256: String,
    pub size: u64,
}

impl GgufFile {
    pub fn url(&self) -> String {
        match self.source.as_str() {
            "modelscope" => format!(
                "https://www.modelscope.cn/models/{}/resolve/master/{}",
                self.repo, self.file
            ),
            _ => format!("https://huggingface.co/{}/resolve/main/{}", self.repo, self.file),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub note: String,
    pub min_memory_gb: f64,
    #[serde(default)]
    pub recommended: bool,
    /// Lemonade 内置模型名；为空表示 Lemonade 路径不可用
    pub lemonade_name: Option<String>,
    /// 非 Lemonade 路径用的 GGUF 文件
    pub gguf: Option<GgufFile>,
    #[serde(default)]
    pub llamacpp_args: Vec<String>,
}

/// AMD RadeonCloud 在线服务。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudSpec {
    /// 提供方名（旧版本曾用它在 Lemonade 里注册，现只用于清理）
    pub provider: String,
    pub name: String,
    /// OpenAI 兼容地址（含 /v1）
    pub base_url: String,
    /// 用户注册或登录、拿 Key 的页面
    pub register_url: String,
    // 用哪个在线模型不写在方案里：列表由 Radeon Arena 维护，见 `cloud::models`。
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub plan_version: u32,
    pub source: String,
    #[serde(default)]
    pub cloud: Option<CloudSpec>,
    pub frameworks: Vec<Framework>,
    pub lemonade: LemonadeSpec,
    pub llamacpp: LlamaCppSpec,
    pub models: Vec<Model>,
    /// PCI ID（小写 `1002:1586`）到 GPU 架构的对照，生成 A2A 配置时用
    #[serde(default)]
    pub gpu_ids: std::collections::BTreeMap<String, GpuId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuId {
    pub gfx: String,
    #[serde(default)]
    pub unified_memory: bool,
    #[serde(default)]
    pub note: String,
}

impl Plan {
    pub fn builtin() -> Result<Self> {
        serde_json::from_str(BUILTIN_PLAN).context("内置方案文件格式错误")
    }

    pub fn from_file(p: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(p).with_context(|| format!("读取 {}", p.display()))?;
        serde_json::from_str(&s).with_context(|| format!("解析 {}", p.display()))
    }

    pub fn framework(&self, id: &str) -> Option<&Framework> {
        self.frameworks.iter().find(|f| f.id == id)
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn builtin_parses() {
        let p = super::Plan::builtin().unwrap();
        assert!(p.frameworks.iter().any(|f| f.recommended && f.uses_lemonade));
        assert!(p.frameworks.iter().any(|f| !f.uses_lemonade && f.status == "supported"));
    }
}
