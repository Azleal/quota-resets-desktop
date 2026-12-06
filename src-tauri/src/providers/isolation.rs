use std::path::{Component, Path, PathBuf};

const FORBIDDEN_SYSTEM_PREFIXES: &[&str] = &[
    "/system",
    "/library",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/private/etc",
    "/var/db",
    "/var/root",
    "/private/var/db",
    "/private/var/root",
    "c:/windows",
    "c:/program files",
];

pub fn expand_tilde_str(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest.replace('\\', "/"));
        }
    } else if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(trimmed)
}

/// 校验用户配置的隔离目录路径，拒绝相对路径、`..` 穿越、空字节与敏感系统路径。
pub fn validate_profile_dir(raw: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
        return Err("Isolation directory contains invalid control characters".to_string());
    }
    let has_tilde = trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\");
    let expanded = expand_tilde_str(trimmed);
    if !has_tilde && !expanded.is_absolute() {
        return Err("Isolation directory must be an absolute path or start with ~/".to_string());
    }
    for comp in expanded.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Isolation directory cannot contain '..' segments".to_string());
        }
    }
    let normalized = expanded.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let is_win_drive_root = {
        let bytes = normalized.as_bytes();
        bytes.len() <= 3
            && bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || bytes[2] == b'/')
    };
    if normalized == "/" || is_win_drive_root {
        return Err("Isolation directory cannot be filesystem root".to_string());
    }
    for prefix in FORBIDDEN_SYSTEM_PREFIXES {
        if normalized == *prefix || normalized.starts_with(&format!("{prefix}/")) {
            return Err("Isolation directory cannot target system directories".to_string());
        }
    }
    Ok(Some(expanded))
}

/// 创建空白隔离沙盒工作目录（防止 CLI 读取当前项目代码或历史上下文消耗大量 Token）。
pub fn ensure_empty_sandbox_dir(base_sandbox_root: &Path, account_id: &str) -> Result<PathBuf, String> {
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let dir = base_sandbox_root.join(safe_id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create sandbox dir: {e}"))?;
    Ok(dir)
}

pub fn ensure_profile_dir_exists(raw: &str) -> Result<Option<PathBuf>, String> {
    let Some(expanded) = validate_profile_dir(raw)? else {
        return Ok(None);
    };
    std::fs::create_dir_all(&expanded)
        .map_err(|e| format!("create isolation profile dir '{}': {e}", expanded.display()))?;
    Ok(Some(expanded))
}
