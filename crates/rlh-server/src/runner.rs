//! 后台执行整份方案，本地 agent 全程盯着。
//!
//! 用户在界面上确认整份方案后，`POST /api/v1/arena/sessions/{sid}/execute` 在后台按顺序执行，
//! 界面轮询 `GET …/execution` 看进度。执行中：
//! - 每 5 秒看一次输出和命令里写到的文件有没有在增长；没有固定的总超时（安全上限 6 小时）。
//! - 本地 agent 定时（有进展时约 15 分钟一次，没进展时约 5 分钟一次）看这一步的情况，判断继续等还是结束这一步。
//!   结束时连同子进程一起结束，并把原因、已运行时间、开头和结尾的输出交给 Radeon Arena。
//! - 失败后把报错交给 Radeon Arena；返回的修复如果不需要管理员、也不是高风险，由本地 agent 决定直接执行，
//!   修好后由它决定重试这一步还是这一步已由修复完成；其他情况（要选下载源、手动步骤、需要补充信息、
//!   修复两轮仍失败）停下来等用户。
//! - 本地 agent 的模型用不了时按固定规则处理（20 分钟没有任何进展才结束；只自动执行第一个安全的修复）。

use super::arena_api::{self, client, local_profile, lookup_plan};
use super::{ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use rlh_core::agent::{self, Step, StepRun};
use rlh_core::local_agent;
use rlh_core::net::Source;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Notify};

const POLL: Duration = Duration::from_secs(5);
const FIRST_CHECK: Duration = Duration::from_secs(120);
const CHECK_PROGRESSING: Duration = Duration::from_secs(15 * 60);
const CHECK_STALLED: Duration = Duration::from_secs(5 * 60);
const STALL_FALLBACK: Duration = Duration::from_secs(20 * 60);
const HARD_CAP: Duration = Duration::from_secs(6 * 3600);
/// 每个方案步骤最多自动修复几轮，之后交给用户
const MAX_FIX_ROUNDS: u32 = 2;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/v1/arena/sessions/{sid}/execute", post(execute))
        .route("/api/v1/arena/sessions/{sid}/execution", get(view))
        .route("/api/v1/arena/sessions/{sid}/execution/answer", post(answer))
        .route("/api/v1/arena/sessions/{sid}/execution/stop", post(stop))
}

#[derive(Serialize, Clone, Default)]
struct StepView {
    id: String,
    title: String,
    /// pending / running / done / failed / skipped / waiting
    state: String,
    /// 修复步骤属于哪个方案步骤
    #[serde(skip_serializing_if = "Option::is_none")]
    fix_for: Option<String>,
    /// 进度说明（已运行多久、输出和文件增长）
    progress: String,
    output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<f64>,
}

#[derive(Serialize, Clone, Default)]
struct View {
    session_id: String,
    /// running / waiting / done / failed / stopped
    status: String,
    purpose: String,
    steps: Vec<StepView>,
    /// 本地 agent、Radeon Arena 和执行过程的记录：{at, who: agent|arena|run|user, text}
    log: Vec<Value>,
    /// 等用户做的事：{kind: source|manual|decision|need_info, step_id, …}
    #[serde(skip_serializing_if = "Option::is_none")]
    waiting: Option<Value>,
    /// Radeon Arena 最近一次返回的修复或问题（与 /issue 的返回格式相同）
    fix: Value,
    /// 全部完成后的登记结果（register 或 removed 的返回）
    finish: Value,
    updated: u64,
}

pub struct Exec {
    view: Mutex<View>,
    answer: Mutex<Option<oneshot::Sender<Value>>>,
    stop: AtomicBool,
    wake: Notify,
}

pub type Execs = Mutex<HashMap<String, Arc<Exec>>>;

