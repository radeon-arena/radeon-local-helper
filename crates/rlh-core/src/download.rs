//! 下载（支持断点续传）、sha256 校验、zip 解压。

use crate::{Event, Reporter};
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("RadeonLocalHelper/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()?)
}

fn norm_sha(s: &str) -> String {
    s.trim().trim_start_matches("sha256:").to_ascii_lowercase()
}

pub async fn sha256_file(p: &Path) -> Result<String> {
    let mut f = tokio::fs::File::open(p).await?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// 下载到 dest 并校验 sha256。dest 已存在且校验通过则跳过；`.part` 存在则续传。
pub async fn fetch_verified(
    url: &str,
    sha256: &str,
    dest: &Path,
    what: &str,
    rep: &Reporter,
) -> Result<PathBuf> {
    let want = norm_sha(sha256);
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    if dest.exists() {
        if sha256_file(dest).await? == want {
            rep(Event::Log(format!("{what} 已存在且校验通过，跳过下载")));
            return Ok(dest.to_path_buf());
        }
        tokio::fs::remove_file(dest).await?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));

    let client = http_client()?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        match fetch_once(&client, url, &part, what, rep).await {
            Ok(()) => break,
            Err(e) if attempt < 5 => {
                rep(Event::Log(format!("{what} 下载中断（第 {attempt} 次）：{e:#}，2 秒后续传")));
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e.context(format!("{what} 下载失败：{url}"))),
        }
    }
    let got = sha256_file(&part).await?;
    if got != want {
        let _ = tokio::fs::remove_file(&part).await;
        bail!("{what} 校验失败：期望 {want}，实际 {got}");
    }
    tokio::fs::rename(&part, dest).await?;
    rep(Event::Log(format!("{what} 下载完成，sha256 校验通过")));
    Ok(dest.to_path_buf())
}

async fn fetch_once(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    what: &str,
    rep: &Reporter,
) -> Result<()> {
    let have = tokio::fs::metadata(part).await.map(|m| m.len()).unwrap_or(0);
    let mut req = client.get(url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let resp = req.send().await?;
    let status = resp.status();
    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if !status.is_success() {
        bail!("HTTP {status}");
    }
    let start = if resumed { have } else { 0 };
    let total = resp.content_length().map(|l| l + start).unwrap_or(0);
    let mut f = if resumed {
        tokio::fs::OpenOptions::new().append(true).open(part).await?
    } else {
        tokio::fs::File::create(part).await?
    };
    let mut done = start;
    let mut last = std::time::Instant::now();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        f.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if last.elapsed().as_millis() > 300 {
            rep(Event::Progress { what: what.to_string(), done, total });
            last = std::time::Instant::now();
        }
    }
    f.flush().await?;
    rep(Event::Progress { what: what.to_string(), done, total });
    if total > 0 && done != total {
        bail!("长度不符：{done}/{total}");
    }
    Ok(())
}

/// 解压 zip 到 dest；若压缩包只有一个顶层目录则去掉这一层。
pub fn extract_zip(zip_path: &Path, dest: &Path) -> Result<()> {
    let f = std::fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f).context("不是有效的 zip")?;
    let names: Vec<PathBuf> = (0..z.len())
        .filter_map(|i| z.by_index(i).ok().and_then(|e| e.enclosed_name()))
        .collect();
    let first: Option<std::ffi::OsString> = names
        .first()
        .and_then(|p| p.components().next())
        .map(|c| c.as_os_str().to_owned());
    let strip = match &first {
        Some(top) => names.iter().all(|p| {
            p.components().next().map(|c| c.as_os_str() == top.as_os_str()).unwrap_or(false)
                && p.components().count() >= 1
        }) && names.iter().any(|p| p.components().count() > 1),
        None => false,
    };
    std::fs::create_dir_all(dest)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(rel) = e.enclosed_name() else { bail!("压缩包含非法路径") };
        let rel: PathBuf = if strip { rel.components().skip(1).collect() } else { rel };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut w = std::fs::File::create(&out)?;
            std::io::copy(&mut e, &mut w)?;
        }
    }
    Ok(())
}
