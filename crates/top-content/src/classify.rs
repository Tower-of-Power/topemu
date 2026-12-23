// SPDX-License-Identifier: MPL-2.0
//! Container signatures. Use `disc::identify_disc` after import for family evidence.

use std::path::Path;

/// A disc container recognised from its own bytes or, for a cue sheet, its text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscClass {
    /// A cue sheet.
    Cue,
    /// A Mode 1 image, a disc with a `SEGADISCSYSTEM` header, or a cooked `.iso` candidate.
    Image,
    /// A RIFF WAVE file.
    Wave,
    /// A FLAC file.
    Flac,
    /// An MPEG audio file, including one with an ID3 tag.
    Mp3,
    /// An Ogg stream.
    Ogg,
    /// A CHD compressed hunk image.
    Chd,
}

/// Capture pattern and version of an Ogg page.
const OGG_PAGE: &[u8] = b"OggS\0";

/// Classify a disc from a path and a content prefix.
///
/// Cartridge headers are not discs. This function does not read the file
/// itself and does not use the cartridge identifier.
#[must_use]
pub fn classify_disc(path: &Path, head: &[u8]) -> Option<DiscClass> {
    if head.starts_with(b"MComprHD") {
        return Some(DiscClass::Chd);
    }
    if head.starts_with(b"fLaC") {
        return Some(DiscClass::Flac);
    }
    if is_mp3(head) {
        return Some(DiscClass::Mp3);
    }
    if head.starts_with(OGG_PAGE) {
        return Some(DiscClass::Ogg);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        return Some(DiscClass::Wave);
    }
    if head.starts_with(b"SEGADISCSYSTEM") || head.get(0x10..0x1e) == Some(b"SEGADISCSYSTEM") {
        return Some(DiscClass::Image);
    }
    if is_mode1_sync(head) {
        return Some(DiscClass::Image);
    }
    if has_extension(path, "cue") || cue_text(head) {
        return Some(DiscClass::Cue);
    }
    has_extension(path, "iso").then_some(DiscClass::Image)
}

/// Recognized container signature for BINARY declaration-policy checks.
pub(crate) fn binary_conflict(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        return Some("WAVE");
    }
    if head.starts_with(b"fLaC") {
        return Some("FLAC");
    }
    if is_mp3(head) {
        return Some("MP3");
    }
    if head.starts_with(OGG_PAGE) {
        return Some("OGG");
    }
    None
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn cue_text(head: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(head) else {
        return false;
    };
    text.lines().any(|line| {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        trimmed
            .split_whitespace()
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("FILE"))
    })
}

fn is_mode1_sync(head: &[u8]) -> bool {
    let Some(prefix) = head.get(..16) else {
        return false;
    };
    prefix[0] == 0x00
        && prefix[1..11] == [0xff; 10]
        && prefix[11] == 0x00
        && matches!(prefix[15], 1 | 2)
}

fn is_mp3(head: &[u8]) -> bool {
    if head.starts_with(b"ID3") {
        return true;
    }
    let Some(size) = layer3_frame(head) else {
        return false;
    };
    head.get(size..)
        .is_some_and(|rest| layer3_frame(rest).is_some())
}

/// Frame size of one MPEG Layer III header.
fn layer3_frame(head: &[u8]) -> Option<usize> {
    let &[0xff, flags, format, mode] = head.first_chunk()? else {
        return None;
    };
    if flags & 0xe0 != 0xe0 || mode & 3 == 2 {
        return None;
    }
    let version = (flags >> 3) & 3;
    let layer = (flags >> 1) & 3;
    if layer != 1 {
        return None;
    }
    let divisor = match version {
        3 => 1u32,
        2 => 2,
        0 => 4,
        _ => return None,
    };
    let rates: [u32; 14] = if version == 3 {
        [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ]
    } else {
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
    };
    let index = usize::from(format >> 4).checked_sub(1)?;
    let bitrate = rates.get(index)? * 1000;
    let sample_rate = [44_100u32, 48_000, 32_000].get(usize::from((format >> 2) & 3))? / divisor;
    if sample_rate == 0 {
        return None;
    }
    let padding = u32::from((format >> 1) & 1);
    let scale = if version == 3 { 144 } else { 72 };
    usize::try_from(scale * bitrate / sample_rate + padding).ok()
}
