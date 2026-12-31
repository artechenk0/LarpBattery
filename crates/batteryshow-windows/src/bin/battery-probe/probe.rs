use batteryshow_core::ajazz::percent;
use batteryshow_windows::hardware::{
    g435,
    hid::{ajazz_status, is_ajazz, paths},
};
use std::io;
#[path = "smart.rs"]
mod smart;

fn inspect(path: &str, poll: bool) -> io::Result<bool> {
    if !is_ajazz(path, true)? || !poll {
        return Ok(false);
    }
    let buf = ajazz_status(path)?;
    println!(
        "status={:02X?} battery={} charging=unknown",
        &buf[..8],
        percent(&buf)
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "unknown".into())
    );
    Ok(true)
}

// Read only unsolicited vendor reports. Blocking readers end with this CLI process.
fn listen_g435() -> io::Result<()> {
    use std::{
        io::Read,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    let (tx, rx) = mpsc::channel();
    let mut opened = [false; 4];
    for path in paths()? {
        let lower = path.to_ascii_lowercase();
        let Some(id) = lower.split('#').nth(1) else {
            continue;
        };
        let (index, size) = match id {
            "vid_046d&pid_0acb&mi_03&col01" => (0, 5),
            "vid_046d&pid_0acb&mi_03&col02" => (1, 5),
            "vid_046d&pid_0acb&mi_03&col03" => (2, 8),
            "vid_046d&pid_0acb&mi_03&col04" => (3, 21),
            _ => continue,
        };
        let mut file = std::fs::File::open(&path)?;
        println!("Listening {id}");
        opened[index] = true;
        let sender = tx.clone();
        thread::spawn(move || {
            let mut buf = vec![0; size];
            loop {
                let result = file.read_exact(&mut buf).map(|_| buf.clone());
                let failed = result.is_err();
                if sender.send((index, result)).is_err() || failed {
                    break;
                }
            }
        });
    }
    if opened.contains(&false) {
        return Err(io::Error::other("Expected all four G435 collections"));
    }
    drop(tx);
    let start = Instant::now();
    let mut count = [0u64; 4];
    let seconds = std::env::args()
        .nth(2)
        .map(|s| {
            s.parse::<u64>()
                .ok()
                .filter(|v| (1..=86400).contains(v))
                .ok_or_else(|| io::Error::other("Expected 1..86400 seconds"))
        })
        .transpose()?
        .unwrap_or(120);
    while let Some(left) = Duration::from_secs(seconds).checked_sub(start.elapsed()) {
        match rx.recv_timeout(left) {
            Ok((i, frame)) => {
                let bytes = frame?;
                if count[i] < 100 {
                    println!("{:?} Col0{} {:02X?}", start.elapsed(), i + 1, bytes);
                }
                count[i] += 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(_) => return Err(io::Error::other("Readers disconnected")),
        }
    }
    println!("G435 reports Col01..04 in {seconds}s: {count:?}");
    Ok(())
}

pub(super) fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let result = match std::env::args().nth(1).as_deref() {
        Some("--g435-guarded") => smart::guarded(),
        Some("--g435-once") => g435::once(),
        _ => run().map_err(g435::Failure::from),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(g435::Failure::Measurement(err)) => {
            eprintln!("{err}");
            ExitCode::from(g435::MEASURE_FAILED)
        }
        Err(g435::Failure::Restore(err)) => {
            eprintln!("G435 restore failed: {err}");
            ExitCode::from(2)
        }
    }
}

fn run() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--g435-smart") => return smart::run(false, false),
        Some("--g435-smart-once") => return smart::run(false, true),
        Some("--g435-dry-run") => return smart::run(true, true),
        _ => (),
    }
    if std::env::args().nth(1).as_deref() == Some("--listen-g435") {
        return listen_g435();
    }
    let poll = std::env::args().nth(1).as_deref() == Some("--ajazz");
    let mut done = false;
    for path in paths()? {
        print!("{} ", path.split('#').nth(1).unwrap_or("HID"));
        match inspect(&path, poll && !done) {
            Ok(sent) => done |= sent,
            Err(e) => println!("unavailable: {e}"),
        }
    }
    if poll && !done {
        return Err(io::Error::other("No matching AJAZZ status response"));
    }
    Ok(())
}
