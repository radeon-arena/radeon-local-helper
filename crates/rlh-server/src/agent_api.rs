//! 设置（语言、本地 agent 模型）和 Assistant 对话的本地 agent。
//!
//! 本地 agent 是一个带工具的模型（用户自带的 OpenAI 兼容模型，没配置时用 Radeon Arena 在线模型）：
//! 它和用户对话，判断这句话该调用 A2A 的哪个动作（开始部署、回应当前这一步、提问），
//! 或者自己简短回答（寒暄、解释界面上已有的内容）。这里用用户原话调用 A2A，模型不改写；
//! 一轮最多调用一次 A2A，推荐和方案以卡片形式交给界面，命令要用户在界面上确认方案后才执行。
//!
//! 对话按轮保存（`conversations/<id>.json`），每轮开始前存一个检查点，支持：
//! 停止（界面断开请求，这一轮作废）、重试、恢复到某一轮之前、从某一轮分叉成新对话、点赞点踩。
//! A2A 的会话不能回退：恢复或分叉到更早的位置时，下一句话发出前从那一刻的状态文件开一段新的 A2A 对话
//! （日志里记下回退或分叉），A2A 按状态文件接着聊，不重放历史。

use super::{arena_api, ApiError, ApiResult, Shared};
use rlh_core::local_agent::{self, Target};
use rlh_core::settings::{self, AgentLlm, Settings};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// 调用 A2A 时发的一句话
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct ArenaTurn {
    tool: String,
    #[serde(default)]
    stage: Option<String>,
    text: String,
    /// 这句话附了几张截图
    #[serde(default, skip_serializing_if = "is_zero")]
    images: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// 一句话最多附几张截图、每张多大（和 A2A 的限制一致）
const MAX_IMAGES: usize = 4;
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
/// 保存在对话里的缩略图（data URL）最大长度
const MAX_THUMB_LEN: usize = 64 * 1024;

/// 界面发来的一张截图：原图交给 A2A，缩略图存进对话显示
#[derive(Debug, Deserialize)]
struct ImageIn {
    media_type: String,
    /// base64，不带 `data:` 前缀
    data: String,
    #[serde(default)]
    name: String,
    /// 缩略图 data URL（可空）
    #[serde(default)]
    thumb: String,
}

/// 检查截图：类型、张数、大小、base64 字符；返回交给 A2A 的图和缩略图。
fn check_images(images: Vec<ImageIn>) -> ApiResult<(Vec<rlh_core::arena::Image>, Vec<String>)> {
    if images.len() > MAX_IMAGES {
        return Err(ApiError(StatusCode::BAD_REQUEST, format!("一次最多附 {MAX_IMAGES} 张截图")));
    }
    let mut out = vec![];
    let mut thumbs = vec![];
    for i in images {
        let media = i.media_type.trim().to_ascii_lowercase();
        if !IMAGE_TYPES.contains(&media.as_str()) {
            return Err(ApiError(StatusCode::BAD_REQUEST, format!("不支持的图片类型 {media}（可用 PNG、JPEG、WebP、GIF）")));
        }
        let data: String = i.data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let ok = !data.is_empty() && data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
        if !ok {
            return Err(ApiError(StatusCode::BAD_REQUEST, "图片数据不是 base64".into()));
        }
        if data.len() / 4 * 3 > MAX_IMAGE_BYTES {
            return Err(ApiError(StatusCode::BAD_REQUEST, "单张截图不能超过 5 MB".into()));
        }
        let thumb = i.thumb.trim();
        let thumb = if thumb.starts_with("data:image/") && thumb.len() <= MAX_THUMB_LEN { thumb.to_string() } else { String::new() };
        let name: String = i.name.chars().filter(|c| !c.is_control()).take(120).collect();
        out.push(rlh_core::arena::Image { media_type: media, data, name });
        thumbs.push(thumb);
    }
    Ok((out, thumbs))
}

/// 本地 agent 和 A2A 的状态；每轮开始前存一份作为检查点。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct AgentState {
    messages: Vec<Value>,
    /// 当前的 A2A 会话
    arena_sid: Option<String>,
    /// `deploy` 或 `ask`
    arena_kind: Option<String>,
    /// 分步部署当前这一步（framework / model）
    stage: Option<String>,
    /// 界面上发生的事（执行结果、登记服务），下一轮告诉模型
    notes: Vec<String>,
    /// 当前 A2A 会话里调用 A2A 时发的话，按顺序
    arena_log: Vec<ArenaTurn>,
    /// 当前 A2A 对话在本机的记录（状态文件），每次调用 A2A 后更新，随检查点保存
    #[serde(default)]
    arena_entry: Option<Value>,
    /// 回退、分叉或停止后要从 arena_entry 开新对话：(动作, 说明)，下一句话发出前处理
    #[serde(default)]
    rebuild: Option<(String, String)>,
}

