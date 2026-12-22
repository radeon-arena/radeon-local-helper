//! 在线模型：Radeon Arena 的 OpenAI 兼容端点（`/api/llm/v1`，由合作方 AMD RadeonCloud 提供）。
//!
//! 用户用 GitHub 登录 Radeon Arena 后即可调用，凭据就是登录得到的 Arena 设备 token，
//! 不打印、不写日志。用途：部署排障。
//!
//! 有哪些模型由 Radeon Arena 维护（`GET {base_url}/models`），本程序不写死模型名：列表的第一个是它的
//! 默认模型，用户可以在设置里改选列表里的另一个（见 [`pick`]）。

use crate::plan::CloudSpec;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const ENV_KEY: &str = "RLH_RC_KEY";

/// 列表读到后这么久之内不重读。Radeon Arena 改了列表，最迟这么久之后生效；请求被告知模型已不在列表里时
/// 会立刻重读（见 `local_agent::complete`）。
pub const MODELS_FRESH: Duration = Duration::from_secs(600);

/// 上次读到的列表和读到的时刻，按服务地址记；只在内存里，程序重启后重读。
fn listed() -> std::sync::MutexGuard<'static, HashMap<String, (Vec<String>, Instant)>> {
    static LISTED: OnceLock<Mutex<HashMap<String, (Vec<String>, Instant)>>> = OnceLock::new();
    LISTED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    /// 开发调试：环境变量直接给网关 Key
    Env,
    /// Radeon Arena 登录凭据（用户用 GitHub 登录后得到）
    Arena,
}

/// 在线模型的调用凭据：默认就是 Radeon Arena 的登录凭据（Arena 代理到合作方 AMD RadeonCloud，
/// 用户不再单独申请 Key）；`RLH_RC_KEY` 仅供开发调试直连网关。
pub fn load_key() -> Option<(String, KeySource)> {
    if let Ok(k) = std::env::var(ENV_KEY) {
        let k = k.trim().to_string();
        if !k.is_empty() {
            return Some((k, KeySource::Env));
        }
    }
    crate::arena::token().map(|t| (t, KeySource::Arena))
}

fn client(base_url: &str, timeout: Duration) -> Result<reqwest::Client> {
    let b = reqwest::Client::builder()
        .user_agent(concat!("RadeonLocalHelper/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout);
    // 本机地址（开发、测试）不走系统代理
    let local = base_url.contains("://127.0.0.1") || base_url.contains("://localhost") || base_url.contains("://[::1]");
    Ok(if local { b.no_proxy() } else { b }.build()?)
}

/// 用 key 列在线模型，顺便验证 key 是否可用。每次都联网，不记结果；一般用 [`models`]。
pub async fn list_models(spec: &CloudSpec, key: &str) -> Result<Vec<String>> {
    fetch_models(&spec.base_url, &spec.name, key).await
}

async fn fetch_models(base_url: &str, name: &str, key: &str) -> Result<Vec<String>> {
    let r = client(base_url, Duration::from_secs(20))?
        .get(format!("{base_url}/models"))
        .bearer_auth(key)
        .send()
        .await
        .with_context(|| format!("连不上 {name}"))?;
    let status = r.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!("{name} 拒绝访问（HTTP {status}），请重新登录（rlh login）");
    }
    if !status.is_success() {
        bail!("{name} 返回 HTTP {status}");
    }
    let v: serde_json::Value = r.json().await?;
    Ok(v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(str::to_string)).collect())
        .unwrap_or_default())
}

/// 上次从 Radeon Arena 读到的在线模型列表（不联网）；还没读到过是 `None`。
pub fn known_models(base_url: &str) -> Option<Vec<String>> {
    listed().get(base_url).map(|(models, _)| models.clone())
}

/// 在线模型列表，由 Radeon Arena 维护：顺序是它给的顺序，第一个是它的默认模型。
/// `max_age` 之内读到过就用上次的，否则联网读一次并记下；`Duration::ZERO` 表示一定重读。
/// 读不到（或读到空列表）返回错误，上次记下的列表不动。
pub async fn models(spec: &CloudSpec, key: &str, max_age: Duration) -> Result<Vec<String>> {
    models_at(&spec.base_url, &spec.name, key, max_age).await
}

pub(crate) async fn models_at(base_url: &str, name: &str, key: &str, max_age: Duration) -> Result<Vec<String>> {
    let recent = listed().get(base_url).filter(|(_, at)| at.elapsed() < max_age).map(|(models, _)| models.clone());
    if let Some(models) = recent {
        return Ok(models);
    }
    let models = fetch_models(base_url, name, key).await?;
    if models.is_empty() {
        bail!("{name} 没有给出可用的在线模型");
    }
    listed().insert(base_url.to_string(), (models.clone(), Instant::now()));
    Ok(models)
}

/// 该用哪个在线模型。`models` 是 Radeon Arena 的列表，`choice` 是用户在设置里选的（没选过为空）：
/// 选过且还在列表里就用它，否则用列表的第一个（Radeon Arena 的默认）。
/// 列表还没读到（`None`）时用选过的那个；也没选过就返回空串，请求里不带模型名，由 Radeon Arena 决定。
pub fn pick(models: Option<&[String]>, choice: &str) -> String {
    let choice = choice.trim();
    match models {
        Some(list) if !list.is_empty() => list.iter().find(|m| m.as_str() == choice).unwrap_or(&list[0]).clone(),
        _ => choice.to_string(),
    }
}

