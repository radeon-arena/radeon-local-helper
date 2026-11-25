//! alh：AMDLocalLLMHelper 命令行原型。桌面界面以后复用同一个 alh-core。

use alh_core::plan::Plan;
use alh_core::deploy::{self, DeployRequest};
use alh_core::{hw, Event, Reporter};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "alh", about = "AMD 本地大模型一键部署（原型）")]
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
    /// 保存 RadeonCloud Key（从标准输入读取，可用管道传入，避免出现在命令行历史）。用户先在 RadeonCloud 注册或登录拿到 Key
    Login,
    /// 删除本机保存的 RadeonCloud Key
    Logout,
    /// 查看 RadeonCloud 账号状态
    Account,
    /// 停止服务
    Stop {
        /// 只停这个部署方式；不填则全部停止
        #[arg(long)]
        framework: Option<String>,
    },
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
            let req = DeployRequest { framework, model, backend, port };
            let rep = reporter();
            let r = match deploy::run(&plan, &req, &rep).await {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("\n\n❌ 部署失败：{e:#}");
                    eprintln!("\n正在请在线模型分析原因……");
                    let req_json = serde_json::to_value(&req)?;
                    match alh_core::assist::diagnose(&plan, &req_json, &[], &format!("{e:#}")).await {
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
            alh_server::serve(alh_server::ServerConfig { port, plan, token: None, write_discovery: true }).await?;
        }
        Cmd::Login => {
            let spec = plan.cloud.as_ref().ok_or_else(|| anyhow::anyhow!("方案里没有在线服务配置"))?;
            eprintln!("请先在 {} 注册或登录 RadeonCloud，复制 API Key，粘贴后回车：", spec.register_url);
            let mut key = String::new();
            std::io::stdin().read_line(&mut key)?;
            let key = key.trim();
            let models = alh_core::cloud::list_models(spec, key).await?;
            alh_core::cloud::save_key(key)?;
            println!("已登录 {}，可用在线模型 {} 个。", spec.name, models.len());
        }
        Cmd::Logout => {
            alh_core::cloud::clear_key()?;
            println!("已删除本机保存的 Key。");
        }
        Cmd::Account => {
            let spec = plan.cloud.as_ref().ok_or_else(|| anyhow::anyhow!("方案里没有在线服务配置"))?;
            match alh_core::cloud::load_key() {
                None => println!("未登录。请在 {} 注册或登录后运行 alh login。", spec.register_url),
                Some((k, src)) => {
                    let n = alh_core::cloud::list_models(spec, &k).await.map(|m| m.len().to_string()).unwrap_or_else(|e| format!("验证失败：{e:#}"));
                    println!("已登录 {}（Key 来源 {:?}），在线模型：{n}", spec.name, src);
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
        Cmd::Stop { framework } => {
            for f in deploy::stop(framework.as_deref())? {
                println!("已停止 {f}");
            }
        }
    }
    Ok(())
}