/// 界面上的一轮：用户一句话和本地 agent 的回应
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Turn {
    user: String,
    /// 用户附的截图（缩略图 data URL；原图只发给 A2A，不保存）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<String>,
    #[serde(default)]
    action: Option<String>,
    reply: String,
    cards: Vec<Value>,
    #[serde(default)]
    notice: Option<String>,
    #[serde(default)]
    agent: Value,
    /// up / down
    #[serde(default)]
    rating: Option<String>,
    at: u64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Session {
    id: String,
    title: String,
    created: u64,
    updated: u64,
    #[serde(default)]
    forked_from: Option<String>,
    state: AgentState,
    turns: Vec<Turn>,
    /// checkpoints[i] 是第 i 轮开始前的状态
    checkpoints: Vec<AgentState>,
}

#[derive(Default)]
pub struct Store {
    map: Mutex<HashMap<String, Session>>,
    /// 被用户停止（请求中途断开）的会话
    aborted: Mutex<HashSet<String>>,
    /// 正在处理一句话的会话：同一段对话一次只处理一句，免得两个请求各写各的、后写的盖掉先写的
    busy: Mutex<HashSet<String>>,
}

pub type Sessions = Store;

fn dir() -> std::path::PathBuf {
    rlh_core::paths::home().join("conversations")
}

fn valid_id(id: &str) -> bool {
    id.starts_with("ag-") && id.len() < 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Store {
    fn get(&self, id: &str) -> Option<Session> {
        if !valid_id(id) {
            return None;
        }
        if let Some(s) = self.map.lock().unwrap().get(id) {
            return Some(s.clone());
        }
        let s: Session = serde_json::from_str(&std::fs::read_to_string(dir().join(format!("{id}.json"))).ok()?).ok()?;
        self.map.lock().unwrap().insert(id.to_string(), s.clone());
        Some(s)
    }

    fn put(&self, s: Session) {
        let _ = std::fs::create_dir_all(dir());
        let tmp = dir().join(format!("{}.tmp", s.id));
        if std::fs::write(&tmp, serde_json::to_string(&s).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, dir().join(format!("{}.json", s.id)));
        }
        self.map.lock().unwrap().insert(s.id.clone(), s);
    }

    fn delete(&self, id: &str) {
        if valid_id(id) {
            self.map.lock().unwrap().remove(id);
            let _ = std::fs::remove_file(dir().join(format!("{id}.json")));
        }
    }

    fn list(&self) -> Vec<Value> {
        let mut v: Vec<(u64, Value)> = std::fs::read_dir(dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let id = name.strip_suffix(".json")?.to_string();
                let s = self.get(&id)?;
                Some((s.updated, json!({"id": s.id, "title": s.title, "updated": s.updated, "turns": s.turns.len(), "forked_from": s.forked_from})))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0));
        v.into_iter().map(|x| x.1).take(100).collect()
    }

    /// 按 A2A 会话号找到本地会话（执行结果等界面事件记到这里）
    fn with_arena<F: FnOnce(&mut Session)>(&self, arena_sid: &str, f: F) {
        let found = self.map.lock().unwrap().values().find(|s| s.state.arena_sid.as_deref() == Some(arena_sid)).cloned();
        if let Some(mut s) = found {
            f(&mut s);
            self.put(s);
        }
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/v1/settings", get(get_settings).put(put_settings))
        .route("/api/v1/settings/test", post(test_settings))
        // 截图随请求体发来：最多 4 张 × 5 MB，base64 后约 27 MB
        .route("/api/v1/agent/chat", post(chat).layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)))
        .route("/api/v1/agent/sessions", get(list_sessions))
        .route("/api/v1/agent/sessions/{id}", get(get_session).delete(delete_session).patch(rename_session))
        .route("/api/v1/agent/sessions/{id}/restore", post(restore))
        .route("/api/v1/agent/sessions/{id}/fork", post(fork))
        .route("/api/v1/agent/sessions/{id}/feedback", post(feedback))
}

// ---------- 设置 ----------

