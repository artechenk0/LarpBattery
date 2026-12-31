//! Use only our own sender identity. No registration, shortcuts, impersonation
//! or notification-related changes to the user profile.
use batteryshow_windows::app::Notice;
use windows::{
    core::HSTRING,
    Data::Xml::Dom::XmlDocument,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
};

pub fn show(notice: &Notice) -> Result<(), String> {
    // SAFETY: this worker owns a matching RoUninitialize for every successful
    // RoInitialize. All WinRT objects drop inside send before teardown.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|e| e.to_string())?;
    let result = send(notice);
    // SAFETY: same worker, no await or thread switch since initialization.
    unsafe { RoUninitialize() };
    result
}

fn send(notice: &Notice) -> Result<(), String> {
    let notifier =
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("BatteryShow"))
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
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let xml = format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape(&notice.title),
        escape(&notice.message)
    );
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|e| e.to_string())?;
    let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| e.to_string())?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("Windows rejected the request: {e}"))
}
