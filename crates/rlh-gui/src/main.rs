//! 图形界面启动器（开始菜单／应用菜单“Radeon Deploy Helper”）：没有本地服务就在后台启动 `rlh serve`，
//! 然后用应用窗口打开界面（Windows 用 Edge；Linux 用已装的 Chrome、Chromium、Edge 或 Brave；
//! 都没有时用默认浏览器）。界面本身由本地服务提供（/ui），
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

fn rlh_exe() -> PathBuf {
    let name = rlh_core::paths::exe_name("rlh");
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(&name))).unwrap_or_else(|| name.into())
}

/// 能开应用窗口（--app）的浏览器。
#[cfg(windows)]
fn app_browser() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|base| PathBuf::from(base).join("Microsoft").join("Edge").join("Application").join("msedge.exe"))
        .find(|p| p.exists())
}

#[cfg(not(windows))]
fn app_browser() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "microsoft-edge-stable", "brave-browser"]
        .iter()
        .find_map(|name| std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()))
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
}

/// 应用窗口的标题栏由浏览器按页面标题和页面图标来画，界面把这两样留空了（程序内左上角已有标志和名称）。
/// 任务栏和 Alt+Tab 读的是窗口在系统里登记的名称和图标，这里直接给窗口补上；
/// 浏览器之后改回去的话再补一次。图标属于本进程，所以要一直等到窗口关掉才退出。
#[cfg(windows)]
mod taskbar {
    use std::time::{Duration, Instant};

    const NAME: &str = "Radeon Deploy Helper";

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
        fn GetClassNameW(hwnd: isize, buf: *mut u16, max: i32) -> i32;
        fn GetWindowTextW(hwnd: isize, buf: *mut u16, max: i32) -> i32;
        fn SetWindowTextW(hwnd: isize, text: *const u16) -> i32;
        fn IsWindow(hwnd: isize) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn LoadImageW(inst: isize, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> isize;
        fn SendMessageTimeoutW(hwnd: isize, msg: u32, wparam: usize, lparam: isize, flags: u32, timeout: u32, result: *mut usize) -> isize;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    const WM_GETICON: u32 = 0x007F;
    const WM_SETICON: u32 = 0x0080;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;

    fn text(hwnd: isize) -> String {
        let mut b = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, b.as_mut_ptr(), b.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }

    fn class(hwnd: isize) -> String {
        let mut b = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, b.as_mut_ptr(), b.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }

    extern "system" fn collect(hwnd: isize, lparam: isize) -> i32 {
        let out = unsafe { &mut *(lparam as *mut Vec<isize>) };
        if unsafe { IsWindowVisible(hwnd) } != 0 && class(hwnd).starts_with("Chrome_WidgetWin") {
            out.push(hwnd);
        }
        1
    }

    /// 我们的窗口：标题是界面留的那个不可见字符，或者页面还没载入时显示的本地服务地址。
    fn ours(hwnd: isize, host: &str) -> bool {
        let t = text(hwnd);
        t == "\u{200E}" || t.starts_with(host)
    }

    fn icon(hwnd: isize, which: usize) -> usize {
        let mut r = 0usize;
        unsafe { SendMessageTimeoutW(hwnd, WM_GETICON, which, 0, SMTO_ABORTIFHUNG, 500, &mut r) };
        r
    }

    fn apply(hwnd: isize, name: &[u16], small: isize, big: isize) {
        if text(hwnd) != NAME {
            unsafe { SetWindowTextW(hwnd, name.as_ptr()) };
        }
        for (which, h) in [(0usize, small), (1usize, big)] {
            if h != 0 && icon(hwnd, which) != h as usize {
                let mut r = 0usize;
                unsafe { SendMessageTimeoutW(hwnd, WM_SETICON, which, h, SMTO_ABORTIFHUNG, 500, &mut r) };
            }
        }
    }

    /// `host` 是本地服务地址去掉 http:// 的部分。等窗口出现（最多 30 秒），之后守到窗口都关掉。
    pub fn keep(host: &str) {
        let name: Vec<u16> = NAME.encode_utf16().chain(std::iter::once(0)).collect();
        // 图标取自本程序的资源（build.rs 嵌入的 rlh.ico，资源号 1）
        let (small, big) = unsafe {
            let m = GetModuleHandleW(std::ptr::null());
            let id = 1usize as *const u16;
            (
                LoadImageW(m, id, 1, GetSystemMetrics(49), GetSystemMetrics(50), 0),
                LoadImageW(m, id, 1, GetSystemMetrics(11), GetSystemMetrics(12), 0),
            )
        };
        let start = Instant::now();
        let mut mine: Vec<isize> = Vec::new();
        let mut seen = false;
        loop {
            let mut all: Vec<isize> = Vec::new();
            unsafe { EnumWindows(collect, &mut all as *mut Vec<isize> as isize) };
            for h in all {
                if !mine.contains(&h) && ours(h, host) {
                    mine.push(h);
                }
            }
            mine.retain(|h| unsafe { IsWindow(*h) } != 0);
            for h in &mine {
                apply(*h, &name, small, big);
            }
            seen |= !mine.is_empty();
            let age = start.elapsed();
            if mine.is_empty() && (seen || age > Duration::from_secs(30)) {
                return;
            }
            // 刚打开时浏览器会连着改几次标题和图标，查得勤一些
            std::thread::sleep(Duration::from_millis(if age < Duration::from_secs(15) { 150 } else { 1000 }));
        }
    }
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
    {
        eprintln!("{text}");
        // 从应用菜单打开时看不到终端：有图形对话框工具就弹出来
        let shown = std::process::Command::new("zenity").args(["--error", "--no-wrap", "--text", text]).spawn().is_ok()
            || std::process::Command::new("kdialog").args(["--error", text]).spawn().is_ok();
        if !shown {
            let _ = std::process::Command::new("notify-send").args(["Radeon Deploy Helper", text]).spawn();
        }
    }
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        message(&format!("Radeon Deploy Helper 启动失败：{e:#}"));
    }
}

