use std::path::PathBuf;

/// 程序数据根目录：`RLH_HOME`，否则 `%LOCALAPPDATA%\RadeonLocalHelper`。
///
/// 11-27 改名前的数据目录是 `%LOCALAPPDATA%\AMDLocalLLMHelper`：新目录不存在时，
/// 第一次调用把旧目录整体改名过来（同一磁盘内改名，不复制模型）。旧目录里还有
/// 正在运行的引擎（lemond、llama-server）时 Windows 不让改名，这时继续用旧目录，
/// 等服务停掉后下次启动再迁移，已部署的服务路径始终一致。
pub fn home() -> PathBuf {
    if let Ok(p) = std::env::var("RLH_HOME") {
        return PathBuf::from(p);
    }
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let new = base.join("RadeonLocalHelper");
    let old = base.join(LEGACY_DIR);
    if !new.exists() && old.exists() {
        static MIGRATE: std::sync::Once = std::sync::Once::new();
        MIGRATE.call_once(|| {
            if std::fs::rename(&old, &new).is_ok() {
                fix_moved_paths(&old, &new);
            }
        });
        if !new.exists() {
            return old;
        }
    }
    new
}

/// 改名前的数据目录名（安装包卸载、关窗口时也要认它）。
pub const LEGACY_DIR: &str = "AMDLocalLLMHelper";

/// 迁移后把记录里写死的旧绝对路径换成新路径（部署记录、Lemonade 配置）。
fn fix_moved_paths(old: &std::path::Path, new: &std::path::Path) {
    let (o, n) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
    // JSON 里反斜杠会被转义，两种写法都换
    let pairs = [
        (o.clone(), n.clone()),
        (o.replace('\\', "\\\\"), n.replace('\\', "\\\\")),
        (o.replace('\\', "/"), n.replace('\\', "/")),
    ];
    let mut files = vec![new.join("state.json"), new.join("settings.json")];
    if let Ok(rd) = std::fs::read_dir(new.join("lemonade")) {
        files.extend(rd.flatten().map(|e| e.path().join("config.json")));
    }
    for f in files {
        let Ok(s) = std::fs::read_to_string(&f) else { continue };
        let mut t = s.clone();
        for (a, b) in &pairs {
            t = t.replace(a.as_str(), b.as_str());
        }
        if t != s {
            let _ = std::fs::write(&f, t);
        }
    }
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
