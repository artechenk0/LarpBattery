//! AJ159 Pro status reports from the 3151:402D receiver.

/// Only active reports carry a usable value. The other known flag may
/// mean either charging or disconnected, even if a cached level is present.
pub fn percent(frame: &[u8]) -> Option<u8> {
    match frame {
        [5, 0, 0, p @ 0..=100, 1, 0, 1, 2, ..] => Some(*p),
        _ => None,
    }
}

/// The shared flag does not confirm a live link.
pub fn charging_or_off(frame: &[u8]) -> bool {
    matches!(frame, [5, 0, 0, 0..=100, 1, 1, 1, 2, ..])
}

#[test]
fn validate_status() {
    assert!(charging_or_off(&[5, 0, 0, 84, 1, 1, 1, 2]));
    assert!(!charging_or_off(&[5, 0, 0, 84, 1, 0, 1, 2]));
    assert_eq!(percent(&[5, 0, 0, 84, 1, 0, 1, 2]), Some(84));
    assert_eq!(percent(&[5, 0, 0, 100, 1, 0, 1, 2]), Some(100));
    assert_eq!(percent(&[5, 0, 0, 0, 1, 1, 1, 2]), None);
    assert_eq!(percent(&[5, 0, 0, 100, 1, 1, 1, 2]), None);
    for bad in [
        [5, 0, 0, 0, 0, 0, 0, 0],
        [5, 1, 0, 84, 1, 0, 1, 2],
        [5, 0, 0, 101, 1, 0, 1, 2],
    ] {
        assert_eq!(percent(&bad), None)
    }
}

#[test]
fn active_zero_is_known_but_truncated_frames_are_not() {
    let report = [5, 0, 0, 0, 1, 0, 1, 2];
    assert_eq!(percent(&report), Some(0));
    for length in 0..report.len() {
        assert_eq!(percent(&report[..length]), None);
    }
}
