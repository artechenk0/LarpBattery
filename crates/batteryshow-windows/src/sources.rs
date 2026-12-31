//! Adapter contract and validation independent of Win32 handles.
use crate::app::Probe;
use batteryshow_core::devices::{Identity, Kind, Level, Observation, Power};
use std::{collections::BTreeSet, time::Duration};

/// An update to the shared registry. A source may disappear while an
/// observation is in flight, so availability is explicit.
#[derive(Debug)]
pub struct Update {
    pub device: Identity,
    pub data: Observation,
    pub probe: Option<Probe>,
}

#[derive(Debug)]
pub enum Event {
    Device(Update),
    Diagnostic(String),
    Error { title: &'static str, detail: String },
}

/// All transports accept the same commands. A scan is never a manual Refresh.
#[derive(Clone, Debug)]
pub enum Request {
    Scan,
    Refresh(String),
    Stop,
}

/// Child result protocol. A marker prevents generic OS failures, crashes,
/// exit(0) and CLI probe codes from being interpreted as a clean restore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Measurement {
    Voltage(u16),
    Offline,
    AudioChanged,
    Failed,
    UnconfirmedRestore,
}

impl Measurement {
    const PREFIX: i32 = 0x4253_0000;
    pub fn encode(self) -> i32 {
        Self::PREFIX
            + match self {
                Self::Voltage(mv @ 2500..=4600) => i32::from(mv),
                Self::Offline => 1,
                Self::AudioChanged => 2,
                Self::Failed | Self::Voltage(_) => 3,
                Self::UnconfirmedRestore => 4,
            }
    }

    pub fn decode(code: Option<i32>) -> Self {
        match code.and_then(|n| n.checked_sub(Self::PREFIX)) {
            Some(mv @ 2500..=4600) => Self::Voltage(mv as u16),
            Some(1) => Self::Offline,
            Some(2) => Self::AudioChanged,
            Some(3) => Self::Failed,
            _ => Self::UnconfirmedRestore,
        }
    }

    pub fn observation(self) -> Observation {
        match self {
            Self::Voltage(mv @ 2500..=4600) => Observation::Online(
                Level::new(batteryshow_core::g435::estimate(mv) as u8, true),
                Power::Unknown,
            ),
            Self::Offline => Observation::Offline,
            _ => Observation::Deferred,
        }
    }
}

/// Merge a device's PnP classes and Bluetooth categories. Avoid matching
/// unrelated devices (e.g. the internal battery or a paired telephone).
pub fn bluetooth_kind(name: &str, classes: &str) -> Option<Kind> {
    let descriptor = format!("{classes} {name}").to_lowercase();
    let has = |tokens: &[&str]| tokens.iter().any(|token| descriptor.contains(token));
    if has(&[
        "gamepad",
        "gamecontroller",
        "game controller",
        "joystick",
        "wireless controller",
        "геймпад",
    ]) {
        Some(Kind::Gamepad)
    } else if has(&[
        "g435",
        "headset",
        "headphone",
        "earbuds",
        "audioendpoint",
        "гарнитур",
        "наушник",
    ]) {
        Some(Kind::Headphones)
    } else if has(&["mouse", "мышь"]) {
        Some(Kind::Mouse)
    } else if has(&["keyboard", "клавиатур"]) {
        Some(Kind::Keyboard)
    } else {
        None
    }
}

/// Merged per-container values. Ignore out-of-range bytes and never guess
/// between disagreeing battery sources or contradictory power flags.
#[derive(Default)]
pub struct BatteryProperties {
    levels: BTreeSet<u8>,
    charging: BTreeSet<bool>,
}

impl BatteryProperties {
    pub fn level(&mut self, percent: u8) {
        if percent <= 100 {
            self.levels.insert(percent);
        }
    }

    /// System.Devices.BatteryPlusCharging encodes full + charging as 200.
    /// Values above 200 are reserved for unavailable states.
    pub fn combined(&mut self, raw: u8) {
        match raw {
            0..=100 => {
                self.level(raw);
                self.charging.insert(false);
            }
            101..=200 => {
                self.level(raw - 100);
                self.charging.insert(true);
            }
            _ => {}
        }
    }

    pub fn sample(&self) -> (Option<u8>, Power) {
        if self.levels.len() != 1 {
            return (None, Power::Unknown);
        }
        let power = match (self.charging.len(), self.charging.first()) {
            (1, Some(true)) => Power::Charging,
            (1, Some(false)) => Power::Battery,
            _ => Power::Unknown,
        };
        (self.levels.first().copied(), power)
    }
}

/// The battery property can remain cached while the link is down. Record
/// the cached value and wait for an independent update after reconnecting.
#[derive(Default)]
pub struct BluetoothCache {
    connected: bool,
    stale_power: Option<Power>,
    stale: Option<Level>,
    accepted: Option<Level>,
    power: Option<Power>,
    pending: Option<Duration>,
}

impl BluetoothCache {
    pub fn observe(
        &mut self,
        connected: Option<bool>,
        raw: Option<u8>,
        now: Duration,
    ) -> Observation {
        self.sample(connected, (raw, Power::Unknown), now)
    }

