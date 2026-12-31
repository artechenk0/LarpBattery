//! Small, round-ended, single-colour outlines in device-independent units.
//! Evaluate coverage at the requested size, without resizing a bitmap or
//! relying on symbol-font hinting. x and y are relative to the icon centre.
use batteryshow_core::devices::Kind;

const STROKE: f32 = 1.2;

fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> bool {
    let dx = (x.abs() - (w * 0.5 - radius)).max(0.0);
    let dy = (y.abs() - (h * 0.5 - radius)).max(0.0);
    dx * dx + dy * dy <= radius * radius
}

fn outline(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    rounded(x, y, w, h, r) && !rounded(x, y, w - STROKE * 2.0, h - STROKE * 2.0, r - STROKE)
}

pub fn size(kind: Kind) -> (i32, i32) {
    match kind {
        Kind::Mouse => (10, 14),
        Kind::Headphones => (14, 14),
        Kind::Keyboard => (16, 11),
        Kind::Gamepad => (16, 12),
    }
}

pub fn ink(kind: Kind, x: f32, y: f32) -> bool {
    match kind {
        Kind::Mouse => outline(x, y, 10.0, 14.0, 5.0) || rounded(x, y + 3.0, 1.3, 3.4, 0.65),
        Kind::Headphones => {
            let x = x.abs();
            // The headband and both earpieces share the same outside edge.
            let r2 = x * x + y.min(0.0).powi(2);
            (y <= 3.0 && ((7.0 - STROKE).powi(2)..=49.0).contains(&r2))
                || outline(x - 4.65, y - 3.75, 4.7, 6.5, 1.65)
        }
        Kind::Keyboard => {
            let key = x.abs() % 2.5;
            outline(x, y, 16.0, 11.0, 2.3)
                || (x.abs() < 5.6
                    && key.min(2.5 - key) <= 0.59
                    && ((y + 2.3).abs() <= 0.56 || y.abs() <= 0.56))
                || rounded(x, y - 2.3, 6.8, 1.1, 0.55)
        }
        Kind::Gamepad => {
            // Union the body with two outward-sloping handles before stroking.
            let body = |inset: f32| {
                let xx = x.abs();
                let dx = xx - 4.55;
                let dy = y - 0.15;
                rounded(
                    xx,
                    y + 1.25,
                    13.8 - 2.0 * inset,
                    8.7 - 2.0 * inset,
                    3.9 - inset,
                ) || rounded(
                    dx * 0.96 - dy * 0.28,
                    dx * 0.28 + dy * 0.96,
                    4.9 - 2.0 * inset,
                    11.0 - 2.0 * inset,
                    2.45 - inset,
                )
            };
            (body(0.0) && !body(STROKE))
                || rounded(x + 3.6, y + 1.4, 3.65, 1.1, 0.55)
                || rounded(x + 3.6, y + 1.4, 1.1, 3.65, 0.55)
                || rounded(x - 2.5, y + 0.65, 1.55, 1.55, 0.775)
                || rounded(x - 4.4, y + 2.3, 1.55, 1.55, 0.775)
        }
    }
}

/// A filled lightning bolt, centred in a 6 x 9 DIP box.
pub fn bolt(x: f32, y: f32) -> bool {
    let (x, y) = if y > 0.0 { (-x, -y) } else { (x, y) };
    (y >= -4.5 && x >= -2.95 - y * 0.90 && x <= 0.05 - y * 0.26)
        || (y >= -0.65 && x >= -0.6 && x <= 2.95 + y * 0.85)
}
