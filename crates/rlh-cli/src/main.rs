//! rlh：Radeon 部署助手（Radeon Deploy Helper）命令行原型。桌面界面以后复用同一个 rlh-core。

use rlh_core::plan::Plan;
use rlh_core::deploy::{self, DeployRequest};
use rlh_core::{hw, Event, Reporter};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "rlh", about = "Radeon 部署助手：本地大模型一键部署（原型）")]
struct Cli {
    /// 方案文件（默认用内置方案；以后由 A2A 下发）
    #[arg(long, global = true)]
    plan: Option<PathBuf>,
    /// 输出 JSON
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 检测本机硬件
    Detect,
    /// 列出可选的部署方式和模型
    Options,
    /// 部署
    Deploy {
        /// 部署方式：lemonade（推荐）/ llamacpp-vulkan / llamacpp-cpu
        #[arg(long, default_value = "lemonade")]
        framework: String,
        /// 模型 id（见 options）
        #[arg(long)]
        model: String,
        /// Lemonade 路径下的 llama.cpp 后端：vulkan / rocm / cpu / auto
        #[arg(long, default_value = "vulkan")]
        backend: String,
        #[arg(long)]
        port: Option<u16>,
    },
    /// 查看已部署的服务
    Status,
    /// 启动本地服务接口（给桌面界面、Cherry Studio 等前端调用）
    Serve {
        /// 端口，默认从 13400 起找空闲端口
        #[arg(long)]
        port: Option<u16>,
    },
    /// 登录（使用本程序必须先登录）：默认打开浏览器用 GitHub 登录 Radeon Arena 并授权本机；也可 --email 发验证码、--code 校验
    Login {
        #[arg(long)]
        email: Option<String>,
        #[arg(long)]
        code: Option<String>,
        /// 不自动打开浏览器，只显示地址
        #[arg(long)]
        no_browser: bool,
    },
    /// 退出登录（在 Radeon Arena 撤销本机授权；与 radeon-mcp 共用登录，一起退出）
    Logout,
    /// 查看登录状态
    Whoami,
    /// 在线模型（Radeon Arena 端点，登录后可用）
    Cloud {
        #[command(subcommand)]
        cmd: CloudCmd,
    },
    /// Radeon Arena A2A：要方案、问问题、排障、按方案部署（本程序作为部署 agent）
    Arena {
        #[command(subcommand)]
        cmd: ArenaCmd,
    },
    /// 只停止本地服务接口（rlh serve），不动已部署的模型服务
    Shutdown,
    /// 停止服务
    Stop {
        /// 只停这个部署方式；不填则全部停止（含本地服务接口）
        #[arg(long)]
        framework: Option<String>,
    },
}

#[derive(Subcommand)]
enum CloudCmd {
    /// 列出可用的在线模型
    Models,
    /// 问在线模型一句话（测试用）
    Chat {
        message: String,
        #[arg(long)]
        model: Option<String>,
    },
}

