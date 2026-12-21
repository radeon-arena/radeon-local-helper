//! `/api/v1/arena/*`：Radeon Arena A2A 代理和部署 agent 执行接口。
//!
//! 前端只能执行 A2A 在本会话里下发过的步骤（按 step_id 引用），不能提交任意命令；
//! 每次执行都要带 `"confirm": true`，表示用户已在界面上确认。
//! A2A 生成方案可能要几分钟，相关请求会一直等到出结果。
//!
//! 应用登录（`/api/v1/login`）：调用 Radeon Arena 的操作需要先登录（GitHub 或邮箱验证码）；图形界面不登录也能打开，用到时弹出登录框；
//! 部署和全部 `/arena/*` 接口未登录时返回 401 `login_required`。

use super::{ApiError, ApiResult, Shared};
use rlh_core::agent::{self, Step};
use rlh_core::arena::{self, Client, Reply};
use rlh_core::hw;
use axum::extract::{Path, Query, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

pub fn routes() -> Router<Shared> {
    let login = Router::new()
        .route("/api/v1/login", get(account).post(login_device).delete(logout))
        .route("/api/v1/login/continue", post(login_continue))
        .route("/api/v1/login/email", post(login_email))
        .route("/api/v1/login/verify", post(login_verify));
    let arena = Router::new()
        .route("/api/v1/arena/profile", get(profile))
        .route("/api/v1/arena/ask", post(ask))
        .route("/api/v1/arena/sessions", post(start))
        .route("/api/v1/arena/guided", post(start_guided))
        .route("/api/v1/arena/sessions/{sid}/choose", post(choose))
        .route("/api/v1/arena/sessions/{sid}", get(status))
        .route("/api/v1/arena/sessions/{sid}/answer", post(answer))
        .route("/api/v1/arena/sessions/{sid}/steps", get(steps))
        .route("/api/v1/arena/sessions/{sid}/steps/{step_id}/run", post(run_step))
        .route("/api/v1/arena/sessions/{sid}/issue", post(issue))
        .route("/api/v1/arena/sessions/{sid}/result", post(result))
        .route("/api/v1/arena/sessions/{sid}/register", post(register))
        .route("/api/v1/arena/sessions/{sid}/removed", post(removed))
        .route_layer(middleware::from_fn(login_gate));
    login.merge(arena)
}

/// 部署和 A2A 操作前的登录检查。
pub async fn require_login() -> ApiResult<()> {
    client()?.require_login().await.map(|_| ()).map_err(|e| ApiError(StatusCode::UNAUTHORIZED, format!("{e:#}")))
}

async fn login_gate(req: Request, next: Next) -> Response {
    match require_login().await {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

pub(crate) fn client() -> ApiResult<Client> {
    Client::new().map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))
}

pub(crate) fn upstream(e: anyhow::Error) -> ApiError {
    let m = format!("{e:#}");
    let code = if m.contains("还没有登录") || m.contains("凭据已失效") {
        StatusCode::UNAUTHORIZED
    } else if m.contains("限流") {
        StatusCode::TOO_MANY_REQUESTS
    } else if m.contains("本机没有会话") {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_GATEWAY
    };
    ApiError(code, m)
}

pub(crate) async fn local_profile(app: &Shared) -> ApiResult<Value> {
    let h = tokio::task::spawn_blocking(hw::detect).await.map_err(|e| anyhow::anyhow!(e))?;
    Ok(arena::profile(&h?, &app.plan))
}

/// 记下 A2A 下发的步骤（方案步骤用原 id，修复步骤用 `<fix id>.<step id>`），供执行接口引用。
fn remember(app: &Shared, r: &Reply) {
    if r.schema() == "radeonrun.plan/v1" {
        app.arena_plans.lock().unwrap().insert(r.session_id.clone(), r.result.clone());
    }
    let mut found: Vec<Step> = agent::steps_of(&r.result);
    for f in agent::fixes_of(&r.result) {
        for s in f.steps {
            found.push(Step { id: format!("{}.{}", f.id, s.id), ..s });
        }
    }
    if found.is_empty() {
        return;
    }
    let mut m = app.arena_steps.lock().unwrap();
    let e = m.entry(r.session_id.clone()).or_default();
    for s in found {
        e.insert(s.id.clone(), s);
    }
}

/// 本会话的某一步：先找内存里的；本程序重启过（内存清空）就从本机记下的状态文件里找方案和最近的修复。
fn lookup_step(app: &Shared, sid: &str, step_id: &str) -> Option<Step> {
    if let Some(s) = app.arena_steps.lock().unwrap().get(sid).and_then(|m| m.get(step_id).cloned()) {
        return Some(s);
    }
    let cur = rlh_core::arena::session_entry(sid)?["current_state"].clone();
    let mut found = agent::steps_of(&cur["plan"]);
    for f in agent::fixes_of(&cur["last_fix"]) {
        for s in f.steps {
            found.push(Step { id: format!("{}.{}", f.id, s.id), ..s });
        }
    }
    found.into_iter().find(|s| s.id == step_id)
}

/// 本会话的方案：内存里没有（重启过）就取本机状态文件里记下的。
fn lookup_plan(app: &Shared, sid: &str) -> Option<Value> {
    if let Some(p) = app.arena_plans.lock().unwrap().get(sid).cloned() {
        return Some(p);
    }
    Some(rlh_core::arena::session_entry(sid)?["current_state"]["plan"].clone()).filter(Value::is_object)
}

pub(crate) fn is_admin_cached() -> bool {
    static ADMIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ADMIN.get_or_init(agent::is_admin)
}

pub(crate) fn reply(app: &Shared, r: Reply) -> Json<Value> {
    remember(app, &r);
    let fixes = agent::fixes_of(&r.result)
        .into_iter()
        .map(|f| {
            let id = f.id.clone();
            json!({"id": f.id, "label": f.label, "steps": f.steps.into_iter().map(|s| Step { id: format!("{id}.{}", s.id), ..s }).collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    Json(json!({
        "session_id": r.session_id,
        "state": r.state,
        "schema": r.schema(),
        "summary": r.summary,
        "steps": agent::steps_of(&r.result),
        "fixes": fixes,
        // 需要管理员的步骤在不是管理员时会被拒绝：界面在执行前就提示，不等跑到那一步才停
        "admin": is_admin_cached(),
        // Linux 上需要 sudo 的步骤由用户在终端执行（界面按手动步骤处理）
        "platform": std::env::consts::OS,
        "result": r.result,
    }))
}

/// 图形界面自己的登录确认。Arena 凭据与 radeon-mcp、命令行共用，可能早就存在；
/// 图形界面第一次打开（或退出、重装后）仍按未登录处理，用户在登录框里点“使用此账户继续”或完成 GitHub 授权后才进入。
fn app_session_file() -> std::path::PathBuf {
    rlh_core::paths::home().join("app-session")
}

fn set_app_session(on: bool) {
    let f = app_session_file();
    if on {
        let _ = std::fs::create_dir_all(rlh_core::paths::home());
        let _ = std::fs::write(f, b"1");
    } else {
        let _ = std::fs::remove_file(f);
    }
}

/// 登录状态：`{agent_url, signed_in, app_session, detail?}`；连不上 Arena 时按本机凭据给出 `signed_in` 并带 `offline: true`。
/// `app_session` 表示用户已在图形界面里确认过登录。
async fn account() -> ApiResult<Json<Value>> {
    let c = client()?;
    let mut v = match c.whoami().await {
        Ok(w) => serde_json::to_value(w).unwrap_or_default(),
        Err(_) => json!({"agent_url": arena::agent_url(), "signed_in": c.signed_in(), "offline": true}),
    };
    let signed_in = v["signed_in"].as_bool().unwrap_or(false);
    if !signed_in {
        set_app_session(false);
    }
    v["app_session"] = json!(signed_in && app_session_file().exists());
    v["device_login"] = json!(DEVICE_LOGIN.lock().unwrap().1);
    Ok(Json(v))
}

/// 用本机已有的 Arena 账户进入图形界面。
async fn login_continue() -> ApiResult<Json<Value>> {
    require_login().await?;
    set_app_session(true);
    Ok(Json(json!({"app_session": true})))
}

async fn logout() -> ApiResult<Json<Value>> {
    set_app_session(false);
    let revoked = client()?.logout().await?;
    Ok(Json(json!({"signed_in": false, "revoked": revoked})))
}

#[derive(Deserialize)]
struct Email {
    email: String,
}

async fn login_email(Json(b): Json<Email>) -> ApiResult<Json<Value>> {
    Ok(Json(client()?.register_start(&b.email).await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?))
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

/// 邮箱验证码登录第二步；成功后同 GitHub 登录一样记下图形界面已确认登录。
async fn login_verify(Json(b): Json<Code>) -> ApiResult<Json<Value>> {
    let v = client()?.register_verify(&b.code).await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    set_app_session(true);
    Ok(Json(v))
}

/// 最近一次设备授权登录的编号和状态：`pending` 等待确认、`done` 已登录、`denied` 用户拒绝、`failed` 超时或出错。
static DEVICE_LOGIN: std::sync::Mutex<(u64, &str)> = std::sync::Mutex::new((0, ""));

fn begin_device_login() -> u64 {
    let mut g = DEVICE_LOGIN.lock().unwrap();
    *g = (g.0 + 1, "pending");
    g.0
}

/// 只有仍是最近一次登录时才记结果，旧的一次不盖掉新的。
fn end_device_login(attempt: u64, state: &'static str) {
    let mut g = DEVICE_LOGIN.lock().unwrap();
    if g.0 == attempt {
        g.1 = state;
    }
}

fn device_login_state(outcome: &anyhow::Result<()>) -> &'static str {
    match outcome {
        Ok(()) => "done",
        Err(e) if e.downcast_ref::<arena::DeviceDenied>().is_some() => "denied",
        Err(_) => "failed",
    }
}

#[derive(Deserialize)]
struct LoginOptions {
    #[serde(default)]
    qr: bool,
}

// 二维码里只放本机所连 Radeon Arena 的设备授权页（`page`）和用户可见的确认码。
// 别的站点、多出来的参数、设备凭据都不放：手机扫到的只能是用户正在登录的那个服务。
fn device_qr(uri: &str, code: &str, page: &str) -> ApiResult<Vec<String>> {
    use qrcodegen::{QrCode, QrCodeEcc};
    if code.is_empty() || code.len() > 64 || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || (uri != page && uri != format!("{page}?code={code}"))
    {
        return Err(ApiError(StatusCode::BAD_GATEWAY, "Radeon Arena 返回的设备授权地址或确认码无效".into()));
    }
    let qr = QrCode::encode_text(uri, QrCodeEcc::Medium)
        .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "无法生成登录二维码".into()))?;
    Ok((0..qr.size()).map(|y| {
        (0..qr.size()).map(|x| if qr.get_module(x, y) { '1' } else { '0' }).collect()
    }).collect())
}

/// Arena 设备授权：本机窗口和扫码登录共用同一次设备授权及后台轮询。
async fn login_device(Query(options): Query<LoginOptions>) -> ApiResult<Json<Value>> {
    let c = client()?;
    let s = c.device_start("Radeon Deploy Helper").await.map_err(upstream)?;
    // 这个地址会交给界面在登录窗口里打开：只接受 https（本机调试时接受 127.0.0.1 / localhost）
    let uri = s["verification_uri_complete"].as_str().or(s["verification_uri"].as_str()).unwrap_or("");
    if !(uri.starts_with("https://") || uri.starts_with("http://127.0.0.1") || uri.starts_with("http://localhost")) {
        return Err(ApiError(StatusCode::BAD_GATEWAY, "Radeon Arena 返回的登录地址无效".into()));
    }
    let mut reply = json!({
        "verification_uri": uri,
        "user_code": s["user_code"],
        "expires_in": s["expires_in"],
    });
    if options.qr {
        // 默认是 https://radeon-arena.com/device；助手指向别的 Radeon Arena（本机、预发）时跟着变
        let page = format!("{}/device", c.origin());
        reply["qr"] = json!(device_qr(uri, s["user_code"].as_str().unwrap_or_default(), &page)?);
    }
    let attempt = begin_device_login();
    tokio::spawn(async move {
        let ttl = s["expires_in"].as_u64().unwrap_or(600);
        let outcome = match Client::new() {
            Ok(c) => c.device_finish(&s, Duration::from_secs(ttl)).await.map(|_| ()),
            Err(e) => Err(e),
        };
        if outcome.is_ok() {
            set_app_session(true);
        }
        end_device_login(attempt, device_login_state(&outcome));
    });
    Ok(Json(reply))
}

async fn profile(State(app): State<Shared>) -> ApiResult<Json<Value>> {
    Ok(Json(local_profile(&app).await?))
}

#[derive(Deserialize)]
struct Question {
    question: String,
}

async fn ask(State(app): State<Shared>, Json(b): Json<Question>) -> ApiResult<Json<Value>> {
    let p = local_profile(&app).await?;
    let r = client()?.ask(&b.question, p).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

#[derive(Deserialize)]
struct Need {
    need: String,
}

async fn start(State(app): State<Shared>, Json(b): Json<Need>) -> ApiResult<Json<Value>> {
    if b.need.trim().is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "need 不能为空".into()));
    }
    let p = local_profile(&app).await?;
    let r = client()?.start(p, &b.need).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

/// 分步部署：带本机配置调用 A2A，返回框架推荐（radeonrun.options/v1）。
/// 请求体可选：`{"need": "用户的第一句话"}`；没有请求体也可以。
async fn start_guided(State(app): State<Shared>, body: axum::body::Bytes) -> ApiResult<Json<Value>> {
    let need = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        let v: Value = serde_json::from_slice(&body)
            .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("请求体不是合法 JSON：{e}")))?;
        v.get("need").and_then(Value::as_str).map(str::to_owned)
    };
    let p = local_profile(&app).await?;
    let r = client()?.start_guided(p, need.as_deref()).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

