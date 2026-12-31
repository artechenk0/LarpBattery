use std::{ffi::c_void, fs::OpenOptions, io, os::windows::io::AsRawHandle};
type Handle = *mut c_void;

#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        size: *mut u32,
        guid: *const u8,
        id: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        guid: *const u8,
        id: *const u16,
        buf: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
}
#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(guid: *mut u8);
    fn HidD_GetPreparsedData(h: Handle, data: *mut Handle) -> u8;
    fn HidD_FreePreparsedData(data: Handle) -> u8;
    fn HidP_GetCaps(data: Handle, caps: *mut u16) -> i32;
    fn HidP_GetValueCaps(kind: i32, caps: *mut u32, count: *mut u16, data: Handle) -> i32;
    fn HidP_GetButtonCaps(kind: i32, caps: *mut u32, count: *mut u16, data: Handle) -> i32;
    fn HidD_GetProductString(h: Handle, buf: *mut u16, bytes: u32) -> u8;
    pub(super) fn HidD_GetFeature(h: Handle, buf: *mut u8, bytes: u32) -> u8;
    fn HidD_SetFeature(h: Handle, buf: *mut u8, bytes: u32) -> u8;
}

pub fn paths() -> io::Result<Vec<String>> {
    let mut guid = [0u32; 4];
    let g = guid.as_mut_ptr().cast();
    let mut n = 0;
    let id = std::ptr::null();
    // SAFETY: guid has GUID size/alignment. The list is allocated using the
    // returned UTF-16 element count and remains live through the second call.
    unsafe {
        HidD_GetHidGuid(g);
        if CM_Get_Device_Interface_List_SizeW(&mut n, g, id, 0) != 0 {
            return Err(io::Error::other("HID size"));
        }
        let mut buf = vec![0u16; n as usize];
        if CM_Get_Device_Interface_ListW(g, id, buf.as_mut_ptr(), n, 0) != 0 {
            return Err(io::Error::other("HID list changed, retry"));
        }
        Ok(buf
            .split(|v| *v == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect())
    }
}

// HIDP_VALUE_CAPS and HIDP_BUTTON_CAPS have the same 72-byte Windows layout
// for UsagePage, ReportID and the Range/NotRange union at offset 56.
fn describe_vendor(data: Handle) {
    for (kind, label) in [(0, "input"), (1, "output")] {
        for buttons in [false, true] {
            let mut rows = [[0u32; 18]; 32];
            let mut count = rows.len() as u16;
            let get = if buttons {
                HidP_GetButtonCaps
            } else {
                HidP_GetValueCaps
            };
            // SAFETY: data belongs to inspect until this call returns. rows
            // holds count aligned 72-byte HIDP structures of the requested kind.
            let status = unsafe { get(kind, rows.as_mut_ptr().cast(), &mut count, data) };
            if status != 0x110000 {
                continue;
            }
            for row in rows.iter().take(count as usize) {
                let id = (row[0] >> 16) & 255;
                let page = row[0] & 65535;
                let usage = row[14] & 65535;
                println!("  {label} report={id:02X} usage={page:04X}:{usage:04X}");
            }
        }
    }
}

/// Validate the exact product, usage and report length before enabling a request.
pub fn is_ajazz(path: &str, verbose: bool) -> io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = OpenOptions::new().access_mode(0).read(true).open(path)?;
    let h = file.as_raw_handle();
    let mut data = std::ptr::null_mut();
    let mut caps = [0u16; 32]; // HIDP_CAPS consists of 32 USHORT fields
    let mut name = [0u16; 126];
    // SAFETY: file owns h, caps and name have the documented sizes and
    // alignment, and the preparsed data is released once after the last use.
    unsafe {
        if HidD_GetPreparsedData(h, &mut data) == 0 {
            return Err(io::Error::last_os_error());
        }
        let status = HidP_GetCaps(data, caps.as_mut_ptr());
        if verbose
            && status == 0x110000
            && caps[1] == 0xffc3
            && path.to_ascii_lowercase().contains("#vid_046d&pid_0acb&")
        {
            describe_vendor(data);
        }
        HidD_FreePreparsedData(data);
        if status != 0x110000 {
            return Err(io::Error::other("HID caps"));
        }
        HidD_GetProductString(h, name.as_mut_ptr(), 252);
    }
    let product = String::from_utf16_lossy(&name)
        .trim_end_matches('\0')
        .to_owned();
    let [usage, page, input, output, feature, ..] = caps;
    if verbose {
        println!("{product} {page:04X}:{usage:04X} in={input} out={output} feature={feature}");
    }
    Ok(path.to_ascii_lowercase().contains("#vid_3151&pid_402d&")
        && product == "AJAZZ 2.4G 8K"
        && (page, usage, feature) == (0xffff, 2, 65))
}

/// The match is checked again here because a receiver may have been replaced.
pub fn ajazz_status(path: &str) -> io::Result<[u8; 65]> {
    if !is_ajazz(path, false)? {
        return Err(io::Error::other("Unexpected HID collection"));
    }
    let feature = 65u16;
    // AJ-series status heartbeat. Never send reports to audio devices.
    let device = OpenOptions::new().read(true).write(true).open(path)?;
    let h = device.as_raw_handle();
    let mut buf = [0; 65];
    buf[1] = 0xf7;
    // SAFETY: device owns h and buf has exactly feature writable bytes.
    if unsafe { HidD_SetFeature(h, buf.as_mut_ptr(), feature.into()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    buf.fill(0);
    buf[0] = 5;
    // SAFETY: device owns h and buf has exactly feature writable bytes.
    if unsafe { HidD_GetFeature(h, buf.as_mut_ptr(), feature.into()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(buf)
}

/// Use the physical PnP container across interface renumbering. Not all USB
/// receivers expose a stable serial, so a different port can still be a new ID.
pub(super) fn container_id(path: &str) -> Option<String> {
    use windows::{
        core::{GUID, PCWSTR},
        Win32::Devices::{DeviceAndDriverInstallation::*, Properties::*},
    };
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut instance = [0u16; 512];
    let mut len = size_of_val(&instance) as u32;
    let mut ty = DEVPROPTYPE::default();
    let mut node = 0u32;
    let mut id = GUID::zeroed();
    // SAFETY: configuration manager accepts byte sizes of the initialized
    // buffers. Check the string type, terminator and GUID size before use.
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut ty,
            Some(instance.as_mut_ptr().cast()),
            &mut len,
            0,
        ) != CR_SUCCESS
            || ty != DEVPROP_TYPE_STRING
            || len < 4
            || !len.is_multiple_of(2)
            || instance.get(len as usize / 2 - 1) != Some(&0)
            || CM_Locate_DevNodeW(
                &mut node,
                PCWSTR(instance.as_ptr()),
                CM_LOCATE_DEVNODE_NORMAL,
            ) != CR_SUCCESS
        {
            return None;
        }
        len = size_of::<GUID>() as u32;
        if CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut ty,
            Some((&mut id as *mut GUID).cast()),
            &mut len,
            0,
        ) != CR_SUCCESS
            || ty != DEVPROP_TYPE_GUID
            || len != 16
            || id == GUID::zeroed()
        {
            return None;
        }
    }
    Some(format!("{:032x}", id.to_u128()))
}
