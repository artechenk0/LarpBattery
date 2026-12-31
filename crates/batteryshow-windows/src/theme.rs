//! Windows and application mode are independent. In Demo, use UISettings
//! and the composition attribute without opening any per-user registry key.
use std::ptr::{null, null_mut};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
        System::Registry::*,
        UI::WindowsAndMessaging::FindWindowW,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Theme {
    pub system_light: bool,
    pub app_light: bool,
    pub transparent: bool,
}

fn flag(name: PCWSTR) -> Option<bool> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: name is a static UTF-16 literal. Read one DWORD into four live bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(value != 0)
}

pub fn current(demo: bool) -> Theme {
    if !demo {
        let app_light = flag(w!("AppsUseLightTheme")).unwrap_or(false);
        return Theme {
            system_light: flag(w!("SystemUsesLightTheme")).unwrap_or(app_light),
            app_light,
            transparent: flag(w!("EnableTransparency")).unwrap_or(false),
        };
    }
    let settings = UISettings::new().ok();
    let app_light = settings
        .as_ref()
        .and_then(|s| s.GetColorValue(UIColorType::Background).ok())
        .is_some_and(|c| u16::from(c.R) + u16::from(c.G) + u16::from(c.B) > 382);
    let mut dark = 0i32;
    // SAFETY: borrow the taskbar HWND for a single BOOL query. A failed
    // attribute lookup falls back to the current application theme.
    let system_light = unsafe {
        let bar = FindWindowW(w!("Shell_TrayWnd"), null());
        if !bar.is_null()
            && DwmGetWindowAttribute(
                bar,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&mut dark as *mut i32).cast(),
                size_of::<i32>() as u32,
            ) >= 0
        {
            dark == 0
        } else {
            app_light
        }
    };
    let transparent = settings.is_some_and(|s| s.AdvancedEffectsEnabled().unwrap_or(false));
    Theme {
        app_light,
        system_light,
        transparent,
    }
}
