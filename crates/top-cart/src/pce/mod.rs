// SPDX-License-Identifier: MPL-2.0
//! PC Engine / `TurboGrafx`-16 `HuCard` images: identity and card mapping as data.
//!
//! # Used in
//!
//! `HuCard` and boot-card loading for the PC Engine family, through
//! `top_content::pce`. Register decode, bank latches and card RAM live in
//! [`card`]. The `board.rs` header of `top_core::pce` is the hardware spec \[1].
//!
//! # Overview
//!
//! An image goes through a fixed order \[1]\[2]: strip the copier header,
//! normalize the wire bit order, apply patches, hash, then build the page map.
//! The last step is [`CardPlan`], a table from each physical page `00`–`7F` to
//! a source ROM page, a card RAM page or nothing. The image functions need the
//! `identify` feature. The plan types do not.
//!
//! # Register / port map
//!
//! ```text
//! Mapper        Pages 00-3F     Pages 40-7F                  Card state
//! Linear        ROM by size     ROM by size                  none
//! SF2           ROM 0-63        64-page window, 4-bit latch  latch
//! Populous      ROM by size     40-5F RAM, 60-7F ROM         32 KiB volatile
//! Tennokoe Bank ROM mirrored    40-47 SRAM, 48-7F open       8 KiB battery, gate
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Copier header.** 512 bytes are removed when the file is at least one
//!    8 KiB page plus 512 bytes and its length modulo 8192 is 512 \[1].
//! 2. **Bit order.** Some dumps store every byte with its bits reversed. The
//!    first rule that applies decides \[1]: an explicit user override, a
//!    known SHA-1 and length, then the reset vector. [`EncodingSource`]
//!    reports which. Region, title and file name never select it.
//! 3. **Known dumps.** The table holds the boot cards of the firmware pool
//!    \[1] in both bit orders. The reversed rows are the SHA-1 of the same
//!    bytes reversed.
//! 4. **Reset vector.** [`encoding_from_reset_vector`] reads offsets
//!    `1FFE`/`1FFF`, little endian. At reset the vector page is ROM page 0 and
//!    the CPU runs from logical page 7, so a vector is plausible in
//!    `E000`–`FFEF`, below the vector table \[1]\[3]. It decides only when
//!    exactly one bit order gives a plausible vector. When both or neither
//!    do, loading fails until the user chooses. In 30 sampled retail dumps
//!    (17 US, 13 Japanese, #519) CPU order was plausible in all 30 and
//!    reversed order in none.
//! 5. **Linear sizes.** 256, 384, 512 and 768 KiB cards have their own decode,
//!    and every other whole number of pages up to 1 MiB repeats \[1]. A board
//!    known to carry one 512 KiB ROM uses [`MapperChoice::LinearFlat512`].
//! 6. **Mapper selection.** The 2560 KiB length identifies SF2. Populous is
//!    identified by the SHA-1 of its 512 KiB headerless CPU-order image,
//!    `4912ccc31bdd45ef9483ea345bbe4c4ff2d70779`, taken before patching so a
//!    patched copy keeps its RAM. Tennokoe Bank needs an explicit choice
//!    (U-1652).
//!
//! # Known unknowns
//!
//! - U-1645: Populous RAM size and aliases.
//! - U-1646: SF2 selector strobe aliases.
//! - U-1647: Tennokoe Bank gate and alias decode.
//! - U-1652: identifying Tennokoe Bank cards from a dump.
//!
//! # References
//!
//! 1. `crates/top-core/src/pce/board.rs`, items 3, 5–9, 14 and 16.
//! 2. `docs/adr/0033-pc-engine-family.md`, section 1.
//! 3. `crates/top-huc6280/src/lib.rs`, reset and MMU.

#[cfg(feature = "identify")]
mod image;

