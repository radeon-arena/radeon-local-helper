//! 下载源：方案里一律写 Hugging Face 地址。本机连不上 huggingface.co 时，先问用户改用
//! hf-mirror.com、魔搭（modelscope.cn）上同名仓库的同一文件，还是仍用原地址；按用户的选择改写命令。
//! 全部在本机完成，不上报。

use std::time::Duration;

const HF: &str = "huggingface.co";
const HF_MIRROR: &str = "hf-mirror.com";
const MODELSCOPE: &str = "modelscope.cn";

/// 本机能否直连这几个站点（TCP 443，各 4 秒，并行），结果缓存 10 分钟。
/// 方案命令（curl 等）直连不走系统代理，所以这里也按直连探测。
fn reachable() -> std::collections::HashMap<&'static str, bool> {
    use std::sync::{Mutex, OnceLock};
    type Cache = Option<(std::time::Instant, std::collections::HashMap<&'static str, bool>)>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((t, v)) = cache.lock().unwrap().as_ref() {
        if t.elapsed() < Duration::from_secs(600) {
            return v.clone();
        }
    }
    let handles: Vec<_> = [HF, HF_MIRROR, MODELSCOPE]
        .into_iter()
        .map(|h| {
            std::thread::spawn(move || {
                use std::net::ToSocketAddrs;
                let ok = (h, 443)
                    .to_socket_addrs()
                    .map(|addrs| addrs.take(2).any(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_secs(4)).is_ok()))
                    .unwrap_or(false);
                (h, ok)
            })
        })
        .collect();
    let v: std::collections::HashMap<_, _> = handles.into_iter().filter_map(|h| h.join().ok()).collect();
    *cache.lock().unwrap() = Some((std::time::Instant::now(), v.clone()));
    v
}

/// 命令里出现的 Hugging Face 地址（到空白或引号、括号等为止）。
fn hf_urls(run: &str) -> Vec<String> {
    let mut out = Vec::new();
    for scheme in ["https://", "http://"] {
        let pat = format!("{scheme}{HF}/");
        let mut rest = run;
        while let Some(i) = rest.find(&pat) {
            let tail = &rest[i..];
            let end = tail.find(|c: char| c.is_whitespace() || "'\"`()<>;|,".contains(c)).unwrap_or(tail.len());
            let url = tail[..end].to_string();
            if !out.contains(&url) {
                out.push(url);
            }
            rest = &tail[end..];
        }
    }
    out
}

/// `https://huggingface.co/<org>/<repo>/resolve/<rev>/<file>` → 魔搭同名仓库的同一文件。
fn modelscope_url(hf: &str) -> Option<String> {
    let path = hf.split_once(&format!("{HF}/"))?.1;
    let path = path.split(['?', '#']).next()?;
    let mut it = path.splitn(5, '/');
    let (org, repo, kind, _rev, file) = (it.next()?, it.next()?, it.next()?, it.next()?, it.next()?);
    if kind != "resolve" || org.is_empty() || repo.is_empty() || file.is_empty() {
        return None;
    }
    Some(format!("https://{MODELSCOPE}/models/{org}/{repo}/resolve/master/{file}"))
}

async fn exists(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(15)).build() else { return false };
    matches!(client.head(url).send().await, Ok(r) if r.status().is_success())
}

/// 用户选的下载源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    HuggingFace,
    HfMirror,
    ModelScope,
}

impl Source {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "huggingface" | "huggingface.co" | "hf" => Some(Self::HuggingFace),
            "hf-mirror" | "hf-mirror.com" => Some(Self::HfMirror),
            "modelscope" | "modelscope.cn" => Some(Self::ModelScope),
            _ => None,
        }
    }
}

/// 命令要从 Hugging Face 下载而本机连不上 huggingface.co 时，返回三个站点各自能否连通，
/// 由调用方请用户选下载源；其他情况返回 None（照原样执行，不用问）。
pub async fn blocked(run: &str) -> Option<Vec<(&'static str, bool)>> {
    if !run.contains(HF) {
        return None;
    }
    let ok = tokio::task::spawn_blocking(reachable).await.unwrap_or_default();
    if ok.get(HF).copied().unwrap_or(true) {
        return None;
    }
    Some([HF, HF_MIRROR, MODELSCOPE].into_iter().map(|h| (h, ok.get(h).copied().unwrap_or(false))).collect())
}

