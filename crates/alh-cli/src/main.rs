//! alh：AMDLocalLLMHelper 命令行原型。桌面界面以后复用同一个 alh-core。

use alh_core::plan::Plan;
use alh_core::state::State;
use alh_core::{hw, lemonade, llamacpp, proc, Event, Reporter};
use anyhow::{bail, Context, Result};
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
            let f = plan.framework(&framework).with_context(|| format!("没有部署方式 {framework}，见 alh options"))?;
            if f.status != "supported" {
                bail!("{} 还不支持", f.name);
            }
            let m = plan.model(&model).with_context(|| format!("没有模型 {model}，见 alh options"))?;
            let rep = reporter();
            let (d, v) = if f.uses_lemonade {
                lemonade::deploy(&plan, m, &lemonade::Options { backend, port }, &rep).await?
            } else {
                let variant = framework.strip_prefix("llamacpp-").context("未知的部署方式")?.to_string();
                llamacpp::deploy(&plan, m, &llamacpp::Options { variant, port }, &rep).await?
            };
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
        Cmd::Status => {
            let st = State::load()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else if st.deployments.is_empty() {
                println!("还没有部署。");
            } else {
                for d in &st.deployments {
                    let live = reqwest_live(&d.base_url).await;
                    println!("{:<16} {} {} 模型 {} PID {} {}", d.framework, d.base_url, if live { "运行中" } else { "未响应" }, d.served_model, d.pid, d.log_file);
                }
            }
        }
        Cmd::Stop { framework } => {
            let mut st = State::load()?;
            let mut kept = vec![];
            for d in st.deployments.drain(..) {
                if framework.as_deref().map(|f| f == d.framework).unwrap_or(true) {
                    match proc::kill_tree(d.pid) {
                        Ok(()) => println!("已停止 {}（PID {}）", d.framework, d.pid),
                        Err(e) => println!("{}：{e:#}", d.framework),
                    }
                } else {
                    kept.push(d);
                }
            }
            st.deployments = kept;
            st.save()?;
        }
    }
    Ok(())
}

async fn reqwest_live(base_url: &str) -> bool {
    alh_core::verify::wait_ready(&format!("{base_url}/models"), std::time::Duration::from_secs(2))
        .await
        .is_ok()
}