#[derive(Deserialize)]
struct Choice {
    stage: String,
    choice: String,
}

/// 分步部署的一步：用用户的选择原样调用 A2A（本地不判断、不限制），返回下一步推荐或方案。
async fn choose(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<Choice>) -> ApiResult<Json<Value>> {
    if b.choice.trim().is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "choice 不能为空".into()));
    }
    let p = local_profile(&app).await?;
    let r = client()?.choose(&sid, &b.stage, &b.choice, p).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

async fn status(State(app): State<Shared>, Path(sid): Path<String>) -> ApiResult<Json<Value>> {
    let r = client()?.status(&sid).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

async fn answer(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<Text>) -> ApiResult<Json<Value>> {
    let p = local_profile(&app).await?;
    let r = client()?.answer(&sid, &b.text, p).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

async fn steps(State(app): State<Shared>, Path(sid): Path<String>) -> Json<Value> {
    let m = app.arena_steps.lock().unwrap();
    let mut v: Vec<Step> = m.get(&sid).map(|e| e.values().cloned().collect()).unwrap_or_default();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    Json(json!({"steps": v}))
}

#[derive(Deserialize)]
struct RunReq {
    #[serde(default)]
    confirm: bool,
    /// 失败时自动调用 A2A 拿修复办法（默认是）
    #[serde(default = "yes")]
    report_issue: bool,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    /// 用户选的下载源（huggingface / hf-mirror / modelscope）；连不上 huggingface.co 时必须先问用户
    #[serde(default)]
    source: Option<String>,
}

fn yes() -> bool {
    true
}

/// 执行 A2A 下发的某一步。只接受本会话出现过的 step_id，且必须 confirm=true。
async fn run_step(
    State(app): State<Shared>,
    Path((sid, step_id)): Path<(String, String)>,
    Json(b): Json<RunReq>,
) -> ApiResult<Json<Value>> {
    if !b.confirm {
        return Err(ApiError(StatusCode::BAD_REQUEST, "执行前需要用户确认（confirm: true）".into()));
    }
    let step = lookup_step(&app, &sid, &step_id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 没有步骤 {step_id}")))?;
    let source = b.source.as_deref().and_then(rlh_core::net::Source::parse);
    if source.is_none() {
        // 要从 Hugging Face 下载而本机连不上：不自动换源，先把各站点能否连通交给界面，由用户选
        if let Some(reach) = rlh_core::net::blocked(&step.run).await {
            let reachable: Vec<Value> = reach.into_iter().map(|(h, ok)| serde_json::json!({"host": h, "ok": ok})).collect();
            return Ok(Json(serde_json::json!({"ok": false, "need_source": true, "reachable": reachable})));
        }
    }
    {
        let mut active = app.active.lock().unwrap();
        if let Some(a) = active.as_ref() {
            return Err(ApiError(StatusCode::CONFLICT, format!("已有任务在进行：{a}")));
        }
        *active = Some(format!("arena {sid} {step_id}"));
    }
    let timeout = Duration::from_secs(b.timeout_seconds.unwrap_or(3600).clamp(10, 6 * 3600));
    // 用户在界面上点“停止”时连接断开，这个函数会被中途丢弃（命令进程随之结束），用守卫保证锁被释放
    struct Release<'a>(&'a Shared);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            *self.0.active.lock().unwrap() = None;
        }
    }
    let release = Release(&app);
    let rep = rlh_core::noop_reporter();
    let r = agent::run_step(&step, timeout, &rep, source).await;
    drop(release);
    // 部署记录：实际执行过的命令和结果（修复步骤也在内，可能装到了方案以外的地方）
    app.arena_runs.lock().unwrap().entry(sid.clone()).or_default().push(json!({
        "id": step.id, "title": step.title, "run": step.run, "needs_admin": step.needs_admin,
        "ok": r.as_ref().map(|x| x.ok).unwrap_or(false),
        "exit_code": r.as_ref().ok().and_then(|x| x.exit_code),
        "download_source": source.map(|s| format!("{s:?}")),
        "at": rlh_core::state::now(),
    }));
    let (run, err_text) = match r {
        Ok(run) => {
            let e = (!run.ok).then(|| format!("exit={:?}\n{}", run.exit_code, run.output));
            (Some(run), e)
        }
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    // 进度记在本机的对话描述里；A2A 上的对话过期后续聊时交给它
    if let Ok(c) = client() {
        c.mark_step(&sid, &step_id, if err_text.is_none() { "done" } else { "failed" });
    }
    let mut fix = Value::Null;
    if let (Some(err), true) = (&err_text, b.report_issue) {
        let p = local_profile(&app).await?;
        match client()?.report_issue(&sid, &step_id, err, p).await {
            Ok(r) => fix = reply(&app, r).0,
            Err(e) => fix = json!({"error": format!("{e:#}")}),
        }
    }
    let what = format!("step {step_id} \"{}\"", step.title);
    super::agent_api::note(&app, &sid, match &err_text {
        None => format!("{what} succeeded"),
        Some(e) => format!("{what} failed: {}; Radeon Arena was sent the error{}", e.chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect::<String>(), if fix.get("schema").is_some() { " and returned fixes" } else { "" }),
    });
    Ok(Json(json!({"ok": err_text.is_none(), "run": run, "error": err_text, "fix": fix})))
}

#[derive(Deserialize)]
struct IssueReq {
    step_id: String,
    error_text: String,
}

async fn issue(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<IssueReq>) -> ApiResult<Json<Value>> {
    let p = local_profile(&app).await?;
    let r = client()?.report_issue(&sid, &b.step_id, &b.error_text, p).await.map_err(upstream)?;
    Ok(reply(&app, r))
}

#[derive(Deserialize)]
struct ResultReq {
    success: bool,
    #[serde(default)]
    note: String,
}

/// 方案执行完后，把方案里的服务地址登记进“本地服务”。地址取自本会话 A2A 给的方案，只接受本机地址。
async fn register(State(app): State<Shared>, Path(sid): Path<String>) -> ApiResult<Json<Value>> {
    let plan = lookup_plan(&app, &sid).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("会话 {sid} 还没有方案")))?;
    let label = plan["engine"].as_str().unwrap_or_default().to_string();
    let model = plan["model"].as_str().unwrap_or_default().to_string();
    let endpoint = plan["endpoint"].clone();
    let record = deployment_record(&app, &sid, &plan);
    let d = tokio::task::spawn_blocking(move || rlh_core::deploy::register_external(&label, &model, &endpoint, &sid, Some(record)))
        .await
        .map_err(|e| anyhow::anyhow!(e))?
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    let running = rlh_core::verify::wait_ready_auth(&format!("{}/models", d.base_url), d.api_key.as_deref(), Duration::from_secs(5))
        .await
        .is_ok();
    super::agent_api::note(&app, &d.session_id.clone().unwrap_or_default(), format!("all plan steps done; service registered at {} (model {}), responding: {running}", d.base_url, d.served_model));
    Ok(Json(json!({"deployment": d, "running": running})))
}

