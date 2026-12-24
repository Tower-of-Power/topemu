// SPDX-License-Identifier: MPL-2.0
//! # CD-i sector format
//!
//! ## Overview
//!
//! Every sector of a CD-i track is a Mode 2 sector of 2352 bytes: sync,
//! header, an 8-byte subheader, and a data field whose shape depends on the
//! form bit of the subheader. Official \[1] II.4.1, II.4.4, II.4.5.
//!
//! This module names the layout and decodes the subheader. Reading sectors
//! from an image, descrambling, and checking or correcting them belong to
//! the disc reader (KERNEL-GAP 1 in the plan).
//!
//! ## Format map
//!
//! | Bytes | Form 1 | Form 2 |
//! |---|---|---|
//! | 0–11 | sync: `00`, ten `FF`, `00` | same |
//! | 12–15 | header: minutes, seconds, sectors (BCD), mode = 2 | same |
//! | 16–19 | subheader: file, channel, submode, coding information | same |
//! | 20–23 | the same four bytes again | same |
//! | 24–2071 | user data, 2048 bytes | data, 2324 bytes (24–2347) |
//! | 2072–2075 | error detection code | (data) |
//! | 2076–2351 | error correction code, 276 bytes | 2348–2351 reserved |
//!
//! Submode byte (\[1] II.4.5.3):
//!
//! | Bit | Name | Meaning |
//! |---|---|---|
//! | 7 | end of file | last sector of a file |
//! | 6 | real time | must be handled without breaking real-time play |
//! | 5 | form | 0 Form 1, 1 Form 2 |
//! | 4 | trigger | raises an interrupt to synchronise the application |
//! | 3 | data | program-related data |
//! | 2 | audio | audio sector |
//! | 1 | video | video sector |
//! | 0 | end of record | last sector of a logical record |
//!
//! ## Behaviour and quirks
//!
//! 1. **One class per sector.** At most one of data, audio and video is
//!    set. None set means an empty or a message sector; an empty sector has
//!    channel 0 and coding information 0. Official \[1] II.4.5.3, II.4.9.
//! 2. **Form by class.** Data requires Form 1 and audio requires Form 2.
//!    Video with Form 1 and the real-time bit is reserved. Official \[1]
//!    II.4.5.3.
//! 3. **Two copies.** The four subheader bytes are written twice for
//!    integrity. The text does not say which copy a player uses when they
//!    differ ([U-4696]); [`Subheader::copies`] returns both.
//! 4. **Error detection.** In Form 1 a 32-bit code covers bytes 16–2071,
//!    with generator (x¹⁶ + x¹⁵ + x² + 1)(x¹⁶ + x² + x + 1), which expands
//!    to [`EDC_POLYNOMIAL`]. In Form 2 the last four bytes are reserved:
//!    they hold the same code or zero. Official \[1] II.4.7.2, II.4.8.2.
//!    The bytes the Form 2 code covers are not stated in the text read.
//! 5. **File numbers.** All sectors of a file carry its number. File 0 is
//!    only read consecutively; files 1–255 may be interleaved. Official \[1]
//!    III.4.4.2.
//! 6. **Channels.** Numbers 0–31, and 0–15 for audio; the rest is reserved.
//!    A 32-bit register selects the channels to deliver. A second, 16-bit
//!    register sends an audio channel to the audio processor instead of to
//!    memory. Official \[1] appendix II.1.2. What a player does with a
//!    reserved number is a matter of the disc interface (`top-cdic`).
//! 7. **Coding information.** Audio: in `top-xa-adpcm`. Video: see
//!    [`VideoCoding`]. Data: reserved. Official \[1] V.6.3.1, VI.4.2.
//!
//! ## Known unknowns
//!
//! - [U-4695]: bridge and ready-disc layouts.
//! - [U-4696]: which subheader copy is used when the two differ.
//!
//! ## References
//!
//! - \[1] *CD-i Full Functional Specification* (Green Book), chapter II,
//!   §4, appendix II.1, and the sections named above.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap2>,
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/app2>
//!
//! [U-4695]: ../../../docs/unknowns/U-4695-cdi-disc-label-and-ranges.md
//! [U-4696]: ../../../docs/unknowns/U-4696-cdi-subheader-copies.md

/// Bytes of one sector and of its parts.
pub const SECTOR_BYTES: usize = 2352;
pub const SYNC_BYTES: usize = 12;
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
pub const FORM2_RESERVED_OFFSET: usize = 2348;

/// The mode byte of every CD-i sector.
pub const MODE: u8 = 2;

/// Generator of the error detection code without its x³² term:
/// x³¹ + x¹⁶ + x¹⁵ + x⁴ + x³ + x + 1 (quirk 4).
pub const EDC_POLYNOMIAL: u32 = 0x8001_801b;

/// What a sector carries (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    /// None of the three class bits: an empty or a message sector.
    EmptyOrMessage,
    Data,
    Audio,
    Video,
}

/// The submode byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Submode(pub u8);

impl Submode {
    pub const END_OF_FILE: u8 = 0x80;
    pub const REAL_TIME: u8 = 0x40;
    pub const FORM: u8 = 0x20;
    pub const TRIGGER: u8 = 0x10;
    pub const DATA: u8 = 0x08;
    pub const AUDIO: u8 = 0x04;
    pub const VIDEO: u8 = 0x02;
    pub const END_OF_RECORD: u8 = 0x01;

