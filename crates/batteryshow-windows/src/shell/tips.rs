//! Common-controls tooltips are scoped to each physical hit rectangle.
use crate::layout::{px, Frame, HEIGHT};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, RECT},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
};

pub struct Tips {
    hwnd: HWND,
    target: HWND,
    strings: RefCell<Vec<Vec<u16>>>,
}

impl Tips {
    pub fn new(target: HWND) -> Self {
        // SAFETY: common controls are initialized on the owning UI thread,
        // target is the live layered window, the tooltip has no child data.
        let hwnd = unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            });
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP,
                0,
                0,
                0,
                0,
                target,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        Self {
            hwnd,
            target,
            strings: RefCell::new(Vec::new()),
        }
    }

    pub fn reset(&self, frame: Option<&Frame>, light: bool) {
        if self.hwnd.is_null() {
            return;
        }
        let old = self.strings.take();
        // SAFETY: synchronous tooltip messages copy the TOOLINFO fields.
        // Old strings are retained until DELTOOL, new ones until the next reset.
        unsafe {
            let mut tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_SUBCLASS | TTF_TRANSPARENT,
                hwnd: self.target,
                ..Default::default()
            };
            for i in 0..old.len() {
                tool.uId = i + 1;
                SendMessageW(
                    self.hwnd,
                    TTM_DELTOOLW,
                    0,
                    (&tool as *const TTTOOLINFOW) as isize,
                );
            }
            let Some(frame) = frame else { return };
            let theme = if light {
                w!("Explorer")
            } else {
                w!("DarkMode_Explorer")
            };
            SetWindowTheme(self.hwnd, theme, null());
            SendMessageW(
                self.hwnd,
                TTM_SETMAXTIPWIDTH,
                0,
                px(340, frame.dpi) as isize,
            );
            let mut strings = Vec::new();
            for (i, slot) in frame.slots.iter().enumerate() {
                let text = slot
                    .device
                    .as_ref()
                    .map_or("Show all devices", |d| d.name.as_str());
                let mut utf: Vec<_> = text.encode_utf16().chain([0]).collect();
                tool.lpszText = utf.as_mut_ptr();
                tool.uId = i + 1;
                tool.rect = RECT {
                    left: slot.left,
                    right: slot.right,
                    top: 0,
                    bottom: px(HEIGHT, frame.dpi),
                };
                SendMessageW(
                    self.hwnd,
                    TTM_ADDTOOLW,
                    0,
                    (&tool as *const TTTOOLINFOW) as isize,
                );
                strings.push(utf);
            }
            self.strings.replace(strings);
        }
    }

    pub fn stop(&self) {
        // SAFETY: destroy the owned tooltip before destroying its target.
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}
