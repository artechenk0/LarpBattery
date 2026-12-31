//! Produce premultiplied BGRA for UpdateLayeredWindow. Slots keep a single
//! alpha unit for hit testing, gaps between them stay at zero.
mod icons;
use crate::layout::{icon_width, px, Frame, HEIGHT};
use batteryshow_core::devices::{Badge, Kind, Threshold};

fn premultiplied(rgb: u32, alpha: u32) -> u32 {
    let component = |shift: u32| (((rgb >> shift) & 255) * alpha + 127) / 255;
    alpha << 24 | component(16) << 16 | component(8) << 8 | component(0)
}

struct Icon {
    kind: Kind,
    badge: Badge,
    color: u32,
    scale: f32,
    centre: (f32, f32),
    marker: (f32, f32),
    unit: (f32, f32),
    light: bool,
}

impl Icon {
    fn new(kind: Kind, badge: Badge, color: u32, frame: &Frame) -> Self {
        let scale = frame.dpi as f32 / 96.0;
        let width = px(icon_width(kind), frame.dpi);
        let height = px(HEIGHT, frame.dpi);
        let (w, h) = icons::size(kind);
        let (sw, sh) = (px(w, frame.dpi), px(h, frame.dpi));
        // Align the outside edges to whole physical pixels, including 125%.
        let centre = |slot: i32, size: i32| ((slot - size) / 2) as f32 + size as f32 * 0.5;
        Self {
            kind,
            badge,
            color,
            scale,
            light: frame.light,
            centre: (centre(width, sw), centre(height, sh)),
            marker: (
                width as f32 - 1.65 * scale,
                height as f32 * 0.5 - 6.1 * scale,
            ),
            unit: (w as f32 / sw as f32, h as f32 / sh as f32),
        }
    }

    fn ink(&self, x: f32, y: f32) -> bool {
        icons::ink(
            self.kind,
            (x - self.centre.0) * self.unit.0,
            (y - self.centre.1) * self.unit.1,
        )
    }

    fn pixel(&self, x: usize, y: usize) -> u32 {
        // At high DPI the same detail is spread over more hardware pixels.
        let n = if self.scale > 2.0 { 4 } else { 8 };
        let mut coverage = 0u32;
        for i in 0..n {
            for j in 0..n {
                let xx = x as f32 + (i as f32 + 0.5) / n as f32;
                let yy = y as f32 + (j as f32 + 0.5) / n as f32;
                let mut filled = self.ink(xx, yy);
                if self.badge == Badge::Bolt {
                    let dx = (xx - self.marker.0) / self.scale;
                    let dy = (yy - self.marker.1) / self.scale;
                    if dx.abs() < 3.6 && dy.abs() < 5.0 {
                        filled = icons::bolt(dx, dy);
                    }
                }
                coverage += u32::from(filled);
            }
        }
        let alpha = (coverage * 255 + n * n / 2) / (n * n);
        if let Badge::Dot(band) = self.badge {
            let distance = (x as f32 + 0.5 - self.marker.0).hypot(y as f32 + 0.5 - self.marker.1);
            let edge = (3.55 * self.scale + 0.5 - distance).clamp(0.0, 1.0);
            if edge > 0.0 {
                let fill = match band {
                    Threshold::Low => 0xffb900,
                    Threshold::Critical => 0xff5353,
                };
                let outline = if self.light { 0xffffff } else { 0x202020 };
                let inside = (2.55 * self.scale + 0.5 - distance).clamp(0.0, 1.0);
                let a = (inside * 255.0).round() as u32;
                let total = ((edge * 255.0).round() as u32).max(1);
                return premultiplied(fill, a) + premultiplied(outline, total - a);
            }
        }
        premultiplied(self.color, alpha.max(1))
    }
}

