pub mod commands;
pub mod db;
pub mod engine;
pub mod models;
pub mod notify;
pub mod providers;
pub mod pulse;
pub mod scheduler;
pub mod tray;

use std::sync::Arc;
use std::time::Duration;

use tauri::{Manager, WindowEvent};

use crate::db::DbHandle;
use crate::engine::DesktopEngine;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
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

            let engine = Arc::new(DesktopEngine {
                db,
                http,
                sandbox_root,
            });
            app.manage(Arc::clone(&engine));

            tray::setup_tray(app.handle(), &engine)?;

            let app_handle = app.handle().clone();
            let loop_engine = Arc::clone(&engine);
            tauri::async_runtime::spawn(async move {
                let _ = loop_engine.sync_pulse(Some(&app_handle)).await;
                let mut tick_count: u64 = 0;
                loop {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    tick_count = tick_count.wrapping_add(1);
                    let _ = loop_engine.run_scheduler_tick(&app_handle).await;
                    let interval_ticks = loop_engine
                        .db
                        .get_settings()
                        .map(|s| (s.poll_interval_seconds / 30).max(2))
                        .unwrap_or(6);
                    if tick_count % interval_ticks == 0 {
                        let _ = loop_engine.sync_pulse(Some(&app_handle)).await;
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
            commands::calibrate_account_window,
            commands::trigger_account_now,
            commands::probe_account_usage,
            commands::set_global_mode,
            commands::update_settings,
            commands::sync_pulse_now,
            commands::test_webhook,
            commands::open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Quota Resets Desktop");
}