    pub fn sample(
        &mut self,
        connected: Option<bool>,
        (raw, power): (Option<u8>, Power),
        now: Duration,
    ) -> Observation {
        let level = raw.and_then(|p| Level::new(p, false));
        if connected != Some(true) {
            self.connected = false;
            self.pending = None;
            if level.is_some() {
                self.stale_power = Some(power);
            } else if self.accepted.is_some() {
                self.stale_power = self.power;
            }
            self.stale = level.or(self.accepted).or(self.stale);
            self.accepted = None;
            self.power = None;
            return if connected == Some(false) {
                Observation::Offline
            } else {
                Observation::Unconfirmed
            };
        }
        if !self.connected {
            self.connected = true;
            self.pending = Some(now.saturating_add(Duration::from_secs(8)));
        }
        if self.pending.is_some_and(|due| now < due) {
            return Observation::Online(None, Power::Unknown);
        }
        self.pending = None;
        if level.is_none() || self.stale == level {
            self.accepted = None;
            let fresh = matches!(
                (self.stale_power, power),
                (Some(Power::Battery), Power::Charging) | (Some(Power::Charging), Power::Battery)
            );
            return Observation::Online(
                None,
                if fresh && level.is_some() {
                    power
                } else {
                    Power::Unknown
                },
            );
        }
        self.stale_power = None;
        self.stale = None;
        if self.accepted == level && self.power == Some(power) {
            return Observation::Deferred;
        }
        self.accepted = level;
        self.power = Some(power);
        Observation::Online(level, power)
    }

    pub fn pending(&self) -> Option<Duration> {
        self.pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_change_does_not_validate_cached_percent() {
        let mut cache = BluetoothCache::default();
        let t = Duration::from_secs;
        cache.sample(Some(false), (Some(38), Power::Battery), t(0));
        cache.sample(Some(true), (Some(38), Power::Charging), t(1));
        assert_eq!(
            cache.sample(Some(true), (Some(38), Power::Charging), t(9)),
            Observation::Online(None, Power::Charging)
        );
    }
    #[test]
    fn charging_requires_consistent_explicit_evidence() {
        let mut props = BatteryProperties::default();
        props.combined(255);
        props.level(111);
        assert_eq!(props.sample(), (None, Power::Unknown));
        props.level(18);
        assert_eq!(props.sample(), (Some(18), Power::Unknown));
        props.combined(118);
        assert_eq!(props.sample(), (Some(18), Power::Charging));
        let mut cache = BluetoothCache::default();
        let t = Duration::from_secs;
        cache.sample(Some(true), props.sample(), t(0));
        assert_eq!(
            cache.sample(Some(true), props.sample(), t(8)),
            Observation::Online(Level::new(18, false), Power::Charging)
        );
        assert_eq!(
            cache.sample(Some(true), (Some(18), Power::Battery), t(9)),
            Observation::Online(Level::new(18, false), Power::Battery)
        );
        props.combined(18);
        assert_eq!(props.sample(), (Some(18), Power::Unknown));
        props.level(70);
        assert_eq!(props.sample(), (None, Power::Unknown));
    }
    #[test]
    fn only_a_tagged_child_report_can_confirm_restoration() {
        for value in [
            Measurement::Offline,
            Measurement::Failed,
            Measurement::AudioChanged,
            Measurement::Voltage(3732),
            Measurement::UnconfirmedRestore,
        ] {
            assert_eq!(Measurement::decode(Some(value.encode())), value);
        }
        for code in [
            None,
            Some(0),
            Some(1),
            Some(2),
            Some(101),
            Some(3732),
            Some(i32::MIN),
            Some(-1),
        ] {
            assert_eq!(Measurement::decode(code), Measurement::UnconfirmedRestore);
        }
        assert_eq!(
            Measurement::Voltage(3732).observation(),
            Observation::Online(Level::new(41, true), Power::Unknown)
        );
    }
    #[test]
    fn cached_bluetooth_percentage_is_not_proof_of_connection_or_a_fresh_sample() {
        let mut cache = BluetoothCache::default();
        let t = Duration::from_secs;
        let unknown = Observation::Online(None, Power::Unknown);
        assert_eq!(
            cache.observe(Some(false), Some(70), t(0)),
            Observation::Offline
        );
        assert_eq!(cache.observe(Some(true), Some(70), t(2)), unknown);
        assert_eq!(cache.observe(Some(true), Some(70), t(11)), unknown);
        assert_eq!(
            cache.observe(Some(true), Some(30), t(20)),
            Observation::Online(Level::new(30, false), Power::Unknown)
        );
        assert_eq!(
            cache.observe(Some(true), Some(30), t(80)),
            Observation::Deferred
        );
        assert_eq!(
            cache.observe(None, Some(30), t(81)),
            Observation::Unconfirmed
        );
        assert_eq!(
            cache.observe(Some(false), Some(30), t(82)),
            Observation::Offline
        );
    }
    #[test]
    fn bluetooth_categories_are_scoped_to_peripherals() {
        assert_eq!(bluetooth_kind("Laptop", "Battery"), None);
        assert_eq!(bluetooth_kind("G435", "Bluetooth"), Some(Kind::Headphones));
        assert_eq!(bluetooth_kind("MX", "HID Mouse"), Some(Kind::Mouse));
        assert_eq!(
            bluetooth_kind("Slim", "Input.Keyboard"),
            Some(Kind::Keyboard)
        );
        assert_eq!(
            bluetooth_kind("DualSense Wireless Controller", "HID"),
            Some(Kind::Gamepad)
        );
    }
}
