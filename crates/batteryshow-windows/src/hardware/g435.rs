//! One-shot 046D:0ACB only. Audio and microphone pause during this operation.
//! Protocol: https://github.com/deddroid/logitech-g435-battery/blob/main/docs/PROTOCOL.md
use super::hid::{paths, HidD_GetFeature};
use batteryshow_core::g435::{estimate, parse};
use std::{
    fs::File,
    io::{Read, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use std::{fs::OpenOptions, io, os::windows::io::AsRawHandle};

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
    fn measure(&mut self) -> io::Result<Option<u16>> {
        self.entered = true;
        self.send(1, &[])?;
        for _ in 0..8 {
            if self.read()?[1] == 255 {
                break;
            }
        }
        let link = self.query(0xe3)?;

        if link != 1 {
            return Ok(None);
        }
        let mode = self.query(0xe0)?;

        if mode == 0 {
            self.restore = true;
            self.set_route(true)?
        }
        let mv = self.query(0x31)?;
        if !(2500..=4600).contains(&mv) {
            return Err(io::Error::other(format!("invalid voltage {mv}")));
        }
        Ok(Some(mv))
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
pub const MEASURE_FAILED: u8 = 1;
pub enum Failure {
    Measurement(io::Error),
    Restore(io::Error),
}
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Measurement(error)
    }
}

pub fn matches(path: &str) -> bool {
    path.to_ascii_lowercase().split('#').nth(1) == Some("vid_046d&pid_0acb&mi_03&col03")
}

// An earlier reader may still be restoring the route after the UI exits.
// Share the guard with battery-probe so neither process interrupts the other.
struct Exclusive(windows_sys::Win32::Foundation::HANDLE);
impl Exclusive {
    fn acquire(path: &str) -> io::Result<Self> {
        use windows_sys::Win32::{
            Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
            System::Threading::CreateMutexW,
        };
        let key = path
            .split('#')
            .nth(2)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let name: Vec<_> = format!(r"Local\BatteryShow.G435.{key}")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: rely on the kernel object's lifetime, not mutex ownership.
        // The name is NUL terminated and GetLastError follows the call directly.
        let (handle, error) = unsafe {
            (
                CreateMutexW(std::ptr::null(), 0, name.as_ptr()),
                GetLastError(),
            )
        };
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let guard = Self(handle);
        if error == ERROR_ALREADY_EXISTS {
            return Err(io::Error::other("G435 exchange in progress"));
        }
        Ok(guard)
    }
}
impl Drop for Exclusive {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the handle returned by CreateMutexW.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

pub fn once() -> Result<(), Failure> {
    let paths: Vec<_> = paths()?.into_iter().filter(|s| matches(s)).collect();
    let [path] = paths.as_slice() else {
        return Err(io::Error::other("expected exactly one G435").into());
    };
    match read(path)? {
        Some(mv) => {
            println!("G435 ~{}% ({mv} mV), charging unknown", estimate(mv));
            Ok(())
        }
        None => Err(io::Error::other("headset offline").into()),
    }
}

/// Run once in a child process. The read thread is released at process exit.
/// Never open an arbitrary path passed from outside the enumerated collections.
pub fn read(target: &str) -> Result<Option<u16>, Failure> {
    let path = paths()?
        .into_iter()
        .find(|p| matches(p) && p.eq_ignore_ascii_case(target))
        .ok_or_else(|| io::Error::other("G435 receiver not found"))?;
    let _exclusive = Exclusive::acquire(&path)?;
    let file = OpenOptions::new().read(true).write(true).open(&path)?;
    let mut reader = File::open(&path)?;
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
    cleanup.map_err(Failure::Restore)?;
    result.map_err(Failure::Measurement)
}
