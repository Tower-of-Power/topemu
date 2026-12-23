// SPDX-License-Identifier: MPL-2.0
//! Matrix 64 MiB GBA Video Pak mapper.
//!
//! ## Used in
//!
//! Oversized Matrix-style GBA Video images. mGBA identifies this mapper when
//! the original image exceeds 32 MiB and byte `ACh` of the ROM header is ASCII
//! M. This is a catalog/loader heuristic. NanoBoyAdvance rejects files larger
//! than 32 MiB, so mGBA supplies the mapper baseline. \[1]\[2]
//! TopEmu uses no heuristic: `top_cart::gba::catalog_record` lists the seven
//! 64 MiB GBA Video dumps (Shrek, Shrek 2, Shark Tale and their double pack)
//! by SHA-256, and only those boards get the mapper.
//!
//! ## Overview
//!
//! The mapper copies the addressed portion of the physical image into an
//! 8 KiB CPU-visible window in independently replaceable 512-byte pages.
//! The CPU still sees the usual wait-state aliases. The register file is
//! write-side only in the reference, with no transfer timer, busy signal or
//! IRQ. \[1]\[3]\[4]
//!
//! ## Register / port map
//!
//! | WS0 canonical address | Width | Write meaning |
//! |---|---|---|
//! | 08800100 | 32 | Command, 01h and 11h both apply the mapping |
//! | 08800104 | 32 | Physical source byte offset, bits 25:0 |
//! | 08800108 | 32 | Destination byte offset, bits 22:0, validated on apply |
//! | 0880010C | 32 | Transfer page count, each page is 200h bytes |
//!
//! ## Behaviour and quirks
//!
//! 1. **Register decode (single-source mGBA, \[3]\[4]).** Writes match
//!    ROM offset 00800100h–008001FFh. Word writes decode across all WS
//!    aliases. Halfword writes decode in WS0 only. Applying mask 3Ch to
//!    the low address repeats the decode every 40h bytes.
//!    Offsets 00h/04h/08h/0Ch in each block are the four registers.
//!    mGBA dispatches aligned halfword and word writes but has no byte
//!    write case. A halfword in the low lane updates the register with
//!    its previous high half retained. At offset +2 the same decode also
//!    routes the halfword to the low lane in mGBA. For size, the reference
//!    retains high bits of its stored byte length before rescaling by 512.
//!    Ordinary legal mappings have zero high halves. Read from the ROM
//!    aperture at these addresses, without reading the configuration latch.
//! 2. **Remap (single-source mGBA, \[3]).** Physical offsets are masked to
//!    03FFFFFFh. Destination is masked to 007FFFFFh, then required to be
//!    512-byte aligned and below 2000h on command. Zero page count leaves the
//!    previous size in place. The normal mapping length is 1–15 pages and
//!    the exclusive end must be at most 2000h. The reference rejects
//!    length 2000h itself (bit 13 fails its length mask). For a mapping of N
//!    pages, destination page i in that span reads source offset plus
//!    `i * 512`. The source is in byte units with no alignment requirement
//!    in the reference. Other destination pages keep their mapping. Changing
//!    parameters alone does not affect the window. An unsupported command
//!    changes no pages. Validate the entire source range against the input
//!    before applying a mapping so a truncated image cannot partially update
//!    the window (loader policy, U-2664).
//! 3. **Reset (single-source mGBA, \[1]\[3]\[4]).** Bytes 0000h–0FFFh
//!    read physical 0000h–0FFFh. Bytes 1000h–1FFFh read physical
//!    0200h–11FFh. The final parameter latches are physical 0200h,
//!    destination 1000h and length 1000h (8 pages). mGBA allocates a zeroed
//!    16 MiB visible ROM span. Treat 2000h through `FFFFFFh` as zero backing
//!    and use the cartridge address pattern past that span for this model.
//!
//! ## Independent test vectors
//!
//! 1. Give physical pages 0, 1, 8 and 9 distinct first bytes. After reset,
//!    window page 0 reads physical 0, page 8 reads physical 1, and page
//!    15 reads physical 8. WS1/WS2 aliases agree on those bytes.
//! 2. Stage source 02345000h, destination 1A00h and count 3. A read at
//!    08001A00h still uses its reset mapping until command 11h. After
//!    command use source offsets 02345000h, 02345200h and 02345400h
//!    at 08001A00h, 08001C00h and 08001E00h respectively. 08001800h
//!    keeps its previous backing. Command 01h applied to a different
//!    source performs the same operation.
//! 3. Stage a one-page remap with writes at 08800144h, 0A800148h and
//!    0C80014Ch (the latter two use WS1/WS2). Apply by halfword 01h at
//!    08800140h. A later zero size write leaves that one-page length in
//!    force. For a command with destination 1F00h or with destination
//!    1E00h plus two pages, all previously visible bytes stay intact.
//!
//! ## Implementation
//!
//! [`VideoPakState`] holds the four latches and the source offset of each of
//! the sixteen window pages. The image never changes, so a page table stands in
//! for a copy of the window. [`super::Cartridge`] owns it on boards whose
//! catalog record names this mapper, and `gba::state` saves it as the optional
//! `GBAX` chunk. A word write acts once, at its second bus beat, at the address
//! latched for its first. Byte writes are ignored. A halfword write keeps the
//! high half of the register it touches. A rejected command leaves every page
//! unchanged. Every cartridge write already stops the board's prefetch, so no
//! opcode buffered before a remap survives it.
//!
//! ## Known unknowns
//!
//! - U-2664 — Electrical register write lanes and aliases, hardware latency
//!   and behavior outside the 8 KiB mapped window, malformed sizes and reads
//!   across the physical image end. Use the mGBA model for verified valid
//!   operations and reject incomplete mappings.
//!
//! ## References
//!
//! 1. [mGBA], `src/gba/gba.c:297–304,425–450`.
//! 2. [NanoBoyAdvance], `src/platform/core/src/loader/rom.cc:19–21,48–52`.
//! 3. [mGBA], `src/gba/cart/matrix.c:14–98,100–134`.
//! 4. [mGBA], `src/gba/memory.c:425–435,811–817,851–858,930–945,986–1000`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_state::Pod;

