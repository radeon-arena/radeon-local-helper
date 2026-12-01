use std::path::PathBuf;

/// 程序数据根目录：`RLH_HOME`，否则 Windows 为 `%LOCALAPPDATA%\RadeonLocalHelper`，
/// Linux 为 `$XDG_DATA_HOME/RadeonLocalHelper`（默认 `~/.local/share/RadeonLocalHelper`）。
pub fn home() -> PathBuf {
    if let Ok(p) = std::env::var("RLH_HOME") {
        return PathBuf::from(p);
    }
    let base = if cfg!(windows) {
        std::env::var("LOCALAPPDATA").map(PathBuf::from).ok()
    } else {
        std::env::var("XDG_DATA_HOME")
            .ok()
            .filter(|p| p.starts_with('/'))
            .map(PathBuf::from)
            .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".local").join("share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("RadeonLocalHelper")
}

/// 建好数据目录。Linux 上设为只有本人可访问（0700）：里面有本地服务的 token、对话和自带模型的 Key。
pub fn ensure_home() -> std::io::Result<PathBuf> {
    let h = home();
    std::fs::create_dir_all(&h)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&h, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(h)
}

/// 可执行文件名：Windows 加 `.exe`。
pub fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

pub fn cache_dir() -> PathBuf {
    home().join("cache")
}

pub fn lemonade_dir(version: &str) -> PathBuf {
    home().join("lemonade").join(version)
}

pub fn llamacpp_dir(version: &str, variant: &str) -> PathBuf {
    home().join("llamacpp").join(version).join(variant)
}

pub fn gguf_dir() -> PathBuf {
    home().join("models").join("gguf")
}

pub fn lemonade_models_dir() -> PathBuf {
    home().join("models").join("lemonade")
}

pub fn logs_dir() -> PathBuf {
    home().join("logs")
}

pub fn state_file() -> PathBuf {
    home().join("state.json")
}
