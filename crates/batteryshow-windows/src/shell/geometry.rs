//! UI Automation may synchronously message Explorer. Keep all COM interfaces
//! on a dedicated MTA thread and publish only completed geometry samples.
use crate::layout::{px, Frame, Occupancy, Recovery, Rect, Space, Taskbar};
use std::{
    io,
    ptr::null_mut,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::Interface,
    Win32::{
        Foundation::HWND as ComWindow,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::Accessibility::*,
    },
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

pub struct Sample {
    pub started: Instant,
    pub completed: Instant,
    pub bar: Taskbar,
    pub space: Space,
}

/// Cheap Win32 checks are independent of the UI Automation worker. In
/// particular a stalled provider must not leave the overlay on top of a game.
fn taskbar() -> Option<(HWND, Taskbar)> {
    // SAFETY: all HWNDs are borrowed for a single observation. Each handle is
    // checked before use and none is passed to another thread.
    unsafe {
        let hwnd = FindWindowW(w!("Shell_TrayWnd"), std::ptr::null());
        let rect = bounds(hwnd)?;
        let dpi = GetDpiForWindow(hwnd) as i32;
        if !rect.visible_taskbar(
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
            dpi,
        ) {
            return None;
        }
        let tray = FindWindowExW(hwnd, null_mut(), w!("TrayNotifyWnd"), std::ptr::null());
        let tray_left = bounds(tray)
            .filter(|r| {
                r.left > rect.left
                    && r.left < rect.right
                    && r.bottom > rect.top
                    && r.top < rect.bottom
            })
            .map(|r| r.left);
        Some((
            hwnd,
            Taskbar {
                handle: hwnd as usize,
                bounds: rect,
                dpi,
                tray_left,
            },
        ))
    }
}

fn root_at(x: i32, y: i32) -> HWND {
    // SAFETY: point is in screen pixels. Both lookups can safely return null.
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }
}

pub fn visible() -> Option<Taskbar> {
    let (hwnd, bar) = taskbar()?;
    // SAFETY: the foreground handle is borrowed, the DWM output is a writable
    // RECT. No application is activated or sent an input message.
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_null()
            || foreground == hwnd
            || foreground == GetDesktopWindow()
            || foreground == GetShellWindow()
        {
            return Some(bar);
        }
        let screen = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        if !bounds(foreground).is_some_and(|r| r.covers_primary(screen.0, screen.1)) {
            return Some(bar);
        }
        // GetWindowRect includes invisible resize borders. Exclude them before
        // treating a maximized application as full-screen.
        let mut frame = RECT::default();
        if DwmGetWindowAttribute(
            foreground,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        ) >= 0
            && !rect(frame).covers_primary(screen.0, screen.1)
        {
            return Some(bar);
        }
        // Wallpaper hosts and some desktop windows fill the monitor even as
        // the taskbar remains exposed. Probe outside our own indicator.
        let y = bar.bounds.top + (bar.bounds.bottom - bar.bounds.top) / 2;
        let over_clock = root_at(bar.bounds.right - px(22, bar.dpi), y);
        (over_clock == hwnd || root_at(bar.bounds.left + px(8, bar.dpi), y) == hwnd).then_some(bar)
    }
}

pub fn recovery(hwnd: HWND, frame: &Frame, bar: Taskbar) -> Recovery {
    frame.recovery(bounds(hwnd), bar, |x, y| root_at(x, y) as usize)
}

