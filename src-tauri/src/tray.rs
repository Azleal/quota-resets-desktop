use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::engine::DesktopEngine;
use crate::models::TriggerMode;

pub const TRAY_ID: &str = "quota-resets-tray";

pub fn setup_tray(app: &AppHandle, engine: &std::sync::Arc<DesktopEngine>) -> Result<(), String> {
    let menu = build_tray_menu(app, engine)?;
    let engine_ref = std::sync::Arc::clone(engine);
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Quota Resets Desktop")
        .show_menu_on_left_click(true)
        .on_menu_event(move |app_handle, event| {
            handle_tray_menu_action(app_handle, &engine_ref, event.id().as_ref());
        });

    #[cfg(target_os = "macos")]
    let builder = {
        let icon = tauri::include_image!("icons/tray-template@2x.png");
        builder.icon_templated(icon)
    };

    #[cfg(not(target_os = "macos"))]
    let builder = {
        let icon = app
            .default_window_icon()
            .cloned()
            .ok_or_else(|| "missing default window icon".to_string())?;
        builder.icon(icon)
    };

    builder
        .build(app)
        .map_err(|e| format!("build tray icon: {e}"))?;

    Ok(())
}

pub fn refresh_tray_menu(app: &AppHandle, engine: &DesktopEngine) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_tray_menu(app, engine) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

fn build_tray_menu(app: &AppHandle, engine: &DesktopEngine) -> Result<Menu<tauri::Wry>, String> {
    let snapshot = engine.build_dashboard_snapshot()?;
    let mode_label = match snapshot.settings.global_mode {
        TriggerMode::Auto => "当前模式: 自动激活",
        TriggerMode::Scheduled => "当前模式: 定时激活",
        TriggerMode::Manual => "当前模式: 仅手动",
        TriggerMode::Paused => "当前模式: 已暂停",
    };

    let status_item = MenuItem::with_id(app, "status_hdr", mode_label, false, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let open_ui = MenuItem::with_id(app, "open_dashboard", "打开完整管理界面", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let open_web = MenuItem::with_id(app, "open_website", "访问 quota-resets.com ↗", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let m_auto = MenuItem::with_id(app, "mode_auto", "切换到：自动激活", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let m_sched = MenuItem::with_id(app, "mode_scheduled", "切换到：定时激活", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let m_manual = MenuItem::with_id(app, "mode_manual", "切换到：仅手动", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let m_pause = MenuItem::with_id(app, "mode_paused", "暂停自动任务", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep3 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(app, "quit_app", "退出 Quota Resets Desktop", true, None::<&str>)
        .map_err(|e| e.to_string())?;

    Menu::with_items(
        app,
        &[
            &status_item,
            &sep1,
            &open_ui,
            &open_web,
            &sep2,
            &m_auto,
            &m_sched,
            &m_manual,
            &m_pause,
            &sep3,
            &quit,
        ],
    )
    .map_err(|e| e.to_string())
}

fn handle_tray_menu_action(app: &AppHandle, engine: &DesktopEngine, id: &str) {
    match id {
        "open_dashboard" => show_main_window(app),
        "open_website" => {
            let _ = app.opener().open_url("https://quota-resets.com", None::<&str>);
        }
        "mode_auto" => set_mode(app, engine, TriggerMode::Auto),
        "mode_scheduled" => set_mode(app, engine, TriggerMode::Scheduled),
        "mode_manual" => set_mode(app, engine, TriggerMode::Manual),
        "mode_paused" => set_mode(app, engine, TriggerMode::Paused),
        "quit_app" => app.exit(0),
        _ => {}
    }
}

fn set_mode(app: &AppHandle, engine: &DesktopEngine, mode: TriggerMode) {
    if engine.db.set_global_mode_atomic(mode).is_ok() {
        refresh_tray_menu(app, engine);
        let _ = app.emit("dashboard-updated", ());
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let was_hidden = !window.is_visible().unwrap_or(false);
        let _ = window.unminimize();
        let _ = window.show();
        if was_hidden {
            let _ = window.center();
        }
        let _ = window.set_focus();
    }
}