/// 现在该用的在线模型名（见 [`pick`]）：列表十分钟内读过就不重读，读不到也不算失败。
pub async fn model_in_use(spec: &CloudSpec, key: &str, choice: &str) -> String {
    pick(models(spec, key, MODELS_FRESH).await.ok().as_deref(), choice)
}

/// 调一次在线模型（非流式），返回回复正文。`model` 为空时不带模型名，由 Radeon Arena 用它的默认模型。
pub async fn chat(spec: &CloudSpec, key: &str, model: &str, messages: serde_json::Value, max_tokens: u32) -> Result<String> {
    let mut body = serde_json::json!({
        "messages": messages,
        "max_tokens": max_tokens,
        "temperature": 0.2,
        "stream": false
    });
    if !model.is_empty() {
        body["model"] = serde_json::json!(model);
    }
    let r = client(&spec.base_url, Duration::from_secs(180))?
        .post(format!("{}/chat/completions", spec.base_url))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .with_context(|| format!("连不上 {}", spec.name))?;
    let status = r.status();
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    if !status.is_success() {
        bail!("{} 返回 HTTP {status}：{}", spec.name, v["error"]["message"].as_str().unwrap_or(""));
    }
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        bail!("{} 返回为空", spec.name);
    }
    Ok(text)
}

/// 测试用：本机上的一个最小 HTTP 服务，按顺序对每个请求回下一条预设的回复，并记下收到的请求。
#[cfg(test)]
pub(crate) mod fake {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub struct Fake {
        /// 形如 `http://127.0.0.1:<端口>/v1`
        pub base_url: String,
        /// 每个请求的请求行（如 `GET /v1/models HTTP/1.1`）和请求体
        pub seen: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl Fake {
        pub fn lines(&self) -> Vec<String> {
            self.seen.lock().unwrap().iter().map(|(line, _)| line.clone()).collect()
        }

        pub fn body(&self, i: usize) -> serde_json::Value {
            serde_json::from_str(&self.seen.lock().unwrap()[i].1).unwrap_or_default()
        }
    }

    /// `replies`：依次回复的（状态码，JSON 正文）。回完最后一条后不再接受连接。
    pub fn serve(replies: Vec<(u16, String)>) -> Fake {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base_url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((mut s, _)) = listener.accept() else { return };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // 读到请求头结束，再按 Content-Length 读完请求体
                let (head_end, length) = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break (buf.len(), 0);
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                        break (i + 4, length);
                    }
                };
                while buf.len() < head_end + length {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                let line = text.lines().next().unwrap_or_default().to_string();
                log.lock().unwrap().push((line, text.get(head_end..).unwrap_or_default().to_string()));
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Fake { base_url, seen }
    }

    /// `/models` 的回复正文。
    pub fn list(ids: &[&str]) -> String {
        serde_json::json!({"object": "list", "data": ids.iter().map(|id| serde_json::json!({"id": id, "object": "model"})).collect::<Vec<_>>()}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{list, serve};
    use super::*;

    fn names(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_model_follows_the_list_of_radeon_arena() {
        let listed = names(&["first", "second"]);
        // 没选过：列表的第一个，即 Radeon Arena 的默认模型
        assert_eq!(pick(Some(&listed), ""), "first");
        // 选过且还在列表里：用选的
        assert_eq!(pick(Some(&listed), " second "), "second");
        // 选的已不在列表里：回到默认模型
        assert_eq!(pick(Some(&listed), "gone"), "first");
        // 列表还没读到：用选的；也没选过就不点名，由 Radeon Arena 决定
        assert_eq!(pick(None, "second"), "second");
        assert_eq!(pick(None, ""), "");
        assert_eq!(pick(Some(&[]), "second"), "second");
    }

    #[tokio::test]
    async fn the_list_is_read_again_only_when_it_is_stale() {
        let web = serve(vec![(200, list(&["a", "b"])), (200, list(&["c"]))]);
        assert_eq!(known_models(&web.base_url), None);
        assert_eq!(models_at(&web.base_url, "test", "key", MODELS_FRESH).await.unwrap(), names(&["a", "b"]));
        // 十分钟内再要：不联网
        assert_eq!(models_at(&web.base_url, "test", "key", MODELS_FRESH).await.unwrap(), names(&["a", "b"]));
        assert_eq!(web.lines(), vec!["GET /v1/models HTTP/1.1"]);
        assert_eq!(known_models(&web.base_url), Some(names(&["a", "b"])));
        // 一定重读：拿到网站上的新列表
        assert_eq!(models_at(&web.base_url, "test", "key", Duration::ZERO).await.unwrap(), names(&["c"]));
        assert_eq!(web.lines().len(), 2);
        assert_eq!(known_models(&web.base_url), Some(names(&["c"])));
    }

    #[tokio::test]
    async fn a_failed_or_empty_reading_keeps_the_last_list() {
        let web = serve(vec![(200, list(&["a"])), (500, "{}".into()), (200, list(&[])), (401, "{}".into())]);
        assert_eq!(models_at(&web.base_url, "test", "key", Duration::ZERO).await.unwrap(), names(&["a"]));
        assert!(models_at(&web.base_url, "test", "key", Duration::ZERO).await.is_err());
        assert!(models_at(&web.base_url, "test", "key", Duration::ZERO).await.is_err());
        let denied = models_at(&web.base_url, "test", "key", Duration::ZERO).await.unwrap_err().to_string();
        assert!(denied.contains("重新登录"), "{denied}");
        assert_eq!(web.lines().len(), 4);
        assert_eq!(known_models(&web.base_url), Some(names(&["a"])));
    }
}
