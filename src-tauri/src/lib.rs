pub mod audit_file;
pub mod cli_runner;
pub mod commands;
pub mod constants;
pub mod db;
pub mod db_accounts;
pub mod db_backoff;
pub mod db_locks;
pub mod db_logs;
pub mod doctor;
pub mod engine;
pub mod engine_exec;
pub mod engine_probe;
pub mod engine_pulse;
pub mod engine_reset_timer;
pub mod models;
pub mod notify;
pub mod providers;
pub mod pty_auth;
pub mod pty_probe;
pub mod pulse;
pub mod pulse_rss;
pub mod pulse_stream;
pub mod recovery;
pub mod scheduler;
pub mod telemetry;
pub mod templates;
pub mod tray;
pub mod vt_screen;

use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{Manager, RunEvent, WindowEvent};

use crate::db::DbHandle;
use crate::engine::DesktopEngine;
use crate::pty_auth::AuthPtyManager;
use crate::pulse::next_pulse_interval_secs;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let app_data = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("resolve app_data_dir: {e}"))?;
            let db_path = app_data.join("quota-resets-desktop.db");
            let sandbox_root = app_data.join("sandbox");
            let db = Arc::new(DbHandle::open_file(&db_path)?);
            let http = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(|e| format!("build http client: {e}"))?;

            let engine = Arc::new(DesktopEngine::new(db, http, sandbox_root));
            let pty_mgr = Arc::new(AuthPtyManager::new());

            app.manage(Arc::clone(&engine));
            app.manage(Arc::clone(&pty_mgr));

            tray::setup_app_menu(app.handle(), &engine)?;
            tray::setup_tray(app.handle(), &engine)?;

            // 开机自启时静默驻留托盘，避免登录后弹出主窗口打断用户
            if std::env::args().any(|arg| arg == "--autostart") {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }

            // 独立四条异步循环：实时推送 + 5m±10s 轮询兜底 + 调度/复探波次 + 本地 /usage 探测
            let stream_app = app.handle().clone();
            let stream_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                pulse_stream::run_pulse_stream_loop(stream_engine, stream_app).await;
            });

            let pulse_app = app.handle().clone();
            let pulse_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                let _ = pulse_engine.sync_pulse(Some(&pulse_app)).await;
                loop {
                    let wait_secs = next_pulse_interval_secs();
                    tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                    let _ = pulse_engine.sync_pulse(Some(&pulse_app)).await;
                    tray::refresh_tray_menu(&pulse_app, &pulse_engine);
                }
            });

            let sched_app = app.handle().clone();
            let sched_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    if sched_engine.db.get_settings().is_err() {
                        // Fail-Closed: 读取配置失败时跳过本轮自动调度
                        continue;
                    }
                    let _ = sched_engine.process_due_pulse_resets(Some(&sched_app)).await;
                    let _ = sched_engine.run_scheduler_tick(&sched_app).await;
                    tray::refresh_tray_menu(&sched_app, &sched_engine);
                }
            });

            let probe_app = app.handle().clone();
            let probe_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                let _ = probe_engine.run_probe_cycle(Some(&probe_app)).await;
                tray::refresh_tray_menu(&probe_app, &probe_engine);
                let mut last_probe = Instant::now();
                loop {
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    let Ok(settings) = probe_engine.db.get_settings() else {
                        continue;
                    };
                    if last_probe.elapsed().as_secs() >= settings.probe_interval_seconds.max(30) {
                        let _ = probe_engine.run_probe_cycle(Some(&probe_app)).await;
                        last_probe = Instant::now();
                        tray::refresh_tray_menu(&probe_app, &probe_engine);
                    }
                }
            });

            let telemetry_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                telemetry::run_telemetry_loop(telemetry_engine, env!("CARGO_PKG_VERSION")).await;
            });

            let reset_app = app.handle().clone();
            let reset_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                engine_reset_timer::run_exact_reset_loop(reset_engine, reset_app).await;
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    // 关闭主窗口时隐藏回系统托盘，维持后台常驻监测
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_dashboard,
            commands::upsert_account,
            commands::delete_account,
            commands::reset_circuit_breaker,
            commands::trigger_account_now,
            commands::probe_account_usage,
            commands::start_auth_session,
            commands::write_auth_input,
            commands::resize_auth_pty,
            commands::close_auth_session,
            commands::set_global_mode,
            commands::update_settings,
            commands::test_webhook,
            commands::open_external_url,
            commands::clear_audit_logs,
            commands::upsert_strategy_template,
            commands::delete_strategy_template,
            commands::reset_builtin_strategy_template,
            commands::reorder_accounts,
            commands::set_accounts_paused,
            commands::open_audit_log_dir,
            commands::run_environment_doctor,
            commands::get_autostart_enabled,
            commands::set_autostart_enabled,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Quota Resets");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } if !has_visible_windows => {
            tray::show_main_window(app_handle);
        }
        RunEvent::Exit => {
            if let Some(pty_mgr) = app_handle.try_state::<Arc<AuthPtyManager>>() {
                pty_mgr.close_all();
            }
        }
        _ => {}
    });
}
