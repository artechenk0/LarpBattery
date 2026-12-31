//! Deterministic virtual source. Never opens a device, profile or system clock.
use crate::devices::*;
use std::time::Duration;

/// Demo scenario controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    /// Freeze only the virtual clock.
    Pause,
    /// Continue from the exact paused instant.
    Resume,
    /// Reconstruct the preceding stage.
    Previous,
    /// Reconstruct the following stage.
    Next,
    /// Reset the clock, readings and thresholds, keeping in-memory preferences.
    Restart,
}

#[derive(Clone, Copy)]
struct Stage {
    title: &'static str,
    seconds: u64,
    mouse: Option<u8>,
    headset: u8,
    power: Power,
}

const fn stage(
    title: &'static str,
    seconds: u64,
    mouse: Option<u8>,
    headset: u8,
    power: Power,
) -> Stage {
    Stage {
        title,
        seconds,
        mouse,
        headset,
        power,
    }
}

use Power::{Battery, Charging};
const STAGES: &[Stage] = &[
    stage("On battery", 12, Some(87), 41, Battery),
    stage("Discharging", 8, Some(21), 20, Battery),
    stage("Low battery", 8, Some(9), 11, Battery),
    stage("Critical battery", 8, Some(9), 10, Battery),
    stage("Mouse disconnected", 34, None, 10, Battery),
    stage("Reconnected", 8, Some(9), 10, Battery),
    stage("Charging", 8, Some(20), 21, Charging),
    stage("Fully charged", 8, Some(100), 100, Charging),
];

fn readings(stage: Stage) -> [(Identity, Observation); 2] {
    let identity = |id: &str, name: &str, kind| Identity {
        id: id.into(),
        name: name.into(),
        kind,
        transport: Transport::Radio,
    };
    [
        (
            identity("demo:ajazz", "AJAZZ AJ159 Pro", Kind::Mouse),
            stage.mouse.map_or(Observation::Offline, |p| {
                Observation::Online(Level::new(p, false), stage.power)
            }),
        ),
        (
            identity("demo:g435", "Logitech G435", Kind::Headphones),
            Observation::Online(Level::new(stage.headset, true), stage.power),
        ),
    ]
}

/// Virtual devices, their clock and current position in the scenario.
pub struct Demo {
    devices: Registry,
    now: Duration,
    entered: Duration,
    index: usize,
    paused: bool,
}

impl Default for Demo {
    fn default() -> Self {
        let mut demo = Self {
            devices: Registry::default(),
            now: Duration::ZERO,
            entered: Duration::ZERO,
            index: 0,
            paused: false,
        };
        demo.rebuild(0);
        demo
    }
}

impl Demo {
    /// Read all virtual devices and their preferences.
    pub fn devices(&self) -> &Registry {
        &self.devices
    }
    /// Change a virtual device's preferences in memory.
    pub fn configure(&mut self, id: &str, preferences: Preferences) -> bool {
        self.devices.configure(id, preferences)
    }
    /// Monotonic time within the current virtual run.
    pub fn now(&self) -> Duration {
        self.now
    }
    /// Whether time and disconnect grace are frozen.
    pub fn paused(&self) -> bool {
        self.paused
    }
    /// Current step, starting at one, total count and English title.
    pub fn stage(&self) -> (usize, usize, &'static str) {
        (self.index + 1, STAGES.len(), STAGES[self.index].title)
    }
    /// Remaining time at this step.
    pub fn remaining(&self) -> Duration {
        Duration::from_secs(STAGES[self.index].seconds).saturating_sub(self.now - self.entered)
    }

    fn apply(&mut self, mut warn: impl FnMut(&str, Threshold)) {
        for (identity, reading) in readings(STAGES[self.index]) {
            let id = identity.id.clone();
            if let Some(threshold) = self.devices.observe(identity, reading, self.now) {
                warn(&id, threshold);
            }
        }
    }

    fn rebuild(&mut self, index: usize) {
        let old = std::mem::take(&mut self.devices);
        self.now = Duration::ZERO;
        for i in 0..=index {
            self.index = i;
            self.entered = self.now;
            self.apply(|_, _| {});
            if i < index {
                self.now += self.remaining();
            }
        }
        for d in old.ordered() {
            self.devices
                .configure(&d.identity().id, d.preferences().clone());
        }
    }

    /// Apply controls without replaying intermediate alerts.
    pub fn control(&mut self, command: Control) {
        match command {
            Control::Pause => self.paused = true,
            Control::Resume => self.paused = false,
            Control::Previous => self.rebuild((self.index + STAGES.len() - 1) % STAGES.len()),
            Control::Next => self.rebuild((self.index + 1) % STAGES.len()),
            Control::Restart => {
                self.paused = false;
                self.rebuild(0);
            }
        }
    }

    /// Advance virtual time. A suspended host skips whole cycles silently.
    /// The callback is private to the application, never a Windows notification.
    pub fn advance(&mut self, mut delta: Duration, mut warn: impl FnMut(&str, Threshold)) {
        if self.paused {
            return;
        }
        let cycle: u64 = STAGES.iter().map(|s| s.seconds).sum();
        delta -= Duration::from_secs(delta.as_secs() / cycle * cycle);
        while delta >= self.remaining() {
            let left = self.remaining();
            delta -= left;
            self.now += left;
            self.entered = self.now;
            self.index = (self.index + 1) % STAGES.len();
            self.apply(&mut warn);
        }
        self.now += delta;
    }

    /// Re-read only the selected virtual device at the current time.
    pub fn refresh(&mut self, id: &str) -> bool {
        for (identity, reading) in readings(STAGES[self.index]) {
            if identity.id == id {
                self.devices.observe(identity, reading, self.now);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MOUSE: &str = "demo:ajazz";
    #[test]
    fn jump_and_pause_freeze_disconnect_grace() {
        let mut demo = Demo::default();
        for _ in 0..4 {
            demo.control(Control::Next);
        }
        let visible = |d: &Demo| {
            d.devices()
                .get(MOUSE)
                .expect("virtual mouse")
                .visible(d.now())
        };
        demo.advance(Duration::from_secs(29), |_, _| panic!("unwanted alert"));
        demo.control(Control::Pause);
        demo.advance(Duration::from_secs(900), |_, _| panic!("paused"));
        assert!(visible(&demo));
        assert!(demo.refresh(MOUSE));
        assert_eq!(demo.remaining(), Duration::from_secs(5));
        demo.control(Control::Resume);
        demo.advance(Duration::from_secs(1), |_, _| panic!("unexpected alert"));
        assert!(!visible(&demo));
        demo.control(Control::Next);
        assert!(visible(&demo));
        demo.control(Control::Previous);
        assert_eq!(demo.remaining(), Duration::from_secs(34));
        assert!(visible(&demo));
    }

    #[test]
    fn restart_rearms_and_keeps_settings_without_replaying() {
        let mut demo = Demo::default();
        let hidden = Preferences {
            taskbar: false,
            ..Preferences::default()
        };
        demo.configure(MOUSE, hidden.clone());
        for _ in 0..2 {
            let mut alerts = Vec::new();
            demo.advance(Duration::from_secs(36), |id, threshold| {
                if id == MOUSE {
                    alerts.push(threshold);
                }
            });
            assert_eq!(alerts, vec![Threshold::Critical]);
            demo.control(Control::Next);
            demo.control(Control::Restart);
            assert_eq!(demo.now(), Duration::ZERO);
            assert_eq!(
                demo.devices().get(MOUSE).expect("mouse").preferences(),
                &hidden
            );
        }
    }
}