/// 改写后的命令，以及要额外设置的环境变量和给用户看的说明。
pub struct Rewritten {
    pub run: String,
    pub env: Vec<(&'static str, String)>,
    pub note: Option<String>,
}

/// 按用户选的下载源改写命令；选 Hugging Face 或命令里没有 Hugging Face 地址时原样返回。
pub async fn rewrite_downloads(run: &str, source: Source) -> Rewritten {
    let same = || Rewritten { run: run.to_string(), env: vec![], note: None };
    if !run.contains(HF) || source == Source::HuggingFace {
        return same();
    }
    if source == Source::HfMirror {
        return Rewritten {
            run: run.replace(&format!("://{HF}/"), &format!("://{HF_MIRROR}/")),
            // huggingface-cli / hf download 等工具认这个变量
            env: vec![("HF_ENDPOINT", format!("https://{HF_MIRROR}"))],
            note: Some(format!("按您的选择，改用 {HF_MIRROR} 下载")),
        };
    }
    {
        let mut out = run.to_string();
        let mut moved = 0;
        for url in hf_urls(run) {
            if let Some(ms) = modelscope_url(&url) {
                if exists(&ms).await {
                    out = out.replace(&url, &ms);
                    moved += 1;
                }
            }
        }
        if moved > 0 {
            return Rewritten { run: out, env: vec![], note: Some(format!("按您的选择，改用魔搭（{MODELSCOPE}）下载")) };
        }
        Rewritten { note: Some(format!("魔搭上没找到同名文件，按原地址执行")), ..same() }
    }
}

/// 把 Windows 的代理设置（`ProxyServer` 的值）转成 curl、pip、git 认的代理地址。
/// 形如 `127.0.0.1:7890`，或按协议分开的 `http=127.0.0.1:7890;https=…;socks=…`。
pub fn parse_proxy_server(v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    if !v.contains('=') {
        return Some(if v.contains("://") { v.to_string() } else { format!("http://{v}") });
    }
    let parts: Vec<(String, String)> = v
        .split(';')
        .filter_map(|p| p.split_once('='))
        .map(|(k, x)| (k.trim().to_ascii_lowercase(), x.trim().to_string()))
        .filter(|(_, x)| !x.is_empty())
        .collect();
    let get = |k: &str| parts.iter().find(|(n, _)| n == k).map(|(_, x)| x.clone());
    if let Some(x) = get("https").or_else(|| get("http")) {
        return Some(if x.contains("://") { x } else { format!("http://{x}") });
    }
    get("socks").map(|x| format!("socks5h://{}", x.trim_start_matches("socks://")))
}

/// 当前用户在 Windows 里开着的系统代理（设置 → 网络 → 代理，Clash、v2rayN 的“系统代理”也写在这里）。
#[cfg(windows)]
pub fn system_proxy() -> Option<String> {
    let out = crate::proc::run_capture("reg.exe", &["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings"]).ok()?;
    let val = |name: &str| {
        out.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            (it.next()? == name).then(|| it.skip(1).collect::<Vec<_>>().join(" "))
        })
    };
    let on = val("ProxyEnable").map(|x| x.trim() == "0x1").unwrap_or(false);
    if !on {
        return None;
    }
    parse_proxy_server(&val("ProxyServer")?)
}

#[cfg(not(windows))]
pub fn system_proxy() -> Option<String> {
    None
}

/// 执行步骤时加的代理环境变量：本程序自己的环境里已经设了代理就不动；否则用系统代理。
pub fn proxy_env() -> Vec<(&'static str, String)> {
    let set = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"].iter().any(|k| std::env::var(k).map(|v| !v.trim().is_empty()).unwrap_or(false));
    if set {
        return vec![];
    }
    let Some(p) = system_proxy() else { return vec![] };
    let no = "localhost,127.0.0.1,::1".to_string();
    vec![
        ("HTTP_PROXY", p.clone()),
        ("HTTPS_PROXY", p.clone()),
        ("http_proxy", p.clone()),
        ("https_proxy", p),
        ("NO_PROXY", no.clone()),
        ("no_proxy", no),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn proxy_values() {
        assert_eq!(super::parse_proxy_server("127.0.0.1:7890").as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(super::parse_proxy_server("http=127.0.0.1:1;https=127.0.0.1:2").as_deref(), Some("http://127.0.0.1:2"));
        assert_eq!(super::parse_proxy_server("socks=127.0.0.1:1080").as_deref(), Some("socks5h://127.0.0.1:1080"));
        assert_eq!(super::parse_proxy_server(" "), None);
    }

    use super::*;

    #[test]
    fn finds_urls_and_maps_to_modelscope() {
        let run = "curl.exe -L --fail -o C:\\m\\a.gguf \"https://huggingface.co/unsloth/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf?download=true\"; echo https://huggingface.co/x";
        let urls = hf_urls(run);
        assert_eq!(urls.len(), 2);
        assert_eq!(
            modelscope_url(&urls[0]).as_deref(),
            Some("https://modelscope.cn/models/unsloth/Qwen3-8B-GGUF/resolve/master/Qwen3-8B-Q4_K_M.gguf")
        );
        assert_eq!(modelscope_url(&urls[1]), None);
        assert_eq!(
            modelscope_url("https://huggingface.co/ggml-org/m/resolve/abc123/sub/dir/f.gguf").as_deref(),
            Some("https://modelscope.cn/models/ggml-org/m/resolve/master/sub/dir/f.gguf")
        );
    }

    #[tokio::test]
    async fn leaves_commands_without_hf_alone() {
        let r = rewrite_downloads("echo hi", Source::HfMirror).await;
        assert_eq!(r.run, "echo hi");
        assert!(r.env.is_empty() && r.note.is_none());
        assert!(blocked("echo hi").await.is_none());
    }

    #[tokio::test]
    async fn rewrites_only_to_the_chosen_source() {
        let cmd = "curl -L -o m.gguf https://huggingface.co/o/r/resolve/main/m.gguf";
        let kept = rewrite_downloads(cmd, Source::HuggingFace).await;
        assert_eq!(kept.run, cmd);
        assert!(kept.note.is_none());
        let mirror = rewrite_downloads(cmd, Source::HfMirror).await;
        assert_eq!(mirror.run, "curl -L -o m.gguf https://hf-mirror.com/o/r/resolve/main/m.gguf");
        assert_eq!(mirror.env, vec![("HF_ENDPOINT", "https://hf-mirror.com".to_string())]);
        assert_eq!(Source::parse("modelscope"), Some(Source::ModelScope));
        assert_eq!(Source::parse("other"), None);
    }
}