/// 不联网：Radeon Arena 的在线模型列表用上次读到的（`GET /api/v1/cloud/account` 会重读）。
fn settings_view(app: &Shared) -> Value {
    let s = Settings::load();
    let effective = local_agent::target_known(&app.plan).ok();
    let listed = app.plan.cloud.as_ref().and_then(|c| rlh_core::cloud::known_models(&c.base_url));
    // Radeon Arena 的默认模型：列表的第一个；列表还没读到为 null
    let default_model = listed.as_ref().and_then(|l| l.first().cloned());
    json!({
        "language": s.lang(),
        "arena_notes": s.arena_notes,
        "agent_llm": s.agent_llm.as_ref().map(|b| json!({
            "base_url": b.base_url, "model": b.model,
            "has_key": !b.api_key.is_empty(), "key_hint": settings::key_hint(&b.api_key),
        })),
        "arena_model": Some(&s.arena_model).filter(|m| !m.is_empty()),
        "arena_models": listed,
        "default_llm": app.plan.cloud.as_ref().map(|c| json!({"base_url": c.base_url, "model": default_model})),
        "effective": effective,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

async fn get_settings(State(app): State<Shared>) -> Json<Value> {
    Json(settings_view(&app))
}

#[derive(Deserialize)]
struct LlmIn {
    base_url: String,
    model: String,
    /// 空表示沿用已保存的 Key
    #[serde(default)]
    api_key: Option<String>,
}

#[derive(Deserialize)]
struct SettingsIn {
    #[serde(default)]
    language: Option<String>,
    /// 给 Radeon Arena 的备注；不带表示不改
    #[serde(default)]
    arena_notes: Option<String>,
    /// `null` 表示改回 Radeon Arena 在线模型；不带这个字段表示不改
    #[serde(default, deserialize_with = "some_or_null")]
    agent_llm: Option<Option<LlmIn>>,
    /// 在 Radeon Arena 的在线模型列表里选的模型；空串表示用它的默认模型；不带（或 `null`）表示不改
    #[serde(default)]
    arena_model: Option<String>,
}

fn some_or_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<LlmIn>>, D::Error> {
    Ok(Some(Option::<LlmIn>::deserialize(d)?))
}

fn check_url(u: &str) -> ApiResult<String> {
    let u = u.trim().trim_end_matches('/').to_string();
    if !(u.starts_with("https://") || u.starts_with("http://")) || u.len() > 300 {
        return Err(ApiError(StatusCode::BAD_REQUEST, "地址要以 http:// 或 https:// 开头，例如 https://api.openai.com/v1".into()));
    }
    Ok(u)
}

fn merge_llm(old: Option<&AgentLlm>, b: LlmIn) -> ApiResult<AgentLlm> {
    let base_url = check_url(&b.base_url)?;
    let model = b.model.trim().to_string();
    if model.is_empty() || model.len() > 200 {
        return Err(ApiError(StatusCode::BAD_REQUEST, "请填写模型名".into()));
    }
    let api_key = match b.api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        Some(k) => k,
        // 没填 Key：地址没变就沿用已保存的
        None => old.filter(|o| o.base_url == base_url).map(|o| o.api_key.clone()).unwrap_or_default(),
    };
    Ok(AgentLlm { base_url, api_key, model })
}

async fn put_settings(State(app): State<Shared>, Json(b): Json<SettingsIn>) -> ApiResult<Json<Value>> {
    let mut s = Settings::load();
    if let Some(l) = b.language {
        if l != "zh" && l != "en" {
            return Err(ApiError(StatusCode::BAD_REQUEST, "language 只能是 zh 或 en".into()));
        }
        s.language = l;
    }
    if let Some(n) = b.arena_notes {
        s.arena_notes = n.trim().chars().take(4000).collect();
    }
    if let Some(llm) = b.agent_llm {
        s.agent_llm = match llm {
            None => None,
            Some(x) => Some(merge_llm(s.agent_llm.as_ref(), x)?),
        };
    }
    if let Some(m) = b.arena_model {
        s.arena_model = check_arena_model(&app, &m)?;
    }
    s.save()?;
    Ok(Json(settings_view(&app)))
}

/// 用户选的在线模型：空表示用 Radeon Arena 的默认模型；列表读到过的话，选的必须在列表里。
fn check_arena_model(app: &Shared, m: &str) -> ApiResult<String> {
    let m = m.trim();
    if m.len() > 200 {
        return Err(ApiError(StatusCode::BAD_REQUEST, "模型名太长".into()));
    }
    let listed = app.plan.cloud.as_ref().and_then(|c| rlh_core::cloud::known_models(&c.base_url));
    if let Some(list) = listed.filter(|_| !m.is_empty()) {
        if !list.iter().any(|x| x == m) {
            return Err(ApiError(StatusCode::BAD_REQUEST, format!("Radeon Arena 的在线模型列表里没有 {m}，现有：{}", list.join("、"))));
        }
    }
    Ok(m.to_string())
}

/// 测试模型配置（不保存）。不带请求体时测试当前生效的配置；`{arena_model}` 测试 Radeon Arena 的这个在线模型
/// （空串为它的默认模型）；`{base_url, model, api_key?}` 测试自带模型。
async fn test_settings(State(app): State<Shared>, body: axum::body::Bytes) -> ApiResult<Json<Value>> {
    let bad = |e: String| ApiError(StatusCode::BAD_REQUEST, e);
    let t = if body.iter().all(|b| b.is_ascii_whitespace()) {
        local_agent::target(&app.plan).await.map_err(|e| bad(format!("{e:#}")))?
    } else {
        let v: Value = serde_json::from_slice(&body).map_err(|e| bad(format!("请求体不对：{e}")))?;
        if let Some(m) = v.get("arena_model") {
            let choice = check_arena_model(&app, m.as_str().unwrap_or_default())?;
            let spec = app.plan.cloud.as_ref().ok_or_else(|| bad("方案里没有在线模型配置".into()))?;
            let (key, _) = rlh_core::cloud::load_key().ok_or_else(|| bad("还没有登录 Radeon Arena".into()))?;
            let models = rlh_core::cloud::models(spec, &key, rlh_core::cloud::MODELS_FRESH).await.ok();
            Target::arena(spec, key, models.as_deref(), &choice)
        } else {
            let b: LlmIn = serde_json::from_value(v).map_err(|e| bad(format!("请求体不对：{e}")))?;
            let saved = Settings::load().agent_llm;
            let m = merge_llm(saved.as_ref(), b)?;
            Target::byok(m.base_url, m.model, m.api_key)
        }
    };
    match local_agent::test(&t).await {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({"ok": false, "error": format!("{e:#}")}))),
    }
}

// ---------- 本地 agent ----------

const TOOLS: &str = r#"[
 {"type":"function","function":{"name":"start_deployment","description":"The user asks to deploy, install or run a model on this PC now (or start over with a new one). Not for requests that only ask for a recommendation. The program calls Radeon Arena with the user's message verbatim; which recommends a framework, then a model, then gives a plan.","parameters":{"type":"object","properties":{}}}},
 {"type":"function","function":{"name":"answer_step","description":"Reply to Radeon Arena in the current session: pick or reject a recommended framework/model, name any other one, state a preference, answer its questions, ask for plan changes, or ask a question about the current step or error. The user's message is forwarded verbatim.","parameters":{"type":"object","properties":{}}}},
 {"type":"function","function":{"name":"remove_deployment","description":"The user asks to remove, uninstall or clean up something a local deployment set up: a whole service, only its model, only its framework, or other files or changes. The program sends the user's message verbatim with this PC's deployment records to Radeon Arena, which asks what is unclear and gives a removal plan.","parameters":{"type":"object","properties":{}}}},
 {"type":"function","function":{"name":"ask_arena","description":"A technical question or a request for a recommendation (which model or framework to use) about AMD GPUs, ROCm, Vulkan, drivers, AI frameworks or running models, when no deployment is in progress. The user's message is forwarded verbatim to Radeon Arena.","parameters":{"type":"object","properties":{}}}}
]"#;