    /// True when every bit of `bits` is set.
    #[must_use]
    pub const fn has(self, bits: u8) -> bool {
        self.0 & bits == bits
    }

    /// The class of the sector. `None` when more than one class bit is set,
    /// which the specification forbids (quirk 1).
    #[must_use]
    pub const fn class(self) -> Option<Class> {
        match self.0 & (Self::DATA | Self::AUDIO | Self::VIDEO) {
            0 => Some(Class::EmptyOrMessage),
            Self::DATA => Some(Class::Data),
            Self::AUDIO => Some(Class::Audio),
            Self::VIDEO => Some(Class::Video),
            _ => None,
        }
    }

    /// True for a Form 2 sector.
    #[must_use]
    pub const fn form2(self) -> bool {
        self.has(Self::FORM)
    }

    /// Bytes of the data field for the sector's form.
    #[must_use]
    pub const fn data_bytes(self) -> usize {
        if self.form2() {
            FORM2_DATA_BYTES
        } else {
            FORM1_DATA_BYTES
        }
    }

    /// True when the class and the form agree with quirks 1 and 2. The
    /// reserved video combination counts as conforming here.
    #[must_use]
    pub const fn conforms(self) -> bool {
        match self.class() {
            Some(Class::Data) => !self.form2(),
            Some(Class::Audio) => self.form2(),
            Some(Class::Video | Class::EmptyOrMessage) => true,
            None => false,
        }
    }
}

/// How the pixels of a video sector are coded (\[1] V.6.3.1, bits 3–0).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelCoding {
    Clut4,
    Clut7,
    Clut8,
    RunLength3,
    RunLength7,
    Dyuv,
    /// Low bytes of an RGB555 image.
    RgbLower,
    /// High bytes of an RGB555 image.
    RgbUpper,
    /// The luminance half steps of high-resolution DYUV.
    Qhy,
}

/// Resolution of a video sector's image (bits 5–4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    Normal,
    Double,
    High,
}

/// The coding information byte of a video sector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoCoding(pub u8);

impl VideoCoding {
    /// Bit 7: only the application knows the coding.
    pub const APPLICATION: u8 = 0x80;
    /// Bit 6: the sector holds the odd lines of an image split for error
    /// concealment.
    pub const ODD_LINES: u8 = 0x40;

    /// True when every bit of `bits` is set.
    #[must_use]
    pub const fn has(self, bits: u8) -> bool {
        self.0 & bits == bits
    }

    /// `None` for the reserved code.
    #[must_use]
    pub const fn resolution(self) -> Option<Resolution> {
        match (self.0 >> 4) & 3 {
            0 => Some(Resolution::Normal),
            1 => Some(Resolution::Double),
            3 => Some(Resolution::High),
            _ => None,
        }
    }

    /// `None` for the reserved codes. Without meaning when
    /// [`Self::APPLICATION`] is set.
    #[must_use]
    pub const fn pixels(self) -> Option<PixelCoding> {
        Some(match self.0 & 15 {
            0 => PixelCoding::Clut4,
            1 => PixelCoding::Clut7,
            2 => PixelCoding::Clut8,
            3 => PixelCoding::RunLength3,
            4 => PixelCoding::RunLength7,
            5 => PixelCoding::Dyuv,
            6 => PixelCoding::RgbLower,
            7 => PixelCoding::RgbUpper,
            8 => PixelCoding::Qhy,
            _ => return None,
        })
    }
}

/// One copy of the subheader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Subheader {
    pub file: u8,
    pub channel: u8,
    pub submode: Submode,
    pub coding: u8,
}

impl Subheader {
    /// Builds a subheader from its four bytes in disc order.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self {
            file: bytes[0],
            channel: bytes[1],
            submode: Submode(bytes[2]),
            coding: bytes[3],
        }
    }

    /// True when the channel number is one the sector's class may use
    /// (quirk 6).
    #[must_use]
    pub const fn channel_in_range(self) -> bool {
        match self.submode.class() {
            Some(Class::Audio) => self.channel < 16,
            Some(Class::EmptyOrMessage) => self.channel == 0,
            Some(_) => self.channel < 32,
            None => false,
        }
    }

    /// Both copies of the subheader of a descrambled sector (quirk 3).
    #[must_use]
    pub const fn copies(sector: &[u8; SECTOR_BYTES]) -> [Self; 2] {
        [
            Self::from_bytes([sector[16], sector[17], sector[18], sector[19]]),
            Self::from_bytes([sector[20], sector[21], sector[22], sector[23]]),
        ]
    }
}

/// The header of a sector: its address in BCD and the mode byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub minutes: u8,
    pub seconds: u8,
    pub sectors: u8,
    pub mode: u8,
}

impl Header {
    /// Reads the header of a descrambled sector.
    #[must_use]
    pub const fn of(sector: &[u8; SECTOR_BYTES]) -> Self {
        Self {
            minutes: sector[12],
            seconds: sector[13],
            sectors: sector[14],
            mode: sector[15],
        }
    }
}