impl Exec {
    fn edit(&self, f: impl FnOnce(&mut View)) {
        let mut v = self.view.lock().unwrap();
        f(&mut v);
        v.updated = rlh_core::state::now();
    }
    fn log(&self, who: &str, text: impl Into<String>) {
        let text = text.into();
        self.edit(|v| {
            v.log.push(json!({"at": rlh_core::state::now(), "who": who, "text": text}));
            if v.log.len() > 200 {
                v.log.remove(0);
            }
        });
    }
    fn step(&self, id: &str, f: impl FnOnce(&mut StepView)) {
        self.edit(|v| {
            if let Some(s) = v.steps.iter_mut().find(|s| s.id == id) {
                f(s);
            }
        });
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    /// 停下来等用户。用户点了停止时返回 `{"value": "stop"}`。
    async fn wait_user(&self, waiting: Value) -> Value {
        let (tx, rx) = oneshot::channel();
        *self.answer.lock().unwrap() = Some(tx);
        self.edit(|v| {
            v.status = "waiting".into();
            v.waiting = Some(waiting);
        });
        let got = tokio::select! {
            r = rx => r.unwrap_or_else(|_| json!({"value": "stop"})),
            _ = async { while !self.stopped() { tokio::time::sleep(Duration::from_millis(500)).await } } => json!({"value": "stop"}),
        };
        self.answer.lock().unwrap().take();
        self.edit(|v| {
            v.status = "running".into();
            v.waiting = None;
        });
        got
    }
}

#[derive(Deserialize)]
struct ExecReq {
    #[serde(default)]
    confirm: bool,
    /// 从第几个方案步骤开始（按 id），默认从头
    #[serde(default)]
    from: Option<String>,
    /// 下载源（之前在本会话里选过时带上）
    #[serde(default)]
    source: Option<String>,
}

async fn execute(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<ExecReq>) -> ApiResult<Json<Value>> {
    if !b.confirm {
        return Err(ApiError(StatusCode::BAD_REQUEST, "执行前需要用户确认（confirm: true）".into()));
    }
    let plan = lookup_plan(&app, &sid).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 还没有方案")))?;
    let steps = agent::steps_of(&plan);
    if steps.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "方案里没有步骤".into()));
    }
    let start = match &b.from {
        Some(id) => steps.iter().position(|s| &s.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("方案里没有步骤 {id}")))?,
        None => 0,
    };
    {
        let mut active = app.active.lock().unwrap();
        if let Some(a) = active.as_ref() {
            return Err(ApiError(StatusCode::CONFLICT, format!("已有任务在进行：{a}")));
        }
        *active = Some(format!("arena {sid} execute"));
    }
    let purpose = if plan["purpose"] == "remove"
        || rlh_core::arena::session_entry(&sid).map(|e| e["current_state"]["purpose"] == "remove").unwrap_or(false)
    {
        "remove"
    } else {
        "deploy"
    };
    let ex = Arc::new(Exec {
        view: Mutex::new(View {
            session_id: sid.clone(),
            status: "running".into(),
            purpose: purpose.into(),
            steps: steps
                .iter()
                .enumerate()
                .map(|(i, s)| StepView { id: s.id.clone(), title: s.title.clone(), state: if i < start { "done" } else { "pending" }.into(), ..Default::default() })
                .collect(),
            updated: rlh_core::state::now(),
            ..Default::default()
        }),
        answer: Mutex::new(None),
        stop: AtomicBool::new(false),
        wake: Notify::new(),
    });
    app.execs.lock().unwrap().insert(sid.clone(), ex.clone());
    let source = b.source.as_deref().and_then(Source::parse);
    let (app2, sid2, ex2) = (app.clone(), sid.clone(), ex.clone());
    tokio::spawn(async move {
        struct Release(Shared);
        impl Drop for Release {
            fn drop(&mut self) {
                *self.0.active.lock().unwrap() = None;
            }
        }
        let _release = Release(app2.clone());
        let status = drive(&app2, &sid2, &ex2, steps, start, source).await;
        ex2.edit(|v| {
            v.status = status.into();
            v.waiting = None;
        });
    });
    let v = ex.view.lock().unwrap().clone();
    Ok(Json(serde_json::to_value(v).unwrap_or_default()))
}

async fn view(State(app): State<Shared>, Path(sid): Path<String>) -> ApiResult<Json<Value>> {
    let ex = app.execs.lock().unwrap().get(&sid).cloned().ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 没有在执行")))?;
    let v = ex.view.lock().unwrap().clone();
    Ok(Json(serde_json::to_value(v).unwrap_or_default()))
}

#[derive(Deserialize)]
struct AnswerReq {
    /// 与 waiting.kind 相同
    kind: String,
    value: Value,
}

async fn answer(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<AnswerReq>) -> ApiResult<Json<Value>> {
    let ex = app.execs.lock().unwrap().get(&sid).cloned().ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 没有在执行")))?;
    let kind = ex.view.lock().unwrap().waiting.as_ref().and_then(|w| w["kind"].as_str().map(str::to_string));
    if kind.as_deref() != Some(b.kind.as_str()) {
        return Err(ApiError(StatusCode::CONFLICT, "现在不需要这个回答".into()));
    }
    let tx = ex.answer.lock().unwrap().take().ok_or_else(|| ApiError(StatusCode::CONFLICT, "现在不需要回答".into()))?;
    let _ = tx.send(json!({"value": b.value}));
    Ok(Json(json!({"ok": true})))
}

async fn stop(State(app): State<Shared>, Path(sid): Path<String>) -> ApiResult<Json<Value>> {
    let ex = app.execs.lock().unwrap().get(&sid).cloned().ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 没有在执行")))?;
    ex.stop.store(true, Ordering::SeqCst);
    ex.wake.notify_waiters();
    ex.log("user", "用户点了停止");
    Ok(Json(json!({"ok": true})))
}

enum Outcome {
    Done,
    Skip,
    Stop,
}

/// 依次执行方案步骤，返回最终状态。
async fn drive(app: &Shared, sid: &str, ex: &Arc<Exec>, steps: Vec<Step>, start: usize, mut source: Option<Source>) -> &'static str {
    ex.log("agent", format!("开始执行方案，共 {} 步{}。我会定时查看每一步的进展，出错时交给 Radeon Arena 分析。", steps.len(), if start > 0 { format!("，从第 {} 步开始", start + 1) } else { String::new() }));
    for step in steps.iter().skip(start) {
        match plan_step(app, sid, ex, step, &mut source).await {
            Outcome::Done => ex.step(&step.id, |s| s.state = "done".into()),
            Outcome::Skip => {
                ex.step(&step.id, |s| s.state = "skipped".into());
                ex.log("agent", format!("跳过「{}」，继续下一步", step.title));
            }
            Outcome::Stop => {
                ex.log("agent", "已停止执行方案");
                return "stopped";
            }
        }
    }
    let purpose = ex.view.lock().unwrap().purpose.clone();
    let fin = if purpose == "remove" { arena_api::finish_removal(app, sid).await } else { arena_api::register_service(app, sid).await };
    let fin = fin.unwrap_or_else(|e| json!({"error": e.1}));
    ex.edit(|v| v.finish = fin);
    ex.log("agent", "全部步骤已完成");
    "done"
}

