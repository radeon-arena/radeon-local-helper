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
            if d.source.as_deref() == Some(SOURCE_ARENA) {
                stop_external(&d);
                if d.record.is_some() {
                    // 有部署记录的只停服务、留在列表里：引擎和模型文件还在，之后可以按记录移除
                    stopped.push(d.framework.clone());
                    kept.push(d);
                    continue;
                }
            } else if d.pid > 0 {
                let _ = proc::kill_tree(d.pid);
            }
            stopped.push(d.framework);
        } else {
            kept.push(d);
        }
    }
    st.deployments = kept;
    st.save()?;
    Ok(stopped)
}

pub const SOURCE_ARENA: &str = "arena";

/// 按 A2A 方案部署的服务是方案命令启动的，本程序没有它的 PID：停止时按端口找监听进程，
/// 只有进程名与登记时一致才结束，避免误杀后来占用这个端口的程序。
fn stop_external(d: &Deployment) {
    if let Some((pid, name)) = proc::port_owner(d.port) {
        if d.process.as_deref().map(|p| p.eq_ignore_ascii_case(&name)).unwrap_or(false) {
            let _ = proc::kill_tree(pid);
        }
    }
}

/// 从 `http://host:port/...` 取出 host 和端口。
fn host_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let auth = rest.split('/').next()?;
    let default = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
    let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
        let (h, tail) = v6.split_once(']')?;
        (h, tail.strip_prefix(':'))
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (auth, None),
        }
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => default,
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_host_port() {
        assert_eq!(super::host_port("http://127.0.0.1:11434/v1"), Some(("127.0.0.1".into(), 11434)));
        assert_eq!(super::host_port("http://localhost/v1"), Some(("localhost".into(), 80)));
        assert_eq!(super::host_port("http://[::1]:8080/v1"), Some(("::1".into(), 8080)));
        assert_eq!(super::host_port("nonsense"), None);
    }

    #[test]
    fn removal_items_come_from_the_record_and_always_include_the_service() {
        let mut d = crate::state::Deployment { framework: "arena-8080".into(), port: 8080, base_url: "http://127.0.0.1:8080/v1".into(),
            source: Some(super::SOURCE_ARENA.into()), label: Some("llama.cpp".into()), ..Default::default() };
        // 旧版本登记的（没有记录）：只有“这个服务”一项
        let items = super::removal_items(&d);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["kind"], "process");
        d.record = Some(serde_json::json!({"footprint": [{"kind": "folder", "target": "~/llama.cpp"}, {"kind": "file", "target": " "}]}));
        let items = super::removal_items(&d);
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["target"], "~/llama.cpp");
        d.record = Some(serde_json::json!({"footprint": [{"kind": "service", "target": "llama-server :8080"}]}));
        assert_eq!(super::removal_items(&d).len(), 1);
        // 内置路径部署的没有可移除项目
        d.source = None;
        assert!(super::removal_items(&d).is_empty());
        let e = super::register_external("x", "m", &serde_json::json!({"base_url": "http://10.0.0.5:8000/v1"}), "s", None);
        assert!(e.is_err());
    }
}

