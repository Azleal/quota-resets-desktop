pub mod audit_file;
pub mod cli_runner;
pub mod commands;
pub mod db;
pub mod db_accounts;
pub mod db_backoff;
pub mod engine;
pub mod engine_exec;
pub mod engine_probe;
pub mod models;
pub mod notify;
pub mod providers;
pub mod pty_auth;
pub mod pulse;
pub mod recovery;
pub mod scheduler;
pub mod templates;
pub mod tray;
pub mod vt_screen;

use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{Manager, RunEvent, WindowEvent};

use crate::db::DbHandle;
use crate::engine::DesktopEngine;
use crate::pty_auth::AuthPtyManager;
use crate::pulse::BUILTIN_PULSE_FALLBACK_INTERVAL_SECS;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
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

            let app_handle = app.handle().clone();
            let loop_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                // 启动时立刻跑一轮本地 CLI `/usage` 探测与低频官网兜底同步，不空等首个周期
                let _ = loop_engine.run_probe_cycle(Some(&app_handle)).await;
                let _ = loop_engine.sync_pulse(Some(&app_handle)).await;
                tray::refresh_tray_menu(&app_handle, &loop_engine);

                let mut last_sched = Instant::now();
                let mut last_probe = Instant::now();
                let mut last_pulse = Instant::now();

                loop {
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    let Ok(settings) = loop_engine.db.get_settings() else {
                        // Fail-Closed: 读取配置失败时跳过本轮自动调度/探测，绝不静默回退为 Auto
                        continue;
                    };

                    if last_sched.elapsed().as_secs() >= 30 {
                        let _ = loop_engine.run_scheduler_tick(&app_handle).await;
                        last_sched = Instant::now();
                    }

                    if last_probe.elapsed().as_secs() >= settings.probe_interval_seconds.max(30) {
                        let _ = loop_engine.run_probe_cycle(Some(&app_handle)).await;
                        last_probe = Instant::now();
                    }

                    if last_pulse.elapsed().as_secs() >= BUILTIN_PULSE_FALLBACK_INTERVAL_SECS {
                        let _ = loop_engine.sync_pulse(Some(&app_handle)).await;
                        last_pulse = Instant::now();
                    }

                    tray::refresh_tray_menu(&app_handle, &loop_engine);
                }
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
