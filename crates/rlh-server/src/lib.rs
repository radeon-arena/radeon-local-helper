//! 本地服务接口：把 rlh-core 的能力以 HTTP + SSE 暴露给任意前端
//! （本程序的桌面界面、Cherry Studio 之类的客户端、VS Code 扩展、命令行）。
//!
//! - 只监听 127.0.0.1；除 `/api/v1/health` 外都要 `Authorization: Bearer <token>`。
//! - 发现文件（数据目录下的 `daemon.json`，Windows 为 `%LOCALAPPDATA%\RadeonLocalHelper`，
//!   Linux 为 `~/.local/share/RadeonLocalHelper`）写明地址和 token，同一用户下的前端读它即可连接。
//! - 部署是后台任务：POST 立即返回任务 id，进度用 SSE 订阅或轮询。

use rlh_core::deploy::{self, DeployRequest, DeployResult};
use rlh_core::plan::Plan;
use rlh_core::{hw, paths, proc, Event, Reporter};
use anyhow::Result;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, Notify};

mod agent_api;
mod arena_api;

pub const API_VERSION: &str = "1";
pub const DEFAULT_PORT: u16 = 13400;

pub struct ServerConfig {
    pub port: Option<u16>,
    pub plan: Plan,
    /// 不填则随机生成
    pub token: Option<String>,
    pub write_discovery: bool,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Discovery {
    pub url: String,
    pub token: String,
    pub pid: u32,
    pub version: String,
    pub api_version: String,
}

pub fn discovery_file() -> std::path::PathBuf {
    paths::home().join("daemon.json")
}

pub fn read_discovery() -> Option<Discovery> {
    serde_json::from_str(&std::fs::read_to_string(discovery_file()).ok()?).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
struct JobView {
    id: String,
    kind: &'static str,
    request: DeployRequest,
    status: JobStatus,
    created_at: u64,
    finished_at: Option<u64>,
    /// 步骤与日志（不含进度）
    events: Vec<Event>,
    /// 最近一次进度
    progress: Option<Event>,
    result: Option<DeployResult>,
    error: Option<String>,
    /// 失败时由在线模型给出的原因和处理步骤（未登录或调用失败时为空）
    diagnosis: Option<String>,
}

struct Job {
    view: Mutex<JobView>,
    tx: broadcast::Sender<Event>,
    done: Notify,
}

struct App {
    plan: Plan,
    token: String,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    active: Mutex<Option<String>>,
    shutdown: Notify,
    /// A2A 各会话下发过的步骤（会话号 → step_id → 步骤）
    arena_steps: Mutex<HashMap<String, HashMap<String, rlh_core::agent::Step>>>,
    /// A2A 各会话最近一次给的方案（radeonrun.plan/v1），登记本地服务时只用这里的地址，不信前端传来的
    arena_plans: Mutex<HashMap<String, serde_json::Value>>,
    /// A2A 各会话实际执行过的步骤和修复（命令、结果、下载源），登记本地服务时写进部署记录
    arena_runs: Mutex<HashMap<String, Vec<serde_json::Value>>>,
    /// Assistant 对话的本地 agent 会话
    agent_sessions: agent_api::Sessions,
}

type Shared = Arc<App>;

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut err = serde_json::json!({"message": self.1});
        if self.0 == StatusCode::UNAUTHORIZED && self.1.contains("登录") {
            // 前端据此引导用户走 POST /api/v1/login
            err["code"] = "login_required".into();
        }
        (self.0, Json(serde_json::json!({"error": err}))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

type ApiResult<T> = std::result::Result<T, ApiError>;

fn random_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(State(app): State<Shared>, headers: HeaderMap, req: Request, next: Next) -> Response {
    let ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| ct_eq(t.as_bytes(), app.token.as_bytes()))
        .unwrap_or(false);
    if !ok {
        return ApiError(StatusCode::UNAUTHORIZED, "缺少或错误的 token（见 daemon.json）".into()).into_response();
    }
    next.run(req).await
}

pub async fn serve(cfg: ServerConfig) -> Result<()> {
    let port = match cfg.port {
        Some(p) => p,
        None => proc::free_port(DEFAULT_PORT),
    };
    let token = cfg.token.unwrap_or_else(random_token);
    let app: Shared = Arc::new(App {
        plan: cfg.plan,
        token: token.clone(),
        jobs: Mutex::new(HashMap::new()),
        active: Mutex::new(None),
        shutdown: Notify::new(),
        arena_steps: Mutex::new(HashMap::new()),
        arena_plans: Mutex::new(HashMap::new()),
        arena_runs: Mutex::new(HashMap::new()),
        agent_sessions: agent_api::Store::default(),
    });

    let protected = Router::new()
        .route("/api/v1/hardware", get(hardware))
        .route("/api/v1/options", get(options))
        .route("/api/v1/deployments", get(list_deployments).post(create_deployment))
        .route("/api/v1/deployments/{framework}", delete(stop_deployment))
        .route("/api/v1/jobs/{id}", get(get_job))
        .route("/api/v1/jobs/{id}/events", get(job_events))
        .route("/api/v1/shutdown", post(shutdown))
        .route("/api/v1/cloud/account", get(account))
        .route("/api/v1/cloud/chat", post(cloud_chat))
        .merge(arena_api::routes())
        .merge(agent_api::routes())
        .route_layer(middleware::from_fn_with_state(app.clone(), auth));
    let router = Router::new()
        .route("/api/v1/health", get(health))
        .route("/ui", get(ui))
        .merge(protected)
        .with_state(app.clone());

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let url = format!("http://127.0.0.1:{port}");
    if cfg.write_discovery {
        let d = Discovery {
            url: url.clone(),
            token,
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").into(),
            api_version: API_VERSION.into(),
        };
        paths::ensure_home()?;
        std::fs::write(discovery_file(), serde_json::to_string_pretty(&d)?)?;
    }
    eprintln!("本地服务接口：{url}");
    let app2 = app.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move { app2.shutdown.notified().await })
        .await?;
    if cfg.write_discovery {
        let _ = std::fs::remove_file(discovery_file());
    }
    Ok(())
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "RadeonLocalHelper",
        "version": env!("CARGO_PKG_VERSION"),
        "api_version": API_VERSION
    }))
}

