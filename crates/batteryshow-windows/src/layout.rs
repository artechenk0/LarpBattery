//! Explorer supplies a gap in physical pixels. Fit a prefix of visible
//! devices and, if needed, a count. No HWNDs or COM objects here.
use batteryshow_core::devices::Kind;
use batteryshow_windows::app::Indicator;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Identity and bounds that can be checked without an accessibility query.
/// A handle is only compared here. It never prolongs Explorer's lifetime.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Taskbar {
    pub handle: usize,
    pub bounds: Rect,
    pub dpi: i32,
    pub tray_left: Option<i32>,
}

impl Rect {
    pub fn covers_primary(self, width: i32, height: i32) -> bool {
        self.left <= 0 && self.top <= 0 && self.right >= width && self.bottom >= height
    }

    pub fn visible_taskbar(self, width: i32, height: i32, dpi: i32) -> bool {
        (72..=768).contains(&dpi)
            && width > 0
            && height > 0
            && self.left <= 0
            && self.right >= width
            && self.top >= height / 2
            && self.bottom <= height
            && self.bottom.saturating_sub(self.top) >= px(HEIGHT, dpi)
    }
}

/// A positive observation of occupied space is different from a provider
/// disconnect or an incomplete accessibility tree during an Explorer update.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Space {
    Available(Area),
    Occupied,
    Unknown,
}

#[derive(Default)]
pub struct Placement {
    last: Option<(Taskbar, Space, Instant)>,
}

impl Placement {
    // Keep a verified gap through several missed scans on the *same* bar.
    // An explicit conflict, moved tray or replaced Explorer invalidates it now.
    pub const MAX_AGE: Duration = Duration::from_secs(5);

    pub fn observe(&mut self, bar: Taskbar, space: Space, at: Instant) {
        if space != Space::Unknown {
            self.last = Some((bar, space, at));
        }
    }