/// 部署记录：方案（含每步命令）、它创建或改动的东西、实际执行过的步骤和修复。服务进程在登记时补上。
/// 本程序重启过（内存里没有执行记录）时，用本机状态文件里各步的状态代替。
fn deployment_record(app: &Shared, sid: &str, plan: &Value) -> Value {
    let mut executed = app.arena_runs.lock().unwrap().get(sid).cloned().unwrap_or_default();
    if executed.is_empty() {
        if let Some(cur) = rlh_core::arena::session_entry(sid).map(|e| e["current_state"].clone()) {
            executed = cur["steps"].as_array().cloned().unwrap_or_default();
        }
    }
    let steps: Vec<Value> = plan["steps"]
        .as_array()
        .map(|a| a.iter().map(|s| json!({"id": s["id"], "title": s["title"], "run": s["run"], "needs_admin": s["needs_admin"]})).collect())
        .unwrap_or_default();
    json!({
        "session_id": sid,
        "registered_at": rlh_core::state::now(),
        "os": if cfg!(windows) { "windows" } else { "linux" },
        "plan": {"title": plan["title"], "summary": plan["summary"], "engine": plan["engine"], "model": plan["model"],
                 "quantization": plan["quantization"], "method": plan["method"], "notes": plan["notes"], "steps": steps},
        "footprint": plan["footprint"].as_array().cloned().unwrap_or_default(),
        "executed": executed,
        "endpoint": {"base_url": plan["endpoint"]["base_url"], "model": plan["endpoint"]["model"]},
    })
}

