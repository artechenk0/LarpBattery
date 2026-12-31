//! G435 LIGHTSPEED reports and automatic polling guard.
use std::time::Duration;

/// Decode a bridge response, matching voltage replies by sequence number.
pub fn parse(b: &[u8], cmd: u8, seq: u8) -> Option<u16> {
    if cmd == 49 {
        b.windows(7)
            .find(|w| w[..5] == [7, 0, 6, seq | 128, 0])
            .map(|w| u16::from_le_bytes([w[5], w[6]]))
    } else {
        b.windows(4)
            .find(|w| w[..3] == [2, 0, cmd] && w[3] <= 1)
            .map(|w| w[3] as u16)
    }
}
/// Piecewise linear estimate from the G435 voltage curve in deddroid's protocol.rs.
pub fn estimate(mv: u16) -> u16 {
    let points = [
        (3400, 0),
        (3500, 5),
        (3600, 15),
        (3800, 55),
        (3850, 62),
        (3900, 70),
        (4200, 100),
    ];
    for pair in points.windows(2) {
        let [(a, p), (b, q)] = [pair[0], pair[1]];
        if mv <= b {
            return p + ((mv.saturating_sub(a)) * (q - p) + (b - a) / 2) / (b - a);
        }
    }
    100
}
/// Minimum uninterrupted idle period.
pub const QUIET: Duration = Duration::from_secs(15);
/// Minimum interval after a manual or automatic attempt.
pub const INTERVAL: Duration = Duration::from_secs(900);

/// Tracks monotonic samples for automatic polling only.
#[derive(Default)]
pub struct Gate {
    since: Option<Duration>,
    previous: Option<Duration>,
    due: Duration,
}
impl Gate {
    /// Record an audio sample. Unknown or busy endpoints must pass false.
    pub fn ready(&mut self, now: Duration, clear: bool) -> bool {
        if self
            .previous
            .is_some_and(|last| now.saturating_sub(last) > Duration::from_secs(1))
        {
            self.since = None;
        }
        self.previous = Some(now);
        if !clear {
            self.since = None;
            return false;
        }
        let start = *self.since.get_or_insert(now);
        now >= self.due && now.saturating_sub(start) >= QUIET
    }
    /// Start the cooldown after a measurement attempt finishes.
    pub fn attempted(&mut self, now: Duration) {
        self.due = now.saturating_add(INTERVAL);
        self.since = None;
    }
}

#[test]
fn replies() {
    assert_eq!(estimate(3732), 41);
    assert_eq!(estimate(3400), 0);
    assert_eq!(estimate(4200), 100);
    assert_eq!(parse(&[6, 2, 0, 227, 1], 227, 1), Some(1));
    let b = [6, 7, 0, 6, 131, 0, 116, 14];
    assert_eq!(parse(&b, 49, 3), Some(3700));
    assert_eq!(parse(&b, 49, 2), None);
}
#[test]
fn idle_and_cooldown() {
    let mut gate = Gate::default();
    for i in 0..=30 {
        assert_eq!(gate.ready(Duration::from_secs(i), i != 14), i == 30)
    }
    gate.attempted(Duration::from_secs(30));
    for i in 31..=930 {
        assert_eq!(gate.ready(Duration::from_secs(i), true), i == 930)
    }
    assert!(!gate.ready(Duration::from_secs(935), true));
}

#[test]
fn truncated_and_unknown_replies() {
    assert_eq!(parse(&[7, 0, 6, 131, 0, 116], 49, 3), None);
    assert_eq!(parse(&[2, 0, 227, 2], 227, 1), None);
    assert_eq!(parse(&[], 49, 3), None);
}

/// Audio evidence for an automatic attempt. Both endpoints must be idle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Audio {
    /// No active rendering or capture session and no measured level.
    Idle,
    /// A session or signal is active.
    Busy,
    /// Session lookup failed, or the endpoint is ambiguous.
    Unknown,
}

/// Only an explicit user command bypasses the quiet period and cooldown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Explicit Refresh for this receiver.
    Manual,
    /// Automatic audio sample.
    Automatic(Audio),
}

/// State transitions are per receiver, including after a reconnect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Waiting for an eligible measurement.
    #[default]
    Waiting,
    /// A single child process is responsible for both measurement and cleanup.
    Running,
    /// The original route could not be verified. No further exchanges allowed.
    Blocked,
}

/// Per-receiver guard shared by all entry points.
#[derive(Default)]
pub struct Poller {
    gate: Gate,
    status: Status,
}

impl Poller {
    /// Reserve a single measurement. Repeated requests while running coalesce.
    pub fn start(&mut self, now: Duration, request: Request) -> bool {
        if self.status != Status::Waiting {
            return false;
        }
        if let Request::Automatic(audio) = request {
            if !self.gate.ready(now, audio == Audio::Idle) {
                return false;
            }
        }
        self.status = Status::Running;
        true
    }
    /// Finish an attempt, including a failed reading. An abnormal child exit
    /// must pass false because the device route is unknown.
    pub fn finish(&mut self, now: Duration, restored: bool) {
        if self.status != Status::Running {
            return;
        }
        self.status = if restored {
            Status::Waiting
        } else {
            Status::Blocked
        };
        self.gate.attempted(now);
    }
    /// Avoid sampling endpoints for the whole 15 minute interval.
    pub fn needs_audio(&self, now: Duration) -> bool {
        self.status == Status::Waiting && now.saturating_add(QUIET) >= self.gate.due
    }
    /// Current exclusion state.
    pub fn status(&self) -> Status {
        self.status
    }
    /// Device removal invalidates current evidence of continuous silence only.
    pub fn interrupted(&mut self) {
        self.gate.since = None;
    }
}

#[test]
fn refresh_bypasses_audio_and_time_but_never_exclusion_or_restore_failure() {
    use Request::*;
    let mut poller = Poller::default();
    let t = Duration::from_secs;
    for sample in [Audio::Busy, Audio::Unknown] {
        assert!(!poller.start(t(0), Automatic(sample)));
        assert!(poller.start(t(0), Manual));
        assert!(!poller.start(t(0), Manual));
        assert!(!poller.start(t(0), Automatic(Audio::Idle)));
        poller.finish(t(1), true);
    }
    assert!(!poller.needs_audio(t(885)));
    for i in 886..=901 {
        assert!(poller.needs_audio(t(i)));
        assert_eq!(poller.start(t(i), Automatic(Audio::Idle)), i == 901);
    }
    poller.finish(t(907), true);
    assert!(poller.start(t(908), Manual));
    poller.finish(t(909), false);
    poller.interrupted();
    assert_eq!(poller.status(), Status::Blocked);
    assert!(!poller.start(t(1900), Manual));
    assert!(!poller.start(t(1900), Automatic(Audio::Idle)));
    let mut other = Poller::default();
    assert!(other.start(t(1900), Manual));
}

#[test]
fn silence_must_be_continuous_even_through_reconnects() {
    let mut poller = Poller::default();
    for i in 0..=50 {
        if i == 35 {
            poller.interrupted();
        }
        if (10..15).contains(&i) {
            continue;
        }
        let audio = match i {
            19 => Audio::Unknown,
            24 => Audio::Busy,
            _ => Audio::Idle,
        };
        assert_eq!(
            poller.start(Duration::from_secs(i), Request::Automatic(audio)),
            i == 50
        );
    }
}
