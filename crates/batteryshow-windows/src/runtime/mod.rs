//! The service thread owns the model. Win32 and Tauri read snapshots only.
//! HID workers, Bluetooth enumeration and saving a profile never run inside a
//! window procedure, and the demo branch constructs no native device source.
mod notification;
mod startup;

use batteryshow_core::devices::Transport;
use batteryshow_windows::{
    app::{App, Command, Effect, Notice, Snapshot},
    hardware::Source,
    profile::{epoch, Settings, Storage},
    sources::{Event, Request, Update},
};
use std::{
    io,
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, Sender, SyncSender},
        Arc, RwLock,
    },
    thread,
    time::{Duration, Instant},
};

enum Work {
    Command(Command, Option<SyncSender<()>>),
    Hardware(Event),
    Rescan,
    Log(String),
    Exit(SyncSender<()>),
}

#[derive(Clone)]
pub struct Controller {
    tx: Sender<Work>,
    latest: Arc<RwLock<Arc<Snapshot>>>,
    pub demo: bool,
}

impl Controller {
    pub fn start(demo: bool) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let initial = if demo {
            App::demo(epoch())
        } else {
            App::live(Settings::default(), epoch())
        };
        let latest = Arc::new(RwLock::new(Arc::new(initial.snapshot(Duration::ZERO))));
        let control = Self {
            tx: tx.clone(),
            latest: latest.clone(),
            demo,
        };
        thread::Builder::new()
            .name("BatteryShow service".into())
            .spawn(move || {
                let start = Instant::now();
                let mut session = if demo {
                    Session::demo(initial)
                } else {
                    Session::live(tx)
                };
                session.log("Service started");
                session.run(rx, latest, start);
            })?;
        Ok(control)
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.latest
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn submit(&self, command: Command) {
        let _ = self.tx.send(Work::Command(command, None));
    }

    #[cfg(feature = "webview")]
    pub fn apply(&self, command: Command) -> Result<(), String> {
        let (done, rx) = mpsc::sync_channel(1);
        self.tx
            .send(Work::Command(command, Some(done)))
            .map_err(|_| "Service unavailable.")?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "The service did not respond.".into())
    }

    pub fn log(&self, line: String) {
        let _ = self.tx.send(Work::Log(line));
    }

    pub fn rescan(&self) {
        if !self.demo {
            let _ = self.tx.send(Work::Rescan);
        }
    }

    pub fn stop(&self) {
        let (done, rx) = mpsc::sync_channel(1);
        if self.tx.send(Work::Exit(done)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
    }
}

struct Session {
    app: App,
    profile: Storage,
    usb: Option<Source>,
    bluetooth: Option<Source>,
}

impl Session {
    fn demo(app: App) -> Self {
        Self {
            app,
            profile: Storage::memory(),
            usb: None,
            bluetooth: None,
        }
    }