/// 移除方案执行完：按这段对话记下的要移除和保留的项目更新本地服务列表。
async fn removed(State(app): State<Shared>, Path(sid): Path<String>) -> ApiResult<Json<Value>> {
    let cur = rlh_core::arena::session_entry(&sid).map(|e| e["current_state"].clone()).unwrap_or_default();
    if cur["purpose"] != "remove" {
        return Err(ApiError(StatusCode::BAD_REQUEST, format!("会话 {sid} 不是移除对话")));
    }
    // 移除了哪些项目以 A2A 方案里的 removes 为准（地址、路径都取自本机记录，不接受前端传入）
    let removes = lookup_plan(&app, &sid).unwrap_or_else(|| cur["plan"].clone())["removes"].as_array().cloned().unwrap_or_default();
    let gone = tokio::task::spawn_blocking(move || rlh_core::deploy::finish_removal(&removes))
        .await
        .map_err(|e| anyhow::anyhow!(e))?
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    super::agent_api::note(&app, &sid, format!("all removal steps done; removed from the local services list: {}", if gone.is_empty() { "none (the services stay, without the removed items)".to_string() } else { gone.join(", ") }));
    Ok(Json(json!({"removed_from_list": gone})))
}

async fn result(State(app): State<Shared>, Path(sid): Path<String>, Json(b): Json<ResultReq>) -> ApiResult<Json<Value>> {
    let p = local_profile(&app).await?;
    let r = client()?.report_result(&sid, b.success, &b.note, p).await.map_err(upstream)?;
    app.arena_steps.lock().unwrap().remove(&sid);
    app.arena_plans.lock().unwrap().remove(&sid);
    super::agent_api::end_arena(&app, &sid, format!("the user reported the result to Radeon Arena: {}", if b.success { "it works" } else { "it does not work" }));
    Ok(reply(&app, r))
}

