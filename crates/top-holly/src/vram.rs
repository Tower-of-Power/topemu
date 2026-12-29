// SPDX-License-Identifier: MPL-2.0
//! # Texture memory: the two address paths
//!
//! ## Overview
//!
//! On Dreamcast (and Atomiswave) the 8 MiB of texture memory are two banks of
//! 4 MiB with a 32-bit bus each ([`VramGeometry::DREAMCAST`]). On NAOMI and
//! each CLX2 of NAOMI 2 the 16 MiB of texture memory form two 8 MiB pages of
//! two 4 MiB banks ([`VramGeometry::NAOMI`], U-5841). The processor reaches
//! the same cells in two ways. The 64-bit path puts the banks side by side:
//! consecutive words alternate between them. The 32-bit path puts them one
//! after the other inside each 8 MiB page, keeping bit 23 as the page selector
//! on 16 MiB. (Dreamcast: official \[1] §2.4, confidence high; NAOMI 16 MiB:
//! single-source \[3], U-5841)
//!
//! The owner keeps the memory, as one block of `geometry.bytes()` bytes in
//! the order of the 64-bit path. Textures use that path, so they are
//! contiguous in the block. Frame buffers and display lists use the 32-bit
//! path. The default functions assume [`VramGeometry::DREAMCAST`] ([`SIZE`]);
//! the `*_with` functions accept an explicit [`VramGeometry`].
//!
//! ## Register map
//!
//! None. Address windows in SH-4 area 1:
//!
//! | Address | Path |
//! |---|---|
//! | `04000000–047FFFFF` (`04000000–04FFFFFF` on NAOMI) | [`Path::Wide`], 64 bits |
//! | `05000000–057FFFFF` (`05000000–05FFFFFF` on NAOMI) | [`Path::Narrow`], 32 bits |
//!
//! ## Behaviour and quirks
//!
//! 1. Bytes and halfwords keep their place inside their 32-bit word on both
//!    paths. (follows from the bank layout, confidence high)
//! 2. The processor cannot write single bytes. (community \[2], confidence
//!    medium) [`write`] and [`write_with`] drop such a write. What the
//!    hardware does with it is U-5230.
//! 3. Offsets wrap at `geometry.bytes()` ([`SIZE`] for Dreamcast,
//!    [`NAOMI_SIZE`] for NAOMI). The address decode with its mirrors belongs
//!    to the board.
//!
//! ## Known unknowns
//!
//! - U-5230 for byte writes. Access times and the arbitration between the
//!   processor, the display and the renderer are not modelled.
//! - U-5841 for bit 22 / bit 23 bank and page selection in the 16 MiB narrow
//!   view.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, §2.4 "Texture memory".
//! 2. Marcus Comstedt, *Dreamcast Programming*, "`PowerVR`".
//!    <https://mc.pp.se/dc/pvr.html>
//! 3. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (citing MAME
//!    `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and Flycast
//!    `core/hw/pvr/pvr_mem.h:21–34`).

pub use top_pvr2_format::texture::{BANK_SIZE, NAOMI_SIZE, PAGE_SIZE, SIZE, VramGeometry};
use top_state::MemBlock;

/// How an access reaches the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// 64-bit path: the banks interleave word by word.
    Wide,
    /// 32-bit path: bank 0, then bank 1 within each 8 MiB page.
    Narrow,
}

impl Path {
    /// Place in the Dreamcast 8 MiB memory block of the cell at `offset` on
    /// this path.
    #[must_use]
    pub const fn place(self, offset: u32) -> usize {
        self.place_with(offset, VramGeometry::DREAMCAST)
    }

    /// Place in the memory block of the cell at `offset` on this path for
    /// `geometry` (U-5841).
    #[must_use]
    pub const fn place_with(self, offset: u32, geometry: VramGeometry) -> usize {
        match self {
            Self::Wide => geometry.place_wide(offset),
            Self::Narrow => geometry.place_narrow(offset),
        }
    }
}

/// Reads `N` consecutive bytes from `offset` on, using Dreamcast 8 MiB
/// geometry. `offset` is aligned to `N`, which is a power of two.
///
/// # Panics
///
/// When `memory` is shorter than [`SIZE`].
#[must_use]
pub fn read<const N: usize>(memory: &[u8], path: Path, offset: u32) -> [u8; N] {
    read_with(memory, path, offset, VramGeometry::DREAMCAST)
}

/// Reads `N` consecutive bytes from `offset` on for `geometry`. `offset` is
/// aligned to `N`, which is a power of two.
///
/// # Panics
///
/// When `memory` is shorter than `geometry.bytes()`.
#[must_use]
pub fn read_with<const N: usize>(
    memory: &[u8],
    path: Path,
    offset: u32,
    geometry: VramGeometry,
) -> [u8; N] {
    debug_assert!(memory.len() >= geometry.bytes_usize());
    let mut out = [0; N];
    let mut at = offset;
    // A piece of at most one word is contiguous on both paths.
    for piece in out.chunks_mut(4) {
        let place = path.place_with(at, geometry);
        piece.copy_from_slice(&memory[place..place + piece.len()]);
        at = at.wrapping_add(4);
    }
    out
}

/// The memory that the chip writes to: plain bytes, or a block that keeps
/// track of its changes for saved states.
pub trait TextureMemory {
    fn bytes(&self) -> &[u8];
    /// Stores `data` from byte `at` of the memory on.
    ///
    /// # Panics
    ///
    /// When the memory ends before the data.
    fn store(&mut self, at: usize, data: &[u8]);
}

impl TextureMemory for [u8] {
    fn bytes(&self) -> &[u8] {
        self
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self[at..at + data.len()].copy_from_slice(data);
    }
}

impl TextureMemory for MemBlock {
    fn bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        assert!(self.write(at, data), "the texture memory is too short");
    }
}

/// Writes consecutive bytes from `offset` on using Dreamcast 8 MiB geometry;
/// `offset` is aligned to their number, a power of two. A single byte is
/// dropped (quirk 2).
///
/// # Panics
///
/// When `memory` is shorter than [`SIZE`].
pub fn write<M: TextureMemory + ?Sized>(memory: &mut M, path: Path, offset: u32, bytes: &[u8]) {
    write_with(memory, path, offset, bytes, VramGeometry::DREAMCAST);
}

/// Writes consecutive bytes from `offset` on for `geometry`; `offset` is
/// aligned to their number, a power of two. A single byte is dropped (quirk 2).
///
/// # Panics
///
/// When `memory` is shorter than `geometry.bytes()`.
pub fn write_with<M: TextureMemory + ?Sized>(
    memory: &mut M,
    path: Path,
    offset: u32,
    bytes: &[u8],
    geometry: VramGeometry,
) {
    debug_assert!(memory.bytes().len() >= geometry.bytes_usize());
    if bytes.len() < 2 {
        return;
    }
    let mut at = offset;
    for piece in bytes.chunks(4) {
        let place = path.place_with(at, geometry);
        memory.store(place, piece);
        at = at.wrapping_add(4);
    }
}