    fn live(tx: Sender<Work>) -> Self {
        let load = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("APPDATA unavailable"))
            .and_then(|path| Storage::load(&path.join("BatteryShow")));
        let mut session = match load {
            Ok((profile, settings, corrupt)) => {
                let mut app = App::live(settings, epoch());
                if corrupt {
                    app.report(
                        "Settings recovered",
                        "The invalid settings file was backed up. Review Start with Windows.",
                    );
                }
                let mut session = Self {
                    app,
                    profile,
                    usb: None,
                    bluetooth: None,
                };
                if !corrupt {
                    session.update_startup();
                }
                session.save();
                session
            }
            Err(_) => {
                let mut app = App::live(Settings::default(), epoch());
                let _ = app.command(Command::Startup { value: false });
                app.report(
                    "Profile unavailable",
                    "Changes will last only until exit. Startup was left unchanged.",
                );
                Self {
                    app,
                    profile: Storage::Unavailable,
                    usb: None,
                    bluetooth: None,
                }
            }
        };
        let emit = Arc::new(move |event| {
            let _ = tx.send(Work::Hardware(event));
        });
        match Source::usb(emit.clone()) {
            Ok(source) => session.usb = Some(source),
            Err(error) => session
                .app
                .report("USB monitoring unavailable", error.to_string()),
        }
        match Source::bluetooth(emit) {
            Ok(source) => session.bluetooth = Some(source),
            Err(error) => session
                .app
                .report("Bluetooth monitoring unavailable", error.to_string()),
        }
        session
    }

    fn log(&mut self, line: &str) {
        if !matches!(self.profile, Storage::Unavailable)
            && self.profile.log(self.app.general().logging, line).is_err()
        {
            self.app.report(
                "Logging unavailable",
                "Check write access to the BatteryShow folder.",
            );
        }
    }

    fn save(&mut self) {
        let Some(settings) = self.app.settings() else {
            return;
        };
        if let Err(error) = self.profile.save(&settings) {
            self.log(&format!("Settings save failed: {error}"));
            self.app.report(
                "Settings could not be saved",
                "Changes may be lost on exit. Check the BatteryShow folder.",
            );
        }
    }

    fn update_startup(&mut self) {
        if !matches!(self.profile, Storage::Local(_)) {
            return;
        }
        if let Err(error) = startup::apply(self.app.general().startup) {
            self.log(&format!("Run key update failed: {error}"));
            self.app.report(
                "Startup unavailable",
                "Windows could not update the startup entry.",
            );
        }
    }

    fn notify(&mut self, notice: Notice, test: bool) {
        if matches!(self.profile, Storage::Memory(_)) {
            return;
        }
        match notification::show(&notice) {
            Ok(()) => {
                self.log("Windows accepted the notification request. Delivery is not confirmed.");
                if test {
                    self.app.report(
                        "Test requested",
                        "Windows accepted the request. Check Notification Center for delivery.",
                    );
                }
            }
            Err(error) => {
                self.log(&format!("Windows notification failed: {error}"));
                if test {
                    self.app.report(
                        "Windows notification unavailable",
                        "The portable sender may be blocked or notifications disabled.",
                    );
                } else {
                    self.app.report(
                        &notice.title,
                        format!("{} Windows notification unavailable.", notice.message),
                    );
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        match self.app.command(command) {
            Ok(Effect::None) => {}
            Ok(Effect::Scan) => {
                for source in [&self.usb, &self.bluetooth].into_iter().flatten() {
                    source.request(Request::Scan);
                }
            }
            Ok(Effect::Save { startup_changed }) => {
                if startup_changed {
                    self.update_startup();
                }
                self.save();
                self.log("Settings changed");
            }
            Ok(Effect::Notify(notice)) => self.notify(notice, true),
            Ok(Effect::Refresh(id)) => {
                let source = self.app.devices().get(&id).and_then(|device| {
                    match device.identity().transport {
                        Transport::Radio => self.usb.as_ref(),
                        Transport::Bluetooth => self.bluetooth.as_ref(),
                    }
                });
                if !source.is_some_and(|s| s.request(Request::Refresh(id.clone()))) {
                    self.app.set_probe(&id, None);
                    self.app
                        .report("Refresh unavailable", "The device source is unavailable.");
                }
            }
            Err(error) => self.app.report("Command unavailable", error),
        }
    }

    fn hardware(&mut self, event: Event, now: Duration) {
        match event {
            Event::Device(Update {
                device,
                data,
                probe,
            }) => {
                let changed = self
                    .app
                    .devices()
                    .get(&device.id)
                    .is_none_or(|d| d.identity() != &device);
                self.app.set_probe(&device.id, probe);
                self.log(&format!(
                    "{:?} {:?}: {data:?}, probe={probe:?}",
                    device.transport, device.name
                ));
                if let Some(notice) = self.app.observe(device, data, now) {
                    self.notify(notice, false);
                }
                if changed {
                    self.save();
                }
            }
            Event::Diagnostic(line) => self.log(&line),
            Event::Error { title, detail } => {
                self.log(&format!("{title}: {detail}"));
                self.app.report(title, &detail);
                let _ = thread::Builder::new()
                    .name("Device warning".into())
                    .spawn(move || crate::shell::message(&format!("{title}\n{detail}")));
            }
        }
    }

    fn run(&mut self, rx: Receiver<Work>, latest: Arc<RwLock<Arc<Snapshot>>>, start: Instant) {
        let mut last = start.elapsed();
        *latest.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(self.app.snapshot(last));
        loop {
            let work = match self.app.wake_in(last) {
                Some(wait) => {
                    rx.recv_timeout(wait.saturating_sub(start.elapsed().saturating_sub(last)))
                }
                None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            };
            let now = start.elapsed();
            self.app.advance(now.saturating_sub(last));
            last = now;
            let mut ack = None;
            match work {
                Ok(Work::Command(command, reply)) => {
                    self.command(command);
                    ack = reply;
                }
                Ok(Work::Hardware(event)) => self.hardware(event, now),
                Ok(Work::Rescan) => {
                    for source in [&self.usb, &self.bluetooth].into_iter().flatten() {
                        source.request(Request::Scan);
                    }
                }
                Ok(Work::Log(line)) => self.log(&line),
                Ok(Work::Exit(done)) => {
                    self.usb.take();
                    self.bluetooth.take();
                    self.log("Exit");
                    let _ = done.send(());
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let view = self.app.snapshot(now);
            let mut stored = latest.write().unwrap_or_else(|e| e.into_inner());
            if **stored != view {
                *stored = Arc::new(view);
            }
            drop(stored);
            if let Some(done) = ack {
                let _ = done.send(());
            }
        }
    }
}
