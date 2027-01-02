use std::sync::{Mutex, OnceLock};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
#[cfg(target_os = "macos")]
use tauri::menu::Submenu;
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::engine::DesktopEngine;
use crate::models::TriggerMode;

pub const TRAY_ID: &str = "quota-resets-tray";

type TrayStateKey = (TriggerMode, String, usize, usize, usize);
static LAST_TRAY_STATE: OnceLock<Mutex<Option<TrayStateKey>>> = OnceLock::new();
#[cfg(target_os = "macos")]
static LAST_MACOS_MENU_LOCALE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

pub fn setup_app_menu(app: &AppHandle, engine: &DesktopEngine) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let settings = engine.db.get_settings()?;
        let menu = build_macos_app_menu(app, settings.locale.as_str())?;
        app.set_menu(menu).map_err(|e| format!("set app menu: {e}"))?;
        if let Ok(mut guard) = LAST_MACOS_MENU_LOCALE.get_or_init(|| Mutex::new(None)).lock() {
            *guard = Some(settings.locale);
        }
        app.on_menu_event(|app_handle, event| {
            if event.id().as_ref() == "app_check_updates" {
                trigger_check_updates(app_handle);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, engine);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn build_macos_app_menu(app: &AppHandle, locale: &str) -> Result<Menu<tauri::Wry>, String> {
    let is_zh = locale != "en";

    let about = PredefinedMenuItem::about(app, None, None).map_err(|e| e.to_string())?;
    let check_updates = MenuItem::with_id(
        app,
        "app_check_updates",
        if is_zh { "检查更新..." } else { "Check for Updates..." },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let services = PredefinedMenuItem::services(app, None).map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let hide = PredefinedMenuItem::hide(app, None).map_err(|e| e.to_string())?;
    let hide_others = PredefinedMenuItem::hide_others(app, None).map_err(|e| e.to_string())?;
    let show_all = PredefinedMenuItem::show_all(app, None).map_err(|e| e.to_string())?;
    let sep3 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit = PredefinedMenuItem::quit(app, None).map_err(|e| e.to_string())?;

    let app_submenu = Submenu::with_items(
        app,
        "Quota Resets",
        true,
        &[
            &about,
            &check_updates,
            &sep1,
            &services,
            &sep2,
            &hide,
            &hide_others,
            &show_all,
            &sep3,
            &quit,
        ],
    )
    .map_err(|e| e.to_string())?;

    let undo = PredefinedMenuItem::undo(app, None).map_err(|e| e.to_string())?;
    let redo = PredefinedMenuItem::redo(app, None).map_err(|e| e.to_string())?;
    let edit_sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let cut = PredefinedMenuItem::cut(app, None).map_err(|e| e.to_string())?;
    let copy = PredefinedMenuItem::copy(app, None).map_err(|e| e.to_string())?;
    let paste = PredefinedMenuItem::paste(app, None).map_err(|e| e.to_string())?;
    let select_all = PredefinedMenuItem::select_all(app, None).map_err(|e| e.to_string())?;

    let edit_submenu = Submenu::with_items(
        app,
        if is_zh { "编辑" } else { "Edit" },
        true,
        &[&undo, &redo, &edit_sep, &cut, &copy, &paste, &select_all],
    )
    .map_err(|e| e.to_string())?;

    let minimize = PredefinedMenuItem::minimize(app, None).map_err(|e| e.to_string())?;
    let close_win = PredefinedMenuItem::close_window(app, None).map_err(|e| e.to_string())?;
    let window_submenu = Submenu::with_items(
        app,
        if is_zh { "窗口" } else { "Window" },
        true,
        &[&minimize, &close_win],
    )
    .map_err(|e| e.to_string())?;

    Menu::with_items(app, &[&app_submenu, &edit_submenu, &window_submenu]).map_err(|e| e.to_string())
}

pub fn setup_tray(app: &AppHandle, engine: &std::sync::Arc<DesktopEngine>) -> Result<(), String> {
    let settings = engine.db.get_settings()?;
    let menu = build_tray_menu(app, engine)?;
    if let Ok(mut guard) = LAST_TRAY_STATE.get_or_init(|| Mutex::new(None)).lock() {
        let accounts = engine.db.list_accounts().unwrap_or_default();
        let attention = accounts
            .iter()
            .filter(|a| a.circuit_broken || !a.session_healthy)
            .count();
        let paused = accounts
            .iter()
            .filter(|a| a.trigger_mode == TriggerMode::Paused)
            .count();
        *guard = Some((settings.global_mode, settings.locale, accounts.len(), attention, paused));
    }
    let engine_ref = std::sync::Arc::clone(engine);
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Quota Resets")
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
    let Ok(settings) = engine.db.get_settings() else {
        return;
    };
    let accounts = engine.db.list_accounts().unwrap_or_default();
    let total_accounts = accounts.len();
    let attention_count = accounts
        .iter()
        .filter(|a| a.circuit_broken || !a.session_healthy)
        .count();
    let paused_count = accounts
        .iter()
        .filter(|a| a.trigger_mode == TriggerMode::Paused)
        .count();
    let next_tray_key = (
        settings.global_mode,
        settings.locale.clone(),
        total_accounts,
        attention_count,
        paused_count,
    );
    let tray_changed = LAST_TRAY_STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map(|mut g| {
            if g.as_ref() == Some(&next_tray_key) {
                false
            } else {
                *g = Some(next_tray_key.clone());
                true
            }
        })
        .unwrap_or(true);

    if tray_changed {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            if let Ok(menu) = build_tray_menu(app, engine) {
                let _ = tray.set_menu(Some(menu));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let locale_changed = LAST_MACOS_MENU_LOCALE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .map(|mut g| {
                if g.as_deref() == Some(settings.locale.as_str()) {
                    false
                } else {
                    *g = Some(settings.locale.clone());
                    true
                }
            })
            .unwrap_or(true);
        if locale_changed {
            if let Ok(app_menu) = build_macos_app_menu(app, settings.locale.as_str()) {
                let _ = app.set_menu(app_menu);
            }
        }
    }
}

fn build_tray_menu(app: &AppHandle, engine: &DesktopEngine) -> Result<Menu<tauri::Wry>, String> {
    let settings = engine.db.get_settings()?;
    let is_zh = settings.locale != "en";
    let mode_label = match (is_zh, settings.global_mode) {
        (true, TriggerMode::Auto) => "当前模式: 自动激活",
        (true, TriggerMode::Scheduled) => "当前模式: 定时激活",
        (true, TriggerMode::Manual) => "当前模式: 仅手动",
        (true, TriggerMode::Paused) => "当前模式: 已暂停",
        (false, TriggerMode::Auto) => "Mode: Auto",
        (false, TriggerMode::Scheduled) => "Mode: Scheduled",
        (false, TriggerMode::Manual) => "Mode: Manual",
        (false, TriggerMode::Paused) => "Mode: Paused",
    };

    let status_item = MenuItem::with_id(app, "status_hdr", mode_label, false, None::<&str>)
        .map_err(|e| e.to_string())?;
    let accounts = engine.db.list_accounts().unwrap_or_default();
    let attention_count = accounts
        .iter()
        .filter(|a| a.circuit_broken || !a.session_healthy)
        .count();
    let paused_count = accounts
        .iter()
        .filter(|a| a.trigger_mode == TriggerMode::Paused)
        .count();
    let summary_label = if accounts.is_empty() {
        if is_zh { "账号: 暂无配置".to_string() } else { "Accounts: none".to_string() }
    } else if attention_count > 0 {
        if is_zh {
            format!("账号: {} 个 · 需关注 {}", accounts.len(), attention_count)
        } else {
            format!("Accounts: {} · {} need attention", accounts.len(), attention_count)
        }
    } else if paused_count > 0 {
        if is_zh {
            format!("账号: {} 个 · 已暂停 {}", accounts.len(), paused_count)
        } else {
            format!("Accounts: {} · {} paused", accounts.len(), paused_count)
        }
    } else if is_zh {
        format!("账号: {} 个 · 全部正常", accounts.len())
    } else {
        format!("Accounts: {} · all healthy", accounts.len())
    };
    let summary_item = MenuItem::with_id(app, "accounts_hdr", summary_label, false, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let open_ui = MenuItem::with_id(
        app,
        "open_dashboard",
        if is_zh { "打开完整管理界面" } else { "Open Quota Resets" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let check_updates = MenuItem::with_id(
        app,
        "tray_check_updates",
        if is_zh { "检查更新..." } else { "Check for Updates..." },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let open_web = MenuItem::with_id(
        app,
        "open_website",
        if is_zh { "访问 quota-resets.com ↗" } else { "Open quota-resets.com ↗" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let open_issues = MenuItem::with_id(
        app,
        "open_issues",
        if is_zh { "反馈问题 (GitHub) ↗" } else { "Report Issue (GitHub) ↗" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let m_auto = MenuItem::with_id(
        app,
        "mode_auto",
        if is_zh { "切换到：自动激活" } else { "Switch to: Auto" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let m_sched = MenuItem::with_id(
        app,
        "mode_scheduled",
        if is_zh { "切换到：定时激活" } else { "Switch to: Scheduled" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let m_manual = MenuItem::with_id(
        app,
        "mode_manual",
        if is_zh { "切换到：仅手动" } else { "Switch to: Manual Only" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let m_pause = MenuItem::with_id(
        app,
        "mode_paused",
        if is_zh { "暂停自动任务" } else { "Pause All Automation" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let sep3 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(
        app,
        "quit_app",
        if is_zh { "退出 Quota Resets" } else { "Quit Quota Resets" },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;

    Menu::with_items(
        app,
        &[
            &status_item,
            &summary_item,
            &sep1,
            &open_ui,
            &check_updates,
            &open_web,
            &open_issues,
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
        "tray_check_updates" => trigger_check_updates(app),
        "open_website" => {
            let _ = app
                .opener()
                .open_url(crate::constants::WEBSITE_BASE_URL, None::<&str>);
        }
        "open_issues" => {
            let _ = app
                .opener()
                .open_url(crate::constants::GITHUB_ISSUES_URL, None::<&str>);
        }
        "mode_auto" => set_mode(app, engine, TriggerMode::Auto),
        "mode_scheduled" => set_mode(app, engine, TriggerMode::Scheduled),
        "mode_manual" => set_mode(app, engine, TriggerMode::Manual),
        "mode_paused" => set_mode(app, engine, TriggerMode::Paused),
        "quit_app" => app.exit(0),
        _ => {}
    }
}

pub fn trigger_check_updates(app: &AppHandle) {
    show_main_window(app);
    let _ = app.emit("menu-check-updates", ());
}

fn set_mode(app: &AppHandle, engine: &DesktopEngine, mode: TriggerMode) {
    if engine.db.set_global_mode_atomic(mode).is_ok() {
        engine.notify_reset_schedule_changed();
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
