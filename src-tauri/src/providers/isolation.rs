use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Component, Path, PathBuf};

use crate::models::{AccountProfile, ProviderId};

/// 启动任何子进程或 PTY 前必须清理的宿主环境变量（含 shell 残留、ORCA 注入变量与 API Key 覆盖项），
/// 防止多账号并行或探测时串用到宿主默认会话/凭据。
pub const LEAKY_HOST_AGENT_ENVS: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CODEX_HOME",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_ORGANIZATION",
    "CODEX_API_KEY",
    "ANTIGRAVITY_APP_DATA_DIR",
    "ANTIGRAVITY_GEMINI_DIR",
    "ANTIGRAVITY_CONVERSATION_ID",
    "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "ORCA_CLAUDE_INJECTED_CONFIG_DIR",
    "ORCA_CLAUDE_USER_CONFIG_DIR",
    "ORCA_CODEX_HOME",
];

const FORBIDDEN_SYSTEM_PREFIXES: &[&str] = &[
    "/system",
    "/library",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/root",
    "/proc",
    "/sys",
    "/dev",
    "/private/etc",
    "/var/db",
    "/var/root",
    "/private/var/db",
    "/private/var/root",
    "c:/windows",
    "c:/program files",
    "c:/program files (x86)",
    "c:/programdata",
];

pub fn normalize_isolation_cmp(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

pub fn expand_tilde_str(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        let home = dirs::home_dir()
            .ok_or_else(|| "Cannot resolve home directory for '~/...' path".to_string())?;
        return Ok(home.join(rest.replace('\\', "/")));
    } else if trimmed == "~" {
        let home = dirs::home_dir()
            .ok_or_else(|| "Cannot resolve home directory for '~'".to_string())?;
        return Ok(home);
    }
    Ok(PathBuf::from(trimmed))
}

fn lexical_normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn normalize_for_path_check(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let stripped = raw
        .strip_prefix("//?/")
        .or_else(|| raw.strip_prefix("//./"))
        .unwrap_or(&raw);
    let collapsed: String = stripped
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/");
    let prefix = if stripped.starts_with('/') { "/" } else { "" };
    if collapsed.is_empty() && prefix == "/" {
        "/".to_string()
    } else {
        format!("{prefix}{collapsed}").to_ascii_lowercase()
    }
}

fn check_forbidden_normalized_path(normalized: &str, check_exact_target: bool) -> Result<(), String> {
    let is_win_drive_root = {
        let bytes = normalized.as_bytes();
        bytes.len() <= 3
            && bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || bytes[2] == b'/')
    };
    if normalized == "/" || is_win_drive_root {
        if check_exact_target {
            return Err("Isolation directory cannot be filesystem root".to_string());
        }
        return Ok(());
    }
    if check_exact_target && matches!(normalized, "/var" | "/private/var" | "/tmp" | "/private/tmp") {
        return Err("Isolation directory cannot target system temp/var root".to_string());
    }
    for prefix in FORBIDDEN_SYSTEM_PREFIXES {
        if normalized == *prefix || normalized.starts_with(&format!("{prefix}/")) {
            return Err("Isolation directory cannot target system directories".to_string());
        }
    }
    if let Some(home) = dirs::home_dir() {
        let norm_home = normalize_for_path_check(&home);
        if check_exact_target && normalized == norm_home {
            return Err("Isolation directory cannot be the user home directory".to_string());
        }
        for sub in [
            ".claude",
            ".codex",
            ".gemini",
            ".config",
            ".local/share",
            ".ssh",
            ".gnupg",
            ".aws",
            "library/keychains",
        ] {
            let host_cli_dir = format!("{norm_home}/{sub}");
            if normalized == host_cli_dir || normalized.starts_with(&format!("{host_cli_dir}/")) {
                return Err(
                    "Isolation directory cannot reuse host global CLI configuration directories"
                        .to_string(),
                );
            }
        }
    }
    Ok(())
}

/// 校验用户配置的隔离目录路径，拒绝相对路径、`..` 穿越、软链穿越、宿主默认配置目录与敏感系统路径。
pub fn validate_profile_dir(raw: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
        return Err("Isolation directory contains invalid control characters".to_string());
    }
    let expanded = lexical_normalize_path(&expand_tilde_str(trimmed)?);
    if !expanded.is_absolute() {
        return Err("Isolation directory must be an absolute path or start with ~/".to_string());
    }
    for comp in expanded.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Isolation directory cannot contain '..' segments".to_string());
        }
    }
    let normalized = normalize_for_path_check(&expanded);
    check_forbidden_normalized_path(&normalized, true)?;

    let mut prefix = PathBuf::new();
    for comp in expanded.components() {
        prefix.push(comp.as_os_str());
        let is_os_root_alias = prefix == Path::new("/var") || prefix == Path::new("/tmp");
        if !is_os_root_alias {
            if let Ok(meta) = std::fs::symlink_metadata(&prefix) {
                if meta.file_type().is_symlink() {
                    return Err("Isolation directory path cannot traverse symbolic links".to_string());
                }
            }
        }
    }
    let mut probe_anc = Some(expanded.as_path());
    while let Some(anc) = probe_anc {
        if anc.exists() {
            let canon = std::fs::canonicalize(anc)
                .map_err(|e| format!("canonicalize isolation ancestor: {e}"))?;
            check_forbidden_normalized_path(&normalize_for_path_check(&canon), anc == expanded.as_path())?;
            break;
        }
        probe_anc = anc.parent();
    }

    let cleaned_str = expanded
        .to_string_lossy()
        .trim_end_matches(['/', '\\'])
        .to_string();
    Ok(Some(PathBuf::from(if cleaned_str.is_empty() {
        expanded.to_string_lossy().into_owned()
    } else {
        cleaned_str
    })))
}