    pub fn current(&mut self, bar: Option<Taskbar>, now: Instant) -> Space {
        match self.last {
            Some((prior, space, at))
                if Some(prior) == bar && now.saturating_duration_since(at) < Self::MAX_AGE =>
            {
                space
            }
            _ => {
                self.last = None;
                Space::Unknown
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area {
    pub right: i32,
    pub y: i32,
    pub dpi: i32,
    pub available: i32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub dpi: i32,
    pub width: i32,
    pub slots: Vec<Slot>,
    pub light: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Recovery {
    None,
    Raise,
    Redraw,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Slot {
    pub left: i32,
    pub right: i32,
    pub device: Option<Indicator>,
    pub label: String,
}

impl Slot {
    /// Reserve the same three DIPs for the corner marker in every state.
    pub fn label_left(&self, dpi: i32) -> i32 {
        self.left
            + self
                .device
                .as_ref()
                .map_or(0, |d| px(icon_width(d.kind) + 3, dpi))
    }
}

pub const GAP: i32 = 9;
pub const HEIGHT: i32 = 26;
pub const FONT_SIZE: i32 = 12;

pub fn px(dip: i32, dpi: i32) -> i32 {
    (dip * dpi + 48) / 96
}

pub fn icon_width(kind: Kind) -> i32 {
    match kind {
        Kind::Mouse => 13,
        Kind::Headphones => 16,
        Kind::Keyboard | Kind::Gamepad => 18,
    }
}

fn width(device: &Indicator) -> i32 {
    let chars = device.label.chars().count().clamp(2, 4) as i32;
    icon_width(device.kind) + 5 + 8 * chars
}
fn count_width(count: usize) -> i32 {
    13 + 8 * (count.max(1).ilog10() as i32 + 1)
}

impl Frame {
    pub fn hit(&self, x: i32) -> Option<&Slot> {
        self.slots
            .iter()
            .find(|item| (item.left..item.right).contains(&x))
    }

    /// Battery readings and layout may stay unchanged even when Explorer
    /// rises above the indicator. Probe inside a clickable slot, as the
    /// transparent gaps between slots always pass through to the taskbar.
    pub fn recovery(
        &self,
        actual: Option<Rect>,
        bar: Taskbar,
        root_at: impl FnOnce(i32, i32) -> usize,
    ) -> Recovery {
        let height = px(HEIGHT, self.dpi);
        let expected = Rect {
            left: self.x,
            top: self.y,
            right: self.x + self.width,
            bottom: self.y + height,
        };
        if actual != Some(expected) {
            return Recovery::Redraw;
        }
        if let Some(slot) = self.slots.first() {
            let x = self.x + (slot.left + slot.right) / 2;
            if root_at(x, self.y + height / 2) == bar.handle {
                return Recovery::Raise;
            }
        }
        Recovery::None
    }
}

impl Area {
    pub fn fit(self, devices: &[Indicator], light: bool) -> Option<Frame> {
        if devices.is_empty() {
            return None;
        }
        let gap = px(GAP, self.dpi);
        let mut slots = Vec::new();
        let mut used = 0;
        // A count can occasionally be wider than one icon. Evaluate each
        // fitting prefix before choosing the longest one.
        let mut best = None;
        for shown in 0..=devices.len() {
            if shown != 0 {
                let d = &devices[shown - 1];
                let left = used + if shown > 1 { gap } else { 0 };
                used = left + px(width(d), self.dpi);
                if used > self.available {
                    break;
                }
                slots.push(Slot {
                    left,
                    right: used,
                    label: d.label.clone(),
                    device: Some(d.clone()),
                });
            }
            let hidden = devices.len() - shown;
            let total = if hidden == 0 {
                used
            } else {
                used + if shown == 0 { 0 } else { gap } + px(count_width(hidden), self.dpi)
            };
            if total <= self.available {
                best = Some((shown, total));
            }
        }
        let (shown, total) = best?;
        slots.truncate(shown);
        let hidden = devices.len() - shown;
        if hidden != 0 {
            let left = slots.last().map_or(0, |item| item.right + gap);
            slots.push(Slot {
                left,
                right: total,
                device: None,
                label: format!("+{hidden}"),
            });
        }
        Some(Frame {
            x: self.right - total,
            y: self.y,
            dpi: self.dpi,
            width: total,
            slots,
            light,
        })
    }
}

/// Ignore tray children that Explorer also exposes as taskbar buttons.
#[derive(Default)]
pub struct Occupancy {
    tray: Option<i32>,
    controls: Vec<(i32, i32)>,
}
impl Occupancy {
    pub fn tray(&mut self, left: i32) {
        self.tray = Some(self.tray.map_or(left, |known| known.min(left)));
    }
    pub fn control(&mut self, left: i32, right: i32) {
        if right > left {
            self.controls.push((left, right));
        }
    }
    pub fn position(&self, bar: Rect, dpi: i32) -> Space {
        let Some(right) = self.tray else {
            return Space::Unknown;
        };
        let Some(left) = self
            .controls
            .iter()
            .filter(|&&(x, _)| x < right)
            .map(|&(_, end)| end)
            .max()
        else {
            return Space::Unknown;
        };
        let height = bar.bottom.saturating_sub(bar.top);
        if !(72..=768).contains(&dpi)
            || left <= bar.left
            || right <= bar.left
            || right >= bar.right
            || height < px(HEIGHT, dpi)
        {
            return Space::Unknown;
        }
        let margin = px(4, dpi);
        let available = right.saturating_sub(left).saturating_sub(2 * margin);
        if available <= 0 {
            return Space::Occupied;
        }
        if available > 32768 {
            return Space::Unknown;
        }
        Space::Available(Area {
            right: right - margin,
            y: bar.top + (height - px(HEIGHT, dpi)) / 2,
            dpi,
            available,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryshow_core::devices::Badge;
    fn device(kind: Kind, label: &str) -> Indicator {
        Indicator {
            id: format!("{kind:?}"),
            name: "test".into(),
            kind,
            label: label.into(),
            badge: Badge::None,
            disconnected: false,
            can_refresh: true,
        }
    }
    const BAR: Rect = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 192,
    };
    #[test]
    fn tray_buttons_and_chevron_are_not_app_buttons() {
        let mut items = Occupancy::default();
        items.control(-60, -20);
        items.tray(-80);
        assert_eq!(items.position(BAR, 96), Space::Unknown);
        items.control(-320, -200);
        let Space::Available(area) = items.position(BAR, 96) else {
            panic!("room before tray")
        };
        assert_eq!(area.available, 112);
        items.tray(-115);
        assert!(matches!(
            items.position(BAR, 96),
            Space::Available(Area { available: 77, .. })
        ));
        items.control(-116, -90);
        assert_eq!(items.position(BAR, 96), Space::Occupied);
    }

    #[test]
    fn thresholds_are_reversible_at_fractional_scales() {
        let devices = [device(Kind::Mouse, "87"), device(Kind::Headphones, "~41")];
        for dpi in [96, 120, 144, 168, 192, 288, 384] {
            let first = px(width(&devices[0]), dpi);
            let count = px(count_width(1), dpi);
            let both = first + px(GAP, dpi) + px(width(&devices[1]), dpi);
            for (limit, expected, narrow) in [
                (both, Some("~41"), Some("+1")),
                (first + px(GAP, dpi) + count, Some("+1"), Some("+2")),
                (count, Some("+2"), None),
            ] {
                for delta in [1, 0, -1, 0, 1] {
                    let area = Area {
                        right: -100,
                        y: 0,
                        dpi,
                        available: limit + delta,
                    };
                    let frame = area.fit(&devices, false);
                    assert_eq!(
                        frame
                            .as_ref()
                            .and_then(|f| f.slots.last())
                            .map(|s| s.label.as_str()),
                        if delta < 0 { narrow } else { expected }
                    );
                    if let Some(frame) = frame {
                        assert!(frame.width <= area.available);
                        assert_eq!(frame.x + frame.width, area.right);
                        assert!(frame.hit(0).is_some());
                        assert!(frame.hit(frame.width).is_none());
                        assert!(frame.hit(first + 1).is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn every_prefix_and_wide_counters_fit_without_moving_numbers_for_badges() {
        let mut devices = vec![device(Kind::Mouse, "10"); 12];
        devices[10] = device(Kind::Keyboard, "—");
        devices[11] = device(Kind::Gamepad, "~100");
        for available in 1..900 {
            let area = Area {
                right: 1000,
                y: 0,
                dpi: 96,
                available,
            };
            let Some(frame) = area.fit(&devices, true) else {
                assert!(available < count_width(12));
                continue;
            };
            let shown = frame.slots.iter().filter(|s| s.device.is_some()).count();
            if shown < devices.len() {
                assert_eq!(
                    frame.slots.last().expect("counter").label,
                    format!("+{}", devices.len() - shown)
                );
            }
            assert!(frame.width <= available);
            assert!(area.fit(&[], true).is_none());
        }
        let before = width(&devices[0]);
        devices[0].badge = Badge::Bolt;
        assert_eq!(width(&devices[0]), before);
    }

    #[test]
    fn never_guess_unknown_space() {
        for (left, right) in [(-900, -900), (-90, -120), (-1930, -100), (-900, 100)] {
            let mut items = Occupancy::default();
            items.control(left - 10, left);
            items.tray(right);
            assert!(!matches!(items.position(BAR, 96), Space::Available(_)));
        }
        let mut items = Occupancy::default();
        items.control(-800, -500);
        assert_eq!(items.position(BAR, 96), Space::Unknown);
        items.tray(-100);
        assert_eq!(items.position(BAR, 0), Space::Unknown);
        assert_eq!(
            items.position(Rect { bottom: 8, ..BAR }, 96),
            Space::Unknown
        );
    }

    const PRIMARY: Taskbar = Taskbar {
        handle: 10,
        bounds: Rect {
            left: 0,
            top: 1020,
            right: 1920,
            bottom: 1080,
        },
        dpi: 120,
        tray_left: Some(1610),
    };

    #[test]
    fn a_stable_overlay_recovers_only_when_lost_or_covered_by_explorer() {
        let devices = [device(Kind::Mouse, "96"), device(Kind::Headphones, "~55")];
        for available in [px(count_width(2), PRIMARY.dpi), 120] {
            let frame = Area {
                right: 1605,
                y: 1033,
                dpi: PRIMARY.dpi,
                available,
            }
            .fit(&devices, false)
            .expect("at least the counter fits");
            let visible = Rect {
                left: frame.x,
                right: 1605,
                top: 1033,
                bottom: 1066,
            };
            for actual in [
                None,
                Some(Rect {
                    top: 900,
                    ..visible
                }),
            ] {
                assert_eq!(
                    frame.recovery(actual, PRIMARY, |_, _| panic!("no probe while hidden")),
                    Recovery::Redraw
                );
            }
            for owner in [0, 7, 42] {
                assert_eq!(
                    frame.recovery(Some(visible), PRIMARY, |_, _| owner),
                    Recovery::None
                );
            }
            let action = frame.recovery(Some(visible), PRIMARY, |x, y| {
                assert_eq!(frame.hit(x - frame.x), frame.slots.first());
                assert_eq!(y, 1049);
                PRIMARY.handle
            });
            assert_eq!(action, Recovery::Raise);
        }
    }

    #[test]
    fn a_missed_uia_scan_does_not_flash_or_keep_an_obsolete_gap() {
        let start = Instant::now();
        let mut placement = Placement::default();
        let mut items = Occupancy::default();
        items.tray(1610);
        items.control(950, 1140);
        let gap = items.position(PRIMARY.bounds, PRIMARY.dpi);
        assert!(matches!(gap, Space::Available(_)));
        let at = |ms| start + Duration::from_millis(ms);
        placement.observe(PRIMARY, gap, start);
        for ms in [650, 1300, 2050, 3750, 4999] {
            placement.observe(PRIMARY, Space::Unknown, at(ms));
            assert_eq!(placement.current(Some(PRIMARY), at(ms)), gap);
        }
        assert_eq!(placement.current(Some(PRIMARY), at(5000)), Space::Unknown);
        placement.observe(PRIMARY, gap, at(5100));
        assert_eq!(placement.current(Some(PRIMARY), at(5100)), gap);
        placement.observe(PRIMARY, Space::Occupied, at(5150));
        assert_eq!(placement.current(Some(PRIMARY), at(5150)), Space::Occupied);
        for changed in [
            None,
            Some(Taskbar {
                dpi: 144,
                ..PRIMARY
            }),
            Some(Taskbar {
                tray_left: Some(1560),
                ..PRIMARY
            }),
            Some(Taskbar {
                handle: 11,
                ..PRIMARY
            }),
            Some(Taskbar {
                bounds: Rect {
                    top: 1000,
                    ..PRIMARY.bounds
                },
                ..PRIMARY
            }),
        ] {
            placement.observe(PRIMARY, gap, start);
            assert_eq!(placement.current(changed, at(100)), Space::Unknown);
            assert_eq!(placement.current(Some(PRIMARY), at(101)), Space::Unknown);
        }
    }

    #[test]
    fn primary_monitor_maximized_window_and_auto_hide_are_distinct() {
        let screen = Rect {
            top: 0,
            ..PRIMARY.bounds
        };
        assert!(screen.covers_primary(1920, 1080));
        let maximized = Rect {
            bottom: 1028,
            left: -8,
            top: -8,
            right: 1928,
        };
        assert!(!maximized.covers_primary(1920, 1080));
        assert!(PRIMARY.bounds.visible_taskbar(1920, 1080, 120));
        assert!(!Rect {
            top: 1078,
            bottom: 1138,
            ..PRIMARY.bounds
        }
        .visible_taskbar(1920, 1080, 120));
        assert!(!Rect {
            top: 1078,
            ..PRIMARY.bounds
        }
        .visible_taskbar(1920, 1080, 120));
    }

    #[test]
    fn compact_labels_at_125_percent_match_the_reported_devices() {
        let area = Area {
            right: 1650,
            y: 0,
            dpi: 120,
            available: 120,
        };
        let frame = area
            .fit(
                &[device(Kind::Mouse, "96"), device(Kind::Headphones, "~55")],
                false,
            )
            .expect("space");
        assert_eq!(frame.width, 110);
        assert_eq!(frame.slots[1].label, "~55");
        assert_eq!(px(FONT_SIZE, 120), 15);
    }
}
