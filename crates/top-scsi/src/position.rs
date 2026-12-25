// SPDX-License-Identifier: MPL-2.0
//! Positions on a disc.

/// Frames between the start of the disc timeline and block address zero.
pub const LEAD_IN_FRAMES: u32 = 150;

/// Two BCD digits of a value below 100.
#[must_use]
pub fn bcd(value: u32) -> u8 {
    u8::try_from((value / 10) * 16 + value % 10).unwrap_or_default()
}

/// The value of two BCD digits.
#[must_use]
pub const fn unbcd(byte: u8) -> Option<u8> {
    let (hi, lo) = (byte >> 4, byte & 15);
    if hi < 10 && lo < 10 {
        Some(hi * 10 + lo)
    } else {
        None
    }
}

/// Frames of a valid BCD minute, second and frame.
#[must_use]
pub fn bcd_frames(bytes: [u8; 3]) -> Option<u32> {
    let [m, s, f] = bytes.map(unbcd);
    let (m, s, f) = (m?, s?, f?);
    (s < 60 && f < 75).then(|| frames([m, s, f]))
}

/// Frames of a binary minute, second and frame.
#[must_use]
pub fn frames([m, s, f]: [u8; 3]) -> u32 {
    (u32::from(m) * 60 + u32::from(s)) * 75 + u32::from(f)
}

/// Minute, second and frame.
#[must_use]
pub const fn msf(frame: u32) -> [u32; 3] {
    [frame / 4500, (frame / 75) % 60, frame % 75]
}

/// Minute, second and frame in BCD.
#[must_use]
pub fn bcd_msf(frame: u32) -> [u8; 3] {
    msf(frame).map(bcd)
}

/// The four-byte position field for a block address: the address itself, or
/// a zero and the binary minute, second and frame on the disc timeline.
#[must_use]
pub fn field(lba: u32, as_msf: bool) -> [u8; 4] {
    if as_msf {
        let [m, s, f] =
            msf(lba.wrapping_add(LEAD_IN_FRAMES)).map(|v| u8::try_from(v).unwrap_or_default());
        [0, m, s, f]
    } else {
        lba.to_be_bytes()
    }
}
