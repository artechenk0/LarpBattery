//! Win11 flyouts use the transient DWM material. Only make the HTML surface
//! translucent if Windows actually accepted the material for the entire HWND.
use crate::theme::Theme;
use tauri::WebviewWindow;
use windows_sys::Win32::{Graphics::Dwm::*, UI::Controls::MARGINS};

pub(super) fn apply(window: &WebviewWindow, theme: Theme) -> bool {
    let Ok(handle) = window.hwnd() else {
        return false;
    };
    let hwnd = handle.0;
    let set = |attribute: DWMWINDOWATTRIBUTE, value: i32| {
        // SAFETY: hwnd belongs to this WebView window. The BOOL and enum
        // attributes below all take one 32-bit value, copied synchronously.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const i32).cast(),
                size_of::<i32>() as u32,
            ) >= 0
        }
    };
    let extend = |margin| {
        let margins = MARGINS {
            cxLeftWidth: margin,
            cxRightWidth: margin,
            cyTopHeight: margin,
            cyBottomHeight: margin,
        };
        // SAFETY: borrowed HWND and a complete stack-allocated MARGINS. DWM
        // reads it during the call. Negative margins cover the whole client
        // area as the flyout grows from the device list to Settings.
        unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0 }
    };
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(!theme.app_light));
    if theme.transparent && set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW) && extend(-1) {
        return true;
    }
    set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
    extend(0);
    false
}
