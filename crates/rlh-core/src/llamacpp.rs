//! 非 Lemonade 路径：直接运行 llama.cpp 官方 Windows 包里的 llama-server。

use crate::download::{extract_zip, fetch_verified};
use crate::plan::{Model, Plan};
use crate::state::{now, Deployment, State};
use crate::verify::{chat_once, wait_ready, VerifyResult};
use crate::{paths, proc, Event, Reporter};
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::time::Duration;

pub struct Options {
    /// 包变体：vulkan / cpu
    pub variant: String,
    pub port: Option<u16>,
}

pub fn framework_id(variant: &str) -> String {
    format!("llamacpp-{variant}")
}

pub async fn ensure_installed(plan: &Plan, variant: &str, rep: &Reporter) -> Result<PathBuf> {
    if !cfg!(windows) {
        bail!("内置的引擎包目前只有 Windows 版；Linux 请在 Assistant 里部署（由 Radeon Arena 给出方案）");
    }
    let spec = &plan.llamacpp;
    let art = spec
        .windows_x64
        .get(variant)
        .with_context(|| format!("方案里没有 llama.cpp {variant} 包"))?;
    let dir = paths::llamacpp_dir(&spec.version, variant);
    if dir.join(&paths::exe_name("llama-server")).exists() {
        return Ok(dir);
    }
    rep(Event::Step(format!("下载 llama.cpp {} {variant} 包", spec.version)));
    let file = art.url.rsplit('/').next().unwrap_or("llama.zip");
    let zip = paths::cache_dir().join(file);
    fetch_verified(&art.url, &art.sha256, &zip, "llama.cpp", rep).await?;
    let tmp = dir.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    extract_zip(&zip, &tmp)?;
    if !tmp.join(&paths::exe_name("llama-server")).exists() {
        bail!("压缩包里没有 {}", paths::exe_name("llama-server"));
    }
    if let Some(p) = dir.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(&tmp, &dir)?;
    Ok(dir)
}

pub async fn deploy(plan: &Plan, model: &Model, opt: &Options, rep: &Reporter) -> Result<(Deployment, VerifyResult)> {
    let g = model.gguf.as_ref().context("这个模型暂不支持 llama.cpp 路径")?;
    let fid = framework_id(&opt.variant);
    let dir = ensure_installed(plan, &opt.variant, rep).await?;

    rep(Event::Step(format!("下载模型 {}", model.name)));
    let gguf = paths::gguf_dir().join(&g.file);
    fetch_verified(&g.url(), &g.sha256, &gguf, "模型", rep).await?;

    // 同一路径已有服务则先停掉，避免端口和显存冲突
    let mut st = State::load()?;
    let mut preferred = plan.llamacpp.default_port;
    if let Some(old) = st.deployments.iter().find(|d| d.framework == fid) {
        let _ = proc::kill_tree(old.pid);
        // 等旧进程释放端口，尽量沿用原端口，客户端里配好的地址不用改
        for _ in 0..20 {
            if proc::free_port(old.port) == old.port {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        preferred = old.port;
    }
    let port = match opt.port {
        Some(p) => p,
        None => proc::free_port(preferred),
    };
    if port == 0 {
        bail!("找不到可用端口");
    }

    rep(Event::Step(format!("启动 llama-server（端口 {port}）")));
    let served = model.id.clone();
    let mut args: Vec<String> = vec![
        "-m".into(),
        gguf.to_string_lossy().into_owned(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "--alias".into(),
        served.clone(),
    ];
    args.extend(plan.llamacpp.default_args.iter().cloned());
    args.extend(model.llamacpp_args.iter().cloned());
    let log = paths::logs_dir().join(format!("{fid}.log"));
    let pid = proc::spawn_detached(&dir.join(&paths::exe_name("llama-server")), &args, &dir, &[], &log)?;
    wait_ready(&format!("http://127.0.0.1:{port}/health"), Duration::from_secs(600))
        .await
        .with_context(|| format!("llama-server 没有起来，日志：{}", log.display()))?;

    rep(Event::Step("验证推理".into()));
    let base = format!("http://127.0.0.1:{port}/v1");
    let v = chat_once(&base, &served).await?;

    let d = Deployment {
        framework: fid,
        model: model.id.clone(),
        served_model: served,
        port,
        pid,
        base_url: base,
        started_at: now(),
        log_file: log.to_string_lossy().into_owned(),
        ..Default::default()
    };
    st.upsert(d.clone());
    st.save()?;
    Ok((d, v))
}
