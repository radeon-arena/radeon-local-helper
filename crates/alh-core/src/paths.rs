use std::path::PathBuf;

/// 程序数据根目录：`ALH_HOME`，否则 `%LOCALAPPDATA%\AMDLocalLLMHelper`。
pub fn home() -> PathBuf {
    if let Ok(p) = std::env::var("ALH_HOME") {
        return PathBuf::from(p);
    }
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("AMDLocalLLMHelper")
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
