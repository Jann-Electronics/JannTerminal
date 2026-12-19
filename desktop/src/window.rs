//! The desktop window: the splash while the page loads, the main window on the local server's page and the commands
//! of the page's own title bar. What is specific to this app (dialogs and other commands) goes in desktop.rs.
//!
//! The page calls these commands from ui/src/app/core/window-frame.ts. The page comes from the local server, so
//! Tauri counts it as a remote origin: the commands are declared in build.rs and allowed in capabilities/.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{App, AppHandle, Manager, State, Theme, WebviewUrl, WebviewWindowBuilder, Window};
use tauri_runtime::ResizeDirection;

/// The app's background (#00080a): the window and the splash paint it before the page does (no white flash)
pub const BACKGROUND: Color = Color(0x00, 0x08, 0x0a, 0xff);
/// The splash stays at least this long, so it doesn't just flicker
const SPLASH_MIN: Duration = Duration::from_millis(1000);
/// The main window shows by then even if its page never reported it loaded
const SPLASH_MAX: Duration = Duration::from_secs(10);

/// Window state the commands use
pub struct Frame {
    /// The page draws the title bar (the native caption is off)
    pub custom: bool,
    /// Where errors go: the app's log
    pub log: fn(String),
}

/// Size and behavior of the main window
pub struct MainWindow {
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    /// The page gets the files dropped on it. Tauri's own drop handler swallows the drop on Windows: this turns it
    /// off
    pub page_drops: bool,
}

/// The page draws the title bar
#[tauri::command]
pub fn window_frame(frame: State<'_, Frame>) -> bool {
    frame.custom
}

/// drag | top | topleft | topright (follow the mouse while the button is down: the system move / resize loop,
/// with Snap) or minimize | maximize | restore | close
#[tauri::command]
pub fn window_cmd(window: Window, frame: State<'_, Frame>, cmd: String) -> bool {
    let res = match cmd.as_str() {
        "drag" => window.start_dragging(),
        "top" => window.start_resize_dragging(ResizeDirection::North),
        "topleft" => window.start_resize_dragging(ResizeDirection::NorthWest),
        "topright" => window.start_resize_dragging(ResizeDirection::NorthEast),
        "minimize" => window.minimize(),
        "maximize" => window.maximize(),
        "restore" => window.unmaximize(),
        "close" => window.close(),
        _ => return false,
    };
    if let Err(e) = &res {
        (frame.log)(format!("window {cmd}: {e}"));
    }
    res.is_ok()
}

#[tauri::command]
pub fn window_maximized(window: Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

/// light | dark | system: the window border (and the native caption, when it is on) in the page's theme
#[tauri::command]
pub fn window_theme(window: Window, theme: String) -> bool {
    let theme = match theme.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    window.set_theme(theme).is_ok()
}

/// Show the main window and close the splash (once, whether the page load or the maximum fires it)
fn reveal(app: &AppHandle, done: &AtomicBool) {
    if done.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.set_focus();
    }
    if let Some(splash) = app.get_webview_window("splash") {
        let _ = splash.close();
    }
}

/// For Tauri's `setup`: open the splash (the splash/ page, frontendDist of tauri.conf.json) and the hidden main
/// window on `url`. The main window shows once its page has loaded: no sooner than SPLASH_MIN, no later than
/// SPLASH_MAX. The title is the productName of tauri.conf.json; `Frame` must be registered (`manage`).
pub fn open(app: &mut App, url: &str, main: MainWindow) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let done = Arc::new(AtomicBool::new(false));
    let title = app.package_info().name.clone();
    let custom = app.state::<Frame>().custom;

    WebviewWindowBuilder::new(app, "splash", WebviewUrl::App("index.html".into()))
        .title(&title)
        .inner_size(720.0, 400.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .center()
        .background_color(BACKGROUND)
        .build()?;

    let (handle, d) = (app.handle().clone(), done.clone());
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.parse()?))
        .title(&title)
        .inner_size(main.size.0, main.size.1)
        .min_inner_size(main.min_size.0, main.min_size.1)
        .decorations(!custom)
        // dark until the page sends its theme (window_theme)
        .theme(Some(Theme::Dark))
        .background_color(BACKGROUND)
        // hidden until its page has loaded: the splash covers the wait
        .visible(false)
        .on_page_load(move |_, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let (handle, d) = (handle.clone(), d.clone());
                thread::spawn(move || {
                    thread::sleep(SPLASH_MIN.saturating_sub(started.elapsed()));
                    reveal(&handle, &d);
                });
            }
        });
    if main.page_drops {
        builder = builder.disable_drag_drop_handler();
    }
    builder.build()?;

    let handle = app.handle().clone();
    thread::spawn(move || {
        thread::sleep(SPLASH_MAX);
        reveal(&handle, &done);
    });
    Ok(())
}
