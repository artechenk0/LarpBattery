//! Stdin/stdout harness for browser tests. No network listener, profile,
//! OS integration, HID or Bluetooth. Not embedded in the shipping EXE.
use batteryshow_core::devices::{Identity, Kind, Level, Observation, Power, Transport};
use batteryshow_windows::{
    app::{App, Command, Effect, Probe},
    profile::Settings,
    sources::Measurement,
};
use serde::Deserialize;
use std::{
    io::{self, BufRead},
    time::Duration,
};

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    advance: u64,
    command: Option<Command>,
}

fn fixture(start: Duration, extras: usize, desktop: bool) -> App {
    let mut app = App::live(Settings::default(), start);
    let mut insert = |name: String, kind, reading| {
        let id = name.clone();
        let identity = Identity {
            id: id.clone(),
            kind,
            name,
            transport: Transport::Radio,
        };
        app.observe(identity, reading, Duration::ZERO);
        app.set_probe(&id, Some(Probe::Available));
    };
    insert(
        "AJAZZ AJ159 Pro".into(),
        Kind::Mouse,
        Observation::Online(
            Level::new(if desktop { 96 } else { 87 }, false),
            Power::Battery,
        ),
    );
    insert(
        "Logitech G435".into(),
        Kind::Headphones,
        Observation::Online(
            Level::new(if desktop { 55 } else { 18 }, true),
            Power::Battery,
        ),
    );
    for n in 1..=extras {
        insert(
            format!("AJ159 duplicate {n}"),
            Kind::Mouse,
            Observation::Online(Level::new(n as u8, false), Power::Unknown),
        );
    }
    if extras > 0 {
        insert(
            "Keyboard".into(),
            Kind::Keyboard,
            Observation::Online(None, Power::Unknown),
        );
        insert(
            "Gamepad".into(),
            Kind::Gamepad,
            Observation::Online(Level::new(0, false), Power::Charging),
        );
    }
    if desktop {
        let id = String::from("G435 Bluetooth");
        app.observe(
            Identity {
                id: id.clone(),
                kind: Kind::Headphones,
                name: "G435 Bluetooth Gaming Headset".into(),
                transport: Transport::Bluetooth,
            },
            Observation::Online(None, Power::Unknown),
            Duration::ZERO,
        );
        let _ = app.command(Command::Taskbar {
            id: id.clone(),
            value: false,
        });
        let _ = app.command(Command::Alerts { id, value: false });
    }
    app
}

fn main() -> io::Result<()> {
    let start = Duration::from_secs(1_797_890_580);
    let mode = std::env::args().nth(1);
    let receiver = Identity {
        id: "usb:fixture".into(),
        name: "Logitech G435".into(),
        kind: Kind::Headphones,
        transport: Transport::Radio,
    };
    let mut app = match mode.as_deref() {
        Some("receiver") => {
            let mut app = App::live(Settings::default(), start);
            app.observe(receiver.clone(), Observation::Unconfirmed, Duration::ZERO);
            app.set_probe(&receiver.id, Some(Probe::Available));
            app
        }
        Some("desktop") => fixture(start, 0, true),
        Some(n) => fixture(
            start,
            n.parse::<usize>().unwrap_or_default().min(100),
            false,
        ),
        None => App::demo(start),
    };
    let mut responses = [
        Measurement::Voltage(3732),
        Measurement::Offline,
        Measurement::UnconfirmedRestore,
    ]
    .into_iter();
    for line in io::stdin().lock().lines() {
        let input: Request = serde_json::from_str(&line?)?;
        app.advance(Duration::from_millis(input.advance));
        if let Some(command) = input.command {
            match app.command(command) {
                Ok(Effect::None | Effect::Scan) => {}
                Err(error) => app.report("Command failed", error),
                Ok(Effect::Save { .. }) if mode.is_some() => {}
                Ok(Effect::Notify(notice)) if mode.is_some() => {
                    app.report(&notice.title, notice.message)
                }
                Ok(Effect::Refresh(id))
                    if id == receiver.id && mode.as_deref() == Some("receiver") =>
                {
                    let result = responses
                        .next()
                        .ok_or_else(|| io::Error::other("Extra measurement"))?;
                    let availability = if result == Measurement::UnconfirmedRestore {
                        Probe::Blocked
                    } else {
                        Probe::Available
                    };
                    app.set_probe(&id, Some(availability));
                    app.observe(receiver.clone(), result.observation(), Duration::ZERO);
                }
                Ok(Effect::Refresh(id)) if mode.is_some() => {
                    app.set_probe(&id, Some(Probe::Available))
                }
                Ok(_) => return Err(io::Error::other("Unexpected demo side effect")),
            }
        }
        println!("{}", serde_json::to_string(&app.snapshot(Duration::ZERO))?);
    }
    Ok(())
}