/// 执行一个方案步骤：失败时找 Radeon Arena 修复，直到成功、跳过或停止。
async fn plan_step(app: &Shared, sid: &str, ex: &Arc<Exec>, step: &Step, source: &mut Option<Source>) -> Outcome {
    let mut fix_rounds = 0u32;
    loop {
        if ex.stopped() {
            return Outcome::Stop;
        }
        let r = run_one(app, sid, ex, step, source, None).await;
        let (run, err) = match r {
            RunResult::Ok => return Outcome::Done,
            RunResult::Manual(o) => return o,
            RunResult::UserStop => return Outcome::Stop,
            RunResult::Failed(run, err) => (run, err),
        };
        // 交给 Radeon Arena，按返回的修复处理
        match handle_failure(app, sid, ex, step, run.as_ref(), &err, source, &mut fix_rounds).await {
            Next::Retry => continue,
            Next::Done => return Outcome::Done,
            Next::Skip => return Outcome::Skip,
            Next::Stop => return Outcome::Stop,
        }
    }
}

enum RunResult {
    Ok,
    Manual(Outcome),
    UserStop,
    Failed(Option<StepRun>, String),
}

/// 执行一步（方案步骤或修复步骤），本地 agent 盯着。
async fn run_one(app: &Shared, sid: &str, ex: &Arc<Exec>, step: &Step, source: &mut Option<Source>, fix_for: Option<&str>) -> RunResult {
    if fix_for.is_some() {
        ex.edit(|v| {
            if !v.steps.iter().any(|s| s.id == step.id) {
                let at = v.steps.iter().position(|s| Some(s.id.as_str()) == fix_for).map(|i| i + 1).unwrap_or(v.steps.len());
                // 放在同一方案步骤已有的修复后面
                let at = at + v.steps[at..].iter().take_while(|s| s.fix_for.as_deref() == fix_for).count();
                v.steps.insert(at, StepView { id: step.id.clone(), title: step.title.clone(), fix_for: fix_for.map(str::to_string), ..Default::default() });
            }
        });
    }
    // 手动步骤（没有命令，或需要管理员 / sudo 而本程序没有权限）：等用户做完
    if let Err(e) = agent::check_runnable(step) {
        ex.step(&step.id, |s| s.state = "waiting".into());
        let a = ex.wait_user(json!({"kind": "manual", "step_id": step.id, "title": step.title, "run": step.run, "reason": format!("{e:#}")})).await;
        return match a["value"].as_str().unwrap_or("") {
            "done" => {
                ex.log("user", format!("已手动完成「{}」", step.title));
                RunResult::Manual(Outcome::Done)
            }
            "skip" => RunResult::Manual(Outcome::Skip),
            _ => RunResult::Manual(Outcome::Stop),
        };
    }
    // 要从 Hugging Face 下载而本机直连不上：下载源由用户选，选一次本会话沿用
    if source.is_none() {
        if let Some(reach) = rlh_core::net::blocked(&step.run).await {
            let reachable: Vec<Value> = reach.into_iter().map(|(h, ok)| json!({"host": h, "ok": ok})).collect();
            ex.step(&step.id, |s| s.state = "waiting".into());
            let a = ex.wait_user(json!({"kind": "source", "step_id": step.id, "reachable": reachable})).await;
            match a["value"].as_str().and_then(Source::parse) {
                Some(s) => {
                    *source = Some(s);
                    ex.log("user", format!("下载源：{}", a["value"].as_str().unwrap_or("")));
                }
                None => return RunResult::UserStop,
            }
        }
    }
    ex.step(&step.id, |s| {
        s.state = "running".into();
        s.output.clear();
        s.progress.clear();
    });
    let (run, user_stop) = match supervise(app, ex, step, *source).await {
        Ok(x) => x,
        Err(e) => {
            let err = format!("{e:#}");
            ex.step(&step.id, |s| s.state = "failed".into());
            record(app, sid, step, None, *source);
            return RunResult::Failed(None, err);
        }
    };
    record(app, sid, step, Some(&run), *source);
    ex.step(&step.id, |s| {
        s.state = if run.ok { "done" } else { "failed" }.into();
        s.output = run.output.clone();
        s.seconds = Some(run.seconds);
    });
    if let Ok(c) = client() {
        c.mark_step(sid, &step.id, if run.ok { "done" } else if user_stop { "stopped" } else { "failed" });
    }
    let what = format!("step {} \"{}\"", step.id, step.title);
    if run.ok {
        super::agent_api::note(app, sid, format!("{what} succeeded"));
        return RunResult::Ok;
    }
    if user_stop {
        super::agent_api::note(app, sid, format!("{what} was stopped by the user after {:.0} s", run.seconds));
        return RunResult::UserStop;
    }
    // 带上命令开头：修复步骤 Radeon Arena 那边不一定记得
    let err = format!("command: {}\nexit={:?}\n{}", head_chars(&step.run, 400).replace('\n', " "), run.exit_code, agent::head_and_tail(&run.output, 1200, 2200));
    // Radeon Arena 只收最后 4096 字：上面已压到这个长度以内，开头的终止原因不会被截掉
    super::agent_api::note(app, sid, format!("{what} failed: {}", last_chars(&err, 200)));
    RunResult::Failed(Some(run), err)
}

fn last_chars(s: &str, n: usize) -> String {
    let v: Vec<char> = s.chars().collect();
    v[v.len().saturating_sub(n)..].iter().collect()
}

