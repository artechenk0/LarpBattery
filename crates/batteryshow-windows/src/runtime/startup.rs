//! This is the only registry write. It belongs solely to Start with Windows.
use std::{
    io,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
};

pub fn apply(enabled: bool) -> io::Result<()> {
    let path = std::env::current_exe()?;
    let command: Vec<u16> = [34]
        .into_iter()
        .chain(path.as_os_str().encode_wide())
        .chain("\" --background".encode_utf16())
        .chain([0])
        .collect();
    if enabled && command.len() > 260 {
        return Err(io::Error::other(
            "The executable path exceeds the Windows startup command limit.",
        ));
    }
    let mut key = null_mut();
    let run = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    // SAFETY: fixed per-user subkey, write access only to values, a live
    // NUL-terminated UTF-16 buffer for REG_SZ and one close after successful open.
    unsafe {
        let open = if enabled {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                run,
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, run, 0, KEY_SET_VALUE, &mut key)
        };
        if !enabled && open == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(open as i32));
        }
        let result = if enabled {
            RegSetValueExW(
                key,
                w!("BatteryShow"),
                0,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, w!("BatteryShow"))
        };
        RegCloseKey(key);
        if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(result as i32))
        }
    }
}