#[cfg(unix)]
fn entropy_seed_bytes() -> [u8; 8] {
    let mut bytes = [0_u8; 8];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut file, &mut bytes);
    }
    bytes
}

#[cfg(not(unix))]
fn entropy_seed_bytes() -> [u8; 8] {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos.to_le_bytes()
}

pub fn generate_random_dir_token() -> String {
    let bytes = entropy_seed_bytes();
    let mut h1 = RandomState::new().build_hasher();
    h1.write(&bytes);
    let a = h1.finish();
    let b = RandomState::new().build_hasher().finish();
    format!("{:08x}{:04x}", (a >> 32) as u32, (b & 0xffff) as u16)
}

/// 为每个账号分配（或确定性复用）独立的随机凭据隔离目录与空沙盒工作区目录，杜绝留空回落系统全局 `$HOME`。
pub fn ensure_account_isolation_paths(
    app_data_root: &Path,
    sandbox_root: &Path,
    provider: ProviderId,
    existing_iso: Option<&str>,
    existing_ws: Option<&str>,
    requested_iso: &str,
    requested_ws: Option<&str>,
) -> Result<(String, Option<String>), String> {
    if provider == ProviderId::Grok {
        return Ok((String::new(), None));
    }

    let pick_existing = |raw: Option<&str>| -> Result<Option<PathBuf>, String> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => ensure_profile_dir_exists(s),
            None => Ok(None),
        }
    };

    let iso_path = if let Some(p) = pick_existing(Some(requested_iso))? {
        p
    } else if let Some(p) = pick_existing(existing_iso)? {
        p
    } else {
        let dir = app_data_root
            .join("profiles")
            .join(format!("{}-{}", provider.as_str(), generate_random_dir_token()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("create isolation profile dir '{}': {e}", dir.display()))?;
        apply_private_dir_permissions(&dir)?;
        dir
    };

    let ws_path = if let Some(p) = pick_existing(existing_ws)? {
        p
    } else if let Some(p) = pick_existing(requested_ws)? {
        p
    } else {
        let dir = sandbox_root.join(format!("{}-{}", provider.as_str(), generate_random_dir_token()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("create workspace sandbox dir '{}': {e}", dir.display()))?;
        apply_private_dir_permissions(&dir)?;
        dir
    };

    Ok((
        iso_path.to_string_lossy().into_owned(),
        Some(ws_path.to_string_lossy().into_owned()),
    ))
}

/// 解析账号的空白工作区沙盒目录：优先确定性复用已分配并落库的 `workspace_dir`，否则兜底落入 `sandbox_root/<account_id>`。
pub fn resolve_account_sandbox_dir(
    base_sandbox_root: &Path,
    account: &AccountProfile,
) -> Result<PathBuf, String> {
    if let Some(ws) = account.workspace_dir.as_deref() {
        if let Some(dir) = ensure_profile_dir_exists(ws)? {
            return Ok(dir);
        }
    }
    ensure_empty_sandbox_dir(base_sandbox_root, &account.id)
}

/// 仅删除明确位于应用数据内部 `profiles/` 或 `sandbox/` 下的隔离目录，绝不误删外部目录。
pub fn cleanup_internal_account_dirs(
    app_data_root: &Path,
    sandbox_root: &Path,
    isolation_dir: &str,
    workspace_dir: Option<&str>,
) {
    let profiles_root = app_data_root.join("profiles");
    for (base, raw) in [
        (&profiles_root, Some(isolation_dir)),
        (&sandbox_root.to_path_buf(), workspace_dir),
    ] {
        let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let path = PathBuf::from(candidate);
        if path
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            continue;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                continue;
            }
        } else {
            continue;
        }
        if let (Ok(canon_base), Ok(canon_target)) = (std::fs::canonicalize(base), std::fs::canonicalize(&path)) {
            if canon_target.starts_with(&canon_base) && canon_target != canon_base {
                let _ = std::fs::remove_dir_all(canon_target);
            }
        }
    }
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

fn apply_private_dir_permissions(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("set 0700 permissions on '{}': {e}", dir.display()))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub fn ensure_profile_dir_exists(raw: &str) -> Result<Option<PathBuf>, String> {
    let Some(expanded) = validate_profile_dir(raw)? else {
        return Ok(None);
    };
    std::fs::create_dir_all(&expanded)
        .map_err(|e| format!("create isolation profile dir '{}': {e}", expanded.display()))?;
    apply_private_dir_permissions(&expanded)?;
    Ok(Some(expanded))
}