fn record(app: &Shared, sid: &str, step: &Step, run: Option<&StepRun>, source: Option<Source>) {
    // 部署记录：实际执行过的命令和结果（修复步骤也在内）
    app.arena_runs.lock().unwrap().entry(sid.to_string()).or_default().push(json!({
        "id": step.id, "title": step.title, "run": step.run, "needs_admin": step.needs_admin,
        "ok": run.map(|r| r.ok).unwrap_or(false),
        "exit_code": run.and_then(|r| r.exit_code),
        "download_source": source.map(|s| format!("{s:?}")),
        "at": rlh_core::state::now(),
    }));
}

fn human_bytes(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.2} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1} MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0} KB", f / 1e3)
    } else {
        format!("{b} B")
    }
}

fn human_secs(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{} 小时 {} 分", s / 3600, s % 3600 / 60)
    } else if s >= 60 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{s} 秒")
    }
}

/// 命令里写到的本机路径（模型文件、安装目录等），用来看下载和解压有没有进展。
fn watched_paths(run: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for tok in run.split(|c: char| c.is_whitespace() || "'\"`;,()|<>=".contains(c)) {
        let t = tok.trim_end_matches(['.', ':']);
        let win = t.len() > 3 && t.as_bytes()[0].is_ascii_alphabetic() && &t[1..3] == ":\\";
        let unix = !cfg!(windows) && t.len() > 1 && t.starts_with('/') && !t.starts_with("/dev/") && !t.starts_with("/proc/");
        if win || unix {
            let p = std::path::PathBuf::from(t);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        if out.len() >= 12 {
            break;
        }
    }
    out
}

/// 这些路径下文件的总大小（目录最多看 4 层、2 万个文件）。
fn size_of(paths: &[std::path::PathBuf]) -> u64 {
    fn walk(p: &std::path::Path, depth: u32, budget: &mut u32) -> u64 {
        let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
        if m.is_file() {
            return m.len();
        }
        if !m.is_dir() || depth == 0 || *budget == 0 {
            return 0;
        }
        let Ok(rd) = std::fs::read_dir(p) else { return 0 };
        let mut sum = 0;
        for e in rd.flatten() {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            sum += walk(&e.path(), depth - 1, budget);
        }
        sum
    }
    let mut budget = 20_000;
    paths.iter().map(|p| walk(p, 4, &mut budget)).sum()
}

/// 启动一步并盯到结束。返回结果和是否是用户停止的。
async fn supervise(app: &Shared, ex: &Arc<Exec>, step: &Step, source: Option<Source>) -> anyhow::Result<(StepRun, bool)> {
    let rep = rlh_core::noop_reporter();
    let mut r = agent::spawn_step(step, &rep, source).await?;
    let paths = watched_paths(&step.run);
    let size = |p: Vec<std::path::PathBuf>| async move { tokio::task::spawn_blocking(move || size_of(&p)).await.unwrap_or(0) };
    let base_files = size(paths.clone()).await;
    let mut samples: VecDeque<(Instant, u64, u64)> = VecDeque::new();
    let (mut last_out, mut last_files) = (0u64, base_files);
    let mut last_progress = Instant::now();
    let mut next_check = FIRST_CHECK;
    let mut last_check = Duration::ZERO;
    let mut notes: Vec<String> = Vec::new();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(POLL) => {}
            _ = ex.wake.notified() => {}
        }
        if let Some(st) = r.try_finished()? {
            return Ok((r.finish(Some(st), None), false));
        }
        if ex.stopped() {
            r.kill_tree().await;
            return Ok((r.finish(None, Some("用户在界面上停止")), true));
        }
        let elapsed = r.elapsed();
        let out = r.output_bytes();
        let files = size(paths.clone()).await;
        let now = Instant::now();
        if out != last_out || files != last_files {
            last_progress = now;
            last_out = out;
            last_files = files;
        }
        samples.push_back((now, out, files));
        while samples.len() > 2 && now.duration_since(samples[0].0) > Duration::from_secs(60) {
            samples.pop_front();
        }
        let (t0, o0, f0) = samples[0];
        let dt = now.duration_since(t0).as_secs_f64().max(1.0);
        let file_speed = files.saturating_sub(f0) as f64 / dt;
        let out_speed = out.saturating_sub(o0) as f64 / dt;
        let stalled = last_progress.elapsed();
        let mut progress = format!("已运行 {}", human_secs(elapsed));
        if !paths.is_empty() {
            progress.push_str(&format!("；相关文件 {}（本步新增 {}，近 1 分钟 {}/秒）", human_bytes(files), human_bytes(files.saturating_sub(base_files)), human_bytes(file_speed as u64)));
        }
        progress.push_str(&format!("；输出 {}", human_bytes(out)));
        if stalled >= Duration::from_secs(60) {
            progress.push_str(&format!("；已 {} 没有任何进展", human_secs(stalled)));
        }
        let peek = r.peek(4000);
        ex.step(&step.id, |s| {
            s.progress = progress.clone();
            s.output = peek.clone();
        });
        if elapsed >= HARD_CAP {
            let why = format!("已运行 {}，超过单步安全上限 6 小时", human_secs(elapsed));
            ex.log("agent", format!("「{}」{}，结束这一步", step.title, why));
            r.kill_tree().await;
            return Ok((r.finish(None, Some(&why)), false));
        }
        let due = elapsed >= next_check || (stalled >= CHECK_STALLED && elapsed.saturating_sub(last_check) >= CHECK_STALLED);
        if !due {
            continue;
        }
        last_check = elapsed;
        let ctx = json!({
            "step": {"title": step.title, "run": head_chars(&step.run, 1500), "expect": step.expect},
            "elapsed": human_secs(elapsed),
            "no_progress_for": human_secs(stalled),
            "watched_files": paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "files_total": human_bytes(files),
            "files_added_this_step": human_bytes(files.saturating_sub(base_files)),
            "files_speed_per_s": human_bytes(file_speed as u64),
            "output_bytes": out,
            "output_speed_per_s": human_bytes(out_speed as u64),
            "recent_output": last_chars(&peek, 2500),
            "your_earlier_notes": notes,
        });
        let d = watch_decision(app, &ctx).await;
        let (stop, note) = match d {
            Some((stop, note)) => (stop, note),
            None => {
                // 模型用不了：只在长时间没有任何进展时结束
                if stalled >= STALL_FALLBACK {
                    (true, format!("已 {} 没有任何输出，相关文件也没有变化", human_secs(stalled)))
                } else {
                    (false, format!("（本地 agent 模型暂不可用）{progress}"))
                }
            }
        };
        notes.push(note.clone());
        if notes.len() > 4 {
            notes.remove(0);
        }
        let note = note.trim_end_matches(['。', '.']).to_string();
        if stop {
            ex.log("agent", format!("「{}」：{note}。结束这一步（连同它启动的子进程）并交给 Radeon Arena 分析。", step.title));
            r.kill_tree().await;
            return Ok((r.finish(None, Some(&format!("本地 agent 判断卡住：{note}"))), false));
        }
        ex.log("agent", format!("「{}」：{note}", step.title));
        next_check = elapsed + if stalled >= Duration::from_secs(180) { CHECK_STALLED } else { CHECK_PROGRESSING };
    }
}

