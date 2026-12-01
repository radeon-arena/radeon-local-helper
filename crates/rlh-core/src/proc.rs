//! 进程启动与停止。一律用“程序 + 参数数组”启动，不经 shell 拼字符串。

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 启动一个与本程序脱离的后台进程，标准输出和错误写入日志文件，返回 PID。
pub fn spawn_detached(
    program: &Path,
    args: &[String],
    cwd: &Path,
    env: &[(String, String)],
    log_file: &Path,
) -> Result<u32> {
    if let Some(dir) = log_file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let out = std::fs::File::create(log_file)
        .with_context(|| format!("创建日志文件失败：{}", log_file.display()))?;
    let err = out.try_clone()?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    for (k, v) in env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        // Windows 会把所有可继承句柄传给子进程；调用方（终端、界面）的输出管道若被
        // 常驻服务继承，调用方会一直等到服务退出。启动前先取消这几个句柄的继承标志。
        disable_std_handle_inheritance();
    }
    #[cfg(unix)]
    {
        // 放进独立的进程组：关掉启动它的终端或按 Ctrl+C 时不会一起结束
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = cmd
        .spawn()
        .with_context(|| format!("启动失败：{}", program.display()))?;
    Ok(child.id())
}

#[cfg(windows)]
fn disable_std_handle_inheritance() {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: 只读取并修改本进程自己的标准句柄标志。
        unsafe {
            let h = GetStdHandle(which);
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// 结束进程及其子进程（Windows 用 taskkill /T）。
pub fn kill_tree(pid: u32) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let status = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !status.success() {
            anyhow::bail!("taskkill 返回 {status}（进程 {pid} 可能已退出）");
        }
    }
    #[cfg(not(windows))]
    {
        let status = Command::new("kill").args(["-TERM", &pid.to_string()]).status()?;
        if !status.success() {
            anyhow::bail!("kill 返回 {status}");
        }
    }
    Ok(())
}

/// 进程的可执行文件路径和命令行（部署记录用，移除时据此核对进程）。查不到的项为空。
pub fn process_info(pid: u32) -> (String, String) {
    #[cfg(windows)]
    {
        let script = format!(
            "$p = Get-CimInstance Win32_Process -Filter 'ProcessId={pid}' -ErrorAction SilentlyContinue; \
             if ($p) {{ \"$($p.ExecutablePath)`n$($p.CommandLine)\" }}"
        );
        let out = run_capture("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &script]).unwrap_or_default();
        let mut it = out.trim_end().splitn(2, '\n');
        let exe = it.next().unwrap_or("").trim().to_string();
        (exe, it.next().unwrap_or("").trim().to_string())
    }
    #[cfg(not(windows))]
    {
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let cmd = std::fs::read(format!("/proc/{pid}/cmdline"))
            .map(|b| String::from_utf8_lossy(&b).split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        (exe, cmd)
    }
}

/// 在本机监听某个 TCP 端口的进程：(PID, 进程名)。查不到返回 None。
pub fn port_owner(port: u16) -> Option<(u32, String)> {
    #[cfg(windows)]
    {
        let script = format!(
            "$c = Get-NetTCPConnection -State Listen -LocalPort {port} -ErrorAction SilentlyContinue | Select-Object -First 1; \
             if ($c) {{ $p = Get-Process -Id $c.OwningProcess -ErrorAction SilentlyContinue; \"$($c.OwningProcess) $($p.ProcessName)\" }}"
        );
        let out = run_capture("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &script]).ok()?;
        let line = out.trim();
        let (pid, name) = line.split_once(' ').unwrap_or((line, ""));
        let pid: u32 = pid.trim().parse().ok()?;
        (pid > 0).then(|| (pid, name.trim().to_string()))
    }
    #[cfg(not(windows))]
    {
        // 先用 ss（iproute2，多数发行版自带），没有再用 lsof
        if let Some(r) = run_capture("ss", &["-ltnpH", &format!("sport = :{port}")]).ok().as_deref().and_then(parse_ss) {
            return Some(r);
        }
        let out = run_capture("lsof", &["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpc"]).ok()?;
        let mut pid = None;
        let mut name = String::new();
        for l in out.lines() {
            if let Some(p) = l.strip_prefix('p') {
                pid = pid.or(p.parse().ok());
            } else if let Some(c) = l.strip_prefix('c') {
                if name.is_empty() {
                    name = c.to_string();
                }
            }
        }
        pid.filter(|p| *p > 0).map(|p| (p, name))
    }
}

/// `ss -ltnpH` 一行里的 `users:(("名称",pid=123,fd=3))`。
#[cfg(not(windows))]
fn parse_ss(out: &str) -> Option<(u32, String)> {
    let u = out.lines().find_map(|l| l.split_once("users:((\"").map(|x| x.1))?;
    let (name, rest) = u.split_once('"')?;
    let pid: u32 = rest.split_once("pid=")?.1.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    (pid > 0).then(|| (pid, name.to_string()))
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn parses_ss() {
        let l = r#"LISTEN 0 512 127.0.0.1:13406 0.0.0.0:* users:(("llama-server",pid=4321,fd=3))"#;
        assert_eq!(super::parse_ss(l), Some((4321, "llama-server".into())));
        assert_eq!(super::parse_ss("LISTEN 0 512 127.0.0.1:13406 0.0.0.0:*"), None);
    }
}

/// 从 preferred 开始找一个本机可绑定的端口。
pub fn free_port(preferred: u16) -> u16 {
    for p in preferred..preferred.saturating_add(50) {
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    0
}

/// 隐藏窗口运行一个短命令并取输出（用于检测）。
pub fn run_capture(program: &str, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().with_context(|| format!("运行 {program} 失败"))?;
    if !out.status.success() {
        anyhow::bail!(
            "{program} 返回 {}：{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 用系统默认浏览器打开网址（只接受 https）。
pub fn open_url(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        anyhow::bail!("只打开 https 地址");
    }
    #[cfg(windows)]
    {
        Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn()?;
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open").arg(url).spawn()?;
    }
    Ok(())
}
