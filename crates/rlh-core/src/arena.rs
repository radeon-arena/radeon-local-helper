//! Radeon Arena A2A 客户端（AMD GPU Support Agent，JSON-RPC，A2A 1.0）。
//!
//! 本程序是 A2A 的专用部署 agent 客户端：本机配置、需求、回答和报错发给 A2A，
//! 方案、问题和解决办法从 A2A 拿回。部署知识只在 A2A。
//! 凭据与 radeon-mcp 共用 `~/.config/radeon-arena/arena.json`，登录一次两边都能用。

use crate::hw::Hardware;
use crate::plan::Plan;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

pub const DEFAULT_AGENT_URL: &str = "https://radeon-arena.com/a2a";
pub const ENV_URL: &str = "RADEON_ARENA_AGENT_URL";
pub const ENV_TOKEN: &str = "RADEON_ARENA_TOKEN";

/// 本机已保存的 Arena 登录 token（环境变量优先）；没登录返回 None。
pub fn token() -> Option<String> {
    if let Ok(t) = std::env::var(ENV_TOKEN) {
        if !t.trim().is_empty() {
            return Some(t.trim().to_string());
        }
    }
    load_creds(&agent_url()).token.filter(|t| !t.is_empty())
}

pub fn agent_url() -> String {
    std::env::var(ENV_URL).unwrap_or_else(|_| DEFAULT_AGENT_URL.into()).trim_end_matches('/').to_string()
}

fn config_dir() -> PathBuf {
    if let Ok(p) = std::env::var("RADEON_ARENA_CONFIG_DIR") {
        return PathBuf::from(p);
    }
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config").join("radeon-arena")
}

fn cred_file() -> PathBuf {
    config_dir().join("arena.json")
}

/// 每段 A2A 对话一个状态记录文件，只往末尾追加（每行一份完整记录，以最后一行为准），
/// 写到一半中断最多丢最后一行；对话之间互不影响。
fn sessions_dir() -> PathBuf {
    crate::paths::home().join("arena-sessions")
}

/// 旧版本把所有对话存在一个文件里，只读不写。
fn legacy_sessions_file() -> PathBuf {
    crate::paths::home().join("arena-sessions.json")
}

fn session_path(id: &str) -> PathBuf {
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    sessions_dir().join(format!("{safe}.jsonl"))
}

/// 同一进程里对状态记录的读改写排队进行，不会互相覆盖。
static SESSIONS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn read_entry(id: &str) -> Option<Value> {
    if let Ok(text) = std::fs::read_to_string(session_path(id)) {
        return text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok().filter(Value::is_object));
    }
    let m: serde_json::Map<String, Value> =
        std::fs::read_to_string(legacy_sessions_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    m.get(id).cloned().filter(Value::is_object)
}

