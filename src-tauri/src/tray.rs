//! The system tray icon: recent games to play, running games to stop, and showing the window.

use super::*;

pub(crate) const TRAY: &str = "proton-manager";

/// The tray needs an AppIndicator library (libayatana-appindicator); without one there's no tray.
pub(crate) fn tray_supported() -> bool {
    let own = program::app_dir().map(|d| d.join("usr/lib"));
    ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu"]
        .iter()
        .map(std::path::PathBuf::from)
        .chain(own)
        .any(|d| ["libayatana-appindicator3.so.1", "libappindicator3.so.1"].iter().any(|f| d.join(f).exists()))
}

pub(crate) fn show_window(app: &AppHandle) {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// The tray's menu: open, stop what's running, play recent games, quit.
pub(crate) fn tray_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let lib = library::Library::load(&Ctx::from_env());
    let running: Vec<String> = RUNNING.lock().unwrap().keys().cloned().collect();
    // "&" marks a keyboard shortcut in menu text: doubled, it shows as itself.
    let name = |id: &str| lib.get(id).map(|g| g.name.clone()).unwrap_or_else(|| id.to_string()).replace('&', "&&");
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "show", "Open Proton Manager", true, None::<&str>)?)?;
    if !running.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for id in &running {
            menu.append(&MenuItem::with_id(app, format!("stop:{id}"), format!("Stop {}", name(id)), true, None::<&str>)?)?;
        }
    }
    let mut games: Vec<&library::LibGame> = lib.games.iter().filter(|g| !g.exe.is_empty() && !running.contains(&g.id)).collect();
    games.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
    if !games.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for g in games.iter().take(8) {
            menu.append(&MenuItem::with_id(app, format!("play:{}", g.id), format!("Play {}", g.name.replace('&', "&&")), true, None::<&str>)?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

/// Turn the tray icon on or off (no-op without tray support).
pub(crate) fn set_tray(app: &AppHandle, on: bool) {
    if !on || !tray_supported() {
        let _ = app.remove_tray_by_id(TRAY);
        return;
    }
    if app.tray_by_id(TRAY).is_some() {
        refresh_tray(app);
        return;
    }
    let (Ok(menu), Some(icon)) = (tray_menu(app), app.default_window_icon().cloned()) else { return };
    let r = tauri::tray::TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("Proton Manager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            let id = e.id.as_ref();
            if id == "show" {
                show_window(app);
            } else if id == "quit" {
                app.exit(0);
            } else if let Some(g) = id.strip_prefix("play:") {
                if let Err(e) = start_game(app, g) {
                    let _ = app.emit("tray-error", format!("{e:#}"));
                    show_window(app);
                }
            } else if let Some(g) = id.strip_prefix("stop:") {
                let (app, g) = (app.clone(), g.to_string());
                std::thread::spawn(move || stop_running(&app, &g));
            }
        })
        .on_tray_icon_event(|t, e| {
            if let tauri::tray::TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, button_state: tauri::tray::MouseButtonState::Up, .. } = e {
                show_window(t.app_handle());
            }
        })
        .build(app);
    if let Err(e) = r {
        eprintln!("proton-manager: no tray icon: {e}");
    }
}

/// Bring the tray's menu up to date (what's running, recent games).
pub(crate) fn refresh_tray(app: &AppHandle) {
    if let Some(t) = app.tray_by_id(TRAY)
        && let Ok(m) = tray_menu(app)
    {
        let _ = t.set_menu(Some(m));
    }
}