fn system_prompt(lang: &str, s: &AgentState) -> String {
    let state = match (s.arena_kind.as_deref(), s.stage.as_deref()) {
        (Some("deploy"), Some("framework")) => "A deployment session is active; Radeon Arena is waiting for the user to choose a framework.",
        (Some("deploy"), Some("model")) => "A deployment session is active; Radeon Arena is waiting for the user to choose a model.",
        (Some("deploy"), _) => "A deployment session is active (a plan, questions or a fix may be on screen).",
        (Some("ask"), _) => "A question session with Radeon Arena is active; follow-up questions go to answer_step.",
        _ => "No session is active.",
    };
    let language = if lang == "en" { "English" } else { "Simplified Chinese" };
    let os = if cfg!(windows) { "Windows" } else { "Linux" };
    format!(
        "You are the local agent of Radeon Deploy Helper, running on the user's {os} computer with an AMD GPU. \
Radeon Arena (an online AMD support agent) is the only source of deployment knowledge, recommendations, plans and fixes. \
Your job is to decide where each user message goes, using the tools; the program calls Radeon Arena with the user's exact words, so you cannot and need not rephrase them. \
Never choose a framework or model for the user and never narrow their options; any choice, including ones not recommended, goes to Radeon Arena. \
Rules: if a deployment session is active and the message responds to it (a choice, a preference, a question, a change request, an error), call answer_step. \
If no session is active and the user asks to deploy or run a model, or to change the model or framework of a local service, call start_deployment; to remove or uninstall a local service or part of it (only the model, only the framework, files), call remove_deployment; for an AMD/AI technical question or a request to recommend a model or framework, call ask_arena (a recommendation is an answer, not a deployment). \
Only answer directly for greetings, thanks, or explaining what is already on screen; keep it short. \
Commands run only when the user clicks confirm in the interface; you cannot run anything. \
After a tool returns, you present its result to the user: your words come first and the result (plan, options, answer, sources) is shown right below them in the same message. \
Write one or two short sentences in your own voice that say what Radeon Arena found or proposes and what the user can do next (for a plan: confirm to run it; for options: pick one). \
Follow the result's kind exactly: options are choices, not a plan. \
Plain sentences only: no headings, no lists or bullet points, no bold, no empty items. \
Do not mention cards, do not repeat the details, numbers or warnings shown below, and do not add facts of your own. \
Use a professional, business tone: concise and courteous, no slang, no exclamation marks; in Chinese address the user as 您 and say 运行/部署 rather than 跑. \
Current state: {state} Always write in {language}."
    )
}

/// A2A 回复交给模型的摘要（完整内容已经以卡片给界面）。
fn summarize(r: &Value) -> String {
    let d = &r["result"];
    // 用一句话说清这是什么结果，免得模型把“给出选项”说成“给出方案”
    let kind = match r["schema"].as_str().unwrap_or("") {
        "radeonrun.options/v1" => "options: Radeon Arena offers choices for this stage; there is no plan yet and nothing runs",
        "radeonrun.need_info/v1" => "questions: Radeon Arena needs answers before it can continue",
        "radeonrun.plan/v1" if d["purpose"] == "remove" => "removal plan: steps that remove what the user chose from the local service; they run only after the user confirms",
        "radeonrun.plan/v1" => "plan: a deployment plan is ready; it runs only after the user confirms it",
        "radeonrun.fix/v1" => "fix: Radeon Arena proposes how to fix the failed step",
        _ => "answer",
    };
    let mut v = json!({"kind": kind, "schema": r["schema"], "summary": r["summary"].as_str().unwrap_or("").chars().take(800).collect::<String>()});
    if let Some(o) = d["options"].as_array() {
        v["stage"] = d["stage"].clone();
        v["options"] = json!(o.iter().map(|x| json!({"name": x["name"], "recommended": x["recommended"]})).collect::<Vec<_>>());
    }
    if let Some(q) = d["questions"].as_array() {
        v["questions"] = json!(q);
    }
    if r["schema"] == "radeonrun.plan/v1" {
        v["plan"] = json!({"title": d["title"], "engine": d["engine"], "model": d["model"],
            "steps": d["steps"].as_array().map(|a| a.iter().map(|s| s["title"].clone()).collect::<Vec<_>>())});
    }
    if let Some(a) = d["answer"].as_str() {
        v["answer"] = json!(a.chars().take(1500).collect::<String>());
    }
    if let Some(x) = d["diagnosis"].as_str() {
        v["diagnosis"] = json!(x.chars().take(800).collect::<String>());
    }
    v.to_string()
}

/// 结果上方那一两句话的兜底：去掉空条目和没有下文的小标题；给出选项时模型若说成“方案”，换成固定说法。
fn tidy_lead(text: &str, card: &Value, lang: &str) -> String {
    let mut lines: Vec<&str> = text.lines().filter(|l| !matches!(l.trim(), "-" | "*" | "•")).collect();
    while lines.last().map(|l| l.trim().is_empty() || l.trim_end().ends_with('：') || l.trim_end().ends_with(':')).unwrap_or(false) {
        lines.pop();
    }
    let out = lines.join("\n").trim().to_string();
    if card["schema"] == "radeonrun.options/v1" && (out.contains("方案") || out.to_lowercase().contains("plan")) {
        let what = match card["result"]["stage"].as_str() {
            Some("framework") => if lang == "en" { "frameworks" } else { "推理框架" },
            Some("model") => if lang == "en" { "models" } else { "模型" },
            _ => if lang == "en" { "options" } else { "选项" },
        };
        return if lang == "en" {
            format!("Radeon Arena recommends the {what} below. Please choose one, or tell me another you would like to use.")
        } else {
            format!("Radeon Arena 推荐了以下{what}，请选择一个，或直接告诉我您想用的其他{what}。")
        };
    }
    out
}

#[cfg(test)]
mod card_tests {
    use super::{apply_card, AgentState};
    use serde_json::json;

    #[test]
    fn rejected_request_ends_the_arena_session() {
        let mut st = AgentState { arena_kind: Some("deploy".into()), ..Default::default() };
        apply_card(&mut st, &json!({"schema": "radeonrun.options/v1", "state": "input_required", "session_id": "a", "result": {"stage": "framework"}}));
        assert_eq!((st.arena_sid.as_deref(), st.stage.as_deref()), (Some("a"), Some("framework")));
        // 进行中的对话里报错（如这一步的输入有误）：对话还在
        apply_card(&mut st, &json!({"schema": "radeonrun.error/v1", "state": "input_required", "session_id": "a"}));
        assert_eq!(st.arena_sid.as_deref(), Some("a"));
        apply_card(&mut st, &json!({"schema": "radeonrun.error/v1", "state": "rejected", "session_id": "b"}));
        assert!(st.arena_sid.is_none() && st.arena_kind.is_none() && st.stage.is_none());
    }
}