async fn hardware() -> ApiResult<Json<hw::Hardware>> {
    let h = tokio::task::spawn_blocking(hw::detect).await.map_err(|e| anyhow::anyhow!(e))??;
    Ok(Json(h))
}

async fn options(State(app): State<Shared>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "plan_source": app.plan.source,
        "cloud": app.plan.cloud,
        "frameworks": app.plan.frameworks,
        "models": app.plan.models,
    }))
}

async fn list_deployments() -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(serde_json::json!({"deployments": deploy::list().await?})))
}

async fn stop_deployment(Path(framework): Path<String>) -> ApiResult<Json<serde_json::Value>> {
    let f = if framework == "all" { None } else { Some(framework.as_str()) };
    let stopped = deploy::stop(f)?;
    Ok(Json(serde_json::json!({"stopped": stopped})))
}

/// 图形界面（单页，静态内嵌）。页面本身不含凭据；本地服务 token 由启动器放在 URL 片段里传给页面，
/// 片段不会发到服务器，页面读出后存 sessionStorage 并从地址栏抹掉。
async fn ui() -> impl IntoResponse {
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
            (axum::http::header::HeaderName::from_static("content-security-policy"),
             "default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'"),
            (axum::http::header::HeaderName::from_static("x-frame-options"), "DENY"),
        ],
        include_str!("ui.html"),
    )
}

#[derive(serde::Deserialize)]
struct CloudChat {
    message: String,
    #[serde(default)]
    model: Option<String>,
}

/// 问在线模型一句话（图形界面的“在线模型”页用）。需要已登录。
async fn cloud_chat(State(app): State<Shared>, Json(b): Json<CloudChat>) -> ApiResult<Json<serde_json::Value>> {
    arena_api::require_login().await?;
    let spec = app.plan.cloud.as_ref().ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "方案里没有在线服务配置".into()))?;
    let (key, _) = rlh_core::cloud::load_key().ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "请先登录".into()))?;
    let msg: String = b.message.chars().take(8000).collect();
    // 没指定模型：按 Radeon Arena 的列表和用户在设置里选的来定（可能为空，即由 Radeon Arena 用它的默认模型）
    let model = match b.model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
        Some(m) => m,
        None => rlh_core::cloud::model_in_use(spec, &key, &rlh_core::settings::Settings::load().arena_model).await,
    };
    let reply = rlh_core::cloud::chat(spec, &key, &model, serde_json::json!([{"role": "user", "content": msg}]), 1500)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(serde_json::json!({"model": model, "reply": reply})))
}

/// 在线模型状态（凭据就是 Radeon Arena 登录，不返回凭据本身）。每次都向 Radeon Arena 重读模型列表：
/// `models` 是它的列表（第一个是它的默认模型），读不到为 `null`、原因在 `models_error`；
/// `model` 是现在用的那个（用户在设置里选的，或默认模型）。
async fn account(State(app): State<Shared>) -> Json<serde_json::Value> {
    let k = rlh_core::cloud::load_key();
    let (mut models, mut error) = (None, None);
    if let (Some((key, _)), Some(spec)) = (k.as_ref(), app.plan.cloud.as_ref()) {
        match rlh_core::cloud::models(spec, key, std::time::Duration::ZERO).await {
            Ok(m) => models = Some(m),
            Err(e) => error = Some(format!("{e:#}")),
        }
    }
    let model = models.as_deref().map(|m| rlh_core::cloud::pick(Some(m), &rlh_core::settings::Settings::load().arena_model));
    Json(serde_json::json!({
        "signed_in": k.is_some(),
        "key_source": k.map(|(_, s)| s),
        "cloud": app.plan.cloud,
        "models": models,
        "models_error": error,
        "model": model,
    }))
}

