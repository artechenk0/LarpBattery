//! A single explicit WinRT probe. Never register the application, create
//! shortcuts, impersonate another sender or fall back to another channel.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{h, HSTRING},
    Data::Xml::Dom::XmlDocument,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
};

static PENDING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub async fn test_notification(app: tauri::AppHandle) -> Result<(), String> {
    if PENDING.swap(true, Ordering::AcqRel) {
        return Err("A notification request is already in progress.".into());
    }
    let id = app.config().identifier.clone();
    let result = tauri::async_runtime::spawn_blocking(move || probe(&id)).await;
    PENDING.store(false, Ordering::Release);
    result.map_err(|e| e.to_string())?
}

fn probe(id: &str) -> Result<(), String> {
    // SAFETY: this worker owns a matching RoUninitialize for every successful
    // RoInitialize. All WinRT objects drop inside send before teardown.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|e| e.to_string())?;
    let result = send(id);
    // SAFETY: same worker, no await or thread switch since initialization.
    unsafe { RoUninitialize() };
    result
}

fn send(id: &str) -> Result<(), String> {
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))
        .map_err(|e| format!("Windows could not create the BatteryShow sender: {e}"))?;
    let setting = notifier
        .Setting()
        .map_err(|e| format!("Cannot check notification settings: {e}"))?;
    if setting != NotificationSetting::Enabled {
        let reason = match setting {
            NotificationSetting::DisabledForApplication => "disabled for this app",
            NotificationSetting::DisabledForUser => "disabled for this user",
            NotificationSetting::DisabledByGroupPolicy => "blocked by policy",
            NotificationSetting::DisabledByManifest => "blocked by app configuration",
            _ => "unavailable",
        };
        return Err(format!("Notifications are {reason}."));
    }
    let doc = XmlDocument::new().map_err(|e| e.to_string())?;
    doc.LoadXml(h!(r#"
        <toast><visual><binding template="ToastGeneric">
            <text>Test notification</text>
            <text>BatteryShow is testing Windows notifications. No devices were queried.</text>
        </binding></visual></toast>"#))
        .map_err(|e| e.to_string())?;
    let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| e.to_string())?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("Windows rejected the request: {e}"))
}
