use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{kill_process_tree, resolve_cli_program};
use crate::models::AccountProfile;
use crate::providers::isolation::LEAKY_HOST_AGENT_ENVS;
use crate::providers::{get_adapter, CliInvocation};
pub use crate::pty_probe::{decide_probe_step, run_pty_slash_probe, ProbeStepAction, ProbeStepState};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSessionInfo {
    pub account_id: String,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthPtyOutputEvent {
    account_id: String,
    data: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthPtyExitEvent {
    account_id: String,
    exit_code: Option<i32>,
}

struct AuthPtySession {
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Mutex<Option<u32>>,
    exit_signal: Arc<(Mutex<bool>, Condvar)>,
}

/// 严格限定的官方 CLI 登录/重新授权 PTY 管理器（不提供通用 Shell，仅拉起厂商登录子命令）。
pub struct AuthPtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<AuthPtySession>>>>,
}

impl Default for AuthPtyManager {
    fn default() -> Self {
        Self::new()
    }
}

/// 构造跨平台 PTY 执行命令，在 Windows 下通过 `cmd.exe /C` 包装 npm 的 `.cmd`/`.bat` 垫片。
pub(crate) fn build_pty_command(resolved: &Path, inv: &CliInvocation) -> CommandBuilder {
    #[cfg(windows)]
    let is_batch_shim = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
        .unwrap_or(false);
    #[cfg(not(windows))]
    let is_batch_shim = false;

    let mut cmd = if is_batch_shim {
        let mut c = CommandBuilder::new("cmd.exe");
        c.arg("/C");
        c.arg(resolved);
        c
    } else {
        CommandBuilder::new(resolved)
    };

    cmd.args(&inv.args);
    cmd.cwd(&inv.cwd);
    for key in LEAKY_HOST_AGENT_ENVS {
        cmd.env_remove(key);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    cmd
}

/// 按 UTF-8 边界增量解码 PTY 字节流，避免多字节中文/制表符在分片读取边界产生乱码 `\u{FFFD}`。
pub(crate) fn flush_valid_utf8_prefix(pending: &mut Vec<u8>) -> String {
    if pending.is_empty() {
        return String::new();
    }
    match std::str::from_utf8(pending) {
        Ok(valid) => {
            let out = valid.to_owned();
            pending.clear();
            out
        }
        Err(err) => {
            let valid_up_to = err.valid_up_to();
            let mut out = String::new();
            if valid_up_to > 0 {
                out.push_str(std::str::from_utf8(&pending[..valid_up_to]).unwrap_or_default());
                pending.drain(..valid_up_to);
            }
            if let Some(invalid_len) = err.error_len() {
                out.push('\u{FFFD}');
                let cut = invalid_len.min(pending.len());
                pending.drain(..cut);
            }
            out
        }
    }
}

impl AuthPtyManager {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn start_session(
        &self,
        app: AppHandle,
        account: &AccountProfile,
        sandbox_dir: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<AuthSessionInfo, String> {
        let adapter = get_adapter(account.provider_id);
        if !adapter.supports_auth_shell() {
            return Err("该服务商无需本地 CLI 交互登录".to_string());
        }
        let inv = adapter.build_auth_command(account, sandbox_dir)?;
        let resolved = resolve_cli_program(&inv.program);

        let _ = self.close_session(&account.id);

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.clamp(10, 120),
                cols: cols.clamp(40, 240),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("openpty failed: {e}"))?;

        let cmd = build_pty_command(&resolved, &inv);
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("无法启动认证命令 '{}': {e}", resolved.display()))?;
        drop(pair.slave);

        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("clone pty reader failed: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("take pty writer failed: {e}"))?;

        let child_pid = child.process_id();
        let exit_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let session = Arc::new(AuthPtySession {
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            pid: Mutex::new(child_pid),
            exit_signal: Arc::clone(&exit_signal),
        });

        {
            let mut map = self
                .sessions
                .lock()
                .map_err(|_| "auth sessions lock poisoned".to_string())?;
            map.insert(account.id.clone(), Arc::clone(&session));
        }

        let account_id = account.id.clone();
        let sessions_ref = Arc::clone(&self.sessions);
        std::thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            let mut pending_utf8 = Vec::new();
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending_utf8.extend_from_slice(&buf[..n]);
                        let text = flush_valid_utf8_prefix(&mut pending_utf8);
                        if !text.is_empty() {
                            let _ = app.emit(
                                "auth-pty-output",
                                AuthPtyOutputEvent {
                                    account_id: account_id.clone(),
                                    data: text,
                                },
                            );
                        }
                    }
                }
            }
            if !pending_utf8.is_empty() {
                let tail = String::from_utf8_lossy(&pending_utf8).into_owned();
                let _ = app.emit(
                    "auth-pty-output",
                    AuthPtyOutputEvent {
                        account_id: account_id.clone(),
                        data: tail,
                    },
                );
            }

            // Reader thread owns `child` exclusively: avoids mutex deadlock against close_session/close_all
            let mut exit_code = None;
            for _ in 0..20 {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        exit_code = Some(status.exit_code() as i32);
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(_) => break,
                }
            }
            if exit_code.is_none() {
                let _ = child.kill();
            }
            // 先清空 PID 再调用 wait()，消除 close_session/close_all 对已回收复用 PID 发送 SIGKILL 的竞态
            if let Ok(mut pid_guard) = session.pid.lock() {
                *pid_guard = None;
            }
            if exit_code.is_none() {
                exit_code = child.wait().ok().map(|s| s.exit_code() as i32);
            }
            {
                let (lock, cvar) = &*exit_signal;
                if let Ok(mut done) = lock.lock() {
                    *done = true;
                    cvar.notify_all();
                }
            }

            if let Ok(mut map) = sessions_ref.lock() {
                if let Some(current) = map.get(&account_id) {
                    if Arc::ptr_eq(current, &session) {
                        map.remove(&account_id);
                    }
                }
            }
            let _ = app.emit(
                "auth-pty-exit",
                AuthPtyExitEvent {
                    account_id,
                    exit_code,
                },
            );
        });

        Ok(AuthSessionInfo {
            account_id: account.id.clone(),
            program: resolved.display().to_string(),
            args: inv.args,
        })
    }

    pub fn write_input(&self, account_id: &str, data: &str) -> Result<(), String> {
        if data.len() > 4096 {
            return Err("输入负载过长".to_string());
        }
        let session = {
            let map = self
                .sessions
                .lock()
                .map_err(|_| "auth sessions lock poisoned".to_string())?;
            map.get(account_id)
                .cloned()
                .ok_or_else(|| "当前账号无活动中的授权终端会话".to_string())?
        };
        let mut writer = session
            .writer
            .lock()
            .map_err(|_| "pty writer lock poisoned".to_string())?;
        writer
            .write_all(data.as_bytes())
            .and_then(|_| writer.flush())
            .map_err(|e| format!("写入授权终端失败: {e}"))
    }

    pub fn resize(&self, account_id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let session = {
            let map = self
                .sessions
                .lock()
                .map_err(|_| "auth sessions lock poisoned".to_string())?;
            map.get(account_id)
                .cloned()
                .ok_or_else(|| "当前账号无活动中的授权终端会话".to_string())?
        };
        let master = session
            .master
            .lock()
            .map_err(|_| "pty master lock poisoned".to_string())?;
        master
            .resize(PtySize {
                rows: rows.clamp(10, 120),
                cols: cols.clamp(40, 240),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("调整终端尺寸失败: {e}"))
    }

    pub fn close_session(&self, account_id: &str) -> Result<(), String> {
        let removed = {
            let mut map = self
                .sessions
                .lock()
                .map_err(|_| "auth sessions lock poisoned".to_string())?;
            map.remove(account_id)
        };
        if let Some(session) = removed {
            let live_pid = session.pid.lock().ok().and_then(|mut g| g.take());
            kill_process_tree(live_pid);
            if let Ok(mut killer) = session.killer.lock() {
                let _ = killer.kill();
            }
            let (lock, cvar) = &*session.exit_signal;
            if let Ok(guard) = lock.lock() {
                if !*guard {
                    let _ = cvar.wait_timeout(guard, Duration::from_millis(600));
                }
            }
        }
        Ok(())
    }

    pub fn close_all(&self) {
        let drained: Vec<Arc<AuthPtySession>> = {
            let Ok(mut map) = self.sessions.lock() else {
                return;
            };
            map.drain().map(|(_, s)| s).collect()
        };
        for session in drained {
            let live_pid = session.pid.lock().ok().and_then(|mut g| g.take());
            kill_process_tree(live_pid);
            if let Ok(mut killer) = session.killer.lock() {
                let _ = killer.kill();
            }
        }
    }
}