#[cfg(feature = "identify")]
pub use image::{
    Digests, EncodingSource, GAMES_EXPRESS_BLUE, GAMES_EXPRESS_GREEN, KNOWN_DUMPS, KnownDump,
    Options, PrepareError, Prepared, encoding_from_reset_vector, known_dump, prepare, reverse_bits,
    strip_copier_header,
};

// The console side of the slot is in other crates, so the live cards are public.
#[allow(
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::new_without_default
)]
pub mod card;

/// One physical page, and the unit of every `HuCard` image.
pub const PAGE_LEN: usize = 0x2000;
/// Copier header length.
pub const COPIER_HEADER_LEN: usize = 512;
/// Physical pages `00`–`7F`, the card slot's share of the bus.
pub const SLOT_PAGES: usize = 128;
/// Largest linearly mapped image.
pub const MAX_LINEAR_LEN: usize = SLOT_PAGES * PAGE_LEN;
/// Street Fighter II′ image length: five 512 KiB chunks.
pub const SF2_LEN: usize = 5 * 0x8_0000;
/// Populous card RAM.
pub const POPULOUS_RAM_LEN: usize = 0x8000;
/// Tennokoe Bank battery SRAM.
pub const TENNOKOE_SRAM_LEN: usize = 0x2000;

/// Console region a card was sold for. It is metadata: it sets no bit order,
/// and the console's region strap stays a separate choice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Japan,
    Us,
}

/// Wire bit order of a stored image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Encoding {
    /// Bytes as the CPU reads them.
    CpuOrder,
    /// Every byte mirrored: D0 and D7, D1 and D6, D2 and D5, D3 and D4.
    BitReversed,
}

/// The mapper a caller asks for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MapperChoice {
    /// Known image, then length.
    #[default]
    Auto,
    Linear,
    /// A linear board known to carry one 512 KiB ROM.
    LinearFlat512,
    Sf2,
    Populous,
    TennokoeBank,
}

/// The mapper fitted to a card.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mapper {
    #[default]
    Linear,
    LinearFlat512,
    Sf2,
    Populous,
    TennokoeBank,
}

impl From<Mapper> for MapperChoice {
    fn from(mapper: Mapper) -> Self {
        match mapper {
            Mapper::Linear => Self::Linear,
            Mapper::LinearFlat512 => Self::LinearFlat512,
            Mapper::Sf2 => Self::Sf2,
            Mapper::Populous => Self::Populous,
            Mapper::TennokoeBank => Self::TennokoeBank,
        }
    }
}

/// What one physical page reaches at reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTarget {
    /// Source ROM page, in 8 KiB units.
    Rom(u16),
    /// Card RAM page, in 8 KiB units.
    Ram(u8),
    Open,
}

/// Why an image cannot be mapped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    Empty,
    /// The headerless length is not a whole number of 8 KiB pages.
    PartialPage,
    /// The length does not fit the mapper.
    Size(Mapper),
}

impl core::fmt::Display for PlanError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => out.write_str("The HuCard image is empty."),
            Self::PartialPage => out.write_str("The HuCard image has an incomplete 8 KiB page."),
            Self::Size(Mapper::Sf2) => {
                out.write_str("A Street Fighter II′ card must be exactly 2560 KiB.")
            }
            Self::Size(Mapper::TennokoeBank) => {
                out.write_str("A Tennokoe Bank image must be at most 512 KiB.")
            }
            Self::Size(Mapper::LinearFlat512) => {
                out.write_str("A flat HuCard image must be exactly 512 KiB.")
            }
            Self::Size(_) => out.write_str("The HuCard image is larger than 1 MiB."),
        }
    }
}

impl core::error::Error for PlanError {}

/// Source page, among 320, behind window page `page` (`40`–`7F`) for the raw
/// four-bit SF2 latch.
#[must_use]
pub const fn sf2_source_page(page: u8, latch: u8) -> u16 {
    let window = (page & 0x3f) as u16;
    (64 * (1 + (latch & 0x0f) as u16) + window) % 320
}

