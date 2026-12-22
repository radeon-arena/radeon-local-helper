//! 部署出错时用在线模型排障：把错误、步骤和日志末尾交给 RadeonCloud 上的模型，
//! 返回原因和处理步骤。只给建议，不自动执行任何命令。

use crate::plan::Plan;
use crate::{paths, Event};
use anyhow::Result;

const SYSTEM: &str = "你是 Radeon 部署助手的排障模块。用户在本机（Windows 或 Linux，见硬件信息里的系统）上用本程序部署本地大模型时失败了。\
根据给出的硬件、部署请求、执行步骤、错误信息和日志末尾，用简体中文回答：\
1) 最可能的原因（一两句，指出依据）；2) 用户可以做的处理步骤（编号，最多 5 步，具体可操作）；\
3) 是否建议改用其他部署方式或先用云端模型。不确定就直说不确定，不要编造路径、命令或版本号。总字数 300 字以内。";

/// 读日志末尾若干行。
pub fn log_tail(file: &std::path::Path, lines: usize) -> String {
    let Ok(s) = std::fs::read_to_string(file) else { return String::new() };
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

/// 最近修改的日志文件。
pub fn latest_log() -> Option<std::path::PathBuf> {
    std::fs::read_dir(paths::logs_dir())
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "log").unwrap_or(false))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

pub async fn diagnose(
    plan: &Plan,
    request: &serde_json::Value,
    events: &[Event],
    error: &str,
) -> Result<String> {
    // 用本地 agent 的模型：用户自带（BYOK），没配置时用 Radeon Arena 在线模型
    let t = crate::local_agent::target(plan).await?;
    let hw = tokio::task::spawn_blocking(crate::hw::detect)
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|h| serde_json::to_string(&h).unwrap_or_default())
        .unwrap_or_default();
    let steps: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            Event::Step(s) | Event::Log(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    let tail = latest_log().map(|p| log_tail(&p, 60)).unwrap_or_default();
    let user = format!(
        "硬件：{hw}\n部署请求：{request}\n执行步骤：\n{}\n错误：{error}\n日志末尾：\n{tail}",
        steps.join("\n")
    );
    let messages = serde_json::json!([
        {"role": "system", "content": SYSTEM},
        {"role": "user", "content": user}
    ]);
    let (m, _) = crate::local_agent::complete(&t, messages.as_array().map(|a| a.as_slice()).unwrap_or(&[]), None, None, 800).await?;
    let text = m["content"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        anyhow::bail!("模型返回为空");
    }
    Ok(text)
}