fn head_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

const WATCH_PROMPT: &str = "You supervise one step of a deployment plan running on the user's PC (Windows PowerShell or Linux bash). \
You get the step, how long it has run, how much the files it writes have grown, the output growth, and the recent output (progress bars collapsed). \
Decide whether to keep waiting or stop this step. Large model downloads (tens of GB) and builds can legitimately take hours: keep waiting while files or output keep growing, \
even if slowly. Stop only when the step is clearly stuck (no growth for a long time and the output shows no sign of work), clearly looping on the same error, \
or so slow it will not finish in a reasonable time (estimate from size and speed; e.g. <200 KB/s for a multi-GB file). A stopped step goes to Radeon Arena with your reason so it can propose a fix (for example another download source). \
Always call exactly one tool. Write the note in Simplified Chinese, one short sentence with the concrete numbers (speed, size, estimated time left if you can).";

/// 本地 agent 看一眼正在执行的步骤：返回（是否结束这一步，说明）；模型用不了时返回 None。
async fn watch_decision(app: &Shared, ctx: &Value) -> Option<(bool, String)> {
    let tools = json!([
        {"type": "function", "function": {"name": "keep_waiting", "description": "The step is making progress or may still finish; keep waiting.",
            "parameters": {"type": "object", "properties": {"note": {"type": "string", "description": "What you see, in Simplified Chinese"}}, "required": ["note"]}}},
        {"type": "function", "function": {"name": "stop_step", "description": "The step is stuck or far too slow; stop it and its child processes and report to Radeon Arena.",
            "parameters": {"type": "object", "properties": {"reason": {"type": "string", "description": "Why, in Simplified Chinese, with numbers"}}, "required": ["reason"]}}}
    ]);
    let (name, args, content) = call_model(app, WATCH_PROMPT, ctx, &tools).await?;
    match name.as_deref() {
        Some("stop_step") => Some((true, args["reason"].as_str().unwrap_or("卡住").trim().to_string())),
        Some(_) => Some((false, args["note"].as_str().unwrap_or("继续等待").trim().to_string())),
        None if !content.trim().is_empty() => Some((false, head_chars(content.trim(), 200))),
        None => None,
    }
}

