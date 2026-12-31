//! A single device registry consumes observations from any transport.
use std::{collections::BTreeMap, time::Duration};

/// Time for which a previously connected device remains grey on the taskbar.
pub const GRACE: Duration = Duration::from_secs(30);
/// Fallback scan in the absence of hardware events. A guarded device can defer.
pub const RESCAN: Duration = Duration::from_secs(60);

/// Declaration order is also the display order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    /// Pointing device.
    Mouse,
    /// Physical keyboard.
    Keyboard,
    /// Headset or headphones.
    Headphones,
    /// Game controller.
    Gamepad,
}

/// Wireless connection as seen by the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transport {
    /// USB radio receiver.
    Radio,
    /// Classic Bluetooth or Bluetooth LE.
    Bluetooth,
}

/// Stable identity is independent of the display name and device category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Transport-namespaced device or receiver identity.
    pub id: String,
    /// System or model name, never overwritten by a local nickname.
    pub name: String,
    /// Device category.
    pub kind: Kind,
    /// Wireless link.
    pub transport: Transport,
}

/// A validated exact reading or an estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    value: u8,
    approximate: bool,
}

impl Level {
    /// Out-of-range reports are missing data, never a clamped percentage.
    pub fn new(value: u8, approximate: bool) -> Option<Self> {
        (value <= 100).then_some(Self { value, approximate })
    }
    /// Integer percentage, including a real zero.
    pub fn value(self) -> u8 {
        self.value
    }
    /// True for voltage-derived and other inexact values.
    pub fn approximate(self) -> bool {
        self.approximate
    }
    /// Threshold band, independent of charging.
    pub fn band(self) -> Option<Threshold> {
        match self.value {
            0..=10 => Some(Threshold::Critical),
            11..=20 => Some(Threshold::Low),
            _ => None,
        }
    }
}

/// A falling threshold crossing. Only the most severe crossing is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threshold {
    /// Low battery.
    Low,
    /// Critical battery.
    Critical,
}

impl Threshold {
    /// Percentage at which a previously higher reading triggers this warning.
    pub fn percent(self) -> u8 {
        match self {
            Self::Low => 20,
            Self::Critical => 10,
        }
    }
}

/// Power information reported independently of the percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// No reliable status flag.
    Unknown,
    /// Running on battery.
    Battery,
    /// Confirmed charging.
    Charging,
}

/// An observation about a single device. Presence of a dongle alone is never Online.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    /// Confirmed wireless link with optional fresh level.
    Online(Option<Level>, Power),
    /// Confirmed link loss or removal of the receiver.
    Offline,
    /// Link state is ambiguous, e.g. AJ159 flag 01. Ignore cached percentages.
    Unconfirmed,
    /// Receiver reports either charging or shutdown.
    ChargingOrOff,
    /// No new data, e.g. a busy audio endpoint. Do not change previous state.
    Deferred,
}

/// Evidence of connectivity, independent of whether the battery is readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Confirmed wireless connection.
    Online,
    /// Confirmed disconnect.
    Offline,
    /// A receiver or a stale OS property without a verified wireless connection.
    Unconfirmed,
}

/// Overlay on the icon. Connection and power take precedence over level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    /// Plain icon.
    None,
    /// A low or critical battery dot.
    Dot(Threshold),
    /// Charging bolt.
    Bolt,
}

/// User choices persist independently of measurements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    /// Local nickname, or the system name when empty.
    pub alias: String,
    /// Include in available taskbar space.
    pub taskbar: bool,
    /// Exclude from the panel, taskbar and notifications.
    pub removed: bool,
    /// Warn when a threshold is crossed.
    pub alerts: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            alias: String::new(),
            taskbar: true,
            removed: false,
            alerts: true,
        }
    }
}

/// Current state and last successful measurement for one identity.
#[derive(Debug)]
pub struct Device {
    identity: Identity,
    preferences: Preferences,
    link: Link,
    rises: u8,
    ambiguous: bool,
    power: Power,
    level: Option<Level>,
    last: Option<(Level, Duration)>,
    baseline: Option<Level>,
    lost_at: Option<Duration>,
}