pub fn tint(pixels: &mut [u32], frame: &Frame) {
    for slot in &frame.slots {
        let color = match &slot.device {
            Some(d) if d.disconnected => {
                if frame.light {
                    0x777777
                } else {
                    0x999999
                }
            }
            _ if frame.light => 0,
            _ => 0xffffff,
        };
        let icon = slot
            .device
            .as_ref()
            .map(|d| Icon::new(d.kind, d.badge, color, frame));
        let split = slot.label_left(frame.dpi) as usize;
        for (y, row) in pixels.chunks_exact_mut(frame.width as usize).enumerate() {
            if let Some(icon) = &icon {
                for (x, pixel) in row[slot.left as usize..split].iter_mut().enumerate() {
                    *pixel = icon.pixel(x, y);
                }
            }
            for pixel in &mut row[split..slot.right as usize] {
                // ANTIALIASED_QUALITY yields equal RGB coverage for white on black.
                *pixel = premultiplied(color, (*pixel & 255).max(1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{px, Area, HEIGHT};
    use batteryshow_core::devices::Kind;
    use batteryshow_windows::app::Indicator;

    #[test]
    fn badge_never_touches_digits_and_icon_uses_physical_pixel_coverage() {
        let devices = [Kind::Mouse, Kind::Keyboard, Kind::Headphones, Kind::Gamepad];
        for dpi in [96, 120, 144, 192] {
            for kind in devices {
                let area = Area {
                    dpi,
                    available: 500,
                    right: 500,
                    y: 0,
                };
                let render = |badge| {
                    let d = Indicator {
                        id: "fixture".into(),
                        name: "fixture".into(),
                        kind,
                        label: "~100".into(),
                        badge,
                        disconnected: false,
                        can_refresh: true,
                    };
                    let frame = area.fit(&[d], false).expect("one device");
                    let mut pixels = vec![0x77; (frame.width * px(HEIGHT, dpi)) as usize];
                    tint(&mut pixels, &frame);
                    let split = frame.slots[0].label_left(dpi) as usize;
                    let mut glyph = Vec::new();
                    for row in pixels.chunks_exact(frame.width as usize) {
                        assert!(row[split..].iter().all(|p| *p == 0x77777777));
                        glyph.extend_from_slice(&row[..split]);
                    }
                    (split, glyph)
                };
                let (stride, plain) = render(Badge::None);
                let rows = plain
                    .chunks_exact(stride)
                    .filter(|row| row.iter().any(|p| *p >> 24 > 1))
                    .count();
                let (_, height) = icons::size(kind);
                assert!(rows <= px(height, dpi) as usize);
                assert!(
                    plain.iter().any(|p| (32..=223).contains(&(p >> 24))),
                    "smooth edge"
                );
                assert!(plain.iter().any(|p| *p >> 24 >= 240), "opaque stroke");
                let (_, bolt) = render(Badge::Bolt);
                assert_ne!(bolt, plain);
                assert_ne!(
                    render(Badge::Dot(Threshold::Low)),
                    render(Badge::Dot(Threshold::Critical))
                );
            }
        }
    }

    #[test]
    fn actual_pixels_keep_gaps_clear_and_badges_out_of_the_label() {
        let mouse = Indicator {
            id: "1".into(),
            name: "test".into(),
            kind: Kind::Mouse,
            label: "10".into(),
            badge: Badge::Dot(Threshold::Critical),
            disconnected: false,
            can_refresh: true,
        };
        let grey = Indicator {
            badge: Badge::None,
            disconnected: true,
            ..mouse.clone()
        };
        for dpi in [96, 120, 144, 192, 384] {
            for light in [false, true] {
                let area = Area {
                    dpi,
                    available: 2000,
                    right: 2000,
                    y: 0,
                };
                let frame = area
                    .fit(&[mouse.clone(), grey.clone()], light)
                    .expect("two devices");
                let w = frame.width as usize;
                let mut pixels = vec![0; w * px(HEIGHT, dpi) as usize];
                let mid = px(15, dpi) as usize * w;
                let right = frame.slots[1].left as usize;
                let label = px(28, dpi) as usize;
                pixels[mid + label] = 0xff;
                pixels[mid + right + label] = 0xff;
                tint(&mut pixels, &frame);
                assert_eq!(
                    pixels[mid + label],
                    if light { 0xff000000 } else { 0xffffffff }
                );
                assert_eq!(
                    pixels[mid + right + label],
                    if light { 0xff777777 } else { 0xff999999 }
                );
                assert_eq!(
                    pixels[px(7, dpi) as usize * w + px(11, dpi) as usize],
                    0xffff5353
                );
                for (i, &pixel) in pixels.iter().enumerate() {
                    let x = (i % w) as i32;
                    assert_eq!(pixel >> 24 > 0, frame.hit(x).is_some());
                    for shift in [0, 8, 16] {
                        assert!((pixel >> shift) & 255 <= pixel >> 24);
                    }
                }
            }
        }
    }
}