/// 把 Assistant 对话里按 A2A 方案部署出来的服务登记进“本地服务”。
/// `endpoint` 是方案里的 `{base_url, model, api_key}`，只接受本机地址。
pub fn register_external(label: &str, model: &str, endpoint: &serde_json::Value, session_id: &str, record: Option<serde_json::Value>) -> Result<Deployment> {
    let base_url = endpoint["base_url"].as_str().unwrap_or_default().trim().trim_end_matches('/').to_string();
    let (host, port) = host_port(&base_url).with_context(|| format!("方案里的地址不对：{base_url}"))?;
    if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "0.0.0.0" | "::1") {
        bail!("方案里的地址不是本机地址：{base_url}");
    }
    let served = endpoint["model"].as_str().filter(|s| !s.is_empty()).unwrap_or(model).to_string();
    let api_key = endpoint["api_key"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let label = if label.trim().is_empty() { "本机模型服务" } else { label.trim() };
    let owner = proc::port_owner(port);
    // 部署记录里补上服务进程：PID、进程名、可执行文件和命令行
    let record = record.map(|mut r| {
        if let Some((pid, name)) = &owner {
            let (exe, cmd) = proc::process_info(*pid);
            r["process"] = serde_json::json!({"pid": pid, "name": name, "executable": exe, "command_line": cmd, "port": port});
        } else {
            r["process"] = serde_json::json!({"port": port});
        }
        r
    });
    let d = Deployment {
        framework: format!("arena-{port}"),
        model: if model.is_empty() { served.clone() } else { model.to_string() },
        served_model: served,
        port,
        pid: 0,
        base_url: base_url.clone(),
        started_at: crate::state::now(),
        log_file: String::new(),
        source: Some(SOURCE_ARENA.into()),
        label: Some(label.to_string()),
        api_key,
        process: owner.map(|(_, n)| n).filter(|n| !n.is_empty()),
        session_id: Some(session_id.to_string()),
        record,
    };
    let mut st = State::load()?;
    st.deployments.retain(|x| x.base_url != base_url);
    st.upsert(d.clone());
    st.save()?;
    Ok(d)
}

#[derive(Debug, Clone, Serialize)]
pub struct DeploymentStatus {
    #[serde(flatten)]
    pub deployment: Deployment,
    pub running: bool,
    /// 可以移除的项目（按 A2A 方案部署的才有），由用户勾选
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removable: Vec<serde_json::Value>,
}

/// 移除时让用户勾选的项目：部署记录里的 footprint；没有列出服务进程时，补一项“这个服务”。
pub fn removal_items(d: &Deployment) -> Vec<serde_json::Value> {
    if d.source.as_deref() != Some(SOURCE_ARENA) {
        return vec![];
    }
    let mut items: Vec<serde_json::Value> = d
        .record
        .as_ref()
        .and_then(|r| r["footprint"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|x| x["target"].as_str().map(|t| !t.trim().is_empty()).unwrap_or(false))
        .collect();
    if !items.iter().any(|x| matches!(x["kind"].as_str(), Some("service" | "process"))) {
        let who = d.process.as_deref().map(|p| format!("，进程 {p}")).unwrap_or_default();
        items.insert(0, serde_json::json!({"kind": "process", "target": format!("{}（{}，端口 {}{who}）",
            d.label.as_deref().unwrap_or("本机模型服务"), d.base_url, d.port), "note": "本地服务列表里的这个服务"}));
    }
    items
}

/// 移除做完后更新本地服务列表：服务本身（service/process）被移除了，或全部项目都移除了，就从列表里去掉；
/// 否则留下，记录里只剩用户保留的项目。
pub fn finish_removal(framework: &str, keep: &[serde_json::Value], removed: &[serde_json::Value]) -> Result<bool> {
    let mut st = State::load()?;
    let gone = keep.is_empty() || removed.iter().any(|x| matches!(x["kind"].as_str(), Some("service" | "process")));
    if gone {
        st.deployments.retain(|d| d.framework != framework);
    } else if let Some(d) = st.deployments.iter_mut().find(|d| d.framework == framework) {
        let r = d.record.get_or_insert_with(|| serde_json::json!({}));
        r["footprint"] = serde_json::json!(keep);
    }
    st.save()?;
    Ok(gone)
}

pub async fn list() -> Result<Vec<DeploymentStatus>> {
    let st = State::load()?;
    let mut out = vec![];
    for d in st.deployments {
        let running = crate::verify::wait_ready_auth(
            &format!("{}/models", d.base_url),
            d.api_key.as_deref(),
            std::time::Duration::from_secs(2),
        )
        .await
        .is_ok();
        let removable = removal_items(&d);
        out.push(DeploymentStatus { deployment: d, running, removable });
    }
    Ok(out)
}
