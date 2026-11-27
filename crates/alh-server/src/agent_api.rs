//! 设置（语言、本地 agent 模型）和 Assistant 对话的本地 agent。
//!
//! 本地 agent 是一个带工具的模型（用户自带的 OpenAI 兼容模型，没配置时用 Radeon Arena 在线模型）：
//! 它和用户对话，判断这句话该交给 Radeon Arena 的哪个动作（开始部署、回应当前这一步、提问），
//! 或者自己简短回答（寒暄、解释界面上已有的内容）。用户的原话由这里原样转给 A2A，模型不改写；
//! 一轮最多调用一次 A2A，推荐和方案以卡片形式交给界面，命令仍要用户在界面上逐条确认才执行。

use super::{arena_api, ApiError, ApiResult, Shared};
use alh_core::local_agent::{self, Target};
use alh_core::settings::{self, AgentLlm, Settings};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default, Clone)]
pub struct Session {
    messages: Vec<Value>,
    /// 当前的 A2A 会话
    arena_sid: Option<String>,
    /// `deploy` 或 `ask`
    arena_kind: Option<&'static str>,
    /// 分步部署当前这一步（framework / model）
    stage: Option<String>,
    /// 界面上发生的事（执行结果、登记服务），下一轮告诉模型
    notes: Vec<String>,
}

pub type Sessions = Mutex<HashMap<String, Session>>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/v1/settings", get(get_settings).put(put_settings))
        .route("/api/v1/settings/test", post(test_settings))
        .route("/api/v1/agent/chat", post(chat))
}

// ---------- 设置 ----------

fn settings_view(app: &Shared) -> Value {
    let s = Settings::load();
    let effective = local_agent::target(&app.plan).ok();
    json!({
        "language": s.lang(),
        "agent_llm": s.agent_llm.as_ref().map(|b| json!({
            "base_url": b.base_url, "model": b.model,
            "has_key": !b.api_key.is_empty(), "key_hint": settings::key_hint(&b.api_key),
        })),
        "default_llm": app.plan.cloud.as_ref().map(|c| json!({"base_url": c.base_url, "model": c.assistant_model})),
        "effective": effective,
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
    /// `null` 表示改回 Radeon Arena 在线模型；不带这个字段表示不改
    #[serde(default, deserialize_with = "some_or_null")]
    agent_llm: Option<Option<LlmIn>>,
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
    if let Some(llm) = b.agent_llm {
        s.agent_llm = match llm {
            None => None,
            Some(x) => Some(merge_llm(s.agent_llm.as_ref(), x)?),
        };
    }
    s.save()?;
    Ok(Json(settings_view(&app)))
}

/// 测试模型配置（不保存）。不带 base_url 时测试当前生效的配置。
async fn test_settings(State(app): State<Shared>, body: axum::body::Bytes) -> ApiResult<Json<Value>> {
    let t = if body.iter().all(|b| b.is_ascii_whitespace()) {
        local_agent::target(&app.plan).map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?
    } else {
        let b: LlmIn = serde_json::from_slice(&body).map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("请求体不对：{e}")))?;
        let saved = Settings::load().agent_llm;
        let m = merge_llm(saved.as_ref(), b)?;
        Target { source: "byok", base_url: m.base_url, model: m.model, key: m.api_key }
    };
    match local_agent::test(&t).await {
        Ok(v) => Ok(Json(v)),
        Err(e) => Ok(Json(json!({"ok": false, "error": format!("{e:#}")}))),
    }
}

// ---------- 本地 agent ----------

const TOOLS: &str = r#"[
 {"type":"function","function":{"name":"start_deployment","description":"The user wants to run / deploy a model on this PC (or start over with a new one). The program forwards the user's message verbatim to Radeon Arena, which recommends a framework, then a model, then gives a plan.","parameters":{"type":"object","properties":{}}}},
 {"type":"function","function":{"name":"answer_step","description":"Reply to Radeon Arena in the current session: pick or reject a recommended framework/model, name any other one, state a preference, answer its questions, ask for plan changes, or ask a question about the current step or error. The user's message is forwarded verbatim.","parameters":{"type":"object","properties":{}}}},
 {"type":"function","function":{"name":"ask_arena","description":"A technical question about AMD GPUs, ROCm, Vulkan, drivers, AI frameworks or running models, when no deployment is in progress. The user's message is forwarded verbatim to Radeon Arena.","parameters":{"type":"object","properties":{}}}}
]"#;

