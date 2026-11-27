//! Lemonade 路径：内置可嵌入版 lemond，作为后台进程运行，用户不需要知道 Lemonade。

use crate::download::{extract_zip, fetch_verified};
use crate::plan::{Model, Plan};
use crate::state::{now, Deployment, State};
use crate::verify::{chat_once, wait_ready, VerifyResult};
use crate::{paths, proc, Event, Reporter};
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FRAMEWORK_ID: &str = "lemonade";

pub struct Options {
    /// llama.cpp 后端：vulkan / rocm / cpu / auto
    pub backend: String,
    pub port: Option<u16>,
}

/// 确保可嵌入版已解压到私有目录，返回目录。
pub async fn ensure_installed(plan: &Plan, rep: &Reporter) -> Result<PathBuf> {
    let spec = &plan.lemonade;
    let dir = paths::lemonade_dir(&spec.version);
    if dir.join("lemond.exe").exists() {
        return Ok(dir);
    }
    rep(Event::Step(format!("下载本地推理引擎（Lemonade {}）", spec.version)));
    let zip = paths::cache_dir().join(format!("lemonade-embeddable-{}-windows-x64.zip", spec.version));
    fetch_verified(&spec.windows_x64.url, &spec.windows_x64.sha256, &zip, "推理引擎", rep).await?;
    let tmp = dir.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    extract_zip(&zip, &tmp)?;
    if !tmp.join("lemond.exe").exists() {
        bail!("压缩包里没有 lemond.exe");
    }
    if let Some(p) = dir.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(&tmp, &dir)?;
    Ok(dir)
}

/// 合并写入 lemond 的 config.json（稀疏覆盖）。
pub fn write_config(dir: &Path, plan: &Plan, port: u16) -> Result<()> {
    let p = dir.join("config.json");
    let mut cfg: serde_json::Map<String, serde_json::Value> = if p.exists() {
        serde_json::from_str(&std::fs::read_to_string(&p)?).unwrap_or_default()
    } else {
        Default::default()
    };
    for (k, v) in &plan.lemonade.config {
        cfg.insert(k.clone(), v.clone());
    }
    cfg.insert("port".into(), port.into());
    // 只保留方案里的在线提供方，旧的（如早期的 radeoncloud）在重启后不再出现
    let keep = plan.cloud.as_ref().map(|c| c.provider.as_str()).unwrap_or("");
    if let Some(serde_json::Value::Array(list)) = cfg.get_mut("cloud_providers") {
        list.retain(|p| p["name"].as_str() == Some(keep));
    }
    let models = paths::lemonade_models_dir();
    std::fs::create_dir_all(&models)?;
    cfg.insert("models_dir".into(), models.to_string_lossy().into_owned().into());
    std::fs::write(&p, serde_json::to_string_pretty(&cfg)?)?;
    Ok(())
}

fn api(port: u16) -> String {
    format!("http://127.0.0.1:{port}/api/v1")
}

/// 已有正在运行的 lemond 就复用，否则启动。返回 (端口, PID)。
pub async fn ensure_running(plan: &Plan, dir: &Path, opt: &Options, rep: &Reporter) -> Result<(u16, u32)> {
    let state = State::load()?;
    if let Some(d) = state.deployments.iter().find(|d| d.framework == FRAMEWORK_ID) {
        if wait_ready(&format!("http://127.0.0.1:{}/live", d.port), Duration::from_secs(2)).await.is_ok() {
            rep(Event::Log(format!("本地服务已在运行（端口 {}），直接复用", d.port)));
            return Ok((d.port, d.pid));
        }
    }
    let port = match opt.port {
        Some(p) => p,
        None => proc::free_port(plan.lemonade.default_port),
    };
    if port == 0 {
        bail!("找不到可用端口");
    }
    write_config(dir, plan, port)?;
    rep(Event::Step(format!("启动本地服务（端口 {port}）")));
    let log = paths::logs_dir().join("lemond.log");
    let pid = proc::spawn_detached(
        &dir.join("lemond.exe"),
        &[dir.to_string_lossy().into_owned()],
        dir,
        &[],
        &log,
    )?;
    wait_ready(&format!("http://127.0.0.1:{port}/live"), Duration::from_secs(60))
        .await
        .with_context(|| format!("本地服务没有起来，日志：{}", log.display()))?;
    Ok((port, pid))
}

