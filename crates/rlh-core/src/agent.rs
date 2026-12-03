//! 部署 agent：执行 A2A 下发的搭建方法（radeonrun.plan/v1）。
//!
//! 规则（与 radeon-mcp 的 Skill 一致）：不改动、不增删步骤；执行前由用户确认（图形界面确认整份方案一次，命令行逐步确认）；
//! 出错把报错交回 A2A（report_issue），按返回的修复继续；结束时 report_result。
//! 本模块只负责“执行一步”和解析方案，确认交互放在 CLI / 前端。

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// 要执行的命令；为空表示需要用户手动完成的步骤
    #[serde(default)]
    pub run: String,
    #[serde(default)]
    pub expect: String,
    #[serde(default)]
    pub needs_admin: bool,
    /// Radeon Arena 对这条命令的风险标注：{level: high|medium, reasons: [...]}，方案一出来就展示
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<Value>,
}

/// 从 A2A 的结构化结果里取步骤（plan/v1 的 steps，或 fix/v1 的 steps/next_steps）。
pub fn steps_of(result: &Value) -> Vec<Step> {
    for key in ["steps", "next_steps", "fix_steps"] {
        if let Some(a) = result[key].as_array() {
            return a
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let run = match &s["run"] {
                        Value::String(x) => x.clone(),
                        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"),
                        _ => s["command"].as_str().unwrap_or_default().to_string(),
                    };
                    let needs_admin = s["needs_admin"].as_bool().unwrap_or(false) || (!cfg!(windows) && uses_sudo(&run));
                    Step {
                        id: s["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("s{}", i + 1)),
                        title: s["title"].as_str().unwrap_or_default().to_string(),
                        run,
                        expect: s["expect"].as_str().unwrap_or_default().to_string(),
                        needs_admin,
                        risk: s["risk"].is_object().then(|| s["risk"].clone()),
                    }
                })
                .collect();
        }
    }
    vec![]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fix {
    pub id: String,
    pub label: String,
    pub steps: Vec<Step>,
}

