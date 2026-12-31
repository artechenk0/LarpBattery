use windows::{
    core::Result as WinResult,
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::Com::*,
    },
};

use std::io;

#[derive(Clone, Copy, PartialEq)]
pub enum Audio {
    Idle,
    Recording,
    Playing,
    Ambiguous,
    Unavailable,
}

impl Audio {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Recording => "microphone active",
            Self::Playing => "playback active",
            Self::Ambiguous => "missing or ambiguous G435 endpoint",
            Self::Unavailable => "audio state unavailable",
        }
    }
}

pub struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);
impl Apartment {
    pub fn init() -> io::Result<Self> {
        // SAFETY: initialize COM on this thread before any endpoint access.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(io::Error::other)?;
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balanced with successful initialization on this thread.
        unsafe { CoUninitialize() }
    }
}

// Inspect session metadata and endpoint levels only. Never open a capture stream.
pub fn activity(_apt: &Apartment) -> WinResult<Audio> {
    // SAFETY: the caller holds the apartment on this thread. COM interfaces
    // own their references and are dropped before the apartment is released.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        for (flow, busy) in [(eCapture, Audio::Recording), (eRender, Audio::Playing)] {
            let list = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            let mut found = 0;
            for i in 0..list.GetCount()? {
                let device = list.Item(i)?;
                let name = device
                    .OpenPropertyStore(STGM_READ)?
                    .GetValue(&PKEY_Device_FriendlyName)?
                    .to_string();
                if !name.contains("G435 Wireless Gaming Headset") {
                    continue;
                }
                found += 1;
                let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
                let sessions = manager.GetSessionEnumerator()?;
                for j in 0..sessions.GetCount()? {
                    if sessions.GetSession(j)?.GetState()? == AudioSessionStateActive {
                        return Ok(busy);
                    }
                }
                let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None)?;
                if meter.GetPeakValue()? != 0.0 {
                    return Ok(busy);
                }
            }
            if found != 1 {
                return Ok(Audio::Ambiguous);
            }
        }
    }
    Ok(Audio::Idle)
}
