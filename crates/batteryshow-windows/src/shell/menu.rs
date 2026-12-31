//! TrackPopupMenu keeps native keyboard and dismissal behavior. Owner drawing
//! uses the application palette even when the taskbar uses a different theme.
use crate::layout::px;
use batteryshow_windows::app::Indicator;
use std::ptr::null;
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, POINT},
        Graphics::Gdi::*,
        UI::{Controls::*, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

pub const OPEN: u32 = 1;
pub const RENAME: u32 = 2;
pub const HIDE: u32 = 3;
pub const REFRESH: u32 = 4;
pub const SETTINGS: u32 = 5;
pub const EXIT: u32 = 6;

fn label(id: u32) -> &'static str {
    match id {
        OPEN => "Open BatteryShow",
        RENAME => "Rename",
        HIDE => "Hide",
        REFRESH => "Refresh",
        SETTINGS => "Settings",
        EXIT => "Exit",
        _ => "",
    }
}

pub fn choose(owner: HWND, device: Option<&Indicator>) -> u32 {
    // SAFETY: owner is a top-level window on this thread. TrackPopupMenu
    // returns an ID, and the menu is destroyed before invoking the action.
    unsafe {
        let handle = CreatePopupMenu();
        if handle.is_null() {
            return 0;
        }
        let append = |id: u32, enabled| {
            let flags = MF_OWNERDRAW | if enabled { MF_ENABLED } else { MF_GRAYED };
            AppendMenuW(handle, flags, id as usize, null());
        };
        if let Some(device) = device {
            append(RENAME, true);
            append(HIDE, true);
            append(REFRESH, device.can_refresh);
        } else {
            append(OPEN, true);
        }
        append(SETTINGS, true);
        append(EXIT, true);
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(owner);
        let choice = TrackPopupMenu(
            handle,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            owner,
            null(),
        );
        DestroyMenu(handle);
        PostMessageW(owner, WM_NULL, 0, 0);
        choice as u32
    }
}

pub fn measure(owner: HWND, lp: LPARAM) {
    if lp == 0 {
        return;
    }
    // SAFETY: WM_MEASUREITEM supplies a writable MEASUREITEMSTRUCT during
    // this synchronous callback. The hidden owner has no child controls.
    unsafe {
        let item = &mut *(lp as *mut MEASUREITEMSTRUCT);
        let dpi = (GetDpiForWindow(owner) as i32).clamp(96, 768);
        item.itemWidth = px(158, dpi) as u32;
        item.itemHeight = px(32, dpi) as u32;
    }
}

pub fn draw(owner: HWND, lp: LPARAM, light: bool) {
    if lp == 0 {
        return;
    }
    // SAFETY: WM_DRAWITEM supplies this structure and live HDC. Restore
    // the DC before deleting the private font. The temporary brush is
    // never selected into a DC and the UTF-16 label lives across DrawTextW.
    unsafe {
        let item = &*(lp as *const DRAWITEMSTRUCT);
        let dpi = (GetDpiForWindow(owner) as i32).clamp(96, 768);
        let selected = item.itemState & ODS_SELECTED != 0;
        let disabled = item.itemState & (ODS_DISABLED | ODS_GRAYED) != 0;
        let background = match (light, selected) {
            (true, false) => 0xfafafa,
            (true, true) => 0xeaeaea,
            (false, false) => 0x282828,
            (false, true) => 0x404040,
        };
        let brush = CreateSolidBrush(background);
        if !brush.is_null() {
            FillRect(item.hDC, &item.rcItem, brush);
            DeleteObject(brush);
        }
        let state = SaveDC(item.hDC);
        if state == 0 {
            return;
        }
        let font = CreateFontW(
            -px(14, dpi),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            CLEARTYPE_QUALITY.into(),
            0,
            w!("Segoe UI"),
        );
        if !font.is_null() {
            SelectObject(item.hDC, font);
        }
        SetBkMode(item.hDC, TRANSPARENT as i32);
        SetTextColor(
            item.hDC,
            if disabled {
                0x888888
            } else if light {
                0x151515
            } else {
                0xffffff
            },
        );
        let mut rect = item.rcItem;
        rect.left += px(14, dpi);
        let utf: Vec<_> = label(item.itemID).encode_utf16().collect();
        DrawTextW(
            item.hDC,
            utf.as_ptr(),
            utf.len() as i32,
            &mut rect,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        RestoreDC(item.hDC, state);
        if !font.is_null() {
            DeleteObject(font);
        }
    }
}