impl Device {
    fn new(identity: Identity, preferences: Preferences) -> Self {
        Self {
            identity,
            preferences,
            link: Link::Unconfirmed,
            rises: 0,
            ambiguous: false,
            power: Power::Unknown,
            level: None,
            last: None,
            baseline: None,
            lost_at: None,
        }
    }
    /// Descriptor supplied by the source.
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    /// Effective name, also used in tooltips and alerts.
    pub fn name(&self) -> &str {
        match self.preferences.alias.trim() {
            "" => &self.identity.name,
            name => name,
        }
    }
    /// User choices for this ID.
    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }
    /// Current link evidence.
    pub fn link(&self) -> Link {
        self.link
    }
    /// Receiver cannot distinguish charging from shutdown.
    pub fn charging_or_off(&self) -> bool {
        self.ambiguous
    }
    /// A short-lived hint only. Never change the confirmed power or badge.
    pub fn likely_charging(&self, now: Duration) -> bool {
        self.rises >= 2
            && self
                .updated()
                .is_some_and(|t| now.saturating_sub(t) < Duration::from_secs(1200))
    }
    /// Current charging status.
    pub fn power(&self) -> Power {
        self.power
    }
    /// Level for rendering. Grey disconnected icons keep the last known reading.
    pub fn level(&self) -> Option<Level> {
        if self.link == Link::Offline {
            self.last.map(|v| v.0)
        } else {
            self.level
        }
    }
    /// Monotonic time of the last successful measurement, never that of a failed scan.
    pub fn updated(&self) -> Option<Duration> {
        self.last.map(|v| v.1)
    }
    /// Taskbar eligibility before the available width is applied.
    pub fn visible(&self, now: Duration) -> bool {
        !self.preferences.removed
            && self.preferences.taskbar
            && (self.link == Link::Online
                || self
                    .lost_at
                    .is_some_and(|at| now.saturating_sub(at) < GRACE))
    }
    /// Charge marker for the native icon.
    pub fn badge(&self) -> Badge {
        if self.link != Link::Online {
            return Badge::None;
        }
        if self.power == Power::Charging {
            return Badge::Bolt;
        }
        self.level
            .and_then(Level::band)
            .map_or(Badge::None, Badge::Dot)
    }
    fn observe(&mut self, data: Observation, now: Duration) -> Option<Threshold> {
        if data != Observation::Deferred {
            self.rises = match (data, self.level, self.updated()) {
                (Observation::Online(Some(next), Power::Unknown), Some(prev), Some(at))
                    if self.power == Power::Unknown
                        && now > at
                        && now - at <= Duration::from_secs(1200)
                        && next.approximate() == prev.approximate()
                        && next.value() > prev.value() =>
                {
                    self.rises.saturating_add(1)
                }
                _ => 0,
            };
            self.ambiguous = data == Observation::ChargingOrOff;
        }
        match data {
            Observation::Online(level, power) => {
                self.link = Link::Online;
                self.lost_at = None;
                self.level = level;
                self.power = power;
                let current = level?;
                self.last = Some((current, now));
                let prior = self.baseline.replace(current)?;
                if !self.preferences.removed && self.preferences.alerts {
                    return current.band().filter(|t| prior.value() > t.percent());
                }
            }
            Observation::Offline => {
                if self.link == Link::Online {
                    self.lost_at = Some(now);
                }
                self.link = Link::Offline;
                self.baseline = None;
                self.level = None;
                self.power = Power::Unknown;
            }
            Observation::Unconfirmed | Observation::ChargingOrOff => {
                self.link = Link::Unconfirmed;
                self.lost_at = None;
                self.power = Power::Unknown;
                self.level = None;
                self.baseline = None;
            }
            Observation::Deferred => {}
        }
        None
    }
}