pub fn start(controller: crate::runtime::Controller) -> io::Result<Receiver<Option<Sample>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("taskbar-geometry".into())
        .spawn(move || {
            // SAFETY: this new thread owns its MTA. No COM pointer escapes the loop.
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return;
            }
            let mut reader = None;
            loop {
                // In the tray-only state there is no reason to walk the
                // Explorer accessibility tree, even if a WebView is open.
                let started = Instant::now();
                let active = !controller.snapshot().indicators.is_empty();
                let sample = if let Some((hwnd, bar)) = active.then(taskbar).flatten() {
                    if reader.is_none() {
                        reader = Reader::new().ok();
                    }
                    let space = match reader.as_ref().map(|r| r.sample(hwnd, bar)) {
                        Some(Ok(space)) => space,
                        _ => {
                            reader = None;
                            Space::Unknown
                        }
                    };
                    Some(Sample {
                        started,
                        completed: Instant::now(),
                        bar,
                        space,
                    })
                } else {
                    None
                };
                if tx.send(sample).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(650));
            }
            drop(reader);
            // SAFETY: matches the successful initialization above.
            unsafe { CoUninitialize() };
        })?;
    Ok(rx)
}

struct Reader {
    automation: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    condition: IUIAutomationCondition,
}

impl Reader {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: called only on the initialized geometry thread. Query only
        // cached properties so reading the controls needs one cross-process call.
        unsafe {
            let automation: IUIAutomation = match CoCreateInstance::<_, IUIAutomation2>(
                &CUIAutomation8,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                Ok(automation) => {
                    // Bound accessibility calls so a busy Explorer can be retried.
                    let _ = automation.SetConnectionTimeout(1000);
                    let _ = automation.SetTransactionTimeout(1500);
                    automation.cast()?
                }
                Err(_) => CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?,
            };
            let cache = automation.CreateCacheRequest()?;
            for id in [
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_ClassNamePropertyId,
                UIA_IsOffscreenPropertyId,
            ] {
                cache.AddProperty(id)?;
            }
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            let condition = automation.CreateTrueCondition()?;
            Ok(Self {
                automation,
                cache,
                condition,
            })
        }
    }

    fn sample(&self, hwnd: HWND, task: Taskbar) -> windows::core::Result<Space> {
        // SAFETY: Explorer HWNDs are borrowed for a single sample. Each failed
        // lookup aborts this sample, including when Explorer is being restarted.
        unsafe {
            let bar = task.bounds;
            let mut occupied = Occupancy::default();
            if let Some(left) = task.tray_left {
                occupied.tray(left);
            }
            let root = self.automation.ElementFromHandle(ComWindow(hwnd))?;
            let items =
                root.FindAllBuildCache(TreeScope_Descendants, &self.condition, &self.cache)?;
            for i in 0..items.Length()? {
                let item = items.GetElement(i)?;
                if item.CachedIsOffscreen()?.as_bool() {
                    continue;
                }
                let r = item.CachedBoundingRectangle()?;
                if r.right <= r.left
                    || r.top >= bar.bottom
                    || r.bottom <= bar.top
                    || r.bottom <= r.top
                {
                    continue;
                }
                let class = item.CachedClassName()?.to_string();
                if class.starts_with("SystemTray.") || class == "TrayNotifyWnd" {
                    if r.left > bar.left && r.left < bar.right {
                        occupied.tray(r.left);
                    }
                    continue;
                }
                let role = item.CachedControlType()?;
                if [
                    UIA_ButtonControlTypeId,
                    UIA_SplitButtonControlTypeId,
                    UIA_TabItemControlTypeId,
                    UIA_ListItemControlTypeId,
                    UIA_CheckBoxControlTypeId,
                    UIA_EditControlTypeId,
                    UIA_MenuItemControlTypeId,
                    UIA_RadioButtonControlTypeId,
                    UIA_HyperlinkControlTypeId,
                ]
                .contains(&role)
                    || class.contains("TaskListButton")
                    || class.ends_with("ToggleButton")
                {
                    occupied.control(r.left, r.right);
                }
            }
            if taskbar().map(|(_, b)| b) != Some(task) {
                return Ok(Space::Unknown);
            }
            Ok(occupied.position(bar, task.dpi))
        }
    }
}

fn bounds(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: both calls validate the borrowed handle, r has full RECT size.
    if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) == 0 || GetWindowRect(hwnd, &mut r) == 0 } {
        return None;
    }
    Some(rect(r))
}

fn rect(r: RECT) -> Rect {
    Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}