#[cfg(test)]
mod image_tests {
    use super::{check_images, ImageIn};

    fn img(media: &str, data: &str) -> ImageIn {
        ImageIn { media_type: media.into(), data: data.into(), name: "a.png".into(), thumb: "data:image/jpeg;base64,AA==".into() }
    }

    #[test]
    fn checks_images() {
        let Ok((ok, thumbs)) = check_images(vec![img("IMAGE/PNG", "iVBO\nRw0=")]) else { panic!("rejected") };
        assert_eq!(ok[0].media_type, "image/png");
        assert_eq!(ok[0].data, "iVBORw0=");
        assert_eq!(thumbs, vec!["data:image/jpeg;base64,AA==".to_string()]);
        assert!(check_images(vec![img("application/pdf", "AA==")]).is_err());
        assert!(check_images(vec![img("image/png", "not base64!")]).is_err());
        assert!(check_images((0..5).map(|_| img("image/png", "AA==")).collect()).is_err());
        assert!(check_images(vec![img("image/png", &"A".repeat(8 * 1024 * 1024))]).is_err());
        // 缩略图不是图片 data URL 就不存
        let mut x = img("image/png", "AA==");
        x.thumb = "javascript:alert(1)".into();
        let Ok((_, t)) = check_images(vec![x]) else { panic!("rejected") };
        assert_eq!(t, vec![String::new()]);
    }
}

#[cfg(test)]
mod lead_tests {
    #[test]
    fn tidies() {
        let opt = serde_json::json!({"schema": "radeonrun.options/v1", "result": {"stage": "framework"}});
        assert_eq!(super::tidy_lead("Radeon Arena 已给出部署方案，请选择框架。", &opt, "zh"), "Radeon Arena 推荐了以下推理框架，请选择一个，或直接告诉我您想用的其他推理框架。");
        let plan = serde_json::json!({"schema": "radeonrun.plan/v1"});
        assert_eq!(super::tidy_lead("方案已生成，请确认。\n\n注意事项：\n-", &plan, "zh"), "方案已生成，请确认。");
    }
}

#[derive(Deserialize)]
struct ChatIn {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    message: String,
    /// `choose`：用户点了推荐卡片上的选项，直接调用 A2A 的当前这一步，不经模型判断；
    /// `get_plan`：首页点了“一键部署”，直接开始分步部署（先选模型、再选框架），不经模型判断
    #[serde(default)]
    action: Option<String>,
    /// 截图（设置、报错等）：随这句话一起交给 A2A
    #[serde(default)]
    images: Vec<ImageIn>,
}

/// 记一条界面事件到对应的本地 agent 会话（按 A2A 会话号找）。
pub(crate) fn note(app: &Shared, arena_sid: &str, text: String) {
    app.agent_sessions.with_arena(arena_sid, |s| {
        s.state.notes.push(text);
        if s.state.notes.len() > 20 {
            s.state.notes.remove(0);
        }
    });
}

/// 反馈结果后 A2A 会话结束。
pub(crate) fn end_arena(app: &Shared, arena_sid: &str, text: String) {
    app.agent_sessions.with_arena(arena_sid, |s| {
        s.state.notes.push(text);
        s.state.arena_sid = None;
        s.state.arena_kind = None;
        s.state.stage = None;
        s.state.arena_log.clear();
        s.state.arena_entry = None;
    });
}

fn apply_card(st: &mut AgentState, card: &Value) {
    let schema = card["schema"].as_str().unwrap_or("");
    // A2A 拒绝了这次请求（跑题、请求有误、限流等）时任务随即结束，不能接着聊：下一句话另开一段
    if schema == "radeonrun.result/v1" || card["state"] == "rejected" {
        st.arena_sid = None;
        st.arena_kind = None;
        st.stage = None;
        st.arena_log.clear();
        st.arena_entry = None;
        return;
    }
    if let Some(sid) = card["session_id"].as_str().filter(|x| !x.is_empty()) {
        st.arena_sid = Some(sid.to_string());
    }
    if schema == "radeonrun.options/v1" {
        st.stage = card["result"]["stage"].as_str().map(str::to_string);
    } else if schema != "radeonrun.error/v1" {
        st.stage = None;
    }
}

/// 用一句话调用 A2A（按工具和当前这一步），返回给界面的卡片。
async fn call_arena(
    app: &Shared,
    st: &mut AgentState,
    tool: &str,
    stage: Option<String>,
    text: &str,
    images: &[rlh_core::arena::Image],
) -> ApiResult<Value> {
    let c = arena_api::client()?.with_images(images.to_vec());
    let r = match tool {
        "start_deployment" => {
            let p = arena_api::local_profile(app).await?;
            st.arena_log.clear();
            st.arena_kind = Some("deploy".into());
            c.start_guided(p, Some(text)).await.map_err(arena_api::upstream)?
        }
        "get_plan" => {
            // 首页按钮：用户还没说需求，先让 A2A 推荐适合本机的模型，再选框架
            let p = arena_api::local_profile(app).await?;
            st.arena_log.clear();
            st.arena_kind = Some("deploy".into());
            c.start_guided_first(p, None, Some("model")).await.map_err(arena_api::upstream)?
        }
        "remove_deployment" => {
            // 用户原话和本机记下的全部部署交给 A2A：它判断要移除什么，不清楚就问
            let deployments = rlh_core::deploy::removal_records()
                .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
            if deployments.is_empty() {
                return Err(ApiError(StatusCode::BAD_REQUEST, "本地服务里没有可以移除的部署（只有在 Assistant 里部署的服务才有部署记录）".into()));
            }
            let p = arena_api::local_profile(app).await?;
            st.arena_log.clear();
            st.arena_kind = Some("deploy".into());
            st.stage = None;
            c.remove(p, text, deployments).await.map_err(arena_api::upstream)?
        }
        "ask_arena" => {
            let p = arena_api::local_profile(app).await?;
            st.arena_log.clear();
            st.arena_kind = Some("ask".into());
            c.ask(text, p).await.map_err(arena_api::upstream)?
        }
        _ => {
            let sid = st.arena_sid.clone().ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "没有进行中的会话".into()))?;
            let p = arena_api::local_profile(app).await?;
            match stage.clone() {
                Some(stage) => c.choose(&sid, &stage, text, p).await.map_err(arena_api::upstream)?,
                None => c.answer(&sid, text, p).await.map_err(arena_api::upstream)?,
            }
        }
    };
    let card = arena_api::reply(app, r).0;
    st.arena_log.push(ArenaTurn { tool: tool.to_string(), stage, text: text.to_string(), images: images.len() });
    apply_card(st, &card);
    st.arena_entry = st.arena_sid.as_deref().and_then(rlh_core::arena::session_entry);
    Ok(card)
}