#[derive(Subcommand)]
enum ArenaCmd {
    /// 显示将发给 A2A 的本机配置（已脱敏）
    Profile,
    /// 一条龙：说需求 → 回答追问 → 逐步确认执行 → 出错自动调用 A2A → 回报结果
    Run {
        /// 需求原文，例如“部署一个能写代码的模型”
        need: String,
    },
    /// 只要方案，不执行
    Start { need: String },
    /// 回答追问或要求修改方案
    Answer {
        #[arg(long)]
        session: String,
        text: String,
    },
    /// 上报某一步的报错，拿回修复办法
    Issue {
        #[arg(long)]
        session: String,
        #[arg(long)]
        step: String,
        error_text: String,
    },
    /// 结束会话并回报结果
    Result {
        #[arg(long)]
        session: String,
        #[arg(long)]
        success: bool,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// 查看会话当前状态
    Status {
        #[arg(long)]
        session: String,
    },
    /// 问 AMD GPU / ROCm / Ryzen AI 相关问题
    Ask { question: String },
}

fn print_reply(r: &rlh_core::arena::Reply, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(r).unwrap_or_default());
        return;
    }
    println!("\n[会话 {}｜{}｜{}]", r.session_id, r.state, r.schema());
    if !r.summary.trim().is_empty() {
        println!("{}", r.summary.trim());
    }
    for k in ["title", "summary", "diagnosis"] {
        if let Some(t) = r.result[k].as_str() {
            if !r.summary.contains(t) {
                println!("{t}");
            }
        }
    }
    for (i, f) in rlh_core::agent::fixes_of(&r.result).iter().enumerate() {
        println!("\n  修复 {}：{}", i + 1, f.label);
        for s in &f.steps {
            println!("    - {}", s.title);
            for l in s.run.lines() {
                println!("        {l}");
            }
        }
    }
    if let Some(ns) = r.result["notes"].as_array() {
        for n in ns.iter().filter_map(|n| n.as_str()) {
            println!("  注意：{n}");
        }
    }
    if let Some(qs) = r.result["questions"].as_array() {
        for (i, q) in qs.iter().enumerate() {
            let t = q.as_str().map(str::to_string).or_else(|| q["text"].as_str().map(str::to_string)).or_else(|| q["question"].as_str().map(str::to_string)).unwrap_or_else(|| q.to_string());
            println!("  问题 {}：{t}", i + 1);
        }
    }
    for s in rlh_core::agent::steps_of(&r.result) {
        println!("\n  [{}] {}{}", s.id, s.title, if s.needs_admin { "（需要管理员）" } else { "" });
        for l in s.run.lines() {
            println!("      {l}");
        }
        if !s.expect.is_empty() {
            println!("      期望：{}", s.expect);
        }
    }
    if let Some(a) = r.result["answer"].as_str() {
        println!("\n{a}");
    }
    if !r.result["endpoint"].is_null() {
        println!("\n  端点：{}", r.result["endpoint"]);
    }
}

/// 要从 Hugging Face 下载而本机连不上时，请用户选下载源；不用问时返回 None（照原地址）。
async fn choose_source(run: &str) -> Result<Option<rlh_core::net::Source>> {
    use rlh_core::net::Source;
    let Some(reach) = rlh_core::net::blocked(run).await else { return Ok(None) };
    let state = |h: &str| if reach.iter().any(|(x, ok)| *x == h && *ok) { "可连接" } else { "连不上" };
    eprintln!("本机连不上 huggingface.co。这一步要下载模型文件，请选择下载源：");
    eprintln!("  1. hf-mirror.com（社区镜像，{}）", state("hf-mirror.com"));
    eprintln!("  2. 魔搭 modelscope.cn（同名仓库的同一文件，{}）", state("modelscope.cn"));
    eprintln!("  3. 仍用 huggingface.co（例如您已配好代理）");
    loop {
        match prompt("选择 [1/2/3]：")?.as_str() {
            "1" => return Ok(Some(Source::HfMirror)),
            "2" => return Ok(Some(Source::ModelScope)),
            "3" => return Ok(Some(Source::HuggingFace)),
            _ => {}
        }
    }
}