/// Largest image the mapper addresses.
pub const IMAGE_MAX: usize = 64 << 20;
const PAGE: u32 = 0x200;
const PAGES: usize = 16;
const WINDOW: u32 = 0x2000;
/// ROM offsets from the window up to here read as zero.
const BACKED_SPAN: u32 = 0x0100_0000;
const REGISTERS: core::ops::Range<u32> = 0x0080_0100..0x0080_0200;
const SOURCE_MASK: u32 = 0x03ff_ffff;
const DESTINATION_MASK: u32 = 0x007f_ffff;
/// Bits a legal transfer length in bytes may have set: 1 to 15 pages.
const LENGTH_MASK: u32 = 0x1e00;

/// Payload of one register write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RegisterWrite {
    Word(u32),
    /// Replaces the low half and keeps the high half.
    Half(u16),
}

impl RegisterWrite {
    fn merge(self, old: u32) -> u32 {
        match self {
            Self::Word(value) => value,
            Self::Half(value) => (old & 0xffff_0000) | u32::from(value),
        }
    }
}

/// Mapper latches and window mapping, the `GBAX` record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct VideoPakState {
    #[id(1)]
    command: u32,
    #[id(2)]
    source: u32,
    #[id(3)]
    destination: u32,
    /// Transfer length in bytes.
    #[id(4)]
    length: u32,
    /// Physical byte offset behind each 512-byte window page.
    #[id(5)]
    pages: [u32; PAGES],
}

impl Default for VideoPakState {
    fn default() -> Self {
        Self::cold()
    }
}

impl VideoPakState {
    /// The mapping at power-on and after a console reset.
    #[must_use]
    pub fn cold() -> Self {
        let mut pages = [0; PAGES];
        for (page, source) in (0_u32..).zip(&mut pages) {
            *source = if page < 8 {
                page * PAGE
            } else {
                PAGE + (page - 8) * PAGE
            };
        }
        Self {
            command: 0,
            source: 0x200,
            destination: 0x1000,
            length: 0x1000,
            pages,
        }
    }

    /// Whether the record is one the registers can latch.
    #[must_use]
    pub fn valid(&self) -> bool {
        let last = SOURCE_MASK + 1 - PAGE;
        self.source <= SOURCE_MASK
            && self.destination <= DESTINATION_MASK
            && self.pages.iter().all(|&source| source <= last)
    }

    /// One write at `offset` in the ROM window. Offsets outside the register
    /// block are ignored.
    pub(super) fn write(&mut self, image_len: usize, offset: u32, write: RegisterWrite) {
        if !REGISTERS.contains(&offset) {
            return;
        }
        match offset & 0x3c {
            0x0 => {
                self.command = write.merge(self.command);
                if matches!(self.command, 0x01 | 0x11) {
                    self.apply(image_len);
                }
            }
            0x4 => self.source = write.merge(self.source) & SOURCE_MASK,
            0x8 => self.destination = write.merge(self.destination) & DESTINATION_MASK,
            0xc => {
                let pages = write.merge(self.length);
                if pages != 0 {
                    self.length = pages.wrapping_mul(PAGE);
                }
            }
            _ => {}
        }
    }

    fn apply(&mut self, image_len: usize) {
        let (source, destination, length) = (self.source, self.destination, self.length);
        if destination % PAGE != 0
            || destination >= WINDOW
            || length == 0
            || length & !LENGTH_MASK != 0
            || destination + length > WINDOW
            || u64::from(source) + u64::from(length) > image_len as u64
        {
            return;
        }
        let first = (destination / PAGE) as usize;
        let count = (length / PAGE) as usize;
        for (index, page) in (0_u32..).zip(self.pages.iter_mut().skip(first).take(count)) {
            *page = source + index * PAGE;
        }
    }

    /// The halfword at an even `offset` in the ROM window.
    pub(super) fn read(&self, image: &[u8], offset: u32) -> u16 {
        let [a, b, ..] = (offset >> 1).to_le_bytes();
        let pattern = [a, b];
        if offset >= WINDOW {
            return if offset < BACKED_SPAN {
                0
            } else {
                u16::from_le_bytes(pattern)
            };
        }
        let at = (self.pages[(offset / PAGE) as usize] + offset % PAGE) as usize;
        u16::from_le_bytes([
            image.get(at).copied().unwrap_or(pattern[0]),
            image.get(at + 1).copied().unwrap_or(pattern[1]),
        ])
    }
}