/// 回退、分叉或停止之后：A2A 上的对话不能回退，就从检查点那一刻的状态文件开一段新对话，
/// 日志里记下这个动作；下一句话按状态文件接着聊，不重放历史。
fn rebuild(st: &mut AgentState) {
    let Some((action, detail)) = st.rebuild.take() else { return };
    match st.arena_entry.as_ref() {
        Some(e) if st.arena_sid.is_some() => {
            let id = rlh_core::arena::branch_session(e, &action, &detail);
            st.arena_entry = rlh_core::arena::session_entry(&id);
            st.arena_sid = Some(id);
        }
        _ => {}
    }
}

/// 执行一个工具：用用户原话调用 A2A，返回给界面的卡片。
async fn run_tool(app: &Shared, st: &mut AgentState, name: &str, text: &str, images: &[rlh_core::arena::Image]) -> ApiResult<Value> {
    let name = match (name, st.arena_kind.as_deref()) {
        // 部署进行中，什么都交给当前这一步，不另开会话
        (_, Some("deploy")) => "answer_step",
        ("ask_arena", Some("ask")) => "answer_step",
        ("answer_step", None) => "ask_arena",
        (n, _) => n,
    };
    let stage = if name == "answer_step" { st.stage.clone() } else { None };
    call_arena(app, st, name, stage, text, images).await
}

fn new_id() -> String {
    format!("ag-{}-{}", rlh_core::state::now(), &super::random_token()[..8])
}

fn title_of(text: &str) -> String {
    let t: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
    if text.chars().count() > 40 { format!("{t}…") } else { t }
}

/// 请求被中途丢弃（用户点了停止）时记下来：这一轮作废；如果已经调用了 A2A，A2A 那边可能已经往前走了，下次从停止前的状态文件另开一段。
struct Inflight<'a> {
    app: &'a Shared,
    id: String,
    a2a: bool,
    done: bool,
}

impl Drop for Inflight<'_> {
    fn drop(&mut self) {
        self.app.agent_sessions.busy.lock().unwrap().remove(&self.id);
        if !self.done && self.a2a {
            self.app.agent_sessions.aborted.lock().unwrap().insert(self.id.clone());
        }
    }
}