/// 调本地 agent 模型一次：返回（工具名、参数、正文）。模型用不了时返回 None。
async fn call_model(app: &Shared, system: &str, ctx: &Value, tools: &Value) -> Option<(Option<String>, Value, String)> {
    let t = local_agent::target(&app.plan).ok()?;
    let msgs = [json!({"role": "system", "content": system}), json!({"role": "user", "content": serde_json::to_string_pretty(ctx).unwrap_or_default()})];
    let m = local_agent::complete(&t, &msgs, Some(tools), Some("auto"), 400).await.ok()?;
    let call = m["tool_calls"].as_array().and_then(|a| a.first()).cloned();
    let content = m["content"].as_str().unwrap_or("").to_string();
    match call {
        Some(c) => {
            let args = c["function"]["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
            Some((c["function"]["name"].as_str().map(str::to_string), args, content))
        }
        None => Some((None, Value::Null, content)),
    }
}

enum Next {
    Retry,
    Done,
    Skip,
    Stop,
}

/// 一个修复能否由本地 agent 自动执行：每条都有命令、不需要本程序没有的权限、不是高风险。
fn auto_ok(f: &agent::Fix) -> bool {
    !f.steps.is_empty()
        && f.steps.iter().all(|s| {
            !s.run.trim().is_empty() && agent::check_runnable(s).is_ok() && s.risk.as_ref().map(|r| r["level"] != "high").unwrap_or(true)
        })
}

const FIX_PROMPT: &str = "You are the local agent that runs a deployment plan on the user's PC. The user already authorized the whole plan and the \
auto-runnable fixes (no admin rights, not high risk). A plan step failed; Radeon Arena (the remote expert) analysed the error. \
Decide the next action with exactly one tool call. Your job is to get the plan finished without bothering the user when you safely can. \
- run_fix: run one of the fixes in auto_runnable_fixes. This is the default whenever that list is non-empty and fix_rounds_used < fix_rounds_allowed; \
  pick the first one unless the diagnosis clearly prefers another. \
- retry_step: run the failed step again without a fix (only for transient errors such as a network reset or timeout). \
- answer_arena: Radeon Arena asked questions; answer them only with facts present in the context (step command, output, timings, machine profile). Never invent. \
- ask_user: only when no auto-runnable fix fits, the fixes need admin rights or are high risk, the questions need the user's own decision, or the rounds are used up. \
Every tool takes a note: write it in Simplified Chinese, one or two short sentences, saying what you do and why.";

const AFTER_FIX_PROMPT: &str = "You are the local agent running a deployment plan. A plan step failed, and a fix from Radeon Arena has now run successfully. \
Decide with exactly one tool call: retry_step if the original step should run again now, step_done if the fix itself already did what the original step does \
(e.g. the fix downloaded the same file from another source or started the same service), or ask_user if unsure. Write the note in Simplified Chinese.";

/// 某一步失败：交给 Radeon Arena，按返回结果由本地 agent 或用户决定下一步。
#[allow(clippy::too_many_arguments)]
async fn handle_failure(app: &Shared, sid: &str, ex: &Arc<Exec>, step: &Step, run: Option<&StepRun>, err: &str, source: &mut Option<Source>, rounds: &mut u32) -> Next {
    ex.log("run", format!("「{}」失败{}", step.title, run.and_then(|r| r.exit_code).map(|c| format!("（退出码 {c}）")).unwrap_or_default()));
    ex.log("agent", "把报错交给 Radeon Arena 分析…");
    let profile = local_profile(app).await.unwrap_or(Value::Null);
    let mut card = report(app, sid, &step.id, err, &profile).await;
    let mut answered = false;
    let mut ask_directly: Option<String> = None;
    let mut logged = String::new();
    loop {
        ex.edit(|v| v.fix = card.clone());
        if let Some(e) = card["error"].as_str() {
            ex.log("arena", format!("Radeon Arena 没有给出结果：{e}"));
            ask_directly.get_or_insert_with(|| "Radeon Arena 暂时没有给出修复".into());
        }
        let summary = card["result"]["diagnosis"].as_str().or(card["summary"].as_str()).unwrap_or("").to_string();
        if !summary.is_empty() && summary != logged {
            ex.log("arena", head_chars(&summary, 600));
            logged = summary.clone();
        }
        let fixes = agent::fixes_of(&card["result"]);
        let questions = card["result"]["questions"].clone();
        let need_info = card["schema"] == "radeonrun.need_info/v1";
        let safe: Vec<&agent::Fix> = fixes.iter().filter(|f| auto_ok(f)).collect();
        let ctx = json!({
            "failed_step": {"title": step.title, "run": head_chars(&step.run, 1500), "expect": step.expect},
            "error": last_chars(err, 3000),
            "arena_diagnosis": summary,
            "arena_questions": questions,
            "fixes": fixes.iter().map(|f| json!({"id": f.id, "label": f.label, "steps": f.steps.iter().map(|s| json!({"title": s.title, "run": head_chars(&s.run, 600), "needs_admin": s.needs_admin, "risk": s.risk})).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "auto_runnable_fixes": safe.iter().map(|f| f.id.clone()).collect::<Vec<_>>(),
            "fix_rounds_used": *rounds,
            "fix_rounds_allowed": MAX_FIX_ROUNDS,
            "machine": profile,
        });
        let mut tools = vec![
            json!({"type": "function", "function": {"name": "retry_step", "description": "Run the failed step again.", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}, "required": ["note"]}}}),
            json!({"type": "function", "function": {"name": "ask_user", "description": "Pause and let the user decide.", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}, "required": ["note"]}}}),
        ];
        if !safe.is_empty() && *rounds < MAX_FIX_ROUNDS {
            tools.push(json!({"type": "function", "function": {"name": "run_fix", "description": "Run one of the auto-runnable fixes.", "parameters": {"type": "object", "properties": {"fix_id": {"type": "string", "enum": safe.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}, "note": {"type": "string"}}, "required": ["fix_id", "note"]}}}));
        }
        if need_info && !answered {
            tools.push(json!({"type": "function", "function": {"name": "answer_arena", "description": "Answer Radeon Arena's questions from facts in the context.", "parameters": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}}));
        }
        let decision = match ask_directly.take() {
            Some(n) => Some((Some("ask_user".to_string()), json!({"note": n}), String::new())),
            None => call_model(app, FIX_PROMPT, &ctx, &json!(tools)).await,
        };
        let (name, args) = match decision {
            Some((Some(n), a, _)) => (n, a),
            // 模型用不了：有安全的修复就执行第一个，否则交给用户
            _ if !safe.is_empty() && *rounds < MAX_FIX_ROUNDS => ("run_fix".to_string(), json!({"fix_id": safe[0].id, "note": "（本地 agent 模型暂不可用）按顺序执行第一个修复"})),
            _ => ("ask_user".to_string(), json!({"note": ""})),
        };
        let mut note = args["note"].as_str().unwrap_or("").trim().to_string();
        if note.is_empty() && !matches!(name.as_str(), "answer_arena" | "run_fix" | "retry_step") {
            note = if fixes.is_empty() { "Radeon Arena 没有给出可以直接执行的修复".into() } else if safe.is_empty() { "修复需要管理员权限或风险较高，需要您确认".into() } else { "本地 agent 判断需要您确认".into() };
        }
        match name.as_str() {
            "answer_arena" => {
                answered = true;
                let text = args["text"].as_str().unwrap_or("").to_string();
                ex.log("agent", format!("回答 Radeon Arena：{}", head_chars(&text, 400)));
                card = match client() {
                    Ok(c) => match c.answer(sid, &text, profile.clone()).await {
                        Ok(r) => arena_api::reply(app, r).0,
                        Err(e) => json!({"error": format!("{e:#}")}),
                    },
                    Err(e) => json!({"error": e.1}),
                };
                continue;
            }
            "retry_step" => {
                *rounds += 1;
                if *rounds > MAX_FIX_ROUNDS + 1 {
                    ask_directly = Some("已经重试多次仍然失败".into());
                    continue;
                }
                ex.log("agent", if note.is_empty() { format!("重试「{}」", step.title) } else { note });
                return Next::Retry;
            }
            "run_fix" => {
                let id = args["fix_id"].as_str().unwrap_or("");
                let Some(f) = safe.iter().find(|f| f.id == id).copied() else {
                    ask_directly = Some(String::new());
                    continue;
                };
                *rounds += 1;
                ex.log("agent", format!("执行修复「{}」{}", f.label, if note.is_empty() { String::new() } else { format!("：{note}") }));
                match run_fix(app, sid, ex, step, f, source).await {
                    Err(stop) => return stop,
                    Ok(Some((fid, ferr))) => {
                        // 修复也失败了：把这次的报错交给 Radeon Arena 再分析；次数用完就交给用户
                        ex.log("agent", "修复没有成功，把新的报错交给 Radeon Arena…");
                        card = report(app, sid, &fid, &ferr, &profile).await;
                        if *rounds >= MAX_FIX_ROUNDS {
                            ask_directly = Some(format!("已自动修复 {} 轮仍未成功", *rounds));
                        }
                        continue;
                    }
                    Ok(None) => {}
                }
                // 修好了：重试原步骤，还是原步骤已由修复完成
                let ctx = json!({"failed_step": {"title": step.title, "run": head_chars(&step.run, 1500), "expect": step.expect},
                                 "error": last_chars(err, 1500), "fix": {"label": f.label, "steps": f.steps.iter().map(|s| json!({"title": s.title, "run": head_chars(&s.run, 800)})).collect::<Vec<_>>()}});
                let tools = json!([
                    {"type": "function", "function": {"name": "retry_step", "description": "Run the original step again.", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}, "required": ["note"]}}},
                    {"type": "function", "function": {"name": "step_done", "description": "The fix already did what the original step does; continue with the next plan step.", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}, "required": ["note"]}}},
                    {"type": "function", "function": {"name": "ask_user", "description": "Let the user decide.", "parameters": {"type": "object", "properties": {"note": {"type": "string"}}, "required": ["note"]}}}
                ]);
                let d = call_model(app, AFTER_FIX_PROMPT, &ctx, &tools).await;
                let (n, a) = match d {
                    Some((Some(n), a, _)) => (n, a),
                    _ => ("retry_step".to_string(), json!({"note": "（本地 agent 模型暂不可用）修复已完成，重试原步骤"})),
                };
                let note = a["note"].as_str().unwrap_or("").trim().to_string();
                match n.as_str() {
                    "step_done" => {
                        ex.log("agent", format!("{}，「{}」已由修复完成，继续下一步", note.trim_end_matches('。'), step.title));
                        return Next::Done;
                    }
                    "ask_user" => {
                        ask_directly = Some(note);
                        continue;
                    }
                    _ => {
                        ex.log("agent", if note.is_empty() { format!("修复完成，重试「{}」", step.title) } else { note });
                        return Next::Retry;
                    }
                }
            }
            _ => match decide_user(ex, step, &note).await {
                User::Next(n) => return n,
                User::Answer(text) => {
                    ex.log("user", format!("回答 Radeon Arena：{}", head_chars(&text, 400)));
                    card = match client() {
                        Ok(c) => match c.answer(sid, &text, profile.clone()).await {
                            Ok(r) => arena_api::reply(app, r).0,
                            Err(e) => json!({"error": format!("{e:#}")}),
                        },
                        Err(e) => json!({"error": e.1}),
                    };
                    continue;
                }
                User::Fix(id) => {
                    let Some(f) = fixes.iter().find(|f| f.id == id) else {
                        ask_directly = Some(format!("没有修复 {id}"));
                        continue;
                    };
                    ex.log("user", format!("执行修复「{}」", f.label));
                    match run_fix(app, sid, ex, step, f, source).await {
                        Err(stop) => return stop,
                        Ok(Some((fid, ferr))) => {
                            ex.log("agent", "修复没有成功，把新的报错交给 Radeon Arena…");
                            card = report(app, sid, &fid, &ferr, &profile).await;
                            ask_directly = Some("修复没有成功".into());
                            continue;
                        }
                        Ok(None) => {
                            ex.log("agent", format!("修复完成，重试「{}」", step.title));
                            return Next::Retry;
                        }
                    }
                }
            },
        }
    }
}

