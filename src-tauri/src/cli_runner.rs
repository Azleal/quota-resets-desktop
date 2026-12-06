use std::path::{Path, PathBuf};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::providers::isolation::LEAKY_HOST_AGENT_ENVS;
use crate::providers::CliInvocation;

/// 跨平台解析 CLI 可执行文件路径，弥补 macOS Finder `.app` 最小化 PATH 与 Windows `.cmd` 垫片差异。
pub fn resolve_cli_program(program: &str) -> PathBuf {
    let direct = Path::new(program);
    if direct.components().count() > 1 || direct.is_absolute() {
        return direct.to_path_buf();
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }

    #[cfg(not(windows))]
    {
        search_dirs.push(PathBuf::from("/opt/homebrew/bin"));
        search_dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(home) = dirs::home_dir() {
            search_dirs.push(home.join(".local/bin"));
            search_dirs.push(home.join(".npm-global/bin"));
            search_dirs.push(home.join(".cargo/bin"));
            let nvm_base = home.join(".nvm/versions/node");
            if let Ok(entries) = std::fs::read_dir(nvm_base) {
                for entry in entries.flatten() {
                    search_dirs.push(entry.path().join("bin"));
                }
            }
        }
        for dir in search_dirs {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            search_dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            search_dirs.push(PathBuf::from(local_appdata).join("Programs"));
        }
        if let Some(home) = dirs::home_dir() {
            search_dirs.push(home.join(".local\\bin"));
            search_dirs.push(home.join(".cargo\\bin"));
        }
        for dir in search_dirs {
            for ext in ["exe", "cmd", "bat"] {
                let candidate = dir.join(format!("{program}.{ext}"));
                if candidate.is_file() {
                    return candidate;
                }
            }
            let exact = dir.join(program);
            if exact.is_file() {
                return exact;
            }
        }
    }

    PathBuf::from(program)
}

pub async fn run_cli_invocation(
    inv: &CliInvocation,
    timeout_secs: u64,
) -> Result<(Option<i32>, String, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let mut cmd = Command::new(&resolved);
    cmd.args(&inv.args).current_dir(&inv.cwd);
    for key in LEAKY_HOST_AGENT_ENVS {
        cmd.env_remove(key);
    }
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child_future = cmd.output();
    let out = timeout(std::time::Duration::from_secs(timeout_secs), child_future)
        .await
        .map_err(|_| {
            format!(
                "CLI '{}' timed out after {}s",
                resolved.display(),
                timeout_secs
            )
        })?
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;

    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok((out.status.code(), stdout, stderr))
}

/// 面向持续运行型 stdio JSON-RPC 服务（如 `codex app-server --listen stdio://`）的流式调用：
/// 同时等待限流查询（id=2）与账号信息（id=3）并并发排空 stderr，收到后立即清理子进程。
pub async fn run_jsonrpc_invocation(
    inv: &CliInvocation,
    payload: &str,
    timeout_secs: u64,
) -> Result<(Option<i32>, String, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let mut cmd = Command::new(&resolved);
    cmd.args(&inv.args)
        .current_dir(&inv.cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for key in LEAKY_HOST_AGENT_ENVS {
        cmd.env_remove(key);
    }
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;

    let mut stdin = child.stdin.take();
    if let Some(ref mut sin) = stdin {
        let _ = sin.write_all(payload.as_bytes()).await;
        let _ = sin.flush().await;
    }

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "missing stdout pipe".to_string())?;
    let stderr_handle = child.stderr.take().map(|mut serr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 2048];
            while buf.len() < 32_768 {
                match serr.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let mut reader = BufReader::new(stdout_pipe);
    let mut lines = String::new();
    let expect_account_read = payload.contains("\"id\":3");
    let mut saw_limits = false;

    let read_res = timeout(std::time::Duration::from_secs(timeout_secs), async {
        let mut line = String::new();
        let mut saw_account = !expect_account_read;
        let mut limits_seen_at: Option<std::time::Instant> = None;
        loop {
            line.clear();
            let remaining_wait = if let Some(seen) = limits_seen_at {
                // 收到主限流结果后仅额外宽限 800ms 等待 account/read，避免旧版 CLI 卡满 15s
                let grace = std::time::Duration::from_millis(800);
                let elapsed = seen.elapsed();
                if elapsed >= grace {
                    break;
                }
                grace - elapsed
            } else {
                std::time::Duration::from_secs(timeout_secs)
            };

            let read_step = timeout(remaining_wait, reader.read_line(&mut line)).await;
            let n = match read_step {
                Ok(Ok(n)) => n,
                _ => break,
            };
            if n == 0 {
                break;
            }
            lines.push_str(&line);
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) {
                let id_num = val.get("id").and_then(|v| v.as_i64());
                if id_num == Some(2) || val.pointer("/result/rateLimits").is_some() {
                    saw_limits = true;
                    if limits_seen_at.is_none() {
                        limits_seen_at = Some(std::time::Instant::now());
                    }
                }
                if id_num == Some(3) || val.pointer("/result/account").is_some() {
                    saw_account = true;
                }
                if saw_limits && saw_account {
                    break;
                }
            }
        }
    })
    .await;

    drop(stdin);
    let _ = child.kill().await;
    let status = child.wait().await.ok().and_then(|s| s.code());
    let stderr_text = match stderr_handle {
        Some(h) => timeout(std::time::Duration::from_millis(500), h)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default(),
        None => String::new(),
    };
    if (read_res.is_err() || (!saw_limits && lines.trim().is_empty())) && !saw_limits && lines.trim().is_empty() {
        return Err(format!(
            "CLI '{}' RPC timed out after {}s: {}",
            resolved.display(),
            timeout_secs,
            stderr_text.trim().chars().take(120).collect::<String>()
        ));
    }
    Ok((status, lines, stderr_text))
}