async fn chat(State(app): State<Shared>, Json(b): Json<ChatIn>) -> ApiResult<Json<Value>> {
    let (images, thumbs) = check_images(b.images)?;
    let mut text: String = b.message.trim().chars().take(4000).collect();
    if text.is_empty() && images.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "message 不能为空".into()));
    }
    if text.is_empty() {
        // 只发了截图：给 A2A 和模型一句说明
        text = if settings::language() == "en" { "Please look at the attached screenshot(s).".into() } else { "请看附图。".into() };
    }
    // 对话要用 Radeon Arena：本机没有登录凭据就先要求登录（不联网；凭据被撤销的情况在调用 A2A 时报出来）
    if !arena_api::client()?.signed_in() {
        return Err(ApiError(StatusCode::UNAUTHORIZED, "请先登录 Radeon Arena".into()));
    }
    let now = rlh_core::state::now();
    let mut sess = b
        .session_id
        .as_deref()
        .and_then(|id| app.agent_sessions.get(id))
        .unwrap_or_else(|| Session { id: new_id(), title: title_of(&text), created: now, ..Default::default() });
    if app.agent_sessions.aborted.lock().unwrap().remove(&sess.id) && sess.state.arena_sid.is_some() {
        sess.state.rebuild = Some(("stopped".into(), "用户中途停止了上一句话，A2A 那边可能已往前走，回到停止前".into()));
        app.agent_sessions.put(sess.clone());
    }
    if !app.agent_sessions.busy.lock().unwrap().insert(sess.id.clone()) {
        return Err(ApiError(StatusCode::CONFLICT, "这段对话正在处理上一句话，请等它完成".into()));
    }
    let mut guard = Inflight { app: &app, id: sess.id.clone(), a2a: false, done: false };
    let checkpoint = sess.state.clone();
    let mut st = sess.state.clone();
    let lang = settings::language();
    let mut cards = vec![];

    // 恢复、分叉或停止之后：从回退点的状态文件开一段新的 A2A 对话（只在本机记一笔，不调用 A2A）
    rebuild(&mut st);

    let mut content = text.clone();
    if !images.is_empty() {
        // 本地模型看不到图；截图随调用交给 A2A，由 A2A 读
        content = format!("{content}\n[the user attached {} screenshot(s); you cannot see them, they are sent to Radeon Arena with the tool call]", images.len());
    }
    if !st.notes.is_empty() {
        content = format!("[interface events: {}]\n{}", st.notes.join("; "), text);
        st.notes.clear();
    }
    st.messages.push(json!({"role": "user", "content": content}));
    // 只带最近的对话，控制长度
    if st.messages.len() > 24 {
        let cut = st.messages.len() - 24;
        st.messages.drain(..cut);
        while st.messages.first().map(|m| m["role"] != "user").unwrap_or(false) {
            st.messages.remove(0);
        }
    }

    let target = local_agent::target(&app.plan).await;
    let tools: Value = serde_json::from_str(TOOLS).expect("tools json");
    let mut reply = String::new();
    let mut notice = None;
    let forced = match b.action.as_deref() {
        Some("choose") if st.arena_sid.is_some() => Some("answer_step"),
        // 首页“一键部署”：只在新对话里开始；已有进行中的会话时按当前这一步处理
        Some("get_plan") if st.arena_sid.is_none() => Some("get_plan"),
        _ => None,
    };

    let mut tool: Option<(String, Value)> = None; // (name, assistant message)
    // 实际回答的模型：Radeon Arena 的列表变了会自动换，不一定是 target 里的那个
    let mut answered = String::new();
    match (&target, forced) {
        (_, Some(n)) => tool = Some((n.to_string(), Value::Null)),
        (Ok(t), None) => {
            let mut msgs = vec![json!({"role": "system", "content": system_prompt(lang, &st)})];
            msgs.extend(st.messages.iter().cloned());
            match local_agent::complete(t, &msgs, Some(&tools), Some("auto"), 400).await {
                Ok((m, model)) => {
                    answered = model;
                    match m["tool_calls"].as_array().and_then(|a| a.first()).cloned() {
                        Some(c) => tool = Some((c["function"]["name"].as_str().unwrap_or("").to_string(), json!({"role": "assistant", "content": m["content"].as_str().unwrap_or(""), "tool_calls": [c]}))),
                        None => reply = m["content"].as_str().unwrap_or("").trim().to_string(),
                    }
                }
                Err(e) => notice = Some(format!("{e:#}")),
            }
        }
        (Err(e), None) => notice = Some(format!("{e:#}")),
    }
    // 模型不可用，或附了截图而模型想自己回答（它看不到图）：按会话状态直接调用 A2A
    if tool.is_none() && (notice.is_some() || !images.is_empty()) {
        reply.clear();
        let lower = text.to_lowercase();
        let removal = ["移除", "删除", "删掉", "卸载", "清理", "remove", "uninstall", "delete"].iter().any(|w| lower.contains(w));
        let n = if st.arena_sid.is_some() { "answer_step" } else if text.ends_with('?') || text.ends_with('？') || (!images.is_empty() && !removal) { "ask_arena" } else if removal { "remove_deployment" } else { "start_deployment" };
        tool = Some((n.to_string(), Value::Null));
    }

    if let Some((name, assistant)) = tool {
        // get_plan 只来自首页按钮（forced），模型自己说出这个名字不算
        let known = ["start_deployment", "answer_step", "ask_arena", "remove_deployment"].contains(&name.as_str()) || (name == "get_plan" && forced == Some("get_plan"));
        let name = if known { name } else { "answer_step".into() };
        guard.a2a = true;
        let card = match run_tool(&app, &mut st, &name, &text, &images).await {
            Ok(c) => c,
            Err(e) => {
                // A2A 报错时会话没有往前走，这一轮作废即可
                guard.done = true;
                return Err(e);
            }
        };
        let call_id = assistant["tool_calls"][0]["id"].as_str().unwrap_or("call_local").to_string();
        let assistant = if assistant.is_null() {
            json!({"role": "assistant", "content": "", "tool_calls": [{"id": call_id, "type": "function", "function": {"name": name, "arguments": "{}"}}]})
        } else {
            assistant
        };
        st.messages.push(assistant);
        st.messages.push(json!({"role": "tool", "tool_call_id": call_id, "content": summarize(&card)}));
        let is_answer = card["schema"] == "radeonrun.answer/v1";
        cards.push(card);
        // 结果上面的一两句引导；模型不可用时不说。回答本身就是说给用户的话，再加一句只会重复
        if notice.is_none() && !is_answer {
            if let Ok(t) = &target {
                let mut msgs = vec![json!({"role": "system", "content": system_prompt(lang, &st)})];
                msgs.extend(st.messages.iter().cloned());
                if let Ok((m, model)) = local_agent::complete(t, &msgs, Some(&tools), Some("none"), 160).await {
                    answered = model;
                    reply = tidy_lead(m["content"].as_str().unwrap_or(""), cards.last().unwrap_or(&Value::Null), lang);
                }
            }
        }
    }
    if !reply.is_empty() {
        st.messages.push(json!({"role": "assistant", "content": reply}));
    }
    let mut agent = target.as_ref().ok().map(|t| serde_json::to_value(t).unwrap_or_default()).unwrap_or_default();
    if !answered.is_empty() && agent.is_object() {
        agent["model"] = json!(answered);
    }
    let turn = Turn { user: text, images: thumbs, action: b.action.clone().filter(|a| a == "choose" || a == "get_plan"), reply, cards, notice, agent, rating: None, at: now };
    sess.checkpoints.push(checkpoint);
    sess.turns.push(turn);
    sess.state = st;
    sess.updated = now;
    guard.done = true;
    let out = view(&sess, Some(sess.turns.len() - 1));
    app.agent_sessions.put(sess);
    Ok(Json(out))
}

/// 给界面的会话内容。`last` 为某一轮时只带那一轮（发消息的回应），否则带全部轮次。
/// 卡片里记的“是否管理员”是当时的；显示时一律换成本程序当前的实际情况。
fn current_admin(cards: &[Value]) -> Vec<Value> {
    let admin = arena_api::is_admin_cached();
    cards
        .iter()
        .map(|c| {
            let mut c = c.clone();
            if c.get("admin").is_some() {
                c["admin"] = json!(admin);
            }
            c
        })
        .collect()
}