fn prompt(msg: &str) -> Result<String> {
    use std::io::Write;
    eprint!("{msg}");
    std::io::stderr().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

/// 按 A2A 方案逐步执行：每步确认；失败时调用 A2A，按修复办法执行后重试，每步最多 3 次。
async fn arena_run(c: &rlh_core::arena::Client, profile: serde_json::Value, need: &str, json: bool) -> Result<()> {
    use rlh_core::agent;
    eprintln!("正在向 Radeon Arena 要方案（可能需要几分钟，A2A 会先调研）……");
    let mut r = c.start(profile.clone(), need).await?;
    print_reply(&r, json);
    let sid = r.session_id.clone();
    while agent::steps_of(&r.result).is_empty() {
        if r.state == "failed" || r.state == "canceled" || r.state == "rejected" {
            anyhow::bail!("A2A 没有给出方案");
        }
        let a = prompt("\n请回答（直接回车退出）：")?;
        if a.is_empty() {
            eprintln!("已退出。会话号 {sid}，可用 rlh arena answer --session {sid} 继续。");
            return Ok(());
        }
        r = c.answer(&sid, &a, profile.clone()).await?;
        print_reply(&r, json);
    }
    loop {
        let a = prompt("\n按此方案开始执行吗？[y 执行 / 输入修改意见 / 回车退出]：")?;
        if a.is_empty() {
            eprintln!("已退出，未执行任何步骤。会话号 {sid}。");
            return Ok(());
        }
        if a.eq_ignore_ascii_case("y") {
            break;
        }
        r = c.answer(&sid, &a, profile.clone()).await?;
        print_reply(&r, json);
    }
    let plan_steps = agent::steps_of(&r.result);
    let endpoint = r.result["endpoint"].clone();
    let rep = reporter();
    let timeout = std::time::Duration::from_secs(3600);
    for step in &plan_steps {
        let mut attempt = 0;
        loop {
            attempt += 1;
            eprintln!("\n━━ [{}] {}", step.id, step.title);
            for l in step.run.lines() {
                eprintln!("   {l}");
            }
            if !step.expect.is_empty() {
                eprintln!("   期望：{}", step.expect);
            }
            if step.run.trim().is_empty() {
                prompt("这一步需要手动完成，完成后回车：")?;
                break;
            }
            let a = prompt("执行这一步？[y 执行 / s 跳过（已手动完成）/ q 退出]：")?;
            if a.eq_ignore_ascii_case("s") {
                break;
            }
            if !a.eq_ignore_ascii_case("y") {
                eprintln!("已退出。会话号 {sid}。");
                return Ok(());
            }
            let source = choose_source(&step.run).await?;
            let err = match agent::run_step(step, timeout, &rep, source).await {
                Ok(run) if run.ok => {
                    eprintln!("✅ 完成（{} 秒）", run.seconds);
                    break;
                }
                Ok(run) => format!("exit={:?}\n{}", run.exit_code, run.output),
                Err(e) => format!("{e:#}"),
            };
            eprintln!("❌ 失败，正在调用 Radeon Arena A2A 分析……");
            let fix = c.report_issue(&sid, &step.id, &err, profile.clone()).await?;
            print_reply(&fix, json);
            let fixes = agent::fixes_of(&fix.result);
            if !fixes.is_empty() {
                let a = prompt(&format!("采用哪个修复？[1-{} / 回车不采用]：", fixes.len()))?;
                if let Some(f) = a.parse::<usize>().ok().and_then(|i| fixes.get(i.wrapping_sub(1))) {
                    for s in &f.steps {
                        eprintln!("\n  修复步骤：{}", s.title);
                        for l in s.run.lines() {
                            eprintln!("     {l}");
                        }
                        if s.run.trim().is_empty() {
                            prompt("  这一步需要手动完成，完成后回车：")?;
                            continue;
                        }
                        if prompt("  执行？[y/n]：")?.eq_ignore_ascii_case("y") {
                            let source = choose_source(&s.run).await?;
                            match agent::run_step(s, timeout, &rep, source).await {
                                Ok(run) => eprintln!("  {}（{} 秒）", if run.ok { "✅ 完成" } else { "❌ 失败" }, run.seconds),
                                Err(e) => eprintln!("  ❌ {e:#}"),
                            }
                        }
                    }
                }
            }
            if attempt >= 3 {
                eprintln!("这一步已重试 3 次，先停下。会话号 {sid}。");
                c.report_result(&sid, false, &format!("step {} failed 3 times", step.id), profile.clone()).await.ok();
                return Ok(());
            }
            eprintln!("重试这一步。");
        }
    }
    if !endpoint.is_null() {
        println!("\n端点：{endpoint}");
    }
    let ok = prompt("\n部署是否可用？[y/n]：")?.eq_ignore_ascii_case("y");
    let note = prompt("备注（可空）：")?;
    let fin = c.report_result(&sid, ok, &note, profile.clone()).await?;
    print_reply(&fin, json);
    Ok(())
}

/// 停止本地服务接口（rlh serve）：按发现文件请求 /shutdown，不响应则结束该进程。
async fn stop_daemon() {
    let Some(d) = rlh_server::read_discovery() else { return };
    let ok = reqwest::Client::builder().no_proxy().build().unwrap_or_default()
        .post(format!("{}/api/v1/shutdown", d.url))
        .bearer_auth(&d.token)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    if !ok && d.pid != std::process::id() {
        let _ = rlh_core::proc::kill_tree(d.pid);
        let _ = std::fs::remove_file(rlh_server::discovery_file());
    }
    println!("已停止本地服务接口");
}

fn display_name(w: &rlh_core::arena::Whoami) -> String {
    w.detail
        .as_ref()
        .and_then(|d| d["user"]["display_name"].as_str())
        .unwrap_or("")
        .to_string()
}

fn reporter() -> Reporter {
    Arc::new(|e| match e {
        Event::Step(s) => eprintln!("\n▶ {s}"),
        Event::Log(s) => eprintln!("  {s}"),
        Event::Progress { what, done, total } => {
            if total > 0 {
                eprint!("\r  {what}: {:.1}/{:.1} MB ({:.0}%)   ", done as f64 / 1e6, total as f64 / 1e6, done as f64 * 100.0 / total as f64);
            } else {
                eprint!("\r  {what}: {:.1} MB   ", done as f64 / 1e6);
            }
        }
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let plan = match &cli.plan {
        Some(p) => Plan::from_file(p)?,
        None => Plan::builtin()?,
    };
    match cli.cmd {
        Cmd::Detect => {
            let h = hw::detect()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&h)?);
            } else {
                println!("系统：{}", h.os);
                println!("CPU：{}", h.cpu.as_deref().unwrap_or("未知"));
                println!("内存：{} GB", h.ram_gb.map(|v| v.to_string()).unwrap_or("未知".into()));
                for g in &h.gpus {
                    println!(
                        "显卡：{}（{} {}:{}，驱动 {}）",
                        g.name,
                        g.vendor,
                        g.vendor_id.as_deref().unwrap_or("?"),
                        g.device_id.as_deref().unwrap_or("?"),
                        g.driver_version.as_deref().unwrap_or("?")
                    );
                }
                if !h.has_amd_gpu() {
                    println!("提示：没有检测到 AMD 显卡。");
                }
            }
        }
        Cmd::Options => {
            if cli.json {
                println!("{}", serde_json::json!({"frameworks": plan.frameworks, "models": plan.models}));
            } else {
                println!("方案来源：{}\n\n部署方式：", plan.source);
                for f in &plan.frameworks {
                    let tag = if f.status == "supported" { "" } else { "（即将支持）" };
                    let rec = if f.recommended { " ★推荐" } else { "" };
                    println!("  {:<16} {}{}{}\n                   {}", f.id, f.name, rec, tag, f.description);
                }
                println!("\n模型：");
                for m in &plan.models {
                    let rec = if m.recommended { " ★推荐" } else { "" };
                    println!("  {:<16} {}{}，至少 {} GB 内存。{}", m.id, m.name, rec, m.min_memory_gb, m.note);
                }
            }
        }
        Cmd::Deploy { framework, model, backend, port } => {
            rlh_core::arena::Client::new()?.require_login().await?;
            let req = DeployRequest { framework, model, backend, port };
            let rep = reporter();
            let r = match deploy::run(&plan, &req, &rep).await {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("\n\n❌ 部署失败：{e:#}");
                    eprintln!("\n正在请在线模型分析原因……");
                    let req_json = serde_json::to_value(&req)?;
                    match rlh_core::assist::diagnose(&plan, &req_json, &[], &format!("{e:#}")).await {
                        Ok(d) => eprintln!("\n{d}"),
                        Err(x) => eprintln!("（未能在线分析：{x:#}）"),
                    }
                    std::process::exit(1);
                }
            };
            let (d, v) = (r.deployment, r.verify);
            if cli.json {
                println!("{}", serde_json::json!({"deployment": d, "verify": v}));
            } else {
                println!("\n\n✅ 部署完成");
                println!("  地址（OpenAI 兼容）：{}", d.base_url);
                println!("  模型名：{}", d.served_model);
                println!("  API Key：任意非空字符串");
                println!("  验证回复：{}", v.reply.replace('\n', " "));
                if let Some(t) = v.tokens_per_second {
                    println!("  生成速度：{t:.1} tok/s");
                }
            }
        }
        Cmd::Serve { port } => {
            rlh_server::serve(rlh_server::ServerConfig { port, plan, token: None, write_discovery: true }).await?;
        }
        Cmd::Login { email, code, no_browser } => {
            let c = rlh_core::arena::Client::new()?;
            if let Some(code) = code {
                let v = c.register_verify(&code).await?;
                println!("已登录 Radeon Arena（{}）。", v["email"].as_str().unwrap_or(""));
            } else if let Some(email) = email {
                c.register_start(&email).await?;
                println!("验证码已发到 {email}，收到后运行：rlh login --code <验证码>");
            } else {
                let s = c.device_start("Radeon Deploy Helper").await?;
                let url = s["verification_uri_complete"].as_str().or(s["verification_uri"].as_str()).unwrap_or_default();
                let opened = !no_browser && rlh_core::proc::open_url(url).is_ok();
                println!(
                    "{}：{url}\n登录（GitHub 或邮箱验证码）后点“授权”；确认码 {}。等待授权……",
                    if opened { "已在浏览器打开" } else { "请在浏览器打开" },
                    s["user_code"].as_str().unwrap_or("")
                );
                let w = c.device_finish(&s, std::time::Duration::from_secs(s["expires_in"].as_u64().unwrap_or(600))).await?;
                println!("已登录 Radeon Arena {}。", display_name(&w));
            }
        }
        Cmd::Logout => {
            let revoked = rlh_core::arena::Client::new()?.logout().await?;
            println!("{}", if revoked { "已退出登录，Radeon Arena 上的本机授权已撤销。" } else { "已删除本机登录凭据。" });
        }
        Cmd::Whoami => {
            let c = rlh_core::arena::Client::new()?;
            let w = match c.whoami().await {
                Ok(w) => w,
                Err(e) => {
                    if c.signed_in() {
                        println!("本机已登录（暂时连不上 Radeon Arena，未能核对：{e}）");
                    } else {
                        println!("未登录。运行 rlh login，用 GitHub 登录 Radeon Arena。");
                    }
                    return Ok(());
                }
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&w)?);
            } else if w.signed_in {
                println!("已登录 Radeon Arena：{}", display_name(&w));
            } else {
                println!("未登录。运行 rlh login，用 GitHub 登录 Radeon Arena。");
            }
        }
        Cmd::Cloud { cmd } => {
            let spec = plan.cloud.as_ref().ok_or_else(|| anyhow::anyhow!("方案里没有在线服务配置"))?;
            let (key, _) = rlh_core::cloud::load_key().ok_or_else(|| anyhow::anyhow!("请先登录：rlh login"))?;
            match cmd {
                CloudCmd::Models => {
                    for m in rlh_core::cloud::list_models(spec, &key).await? {
                        println!("{m}");
                    }
                }
                CloudCmd::Chat { message, model } => {
                    // 没指定模型：按 Radeon Arena 的列表和设置里选的来定
                    let model = match model {
                        Some(m) => m,
                        None => rlh_core::cloud::model_in_use(spec, &key, &rlh_core::settings::Settings::load().arena_model).await,
                    };
                    let msgs = serde_json::json!([{"role": "user", "content": message}]);
                    println!("{}", rlh_core::cloud::chat(spec, &key, &model, msgs, 800).await?);
                }
            }
        }
        Cmd::Status => {
            let list = deploy::list().await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else if list.is_empty() {
                println!("还没有部署。");
            } else {
                for s in &list {
                    let d = &s.deployment;
                    println!("{:<16} {} {} 模型 {} PID {} {}", d.framework, d.base_url, if s.running { "运行中" } else { "未响应" }, d.served_model, d.pid, d.log_file);
                }
            }
        }
        Cmd::Arena { cmd } => {
            let c = rlh_core::arena::Client::new()?;
            c.require_login().await?;
            let profile = || -> Result<serde_json::Value> { Ok(rlh_core::arena::profile(&hw::detect()?, &plan)) };
            match cmd {
                ArenaCmd::Profile => println!("{}", serde_json::to_string_pretty(&profile()?)?),
                ArenaCmd::Run { need } => arena_run(&c, profile()?, &need, cli.json).await?,
                ArenaCmd::Start { need } => print_reply(&c.start(profile()?, &need).await?, cli.json),
                ArenaCmd::Answer { session, text } => print_reply(&c.answer(&session, &text, profile()?).await?, cli.json),
                ArenaCmd::Issue { session, step, error_text } => {
                    print_reply(&c.report_issue(&session, &step, &error_text, profile()?).await?, cli.json)
                }
                ArenaCmd::Result { session, success, note } => print_reply(&c.report_result(&session, success, &note, profile()?).await?, cli.json),
                ArenaCmd::Status { session } => print_reply(&c.status(&session).await?, cli.json),
                ArenaCmd::Ask { question } => print_reply(&c.ask(&question, profile()?).await?, cli.json),
            }
        }
        Cmd::Shutdown => stop_daemon().await,
        Cmd::Stop { framework } => {
            for f in deploy::stop(framework.as_deref())? {
                println!("已停止 {f}");
            }
            if framework.is_none() {
                stop_daemon().await;
            }
        }
    }
    Ok(())
}
