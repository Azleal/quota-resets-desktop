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

pub fn kill_process_tree(pid: Option<u32>) {
    let Some(raw_pid) = pid else {
        return;
    };
    if raw_pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        if let Ok(pgid) = i32::try_from(raw_pid) {
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &raw_pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

struct ProcessTreeGuard(Option<u32>);

impl ProcessTreeGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        kill_process_tree(self.0);
    }
}

fn apply_command_isolation(cmd: &mut Command, inv: &CliInvocation) {
    cmd.args(&inv.args)
        .current_dir(&inv.cwd)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for key in LEAKY_HOST_AGENT_ENVS {
        cmd.env_remove(key);
    }
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

async fn read_pipe_bounded(pipe: Option<impl tokio::io::AsyncRead + Unpin + Send + 'static>, limit: usize) -> String {
    let Some(mut reader) = pipe else {
        return String::new();
    };
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 2048];
    while buf.len() < limit {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let take = n.min(limit - buf.len());
                buf.extend_from_slice(&chunk[..take]);
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub async fn run_cli_invocation(
    inv: &CliInvocation,
    timeout_secs: u64,
) -> Result<(Option<i32>, String, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let mut cmd = Command::new(&resolved);
    apply_command_isolation(&mut cmd, inv);
    cmd.stdin(std::process::Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;
    let mut tree_guard = ProcessTreeGuard(child.id());
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_task = tokio::spawn(read_pipe_bounded(stdout_pipe, 512 * 1024));
    let stderr_task = tokio::spawn(read_pipe_bounded(stderr_pipe, 64 * 1024));

    let status = match timeout(std::time::Duration::from_secs(timeout_secs), child.wait()).await {
        Ok(res) => {
            tree_guard.disarm();
            res.map_err(|e| format!("Failed to wait '{}': {e}", resolved.display()))?
        }
        Err(_) => {
            kill_process_tree(child.id());
            let _ = child.kill().await;
            let _ = child.wait().await;
            tree_guard.disarm();
            stdout_task.abort();
            stderr_task.abort();
            return Err(format!(
                "CLI '{}' timed out after {}s",
                resolved.display(),
                timeout_secs
            ));
        }
    };

    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();
    Ok((status.code(), stdout, stderr))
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
    apply_command_isolation(&mut cmd, inv);
    cmd.stdin(std::process::Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;
    let mut tree_guard = ProcessTreeGuard(child.id());

    let mut stdin = child.stdin.take();
    let mut stdin_write_err: Option<String> = None;
    if let Some(ref mut sin) = stdin {
        if let Err(e) = sin.write_all(payload.as_bytes()).await {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                stdin_write_err = Some(format!("write stdin: {e}"));
            }
        } else if let Err(e) = sin.flush().await {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                stdin_write_err = Some(format!("flush stdin: {e}"));
            }
        }
    }

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "missing stdout pipe".to_string())?;
    let stderr_handle = tokio::spawn(read_pipe_bounded(child.stderr.take(), 32 * 1024));

    if let Some(err_msg) = stdin_write_err {
        drop(stdin);
        kill_process_tree(child.id());
        let _ = child.kill().await;
        let _ = child.wait().await;
        tree_guard.disarm();
        let stderr_text = timeout(std::time::Duration::from_millis(300), stderr_handle)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();
        return Err(format!(
            "CLI '{}' {err_msg}: {}",
            resolved.display(),
            stderr_text.trim().chars().take(120).collect::<String>()
        ));
    }

    let mut reader = BufReader::new(stdout_pipe);
    let mut lines = String::new();
    let expect_account_read = payload.contains("\"id\":3");
    let mut saw_limits = false;
    let mut inner_timed_out = false;
    let total_deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);

    let read_res = timeout(std::time::Duration::from_secs(timeout_secs), async {
        let mut line = String::new();
        let mut saw_account = !expect_account_read;
        let mut limits_seen_at: Option<std::time::Instant> = None;
        loop {
            line.clear();
            let remaining_wait = if let Some(seen) = limits_seen_at {
                let grace = std::time::Duration::from_millis(800);
                let elapsed = seen.elapsed();
                if elapsed >= grace {
                    break;
                }
                grace - elapsed
            } else {
                let rem = total_deadline.saturating_duration_since(std::time::Instant::now());
                if rem.is_zero() {
                    inner_timed_out = true;
                    break;
                }
                rem
            };

            let read_step = timeout(remaining_wait, reader.read_line(&mut line)).await;
            let n = match read_step {
                Ok(Ok(n)) => n,
                Ok(Err(_)) => break,
                Err(_) => {
                    if limits_seen_at.is_none() {
                        inner_timed_out = true;
                    }
                    break;
                }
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
    kill_process_tree(child.id());
    let _ = child.kill().await;
    let status = child.wait().await.ok().and_then(|s| s.code());
    tree_guard.disarm();
    let stderr_text = timeout(std::time::Duration::from_millis(500), stderr_handle)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    if (read_res.is_err() || inner_timed_out) && !saw_limits && lines.trim().is_empty() {
        return Err(format!(
            "CLI '{}' RPC timed out after {}s: {}",
            resolved.display(),
            timeout_secs,
            stderr_text.trim().chars().take(120).collect::<String>()
        ));
    }
    if !saw_limits && lines.trim().is_empty() && stderr_text.trim().is_empty() {
        return Err(format!(
            "CLI '{}' RPC exited early (code={:?}) without rateLimits output",
            resolved.display(),
            status
        ));
    }
    Ok((status, lines, stderr_text))
}