fn view(s: &Session, last: Option<usize>) -> Value {
    let turns: Vec<Value> = s
        .turns
        .iter()
        .enumerate()
        .filter(|(i, _)| last.map(|l| l == *i).unwrap_or(true))
        .map(|(i, t)| json!({"turn": i, "user": t.user, "images": t.images, "action": t.action, "reply": t.reply, "cards": current_admin(&t.cards), "notice": t.notice, "agent": t.agent, "rating": t.rating}))
        .collect();
    let mut v = json!({
        "session_id": s.id, "title": s.title, "forked_from": s.forked_from,
        "arena_session_id": s.state.arena_sid, "stage": s.state.stage, "replay_pending": s.state.rebuild.is_some(),
        "turn_count": s.turns.len(),
    });
    if let Some(l) = last {
        // 兼容单轮回应的字段
        let t = &s.turns[l];
        v["turn"] = json!(l);
        v["reply"] = json!(t.reply);
        v["cards"] = json!(current_admin(&t.cards));
        v["notice"] = json!(t.notice);
        v["agent"] = t.agent.clone();
    } else {
        v["turns"] = json!(turns);
    }
    v
}

async fn list_sessions(State(app): State<Shared>) -> Json<Value> {
    Json(json!({"sessions": app.agent_sessions.list()}))
}

fn load(app: &Shared, id: &str) -> ApiResult<Session> {
    app.agent_sessions.get(id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("没有对话 {id}")))
}

async fn get_session(State(app): State<Shared>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(view(&load(&app, &id)?, None)))
}

async fn delete_session(State(app): State<Shared>, Path(id): Path<String>) -> Json<Value> {
    app.agent_sessions.delete(&id);
    Json(json!({"deleted": id}))
}

#[derive(Deserialize)]
struct RenameIn {
    title: String,
}

/// 重命名对话（侧边栏里的“重命名”）。
async fn rename_session(State(app): State<Shared>, Path(id): Path<String>, Json(b): Json<RenameIn>) -> ApiResult<Json<Value>> {
    let mut s = load(&app, &id)?;
    let t: String = b.title.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if t.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "标题不能为空".into()));
    }
    s.title = t;
    let v = json!({"id": s.id, "title": s.title});
    app.agent_sessions.put(s);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct TurnIn {
    turn: usize,
}

/// 回到某一轮之前的状态：这一轮和之后的都去掉。A2A 那边下次从回退点的状态文件另开一段对话。
fn rewind(s: &mut Session, turn: usize) -> ApiResult<String> {
    if turn >= s.turns.len() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "没有这一轮".into()));
    }
    let text = s.turns[turn].user.clone();
    let cp = s.checkpoints[turn].clone();
    let progressed = s.state.arena_sid.is_some() && (cp.arena_sid != s.state.arena_sid || cp.arena_log.len() != s.state.arena_log.len());
    s.state = cp;
    if progressed && s.state.arena_sid.is_some() {
        s.state.rebuild = Some(("rollback".into(), format!("用户回退到第 {} 条消息之前，之后的内容作废", turn + 1)));
    }
    s.turns.truncate(turn);
    s.checkpoints.truncate(turn);
    s.updated = rlh_core::state::now();
    Ok(text)
}

async fn restore(State(app): State<Shared>, Path(id): Path<String>, Json(b): Json<TurnIn>) -> ApiResult<Json<Value>> {
    let mut s = load(&app, &id)?;
    let text = rewind(&mut s, b.turn)?;
    let mut v = view(&s, None);
    v["restored_message"] = json!(text);
    app.agent_sessions.put(s);
    Ok(Json(v))
}

/// 从某一轮（含这一轮的回应）分叉成新对话；原对话不变。新对话的 A2A 对话下次从这里的状态文件另开。
async fn fork(State(app): State<Shared>, Path(id): Path<String>, Json(b): Json<TurnIn>) -> ApiResult<Json<Value>> {
    let src = load(&app, &id)?;
    if b.turn >= src.turns.len() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "没有这一轮".into()));
    }
    let mut s = src.clone();
    if b.turn + 1 < s.turns.len() {
        let next = b.turn + 1;
        s.state = s.checkpoints[next].clone();
        s.turns.truncate(next);
        s.checkpoints.truncate(next);
    }
    // 两个对话不能共用同一个 A2A 对话：新对话从这里的状态文件另开一段
    if s.state.arena_sid.is_some() {
        s.state.rebuild = Some(("fork".into(), format!("用户从第 {} 条消息处分出新对话", b.turn + 1)));
    }
    let now = rlh_core::state::now();
    s.id = new_id();
    s.title = format!("{} ⑂", src.title);
    s.forked_from = Some(src.id.clone());
    s.created = now;
    s.updated = now;
    let v = view(&s, None);
    app.agent_sessions.put(s);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct FeedbackIn {
    turn: usize,
    /// up / down / null（取消）
    #[serde(default)]
    rating: Option<String>,
}

/// 点赞点踩：记在这一轮上，并追加到 `feedback.jsonl`（本机）。
async fn feedback(State(app): State<Shared>, Path(id): Path<String>, Json(b): Json<FeedbackIn>) -> ApiResult<Json<Value>> {
    let mut s = load(&app, &id)?;
    let rating = b.rating.filter(|r| r == "up" || r == "down");
    let t = s.turns.get_mut(b.turn).ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "没有这一轮".into()))?;
    t.rating = rating.clone();
    let line = json!({
        "at": rlh_core::state::now(), "session": s.id, "turn": b.turn, "rating": rating,
        "user": t.user, "reply": t.reply, "schemas": t.cards.iter().map(|c| c["schema"].clone()).collect::<Vec<_>>(),
        "arena_session": t.cards.iter().find_map(|c| c["session_id"].as_str()), "agent": t.agent,
    });
    {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(rlh_core::paths::home().join("feedback.jsonl")) {
            let _ = writeln!(f, "{line}");
        }
    }
    app.agent_sessions.put(s);
    Ok(Json(json!({"ok": true, "rating": rating})))
}
