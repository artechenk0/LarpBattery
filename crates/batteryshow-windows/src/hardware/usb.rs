//! One scheduler, with blocking HID operations isolated from both UI and audio sampling.
use super::{audio, g435, hid, Emit, Event, Measurement, Message, Request, Update};
use crate::app::Probe;
use batteryshow_core::{
    ajazz,
    devices::{Identity, Kind, Level, Observation, Power, Transport, RESCAN},
    g435::{Audio, Poller, Request as Trigger, Status},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    os::windows::process::CommandExt,
    process::Command,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

fn audio_state(apt: Option<&audio::Apartment>) -> Audio {
    match apt.and_then(|apt| audio::activity(apt).ok()) {
        Some(audio::Audio::Idle) => Audio::Idle,
        Some(audio::Audio::Playing | audio::Audio::Recording) => Audio::Busy,
        _ => Audio::Unknown,
    }
}

/// Entry point exclusively for a one-shot reader of this executable.
/// The child repeats the audio check just before opening an automatic exchange.
pub fn child(path: &str, manual: bool) -> i32 {
    let result = if !manual && audio_state(audio::Apartment::init().ok().as_ref()) != Audio::Idle {
        Measurement::AudioChanged
    } else {
        match g435::read(path) {
            Ok(Some(mv)) => Measurement::Voltage(mv),
            Ok(None) => Measurement::Offline,
            Err(g435::Failure::Measurement(_)) => Measurement::Failed,
            Err(g435::Failure::Restore(_)) => Measurement::UnconfirmedRestore,
        }
    };
    result.encode()
}

fn measure(path: &str, manual: bool) -> Measurement {
    let spawn = || -> io::Result<std::process::Child> {
        Command::new(std::env::current_exe()?)
            .arg(if manual {
                "--read-g435"
            } else {
                "--guard-g435"
            })
            .arg(path)
            .creation_flags(0x0800_0000 | 0x0000_0200) // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
            .spawn()
    };
    let Ok(mut child) = spawn() else {
        return Measurement::Failed;
    };
    // Never terminate a child during route restoration. Uncertain completion
    // disables all further probes, even if the old process returns later.
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => return Measurement::decode(exit.code()),
            Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                thread::sleep(Duration::from_millis(40))
            }
            _ => return Measurement::UnconfirmedRestore,
        }
    }
}

struct Radio {
    identity: Identity,
    path: String,
    present: bool,
    mouse_busy: bool,
    poller: Poller,
    detached_during_read: bool,
}

impl Radio {
    fn new(id: String, path: String, kind: Kind) -> Self {
        let identity = Identity {
            id,
            name: if kind == Kind::Mouse {
                "AJAZZ AJ159 Pro"
            } else {
                "Logitech G435"
            }
            .into(),
            kind,
            transport: Transport::Radio,
        };
        Self {
            identity,
            path,
            present: false,
            mouse_busy: false,
            poller: Poller::default(),
            detached_during_read: false,
        }
    }

    fn send(&self, emit: &Emit, data: Observation) {
        let probe = if self.poller.status() == Status::Blocked {
            Some(Probe::Blocked)
        } else if !self.present {
            None
        } else if self.mouse_busy || self.poller.status() == Status::Running {
            Some(Probe::Reading)
        } else {
            Some(Probe::Available)
        };
        emit(Event::Device(Update {
            device: self.identity.clone(),
            data,
            probe,
        }));
    }

    fn try_start(&mut self, now: Duration, trigger: Trigger, tx: &Sender<Message>, emit: &Emit) {
        if !self.present {
            return;
        }
        let mouse = self.identity.kind == Kind::Mouse;
        if mouse {
            if self.mouse_busy {
                return;
            }
            self.mouse_busy = true;
        } else if !self.poller.start(now, trigger) {
            return;
        }
        let id = self.identity.id.clone();
        let path = self.path.clone();
        let tx = tx.clone();
        let manual = trigger == Trigger::Manual;
        self.detached_during_read = false;
        self.send(emit, Observation::Deferred);
        emit(Event::Diagnostic(format!(
            "{} measurement started (manual={manual})",
            self.identity.name
        )));
        let result = thread::Builder::new()
            .name("HID request".into())
            .spawn(move || {
                let response = if mouse {
                    Message::Mouse(id, hid::ajazz_status(&path))
                } else {
                    Message::Headset(id, measure(&path, manual))
                };
                let _ = tx.send(response);
            });
        if let Err(error) = result {
            self.mouse_busy = false;
            self.poller.finish(now, true);
            self.send(emit, Observation::Deferred);
            emit(Event::Error {
                title: "Cannot start a measurement",
                detail: error.to_string(),
            });
        }
    }
}

