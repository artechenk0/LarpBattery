#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(test, windows))]
mod layout;
#[cfg(any(test, all(windows, feature = "webview")))]
mod lifecycle;
#[cfg(all(windows, feature = "webview"))]
mod popup;
#[cfg(any(test, windows))]
mod raster;
#[cfg(windows)]
mod runtime;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod theme;

#[cfg(not(windows))]
fn main() {
    eprintln!("BatteryShow requires Windows 11.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (demo, background) = match args.as_slice() {
        [] => (false, false),
        [mode] if mode == "--demo" => (true, false),
        [mode] if mode == "--background" => (false, true),
        [mode, path] if mode == "--read-g435" || mode == "--guard-g435" => {
            let code = batteryshow_windows::hardware::child(
                path.to_str().unwrap_or_default(),
                mode == "--read-g435",
            );
            std::process::exit(code);
        }
        _ => {
            shell::message(
                "Use BatteryShow.exe, BatteryShow.exe --demo or BatteryShow.exe --background.",
            );
            return;
        }
    };
    if let Err(error) = run(demo, background) {
        shell::message(&format!("Could not start BatteryShow.\n{error}"));
    }
}

#[cfg(windows)]
fn run(demo: bool, background: bool) -> Result<(), Box<dyn std::error::Error>> {
    use windows_sys::{
        core::w,
        Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
            System::Threading::CreateMutexW,
        },
    };
    struct Instance(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for Instance {
        fn drop(&mut self) {
            // SAFETY: one successful CreateMutexW, no other owner of this handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    shell::initialize_dpi();
    // SAFETY: non-owning named mutex, default security, session-local UTF-16
    // literal. Keep a handle for the entire overlay lifetime to avoid duplicates.
    let (handle, error) = unsafe {
        (
            CreateMutexW(std::ptr::null(), 0, w!(r"Local\BatteryShow.Desktop")),
            GetLastError(),
        )
    };
    if handle.is_null() {
        return Err(std::io::Error::from_raw_os_error(error as i32).into());
    }
    let _instance = Instance(handle);
    if error == ERROR_ALREADY_EXISTS {
        if !background {
            shell::message("BatteryShow is already running. Use the tray icon or exit it before switching modes.");
        }
        return Ok(());
    }

    // Fail before registering startup or touching a receiver if the user
    // could not open Settings. This version check creates no WebView.
    #[cfg(feature = "webview")]
    tauri::webview_version().map_err(|error| {
        std::io::Error::other(format!(
            "Microsoft Edge WebView2 Runtime is required. Install it and try again.\n{error}"
        ))
    })?;
    let controller = runtime::Controller::start(demo)?;
    #[cfg(feature = "webview")]
    let result = popup::run(controller.clone(), background);
    #[cfg(not(feature = "webview"))]
    let result = shell::standalone(controller.clone()).map_err(Into::into);
    controller.stop();
    result
}
