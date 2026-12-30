// SPDX-License-Identifier: MPL-2.0
//! Mode 2 sectors: formless, Form 1 and Form 2.
//!
//! ## Overview
//!
//! A Mode 2 sector has 2,336 bytes after its header and no error correction
//! of its own. CD-ROM XA and CD-i put an 8-byte subheader first and define
//! two forms on top: Form 1 with 2,048 data bytes, detection and correction,
//! and Form 2 with 2,324 data bytes and an optional detection code.
//!
//! A frame of Mode 2 data reaches a drive as raw bytes. Its
//! [`SectorKind`](crate::SectorKind) is `Mode1`, which in this crate means
//! "data" and not the mode byte; [`format`] reads the rest from the bytes.
//!
//! ## Format map
//!
//! | Bytes | Formless | Form 1 | Form 2 |
//! |---|---|---|---|
//! | 0–11 | sync | sync | sync |
//! | 12–15 | header: address in BCD, mode = 2 | same | same |
//! | 16–19 | data | file, channel, submode, coding | same as Form 1 |
//! | 20–23 | data | the same four bytes again | same as Form 1 |
//! | 24–2071 | data | user data | data |
//! | 2072–2075 | data | detection code over 16–2071 | data |
//! | 2076–2351 | data | correction code | data to 2347, then 2348–2351: detection code over 16–2347, or zero |
//!
//! ## Behaviour and quirks
//!
//! 1. **The form bit** is bit 5 of the submode byte: 0 Form 1, 1 Form 2.
//!    Official \[1] II.4.5.3.
//! 2. **Formless sectors have no mark.** The mode byte is 2 with or without
//!    a subheader. [`format`] takes two equal copies as a subheader. A
//!    formless sector whose first eight bytes repeat reads as one of the
//!    forms, and a damaged subheader reads as formless. A drive that knows
//!    every sector has a subheader (CD-i) picks a copy from [`subheaders`]
//!    and asks for its [`Subheader::form`]. Project policy.
//! 3. **Detection code.** The code of Mode 1 with other bounds. In a Form 1
//!    sector it is official (\[1] II.4.7.2). In a Form 2 sector the last four
//!    bytes are reserved, with the same code recommended and zero otherwise
//!    (official, \[1] II.4.8.2); its bounds are from \[2] (single source).
//! 4. **Correction skips the header.** The product code of Mode 1 covers
//!    bytes 12 on, and the four header bytes count as zero. Official \[1]
//!    II.4.7.3; \[2] agrees.
//! 5. **Repair.** [`correct_form1`] alternates P and Q passes until the
//!    detection code matches or a pass changes nothing. How many passes a
//!    given drive makes, and whether it corrects a real-time sector at all
//!    (\[1] II.4.6), is a matter of that drive.
//! 6. **Scrambling.** Bytes 12–2351 of a data sector are exclusive-ORed on
//!    the disc with a fixed sequence: a 15-bit register, preset to 1, with
//!    the polynomial x¹⁵ + x + 1, least significant bit first. Official \[1]
//!    II.4.2. An image normally holds data unscrambled. Data read as audio,
//!    such as that in the pause of a CD-i Ready disc, is still scrambled,
//!    and [`scramble`] converts both ways.
//! 7. **Data in an audio track.** A rip can also exchange the bytes of
//!    each sample. The sync pattern identifies the word order. The three
//!    bytes of the expected BCD address distinguish a plain sector from
//!    a scrambled one (the first mask byte is nonzero). This is an image
//!    interpretation rule, single source \[3]. The caller checks the mode
//!    and any label it needs.
//!
//! ## Known unknowns
//!
//! - Which copy of a differing subheader a drive uses: [U-4696] for CD-i.
//!
//! ## References
//!
//! - \[1] *CD-i Full Functional Specification* (Green Book), chapter II.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap2>
//! - \[2] psx-spx, "CDROM Sector Encoding" and "CDROM Scrambling".
//!   <https://psx-spx.consoledev.net/cdromformat/>
//! - \[3] MAME, `src/mame/philips/cdicdic.cpp:752-810` at
//!   `043dda967f580d5d926117ce2c0d01320e5379f`, reading data as audio.
//!
//! [U-4696]: ../../../docs/unknowns/U-4696-cdi-subheader-copies.md