/// Device state is owned here, keyed by identity across scans, reconnects and events.
#[derive(Default, Debug)]
pub struct Registry(BTreeMap<String, Device>);

impl Registry {
    /// Restore metadata and preferences only. A saved device starts offline.
    pub fn remember(&mut self, identity: Identity, preferences: Preferences) {
        self.0.entry(identity.id.clone()).or_insert_with(|| {
            let mut device = Device::new(identity, preferences);
            device.link = Link::Offline;
            device
        });
    }
    /// Upsert metadata and apply one event. The returned alert is consumed exactly once.
    pub fn observe(
        &mut self,
        identity: Identity,
        data: Observation,
        now: Duration,
    ) -> Option<Threshold> {
        use std::collections::btree_map::Entry;
        let device = match self.0.entry(identity.id.clone()) {
            Entry::Vacant(slot) => slot.insert(Device::new(identity, Preferences::default())),
            Entry::Occupied(slot) => {
                let device = slot.into_mut();
                device.identity = identity;
                device
            }
        };
        device.observe(data, now)
    }
    /// Modify only an existing device. Returns false for a stale UI command.
    pub fn configure(&mut self, id: &str, preferences: Preferences) -> bool {
        let Some(device) = self.0.get_mut(id) else {
            return false;
        };
        device.preferences = preferences;
        true
    }
    /// Read by source identity.
    pub fn get(&self, id: &str) -> Option<&Device> {
        self.0.get(id)
    }
    /// Delay until a disconnected indicator will disappear. There is no
    /// reason to recalculate snapshots periodically for stable devices.
    pub fn next_change(&self, now: Duration) -> Option<Duration> {
        self.0
            .values()
            .filter(|d| d.visible(now))
            .filter_map(|d| {
                d.lost_at
                    .map(|lost| lost.saturating_add(GRACE).saturating_sub(now))
            })
            .min()
    }
    /// All known devices in fixed category order, then by stable ID.
    pub fn ordered(&self) -> Vec<&Device> {
        let mut devices: Vec<_> = self.0.values().collect();
        devices.sort_by_key(|d| d.identity.kind);
        devices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration as D;
    fn identity(id: &str) -> Identity {
        Identity {
            id: id.into(),
            name: "Mouse".into(),
            kind: Kind::Mouse,
            transport: Transport::Radio,
        }
    }
    fn sample(value: u8) -> Observation {
        Observation::Online(Level::new(value, false), Power::Battery)
    }
    #[test]
    fn exact_edges_empty_levels_and_charging() {
        let mut r = Registry::default();
        for (p, band) in [
            (0, Some(Threshold::Critical)),
            (10, Some(Threshold::Critical)),
            (11, Some(Threshold::Low)),
            (20, Some(Threshold::Low)),
            (21, None),
            (100, None),
        ] {
            let level = Level::new(p, true).expect("valid sample");
            assert!(level.approximate());
            assert_eq!(level.band(), band);
            for power in [Power::Battery, Power::Charging] {
                r.observe(
                    identity("a"),
                    Observation::Online(Some(level), power),
                    D::ZERO,
                );
                let d = r.get("a").expect("known");
                let badge = if power == Power::Charging {
                    Badge::Bolt
                } else {
                    band.map_or(Badge::None, Badge::Dot)
                };
                assert_eq!(d.badge(), badge);
                assert_eq!(d.level().map(Level::value), Some(p));
            }
        }
        assert_eq!(Level::new(101, false), None);
        r.observe(
            identity("b"),
            Observation::Online(None, Power::Unknown),
            D::ZERO,
        );
        let b = r.get("b").expect("known");
        assert_eq!(b.level(), None);
        assert!(b.visible(D::ZERO));
        assert_eq!(r.observe(identity("b"), sample(0), D::ZERO), None);
        assert_eq!(
            r.get("b").and_then(Device::level).map(Level::value),
            Some(0)
        );
    }
    #[test]
    fn warnings_only_on_downward_crossings_with_unknowns_skipped() {
        for (values, expected) in [
            (&[21, 20, 20, 10, 9][..], vec![20, 10]),
            (&[21, 9, 9, 100], vec![10]),
            (&[10, 11, 10, 20, 21, 20, 0], vec![10, 20, 10]),
            (&[21, 255, 19, 255, 9], vec![20, 10]),
            (&[9, 10, 10, 9, 100], vec![]),
        ] {
            for alerts in [true, false] {
                let mut r = Registry::default();
                r.remember(
                    identity("a"),
                    Preferences {
                        taskbar: false,
                        alerts,
                        ..Preferences::default()
                    },
                );
                let sent: Vec<_> = values
                    .iter()
                    .filter_map(|&p| {
                        r.observe(identity("a"), sample(p), D::ZERO)
                            .map(Threshold::percent)
                    })
                    .collect();
                assert_eq!(sent, if alerts { expected.clone() } else { vec![] });
            }
        }
    }
    #[test]
    fn trend_expires_and_never_confirms_charging() {
        let mut r = Registry::default();
        for (t, p) in [(0, 33), (900, 37), (1800, 40)] {
            r.observe(
                identity("a"),
                Observation::Online(Level::new(p, true), Power::Unknown),
                D::from_secs(t),
            );
        }
        let d = r.get("a").expect("registered");
        assert!(d.likely_charging(D::from_secs(1801)));
        assert!(!d.likely_charging(D::from_secs(3000)));
        assert_eq!(d.badge(), Badge::None);
        r.observe(identity("a"), Observation::Offline, D::from_secs(1802));
        assert!(!r
            .get("a")
            .expect("registered")
            .likely_charging(D::from_secs(1802)));
    }
    #[test]
    fn same_model_two_ids_reconnect_and_repeat_offline() {
        let t = D::from_secs;
        let mut r = Registry::default();
        for id in ["a", "b", "b"] {
            r.observe(identity(id), sample(24), t(1));
        }
        r.configure(
            "b",
            Preferences {
                alias: "Left".into(),
                taskbar: false,
                alerts: false,
                removed: false,
            },
        );
        assert_eq!(r.ordered().len(), 2);
        let b = r.get("b").expect("second");
        assert_eq!(b.name(), "Left");
        assert!(!b.visible(t(2)));
        r.observe(identity("a"), Observation::Deferred, t(3));
        assert_eq!(r.get("a").and_then(Device::updated), Some(t(1)));
        for second in [4, 17] {
            r.observe(identity("a"), Observation::Offline, t(second));
        }
        let a = r.get("a").expect("first");
        assert!(a.visible(t(33)));
        assert_eq!(a.level(), Level::new(24, false));
        assert_eq!(a.badge(), Badge::None);
        assert_eq!(r.observe(identity("a"), sample(9), t(33)), None);
        assert!(r.get("a").expect("reconnected").visible(t(34)));
        r.observe(identity("a"), Observation::Offline, t(35));
        r.observe(identity("a"), Observation::Offline, t(63));
        let a = r.get("a").expect("first");
        assert!(a.visible(t(64)));
        assert_eq!(r.next_change(t(64)), Some(t(1)));
        assert!(!a.visible(t(65)));
        assert_eq!(r.next_change(t(65)), None);
        assert_eq!(a.badge(), Badge::None);
    }
    #[test]
    fn presence_and_stale_properties_never_imply_a_live_link() {
        let mut r = Registry::default();
        for data in [
            Observation::Deferred,
            Observation::Unconfirmed,
            Observation::Offline,
        ] {
            r.observe(identity("x"), data, D::ZERO);
            assert!(!r.get("x").expect("entry").visible(D::ZERO));
        }
        r.observe(identity("x"), sample(82), D::ZERO);
        r.observe(identity("x"), Observation::Unconfirmed, D::from_secs(2));
        let d = r.get("x").expect("entry");
        assert_eq!(d.link(), Link::Unconfirmed);
        assert_eq!(d.level(), None);
        assert_eq!(d.updated(), Some(D::ZERO));
    }
}
