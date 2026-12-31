//! One transient WebView2 window. Hide the first paint until the current
//! theme and content height have been received by the React client.
use crate::{
    lifecycle::{Effect, Phase, Request},
    runtime::Controller,
    shell::{self, Action},
    theme::{self, Theme},
};
use batteryshow_windows::app::{Command, Snapshot};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

mod backdrop;

const LABEL: &str = "readings";
const WIDTH: f64 = 388.0;
const MAX_HEIGHT: f64 = 560.0;
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default, Serialize, Clone)]
struct Navigation {
    serial: u32,
    settings: bool,
    rename: Option<String>,
}

#[derive(Default)]
struct WindowState {
    phase: Phase,
    started: Option<Instant>,
    openings: u32,
    navigation: Navigation,
    theme: Option<Theme>,
    acrylic: bool,
    height: u32,
}

#[derive(Serialize)]
struct Panel {
    snapshot: Snapshot,
    navigation: Navigation,
    light: bool,
    transparency: bool,
}

/// A transient WebView data directory only for the demo. It never uses the
/// normal WebView profile or BatteryShow's settings directory.
struct DemoDirectory(Option<PathBuf>);
impl Drop for DemoDirectory {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            for _ in 0..10 {
                if std::fs::remove_dir_all(&path).is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

pub fn run(controller: Controller, background: bool) -> Result<(), Box<dyn std::error::Error>> {
    let directory = if controller.demo {
        let path = std::env::temp_dir().join(format!(
            "BatteryShow-Demo-{:?}",
            windows::core::GUID::new()?
        ));
        std::fs::create_dir(&path)?;
        Some(path)
    } else {
        None
    };
    let _demo_directory = DemoDirectory(directory.clone());
    let app = tauri::Builder::default()
        .manage(controller.clone())
        .manage(directory)
        .manage(Mutex::new(WindowState::default()))
        .invoke_handler(tauri::generate_handler![
            panel, submit, fit, painted, dismiss
        ])
        .build(tauri::generate_context!())?;
    let handle = app.handle().clone();
    shell::install(controller, move |action| {
        let (request, settings, rename) = match action {
            Action::Open => (Request::Open, false, None),
            Action::Settings => (Request::Open, true, None),
            Action::Rename(id) => (Request::Open, true, Some(id)),
            Action::Toggle => (Request::Toggle, false, None),
            Action::Exit => (Request::Exit, false, None),
        };
        dispatch(&handle, request, settings, rename);
    })?;
    app.run_return(move |app, event| match event {
        RunEvent::Ready if !background => dispatch(app, Request::Open, false, None),
        RunEvent::MainEventsCleared => {
            // Until the React page reports its first paint the hidden window
            // can fail silently (renderer crash, failed IPC or page load).
            // Let the tray retry without interrupting an in-progress build.
            if state(app, |s| {
                s.started.is_some_and(|at| at.elapsed() >= OPEN_TIMEOUT)
            }) && app.get_webview_window(LABEL).is_some()
            {
                dispatch(app, Request::LoadFailed, false, None);
            }
        }
        RunEvent::WindowEvent { label, event, .. } if label == LABEL => match event {
            WindowEvent::Focused(false) => dispatch(app, Request::Dismiss, false, None),
            WindowEvent::Destroyed => {
                let reopen = state(app, |s| {
                    s.started = None;
                    s.phase.closed().then(|| s.navigation.clone())
                });
                if let Some(target) = reopen {
                    dispatch(app, Request::Open, target.settings, target.rename);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let height = state(app, |s| s.height);
                if let Some(window) = app.get_webview_window(LABEL) {
                    let _ = position(&window, height);
                }
            }
            _ => {}
        },
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        RunEvent::Exit => shell::shutdown(),
        _ => {}
    });
    Ok(())
}

#[tauri::command]
fn panel(app: AppHandle) -> Panel {
    let controller = app.state::<Controller>();
    let theme = theme::current(controller.demo);
    let (navigation, changed, mut acrylic) = state(&app, |s| {
        (s.navigation.clone(), s.theme != Some(theme), s.acrylic)
    });
    if changed {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.set_theme(Some(app_theme(theme)));
            acrylic = backdrop::apply(&window, theme);
            if theme.transparent && !acrylic {
                controller.log("Window: native backdrop unavailable, using solid surface".into());
            }
            state(&app, |s| {
                s.theme = Some(theme);
                s.acrylic = acrylic;
            });
        }
    }
    Panel {
        snapshot: (*controller.snapshot()).clone(),
        navigation,
        light: theme.app_light,
        transparency: acrylic,
    }
}

#[tauri::command]
async fn submit(app: AppHandle, command: Command) -> Result<Panel, String> {
    let controller = app.state::<Controller>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || controller.apply(command))
        .await
        .map_err(|e| e.to_string())??;
    Ok(panel(app))
}

#[tauri::command]
fn dismiss(app: AppHandle) {
    dispatch(&app, Request::Dismiss, false, None);
}

#[tauri::command]
fn painted(app: AppHandle) {
    let timing = state(&app, |s| {
        let elapsed = s.started.take()?.elapsed();
        s.openings += 1;
        Some((s.openings, elapsed.as_millis()))
    });
    if let Some((number, millis)) = timing {
        app.state::<Controller>()
            .log(format!("Window {number} first paint: {millis} ms"));
    }
}

#[tauri::command]
async fn fit(app: AppHandle, window: WebviewWindow, height: u32) -> Result<(), String> {
    position(&window, height)?;
    let show = state(&app, |s| {
        s.height = height;
        s.phase.opened()
    });
    if show {
        window.show().map_err(|e| e.to_string())?;
        // The foreground lock can deny focus even when the window is visible.
        // The web page must still finish its reveal animation in that case.
        if let Err(error) = window.set_focus() {
            app.state::<Controller>()
                .log(format!("Window focus: {error}"));
        }
    }
    Ok(())
}

fn state<T>(app: &AppHandle, f: impl FnOnce(&mut WindowState) -> T) -> T {
    let state = app.state::<Mutex<WindowState>>();
    let mut current = state.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut current)
}