use crate::cdrom;

/// Bytes of one raw sector and of its parts.
pub const SECTOR_BYTES: usize = 2352;
pub const SYNC_BYTES: usize = 12;
pub const FORMLESS_DATA_BYTES: usize = 2336;
pub const FORM1_DATA_BYTES: usize = 2048;
pub const FORM2_DATA_BYTES: usize = 2324;
pub const ECC_BYTES: usize = 276;

/// Offsets inside a sector.
pub const HEADER_OFFSET: usize = 12;
pub const SUBHEADER_OFFSET: usize = 16;
pub const SUBHEADER_COPY_OFFSET: usize = 20;
pub const DATA_OFFSET: usize = 24;
pub const FORM1_EDC_OFFSET: usize = 2072;
pub const FORM1_ECC_OFFSET: usize = 2076;
pub const FORM2_EDC_OFFSET: usize = 2348;

/// The mode byte of every sector this module describes.
pub const MODE: u8 = 2;

/// The form bit of the submode byte.
pub const SUBMODE_FORM2: u8 = 0x20;

/// The synchronization field.
pub const SYNC: [u8; SYNC_BYTES] = [
    0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
];

/// The header of a data sector: its address in BCD and the mode byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
    pub mode: u8,
}

impl Header {
    /// Reads the header of an unscrambled sector.
    #[must_use]
    pub const fn of(raw: &[u8; SECTOR_BYTES]) -> Self {
        Self {
            minutes: raw[12],
            seconds: raw[13],
            frames: raw[14],
            mode: raw[15],
        }
    }
}

/// One of the two forms with a subheader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Form {
    One,
    Two,
}

/// What the raw bytes of a data frame say about its format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorFormat {
    /// No synchronization field: audio, or data still scrambled as audio.
    NoSync,
    Mode1,
    /// Mode 2 whose two would-be subheader copies differ (quirk 2).
    Mode2Formless,
    Mode2Form1,
    Mode2Form2,
    /// Another mode byte, with its value. Mode 0 is an empty sector.
    Other(u8),
}

impl SectorFormat {
    /// Raw offset of the 2,048 bytes of user data. A format without exactly
    /// one such block has none.
    #[must_use]
    pub const fn user_data(self) -> Option<u16> {
        match self {
            Self::Mode1 => Some(16),
            Self::Mode2Form1 => Some(24),
            Self::NoSync | Self::Mode2Formless | Self::Mode2Form2 | Self::Other(_) => None,
        }
    }
}

/// One copy of the subheader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Subheader {
    pub file: u8,
    pub channel: u8,
    pub submode: u8,
    pub coding: u8,
}

impl Subheader {
    /// Builds a subheader from its four bytes in disc order.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self {
            file: bytes[0],
            channel: bytes[1],
            submode: bytes[2],
            coding: bytes[3],
        }
    }

    /// The four bytes in disc order.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 4] {
        [self.file, self.channel, self.submode, self.coding]
    }

    /// The form this copy names.
    #[must_use]
    pub const fn form(self) -> Form {
        if self.submode & SUBMODE_FORM2 == 0 {
            Form::One
        } else {
            Form::Two
        }
    }
}

/// Both copies of the subheader, in disc order.
#[must_use]
pub const fn subheaders(raw: &[u8; SECTOR_BYTES]) -> [Subheader; 2] {
    [
        Subheader::from_bytes([raw[16], raw[17], raw[18], raw[19]]),
        Subheader::from_bytes([raw[20], raw[21], raw[22], raw[23]]),
    ]
}

/// Classifies one unscrambled frame from its bytes (quirk 2).
#[must_use]
pub fn format(raw: &[u8; SECTOR_BYTES]) -> SectorFormat {
    if raw[..SYNC_BYTES] != SYNC {
        return SectorFormat::NoSync;
    }
    match raw[15] {
        1 => SectorFormat::Mode1,
        MODE => {
            let [first, second] = subheaders(raw);
            if first != second {
                SectorFormat::Mode2Formless
            } else if first.form() == Form::One {
                SectorFormat::Mode2Form1
            } else {
                SectorFormat::Mode2Form2
            }
        }
        mode => SectorFormat::Other(mode),
    }
}

