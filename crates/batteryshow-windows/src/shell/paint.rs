//! GDI provides a grayscale mask only for the native Segoe UI labels.
//! The vector outlines are rasterized directly at the destination DPI.
use crate::layout::{px, Frame, FONT_SIZE, HEIGHT};
use crate::raster::tint;
use std::ptr::null_mut;
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, POINT, RECT, SIZE},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
    },
};

pub fn update(hwnd: HWND, frame: &Frame) -> bool {
    let scale = |v| px(v, frame.dpi);
    let size = SIZE {
        cx: frame.width,
        cy: scale(HEIGHT),
    };
    let bitmap = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: Area limits width to 32768 and height to 240. A 32-bit
    // top-down DIB contains exactly cx*cy aligned u32s. DeleteDC deselects
    // all owned GDI objects before we release them, including on failure.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return false;
        }
        let mut pixels = null_mut();
        let dib = CreateDIBSection(dc, &bitmap, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        let label = CreateFontW(
            -scale(FONT_SIZE),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            0,
            0,
            ANTIALIASED_QUALITY.into(),
            0,
            w!("Segoe UI"),
        );
        let success = !dib.is_null()
            && !pixels.is_null()
            && !label.is_null()
            && !SelectObject(dc, dib).is_null()
            && {
                let count = (size.cx * size.cy) as usize;
                pixels.cast::<u32>().write_bytes(0, count);
                draw_labels(dc, frame, label);
                GdiFlush();
                tint(
                    std::slice::from_raw_parts_mut(pixels.cast::<u32>(), count),
                    frame,
                );
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    hwnd,
                    null_mut(),
                    &POINT {
                        x: frame.x,
                        y: frame.y,
                    },
                    &size,
                    dc,
                    &POINT::default(),
                    0,
                    &blend,
                    ULW_ALPHA,
                ) != 0
            };
        DeleteDC(dc);
        for object in [label, dib] {
            if !object.is_null() {
                DeleteObject(object);
            }
        }
        success
    }
}

fn draw_labels(dc: HDC, frame: &Frame, font: HFONT) {
    // SAFETY: the font and DIB are owned by update until it destroys the DC.
    unsafe {
        SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0xffffff);
    }
    for slot in &frame.slots {
        let utf: Vec<_> = slot.label.encode_utf16().collect();
        let mut area = RECT {
            left: slot.label_left(frame.dpi),
            top: 0,
            right: slot.right,
            bottom: px(HEIGHT, frame.dpi),
        };
        // SAFETY: the UTF-16 slice has exactly the given length, and
        // DT_MODIFYSTRING is not set. Its memory lives across the call.
        unsafe {
            DrawTextW(
                dc,
                utf.as_ptr(),
                utf.len() as i32,
                &mut area,
                DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
            );
        }
    }
}
