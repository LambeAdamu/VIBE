#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;
mod logs;
mod tracker;

use rusqlite::Connection;
use serde::Serialize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

const WEEK_WIDTH: f64 = 420.0;
/// Whole-interface zoom: 0.5 shows everything at half its designed size.
const ZOOM: f64 = 0.5;
const MARGIN: f64 = 16.0;
const SCAN_EVERY: Duration = Duration::from_secs(60);

struct AppState {
    db: Arc<Mutex<Connection>>,
    current: Arc<Mutex<Option<&'static str>>>,
    last_sync: Arc<AtomicI64>,
}

#[derive(Serialize)]
struct DayRow {
    date: String,
    claude: i64,
    opencode: i64,
    grokbot: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    live: bool,
    current: Option<String>,
    last_sync_ms: i64,
    first_day: Option<String>,
}

#[tauri::command]
fn get_days(state: tauri::State<AppState>, from: String, to: String) -> Result<Vec<DayRow>, String> {
    let c = state.db.lock().unwrap();
    let rows = db::days(&c, &from, &to).map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(date, claude, opencode, grokbot)| DayRow { date, claude, opencode, grokbot })
        .collect())
}

#[tauri::command]
fn get_status(state: tauri::State<AppState>) -> Status {
    let first_day = db::first_day(&state.db.lock().unwrap());
    Status {
        live: true,
        current: state.current.lock().unwrap().map(str::to_owned),
        last_sync_ms: state.last_sync.load(Ordering::Relaxed),
        first_day,
    }
}

#[tauri::command]
fn sync_now(state: tauri::State<AppState>) {
    logs::scan_all(&state.db);
    state.last_sync.store(chrono::Utc::now().timestamp_millis(), Ordering::Relaxed);
}

/// Resizes the window to fit its content (logical px). Like a context menu, it
/// grows away from the screen edges it is closest to: the corner nearest to
/// them stays put, so near the bottom it opens upward, near the left it opens
/// rightward, and so on. The result is kept inside the monitor's work area.
#[tauri::command]
fn fit_window(window: WebviewWindow, width: f64, height: f64) -> Result<(), String> {
    // The page lays out in unzoomed CSS px; the window is that times ZOOM.
    let (w, h) = (width.clamp(60.0, 1600.0) * ZOOM, height.clamp(20.0, 1200.0) * ZOOM);
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let (ow, oh) = (size.width as i32, size.height as i32);
    let nw = (w * scale).round() as i32;
    let nh = (h * scale).round() as i32;
    if ow == nw && oh == nh {
        return Ok(());
    }

    let (mut x, mut y) = (pos.x, pos.y);
    if let Ok(Some(m)) = window.current_monitor() {
        // Work area excludes the taskbar.
        let a = m.work_area();
        let (ax, ay) = (a.position.x, a.position.y);
        let (aw, ah) = (a.size.width as i32, a.size.height as i32);

        // Which half of the screen is the window's centre in?
        let right = 2 * pos.x + ow >= 2 * ax + aw;
        let bottom = 2 * pos.y + oh >= 2 * ay + ah;
        if right {
            x = pos.x + ow - nw; // keep right edge, grow left
        }
        if bottom {
            y = pos.y + oh - nh; // keep bottom edge, grow up
        }

        // Never spill off the work area.
        x = x.min(ax + aw - nw).max(ax);
        y = y.min(ay + ah - nh).max(ay);
    }

    window.set_size(PhysicalSize::new(nw as u32, nh as u32)).map_err(|e| e.to_string())?;
    window.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    Ok(())
}

/// Quits Vibe entirely, like "Quit Vibe" in the tray menu.
#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

fn place_top_right(window: &WebviewWindow) {
    if let Ok(Some(m)) = window.current_monitor() {
        let s = m.scale_factor();
        let x = m.position().x + m.size().width as i32 - ((WEEK_WIDTH * ZOOM + MARGIN) * s) as i32;
        let y = m.position().y + (MARGIN * s) as i32;
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

fn toggle_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("vibe.db"))?;

            // Start with Windows by default, once; after that the tray choice wins.
            // Only for real builds, so `tauri dev` never registers a debug exe.
            if cfg!(not(debug_assertions)) && db::get_meta(&conn, "autostart_set").is_none() {
                let _ = app.autolaunch().enable();
                let _ = db::set_meta(&conn, "autostart_set", "1");
            }

            let db = Arc::new(Mutex::new(conn));
            let current = Arc::new(Mutex::new(None));
            let last_sync = Arc::new(AtomicI64::new(0));

            {
                let (db, current) = (db.clone(), current.clone());
                std::thread::spawn(move || tracker::run(db, current));
            }
            {
                let (db, last_sync) = (db.clone(), last_sync.clone());
                std::thread::spawn(move || loop {
                    logs::scan_all(&db);
                    last_sync.store(chrono::Utc::now().timestamp_millis(), Ordering::Relaxed);
                    std::thread::sleep(SCAN_EVERY);
                });
            }
            app.manage(AppState { db, current, last_sync });

            // Tray icon: left click shows or hides the widget.
            let toggle = MenuItem::with_id(app, "toggle", "Show / hide Vibe", true, None::<&str>)?;
            let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
            let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart_on, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Vibe", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle, &autostart, &quit])?;
            TrayIconBuilder::with_id("vibe")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("Vibe")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "toggle" => toggle_window(app),
                    "autostart" => {
                        let al = app.autolaunch();
                        if al.is_enabled().unwrap_or(false) {
                            let _ = al.disable();
                        } else {
                            let _ = al.enable();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        toggle_window(tray.app_handle());
                    }
                })
                .build(app)?;

            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_zoom(ZOOM);
                place_top_right(&w);
                let _ = w.show();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_days, get_status, sync_now, fit_window, quit_app])
        .run(tauri::generate_context!())
        .expect("error while running Vibe");
}
