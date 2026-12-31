//! One-shot 046D:0ACB only. Audio and microphone pause during this operation.
//! Protocol: https://github.com/deddroid/logitech-g435-battery/blob/main/docs/PROTOCOL.md
use super::*;
use batteryshow_core::g435::{estimate, parse};
use std::{
    fs::File,
    io::{Read, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

struct Bridge {
    file: File,
    ack: mpsc::Receiver<u8>,
    seq: u8,
    restore: bool,
    entered: bool,
}

impl Bridge {
    fn send(&mut self, op: u8, body: &[u8]) -> io::Result<()> {
        let mut frame = [0u8; 515];
        frame[..3].copy_from_slice(&[6, op, 3]);
        if !body.is_empty() {
            frame[3] = body.len() as u8;
            frame[5..5 + body.len()].copy_from_slice(body);
        }
        if self.file.write(&frame)? != frame.len() {
            return Err(io::Error::other("short HID write"));
        }
        match self.ack.recv_timeout(Duration::from_millis(800)) {
            Ok(0x5a) => Ok(()),
            other => Err(io::Error::other(format!("bridge {op}: {other:?}"))),
        }
    }
    fn read(&self) -> io::Result<[u8; 64]> {
        let mut b = [0; 64];
        b[0] = 6;
        // SAFETY: self owns the handle and b has 64 writable bytes.
        if unsafe { HidD_GetFeature(self.file.as_raw_handle(), b.as_mut_ptr(), 64) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(b)
    }
    fn query(&mut self, cmd: u8) -> io::Result<u16> {
        self.seq += 1;
        let seq = self.seq;
        match cmd {
            0xe0 | 0xe3 => self.send(4, &[80, 65, 14, seq, 1, cmd])?,
            0x31 => self.send(4, &[80, 65, 6, seq, 1, 0, 49])?,
            _ => return Err(io::Error::other("unknown query")),
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            let b = self.read()?;
            if b[1] != 255 {
                if let Some(v) = parse(&b, cmd, seq) {
                    return Ok(v);
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        Err(io::Error::other(format!("no reply for {cmd:x}")))
    }
    fn set_route(&mut self, remote: bool) -> io::Result<()> {
        self.seq += 1;
        self.send(4, &[80, 65, 14, self.seq, 2, 225, remote as u8])?;
        if self.query(0xe0)? != remote as u16 {
            return Err(io::Error::other("route mismatch"));
        }
        Ok(())
    }
    fn measure(&mut self) -> io::Result<u16> {
        self.entered = true;
        self.send(1, &[])?;
        for _ in 0..8 {
            if self.read()?[1] == 255 {
                break;
            }
        }
        let link = self.query(0xe3)?;
        println!("connected={link}");
        if link != 1 {
            return Err(io::Error::other("headset offline"));
        }
        let mode = self.query(0xe0)?;
        println!("initial route={mode}");
        if mode == 0 {
            self.restore = true;
            self.set_route(true)?
        }
        let mv = self.query(0x31)?;
        if !(2500..=4600).contains(&mv) {
            return Err(io::Error::other(format!("invalid voltage {mv}")));
        }
        Ok(mv)
    }
    fn close(&mut self) -> io::Result<()> {
        let route = if self.restore {
            self.restore = false;
            self.set_route(false)
        } else {
            Ok(())
        };
        if self.entered {
            self.entered = false;
            self.send(8, &[])?;
        }
        route
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

// Child process protocol: only a handled measurement failure is safe to retry.
// An unconfirmed restore, panic or abnormal termination stops automatic polling.
pub(super) const MEASURE_FAILED: u8 = 1;
pub(super) enum Failure {
    Measurement(io::Error),
    Restore(io::Error),
}
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Measurement(error)
    }
}

pub(super) fn once() -> Result<(), Failure> {
    let paths: Vec<_> = paths()?
        .into_iter()
        .filter(|s| {
            s.to_ascii_lowercase().split('#').nth(1) == Some("vid_046d&pid_0acb&mi_03&col03")
        })
        .collect();
    let [path] = paths.as_slice() else {
        return Err(io::Error::other("expected exactly one G435").into());
    };
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut reader = File::open(path)?;
    let (tx, ack) = mpsc::channel();
    thread::spawn(move || {
        let mut b = [0; 8];
        while reader.read_exact(&mut b).is_ok() {
            if b[0] == 6 && tx.send(b[1]).is_err() {
                break;
            }
        }
    });
    let mut session = Bridge {
        file,
        ack,
        seq: 0,
        restore: false,
        entered: false,
    };
    let result = session.measure();
    let cleanup = session.close();
    println!("measurement={result:?} mV, cleanup={cleanup:?}");
    cleanup.map_err(Failure::Restore)?;
    result
        .map_err(Failure::Measurement)
        .map(|mv| println!("G435 ~{}% ({mv} mV), charging unknown", estimate(mv)))
}
