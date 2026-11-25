//! 统一的部署入口：前端（命令行、桌面界面、本地服务接口）都走这里。

use crate::plan::Plan;
use crate::state::{Deployment, State};
use crate::verify::VerifyResult;
use crate::{lemonade, llamacpp, proc, Reporter};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployRequest {
    /// lemonade / llamacpp-vulkan / llamacpp-cpu
    pub framework: String,
    /// 方案中的模型 id
    pub model: String,
    /// Lemonade 路径的 llama.cpp 后端：vulkan / rocm / cpu / auto
    #[serde(default = "default_backend")]
    pub backend: String,
    #[serde(default)]
    pub port: Option<u16>,
}

fn default_backend() -> String {
    "vulkan".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployResult {
    pub deployment: Deployment,
    pub verify: VerifyResult,
}

/// 在执行前检查请求，错误立即返回（不进后台任务）。
pub fn validate(plan: &Plan, req: &DeployRequest) -> Result<()> {
    let f = plan
        .framework(&req.framework)
        .with_context(|| format!("没有部署方式 {}", req.framework))?;
    if f.status != "supported" {
        bail!("{} 还不支持", f.name);
    }
    let m = plan.model(&req.model).with_context(|| format!("没有模型 {}", req.model))?;
    if f.uses_lemonade && m.lemonade_name.is_none() {
        bail!("{} 暂不支持 {}", m.name, f.name);
    }
    if !f.uses_lemonade && m.gguf.is_none() {
        bail!("{} 暂不支持 {}", m.name, f.name);
    }
    Ok(())
}

pub async fn run(plan: &Plan, req: &DeployRequest, rep: &Reporter) -> Result<DeployResult> {
    validate(plan, req)?;
    let f = plan.framework(&req.framework).expect("validated");
    let m = plan.model(&req.model).expect("validated");
    let (deployment, verify) = if f.uses_lemonade {
        lemonade::deploy(plan, m, &lemonade::Options { backend: req.backend.clone(), port: req.port }, rep).await?
    } else {
        let variant = req
            .framework
            .strip_prefix("llamacpp-")
            .context("未知的部署方式")?
            .to_string();
        llamacpp::deploy(plan, m, &llamacpp::Options { variant, port: req.port }, rep).await?
    };
    Ok(DeployResult { deployment, verify })
}

/// 停止部署；framework 为 None 时全部停止。返回被停止的部署方式。
pub fn stop(framework: Option<&str>) -> Result<Vec<String>> {
    let mut st = State::load()?;
    let mut stopped = vec![];
    let mut kept = vec![];
    for d in st.deployments.drain(..) {
        if framework.map(|f| f == d.framework).unwrap_or(true) {
            let _ = proc::kill_tree(d.pid);
            stopped.push(d.framework);
        } else {
            kept.push(d);
        }
    }
    st.deployments = kept;
    st.save()?;
    Ok(stopped)
}

#[derive(Debug, Clone, Serialize)]
pub struct DeploymentStatus {
    #[serde(flatten)]
    pub deployment: Deployment,
    pub running: bool,
}

pub async fn list() -> Result<Vec<DeploymentStatus>> {
    let st = State::load()?;
    let mut out = vec![];
    for d in st.deployments {
        let running = crate::verify::wait_ready(
            &format!("{}/models", d.base_url),
            std::time::Duration::from_secs(2),
        )
        .await
        .is_ok();
        out.push(DeploymentStatus { deployment: d, running });
    }
    Ok(out)
}