async fn shutdown(State(app): State<Shared>) -> Json<serde_json::Value> {
    app.shutdown.notify_one();
    Json(serde_json::json!({"status": "shutting_down"}))
}

async fn create_deployment(
    State(app): State<Shared>,
    Json(req): Json<DeployRequest>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    deploy::validate(&app.plan, &req).map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    arena_api::require_login().await?;
    let id = {
        let mut active = app.active.lock().unwrap();
        if let Some(a) = active.as_ref() {
            return Err(ApiError(StatusCode::CONFLICT, format!("已有部署任务在进行：{a}")));
        }
        let id = format!("job-{}-{}", rlh_core::state::now(), &random_token()[..6]);
        *active = Some(id.clone());
        id
    };
    let (tx, _) = broadcast::channel(256);
    let job = Arc::new(Job {
        view: Mutex::new(JobView {
            id: id.clone(),
            kind: "deploy",
            request: req.clone(),
            status: JobStatus::Running,
            created_at: rlh_core::state::now(),
            finished_at: None,
            events: vec![],
            progress: None,
            result: None,
            error: None,
            diagnosis: None,
        }),
        tx,
        done: Notify::new(),
    });
    app.jobs.lock().unwrap().insert(id.clone(), job.clone());

    let rep_job = job.clone();
    let rep: Reporter = Arc::new(move |e: Event| {
        {
            let mut v = rep_job.view.lock().unwrap();
            match &e {
                Event::Progress { .. } => v.progress = Some(e.clone()),
                _ => {
                    v.events.push(e.clone());
                    if v.events.len() > 500 {
                        v.events.remove(0);
                    }
                }
            }
        }
        let _ = rep_job.tx.send(e);
    });
    let app2 = app.clone();
    tokio::spawn(async move {
        let r = deploy::run(&app2.plan, &req, &rep).await;
        let diagnosis = match &r {
            Err(e) => {
                let events = job.view.lock().unwrap().events.clone();
                rep(Event::Step("部署失败，请在线模型分析原因".into()));
                let req_json = serde_json::to_value(&req).unwrap_or_default();
                rlh_core::assist::diagnose(&app2.plan, &req_json, &events, &format!("{e:#}")).await.ok()
            }
            Ok(_) => None,
        };
        {
            let mut v = job.view.lock().unwrap();
            v.finished_at = Some(rlh_core::state::now());
            match r {
                Ok(res) => {
                    v.status = JobStatus::Succeeded;
                    v.result = Some(res);
                }
                Err(e) => {
                    v.status = JobStatus::Failed;
                    v.error = Some(format!("{e:#}"));
                    v.diagnosis = diagnosis;
                }
            }
        }
        *app2.active.lock().unwrap() = None;
        job.done.notify_waiters();
    });
    Ok((StatusCode::ACCEPTED, Json(serde_json::json!({"job_id": id}))))
}

fn find_job(app: &App, id: &str) -> ApiResult<Arc<Job>> {
    app.jobs
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("没有任务 {id}")))
}

async fn get_job(State(app): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<JobView>> {
    let job = find_job(&app, &id)?;
    let v = job.view.lock().unwrap().clone();
    Ok(Json(v))
}

/// SSE：先回放已有的步骤和日志，再推实时事件；结束时发 `done` 事件（内容为任务全貌）。
async fn job_events(
    State(app): State<Shared>,
    Path(id): Path<String>,
) -> ApiResult<Sse<impl Stream<Item = std::result::Result<axum::response::sse::Event, Infallible>>>> {
    use axum::response::sse::Event as Sse_;
    let job = find_job(&app, &id)?;
    let rx = job.tx.subscribe();
    let (snapshot, finished) = {
        let v = job.view.lock().unwrap();
        (v.events.clone(), v.status != JobStatus::Running)
    };
    let to_sse = |e: &Event| Sse_::default().event("event").data(serde_json::to_string(e).unwrap_or_default());
    let head = futures_util::stream::iter(snapshot.iter().map(to_sse).collect::<Vec<_>>());
    let job_live = job.clone();
    let live = tokio_stream::wrappers::BroadcastStream::new(rx)
        .filter_map(|r| async move { r.ok() })
        .map(move |e| to_sse(&e))
        .take_until(async move {
            if finished {
                return;
            }
            // 先登记等待再检查状态，避免任务恰好在两者之间结束而漏掉通知
            let n = job_live.done.notified();
            tokio::pin!(n);
            n.as_mut().enable();
            if job_live.view.lock().unwrap().status != JobStatus::Running {
                return;
            }
            n.await;
        });
    let job_end = job.clone();
    let tail = futures_util::stream::once(async move {
        let v = job_end.view.lock().unwrap().clone();
        Sse_::default().event("done").data(serde_json::to_string(&v).unwrap_or_default())
    });
    let s = head.chain(live).chain(tail).map(Ok);
    Ok(Sse::new(s).keep_alive(KeepAlive::default()))
}
