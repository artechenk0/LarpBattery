use batteryshow_core::g435::{Gate, INTERVAL, QUIET};
use batteryshow_windows::hardware::audio::{activity, Apartment, Audio};
use std::{
    io,
    os::windows::process::CommandExt,
    process::Command,
    thread,
    time::{Duration, Instant},
};

pub fn guarded() -> Result<(), super::g435::Failure> {
    let apt = Apartment::init()?;
    if activity(&apt).ok() != Some(Audio::Idle) {
        return Err(io::Error::other("audio became busy").into());
    }
    super::g435::once()
}

pub fn run(dry: bool, single: bool) -> io::Result<()> {
    let apt = Apartment::init()?;
    let start = Instant::now();
    let mut gate = Gate::default();
    let mut previous = None;
    let mut last = None;
    println!("G435: 15s idle required, 15min cooldown, dry run={dry}");
    loop {
        let status = activity(&apt).unwrap_or(Audio::Unavailable);
        let now = start.elapsed();
        if Some(status) != previous {
            println!("{}s: {}", now.as_secs(), status.label());
            previous = Some(status);
        }
        if gate.ready(now, status == Audio::Idle) {
            if dry {
                println!("Would measure now. No HID commands sent.");
                return Ok(());
            }
            // Separate process closes the one-shot HID reader and protects cleanup from Ctrl+C.
            let output = Command::new(std::env::current_exe()?)
                .arg("--g435-guarded")
                .creation_flags(0x200)
                .output()?;
            gate.attempted(start.elapsed());
            let report = String::from_utf8_lossy(&output.stdout);
            if output.status.success() {
                last = Some((
                    Instant::now(),
                    report.lines().last().unwrap_or_default().to_owned(),
                ));
            } else {
                eprintln!("{report}{}", String::from_utf8_lossy(&output.stderr));
                if output.status.code() != Some(super::g435::MEASURE_FAILED.into()) {
                    return Err(io::Error::other("G435 state uncertain; stopped"));
                }
            }
            if let Some((at, value)) = &last {
                println!(
                    "Last successful sample: {value}, {} seconds ago",
                    at.elapsed().as_secs()
                )
            }
            if single {
                return if output.status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other("Measurement skipped or failed"))
                };
            }
            thread::sleep(INTERVAL - QUIET);
            previous = None;
        }
        if single && now >= Duration::from_secs(30) {
            println!("Deferred. No HID commands sent.");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
}
