//! 图形界面启动器（开始菜单“AMD Local LLM Helper”）：没有本地服务就在后台启动 `alh serve`，
//! 然后用 Edge 应用窗口打开界面（没有 Edge 时用默认浏览器）。界面本身由本地服务提供（/ui），
//! 前后端分离：界面只调用本地服务接口。
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::time::Duration;

async fn healthy(url: &str) -> bool {
    reqwest::Client::builder().no_proxy().build().unwrap_or_default()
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

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
}

/// 窗口大小和位置：横向 16:10，最大 1280×800，不超过屏幕的 85%，居中。
fn window_rect() -> (i32, i32, i32, i32) {
    #[cfg(windows)]
    let (sw, sh) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    #[cfg(not(windows))]
    let (sw, sh) = (1920, 1080);
    let (sw, sh) = if sw > 0 && sh > 0 { (sw, sh) } else { (1920, 1080) };
    let mut w = 1280.min(sw * 85 / 100);
    let mut h = w * 10 / 16;
    if h > sh * 85 / 100 {
        h = sh * 85 / 100;
        w = h * 16 / 10;
    }
    (w, h, (sw - w) / 2, (sh - h) / 3)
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
            // 用独立的浏览器配置目录：不沿用用户 Edge 记住的窗口大小，也不混入用户的浏览数据
            let (w, h, x, y) = window_rect();
            let profile = alh_core::paths::home().join("webview");
            std::process::Command::new(edge)
                .arg(format!("--app={url}"))
                .arg(format!("--user-data-dir={}", profile.display()))
                .arg(format!("--window-size={w},{h}"))
                .arg(format!("--window-position={x},{y}"))
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .spawn()?;
        }
        None => {
            std::process::Command::new("cmd").args(["/c", "start", "", &url]).spawn()?;
        }
    }
    Ok(())
}