enum User {
    Next(Next),
    /// 回答 Radeon Arena 的问题
    Answer(String),
    /// 用户确认执行某个修复
    Fix(String),
}

/// 把一步的报错交给 Radeon Arena，返回它的结果（与 /issue 的返回格式相同），失败时为 `{error}`。
async fn report(app: &Shared, sid: &str, step_id: &str, err: &str, profile: &Value) -> Value {
    match client() {
        Ok(c) => match c.report_issue(sid, step_id, err, profile.clone()).await {
            Ok(r) => arena_api::reply(app, r).0,
            Err(e) => json!({"error": format!("{e:#}")}),
        },
        Err(e) => json!({"error": e.1}),
    }
}

/// 执行一个修复的全部命令。Ok(None) 全部成功；Ok(Some((步骤, 报错))) 有一条失败；Err 表示用户停止。
async fn run_fix(app: &Shared, sid: &str, ex: &Arc<Exec>, plan_step: &Step, f: &agent::Fix, source: &mut Option<Source>) -> Result<Option<(String, String)>, Next> {
    for s in &f.steps {
        // 修复的步骤 id 已经是 `<fix id>.<step id>`（见 arena_api::reply）；没带前缀时补上
        let id = if s.id.starts_with(&format!("{}.", f.id)) { s.id.clone() } else { format!("{}.{}", f.id, s.id) };
        let s = Step { id, ..s.clone() };
        match run_one(app, sid, ex, &s, source, Some(&plan_step.id)).await {
            RunResult::Ok | RunResult::Manual(Outcome::Done) | RunResult::Manual(Outcome::Skip) => {}
            RunResult::Manual(Outcome::Stop) | RunResult::UserStop => return Err(Next::Stop),
            RunResult::Failed(_, err) => return Ok(Some((s.id, err))),
        }
    }
    Ok(None)
}

