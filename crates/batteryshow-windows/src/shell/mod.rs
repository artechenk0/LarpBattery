mod geometry;
mod menu;
mod paint;
mod tips;

use crate::{
    layout::{px, Frame, Placement, Recovery, Space, Taskbar, HEIGHT},
    runtime::Controller,
    theme::{self, Theme},
};
use batteryshow_windows::app::{Command, Indicator};

use std::{
    cell::{Cell, OnceCell, RefCell},
    io,
    ptr::{null, null_mut},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
};

pub enum Action {
    Open,
    Toggle,
    Settings,
    Rename(String),
    Exit,
}

const TRAY: u32 = WM_APP + 10;
// The icon resource passed to User32 must be DWORD aligned.
#[repr(align(4))]
struct Icon([u8; include_bytes!("../../icons/tray.png").len()]);
static ICON: Icon = Icon(*include_bytes!("../../icons/tray.png"));

// Keep native handles on the thread that owns the message queue. Windows
// may synchronously re-enter the procedure, including during TrackPopupMenu.
thread_local! {
    static SHELL: OnceCell<Shell> = const { OnceCell::new() };
}

pub fn initialize_dpi() {
    // SAFETY: called before creating the first window. If the manifest has
    // already set DPI awareness Windows rejects the redundant request.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn message(text: &str) {
    let utf: Vec<_> = text.encode_utf16().chain([0]).collect();
    // SAFETY: both null-terminated strings live until this modal call returns.
    unsafe {
        MessageBoxW(
            null_mut(),
            utf.as_ptr(),
            w!("BatteryShow"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

struct Shell {
    owner: HWND,
    indicator: HWND,
    tray: NOTIFYICONDATAW,
    registered: Cell<bool>,
    created: u32,
    samples: Receiver<Option<geometry::Sample>>,
    last_theme: Cell<Instant>,
    invalidated: Cell<Instant>,
    placement: RefCell<Placement>,
    visibility: Cell<&'static str>,
    restored: Cell<Option<Instant>>,
    shown: RefCell<Option<Frame>>,
    controller: Controller,
    theme: Cell<Theme>,
    tips: tips::Tips,
    action: Box<dyn Fn(Action)>,
    stopped: Cell<bool>,
}

pub fn install(controller: Controller, action: impl Fn(Action) + 'static) -> io::Result<()> {
    let samples = geometry::start(controller.clone())?;
    let now = Instant::now();
    // SAFETY: register one process-local class and create both windows on the
    // message thread. No pointer to stack data is retained by the procedure.
    let shell = unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            lpszClassName: w!("BatteryShow.Shell"),
            ..Default::default()
        };
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        if created == 0 || RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let create = |extra| {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | extra,
                class.lpszClassName,
                w!("BatteryShow"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            )
        };
        let owner = create(0);
        if owner.is_null() {
            return Err(io::Error::last_os_error());
        }
        let indicator = create(WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST);
        if indicator.is_null() {
            let err = io::Error::last_os_error();
            DestroyWindow(owner);
            return Err(err);
        }
        let mut tray = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: owner,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: CreateIconFromResourceEx(
                ICON.0.as_ptr(),
                ICON.0.len() as u32,
                1,
                0x30000,
                0,
                0,
                LR_DEFAULTCOLOR,
            ),
            ..Default::default()
        };
        let tooltip = if controller.demo {
            concat!("BatteryShow ", env!("CARGO_PKG_VERSION"), " · Demo")
        } else {
            concat!("BatteryShow ", env!("CARGO_PKG_VERSION"))
        };
        for (dst, unit) in tray.szTip.iter_mut().zip(tooltip.encode_utf16()) {
            *dst = unit;
        }
        if tray.hIcon.is_null() || SetTimer(owner, 1, 250, None) == 0 {
            let err = io::Error::last_os_error();
            if !tray.hIcon.is_null() {
                DestroyIcon(tray.hIcon);
            }
            DestroyWindow(indicator);
            DestroyWindow(owner);
            return Err(err);
        }
        Shell {
            owner,
            indicator,
            tray,
            created,
            samples,
            registered: Cell::new(false),
            shown: RefCell::new(None),
            placement: RefCell::default(),
            visibility: Cell::new(""),
            restored: Cell::new(None),
            theme: Cell::new(theme::current(controller.demo)),
            controller,
            tips: tips::Tips::new(indicator),
            last_theme: Cell::new(now),
            invalidated: Cell::new(now),
            action: Box::new(action),
            stopped: Cell::new(false),
        }
    };
    SHELL.with(|s| {
        shell.register();
        s.set(shell).map_err(|other| {
            other.stop();
            io::Error::other("Shell already running")
        })
    })
}

pub fn shutdown() {
    SHELL.with(|slot| {
        if let Some(shell) = slot.get() {
            shell.stop();
        }
    });
}

impl Shell {
    fn register(&self) {
        // SAFETY: owner and icon remain live until stop. Reuse the same
        // (HWND, uID) even if TaskbarCreated was a DPI change.
        self.registered.set(unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &self.tray) != 0
                || Shell_NotifyIconW(NIM_ADD, &self.tray) != 0
        });
    }

    fn status(&self, reason: &'static str) {
        if self.visibility.replace(reason) != reason {
            self.controller.log(format!("Taskbar: {reason}"));
        }
    }

    fn show(&self, frame: &Frame) {
        // SAFETY: this is our own no-activate tool window, positioned in a
        // verified free rectangle. Do not steal focus or move Explorer.
        unsafe {
            if IsIconic(self.indicator) != 0 {
                ShowWindow(self.indicator, SW_SHOWNOACTIVATE);
            }
            SetWindowPos(
                self.indicator,
                HWND_TOPMOST,
                frame.x,
                frame.y,
                frame.width,
                px(HEIGHT, frame.dpi),
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
        }
    }

    fn display(&self, frame: Option<Frame>, theme_changed: bool, bar: Option<Taskbar>) {
        if !theme_changed && *self.shown.borrow() == frame {
            let (Some(current), Some(bar)) = (&frame, bar) else {
                return;
            };
            let action = geometry::recovery(self.indicator, current, bar);
            let reason = match action {
                Recovery::None => return,
                Recovery::Raise => "restoring overlay above Explorer",
                Recovery::Redraw => "redrawing hidden or displaced overlay",
            };
            if self
                .restored
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
            {
                self.restored.set(Some(Instant::now()));
                self.controller.log(format!("Taskbar: {reason}"));
            }
            if action == Recovery::Raise {
                self.show(current);
                return;
            }
        }
        let drawn = frame.filter(|f| {
            let success = paint::update(self.indicator, f);
            if !success {
                self.status("draw failed, retrying");
            }
            success
        });
        self.tips.reset(drawn.as_ref(), self.theme.get().app_light);
        if let Some(frame) = &drawn {
            self.show(frame);
            self.status("visible");
        } else {
            // SAFETY: the indicator is owned by this message thread.
            unsafe {
                ShowWindow(self.indicator, SW_HIDE);
            }
        }
        self.shown.replace(drawn);
    }

    fn tick(&self) {
        if !self.registered.get() {
            self.register();
        }
        if let Ok(Some(sample)) = self.samples.try_recv() {
            if sample.started >= self.invalidated.get() {
                self.placement
                    .borrow_mut()
                    .observe(sample.bar, sample.space, sample.completed);
            }
        }
        let changed = if self.last_theme.get().elapsed() >= Duration::from_millis(650) {
            self.last_theme.set(Instant::now());
            let current = theme::current(self.controller.demo);
            self.theme.replace(current) != current
        } else {
            false
        };
        let view = self.controller.snapshot();
        let active = !view.indicators.is_empty();
        let bar = active.then(geometry::visible).flatten();
        let space = self.placement.borrow_mut().current(bar, Instant::now());
        let frame = if let Space::Available(area) = space {
            area.fit(&view.indicators, self.theme.get().system_light)
        } else {
            None
        };
        if frame.is_none() {
            self.status(match (active, bar, space) {
                (false, _, _) => "no visible devices",
                (_, None, _) => "taskbar hidden, absent or covered",
                (_, _, Space::Unknown) => "waiting for reliable Explorer bounds",
                _ => "no free space",
            });
        }
        self.display(frame, changed, bar);
    }

    fn invalidate(&self) {
        self.invalidated.set(Instant::now());
        self.placement.replace(Placement::default());
        self.status("display, DPI or Explorer changed");
        self.display(None, false, None);
    }

    fn menu(&self, device: Option<Indicator>) {
        let selected = menu::choose(self.owner, device.as_ref());
        if self.stopped.get() {
            return;
        }
        let id = device.map(|d| d.id);
        match (selected, id) {
            (menu::OPEN, _) => (self.action)(Action::Open),
            (menu::RENAME, Some(id)) => (self.action)(Action::Rename(id)),
            (menu::HIDE, Some(id)) => self
                .controller
                .submit(Command::Taskbar { id, value: false }),
            (menu::REFRESH, Some(id)) => self.controller.submit(Command::Refresh { id }),
            (menu::SETTINGS, _) => (self.action)(Action::Settings),
            (menu::EXIT, _) => (self.action)(Action::Exit),
            _ => {}
        }
    }

    fn stop(&self) {
        if self.stopped.replace(true) {
            return;
        }
        // SAFETY: only the creating thread calls stop. Marking stopped first
        // prevents handling messages re-entered while destroying either window.
        unsafe {
            self.tips.stop();
            KillTimer(self.owner, 1);
            Shell_NotifyIconW(NIM_DELETE, &self.tray);
            DestroyIcon(self.tray.hIcon);
            DestroyWindow(self.indicator);
            DestroyWindow(self.owner);
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = SHELL
        .try_with(|slot| {
            let Some(s) = slot.get().filter(|s| !s.stopped.get()) else {
                return false;
            };
            if hwnd == s.owner {
                match msg {
                    WM_TIMER if wp == 1 => s.tick(),
                    WM_DEVICECHANGE => {
                        s.controller.rescan();
                        return false;
                    }
                    WM_POWERBROADCAST => {
                        // Routine power status updates don't move the taskbar.
                        if matches!(
                            wp as u32,
                            PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
                        ) {
                            s.invalidate();
                        }
                        s.controller.rescan();
                        return false;
                    }
                    WM_MEASUREITEM => menu::measure(s.owner, lp),
                    WM_DRAWITEM => menu::draw(s.owner, lp, s.theme.get().app_light),
                    // A change in the wallpaper or unrelated settings must
                    // not clear a valid gap. tick rechecks theme and bounds.
                    WM_DISPLAYCHANGE => s.invalidate(),
                    m if m == s.created => {
                        s.invalidate();
                        s.register();
                    }
                    TRAY if lp as u32 == WM_LBUTTONUP => (s.action)(Action::Open),
                    TRAY if lp as u32 == WM_RBUTTONUP => s.menu(None),
                    WM_CLOSE => (s.action)(Action::Exit),
                    _ => return false,
                }
            } else if hwnd == s.indicator {
                match msg {
                    WM_LBUTTONUP | WM_RBUTTONUP => {
                        let x = lp as i16 as i32;
                        let slot = s.shown.borrow().as_ref().and_then(|f| f.hit(x)).cloned();
                        if let Some(slot) = slot {
                            if msg == WM_LBUTTONUP {
                                (s.action)(Action::Toggle);
                            } else {
                                s.menu(slot.device);
                            }
                        }
                    }
                    WM_DPICHANGED => s.invalidate(),
                    WM_CLOSE => s.invalidate(),
                    _ => return false,
                }
            } else {
                return false;
            }
            true
        })
        .unwrap_or(false);
    if handled {
        return isize::from(matches!(msg, WM_MEASUREITEM | WM_DRAWITEM));
    }
    // SAFETY: unhandled messages retain the parameters supplied by Win32.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(not(feature = "webview"))]
pub fn standalone(controller: Controller) -> io::Result<()> {
    install(controller, |action| match action {
        // SAFETY: this callback runs on the thread running the loop below.
        Action::Exit => unsafe { PostQuitMessage(0) },
        Action::Rename(id) => message(&format!("Use the WebView build to rename {id}.")),
        _ => message("The device list and settings require the WebView build."),
    })?;
    let mut msg = MSG::default();
    let result = loop {
        // SAFETY: msg is writable and only successful reads are dispatched.
        unsafe {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                -1 => break Err(io::Error::last_os_error()),
                0 => break Ok(()),
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    };
    shutdown();
    result
}