/// The data field of a sector of this form, without subheader and codes.
#[must_use]
pub fn data(raw: &[u8; SECTOR_BYTES], form: Form) -> &[u8] {
    match form {
        Form::One => &raw[DATA_OFFSET..FORM1_EDC_OFFSET],
        Form::Two => &raw[DATA_OFFSET..FORM2_EDC_OFFSET],
    }
}

/// The 2,336 bytes after the header, which a formless sector uses whole.
#[must_use]
pub fn formless_data(raw: &[u8; SECTOR_BYTES]) -> &[u8] {
    &raw[SUBHEADER_OFFSET..]
}

/// Result of comparing the detection code with the sector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdcCheck {
    Match,
    Mismatch,
    /// A Form 2 sector that carries zero in place of the code. When the code
    /// of its bytes is itself zero, as for an empty sector, it is a match.
    NotRecorded,
}

fn stored_edc(raw: &[u8; SECTOR_BYTES], offset: usize) -> u32 {
    u32::from_le_bytes([
        raw[offset],
        raw[offset + 1],
        raw[offset + 2],
        raw[offset + 3],
    ])
}

const fn edc_offset(form: Form) -> usize {
    match form {
        Form::One => FORM1_EDC_OFFSET,
        Form::Two => FORM2_EDC_OFFSET,
    }
}

/// Checks the detection code of a sector of this form (quirk 3).
#[must_use]
pub fn check_edc(raw: &[u8; SECTOR_BYTES], form: Form) -> EdcCheck {
    let offset = edc_offset(form);
    let stored = stored_edc(raw, offset);
    if stored == cdrom::edc(&raw[SUBHEADER_OFFSET..offset]) {
        EdcCheck::Match
    } else if form == Form::Two && stored == 0 {
        EdcCheck::NotRecorded
    } else {
        EdcCheck::Mismatch
    }
}

/// Result of [`correct_form1`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Repair {
    /// The detection code matched at once. Nothing was changed.
    Intact,
    /// The detection code matches after correction.
    Corrected,
    /// The errors exceed the code. The sector is as it was.
    Failed,
}

/// Upper bound on P and Q rounds. Each useful round removes at least one
/// damaged code word, and real damage settles in a few.
const ROUNDS: usize = 16;

/// Checks a Form 1 sector and repairs it in place (quirks 4 and 5).
///
/// The header is outside the code and is never changed. After a repair the
/// bytes 16–2075 are good; parity bytes may still hold errors.
pub fn correct_form1(raw: &mut [u8; SECTOR_BYTES]) -> Repair {
    if check_edc(raw, Form::One) == EdcCheck::Match {
        return Repair::Intact;
    }
    let mut work = *raw;
    for _ in 0..ROUNDS {
        // A "correction" inside the header is a wrong one: it is known zero.
        work[HEADER_OFFSET..SUBHEADER_OFFSET].fill(0);
        let mut changed = cdrom::correct(&mut work, true, false);
        work[HEADER_OFFSET..SUBHEADER_OFFSET].fill(0);
        changed |= cdrom::correct(&mut work, false, true);
        if check_edc(&work, Form::One) == EdcCheck::Match {
            raw[SUBHEADER_OFFSET..].copy_from_slice(&work[SUBHEADER_OFFSET..]);
            return Repair::Corrected;
        }
        if !changed {
            break;
        }
    }
    Repair::Failed
}

const fn double(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 == 0 { 0 } else { 0x1d }
}

/// Multiplies by the inverse of 3 in GF(2⁸) with polynomial `$11D`: `$F4`.
fn third(x: u8) -> u8 {
    let (mut power, mut product) = (x, 0);
    for bit in 0..8 {
        if (0xf4 >> bit) & 1 != 0 {
            product ^= power;
        }
        power = double(power);
    }
    product
}