fn system_prompt(lang: &str, s: &Session) -> String {
    let state = match (s.arena_kind, s.stage.as_deref()) {
        (Some("deploy"), Some("framework")) => "A deployment session is active; Radeon Arena is waiting for the user to choose a framework.",
        (Some("deploy"), Some("model")) => "A deployment session is active; Radeon Arena is waiting for the user to choose a model.",
        (Some("deploy"), _) => "A deployment session is active (a plan, questions or a fix may be on screen).",
        (Some("ask"), _) => "A question session with Radeon Arena is active; follow-up questions go to answer_step.",
        _ => "No session is active.",
    };
    let language = if lang == "en" { "English" } else { "Simplified Chinese" };
    format!(
        "You are the local agent of AMD Local LLM Helper, running on the user's Windows PC with an AMD GPU. \
Radeon Arena (an online AMD support agent) is the only source of deployment knowledge, recommendations, plans and fixes. \
Your job is to decide where each user message goes, using the tools; the program forwards the user's exact words, so you cannot and need not rephrase them. \
Never choose a framework or model for the user and never narrow their options; any choice, including ones not recommended, goes to Radeon Arena. \
Rules: if a deployment session is active and the message responds to it (a choice, a preference, a question, a change request, an error), call answer_step. \
If no session is active and the user wants to run or deploy a model, call start_deployment; for an AMD/AI technical question call ask_arena. \
Only answer directly for greetings, thanks, or explaining what is already on screen; keep it short. \
Commands run only when the user clicks confirm in the interface; you cannot run anything. \
After a tool returns, its result is already shown to the user as a card: reply in at most two short sentences saying what to do next, without repeating the card. \
Current state: {state} Always write in {language}."
    )
}

/// A2A 回复交给模型的摘要（完整内容已经以卡片给界面）。
fn summarize(r: &Value) -> String {
    let d = &r["result"];
    let mut v = json!({"schema": r["schema"], "summary": r["summary"].as_str().unwrap_or("").chars().take(800).collect::<String>()});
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

#[derive(Deserialize)]
struct ChatIn {
    #[serde(default)]
    session_id: Option<String>,
    message: String,
    /// `choose`：用户点了推荐卡片上的选项，直接交给 A2A 当前这一步，不经模型判断
    #[serde(default)]
    action: Option<String>,
}

/// 记一条界面事件到对应的本地 agent 会话（按 A2A 会话号找）。
pub(crate) fn note(app: &Shared, arena_sid: &str, text: String) {
    let mut m = app.agent_sessions.lock().unwrap();
    if let Some(s) = m.values_mut().find(|s| s.arena_sid.as_deref() == Some(arena_sid)) {
        s.notes.push(text);
        if s.notes.len() > 20 {
            s.notes.remove(0);
        }
    }
}

/// 反馈结果后 A2A 会话结束。
pub(crate) fn end_arena(app: &Shared, arena_sid: &str, text: String) {
    let mut m = app.agent_sessions.lock().unwrap();
    if let Some(s) = m.values_mut().find(|s| s.arena_sid.as_deref() == Some(arena_sid)) {
        s.notes.push(text);
        s.arena_sid = None;
        s.arena_kind = None;
        s.stage = None;
    }
}

/// 执行一个工具：用户原话交给 A2A，返回给界面的卡片。
async fn run_tool(app: &Shared, s: &mut Session, name: &str, text: &str) -> ApiResult<Value> {
    let c = arena_api::client()?;
    let name = match (name, s.arena_kind) {
        // 部署进行中，什么都交给当前这一步，不另开会话
        (_, Some("deploy")) => "answer_step",
        ("ask_arena", Some("ask")) => "answer_step",
        ("answer_step", None) => "ask_arena",
        (n, _) => n,
    };
    let r = match name {
        "start_deployment" => {
            let p = arena_api::local_profile(app).await?;
            let r = c.start_guided(p, Some(text)).await.map_err(arena_api::upstream)?;
            s.arena_kind = Some("deploy");
            r
        }
        "ask_arena" => {
            let p = arena_api::local_profile(app).await?;
            let r = c.ask(text, p).await.map_err(arena_api::upstream)?;
            s.arena_kind = Some("ask");
            r
        }
        _ => {
            let sid = s.arena_sid.clone().ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "没有进行中的会话".into()))?;
            match s.stage.clone() {
                Some(stage) => c.choose(&sid, &stage, text).await.map_err(arena_api::upstream)?,
                None => c.answer(&sid, text).await.map_err(arena_api::upstream)?,
            }
        }
    };
    let card = arena_api::reply(app, r).0;
    let schema = card["schema"].as_str().unwrap_or("");
    if schema == "radeonrun.result/v1" {
        s.arena_sid = None;
        s.arena_kind = None;
        s.stage = None;
    } else {
        if let Some(sid) = card["session_id"].as_str().filter(|x| !x.is_empty()) {
            s.arena_sid = Some(sid.to_string());
        }
        if schema == "radeonrun.options/v1" {
            s.stage = card["result"]["stage"].as_str().map(str::to_string);
        } else if schema != "radeonrun.error/v1" {
            s.stage = None;
        }
    }
    Ok(card)
}

