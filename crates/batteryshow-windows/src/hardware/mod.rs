//! Native sources shared by the standalone application and diagnostic probe.
pub mod audio;
mod bluetooth;
pub mod g435;
pub mod hid;
mod usb;
pub use usb::child;

use crate::sources::{Event, Measurement, Request, Update};
use std::{
    io,
    sync::{mpsc, Arc},
    thread,
};

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

enum Message {
    Request(Request),
    Headset(String, Measurement),
    Mouse(String, io::Result<[u8; 65]>),
    Changed,
}

pub struct Source {
    sender: mpsc::Sender<Message>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Source {
    fn launch(
        name: &str,
        run: impl FnOnce(mpsc::Sender<Message>, mpsc::Receiver<Message>) + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, rx) = mpsc::channel();
        let tx = sender.clone();
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || run(tx, rx))?;
        Ok(Self {
            sender,
            thread: Some(thread),
        })
    }

    pub fn usb(emit: Emit) -> io::Result<Self> {
        Self::launch("USB receivers", move |tx, rx| usb::run(emit, tx, rx))
    }

    pub fn bluetooth(emit: Emit) -> io::Result<Self> {
        Self::launch("Bluetooth", move |tx, rx| bluetooth::run(emit, tx, rx))
    }

    pub fn request(&self, request: Request) -> bool {
        self.sender.send(Message::Request(request)).is_ok()
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.request(Request::Stop);
        if let Some(worker) = self.thread.take() {
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}
