// SPDX-License-Identifier: MPL-2.0
//! VDL word decoding. Header positions and command tags follow the merged
//! transfer-side spec in `crates/top-madam/src/lib.rs:214` (official).

/// A VDL DMA control word. MADAM owns pointer updates and persistence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VdlDmaControl(pub u32);

impl VdlDmaControl {
    /// Double the VRAM serial clock.
    pub const DOUBLE_CLOCK: u32 = 1 << 26;
    /// Capture external video via `SlipStream`.
    pub const CAPTURE: u32 = 1 << 22;
    /// Transfer bitmap data.
    pub const BITMAP: u32 = 1 << 21;
    /// Select command versus frame capture.
    pub const CAPTURE_COMMAND: u32 = 1 << 20;
    /// Advance framebuffer pointers by a row pair.
    pub const HIGH_VERTICAL: u32 = 1 << 19;
    /// Interpret word 3 as a displacement.
    pub const RELATIVE_LINK: u32 = 1 << 18;
    /// Advance the previous framebuffer pointer independently.
    pub const ADVANCE_PREVIOUS: u32 = 1 << 17;
    /// Load the current framebuffer pointer from word 1.
    pub const LOAD_CURRENT: u32 = 1 << 16;
    /// Load the previous framebuffer pointer from word 2.
    pub const LOAD_PREVIOUS: u32 = 1 << 15;

    /// Tests a control flag.
    #[must_use]
    pub const fn enabled(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    /// Row-pair stride in words. Reserved encodings return `None`.
    #[must_use]
    pub const fn modulo_words(self) -> Option<u16> {
        match (self.0 >> 23) & 7 {
            0 => Some(320),
            1 => Some(384),
            2 => Some(512),
            3 => Some(640),
            4 => Some(1024),
            _ => None,
        }
    }

    /// Number of command words after the four-word header.
    #[must_use]
    pub const fn command_count(self) -> usize {
        ((self.0 >> 9) & 0x3f) as usize
    }

    /// Raw persistence count. Zero holds until the next forced transfer
    /// under the baseline in U-1040.
    #[must_use]
    pub const fn persistence(self) -> u16 {
        let [lo, hi, ..] = (self.0 & 0x1ff).to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }
}

/// Mandatory words from a VDL entry, in transfer order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VdlHeader {
    /// DMA control word (length, modulo, persistence, and fetch flags).
    pub dma: VdlDmaControl,
    /// Current (upper input) framebuffer address, including the half selector.
    pub current: u32,
    /// Previous (lower input) framebuffer address, including the half selector.
    pub previous: u32,
    /// Next pointer or displacement in its original form.
    pub next: u32,
}

/// A decoded VDL command following the header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VdlCommand {
    /// One RGB palette index and the channels this word updates.
    Clut {
        index: u8,
        mask: u8,
        rgb: [u8; 3],
    },
    /// Control word routed to the digital encoder.
    Encoder(u16),
    /// VDLP display control payload.
    Display(u32),
    /// Background register (entry 32).
    Background([u8; 3]),
    NoOp,
    /// Reserved command tag or encoder payload.
    Reserved,
}

/// Malformed line input to the standalone VDLP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VdlpError {
    /// A line boundary was requested before the current line finished.
    LineInProgress,
    /// The line's source width cannot fit in a native scanline.
    InvalidWidth,
    /// The header or its advertised commands are incomplete or have extra words.
    EntryLength,
}

impl VdlHeader {
    /// Parses one complete entry and borrows its command words.
    ///
    /// # Errors
    /// Returns `EntryLength` if the header is missing or the command count
    /// differs from the number of supplied words.
    pub fn parse(words: &[u32]) -> Result<(Self, &[u32]), VdlpError> {
        let [dma, current, previous, next, commands @ ..] = words else {
            return Err(VdlpError::EntryLength);
        };
        let dma = VdlDmaControl(*dma);
        if commands.len() != dma.command_count() {
            return Err(VdlpError::EntryLength);
        }
        Ok((
            Self {
                dma,
                current: *current,
                previous: *previous,
                next: *next,
            },
            commands,
        ))
    }
}

impl VdlCommand {
    /// Decodes a word using its hardware tag and channel selector.
    #[must_use]
    pub const fn decode(word: u32) -> Self {
        let [tag, r, g, b] = word.to_be_bytes();
        let rgb = [r, g, b];
        match tag {
            0x00..=0x7f => Self::Clut {
                index: tag & 31,
                mask: match tag >> 5 {
                    0 => 0b111,
                    1 => 0b100,
                    2 => 0b010,
                    _ => 0b001,
                },
                rgb,
            },
            0x80 if word & 0x00ff_fc00 == 0 => Self::Encoder(u16::from_be_bytes([g, b])),
            0xc0..=0xdf => Self::Display(word & 0x1fff_ffff),
            0xe0 => Self::Background(rgb),
            0xe1 => Self::NoOp,
            _ => Self::Reserved,
        }
    }
}