fn new_id() -> String {
    format!("ag-{}-{}", alh_core::state::now(), &super::random_token()[..8])
}

async fn chat(State(app): State<Shared>, Json(b): Json<ChatIn>) -> ApiResult<Json<Value>> {
    let text: String = b.message.trim().chars().take(4000).collect();
    if text.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "message 不能为空".into()));
    }
    let id = b.session_id.filter(|x| x.starts_with("ag-")).unwrap_or_else(new_id);
    let mut s = app.agent_sessions.lock().unwrap().get(&id).cloned().unwrap_or_default();
    let lang = settings::language();

    let mut content = text.clone();
    if !s.notes.is_empty() {
        content = format!("[interface events: {}]\n{}", s.notes.join("; "), text);
        s.notes.clear();
    }
    s.messages.push(json!({"role": "user", "content": content}));
    // 只带最近的对话，控制长度
    if s.messages.len() > 24 {
        let cut = s.messages.len() - 24;
        s.messages.drain(..cut);
        while s.messages.first().map(|m| m["role"] != "user").unwrap_or(false) {
            s.messages.remove(0);
        }
    }

    let target = local_agent::target(&app.plan);
    let tools: Value = serde_json::from_str(TOOLS).expect("tools json");
    let mut cards = vec![];
    let mut reply = String::new();
    let mut notice = None;

    // 用户点了推荐卡片上的选项：直接交给当前这一步
    let forced = (b.action.as_deref() == Some("choose") && s.arena_sid.is_some()).then_some("answer_step");

    let mut tool: Option<(String, Value)> = None; // (name, assistant message)
    match (&target, forced) {
        (_, Some(n)) => tool = Some((n.to_string(), Value::Null)),
        (Ok(t), None) => {
            let mut msgs = vec![json!({"role": "system", "content": system_prompt(lang, &s)})];
            msgs.extend(s.messages.iter().cloned());
            match local_agent::complete(t, &msgs, Some(&tools), Some("auto"), 400).await {
                Ok(m) => {
                    let call = m["tool_calls"].as_array().and_then(|a| a.first()).cloned();
                    match call {
                        Some(c) => tool = Some((c["function"]["name"].as_str().unwrap_or("").to_string(), json!({"role": "assistant", "content": m["content"].as_str().unwrap_or(""), "tool_calls": [c]}))),
                        None => reply = m["content"].as_str().unwrap_or("").trim().to_string(),
                    }
                }
                Err(e) => notice = Some(format!("{e:#}")),
            }
        }
        (Err(e), None) => notice = Some(format!("{e:#}")),
    }
    // 模型不可用：按会话状态直接交给 A2A
    if tool.is_none() && notice.is_some() {
        let n = if s.arena_sid.is_some() { "answer_step" } else if text.ends_with('?') || text.ends_with('？') { "ask_arena" } else { "start_deployment" };
        tool = Some((n.to_string(), Value::Null));
    }

    if let Some((name, assistant)) = tool {
        let name = if ["start_deployment", "answer_step", "ask_arena"].contains(&name.as_str()) { name } else { "answer_step".into() };
        let card = match run_tool(&app, &mut s, &name, &text).await {
            Ok(c) => c,
            Err(e) => {
                app.agent_sessions.lock().unwrap().insert(id.clone(), s);
                return Err(e);
            }
        };
        let call_id = assistant["tool_calls"][0]["id"].as_str().unwrap_or("call_local").to_string();
        let assistant = if assistant.is_null() {
            json!({"role": "assistant", "content": "", "tool_calls": [{"id": call_id, "type": "function", "function": {"name": name, "arguments": "{}"}}]})
        } else {
            assistant
        };
        s.messages.push(assistant);
        s.messages.push(json!({"role": "tool", "tool_call_id": call_id, "content": summarize(&card)}));
        cards.push(card);
        // 卡片之后的一两句引导；模型不可用时就不说
        if notice.is_none() {
            if let Ok(t) = &target {
                let mut msgs = vec![json!({"role": "system", "content": system_prompt(lang, &s)})];
                msgs.extend(s.messages.iter().cloned());
                if let Ok(m) = local_agent::complete(t, &msgs, Some(&tools), Some("none"), 160).await {
                    reply = m["content"].as_str().unwrap_or("").trim().to_string();
                }
            }
        }
    }
    if !reply.is_empty() {
        s.messages.push(json!({"role": "assistant", "content": reply}));
    }
    let arena_sid = s.arena_sid.clone();
    let stage = s.stage.clone();
    app.agent_sessions.lock().unwrap().insert(id.clone(), s);
    Ok(Json(json!({
        "session_id": id,
        "reply": reply,
        "cards": cards,
        "arena_session_id": arena_sid,
        "stage": stage,
        "agent": target.as_ref().ok(),
        "notice": notice,
    })))
}