/// The two check symbols that make a code word sum to zero, plain and
/// weighted by descending powers of the primitive element.
fn check_symbols(word: impl Iterator<Item = u8>) -> [u8; 2] {
    let (mut sum, mut weighted) = (0, 0);
    for symbol in word {
        sum ^= symbol;
        weighted = double(weighted) ^ symbol;
    }
    let first = third(sum ^ double(double(weighted)));
    [first, sum ^ first]
}

/// Writes the detection and correction codes of a Form 1 sector. Header,
/// subheader and data must be in place; the header does not enter the codes.
pub fn seal_form1(raw: &mut [u8; SECTOR_BYTES]) {
    let code = cdrom::edc(&raw[SUBHEADER_OFFSET..FORM1_EDC_OFFSET]);
    raw[FORM1_EDC_OFFSET..FORM1_ECC_OFFSET].copy_from_slice(&code.to_le_bytes());
    let mut header = [0; 4];
    header.swap_with_slice(&mut raw[HEADER_OFFSET..SUBHEADER_OFFSET]);
    for lane in 0..2 {
        for column in 0..43 {
            let at = HEADER_OFFSET + lane + 2 * column;
            let [first, second] = check_symbols((0..24).map(|row| raw[at + 86 * row]));
            raw[at + 86 * 24] = first;
            raw[at + 86 * 25] = second;
        }
        for row in 0..26 {
            let word =
                (0..43).map(|i| raw[HEADER_OFFSET + lane + 2 * ((44 * i + 43 * row) % 1118)]);
            let [first, second] = check_symbols(word);
            raw[2248 + 2 * row + lane] = first;
            raw[2300 + 2 * row + lane] = second;
        }
    }
    raw[HEADER_OFFSET..SUBHEADER_OFFSET].copy_from_slice(&header);
}

/// Writes the optional detection code of a Form 2 sector.
pub fn seal_form2(raw: &mut [u8; SECTOR_BYTES]) {
    let code = cdrom::edc(&raw[SUBHEADER_OFFSET..FORM2_EDC_OFFSET]);
    raw[FORM2_EDC_OFFSET..].copy_from_slice(&code.to_le_bytes());
}

/// Scrambles or unscrambles bytes 12–2351 in place (quirk 6). Applying it
/// twice gives the sector back.
pub fn scramble(raw: &mut [u8; SECTOR_BYTES]) {
    let mut register = 1u16;
    for byte in &mut raw[SYNC_BYTES..] {
        let mut mask = 0;
        for bit in 0..8 {
            mask |= u8::from(register & 1 != 0) << bit;
            let feedback = (register ^ (register >> 1)) & 1;
            register = (register >> 1) | (feedback << 14);
        }
        *byte ^= mask;
    }
}

/// Recover a data sector stored as samples (quirk 7). The address is
/// absolute MSF in BCD. On a sync or address mismatch, leave the input
/// untouched and return false.
#[must_use]
pub fn recover_data(raw: &mut [u8; SECTOR_BYTES], address: [u8; 3]) -> bool {
    let mut sector = *raw;
    if !sector.starts_with(&SYNC) {
        for word in sector.chunks_exact_mut(2) {
            word.reverse();
        }
        if !sector.starts_with(&SYNC) {
            return false;
        }
    }
    if sector[12..15] != address {
        scramble(&mut sector);
        if sector[12..15] != address {
            return false;
        }
    }
    *raw = sector;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_data_starts_where_the_sector_format_puts_it() {
        let mut raw = [0; SECTOR_BYTES];
        let offset = |raw: &[u8; SECTOR_BYTES]| format(raw).user_data();
        raw[15] = 1;
        assert_eq!(offset(&raw), None);
        raw[..SYNC_BYTES].copy_from_slice(&SYNC);
        assert_eq!(offset(&raw), Some(16));
        raw[15] = MODE;
        assert_eq!(offset(&raw), Some(24));
        raw[18] = SUBMODE_FORM2;
        // The two copies differ, then agree.
        assert_eq!(offset(&raw), None);
        raw[22] = SUBMODE_FORM2;
        assert_eq!(offset(&raw), None);
        raw[15] = 0;
        assert_eq!(offset(&raw), None);
    }
}