/// 从 radeonrun.fix/v1 取候选修复（最多 3 个，最可能的在前）。
pub fn fixes_of(result: &Value) -> Vec<Fix> {
    result["fixes"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(i, f)| Fix {
                    id: f["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("f{}", i + 1)),
                    label: f["label"].as_str().unwrap_or_default().to_string(),
                    steps: steps_of(f),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRun {
    pub step_id: String,
    pub ok: bool,
    pub exit_code: Option<i32>,
    /// stdout+stderr 末尾（最多 16KB）
    pub output: String,
    pub seconds: f64,
}

/// Linux 上命令里用了 sudo 的步骤按需要管理员处理（本程序没有终端，不能输入密码）。
/// 引号里的文字（提示语、echo 的内容）不算：如 `echo '请执行 sudo usermod …'` 本身不需要 root。
fn uses_sudo(run: &str) -> bool {
    let mut plain = String::with_capacity(run.len());
    let mut quote: Option<char> = None;
    for c in run.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None => plain.push(c),
        }
    }
    plain.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).any(|w| w == "sudo" || w == "pkexec")
}

#[cfg(windows)]
pub fn is_admin() -> bool {
    crate::proc::run_capture("net.exe", &["session"]).is_ok()
}

/// Linux：以 root 运行，或 sudo 不需要密码（`sudo -n true` 成功）。
#[cfg(not(windows))]
pub fn is_admin() -> bool {
    crate::proc::run_capture("id", &["-u"]).map(|u| u.trim() == "0").unwrap_or(false)
        || crate::proc::run_capture("sudo", &["-n", "true"]).is_ok()
}

fn tail(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let start = s.char_indices().map(|(i, _)| i).find(|&i| i >= s.len() - n).unwrap_or(0);
    format!("…{}", &s[start..])
}

fn head(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let end = s.char_indices().map(|(i, _)| i).take_while(|&i| i <= n).last().unwrap_or(0);
    &s[..end]
}

/// 进度条（curl、pip、huggingface 下载）用回车刷新同一行：每行只留最后一次刷新的内容。
pub fn clean_progress(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(64 * 1024));
    for line in text.split('\n') {
        let last = line.split('\r').rev().find(|x| !x.trim().is_empty()).unwrap_or("");
        out.push_str(last);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// 保留开头和结尾：开头常有出错原因或下载地址，结尾是最后的进度和报错。
pub fn head_and_tail(text: &str, head_n: usize, tail_n: usize) -> String {
    if text.len() <= head_n + tail_n + 64 {
        return text.to_string();
    }
    format!("{}\n…（中间省略 {} 字节）…\n{}", head(text, head_n), text.len() - head_n - tail_n, tail(text, tail_n).trim_start_matches('…'))
}

/// 检查这一步能否由本程序执行（不能时返回给用户看的原因）。
pub fn check_runnable(step: &Step) -> Result<()> {
    if step.run.trim().is_empty() {
        bail!("步骤 {} 没有可执行命令，需要手动完成：{}", step.id, step.title);
    }
    if step.needs_admin && !is_admin() {
        if cfg!(windows) {
            bail!("步骤 {} 需要管理员权限：请以管理员身份重新运行本程序，或手动执行该命令", step.id);
        }
        bail!("步骤 {} 需要 root 权限（sudo），本程序不能代您输入密码：请在终端手动执行该命令", step.id);
    }
    Ok(())
}

/// 正在执行的一步。输出写在文件里，执行期间可以随时看进度；结束或被终止后用 `finish` 取结果。
pub struct Running {
    pub step_id: String,
    child: tokio::process::Child,
    pid: Option<u32>,
    out_path: std::path::PathBuf,
    err_path: std::path::PathBuf,
    note: Option<String>,
    started: std::time::Instant,
}

fn read_tail(p: &std::path::Path, n: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(p) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > n {
        let _ = f.seek(SeekFrom::Start(len - n));
    }
    let mut b = Vec::new();
    let _ = f.read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

impl Running {
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// 到目前为止的输出字节数（标准输出和错误输出合计），用来判断有没有进展。
    pub fn output_bytes(&self) -> u64 {
        [&self.out_path, &self.err_path].iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum()
    }

    /// 最近的输出（进度条已合并），最多约 n 字节。
    pub fn peek(&self, n: usize) -> String {
        let out = clean_progress(&read_tail(&self.out_path, n as u64 * 4));
        let err = clean_progress(&read_tail(&self.err_path, n as u64 * 2));
        let text = if err.trim().is_empty() { out } else { format!("{out}\n[stderr]\n{err}") };
        tail(&text, n)
    }

    /// 等命令结束。
    pub async fn wait(&mut self) -> Result<std::process::ExitStatus> {
        Ok(self.child.wait().await?)
    }

    /// 命令已结束时返回退出状态。
    pub fn try_finished(&mut self) -> Result<Option<std::process::ExitStatus>> {
        Ok(self.child.try_wait()?)
    }

    /// 结束这一步启动的整棵进程树（下载、解压等子进程也一起结束）。
    pub async fn kill_tree(&mut self) {
        if let Some(pid) = self.pid {
            #[cfg(windows)]
            {
                let mut c = tokio::process::Command::new("taskkill.exe");
                c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
                c.creation_flags(0x0800_0000);
                let _ = c.status().await;
            }
            #[cfg(unix)]
            {
                // 启动时放进了单独的进程组（组号就是 pid）
                let _ = tokio::process::Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).status().await;
            }
        }
        let _ = self.child.kill().await;
    }

    /// 取结果并删掉输出文件。`stopped` 是被终止的原因（超时、卡住、用户停止），会写在输出最前面。
    pub fn finish(self, status: Option<std::process::ExitStatus>, stopped: Option<&str>) -> StepRun {
        let read = |p: &std::path::Path| {
            let b = std::fs::read(p).unwrap_or_default();
            let _ = std::fs::remove_file(p);
            clean_progress(&String::from_utf8_lossy(&b))
        };
        let (out, err) = (read(&self.out_path), read(&self.err_path));
        let mut text = String::new();
        let secs = self.started.elapsed().as_secs_f64();
        if let Some(why) = stopped {
            text.push_str(&format!("[已终止：{why}；已运行 {:.0} 秒]\n", secs));
        }
        if let Some(n) = &self.note {
            text.push_str(&format!("[{n}]\n"));
        }
        text.push_str(&out);
        if !err.trim().is_empty() {
            text.push_str("\n[stderr]\n");
            text.push_str(&err);
        }
        let ok = stopped.is_none() && status.map(|s| s.success()).unwrap_or(false);
        StepRun {
            step_id: self.step_id,
            ok,
            exit_code: status.and_then(|s| s.code()),
            output: head_and_tail(&text, 3 * 1024, 13 * 1024),
            seconds: (secs * 10.0).round() / 10.0,
        }
    }
}

/// 启动一步（不等它结束）。调用方必须已取得用户确认。Windows 用 PowerShell，其他系统用 bash。
/// `source` 是用户选的下载源（见 `net::blocked`）；None 表示照原地址执行。
pub async fn spawn_step(step: &Step, report: &crate::Reporter, source: Option<crate::net::Source>) -> Result<Running> {
    check_runnable(step)?;
    // 方案一律写 huggingface.co 地址；用户选了别的下载源时在这里改写
    let rw = crate::net::rewrite_downloads(&step.run, source.unwrap_or(crate::net::Source::HuggingFace)).await;
    if let Some(n) = &rw.note {
        report(crate::Event::Log(n.clone()));
    }
    let mut cmd = if cfg!(windows) {
        let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='Stop';\n{}", rw.run);
        let mut c = tokio::process::Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script]);
        // 本程序从 PowerShell 7 里启动时会继承它的模块路径，Windows PowerShell 5.1 就加载不了
        // Get-FileHash 等自带命令；去掉后由 powershell.exe 用自己的默认路径
        c.env_remove("PSModulePath");
        c
    } else {
        let mut c = tokio::process::Command::new("bash");
        c.args(["-lc", &rw.run]);
        c
    };
    // curl、git、pip 等不读 Windows 的系统代理设置：把系统代理交给它们（本机地址不走代理）
    for (k, v) in crate::net::proxy_env() {
        cmd.env(k, v);
    }
    for (k, v) in &rw.env {
        cmd.env(k, v);
    }
    // 输出写到临时文件而不是管道：命令里后台启动的服务（Start-Process、nohup … &）会继承输出句柄，
    // 用管道时要等服务退出才读得到结尾，这一步就永远不结束。这里只等命令本身退出。
    let dir = crate::paths::home().join("step-logs");
    std::fs::create_dir_all(&dir)?;
    let tag = format!("{}-{}", std::process::id(), crate::state::now());
    let (out_path, err_path) = (dir.join(format!("{tag}-{}.out", step.id)), dir.join(format!("{tag}-{}.err", step.id)));
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(&out_path)?)
        .stderr(std::fs::File::create(&err_path)?)
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    report(crate::Event::Step(format!("执行 {}：{}", step.id, step.title)));
    let child = cmd.spawn()?;
    Ok(Running { step_id: step.id.clone(), pid: child.id(), child, out_path, err_path, note: rw.note, started: std::time::Instant::now() })
}