async fn run() -> anyhow::Result<()> {
    let mut d = rlh_server::read_discovery();
    let ok = match &d {
        Some(x) => healthy(&x.url).await,
        None => false,
    };
    if !ok {
        let _ = std::fs::remove_file(rlh_server::discovery_file());
        let exe = rlh_exe();
        let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let log = rlh_core::paths::logs_dir().join("serve.log");
        rlh_core::proc::spawn_detached(&exe, &["serve".to_string()], &dir, &[], &log)?;
        d = None;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if let Some(x) = rlh_server::read_discovery() {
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
    if std::env::var("RLH_GUI_NO_WINDOW").is_ok() {
        return Ok(());
    }
    match app_browser() {
        Some(browser) => {
            // 用独立的浏览器配置目录：不沿用用户浏览器记住的窗口大小，也不混入用户的浏览数据。
            // Snap 版 Chromium 不能用 ~/.local 下的目录，只能用用户自己的配置
            let (w, h, x, y) = window_rect();
            let profile = rlh_core::paths::home().join("webview");
            let mut c = std::process::Command::new(&browser);
            c.arg(format!("--app={url}"));
            if !browser.starts_with("/snap/") {
                c.arg(format!("--user-data-dir={}", profile.display()));
            }
            c.arg(format!("--window-size={w},{h}"))
                .arg(format!("--window-position={x},{y}"))
                .arg("--no-first-run")
                .arg("--no-default-browser-check");
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                c.process_group(0);
            }
            c.spawn()?;
            #[cfg(windows)]
            {
                let host = d.url.trim_start_matches("http://").to_string();
                let _ = tokio::task::spawn_blocking(move || taskbar::keep(&host)).await;
            }
        }
        None => {
            #[cfg(windows)]
            std::process::Command::new("cmd").args(["/c", "start", "", &url]).spawn()?;
            #[cfg(not(windows))]
            std::process::Command::new("xdg-open").arg(&url).spawn()?;
        }
    }
    Ok(())
}
