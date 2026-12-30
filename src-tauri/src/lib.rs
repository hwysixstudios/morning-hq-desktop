//! Morning HQ desktop shell.
//!
//! The window loads the live site (https://dash.eekemini.com), so anything deployed to
//! Cloudflare shows up on the next open with no reinstall. This crate only adds the
//! native parts: menu bar, tray, global quick-add shortcut, notifications, open at
//! login and self-updates of the shell itself.

use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Appends to <app log dir>/morning-hq.log so navigation problems can be diagnosed on any machine.
fn log_line(app: &AppHandle, msg: &str) {
    if let Ok(dir) = app.path().app_log_dir() {
        let _ = fs::create_dir_all(&dir);
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(dir.join("morning-hq.log")) {
            let _ = writeln!(f, "{} {msg}", Local::now().format("%Y-%m-%d %H:%M:%S"));
        }
    }
}

use chrono::{Local, Timelike};
use tauri::{
    image::Image,
    menu::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    window::Color,
    AppHandle, Manager, RunEvent, Theme, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_window_state::StateFlags;

const HOST: &str = "dash.eekemini.com";
const HOME: &str = "https://dash.eekemini.com/";
const SHORTCUT: &str = "CommandOrControl+Shift+Space";
/// Passed by the login item, so a start at boot can be told apart from opening the app by hand.
const AT_LOGIN: &str = "--at-login";
const INJECT: &str = include_str!("inject.js");
const BG: Color = Color(18, 16, 16, 255);

/// WKWebView's default user agent has no "Safari" token, which makes some sign-in pages
/// (Google in particular) refuse to load. Present as Safari. WebView2 on Windows already
/// sends a normal Edge user agent, so it is left alone.
#[cfg(target_os = "macos")]
const MAC_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

/// Pages that stay inside the app window. Everything else opens in the default browser.
fn stays_inside(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match url.scheme() {
        "tauri" | "about" | "data" | "blob" => true,
        "http" => host == "tauri.localhost",
        "https" => {
            host == HOST
                || host == "tauri.localhost"
                // Cloudflare Access login, its bot check, and the identity providers it can hand off to
                || host.ends_with(".cloudflareaccess.com")
                || host == "challenges.cloudflare.com"
                // Access is set to "Log in with Cloudflare", which goes through the Cloudflare dashboard login
                || host == "dash.cloudflare.com"
                || host == "appleid.apple.com"
                || host == "accounts.google.com"
                || host == "accounts.youtube.com"
                || (host == "github.com"
                    && (url.path().starts_with("/login") || url.path().starts_with("/session")))
        }
        _ => false,
    }
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Host of the page the window is showing, updated on every page load.
struct CurrentHost(Arc<Mutex<String>>);

fn current_host(app: &AppHandle) -> String {
    app.try_state::<CurrentHost>()
        .and_then(|c| c.0.lock().ok().map(|h| h.clone()))
        .unwrap_or_default()
}

fn show(app: &AppHandle) {
    if let Some(w) = main_window(app) {
        // If the window got left on some other page (a stale login page, the Cloudflare
        // dashboard), bring it back home whenever the app is opened.
        let host = current_host(app);
        if !matches!(host.as_str(), "" | HOST | "tauri.localhost" | "localhost") && !w.is_visible().unwrap_or(true) {
            if let Ok(u) = Url::parse(HOME) {
                let _ = w.navigate(u);
            }
        }
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn run_js(app: &AppHandle, js: &str) {
    if let Some(w) = main_window(app) {
        let _ = w.eval(js);
    }
}

/// Full screen on or off; None flips it.
fn full_screen(app: &AppHandle, on: Option<bool>) {
    if let Some(w) = main_window(app) {
        let on = on.unwrap_or(!w.is_fullscreen().unwrap_or(false));
        let _ = w.set_fullscreen(on);
    }
}

fn quick_add(app: &AppHandle) {
    show(app);
    run_js(app, "window.__ekQuickAdd && window.__ekQuickAdd()");
}

fn reload(app: &AppHandle) {
    if let Some(w) = main_window(app) {
        if let Ok(u) = Url::parse(HOME) {
            let _ = w.navigate(u);
        }
    }
}

// ---------- commands the site can call (only from https://dash.eekemini.com, see capabilities) ----------

#[tauri::command]
fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    let u = Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(u.scheme(), "http" | "https" | "mailto" | "tel") {
        return Err("blocked".into());
    }
    app.opener().open_url(u.as_str(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn notify(app: AppHandle, title: String, body: Option<String>) -> Result<(), String> {
    let mut n = app.notification().builder().title(title);
    if let Some(b) = body.filter(|b| !b.is_empty()) {
        n = n.body(b);
    }
    n.show().map_err(|e| e.to_string())
}

/// F11 flips full screen, Esc leaves it (see inject.js).
#[tauri::command]
fn set_full_screen(app: AppHandle, on: Option<bool>) {
    full_screen(&app, on);
}

/// Match the title bar to the page's theme-color so light and dark mode both look seamless.
#[tauri::command]
fn set_chrome(window: WebviewWindow, color: String) {
    let hex = color.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return;
    }
    let p = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    if let (Some(r), Some(g), Some(b)) = (p(0), p(2), p(4)) {
        let _ = window.set_background_color(Some(Color(r, g, b, 255)));
        let light = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 > 150;
        let _ = window.set_theme(Some(if light { Theme::Light } else { Theme::Dark }));
    }
}

// ---------- settings ----------

fn flag_path(app: &AppHandle, name: &str) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join(name))
}

fn morning_on(app: &AppHandle) -> bool {
    !flag_path(app, "morning-off").map(|p| p.exists()).unwrap_or(false)
}

fn set_morning(app: &AppHandle, on: bool) {
    if let Some(p) = flag_path(app, "morning-off") {
        if on {
            let _ = fs::remove_file(p);
        } else {
            if let Some(d) = p.parent() {
                let _ = fs::create_dir_all(d);
            }
            let _ = fs::write(p, b"");
        }
    }
}

/// Windows PC: open at login is on from the start, so the dashboard is the first thing on screen.
/// Done once; after that the "Open at Login" toggle in the tray decides.
#[cfg(all(windows, not(debug_assertions)))]
fn open_at_login_by_default(app: &AppHandle) {
    let Some(flag) = flag_path(app, "login-default-set") else { return };
    if flag.exists() {
        return;
    }
    match app.autolaunch().enable() {
        Ok(()) => {
            if let Some(d) = flag.parent() {
                let _ = fs::create_dir_all(d);
            }
            let _ = fs::write(flag, b"");
        }
        Err(e) => log_line(app, &format!("open at login failed: {e}")),
    }
}

/// Fires the "Good morning, ek" notification once a day at 6:00 local time.
fn start_morning_timer(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_day = String::new();
        loop {
            std::thread::sleep(Duration::from_secs(30));
            let now = Local::now();
            let day = now.format("%Y-%m-%d").to_string();
            if now.hour() == 6 && now.minute() < 10 && day != last_day {
                last_day = day;
                if morning_on(&app) {
                    run_js(&app, "window.__ekMorning && window.__ekMorning()");
                }
            }
        }
    });
}

// ---------- updates ----------

fn check_updates(app: AppHandle, manual: bool) {
    tauri::async_runtime::spawn(async move {
        let say = |title: &str, msg: String| {
            app.dialog().message(msg).title(title).kind(MessageDialogKind::Info).show(|_| {});
        };
        let updater = match app.updater() {
            Ok(u) => u,
            Err(e) => {
                if manual {
                    say("Couldn't check for updates", e.to_string());
                }
                return;
            }
        };
        match updater.check().await {
            Ok(Some(update)) => {
                let version = update.version.clone();
                match update.download_and_install(|_, _| {}, || {}).await {
                    Ok(()) => {
                        let handle = app.clone();
                        app.dialog()
                            .message(format!(
                                "Morning HQ {version} is installed. Restart now to start using it."
                            ))
                            .title("Update ready")
                            .buttons(MessageDialogButtons::OkCancelCustom(
                                "Restart".into(),
                                "Later".into(),
                            ))
                            .show(move |restart| {
                                if restart {
                                    handle.restart();
                                }
                            });
                    }
                    Err(e) => {
                        if manual {
                            say("Update failed", e.to_string());
                        }
                    }
                }
            }
            Ok(None) => {
                if manual {
                    let v = app.package_info().version.to_string();
                    say("You're up to date", format!("Morning HQ {v} is the latest version."));
                }
            }
            Err(e) => {
                if manual {
                    say("Couldn't check for updates", e.to_string());
                }
            }
        }
    });
}

// ---------- menus ----------

struct Toggles {
    login: Vec<CheckMenuItem<Wry>>,
    morning: Vec<CheckMenuItem<Wry>>,
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "open" => show(app),
        "quick" => quick_add(app),
        "sync" => {
            show(app);
            run_js(app, "window.__ekSync && window.__ekSync()");
        }
        "reload" => reload(app),
        "fullscreen" => {
            show(app);
            full_screen(app, None);
        }
        "updates" => check_updates(app.clone(), true),
        "login" => {
            let al = app.autolaunch();
            let on = !al.is_enabled().unwrap_or(false);
            let _ = if on { al.enable() } else { al.disable() };
            let now = al.is_enabled().unwrap_or(on);
            for i in &app.state::<Toggles>().login {
                let _ = i.set_checked(now);
            }
        }
        "morning" => {
            let on = !morning_on(app);
            set_morning(app, on);
            for i in &app.state::<Toggles>().morning {
                let _ = i.set_checked(on);
            }
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

fn build_menus(app: &AppHandle) -> tauri::Result<()> {
    let login_on = app.autolaunch().is_enabled().unwrap_or(false);
    let morning = morning_on(app);
    let shortcut_label = if cfg!(target_os = "macos") { "⌘⇧Space" } else { "Ctrl+Shift+Space" };

    // Tray (menu bar extra on the Mac, notification area on Windows)
    let t_login = CheckMenuItem::with_id(app, "login", "Open at Login", true, login_on, None::<&str>)?;
    let t_morning = CheckMenuItem::with_id(app, "morning", "Morning Notification", true, morning, None::<&str>)?;
    let tray_menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Morning HQ", true, None::<&str>)?,
            &MenuItem::with_id(app, "quick", format!("Quick Add…   {shortcut_label}"), true, None::<&str>)?,
            &MenuItem::with_id(app, "sync", "Sync with Todoist", true, None::<&str>)?,
            &MenuItem::with_id(app, "reload", "Reload", true, None::<&str>)?,
            &MenuItem::with_id(app, "fullscreen", "Full Screen On/Off", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &t_login,
            &t_morning,
            &MenuItem::with_id(app, "updates", "Check for Updates…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit Morning HQ", true, None::<&str>)?,
        ],
    )?;

    #[cfg(target_os = "macos")]
    let icon = Image::from_bytes(include_bytes!("../icons/tray@2x.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))?;

    TrayIconBuilder::with_id("tray")
        .icon(icon)
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip("Morning HQ")
        .menu(&tray_menu)
        // Mac: click shows the menu, like every menu bar extra. Windows: click opens the app, right-click shows the menu.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if !cfg!(target_os = "macos") {
                    show(tray.app_handle());
                }
            }
        })
        .build(app)?;

    let mut toggles = Toggles { login: vec![t_login], morning: vec![t_morning] };

    // Mac menu bar. Windows apps like this one don't have a menu bar, so it's Mac only.
    #[cfg(target_os = "macos")]
    {
        let m_login = CheckMenuItem::with_id(app, "login", "Open at Login", true, login_on, None::<&str>)?;
        let m_morning = CheckMenuItem::with_id(app, "morning", "Morning Notification", true, morning, None::<&str>)?;
        let about = AboutMetadata {
            name: Some("Morning HQ".into()),
            version: Some(app.package_info().version.to_string()),
            copyright: Some("ek".into()),
            ..Default::default()
        };
        let menu = Menu::with_items(
            app,
            &[
                &Submenu::with_items(
                    app,
                    "Morning HQ",
                    true,
                    &[
                        &PredefinedMenuItem::about(app, Some("About Morning HQ"), Some(about))?,
                        &MenuItem::with_id(app, "updates", "Check for Updates…", true, None::<&str>)?,
                        &PredefinedMenuItem::separator(app)?,
                        &m_login,
                        &m_morning,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::services(app, None)?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::hide(app, None)?,
                        &PredefinedMenuItem::hide_others(app, None)?,
                        &PredefinedMenuItem::show_all(app, None)?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::quit(app, None)?,
                    ],
                )?,
                &Submenu::with_items(
                    app,
                    "File",
                    true,
                    &[
                        &MenuItem::with_id(app, "quick", "Quick Add…", true, Some("CmdOrCtrl+N"))?,
                        &MenuItem::with_id(app, "sync", "Sync with Todoist", true, Some("CmdOrCtrl+S"))?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::close_window(app, None)?,
                    ],
                )?,
                &Submenu::with_items(
                    app,
                    "Edit",
                    true,
                    &[
                        &PredefinedMenuItem::undo(app, None)?,
                        &PredefinedMenuItem::redo(app, None)?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::cut(app, None)?,
                        &PredefinedMenuItem::copy(app, None)?,
                        &PredefinedMenuItem::paste(app, None)?,
                        &PredefinedMenuItem::select_all(app, None)?,
                    ],
                )?,
                &Submenu::with_items(
                    app,
                    "View",
                    true,
                    &[
                        &MenuItem::with_id(app, "reload", "Reload", true, Some("CmdOrCtrl+R"))?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::fullscreen(app, None)?,
                    ],
                )?,
                &Submenu::with_items(
                    app,
                    "Window",
                    true,
                    &[
                        &PredefinedMenuItem::minimize(app, None)?,
                        &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
                        &PredefinedMenuItem::separator(app)?,
                        &MenuItem::with_id(app, "open", "Morning HQ", true, Some("CmdOrCtrl+0"))?,
                    ],
                )?,
            ],
        )?;
        app.set_menu(menu)?;
        toggles.login.push(m_login);
        toggles.morning.push(m_morning);
    }

    app.manage(toggles);
    app.on_menu_event(on_menu);
    Ok(())
}