/// 停下来请用户决定：执行某个修复、回答问题、重试、跳过、已完成或停止。
async fn decide_user(ex: &Arc<Exec>, step: &Step, note: &str) -> User {
    if !note.is_empty() {
        ex.log("agent", format!("{}。请您决定下一步。", note.trim_end_matches('。')));
    }
    ex.step(&step.id, |s| s.state = "failed".into());
    let a = ex.wait_user(json!({"kind": "decision", "step_id": step.id, "title": step.title, "note": note})).await;
    if let Some(t) = a["value"]["answer"].as_str() {
        return User::Answer(t.to_string());
    }
    let v = a["value"].as_str().unwrap_or("");
    if let Some(id) = v.strip_prefix("fix:") {
        return User::Fix(id.to_string());
    }
    User::Next(match v {
        "retry" => {
            ex.log("user", format!("重试「{}」", step.title));
            Next::Retry
        }
        "skip" => Next::Skip,
        "done" => {
            ex.log("user", format!("「{}」已完成", step.title));
            Next::Done
        }
        _ => Next::Stop,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn paths_in_commands() {
        let p = super::watched_paths(r#"curl.exe -L -o "C:\AI\Models\x.gguf" https://hf.co/a; Expand-Archive C:\AI\strata.zip -DestinationPath C:\AI\strata"#);
        let s: Vec<String> = p.iter().map(|x| x.display().to_string()).collect();
        assert!(s.contains(&r"C:\AI\Models\x.gguf".to_string()) && s.contains(&r"C:\AI\strata".to_string()), "{s:?}");
        assert!(!s.iter().any(|x| x.starts_with("https")));
    }

    /// 真机测试（要登录 Radeon Arena，约 8 分钟）：一步卡住不动，本地 agent 应判断卡住并结束整棵进程树。
    /// cargo test --release -p rlh-server -- --ignored agent_stops_stuck_step --nocapture
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn agent_stops_stuck_step() {
        use super::*;
        let app: Shared = Arc::new(crate::App {
            plan: rlh_core::plan::Plan::builtin().unwrap(),
            token: "t".into(),
            jobs: Mutex::new(HashMap::new()),
            active: Mutex::new(None),
            shutdown: Notify::new(),
            arena_steps: Mutex::new(HashMap::new()),
            arena_plans: Mutex::new(HashMap::new()),
            arena_runs: Mutex::new(HashMap::new()),
            agent_sessions: crate::agent_api::Store::default(),
            execs: Mutex::new(HashMap::new()),
        });
        let step = Step { id: "s1".into(), title: "下载运行时".into(), run: "Write-Output 'connecting to example.invalid'; powershell.exe -NoProfile -Command 'Start-Sleep 913'".into(),
                          expect: "下载完成".into(), needs_admin: false, risk: None };
        let ex = Arc::new(Exec { view: Mutex::new(View { session_id: "local-test".into(), status: "running".into(), steps: vec![StepView { id: "s1".into(), title: step.title.clone(), ..Default::default() }], ..Default::default() }),
                                 answer: Mutex::new(None), stop: AtomicBool::new(false), wake: Notify::new() });
        let (a2, e2) = (app.clone(), ex.clone());
        let t0 = Instant::now();
        let h = tokio::spawn(async move { drive(&a2, "local-test", &e2, vec![step], 0, None).await });
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let v = ex.view.lock().unwrap().clone();
            if v.waiting.is_some() || t0.elapsed() > Duration::from_secs(900) {
                for l in &v.log {
                    println!("{} {}", l["who"], l["text"]);
                }
                println!("output: {}", v.steps[0].output);
                break;
            }
        }
        let left = rlh_core::proc::run_capture("powershell.exe", &["-NoProfile", "-Command", "@(Get-CimInstance Win32_Process | ? { $_.CommandLine -match 'Start-Sleep 913' -and $_.CommandLine -notmatch 'CimInstance' }).Count"]).unwrap();
        ex.stop.store(true, Ordering::SeqCst);
        let st = h.await.unwrap();
        println!("status {st}, {:.0}s, left {}", t0.elapsed().as_secs_f64(), left.trim());
        assert_eq!(left.trim(), "0");
        assert!(ex.view.lock().unwrap().steps[0].output.contains("已终止"));
    }
}
