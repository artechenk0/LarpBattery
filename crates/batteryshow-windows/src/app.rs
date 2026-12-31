//! Application-level commands and read-only views. The WebView never receives
//! a file path to open or decides which batteries qualify for alerts.
use crate::profile::{kind_name, valid_alias, General, Settings};
use batteryshow_core::{
    demo::{Control, Demo},
    devices::{
        Badge, Device, Identity, Kind, Level, Link, Observation, Power, Registry, Threshold,
        Transport,
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Rename { id: String, name: String },
    Taskbar { id: String, value: bool },
    Scan,
    Removed { id: String, value: bool },
    Alerts { id: String, value: bool },
    Startup { value: bool },
    Logging { value: bool },
    Refresh { id: String },
    Demo { action: Playback },
    DismissNotice,
    TestNotification,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Playback {
    Pause,
    Resume,
    Next,
    Previous,
    Restart,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Effect {
    None,
    Save { startup_changed: bool },
    Scan,
    Refresh(String),
    Notify(Notice),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Probe {
    Available,
    Reading,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub title: String,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub name: String,
    pub alias: String,
    pub original: String,
    pub kind: &'static str,
    pub transport: &'static str,
    pub status: &'static str,
    pub connected: bool,
    pub pending: bool,
    pub label: String,
    pub percent: Option<u8>,
    pub tone: &'static str,
    pub updated: Option<u64>,
    pub charging: bool,
    pub removed: bool,
    pub taskbar: bool,
    pub alerts: bool,
    pub can_refresh: bool,
    pub refreshing: bool,
    pub blocked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indicator {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub label: String,
    pub badge: Badge,
    pub disconnected: bool,
    pub can_refresh: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct DemoInfo {
    pub paused: bool,
    pub step: usize,
    pub total: usize,
    pub title: &'static str,
    pub remaining: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub devices: Vec<Row>,
    pub general: General,
    pub demo: Option<DemoInfo>,
    pub notice: Option<Notice>,
    pub thresholds: [u8; 2],
    #[serde(skip)]
    pub indicators: Vec<Indicator>,
}

enum Source {
    Live(Registry),
    Virtual(Demo),
}

pub struct App {
    source: Source,
    started: Duration,
    probes: BTreeMap<String, Probe>,
    general: General,
    notice: Option<Notice>,
}

fn label(level: Option<Level>) -> String {
    level.map_or_else(
        || "—".into(),
        |l| format!("{}{}", if l.approximate() { "~" } else { "" }, l.value()),
    )
}

fn status(device: &Device, now: Duration) -> &'static str {
    match device.link() {
        Link::Offline => "Disconnected",
        Link::Unconfirmed if device.charging_or_off() => "Charging or switched off",
        Link::Unconfirmed => "Link unconfirmed",
        Link::Online => match (device.power(), device.level()) {
            (Power::Charging, _) => "Charging",
            (_, None) => "Battery unknown",
            (Power::Unknown, _) if device.likely_charging(now) => "Likely charging",
            (Power::Battery, _) => "On battery",
            (Power::Unknown, _) => "Charging unknown",
        },
    }
}

fn alert(device: &Device, threshold: Threshold) -> Notice {
    let title = match threshold {
        Threshold::Low => "Low battery",
        Threshold::Critical => "Critical battery",
    };
    Notice {
        title: title.into(),
        message: format!("{} is at {}%.", device.name(), label(device.level())),
    }
}

impl App {
    pub fn live(settings: Settings, started: Duration) -> Self {
        let (general, devices) = settings.restore();
        Self {
            source: Source::Live(devices),
            started,
            general,
            probes: BTreeMap::new(),
            notice: None,
        }
    }

    pub fn demo(started: Duration) -> Self {
        Self {
            source: Source::Virtual(Demo::default()),
            started,
            general: General::default(),
            probes: BTreeMap::new(),
            notice: None,
        }
    }

    pub fn devices(&self) -> &Registry {
        match &self.source {
            Source::Live(devices) => devices,
            Source::Virtual(demo) => demo.devices(),
        }
    }

    pub fn general(&self) -> &General {
        &self.general
    }

    pub fn settings(&self) -> Option<Settings> {
        match &self.source {
            Source::Live(devices) => Some(Settings::from_devices(&self.general, devices)),
            Source::Virtual(_) => None,
        }
    }

    pub fn set_probe(&mut self, id: &str, state: Option<Probe>) {
        if let Some(state) = state {
            self.probes.insert(id.into(), state);
        } else {
            self.probes.remove(id);
        }
    }

    pub fn report(&mut self, title: &str, message: impl Into<String>) {
        self.notice = Some(Notice {
            title: title.into(),
            message: message.into(),
        });
    }

    pub fn observe(
        &mut self,
        identity: Identity,
        data: Observation,
        now: Duration,
    ) -> Option<Notice> {
        let Source::Live(devices) = &mut self.source else {
            return None;
        };
        let id = identity.id.clone();
        let threshold = devices.observe(identity, data, now)?;
        Some(alert(devices.get(&id)?, threshold))
    }

    pub fn advance(&mut self, delta: Duration) {
        if let Source::Virtual(demo) = &mut self.source {
            let mut last = None;
            demo.advance(delta, |id, threshold| {
                last = Some((id.to_owned(), threshold))
            });
            if let Some((id, threshold)) = last {
                self.notice = demo.devices().get(&id).map(|d| alert(d, threshold));
            }
        }
    }

    /// Native hardware events and commands wake the service independently.
    /// Only a disconnect deadline or the demo countdown needs a timed update.
    pub fn wake_in(&self, elapsed: Duration) -> Option<Duration> {
        match &self.source {
            Source::Live(devices) => devices.next_change(elapsed),
            Source::Virtual(demo) if demo.paused() => None,
            Source::Virtual(demo) => {
                let part = demo.remaining().subsec_nanos();
                let tick = if part == 0 {
                    Duration::from_secs(1)
                } else {
                    Duration::from_nanos(part.into())
                };
                Some(
                    demo.devices()
                        .next_change(demo.now())
                        .map_or(tick, |t| t.min(tick)),
                )
            }
        }
    }

    /// The caller can only perform the returned side effect. Demo commands
    /// cannot produce a save, an OS notification or a hardware request.
    pub fn command(&mut self, command: Command) -> Result<Effect, &'static str> {
        let mut startup_changed = false;
        match command {
            Command::Scan => {
                return Ok(match self.source {
                    Source::Live(_) => Effect::Scan,
                    Source::Virtual(_) => Effect::None,
                })
            }
            Command::DismissNotice => {
                self.notice = None;
                return Ok(Effect::None);
            }
            Command::Demo { action } => {
                let Source::Virtual(demo) = &mut self.source else {
                    return Err("Demo is not running.");
                };
                if !matches!(action, Playback::Pause | Playback::Resume) {
                    self.notice = None;
                }
                demo.control(match action {
                    Playback::Pause => Control::Pause,
                    Playback::Resume => Control::Resume,
                    Playback::Next => Control::Next,
                    Playback::Previous => Control::Previous,
                    Playback::Restart => Control::Restart,
                });
                return Ok(Effect::None);
            }
            Command::TestNotification => {
                if matches!(self.source, Source::Virtual(_)) {
                    return Err("System notifications are disabled in Demo.");
                }
                return Ok(Effect::Notify(Notice {
                    title: "Test notification".into(),
                    message: "BatteryShow is testing Windows notifications.".into(),
                }));
            }
            Command::Refresh { id } => {
                if let Source::Virtual(demo) = &mut self.source {
                    return if demo.refresh(&id) {
                        Ok(Effect::None)
                    } else {
                        Err("Unknown virtual device.")
                    };
                }
                return match self.probes.get(&id) {
                    Some(Probe::Available) => {
                        self.set_probe(&id, Some(Probe::Reading));
                        Ok(Effect::Refresh(id))
                    }
                    Some(Probe::Reading) => Ok(Effect::None),
                    Some(Probe::Blocked) => {
                        Err("Receiver recovery was not confirmed. Polling stopped.")
                    }
                    None => Err("Device unavailable."),
                };
            }
            Command::Startup { value } => {
                startup_changed = self.general.startup != value;
                self.general.startup = value;
            }
            Command::Logging { value } => self.general.logging = value,
            Command::Rename { ref id, .. }
            | Command::Taskbar { ref id, .. }
            | Command::Removed { ref id, .. }
            | Command::Alerts { ref id, .. } => {
                let mut prefs = self
                    .devices()
                    .get(id)
                    .ok_or("Unknown device.")?
                    .preferences()
                    .clone();
                match command {
                    Command::Rename { ref name, .. } => {
                        if !valid_alias(name) {
                            return Err("Use up to 64 characters.");
                        }
                        prefs.alias = name.trim().into();
                    }
                    Command::Taskbar { value, .. } => prefs.taskbar = value,
                    Command::Removed { value, .. } => prefs.removed = value,
                    Command::Alerts { value, .. } => prefs.alerts = value,
                    _ => unreachable!("matched a device preference"),
                }
                match &mut self.source {
                    Source::Live(devices) => devices.configure(id, prefs),
                    Source::Virtual(demo) => demo.configure(id, prefs),
                };
            }
        }
        Ok(match self.source {
            Source::Live(_) => Effect::Save { startup_changed },
            Source::Virtual(_) => Effect::None,
        })
    }

    pub fn snapshot(&self, elapsed: Duration) -> Snapshot {
        let (now, demo) = match &self.source {
            Source::Live(_) => (elapsed, None),
            Source::Virtual(demo) => {
                let (step, total, title) = demo.stage();
                (
                    demo.now(),
                    Some(DemoInfo {
                        step,
                        total,
                        title,
                        paused: demo.paused(),
                        remaining: demo.remaining().as_millis().div_ceil(1000) as u64,
                    }),
                )
            }
        };
        let mut indicators = Vec::new();
        let devices = self
            .devices()
            .ordered()
            .into_iter()
            .map(|d| {
                let identity = d.identity();
                let level = d.level();
                let label = label(level);
                let probe = self.probes.get(&identity.id);
                let can_refresh = demo.is_some() || probe == Some(&Probe::Available);
                if d.visible(now) {
                    indicators.push(Indicator {
                        id: identity.id.clone(),
                        name: d.name().into(),
                        kind: identity.kind,
                        label: label.clone(),
                        badge: d.badge(),
                        disconnected: d.link() == Link::Offline,
                        can_refresh,
                    });
                }
                Row {
                    id: identity.id.clone(),
                    name: d.name().into(),
                    alias: d.preferences().alias.clone(),
                    original: identity.name.clone(),
                    kind: kind_name(identity.kind),
                    transport: match identity.transport {
                        Transport::Bluetooth => "Bluetooth",
                        Transport::Radio => "2.4 GHz",
                    },
                    status: status(d, now),
                    connected: d.link() == Link::Online,
                    pending: d.link() == Link::Unconfirmed
                        && probe.is_some()
                        && probe != Some(&Probe::Blocked),
                    label: if level.is_some() {
                        format!("{label}%")
                    } else {
                        label
                    },
                    percent: level.map(Level::value),
                    tone: match d.badge() {
                        Badge::Dot(Threshold::Low) => "low",
                        Badge::Dot(Threshold::Critical) => "critical",
                        _ => "accent",
                    },
                    updated: d
                        .updated()
                        .map(|t| self.started.saturating_add(t).as_millis() as u64),
                    charging: d.badge() == Badge::Bolt,
                    removed: d.preferences().removed,
                    taskbar: d.preferences().taskbar,
                    alerts: d.preferences().alerts,
                    can_refresh,
                    refreshing: probe == Some(&Probe::Reading),
                    blocked: probe == Some(&Probe::Blocked),
                }
            })
            .collect();
        Snapshot {
            devices,
            demo,
            general: self.general.clone(),
            notice: self.notice.clone(),
            indicators,
            thresholds: [Threshold::Low.percent(), Threshold::Critical.percent()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryshow_core::devices::Power;
    fn mouse() -> Identity {
        Identity {
            id: "mouse".into(),
            name: "AJ159".into(),
            kind: Kind::Mouse,
            transport: Transport::Radio,
        }
    }
    #[test]
    fn demo_has_no_privileged_effects_or_profile() {
        let mut app = App::demo(Duration::ZERO);
        for command in [
            Command::Startup { value: false },
            Command::Logging { value: false },
            Command::Refresh {
                id: "demo:g435".into(),
            },
            Command::Rename {
                id: "demo:ajazz".into(),
                name: " Work ".into(),
            },
            Command::Taskbar {
                id: "demo:ajazz".into(),
                value: false,
            },
            Command::Alerts {
                id: "demo:g435".into(),
                value: false,
            },
        ] {
            assert_eq!(app.command(command), Ok(Effect::None));
        }
        assert!(app.command(Command::TestNotification).is_err());
        assert!(app
            .command(Command::Refresh {
                id: "usb:real".into()
            })
            .is_err());
        assert!(app.settings().is_none());
        assert!(app
            .observe(mouse(), Observation::Offline, Duration::ZERO)
            .is_none());
        app.advance(Duration::from_secs(20));
        let view = app.snapshot(Duration::ZERO);
        assert_eq!(view.devices.len(), 2);
        assert_eq!(view.indicators.len(), 1);
        assert_eq!(view.indicators[0].label, "~11");
        assert_eq!(view.devices[0].name, "Work");
        assert_eq!(view.notice.expect("demo notice").message, "Work is at 9%.");
        app.command(Command::DismissNotice).expect("dismiss");
        app.advance(Duration::from_secs(8));
        assert!(app.snapshot(Duration::ZERO).notice.is_none());
    }
    #[test]
    fn removing_suppresses_alerts_until_restored() {
        let mut app = App::live(Settings::default(), Duration::ZERO);
        let sample = |p| Observation::Online(Level::new(p, false), Power::Unknown);
        app.observe(mouse(), sample(35), Duration::ZERO);
        let removed = |value| Command::Removed {
            id: "mouse".into(),
            value,
        };
        app.command(removed(true)).expect("remove");
        assert!(app.observe(mouse(), sample(17), Duration::ZERO).is_none());
        assert!(app.snapshot(Duration::ZERO).indicators.is_empty());
        app.command(removed(false)).expect("restore");
        assert_eq!(app.snapshot(Duration::ZERO).indicators.len(), 1);
        assert!(app.observe(mouse(), sample(9), Duration::ZERO).is_some());
    }
    #[test]
    fn hidden_device_alerts_and_manual_exclusion() {
        let mut app = App::live(Settings::default(), Duration::ZERO);
        let id = String::from("mouse");
        let reading = |p| Observation::Online(Level::new(p, false), Power::Unknown);
        app.observe(mouse(), reading(22), Duration::ZERO);
        app.command(Command::Taskbar {
            id: id.clone(),
            value: false,
        })
        .expect("known");
        let low = app
            .observe(mouse(), reading(19), Duration::ZERO)
            .expect("threshold");
        assert_eq!(low.message, "AJ159 is at 19%.");
        let view = app.snapshot(Duration::ZERO);
        assert!(view.indicators.is_empty());
        assert_eq!(view.devices[0].tone, "low");
        assert!(view.devices[0].connected);
        app.set_probe(&id, Some(Probe::Available));
        let refresh = || Command::Refresh { id: id.clone() };
        assert_eq!(app.command(refresh()), Ok(Effect::Refresh(id.clone())));
        assert_eq!(app.command(refresh()), Ok(Effect::None));
        app.set_probe(&id, Some(Probe::Blocked));
        assert!(app.command(refresh()).is_err());
        assert!(app
            .command(Command::Demo {
                action: Playback::Restart
            })
            .is_err());
    }
}