fn scan(radios: &mut BTreeMap<String, Radio>, tx: &Sender<Message>, now: Duration, emit: &Emit) {
    let paths = match hid::paths() {
        Ok(paths) => paths,
        Err(error) => {
            emit(Event::Diagnostic(format!("USB discovery failed: {error}")));
            return;
        }
    };
    let mut present = BTreeSet::new();
    for path in paths {
        let lower = path.to_ascii_lowercase();
        let kind = if g435::matches(&lower) {
            Kind::Headphones
        } else if lower.contains("#vid_3151&pid_402d&") {
            match hid::is_ajazz(&path, false) {
                Ok(true) => Kind::Mouse,
                Ok(false) => continue,
                Err(_) => {
                    // A temporarily busy HID interface is not an unplug event.
                    if let Some(known) =
                        radios.values().find(|r| r.path.eq_ignore_ascii_case(&path))
                    {
                        present.insert(known.identity.id.clone());
                    }
                    continue;
                }
            }
        } else {
            continue;
        };
        let id = radios
            .values()
            .find(|r| r.path.eq_ignore_ascii_case(&path))
            .map(|r| r.identity.id.clone())
            .unwrap_or_else(|| {
                let model = if kind == Kind::Mouse { "aj159" } else { "g435" };
                let key = hid::container_id(&path).unwrap_or(lower);
                format!("usb:{model}:{key}")
            });
        if !present.insert(id.clone()) {
            continue;
        }
        let radio = radios
            .entry(id.clone())
            .or_insert_with(|| Radio::new(id, path.clone(), kind));
        if !radio.path.eq_ignore_ascii_case(&path) {
            radio.path = path;
            radio.poller.interrupted();
            radio.detached_during_read = true;
        }
        let just_attached = !radio.present;
        radio.present = true;
        if kind == Kind::Mouse {
            radio.try_start(now, Trigger::Automatic(Audio::Unknown), tx, emit);
        } else if just_attached {
            radio.send(emit, Observation::Unconfirmed);
        } else {
            radio.send(emit, Observation::Deferred);
        }
    }
    for (id, radio) in radios.iter_mut() {
        if radio.present && !present.contains(id) {
            radio.present = false;
            radio.detached_during_read = true;
            radio.poller.interrupted();
            radio.send(emit, Observation::Offline);
        }
    }
}

pub(super) fn run(emit: Emit, tx: Sender<Message>, rx: Receiver<Message>) {
    let apt = audio::Apartment::init().ok();
    let start = Instant::now();
    let mut radios = BTreeMap::new();
    let mut next_scan = Duration::ZERO;
    let mut next_audio = Duration::ZERO;
    let mut previous = None;
    loop {
        let now = start.elapsed();
        if now >= next_scan {
            scan(&mut radios, &tx, now, &emit);
            next_scan = start.elapsed() + RESCAN;
        }
        let now = start.elapsed();
        if now >= next_audio {
            let mut audio = None;
            for radio in radios.values_mut() {
                if radio.present
                    && radio.identity.kind == Kind::Headphones
                    && radio.poller.needs_audio(now)
                {
                    let sample = *audio.get_or_insert_with(|| audio_state(apt.as_ref()));
                    radio.try_start(start.elapsed(), Trigger::Automatic(sample), &tx, &emit);
                }
            }
            if previous != audio {
                if let Some(sample) = audio {
                    emit(Event::Diagnostic(format!("G435 audio: {sample:?}")));
                }
                previous = audio;
            }
            next_audio = start.elapsed() + Duration::from_millis(300);
        }
        let msg = match rx.recv_timeout(next_audio.min(next_scan).saturating_sub(start.elapsed())) {
            Ok(value) => value,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        match msg {
            Message::Request(Request::Stop) => return,
            Message::Request(Request::Scan) | Message::Changed => {
                next_scan = next_scan.min(start.elapsed() + Duration::from_millis(250));
            }
            Message::Request(Request::Refresh(id)) => {
                if let Some(radio) = radios.get_mut(&id) {
                    radio.try_start(start.elapsed(), Trigger::Manual, &tx, &emit);
                }
            }
            Message::Mouse(id, report) => {
                let Some(radio) = radios.get_mut(&id) else {
                    continue;
                };
                radio.mouse_busy = false;
                if !radio.present {
                    continue;
                }
                if radio.detached_during_read {
                    radio.try_start(
                        start.elapsed(),
                        Trigger::Automatic(Audio::Unknown),
                        &tx,
                        &emit,
                    );
                    continue;
                }
                let observation = match report {
                    Ok(bytes) => {
                        emit(Event::Diagnostic(format!(
                            "AJ159 status: {:02x?}",
                            &bytes[..8]
                        )));
                        match ajazz::percent(&bytes) {
                            Some(p) => Observation::Online(Level::new(p, false), Power::Unknown),
                            None if ajazz::charging_or_off(&bytes) => Observation::ChargingOrOff,
                            None => Observation::Unconfirmed,
                        }
                    }
                    Err(error) => {
                        emit(Event::Diagnostic(format!("AJ159 read failed: {error}")));
                        Observation::Unconfirmed
                    }
                };
                radio.send(&emit, observation);
            }
            Message::Headset(id, result) => {
                let Some(radio) = radios.get_mut(&id) else {
                    continue;
                };
                let restored = result != Measurement::UnconfirmedRestore;
                radio.poller.finish(start.elapsed(), restored);
                emit(Event::Diagnostic(format!("G435 measurement: {result:?}")));
                if !restored {
                    emit(Event::Error { title: "G435 polling stopped", detail: "Receiver recovery could not be confirmed. Check the audio route before restarting BatteryShow.".into() });
                }
                let data = if radio.detached_during_read {
                    Observation::Deferred
                } else {
                    result.observation()
                };
                radio.send(&emit, data);
            }
        }
    }
}
