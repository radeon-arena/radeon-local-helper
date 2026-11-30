//! 下载源自动切换：方案里的 Hugging Face 地址连不上时，执行前改用 hf-mirror.com，
//! 再不行改用魔搭（modelscope.cn）上同名仓库的同一文件。全部在本机完成，不上报。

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

/// 改写后的命令，以及要额外设置的环境变量和给用户看的说明。命令里没有 Hugging Face 地址、
/// 或 huggingface.co 本身连得上时原样返回。
pub struct Rewritten {
    pub run: String,
    pub env: Vec<(&'static str, String)>,
    pub note: Option<String>,
}

pub async fn rewrite_downloads(run: &str) -> Rewritten {
    let same = || Rewritten { run: run.to_string(), env: vec![], note: None };
    if !run.contains(HF) {
        return same();
    }
    let ok = tokio::task::spawn_blocking(reachable).await.unwrap_or_default();
    if ok.get(HF).copied().unwrap_or(true) {
        return same();
    }
    if ok.get(HF_MIRROR).copied().unwrap_or(false) {
        return Rewritten {
            run: run.replace(&format!("://{HF}/"), &format!("://{HF_MIRROR}/")),
            // huggingface-cli / hf download 等工具认这个变量
            env: vec![("HF_ENDPOINT", format!("https://{HF_MIRROR}"))],
            note: Some(format!("连不上 {HF}，改用 {HF_MIRROR} 下载")),
        };
    }
    if ok.get(MODELSCOPE).copied().unwrap_or(false) {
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
            return Rewritten { run: out, env: vec![], note: Some(format!("连不上 {HF} 和 {HF_MIRROR}，改用魔搭（{MODELSCOPE}）下载")) };
        }
        return Rewritten { note: Some(format!("连不上 {HF} 和 {HF_MIRROR}，魔搭上也没找到同名文件，按原地址执行")), ..same() };
    }
    Rewritten { note: Some(format!("连不上 {HF}、{HF_MIRROR} 和 {MODELSCOPE}，按原地址执行")), ..same() }
}

#[cfg(test)]
mod tests {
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
        let r = rewrite_downloads("echo hi").await;
        assert_eq!(r.run, "echo hi");
        assert!(r.env.is_empty() && r.note.is_none());
    }
}
