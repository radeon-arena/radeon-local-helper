//! 图形界面启动器（开始菜单“AMD Local LLM Helper”）：没有本地服务就在后台启动 `alh serve`，
//! 然后用 Edge 应用窗口打开界面（没有 Edge 时用默认浏览器）。界面本身由本地服务提供（/ui），
//! 前后端分离：界面只调用本地服务接口。
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::time::Duration;

async fn healthy(url: &str) -> bool {
    reqwest::Client::new()
        .get(format!("{url}/api/v1/health"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn alh_exe() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("alh.exe"))).unwrap_or_else(|| "alh.exe".into())
}

fn edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|base| PathBuf::from(base).join("Microsoft").join("Edge").join("Application").join("msedge.exe"))
        .find(|p| p.exists())
}

fn message(text: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("mshta.exe")
            .arg(format!("javascript:alert('{}');close()", text.replace('\'', " ")))
            .spawn();
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        message(&format!("AMD Local LLM Helper 启动失败：{e:#}"));
    }
}

async fn run() -> anyhow::Result<()> {
    let mut d = alh_server::read_discovery();
    let ok = match &d {
        Some(x) => healthy(&x.url).await,
        None => false,
    };
    if !ok {
        let _ = std::fs::remove_file(alh_server::discovery_file());
        let exe = alh_exe();
        let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let log = alh_core::paths::logs_dir().join("serve.log");
        alh_core::proc::spawn_detached(&exe, &["serve".to_string()], &dir, &[], &log)?;
        d = None;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if let Some(x) = alh_server::read_discovery() {
                if healthy(&x.url).await {
                    d = Some(x);
                    break;
                }
            }
        }
    }
    let d = d.ok_or_else(|| anyhow::anyhow!("本地服务没有启动"))?;
    let url = format!("{}/ui#token={}", d.url, d.token);
    // 安装测试用：只确保本地服务在运行，不弹窗口
    if std::env::var("ALH_GUI_NO_WINDOW").is_ok() {
        return Ok(());
    }
    match edge() {
        Some(edge) => {
            std::process::Command::new(edge)
                .arg(format!("--app={url}"))
                .arg("--window-size=1100,820")
                .spawn()?;
        }
        None => {
            std::process::Command::new("cmd").args(["/c", "start", "", &url]).spawn()?;
        }
    }
    Ok(())
}