fn append_entry(id: &str, entry: &Value) {
    use std::io::Write;
    let p = session_path(id);
    let _ = std::fs::create_dir_all(sessions_dir());
    let line = format!("{}\n", serde_json::to_string(entry).unwrap_or_default());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
        let _ = f.sync_data();
    }
    // 太长时只留最后一份：先写临时文件再整体替换
    if std::fs::metadata(&p).map(|m| m.len() > 4 << 20).unwrap_or(false) {
        let tmp = p.with_extension("jsonl.tmp");
        if std::fs::write(&tmp, &line).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

/// 在最新记录上修改后追加一行（加锁，读改写之间不会被别处插入）。
fn update_entry(id: &str, f: impl FnOnce(&mut Value)) -> Value {
    let _g = SESSIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut entry = read_entry(id).unwrap_or_else(|| json!({}));
    f(&mut entry);
    entry["updated"] = json!(crate::state::now());
    append_entry(id, &entry);
    entry
}

/// 状态文件里的日志：时间（UTC）、动作、说明（做了什么）和结果（怎么样了；请求还没回来时为空）。
fn log_entry(action: &str, detail: &str, result: Option<&str>) -> Value {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let cut = |t: &str| t.chars().take(500).collect::<String>();
    json!({"time": iso_utc(secs), "action": action, "detail": cut(detail), "result": result.map(cut)})
}

fn push_log(entry: &mut Value, item: Value) {
    if !entry["log"].is_array() {
        entry["log"] = json!([]);
    }
    let log = entry["log"].as_array_mut().unwrap();
    log.push(item);
    let n = log.len();
    if n > 100 {
        log.drain(..n - 100);
    }
}

fn iso_utc(secs: u64) -> String {
    let (days, rem) = (secs / 86400, secs % 86400);
    // 公历日期（Howard Hinnant 的 civil_from_days）
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn request_detail(data: &Value) -> String {
    let s = |k: &str| data[k].as_str().unwrap_or_default().to_string();
    match data["action"].as_str().unwrap_or_default() {
        "choose" => format!("{}: {}", s("stage"), s("choice")),
        "report_issue" => format!("{} {}", s("step_id"), s("error_text")).trim().to_string(),
        "report_result" => format!("success={} {}", data["success"].as_bool().unwrap_or(false), s("note")).trim().to_string(),
        _ => ["need", "question", "text", "error_text"].iter().map(|k| s(k)).find(|v| !v.is_empty()).unwrap_or_default(),
    }
}

fn reply_detail(r: &Value) -> String {
    let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
    let extra = ["title", "answer", "diagnosis", "stage", "error"].iter().map(|k| s(k)).find(|v| !v.is_empty()).unwrap_or_else(|| {
        r["questions"].as_array().map(|q| q.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; ")).unwrap_or_default()
    });
    format!("{} {}", s("schema"), extra).trim().to_string()
}

/// 本机记下的某段 A2A 对话（任务号、当前情况、本机情况、日志）；回退、分叉时存进检查点。
pub fn session_entry(id: &str) -> Option<Value> {
    read_entry(id)
}

/// 回退、分叉或停止后：从检查点那一刻的记录开一段新的 A2A 对话（新的对话编号），日志里记下这个动作。
/// 下一句话发出时，A2A 按状态文件接着聊，不重放历史。返回新的对话编号。
pub fn branch_session(entry: &Value, action: &str, detail: &str) -> String {
    let id = uuid4();
    let mut e = entry.clone();
    e["task_id"] = json!("");
    push_log(&mut e, log_entry(action, detail, Some(&format!("另开新对话 {id}"))));
    e["updated"] = json!(crate::state::now());
    let _g = SESSIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    append_entry(&id, &e);
    id
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Creds {
    #[serde(default)]
    agent_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    install_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_install_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<bool>,
}

fn load_creds(url: &str) -> Creds {
    std::fs::read_to_string(cred_file())
        .ok()
        .and_then(|s| serde_json::from_str::<Creds>(&s).ok())
        .filter(|c| c.agent_url == url)
        .unwrap_or_default()
}

fn save_creds(mut c: Creds, url: &str) -> Result<()> {
    c.agent_url = url.to_string();
    let p = cred_file();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string(&c)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, p)?;
    Ok(())
}

fn uuid4() -> String {
    use rand_like::bytes16;
    let mut b = bytes16();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

mod rand_like {
    /// 不引入额外依赖：RandomState 的随机种子 + 时间 + 进程号，经 sha256 生成 16 字节。
    pub fn bytes16() -> [u8; 16] {
        use sha2::{Digest, Sha256};
        use std::hash::{BuildHasher, Hasher};
        let mut h = Sha256::new();
        for _ in 0..4 {
            let mut x = std::collections::hash_map::RandomState::new().build_hasher();
            x.write_u32(std::process::id());
            h.update(x.finish().to_le_bytes());
        }
        h.update(format!("{:?}", std::time::SystemTime::now()));
        let d = h.finalize();
        let mut out = [0u8; 16];
        out.copy_from_slice(&d[..16]);
        out
    }
}

/// 报错转发前脱敏：token、key、IP、用户目录。
pub fn redact(text: &str, limit: usize) -> String {
    let start = text.len().saturating_sub(limit);
    let mut s = text[text.char_indices().map(|(i, _)| i).find(|&i| i >= start).unwrap_or(0)..].to_string();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    if user.len() > 1 {
        s = s.replace(&format!("\\Users\\{user}"), "\\Users\\<user>").replace(&format!("/home/{user}"), "/home/<user>");
    }
    let mut out = String::with_capacity(s.len());
    for word in s.split_inclusive(|c: char| c.is_whitespace()) {
        let w = word.trim_end();
        let lw = w.to_ascii_lowercase();
        let secretish = ["sk-", "hf_", "ghp_", "gho_", "github_pat_"].iter().any(|p| lw.starts_with(p) && w.len() > 12)
            || ["api_key=", "apikey=", "token=", "password=", "secret="].iter().any(|p| lw.contains(p));
        let ip = w.split('.').count() == 4 && w.split('.').all(|x| !x.is_empty() && x.len() <= 3 && x.chars().all(|c| c.is_ascii_digit()));
        if secretish {
            out.push_str("<redacted>");
            out.push_str(&word[w.len()..]);
        } else if ip {
            out.push_str("<ip>");
            out.push_str(&word[w.len()..]);
        } else {
            out.push_str(word);
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reply {
    pub session_id: String,
    pub task_id: String,
    /// submitted / working / input_required / completed / failed …
    pub state: String,
    pub summary: String,
    /// A2A 返回的结构化数据（plan/v1、need_info/v1、fix/v1、answer/v1 …）
    pub result: Value,
}

impl Reply {
    pub fn schema(&self) -> &str {
        self.result["schema"].as_str().unwrap_or("")
    }
}

/// 用户在浏览器的授权页上点了拒绝。
#[derive(Debug)]
pub struct DeviceDenied;

impl std::fmt::Display for DeviceDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("已在浏览器里拒绝授权，未登录")
    }
}

impl std::error::Error for DeviceDenied {}

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// 设备授权里的 `client_id`：名字里的空格和非 ASCII 字符换成连字符（服务端只收不含空格的可打印字符）。
fn device_client_id(label: &str) -> String {
    let id: String = label.trim().chars().map(|c| if c.is_ascii_graphic() { c } else { '-' }).take(80).collect();
    if id.trim_matches('-').is_empty() { "radeon-deploy-helper".into() } else { id }
}

/// 一次轮询 `/oauth/token` 的结果（RFC 8628 3.5）。
#[derive(Debug, PartialEq)]
enum DevicePoll {
    Token(String),
    Pending,
    SlowDown,
    Denied,
    Expired,
    Failed(String),
}

fn device_poll(status: u16, reply: &Value) -> DevicePoll {
    if status == 200 {
        return match reply["access_token"].as_str() {
            Some(t) if !t.is_empty() => DevicePoll::Token(t.to_string()),
            _ => DevicePoll::Failed("回复里没有 access_token".into()),
        };
    }
    match reply["error"].as_str().unwrap_or("") {
        "authorization_pending" => DevicePoll::Pending,
        "slow_down" => DevicePoll::SlowDown,
        "access_denied" => DevicePoll::Denied,
        "expired_token" => DevicePoll::Expired,
        other => DevicePoll::Failed(format!("HTTP {status} {other}").trim_end().to_string()),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Whoami {
    pub agent_url: String,
    pub signed_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// 随消息发给 A2A 的截图（设置界面、报错等）。A2A 用模型把图里的内容读成文字，并进这句话。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Image {
    /// image/png、image/jpeg、image/webp 或 image/gif
    pub media_type: String,
    /// base64（不带 `data:` 前缀）
    pub data: String,
    #[serde(default)]
    pub name: String,
}

pub struct Client {
    url: String,
    http: reqwest::Client,
    /// 下一次 `send` 附带的截图（作为 A2A 文件部件发出）
    images: Vec<Image>,
}

// 代理返回的 HTML 或空响应也可能是 2xx。只有服务明确确认发码，才能记下待验证的邮箱。
fn confirm_code_sent(status: reqwest::StatusCode, reply: &Value) -> Result<()> {
    if let Some(error) = reply["error"].as_str() {
        bail!("Radeon Arena 注册失败：{error}");
    }
    if !status.is_success() {
        bail!("Radeon Arena 注册失败：HTTP {status}");
    }
    if reply["status"] != "code_sent" || !reply["error"].is_null() {
        bail!("Radeon Arena 未确认验证码已发送，请稍后重试。");
    }
    Ok(())
}

impl Client {
    pub fn new() -> Result<Self> {
        let url = agent_url();
        let local = url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost");
        if !url.starts_with("https://") && !local {
            bail!("{ENV_URL} 必须是 https（本机调试可用 http://127.0.0.1）");
        }
        Ok(Self {
            url,
            // 走系统代理（Windows 系统设置，Linux 为 https_proxy 等环境变量；直连 radeon-arena.com 在部分网络下会超时）
            http: reqwest::Client::builder()
                .user_agent(concat!("RadeonLocalHelper/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .timeout(Duration::from_secs(60))
                .build()?,
            images: vec![],
        })
    }

    /// 这个客户端发的消息都附上这些截图。
    pub fn with_images(mut self, images: Vec<Image>) -> Self {
        self.images = images;
        self
    }

    fn image_parts(&self) -> Vec<Value> {
        self.images
            .iter()
            .map(|i| json!({"raw": i.data, "mediaType": i.media_type, "filename": i.name}))
            .collect()
    }

    /// 本机所连 Radeon Arena 的站点地址（协议 + 主机）：登录、设备授权这些账户接口和页面都在它下面。
    pub fn origin(&self) -> String {
        match self.url.find("://").and_then(|i| self.url[i + 3..].find('/').map(|j| i + 3 + j)) {
            Some(end) => self.url[..end].to_string(),
            None => self.url.clone(),
        }
    }

    fn token(&self) -> Result<String> {
        if let Ok(t) = std::env::var(ENV_TOKEN) {
            if !t.trim().is_empty() {
                return Ok(t.trim().to_string());
            }
        }
        load_creds(&self.url).token.filter(|t| !t.is_empty()).context("还没有登录（rlh login，用 GitHub 登录 Radeon Arena）")
    }

    pub fn signed_in(&self) -> bool {
        self.token().is_ok()
    }

    /// 本程序的使用门槛：必须已登录 Radeon Arena。凭据被撤销（401）则拒绝；
    /// 一时连不上 Arena 时凭本机已有凭据放行，保证离线也能部署本地模型。
    pub async fn require_login(&self) -> Result<Whoami> {
        if !self.signed_in() {
            bail!("请先登录：运行 rlh login，在浏览器里用 GitHub 登录 Radeon Arena");
        }
        match self.whoami().await {
            Ok(w) if w.signed_in => Ok(w),
            Ok(_) => bail!("登录已失效或设备已被撤销，请重新运行 rlh login"),
            Err(_) => Ok(Whoami { agent_url: self.url.clone(), signed_in: true, detail: None }),
        }
    }

    /// 退出登录：在 Arena 撤销本机设备凭据并删除本机 token（与 radeon-mcp 共用，两边一起退出）。
    pub async fn logout(&self) -> Result<bool> {
        let mut c = load_creds(&self.url);
        let Some(token) = c.token.clone().filter(|t| !t.is_empty()) else {
            return Ok(false);
        };
        let revoked = self
            .post(&format!("{}/api/device/revoke", self.origin()), json!({}), Some(&token))
            .await
            .map(|(s, _)| s.is_success() || s.as_u16() == 401)
            .unwrap_or(false);
        c.token = None;
        c.account = None;
        save_creds(c, &self.url)?;
        Ok(revoked)
    }

    async fn post(&self, url: &str, body: Value, token: Option<&str>) -> Result<(reqwest::StatusCode, Value)> {
        let mut req = self.http.post(url).json(&body);
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let r = req.send().await.context("连不上 Radeon Arena")?;
        let status = r.status();
        let v = r.json::<Value>().await.unwrap_or(Value::Null);
        Ok((status, v))
    }

    /// 邮箱验证码注册第一步：发验证码。
    pub async fn register_start(&self, email: &str) -> Result<Value> {
        let mut c = load_creds(&self.url);
        let email_n = email.trim().to_lowercase();
        let install_id = if c.pending_email.as_deref() == Some(email_n.as_str()) {
            c.pending_install_id.clone().or(c.install_id.clone())
        } else {
            None
        }
        .unwrap_or_else(uuid4);
        let (s, v) = self.post(&format!("{}/register", self.url), json!({"install_id": install_id, "email": email.trim()}), None).await?;
        confirm_code_sent(s, &v)?;
        c.pending_install_id = Some(install_id);
        c.pending_email = Some(email_n.clone());
        save_creds(c, &self.url)?;
        Ok(json!({"status": "code_sent", "email": email_n, "expires_in": v["expires_in"]}))
    }

    /// 邮箱验证码注册第二步：校验并保存 token。
    pub async fn register_verify(&self, code: &str) -> Result<Value> {
        let c = load_creds(&self.url);
        let email = c.pending_email.clone().context("没有进行中的注册，请先 rlh login --email")?;
        let install_id = c.pending_install_id.clone().or(c.install_id.clone()).context("缺少安装 ID")?;
        let (s, v) = self
            .post(&format!("{}/register/verify", self.url), json!({"install_id": install_id, "email": email, "code": code.trim()}), None)
            .await?;
        if !s.is_success() {
            bail!("Radeon Arena 验证失败：{}", v["error"].as_str().unwrap_or(s.as_str()));
        }
        let token = v["token"].as_str().context("返回里没有 token")?.to_string();
        save_creds(Creds { token: Some(token), install_id: Some(install_id), email: Some(email.clone()), ..Default::default() }, &self.url)?;
        Ok(json!({"status": "registered", "email": email}))
    }

    /// 设备授权登录第一步（OAuth 2.0 设备授权，RFC 8628）：返回浏览器确认地址和用户码。
    /// `label` 是授权页和账户页设备列表里显示的名字。
    pub async fn device_start(&self, label: &str) -> Result<Value> {
        let client_id = device_client_id(label);
        let (s, mut v) = self
            .post(&format!("{}/oauth/device_authorization", self.origin()), json!({"client_id": client_id, "scope": "a2a"}), None)
            .await?;
        if !s.is_success() {
            bail!("Radeon Arena 设备授权失败：HTTP {s}");
        }
        v["client_id"] = json!(client_id);
        Ok(v)
    }

    /// 设备授权登录第二步：按 `interval` 轮询直到用户在浏览器确认；用户点了拒绝时返回 [`DeviceDenied`]。
    pub async fn device_finish(&self, start: &Value, timeout: Duration) -> Result<Whoami> {
        let code = start["device_code"].as_str().context("缺少 device_code")?;
        let client_id = start["client_id"].as_str().context("缺少 client_id")?;
        let mut interval = start["interval"].as_u64().unwrap_or(5).max(1);
        let t = std::time::Instant::now();
        while t.elapsed() < timeout {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            // 等用户授权可能要几分钟，中间一次连不上不算失败，下一轮再问
            let Ok((s, v)) = self
                .post(&format!("{}/oauth/token", self.origin()), json!({"grant_type": DEVICE_GRANT, "device_code": code, "client_id": client_id}), None)
                .await
            else {
                continue;
            };
            let token = match device_poll(s.as_u16(), &v) {
                DevicePoll::Token(token) => token,
                DevicePoll::Pending => continue,
                DevicePoll::SlowDown => {
                    interval += 5;
                    continue;
                }
                DevicePoll::Denied => return Err(DeviceDenied.into()),
                DevicePoll::Expired => break,
                DevicePoll::Failed(why) => bail!("Radeon Arena 设备授权失败：{why}"),
            };
            save_creds(Creds { token: Some(token.clone()), account: Some(true), ..Default::default() }, &self.url)?;
            // 令牌已经存下：这时查账户状态连不上也算登录成功
            let me = match self.whoami().await {
                Ok(me) => me,
                Err(_) => Whoami { agent_url: self.url.clone(), signed_in: true, detail: None },
            };
            // 标准接口的回复里没有安装 ID，从账户状态里取，邮箱验证码流程会用到
            if let Some(id) = me.detail.as_ref().and_then(|d| d["install_id"].as_str()) {
                save_creds(Creds { token: Some(token), install_id: Some(id.to_string()), account: Some(true), ..Default::default() }, &self.url)?;
            }
            return Ok(me);
        }
        bail!("设备授权超时")
    }

    pub async fn whoami(&self) -> Result<Whoami> {
        let Ok(token) = self.token() else {
            return Ok(Whoami { agent_url: self.url.clone(), signed_in: false, detail: None });
        };
        let r = self
            .http
            .get(format!("{}/api/device/me", self.origin()))
            .bearer_auth(&token)
            .send()
            .await
            .context("连不上 Radeon Arena")?;
        if r.status().as_u16() == 401 {
            return Ok(Whoami { agent_url: self.url.clone(), signed_in: false, detail: None });
        }
        let v: Value = r.json().await.unwrap_or(Value::Null);
        Ok(Whoami { agent_url: self.url.clone(), signed_in: true, detail: Some(v) })
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value> {
        let token = self.token()?;
        let body = json!({"jsonrpc": "2.0", "id": uuid4(), "method": method, "params": params});
        let r = self
            .http
            .post(&self.url)
            .bearer_auth(&token)
            .header("A2A-Version", "1.0")
            .json(&body)
            .send()
            .await
            .context("连不上 Radeon Arena")?;
        let status = r.status();
        if status.as_u16() == 401 {
            bail!("Radeon Arena 凭据已失效，请重新登录（rlh login）");
        }
        if status.as_u16() == 429 {
            let after = r.headers().get("Retry-After").and_then(|v| v.to_str().ok()).unwrap_or("60").to_string();
            bail!("Radeon Arena 限流，{after} 秒后再试");
        }
        if !status.is_success() {
            bail!("Radeon Arena 返回 HTTP {status}");
        }
        let v: Value = r.json().await?;
        if let Some(e) = v.get("error") {
            bail!("Radeon Arena 错误：{}", e["message"].as_str().unwrap_or(""));
        }
        Ok(v["result"].clone())
    }

    /// 记下会话的任务号，以及状态文件里本机记的部分：对话进行到哪了（situation，存为 current_state）、
    /// 最近一次测得的本机情况（machine）和日志（log）。A2A 只保留对话 24 小时；之后本机凭这些接着聊，不上传历史。
    fn remember(&self, task: &Value, current: Option<Value>, machine: Option<Value>) {
        let context_id = task["contextId"].as_str().unwrap_or_default();
        let task_id = task["id"].as_str().unwrap_or_default().to_string();
        update_entry(context_id, |entry| {
            entry["task_id"] = json!(task_id);
            entry["agent_url"] = json!(self.url);
            if let Some(c) = current {
                entry["current_state"] = c;
            }
            if let Some(mc) = machine {
                entry["machine"] = mc;
            }
        });
    }

    /// 本机执行完一步后记下进度（done / failed）和日志，续聊时随状态文件一起调用 A2A。
    pub fn mark_step(&self, session_id: &str, step_id: &str, status: &str) {
        if Self::saved(session_id).is_none() {
            return;
        }
        update_entry(session_id, |entry| {
            let title = entry["current_state"]["steps"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["id"].as_str() == Some(step_id)))
                .and_then(|x| x["title"].as_str())
                .unwrap_or_default()
                .to_string();
            if entry["current_state"].is_object() {
                set_step(&mut entry["current_state"], step_id, status);
            }
            push_log(entry, log_entry("step", format!("{step_id} {title}").trim(), Some(status)));
        });
    }

    fn saved(session_id: &str) -> Option<Value> {
        read_entry(session_id)
    }

    fn task_of(&self, session_id: &str) -> Result<String> {
        Self::saved(session_id)
            .and_then(|v| v["task_id"].as_str().map(str::to_string))
            .filter(|t| !t.is_empty())
            .with_context(|| format!("本机没有会话 {session_id} 的任务号"))
    }

    fn to_reply(task: &Value) -> Reply {
        let status = &task["status"];
        let parts = status["message"]["parts"].as_array().cloned().unwrap_or_default();
        let summary = parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
        let result = parts.iter().find_map(|p| p.get("data").cloned()).unwrap_or(Value::Null);
        Reply {
            session_id: task["contextId"].as_str().unwrap_or_default().to_string(),
            task_id: task["id"].as_str().unwrap_or_default().to_string(),
            state: status["state"].as_str().unwrap_or_default().trim_start_matches("TASK_STATE_").to_lowercase(),
            summary,
            result,
        }
    }

    /// 发一条消息（新会话或续会话），轮询到出结果。A2A 可能先上网调研，耗时数分钟。
    /// 发一条消息（新会话或续会话），轮询到出结果。A2A 可能先上网调研，耗时数分钟。
    /// `data` 里的 `profile`（本机情况，见 [`profile`]）连同对话进度和备注一起作为状态文件 `state` 发出。
    pub async fn send(&self, data: Value, session_id: Option<&str>, text: Option<&str>) -> Result<Reply> {
        let saved = session_id.and_then(Self::saved);
        let current = saved.as_ref().map(|v| v["current_state"].clone()).filter(Value::is_object);
        let machine = data.get("profile").cloned().filter(Value::is_object);
        let mut state = machine.clone().or_else(|| saved.as_ref().map(|v| v["machine"].clone()).filter(Value::is_object)).unwrap_or_else(|| json!({}));
        let notes = crate::settings::Settings::load().arena_notes;
        if !notes.trim().is_empty() {
            state["notes"] = json!(notes.trim().chars().take(4000).collect::<String>());
        }
        // 新会话从这次请求起记当前情况；续聊接着本机记下的。
        state["situation"] = match (&current, session_id) {
            (Some(c), Some(_)) => c.clone(),
            _ => advance(None, &data, &json!({})),
        };
        let mut sent = data.clone();
        if let Some(o) = sent.as_object_mut() {
            o.remove("profile");
        }
        let action = data["action"].as_str().unwrap_or_default().to_string();
        let mut log = saved.as_ref().and_then(|v| v["log"].as_array().cloned()).filter(|_| session_id.is_some()).unwrap_or_default();
        log.push(log_entry(&action, &request_detail(&data), None));
        state["log"] = json!(log);
        // 状态文件的字段一个不少（不知道的为空），可以多不能少。
        sent["state"] = complete_state(state);
        let mut parts = vec![];
        if let Some(t) = text {
            parts.push(json!({"text": t}));
        }
        parts.extend(self.image_parts());
        parts.push(json!({"data": sent.clone()}));
        let mut message = json!({"messageId": uuid4(), "role": "ROLE_USER", "parts": parts});
        let task = match session_id {
            None => self.send_message(message).await?,
            Some(sid) if saved.as_ref().and_then(|v| v["task_id"].as_str()).unwrap_or_default().is_empty() => {
                // 回退或分叉开出的新对话：A2A 上还没有这段对话，直接按状态文件开始
                message["contextId"] = json!(sid);
                self.send_message(message).await?
            }
            Some(sid) => {
                message["taskId"] = json!(self.task_of(sid)?);
                message["contextId"] = json!(sid);
                let first = self.send_message(message.clone()).await;
                let expired = current.is_some()
                    && match &first {
                        Err(e) => {
                            let m = e.to_string().to_lowercase();
                            m.contains("task") && (m.contains("not found") || m.contains("does not exist"))
                        }
                        Ok(task) => Self::to_reply(task).result["error"] == "session_not_found",
                    };
                if expired {
                    // A2A 上的对话已过期：凭状态文件在新任务里接着聊（不上传历史）。
                    if let Some(l) = sent["state"]["log"].as_array_mut() {
                        let n = l.len().saturating_sub(1);
                        l.insert(n, log_entry("resume", "Radeon Arena 已删除这段对话", Some("按状态文件在新任务里接着聊")));
                    }
                    let mut parts: Vec<Value> = text.map(|t| vec![json!({"text": t})]).unwrap_or_default();
                    parts.extend(self.image_parts());
                    parts.push(json!({"data": sent.clone()}));
                    let retry = json!({"messageId": uuid4(), "role": "ROLE_USER", "parts": parts, "contextId": sid});
                    self.send_message(retry).await?
                } else {
                    first?
                }
            }
        };
        let reply = Self::to_reply(&task);
        let context_id = task["contextId"].as_str().unwrap_or_default().to_string();
        let task_id = task["id"].as_str().unwrap_or_default().to_string();
        let ok = reply.schema() != "radeonrun.error/v1";
        // 这次请求那一条补上结果：A2A 的回复，或者错误
        let mut log = sent["state"]["log"].as_array().cloned().unwrap_or_default();
        if let Some(last) = log.last_mut() {
            let r: String = reply_detail(&reply.result).chars().take(500).collect();
            last["result"] = json!(r);
        }
        update_entry(&context_id, |entry| {
            entry["task_id"] = json!(task_id);
            entry["agent_url"] = json!(self.url);
            // 请求期间执行步骤记下的进度在最新记录里，在它上面推进，不用发请求前的旧副本覆盖
            let latest = if session_id.is_some() { entry["current_state"].clone() } else { Value::Null };
            if ok {
                let base = Some(latest).filter(Value::is_object).or(current.clone());
                entry["current_state"] = advance(base, &data, &reply.result);
                if let Some(mc) = machine {
                    entry["machine"] = mc;
                }
            }
            // 期间可能追加了步骤日志：保留它们，再补上这次的请求和回复
            let key = |x: &Value| format!("{}|{}|{}", x["time"], x["action"], x["detail"]);
            let mut merged = entry["log"].as_array().cloned().unwrap_or_default();
            let known: std::collections::HashSet<String> = merged.iter().map(key).collect();
            for x in log {
                if !known.contains(&key(&x)) {
                    merged.push(x);
                }
            }
            let n = merged.len();
            entry["log"] = json!(merged.split_off(n.saturating_sub(100)));
        });
        Ok(reply)
    }

    async fn send_message(&self, message: Value) -> Result<Value> {
        let mut task = self
            .rpc("SendMessage", json!({"message": message, "configuration": {"returnImmediately": true}}))
            .await?["task"]
            .clone();
        self.remember(&task, None, None);
        let deadline = std::time::Instant::now() + Duration::from_secs(900);
        while matches!(task["status"]["state"].as_str(), Some("TASK_STATE_SUBMITTED") | Some("TASK_STATE_WORKING")) {
            if std::time::Instant::now() > deadline {
                bail!("Radeon Arena 15 分钟内没有答复，可稍后用会话号查询");
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            task = self.rpc("GetTask", json!({"id": task["id"]})).await?;
        }
        self.remember(&task, None, None);
        Ok(task)
    }

    pub async fn status(&self, session_id: &str) -> Result<Reply> {
        let task = self.rpc("GetTask", json!({"id": self.task_of(session_id)?})).await?;
        Ok(Self::to_reply(&task))
    }

    pub async fn start(&self, profile: Value, need: &str) -> Result<Reply> {
        let need: String = need.chars().take(2000).collect();
        self.send(json!({"action": "start", "profile": profile, "need": need, "language": crate::settings::language()}), None, None).await
    }

    /// 分步部署：A2A 先推荐框架（radeonrun.options/v1），用户用 [`Client::choose`] 逐步回答，最后出方案。
    /// 分步部署：A2A 先推荐框架，再推荐模型，最后给方案。`need` 是用户的第一句话（可空），A2A 推荐时会参考。
    pub async fn start_guided(&self, profile: Value, need: Option<&str>) -> Result<Reply> {
        self.start_guided_first(profile, need, None).await
    }

    /// 分步部署，`first` 为 `Some("model")` 时先选模型、再选适合它的框架，最后给方案（首页“获取部署方案”）。
    pub async fn start_guided_first(&self, profile: Value, need: Option<&str>, first: Option<&str>) -> Result<Reply> {
        let mut data = json!({"action": "start", "profile": profile, "guided": true, "language": crate::settings::language()});
        if let Some(n) = need.map(str::trim).filter(|n| !n.is_empty()) {
            data["need"] = json!(redact(n, 2000));
        }
        if let Some(f) = first {
            data["guided_first"] = json!(f);
        }
        self.send(data, None, None).await
    }

    /// 回答分步部署的一步。`choice` 是用户原话：推荐里的、推荐以外的、偏好或提问都原样用来调用 A2A 分析。
    pub async fn choose(&self, session_id: &str, stage: &str, choice: &str, profile: Value) -> Result<Reply> {
        self.send(json!({"action": "choose", "stage": stage, "choice": redact(choice, 2000), "profile": profile}), Some(session_id), None).await
    }

    pub async fn answer(&self, session_id: &str, text: &str, profile: Value) -> Result<Reply> {
        self.send(json!({"action": "answer", "text": redact(text, 4000), "profile": profile}), Some(session_id), None).await
    }

    pub async fn report_issue(&self, session_id: &str, step_id: &str, error_text: &str, profile: Value) -> Result<Reply> {
        self.send(
            json!({"action": "report_issue", "step_id": step_id, "error_text": redact(error_text, 4096), "profile": profile}),
            Some(session_id),
            None,
        )
        .await
    }

    pub async fn report_result(&self, session_id: &str, success: bool, note: &str, profile: Value) -> Result<Reply> {
        self.send(json!({"action": "report_result", "success": success, "note": redact(note, 1000), "profile": profile}), Some(session_id), None)
            .await
    }

    /// 移除本机部署的东西（整个服务或其中一部分）：用户原话和本机的部署记录（`deploy::removal_records`）交给 A2A，
    /// 它判断要移除什么、不清楚就问，最后给移除方案（带 `removes`，做完后据此更新本地服务列表）。
    pub async fn remove(&self, profile: Value, need: &str, deployments: Vec<Value>) -> Result<Reply> {
        self.send(
            json!({"action": "remove", "profile": profile, "need": redact(need, 2000), "deployments": deployments,
                   "language": crate::settings::language()}),
            None,
            None,
        )
        .await
    }

    pub async fn ask(&self, question: &str, profile: Value) -> Result<Reply> {
        self.send(json!({"action": "ask", "question": redact(question, 4000), "profile": profile, "language": crate::settings::language()}), None, None)
            .await
    }
}

/// 状态文件的完整字段（A2A request.v1.json 的 `state`）：每个字段都要有，不知道的为 null 或空列表。
fn state_template() -> Value {
    json!({
        "hardware": {
            "cpu": {"name": null, "cores": null, "threads": null},
            "gpus": [],
            "system_memory_gb": null,
            "free_memory_gb": null,
            "disk": {"path": null, "total_gb": null, "free_gb": null}
        },
        "software": {"os": null, "kernel": null, "rocm": null, "docker": null, "python": null, "kfd_access": null},
        "client": {"mcp_client": null, "version": null, "transport": null, "executor": null},
        "deployments": [],
        "situation": {
            "kind": null, "need": null, "framework": null, "model": null, "quantization": null, "stage": null,
            "choices": null, "plan": null, "steps": [], "current_step": null, "failed_step": null,
            "error_text": null, "last_fix": null, "question": null, "answer": null
        },
        "notes": null
    })
}

fn list_item_template(path: &str) -> Option<Value> {
    match path {
        "hardware.gpus" => Some(json!({"gfx": null, "name": null, "pci_id": null, "memory_gb": null,
                                       "dedicated_memory_gb": null, "unified_memory": null, "driver_version": null})),
        "deployments" => Some(json!({"framework": null, "model": null, "endpoint": null, "status": null})),
        "situation.steps" => Some(json!({"id": null, "title": null, "status": null})),
        _ => None,
    }
}

fn fill(value: &mut Value, template: &Value, path: &str) {
    let Some(t) = template.as_object() else { return };
    if !value.is_object() {
        *value = json!({});
    }
    for (k, sub) in t {
        let here = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
        let slot = value.as_object_mut().unwrap().entry(k.clone()).or_insert(Value::Null);
        if sub.is_object() {
            fill(slot, sub, &here);
        } else if let Some(item) = list_item_template(&here) {
            if !slot.is_array() {
                *slot = json!([]);
            }
            for x in slot.as_array_mut().unwrap() {
                if x.is_object() {
                    fill(x, &item, &here);
                }
            }
        } else if slot.is_null() && sub.is_array() {
            *slot = sub.clone();
        }
    }
}

/// 补齐状态文件缺的字段（已知的值不动，多出来的字段保留）。
pub fn complete_state(mut state: Value) -> Value {
    fill(&mut state, &state_template(), "");
    state
}

/// 记下一步的结果，并算出下一步（current_step）。某步失败时，排在它前面还没标的步骤算已做完。
fn set_step(current: &mut Value, step_id: &str, status: &str) {
    if !current["steps"].is_array() {
        current["steps"] = json!([]);
    }
    let steps = current["steps"].as_array_mut().unwrap();
    match steps.iter_mut().find(|s| s["id"].as_str() == Some(step_id)) {
        Some(s) => s["status"] = json!(status),
        None => steps.push(json!({"id": step_id, "status": status})),
    }
    if status == "failed" {
        for s in steps.iter_mut() {
            if s["id"].as_str() == Some(step_id) {
                break;
            }
            if s["status"] == "pending" {
                s["status"] = json!("done");
            }
        }
    }
    let next = steps.iter().find(|s| s["status"] != "done").and_then(|s| s["id"].as_str()).map(str::to_string);
    match next {
        Some(id) => current["current_step"] = json!(id),
        None => {
            if let Some(o) = current.as_object_mut() {
                o.remove("current_step");
            }
        }
    }
}

/// 这次请求和回复之后，对话进行到哪了：状态文件里的 situation（A2A request.v1.json）。
/// 只由本机发出的请求和收到的回复推出，不含历史问答。
pub fn advance(current: Option<Value>, request: &Value, reply: &Value) -> Value {
    let action = request["action"].as_str().unwrap_or_default();
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut cur = match action {
        "start" if request["guided_first"].is_string() => {
            json!({"kind": "deploy", "need": s(&request["need"]), "guided_first": request["guided_first"].clone()})
        }
        "start" => json!({"kind": "deploy", "need": s(&request["need"])}),
        // 移除也是部署类对话；记下要移除和保留的项目、对应的本地服务，做完后据此更新本地服务列表
        "remove" => json!({"kind": "deploy", "purpose": "remove", "need": s(&request["need"]),
                           "removal": {"deployments": request["deployments"]}}),
        "ask" => json!({"kind": "ask", "question": s(&request["question"])}),
        "troubleshoot" => json!({"kind": "troubleshoot", "need": s(&request["context"]), "error_text": s(&request["error_text"])}),
        _ => current.filter(Value::is_object).unwrap_or_else(|| json!({"kind": "deploy"})),
    };
    if let Some(o) = cur.as_object_mut() {
        o.remove("profile"); // 旧版本把本机配置也存在这里
    }
    match action {
        "choose" => {
            let stage = request["stage"].as_str().or(cur["stage"].as_str()).unwrap_or("framework").to_string();
            if !cur["choices"].is_object() {
                cur["choices"] = json!({});
            }
            cur["choices"][&stage] = json!(s(&request["choice"]));
            cur[&stage] = json!(s(&request["choice"]));
        }
        "answer" if cur["kind"] == "ask" => cur["question"] = json!(s(&request["text"])),
        "report_issue" => {
            cur["error_text"] = json!(s(&request["error_text"]));
            if cur["kind"] == "deploy" {
                if let Some(id) = request["step_id"].as_str().filter(|x| !x.is_empty()) {
                    cur["failed_step"] = json!(id);
                    set_step(&mut cur, id, "failed");
                }
            }
        }
        "report_result" if request["success"] == true => {
            if let Some(steps) = cur["steps"].as_array_mut() {
                for st in steps.iter_mut() {
                    st["status"] = json!("done");
                }
            }
            if let Some(o) = cur.as_object_mut() {
                o.remove("current_step");
            }
        }
        _ => {}
    }
    match reply["schema"].as_str().unwrap_or_default() {
        "radeonrun.options/v1" => cur["stage"] = reply["stage"].clone(),
        "radeonrun.plan/v1" => {
            cur["plan"] = reply.clone();
            if let Some(o) = cur.as_object_mut() {
                for k in ["stage", "failed_step", "error_text", "last_fix"] {
                    o.remove(k);
                }
            }
            for (key, src) in [("framework", "engine"), ("model", "model"), ("quantization", "quantization")] {
                if let Some(v) = reply[src].as_str().filter(|v| !v.is_empty()) {
                    cur[key] = json!(v);
                }
            }
            let steps: Vec<Value> = reply["steps"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .enumerate()
                        .map(|(i, st)| {
                            let id = st["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("s{}", i + 1));
                            json!({"id": id, "title": s(&st["title"]), "status": "pending"})
                        })
                        .collect()
                })
                .unwrap_or_default();
            if let Some(first) = steps.first() {
                cur["current_step"] = first["id"].clone();
            }
            cur["steps"] = json!(steps);
        }
        "radeonrun.fix/v1" => cur["last_fix"] = reply.clone(),
        "radeonrun.answer/v1" => cur["answer"] = json!(s(&reply["answer"])),
        _ => {}
    }
    cur
}

/// 状态文件里的本机部分：软硬件版本型号、内存、磁盘，以及已在运行的本地服务。每次请求现测。
pub fn profile(hw: &Hardware, plan: &Plan) -> Value {
    let gpus: Vec<Value> = hw
        .gpus
        .iter()
        .filter(|g| g.vendor == "AMD")
        .map(|g| {
            let key = format!("{}:{}", g.vendor_id.as_deref().unwrap_or(""), g.device_id.as_deref().unwrap_or("")).to_ascii_lowercase();
            let known = plan.gpu_ids.get(&key);
            let unified = known.map(|k| k.unified_memory).unwrap_or(false);
            json!({
                "gfx": known.map(|k| k.gfx.clone()),
                "name": g.name,
                "pci_id": key,
                "memory_gb": if unified { hw.ram_gb } else { g.memory_gb },
                "dedicated_memory_gb": g.memory_gb,
                "unified_memory": unified,
                "driver_version": g.driver_version,
                "gtt_gb": g.gtt_gb,
                "pci_slot": g.pci_slot,
                "hip_index": g.hip_index,
            })
        })
        .collect();
    let deployments: Vec<Value> = crate::state::State::load()
        .map(|st| {
            st.deployments
                .iter()
                // 带上部署时装了什么（footprint）：换模型或框架时 A2A 可以提出复用，并问旧服务怎么处理
                .map(|d| json!({"framework": d.framework, "label": d.label, "model": d.model, "endpoint": d.base_url,
                                "status": if d.record.as_ref().map(|r| r["service_removed"] == true).unwrap_or(false) { "service removed, files kept" } else { "running" },
                                "footprint": crate::deploy::removal_items(d)}))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "hardware": {
            "cpu": {"name": hw.cpu, "cores": hw.cpu_cores, "threads": hw.cpu_threads},
            "gpus": gpus,
            "system_memory_gb": hw.ram_gb,
            "free_memory_gb": hw.ram_free_gb,
            "disk": {"path": hw.disk_path, "total_gb": hw.disk_total_gb, "free_gb": hw.disk_free_gb}
        },
        "software": {"os": hw.os, "kernel": hw.kernel, "rocm": hw.hip_sdk, "kfd_access": hw.kfd_access, "user_groups": hw.user_groups, "docker": hw.docker, "python": hw.python},
        "deployments": deployments,
        "client": {
            "mcp_client": concat!("radeon-local-helper/", env!("CARGO_PKG_VERSION")),
            "version": env!("CARGO_PKG_VERSION"),
            "transport": "local-agent",
            "executor": if cfg!(windows) { "powershell" } else { "bash" },
            // 命令行 deploy 内置的引擎包目前只有 Windows 版
            "local_engines": if cfg!(windows) { json!(["lemonade-embeddable", "llamacpp-official"]) } else { json!([]) }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{advance, set_step};
    use serde_json::json;

    #[test]
    fn email_login_requires_an_explicit_send_confirmation() {
        use super::confirm_code_sent;
        use reqwest::StatusCode;

        let sent = json!({"status":"code_sent", "expires_in":600});
        assert!(confirm_code_sent(StatusCode::OK, &sent).is_ok());
        assert!(confirm_code_sent(StatusCode::BAD_GATEWAY, &sent).is_err());
        // post() maps empty responses and non-JSON bodies to null.
        assert!(confirm_code_sent(StatusCode::NO_CONTENT, &json!(null)).is_err());
        for reply in [
            json!(null), json!({}), json!({"status":"unknown"}),
            json!({"status":"code_sent", "error":"mail_unavailable"}),
        ] {
            assert!(confirm_code_sent(StatusCode::OK, &reply).is_err());
        }
        for status in [StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE] {
            let error = confirm_code_sent(status, &json!({"error":"mail_unavailable"})).unwrap_err();
            assert!(error.to_string().contains("mail_unavailable"));
        }
    }

    #[test]
    fn current_state_remembers_model_first() {
        let cur = advance(None, &json!({"action": "start", "guided": true, "guided_first": "model"}),
                          &json!({"schema": "radeonrun.options/v1", "stage": "model"}));
        let cur = advance(Some(cur), &json!({"action": "choose", "stage": "model", "choice": "Qwen4-35B-A3B"}),
                          &json!({"schema": "radeonrun.options/v1", "stage": "framework"}));
        assert_eq!(cur, json!({"kind": "deploy", "need": "", "guided_first": "model", "stage": "framework",
                               "model": "Qwen4-35B-A3B", "choices": {"model": "Qwen4-35B-A3B"}}));
    }
    #[test]
    fn current_state_follows_a_guided_deployment() {
        let cur = advance(None, &json!({"action": "start", "need": "本地跑个 30B", "guided": true, "profile": {"hardware": {}}}),
                          &json!({"schema": "radeonrun.options/v1", "stage": "framework"}));
        let cur = advance(Some(cur), &json!({"action": "choose", "stage": "framework", "choice": "llama.cpp"}),
                          &json!({"schema": "radeonrun.options/v1", "stage": "model"}));
        assert_eq!(cur, json!({"kind": "deploy", "need": "本地跑个 30B", "stage": "model", "framework": "llama.cpp", "choices": {"framework": "llama.cpp"}}));
        let plan = json!({"schema": "radeonrun.plan/v1", "engine": "llamacpp", "model": "Qwen3-30B-A3B", "quantization": "Q4_K_M",
                          "steps": [{"id": "s1", "title": "下载"}, {"id": "s2", "title": "启动"}, {"id": "s3", "title": "验证"}]});
        let mut cur = advance(Some(cur), &json!({"action": "choose", "stage": "model", "choice": "Qwen3-30B-A3B"}), &plan);
        assert_eq!(cur["plan"], plan);
        assert!(cur.get("stage").is_none());
        assert_eq!((cur["framework"].as_str(), cur["model"].as_str(), cur["current_step"].as_str()), (Some("llamacpp"), Some("Qwen3-30B-A3B"), Some("s1")));
        set_step(&mut cur, "s1", "done");
        assert_eq!(cur["current_step"], "s2");
        let cur = advance(Some(cur), &json!({"action": "report_issue", "step_id": "s2", "error_text": "403"}),
                          &json!({"schema": "radeonrun.fix/v1", "fixes": []}));
        assert_eq!(cur["failed_step"], "s2");
        assert_eq!(cur["steps"], json!([{"id": "s1", "title": "下载", "status": "done"}, {"id": "s2", "title": "启动", "status": "failed"},
                                        {"id": "s3", "title": "验证", "status": "pending"}]));
        let ask = advance(None, &json!({"action": "ask", "question": "用哪个后端？"}),
                          &json!({"schema": "radeonrun.answer/v1", "answer": "Vulkan。"}));
        assert_eq!(ask, json!({"kind": "ask", "question": "用哪个后端？", "answer": "Vulkan。"}));
    }

    #[test]
    fn state_file_has_every_field() {
        let st = super::complete_state(json!({"hardware": {"gpus": [{"gfx": "gfx1151"}]}, "extra": 1, "situation": {"kind": "ask"}}));
        assert_eq!(st["extra"], 1);
        assert_eq!(st["hardware"]["gpus"][0]["gfx"], "gfx1151");
        assert!(st["hardware"]["gpus"][0].get("driver_version").is_some());
        assert_eq!(st["hardware"]["disk"], json!({"path": null, "total_gb": null, "free_gb": null}));
        assert_eq!(st["situation"]["kind"], "ask");
        assert_eq!(st["situation"]["steps"], json!([]));
        assert!(st.get("notes").is_some() && st["deployments"].is_array());
    }

    #[test]
    fn session_records_append_lock_and_branch() {
        // 放在 target 下（cargo clean 一起清掉），不在系统临时目录里越积越多
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-home").join(super::uuid4());
        std::env::set_var("RLH_HOME", &dir);
        assert_eq!(super::iso_utc(1_796_000_000), "2026-11-30T00:53:20Z");
        // 多个线程同时记步骤进度，一条都不丢
        super::update_entry("ctx-a", |e| { e["task_id"] = json!("t1"); e["current_state"] = json!({"kind": "deploy", "steps": []}); });
        let hs: Vec<_> = (0..8)
            .map(|i| std::thread::spawn(move || {
                super::update_entry("ctx-a", |e| {
                    super::set_step(&mut e["current_state"], &format!("s{i}"), "done");
                    super::push_log(e, super::log_entry("step", &format!("s{i}"), Some("done")));
                });
            }))
            .collect();
        for h in hs { h.join().unwrap(); }
        let e = super::session_entry("ctx-a").unwrap();
        assert_eq!(e["current_state"]["steps"].as_array().unwrap().len(), 8);
        assert_eq!(e["log"].as_array().unwrap().len(), 8);
        // 写坏的最后一行不影响读取
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).open(super::session_path("ctx-a")).unwrap().write_all(b"{\"half").unwrap();
        assert_eq!(super::session_entry("ctx-a").unwrap()["task_id"], "t1");
        // 回退：另开一段对话，任务号清空，日志记下回退
        let id = super::branch_session(&e, "rollback", "回到第 3 条消息之前");
        let b = super::session_entry(&id).unwrap();
        assert_eq!(b["task_id"], "");
        let last = b["log"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["action"], "rollback");
        assert_eq!(last["result"], format!("另开新对话 {id}"));
        assert_eq!(e["log"][0]["result"], "done");
        assert_eq!(b["current_state"]["steps"].as_array().unwrap().len(), 8);
        // 目录留着：同时跑的其他测试也写在 RLH_HOME 下（在 target/test-home 里）
    }

    #[test]
    fn redacts() {
        let s = super::redact("token=abc 10.1.2.3 sk-1234567890abcdef ok", 1000);
        assert!(!s.contains("abc") && !s.contains("10.1.2.3") && !s.contains("sk-1234567890abcdef") && s.contains("ok"));
        let id = super::uuid4();
        assert_eq!(id.len(), 36);
    }
}

#[cfg(test)]
mod device_login_tests {
    use super::{device_client_id, device_poll, DeviceDenied, DevicePoll};
    use serde_json::json;

    #[test]
    fn a_poll_reply_is_read_as_rfc_8628_says() {
        assert_eq!(device_poll(200, &json!({"access_token": "t", "token_type": "Bearer"})), DevicePoll::Token("t".into()));
        assert_eq!(device_poll(400, &json!({"error": "authorization_pending"})), DevicePoll::Pending);
        assert_eq!(device_poll(400, &json!({"error": "slow_down"})), DevicePoll::SlowDown);
        assert_eq!(device_poll(429, &json!({"error": "slow_down"})), DevicePoll::SlowDown);
        assert_eq!(device_poll(400, &json!({"error": "access_denied"})), DevicePoll::Denied);
        assert_eq!(device_poll(400, &json!({"error": "expired_token"})), DevicePoll::Expired);
        assert_eq!(device_poll(400, &json!({"error": "invalid_grant"})), DevicePoll::Failed("HTTP 400 invalid_grant".into()));
        assert_eq!(device_poll(502, &json!(null)), DevicePoll::Failed("HTTP 502".into()));
        assert!(matches!(device_poll(200, &json!({})), DevicePoll::Failed(_)));
    }

    #[test]
    fn the_client_id_has_no_spaces() {
        assert_eq!(device_client_id("Radeon Deploy Helper"), "Radeon-Deploy-Helper");
        assert_eq!(device_client_id("  "), "radeon-deploy-helper");
        assert_eq!(device_client_id("部署助手"), "radeon-deploy-helper");
    }

    #[test]
    fn a_refusal_can_be_told_apart_from_other_errors() {
        let refused: anyhow::Error = DeviceDenied.into();
        assert!(refused.downcast_ref::<DeviceDenied>().is_some());
        assert!(anyhow::anyhow!("设备授权超时").downcast_ref::<DeviceDenied>().is_none());
    }
}