fn dispatch(app: &AppHandle, request: Request, settings: bool, rename: Option<String>) {
    let effect = state(app, |s| {
        if matches!(request, Request::LoadFailed)
            && s.started.is_none_or(|at| at.elapsed() < OPEN_TIMEOUT)
        {
            return Effect::None;
        }
        let effect = s.phase.request(request);
        if matches!(effect, Effect::Destroy | Effect::Exit) {
            s.started = None;
        }
        if matches!(effect, Effect::Create | Effect::Focus)
            || (matches!(request, Request::Open)
                && matches!(s.phase, Phase::Reopen | Phase::Opening))
        {
            s.navigation = Navigation {
                serial: s.navigation.serial.wrapping_add(1),
                settings,
                rename,
            };
        }
        if effect == Effect::Create {
            s.started = Some(Instant::now());
            s.height = 260;
            s.theme = None;
            s.acrylic = false;
        }
        effect
    });
    match effect {
        Effect::Create => {
            // Building WebView2 synchronously inside a Windows callback can deadlock.
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(error) = create(&handle) {
                    if let Some(window) = handle.get_webview_window(LABEL) {
                        let _ = window.destroy();
                    } else {
                        state(&handle, |s| {
                            s.started = None;
                            s.phase.closed();
                        });
                    }
                    shell::message(&error);
                }
            });
        }
        Effect::Focus => {
            if let Some(window) = app.get_webview_window(LABEL) {
                let _ = window.set_focus();
            }
        }
        Effect::Destroy => {
            if let Some(window) = app.get_webview_window(LABEL) {
                if window.destroy().is_err() {
                    state(app, |s| s.phase.closed());
                }
            } else {
                state(app, |s| s.phase.closed());
            }
            if matches!(request, Request::LoadFailed) {
                let error =
                    "WebView2 did not display BatteryShow. Try opening it again from the tray.";
                app.state::<Controller>().log(error.into());
                shell::message(error);
            }
        }
        Effect::Exit => app.exit(0),
        Effect::None => {}
    }
}

fn app_theme(theme: Theme) -> tauri::Theme {
    if theme.app_light {
        tauri::Theme::Light
    } else {
        tauri::Theme::Dark
    }
}

fn create(app: &AppHandle) -> Result<(), String> {
    tauri::webview_version().map_err(|e| {
        format!("Microsoft Edge WebView2 Runtime is required to open BatteryShow.\n{e}")
    })?;
    let demo = app.state::<Controller>().demo;
    let theme = theme::current(demo);
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("BatteryShow")
        .inner_size(WIDTH, MAX_HEIGHT)
        .theme(Some(app_theme(theme)))
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .shadow(true)
        .on_navigation(|url| url.host_str() == Some("tauri.localhost") || url.scheme() == "tauri");
    if let Some(path) = app.state::<Option<PathBuf>>().inner() {
        builder = builder.data_directory(path.clone()).incognito(true);
    }
    let window = builder
        .build()
        .map_err(|e| format!("Could not open the WebView2 window.\n{e}"))?;
    if state(app, |s| s.phase == Phase::Exiting) {
        let _ = window.destroy();
    }
    Ok(())
}

fn position(window: &WebviewWindow, height: u32) -> Result<(), String> {
    let Some(monitor) = window.primary_monitor().map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let gap = (8.0 * scale).round() as u32;
    let width = ((WIDTH * scale).round() as u32).min(work.size.width.saturating_sub(2 * gap));
    let height = ((f64::from(height).clamp(100.0, MAX_HEIGHT) * scale).ceil() as u32)
        .min(work.size.height.saturating_sub(2 * gap));
    let pos = tauri::PhysicalPosition::new(
        work.position.x + work.size.width.saturating_sub(width + gap) as i32,
        work.position.y + work.size.height.saturating_sub(height + gap) as i32,
    );
    let size = tauri::PhysicalSize::new(width, height);
    if window.inner_size().ok() != Some(size) {
        window.set_size(size).map_err(|e| e.to_string())?;
    }
    if window.outer_position().ok() != Some(pos) {
        window.set_position(pos).map_err(|e| e.to_string())?;
    }
    Ok(())
}