/// Source page of a linear card with `pages` 8 KiB pages (1 to 128).
const fn linear_source_page(page: u16, pages: u16, flat: bool) -> u16 {
    let high = page >= 64;
    match pages {
        48 if high => 32 + page % 16,
        48 => page % 32,
        64 if !flat && high => 32 + page % 32,
        96 if high => 64 + page % 32,
        _ => page % pages,
    }
}

/// How a card answers physical pages `00`–`7F`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardPlan {
    pub mapper: Mapper,
    /// Reset-time targets. SF2 shows latch 0.
    pub pages: [PageTarget; SLOT_PAGES],
}

impl CardPlan {
    /// Plan a card of `len` normalized bytes.
    ///
    /// # Errors
    /// Rejects empty images, partial pages and lengths the mapper cannot hold.
    pub fn new(len: usize, choice: MapperChoice) -> Result<Self, PlanError> {
        if len == 0 {
            return Err(PlanError::Empty);
        }
        if len % PAGE_LEN != 0 {
            return Err(PlanError::PartialPage);
        }
        let mapper = match choice {
            MapperChoice::Auto if len == SF2_LEN => Mapper::Sf2,
            MapperChoice::Auto | MapperChoice::Linear => Mapper::Linear,
            MapperChoice::LinearFlat512 => Mapper::LinearFlat512,
            MapperChoice::Sf2 => Mapper::Sf2,
            MapperChoice::Populous => Mapper::Populous,
            MapperChoice::TennokoeBank => Mapper::TennokoeBank,
        };
        let fits = match mapper {
            Mapper::Linear | Mapper::Populous => len <= MAX_LINEAR_LEN,
            Mapper::LinearFlat512 => len == 0x8_0000,
            Mapper::Sf2 => len == SF2_LEN,
            Mapper::TennokoeBank => len <= 0x8_0000,
        };
        let rom_pages = u16::try_from(len / PAGE_LEN).map_err(|_| PlanError::Size(mapper))?;
        if !fits {
            return Err(PlanError::Size(mapper));
        }
        let mut pages = [PageTarget::Open; SLOT_PAGES];
        for (page, target) in (0u8..).zip(pages.iter_mut()) {
            let wide = u16::from(page);
            *target = match mapper {
                Mapper::LinearFlat512 => PageTarget::Rom(linear_source_page(wide, rom_pages, true)),
                Mapper::Sf2 if page < 0x40 => PageTarget::Rom(wide),
                Mapper::Sf2 => PageTarget::Rom(sf2_source_page(page, 0)),
                Mapper::Populous if (0x40..0x60).contains(&page) => PageTarget::Ram(page % 4),
                Mapper::Linear | Mapper::Populous => {
                    PageTarget::Rom(linear_source_page(wide, rom_pages, false))
                }
                Mapper::TennokoeBank if page < 0x40 => PageTarget::Rom(wide % rom_pages),
                Mapper::TennokoeBank if page < 0x48 => PageTarget::Ram(0),
                Mapper::TennokoeBank => PageTarget::Open,
            };
        }
        Ok(Self { mapper, pages })
    }