/// 执行一步并等它结束；`timeout` 为 None 时不限时间，到时间就结束整棵进程树。
pub async fn run_step(step: &Step, timeout: Option<Duration>, report: &crate::Reporter, source: Option<crate::net::Source>) -> Result<StepRun> {
    let mut r = spawn_step(step, report, source).await?;
    let status = match timeout {
        None => Some(r.child.wait().await?),
        Some(t) => match tokio::time::timeout(t, r.child.wait()).await {
            Ok(s) => Some(s?),
            Err(_) => {
                r.kill_tree().await;
                None
            }
        },
    };
    let why = status.is_none().then(|| format!("超过 {} 秒未结束", timeout.map(|t| t.as_secs()).unwrap_or(0)));
    let run = r.finish(status, why.as_deref());
    for line in run.output.lines().rev().take(20).collect::<Vec<_>>().into_iter().rev() {
        report(crate::Event::Log(line.to_string()));
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn runs_steps() {
        let rep = crate::noop_reporter();
        let t = Some(std::time::Duration::from_secs(60));
        let ok = super::Step { id: "s1".into(), title: "ok".into(), run: "echo 中文ok".into(), expect: String::new(), needs_admin: false, risk: None };
        let r = super::run_step(&ok, t, &rep, None).await.unwrap();
        assert!(r.ok && r.output.contains("中文ok"), "{r:?}");
        let bad = super::Step { run: "exit 3".into(), ..ok.clone() };
        let r = super::run_step(&bad, t, &rep, None).await.unwrap();
        assert!(!r.ok && r.exit_code == Some(3), "{r:?}");
        // 命令里后台启动的长期进程不能让这一步卡住
        let bg = if cfg!(windows) {
            "Start-Process -WindowStyle Hidden -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep 30'; 'started'"
        } else {
            "nohup sleep 30 >/dev/null 2>&1 & echo started"
        };
        let t0 = std::time::Instant::now();
        let r = super::run_step(&super::Step { run: bg.into(), ..ok.clone() }, t, &rep, None).await.unwrap();
        assert!(r.ok && r.output.contains("started") && t0.elapsed().as_secs() < 20, "{r:?}");
        let manual = super::Step { run: String::new(), ..ok };
        assert!(super::run_step(&manual, t, &rep, None).await.is_err());
    }

    #[test]
    fn parse_steps() {
        let v = serde_json::json!({"schema":"radeonrun.plan/v1","steps":[
            {"id":"s1","title":"a","run":"echo 1","expect":"1"},
            {"title":"b","run":["echo 2","echo 3"],"needs_admin":true}]});
        let s = super::steps_of(&v);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].id, "s2");
        assert_eq!(s[1].run, "echo 2\necho 3");
        assert!(s[1].needs_admin);
        let r = serde_json::json!({"steps": [{"title": "a", "run": "rm -rf x",
            "risk": {"level": "high", "reasons": ["递归删除文件或目录"]}}, {"title": "b", "run": "echo"}]});
        let s = super::steps_of(&r);
        assert_eq!(s[0].risk.as_ref().unwrap()["level"], "high");
        assert!(s[1].risk.is_none() && !serde_json::to_string(&s[1]).unwrap().contains("risk"));
    }

    #[test]
    fn sudo_words() {
        assert!(super::uses_sudo("sudo apt install -y rocminfo"));
        assert!(super::uses_sudo("echo ok && sudo usermod -aG render $USER"));
        assert!(!super::uses_sudo("echo pseudocode; ls ~/sudoers-notes"));
        assert!(!super::uses_sudo("docker info || { echo '请执行 sudo usermod -aG docker $USER'; exit 1; }"));
        assert!(super::uses_sudo("echo \"x\" && sudo apt install -y git"));
    }
}
