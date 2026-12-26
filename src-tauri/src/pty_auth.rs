use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{kill_process_tree, resolve_cli_program};
use crate::models::AccountProfile;
use crate::providers::isolation::LEAKY_HOST_AGENT_ENVS;
use crate::providers::{get_adapter, CliInvocation};
use crate::vt_screen::VtScreen;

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
    pid: Option<u32>,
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
fn build_pty_command(resolved: &Path, inv: &CliInvocation) -> CommandBuilder {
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
fn flush_valid_utf8_prefix(pending: &mut Vec<u8>) -> String {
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
            pid: child_pid,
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
            kill_process_tree(session.pid);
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
            kill_process_tree(session.pid);
            if let Ok(mut killer) = session.killer.lock() {
                let _ = killer.kill();
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeStepAction {
    AuthAbort,
    AcceptTrust,
    SendPreCommand,
    SendSlash,
    RetrySlash,
    MarkUsageSeen,
    SendExit,
    Wait,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ProbeStepState {
    pub elapsed: Duration,
    pub sent_trust: bool,
    pub need_pre_cmd: bool,
    pub sent_pre_cmd: bool,
    pub pre_cmd_elapsed: Option<Duration>,
    pub sent_slash: bool,
    pub retried_slash: bool,
    pub slash_elapsed: Option<Duration>,
    pub usage_seen_elapsed: Option<Duration>,
}

fn recent_screen_tail(snapshot: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = snapshot
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(max_lines)
        .collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// 纯函数决策后台 `/usage` PTY 探针状态转换，支持可选前置指令（如 AGY 先 `/clear` 刷新顶部账号档位）。
pub fn decide_probe_step(snapshot: &str, state: ProbeStepState) -> ProbeStepAction {
    let lower = snapshot.to_ascii_lowercase();
    let recent_lower = recent_screen_tail(snapshot, 40).to_ascii_lowercase();
    let saw_interactive = lower.contains("models & quota")
        || lower.contains("auto mode:")
        || lower.contains("? for shortcuts")
        || lower.contains("type your message");

    let looks_signed_out = recent_lower.contains("not logged in")
        || recent_lower.contains("not signed in")
        || recent_lower.contains("launch the cli without arguments to sign in");

    if recent_lower.contains("please run /login")
        || recent_lower.contains("please log in")
        || recent_lower.contains("authentication required")
        // AGY 启动加载本地 OAuth 文件时常在 6–9 秒内短暂显示未登录提示，适当放宽避免误报鉴权波动
        || (looks_signed_out && state.elapsed >= Duration::from_secs(10) && !saw_interactive)
    {
        return ProbeStepAction::AuthAbort;
    }

    let has_trust_prompt = lower.contains("trust")
        && (lower.contains("files in this folder") || lower.contains("contents of this project"))
        && (lower.contains("yes, proceed") || lower.contains("yes, i trust this folder"));

    if !state.sent_trust && has_trust_prompt {
        return ProbeStepAction::AcceptTrust;
    }

    let trust_resolved = state.sent_trust
        || (!lower.contains("files in this folder") && !lower.contains("contents of this project"));
    let prompt_ready = trust_resolved
        && !(looks_signed_out && !saw_interactive)
        && (state.elapsed >= Duration::from_millis(5500)
            || (state.elapsed >= Duration::from_millis(if state.need_pre_cmd { 2500 } else { 700 })
                && (lower.contains("? for shortcuts") || lower.contains("claude"))));

    if state.need_pre_cmd && !state.sent_pre_cmd && prompt_ready {
        return ProbeStepAction::SendPreCommand;
    }

    // AGY `/clear` 后会异步补绘 `(Google AI Ultra)` 与 `Auto mode:` 横幅，检测到 `auto mode:` 且已等待 >=650ms，或等满 1.6s 后再发 `/usage`
    let pre_settled = !state.need_pre_cmd
        || (state.sent_pre_cmd
            && state
                .pre_cmd_elapsed
                .map(|d| {
                    d >= Duration::from_millis(1600)
                        || (d >= Duration::from_millis(650) && lower.contains("auto mode:"))
                })
                .unwrap_or(false));

    if !state.sent_slash && prompt_ready && pre_settled {
        return ProbeStepAction::SendSlash;
    }

    if state.sent_slash {
        let is_agy_quota = lower.contains("models & quota") && lower.contains('%');
        let is_claude_quota = (lower.contains("% used")
            || lower.contains("% left")
            || lower.contains("% remaining"))
            && (lower.contains("session") || lower.contains("5-hour") || lower.contains("week"));

        if is_agy_quota {
            if state.usage_seen_elapsed.is_none() {
                return ProbeStepAction::MarkUsageSeen;
            }
            // 等待 1.5s 确保 AGY 模态框内 Gemini 与 Claude 两个分档均渲染完整
            if state
                .usage_seen_elapsed
                .map(|d| d >= Duration::from_millis(1500))
                .unwrap_or(false)
            {
                return ProbeStepAction::SendExit;
            }
        } else if is_claude_quota {
            if state.usage_seen_elapsed.is_none() {
                if lower.contains("reset") {
                    return ProbeStepAction::SendExit;
                }
                return ProbeStepAction::MarkUsageSeen;
            }
            let settled = state
                .usage_seen_elapsed
                .map(|d| d >= Duration::from_millis(650))
                .unwrap_or(false);
            if lower.contains("reset") || settled {
                return ProbeStepAction::SendExit;
            }
        } else if !state.retried_slash
            && !lower.contains("models & quota")
            && !lower.contains("% used")
            && !lower.contains("% left")
            && !lower.contains("% remaining")
            && state
                .slash_elapsed
                .map(|d| d >= Duration::from_millis(4200))
                .unwrap_or(false)
        {
            return ProbeStepAction::RetrySlash;
        } else if state
            .slash_elapsed
            .map(|d| d >= Duration::from_secs(8))
            .unwrap_or(false)
        {
            return ProbeStepAction::SendExit;
        }
    }

    ProbeStepAction::Wait
}

/// 在后台独立 PTY 中运行短暂的斜杠探针命令（支持先发 `/clear` 再发 `/usage`），采集屏幕文本并自动退出。
pub fn run_pty_slash_probe(
    inv: &CliInvocation,
    pre_command: Option<&str>,
    slash_cmd: &str,
    timeout_secs: u64,
) -> Result<(Option<i32>, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 120,
            cols: 180,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("openpty probe failed: {e}"))?;

    let cmd = build_pty_command(&resolved, inv);
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Failed to spawn '{}' for PTY probe: {e}", resolved.display()))?;
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("clone pty probe reader failed: {e}"))?;
    let mut writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("take pty probe writer failed: {e}"))?;

    let captured_raw = Arc::new(Mutex::new(String::new()));
    let vt_screen = Arc::new(Mutex::new(VtScreen::new(120, 180)));
    let reader_done = Arc::new(AtomicBool::new(false));
    let raw_clone = Arc::clone(&captured_raw);
    let vt_clone = Arc::clone(&vt_screen);
    let done_clone = Arc::clone(&reader_done);

    std::thread::spawn(move || {
        let mut buf = [0_u8; 4096];
        let mut pending_utf8 = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending_utf8.extend_from_slice(&buf[..n]);
                    let chunk = flush_valid_utf8_prefix(&mut pending_utf8);
                    if !chunk.is_empty() {
                        if let Ok(mut guard) = raw_clone.lock() {
                            if guard.len() < 262_144 {
                                guard.push_str(&chunk);
                            }
                        }
                        if let Ok(mut vt) = vt_clone.lock() {
                            vt.feed_str(&chunk);
                        }
                    }
                }
            }
        }
        done_clone.store(true, Ordering::Release);
    });

    let started_at = Instant::now();
    let deadline = started_at + Duration::from_secs(timeout_secs.max(4));
    let mut sent_trust = false;
    let mut sent_pre = false;
    let mut sent_pre_at: Option<Instant> = None;
    let mut sent_slash = false;
    let mut retried_slash = false;
    let mut sent_slash_at: Option<Instant> = None;
    let mut saw_usage_pct_at: Option<Instant> = None;
    let mut settled_screen: Option<String> = None;

    while Instant::now() < deadline {
        if reader_done.load(Ordering::Acquire) {
            break;
        }
        let snapshot = vt_screen
            .lock()
            .map(|vt| vt.render_text())
            .unwrap_or_default();

        match decide_probe_step(
            &snapshot,
            ProbeStepState {
                elapsed: started_at.elapsed(),
                sent_trust,
                need_pre_cmd: pre_command.is_some(),
                sent_pre_cmd: sent_pre,
                pre_cmd_elapsed: sent_pre_at.map(|t| t.elapsed()),
                sent_slash,
                retried_slash,
                slash_elapsed: sent_slash_at.map(|t| t.elapsed()),
                usage_seen_elapsed: saw_usage_pct_at.map(|t| t.elapsed()),
            },
        ) {
            ProbeStepAction::AuthAbort => break,
            ProbeStepAction::AcceptTrust => {
                let _ = writer.write_all(b"\r").and_then(|_| writer.flush());
                sent_trust = true;
                // 若在信任弹窗前误发了斜杠命令，关闭弹窗后重置标志位以便重新执行
                sent_pre = false;
                sent_slash = false;
                retried_slash = false;
                std::thread::sleep(Duration::from_millis(450));
                continue;
            }
            ProbeStepAction::SendPreCommand => {
                if let Some(pre) = pre_command {
                    write_slash_with_settle(&mut writer, pre);
                    sent_pre = true;
                    sent_pre_at = Some(Instant::now());
                    std::thread::sleep(Duration::from_millis(250));
                }
                continue;
            }
            ProbeStepAction::SendSlash => {
                write_slash_with_settle(&mut writer, slash_cmd);
                sent_slash = true;
                sent_slash_at = Some(Instant::now());
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            ProbeStepAction::RetrySlash => {
                // 若首次 `/usage` 恰好落在 CLI 热加载系统斜杠命令完成之前，清理输入行后重发一次
                let _ = writer.write_all(b"\x15").and_then(|_| writer.flush());
                std::thread::sleep(Duration::from_millis(120));
                write_slash_with_settle(&mut writer, slash_cmd);
                retried_slash = true;
                sent_slash_at = Some(Instant::now());
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            ProbeStepAction::MarkUsageSeen => {
                if saw_usage_pct_at.is_none() {
                    saw_usage_pct_at = Some(Instant::now());
                }
            }
            ProbeStepAction::SendExit => {
                // 在发送 ESC 关闭弹窗前锁定稳态屏幕快照，避免 Ink 退出清屏/残帧干扰解析
                settled_screen = Some(snapshot);
                // 分步发送 ESC + Ctrl+D Ctrl+D，避免 `\x1b/` 被 Ink 解析成 Alt+/ 而把 `"exit"` 当普通提示词发出耗费额度
                let _ = writer.write_all(b"\x1b").and_then(|_| writer.flush());
                std::thread::sleep(Duration::from_millis(120));
                let _ = writer.write_all(b"\x04").and_then(|_| writer.flush());
                std::thread::sleep(Duration::from_millis(120));
                let _ = writer.write_all(b"\x04").and_then(|_| writer.flush());
                std::thread::sleep(Duration::from_millis(200));
                break;
            }
            ProbeStepAction::Wait => {}
        }

        std::thread::sleep(Duration::from_millis(120));
    }

    let probe_pid = child.process_id();
    kill_process_tree(probe_pid);
    let _ = child.kill();
    let exit_code = child.wait().ok().map(|s| s.exit_code() as i32);
    let out_screen = settled_screen.unwrap_or_else(|| {
        let vt_out = vt_screen
            .lock()
            .map(|vt| vt.render_text())
            .unwrap_or_default();
        if vt_out.trim().is_empty() {
            captured_raw
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default()
        } else {
            vt_out
        }
    });
    Ok((exit_code, out_screen))
}

fn write_slash_with_settle(writer: &mut Box<dyn Write + Send>, slash_cmd: &str) {
    if let Some(body) = slash_cmd.strip_suffix('\r') {
        let _ = writer.write_all(body.as_bytes()).and_then(|_| writer.flush());
        std::thread::sleep(Duration::from_millis(280));
        let _ = writer.write_all(b"\r").and_then(|_| writer.flush());
    } else {
        let _ = writer
            .write_all(slash_cmd.as_bytes())
            .and_then(|_| writer.flush());
    }
}