    /// Bytes of card RAM the board must provide.
    #[must_use]
    pub const fn ram_len(&self) -> usize {
        match self.mapper {
            Mapper::Populous => POPULOUS_RAM_LEN,
            Mapper::TennokoeBank => TENNOKOE_SRAM_LEN,
            Mapper::Linear | Mapper::LinearFlat512 | Mapper::Sf2 => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(plan: &CardPlan, page: usize) -> u16 {
        match plan.pages[page] {
            PageTarget::Rom(source) => source,
            other => panic!("page {page:#x} is {other:?}"),
        }
    }

    fn linear(kib: usize) -> CardPlan {
        CardPlan::new(kib * 1024, MapperChoice::Auto).unwrap()
    }

    fn check(plan: &CardPlan, expected: &[(usize, u16)]) {
        for &(page, source) in expected {
            assert_eq!(rom(plan, page), source, "page {page:#x}");
        }
    }

    #[test]
    fn linear_sizes_follow_the_board_table() {
        check(
            &linear(256),
            &[(0x00, 0), (0x1f, 31), (0x20, 0), (0x40, 0), (0x7f, 31)],
        );
        check(
            &linear(384),
            &[
                (0x1f, 31),
                (0x20, 0),
                (0x3f, 31),
                (0x40, 32),
                (0x50, 32),
                (0x7f, 47),
            ],
        );
        check(
            &linear(512),
            &[(0x20, 32), (0x3f, 63), (0x40, 32), (0x60, 32), (0x7f, 63)],
        );
        check(
            &linear(768),
            &[(0x3f, 63), (0x40, 64), (0x5f, 95), (0x60, 64), (0x7f, 95)],
        );
        check(&linear(8), &[(0x00, 0), (0x7f, 0)]);
        check(&linear(40), &[(0x04, 4), (0x05, 0), (0x7f, 2)]);
        check(&linear(1024), &[(0x00, 0), (0x7f, 127)]);
    }

    #[test]
    fn flat_512_mirrors_the_whole_rom() {
        let plan = CardPlan::new(0x8_0000, MapperChoice::LinearFlat512).unwrap();
        check(&plan, &[(0x3f, 63), (0x40, 0), (0x7f, 63)]);
        assert_eq!(
            CardPlan::new(0x6_0000, MapperChoice::LinearFlat512),
            Err(PlanError::Size(Mapper::LinearFlat512))
        );
    }

    #[test]
    fn sf2_fixed_half_and_window() {
        let plan = linear(2560);
        assert_eq!((plan.mapper, plan.ram_len()), (Mapper::Sf2, 0));
        check(&plan, &[(0x00, 0), (0x3f, 63), (0x40, 64), (0x7f, 127)]);
        for (latch, first) in [(0, 64), (1, 128), (3, 256), (4, 0), (5, 64), (15, 64)] {
            assert_eq!(sf2_source_page(0x40, latch), first, "latch {latch}");
        }
        assert_eq!(sf2_source_page(0x7f, 3), 319);
        assert_eq!(
            CardPlan::new(0x8_0000, MapperChoice::Sf2),
            Err(PlanError::Size(Mapper::Sf2))
        );
    }

    #[test]
    fn populous_ram_overlays_the_window_every_four_pages() {
        let plan = CardPlan::new(0x8_0000, MapperChoice::Populous).unwrap();
        assert_eq!(plan.ram_len(), 0x8000);
        for (page, bank) in [(0x40, 0), (0x41, 1), (0x44, 0), (0x5f, 3)] {
            assert_eq!(plan.pages[page], PageTarget::Ram(bank), "page {page:#x}");
        }
        check(&plan, &[(0x3f, 63), (0x60, 32)]);
    }

    #[test]
    fn tennokoe_bank_mirrors_rom_and_sram() {
        let plan = CardPlan::new(0x8000, MapperChoice::TennokoeBank).unwrap();
        assert_eq!(plan.ram_len(), 0x2000);
        check(&plan, &[(0x00, 0), (0x04, 0), (0x3f, 3)]);
        for page in 0x40..0x48 {
            assert_eq!(plan.pages[page], PageTarget::Ram(0));
        }
        for page in [0x48, 0x60, 0x7f] {
            assert_eq!(plan.pages[page], PageTarget::Open);
        }
    }

    #[test]
    fn unusable_lengths_are_rejected() {
        let auto = MapperChoice::Auto;
        assert_eq!(CardPlan::new(0, auto), Err(PlanError::Empty));
        assert_eq!(CardPlan::new(0x2001, auto), Err(PlanError::PartialPage));
        assert_eq!(
            CardPlan::new(MAX_LINEAR_LEN + PAGE_LEN, auto),
            Err(PlanError::Size(Mapper::Linear))
        );
    }
}