/// 调用 Lemonade 的流式任务接口（install / pull），把进度转成事件。
async fn sse_job(port: u16, path: &str, body: serde_json::Value, what: &str, rep: &Reporter) -> Result<()> {
    let client = reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(10)).build()?;
    let resp = client.post(format!("{}{path}", api(port))).json(&body).send().await?;
    let status = resp.status();
    if !status.is_success() {
        let t = resp.text().await.unwrap_or_default();
        bail!("{what} 失败 HTTP {status}：{t}");
    }
    let mut buf = String::new();
    let mut stream = resp.bytes_stream();
    let mut completed = false;
    while let Some(chunk) = stream.next().await {
        buf.push_str(&String::from_utf8_lossy(&chunk?));
        while let Some(i) = buf.find("\n\n") {
            let block: String = buf.drain(..i + 2).collect();
            let mut event = "message";
            let mut data = String::new();
            for line in block.lines() {
                if let Some(e) = line.strip_prefix("event:") {
                    event = if e.trim() == "progress" { "progress" } else if e.trim() == "complete" { "complete" } else if e.trim() == "error" { "error" } else { "message" };
                } else if let Some(d) = line.strip_prefix("data:") {
                    data.push_str(d.trim());
                }
            }
            let v: serde_json::Value = serde_json::from_str(&data).unwrap_or_default();
            match event {
                "progress" => {
                    let file = v["file"].as_str().unwrap_or_default();
                    rep(Event::Progress {
                        what: format!("{what} {file}"),
                        done: v["bytes_downloaded"].as_u64().unwrap_or(0),
                        total: v["bytes_total"].as_u64().unwrap_or(0),
                    });
                }
                "complete" => completed = true,
                "error" => bail!("{what} 失败：{}", v["error"].as_str().unwrap_or(&data)),
                _ => {}
            }
        }
    }
    if !completed {
        bail!("{what} 未完成（连接提前结束）");
    }
    Ok(())
}

async fn post_json(port: u16, path: &str, body: serde_json::Value, timeout: Duration) -> Result<serde_json::Value> {
    let client = reqwest::Client::builder().no_proxy().timeout(timeout).build()?;
    let r = client.post(format!("{}{path}", api(port))).json(&body).send().await?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        bail!("{path} 失败 HTTP {status}：{v}");
    }
    Ok(v)
}

/// 把在线模型（Radeon Arena 端点）注册为 Lemonade 的云端提供方（Cloud Offload），凭据只放在 lemond 内存里。
/// 未登录返回 None；成功返回发现的云端模型数。
pub async fn connect_cloud(plan: &Plan, port: u16) -> Result<Option<u64>> {
    let Some(spec) = plan.cloud.as_ref() else { return Ok(None) };
    let Some((key, _)) = crate::cloud::load_key() else { return Ok(None) };
    post_json(
        port,
        "/install",
        serde_json::json!({"backend": "cloud", "provider": spec.provider, "base_url": spec.base_url}),
        Duration::from_secs(60),
    )
    .await?;
    let v = post_json(
        port,
        "/cloud/auth",
        serde_json::json!({"provider": spec.provider, "api_key": key}),
        Duration::from_secs(60),
    )
    .await?;
    Ok(Some(v["models_discovered"].as_u64().unwrap_or(0)))
}

/// 完整部署：安装引擎 → 启动 → 装后端 → 拉模型 → 加载 → 真实推理验证。
pub async fn deploy(plan: &Plan, model: &Model, opt: &Options, rep: &Reporter) -> Result<(Deployment, VerifyResult)> {
    let name = model
        .lemonade_name
        .as_deref()
        .context("这个模型暂不支持 Lemonade 路径")?;
    let dir = ensure_installed(plan, rep).await?;
    let (port, pid) = ensure_running(plan, &dir, opt, rep).await?;
    match connect_cloud(plan, port).await {
        Ok(Some(n)) => rep(Event::Log(format!("已接入 {} 在线模型 {n} 个，本机地址可直接使用", plan.cloud.as_ref().map(|c| c.name.as_str()).unwrap_or("")))),
        Ok(None) => rep(Event::Log("未登录，只部署本地模型".into())),
        Err(e) => rep(Event::Log(format!("接入在线模型失败（不影响本地部署）：{e:#}"))),
    }

    if opt.backend != "auto" {
        rep(Event::Step(format!("安装 llama.cpp {} 后端", opt.backend)));
        sse_job(
            port,
            "/install",
            serde_json::json!({"recipe": "llamacpp", "backend": opt.backend, "stream": true}),
            "后端",
            rep,
        )
        .await?;
    }

    rep(Event::Step(format!("下载模型 {}", model.name)));
    sse_job(port, "/pull", serde_json::json!({"model_name": name, "stream": true}), "模型", rep).await?;

    rep(Event::Step("加载模型".into()));
    let mut load = serde_json::json!({"model_name": name});
    if opt.backend != "auto" {
        load["llamacpp_backend"] = opt.backend.clone().into();
    }
    post_json(port, "/load", load, Duration::from_secs(900)).await?;

    rep(Event::Step("验证推理".into()));
    // 管理接口用 /api/v1；给客户端的 OpenAI 兼容地址用通用的 /v1（两者实测都可用）
    let base = format!("http://127.0.0.1:{port}/v1");
    let v = chat_once(&base, name).await?;

    let d = Deployment {
        framework: FRAMEWORK_ID.into(),
        model: model.id.clone(),
        served_model: name.into(),
        port,
        pid,
        base_url: base,
        started_at: now(),
        log_file: paths::logs_dir().join("lemond.log").to_string_lossy().into_owned(),
        ..Default::default()
    };
    let mut st = State::load()?;
    st.upsert(d.clone());
    st.save()?;
    Ok((d, v))
}