#[cfg(test)]
mod device_login_tests {
    use super::{begin_device_login, device_login_state, device_qr, end_device_login, DEVICE_LOGIN};
    use rlh_core::arena::DeviceDenied;

    #[test]
    fn qr_only_encodes_the_device_page_and_matching_user_code() {
        let page = "https://radeon-arena.com/device";
        let code = "ABCD-EFGH";
        let link = format!("{page}?code={code}");
        let Ok(rows) = device_qr(&link, code, page) else { panic!("valid device link rejected") };
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|row| row.len() == rows.len() && row.bytes().all(|b| matches!(b, b'0' | b'1'))));
        assert!(device_qr(page, code, page).is_ok());
        assert!(device_qr(&link, "OTHER", page).is_err());
        assert!(device_qr(&format!("{link}&extra=value"), code, page).is_err());
        assert!(device_qr("https://example.org/device", code, page).is_err());
        assert!(device_qr("https://www.radeon-arena.com/device", code, page).is_err());
        assert!(device_qr(page, "", page).is_err());
        assert!(device_qr(page, "ABCD&extra=value", page).is_err());
        // 助手连的是别的 Radeon Arena（本机调试、预发）时，认的是那个服务自己的设备授权页
        let local = "http://127.0.0.1:9310/device";
        assert!(device_qr(&format!("{local}?code={code}"), code, local).is_ok());
        assert!(device_qr(&link, code, local).is_err());
        assert!(device_qr(&format!("{local}?code={code}"), code, page).is_err());
    }

    #[test]
    fn the_outcome_names_a_refusal_and_an_older_attempt_does_not_overwrite_a_newer_one() {
        assert_eq!(device_login_state(&Ok(())), "done");
        assert_eq!(device_login_state(&Err(DeviceDenied.into())), "denied");
        assert_eq!(device_login_state(&Err(anyhow::anyhow!("设备授权超时"))), "failed");

        let first = begin_device_login();
        let second = begin_device_login();
        assert_eq!(DEVICE_LOGIN.lock().unwrap().1, "pending");
        end_device_login(first, "denied");
        assert_eq!(DEVICE_LOGIN.lock().unwrap().1, "pending");
        end_device_login(second, "denied");
        assert_eq!(DEVICE_LOGIN.lock().unwrap().1, "denied");
    }
}