// ---------- window ----------

fn build_window(app: &AppHandle) -> tauri::Result<()> {
    let handle = app.clone();
    // Host of the page currently shown. While that's a sign-in page (anything other than the
    // dashboard), every https hop stays in the window, whichever provider the login goes through.
    let current = Arc::new(Mutex::new(String::new()));
    let current_load = current.clone();
    app.manage(CurrentHost(current.clone()));
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Morning HQ")
        .inner_size(1280.0, 820.0)
        .min_inner_size(400.0, 640.0)
        .center()
        .background_color(BG)
        .theme(Some(Theme::Dark))
        .initialization_script(INJECT)
        .zoom_hotkeys_enabled(false)
        .on_page_load(move |_window, payload| {
            if let Ok(mut h) = current_load.lock() {
                *h = payload.url().host_str().unwrap_or_default().to_string();
            }
        })
        .on_navigation(move |url| {
            if stays_inside(url) {
                return true;
            }
            let signing_in = current
                .lock()
                .map(|h| !matches!(h.as_str(), "" | HOST | "tauri.localhost" | "localhost"))
                .unwrap_or(false);
            if signing_in && url.scheme() == "https" {
                return true;
            }
            log_line(&handle, &format!("opened in browser: {url}"));
            let _ = handle.opener().open_url(url.as_str(), None::<&str>);
            false
        });

    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Transparent)
        .hidden_title(true)
        .user_agent(MAC_UA);

    let window = builder.build()?;

    // Closing the window keeps the app running in the menu bar / tray, like Mail or Slack.
    let w = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = w.hide();
        }
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just brings the running app forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename("window-state-v2.json")
                // Full screen is only for starting at login, so it isn't remembered.
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE & !StateFlags::FULLSCREEN)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![AT_LOGIN])))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        quick_add(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![open_external, notify, set_chrome, set_full_screen])
        .setup(|app| {
            let handle = app.handle().clone();
            build_window(&handle)?;
            #[cfg(all(windows, not(debug_assertions)))]
            open_at_login_by_default(&handle);
            // Started at login: a normal window (ek turned off automatic full screen in 1.1.1).
            if std::env::args().any(|a| a == AT_LOGIN) {
                show(&handle);
            }
            build_menus(&handle)?;
            // If another app already owns the shortcut, carry on without it.
            if let Err(e) = handle.global_shortcut().register(SHORTCUT) {
                log_line(&handle, &format!("quick add shortcut unavailable: {e}"));
            }
            start_morning_timer(handle.clone());
            // Quiet update check shortly after launch, then every 6 hours.
            let h = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio_sleep(Duration::from_secs(8)).await;
                loop {
                    check_updates(h.clone(), false);
                    tokio_sleep(Duration::from_secs(6 * 60 * 60)).await;
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Morning HQ")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen { .. } = event {
                show(app);
            }
            let _ = (app, &event);
        });
}

async fn tokio_sleep(d: Duration) {
    // Avoid pulling tokio in directly; a blocking sleep on a worker thread is fine here.
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}
