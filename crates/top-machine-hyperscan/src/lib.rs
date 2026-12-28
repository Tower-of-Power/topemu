// SPDX-License-Identifier: MPL-2.0
//! Mattel `HyperScan` K4386 standalone machine assembly (ADR-0083).
//!
//! # Used in
//!
//! North American K4386 console with Sunplus SPG290A system-on-chip (U7), parallel
//! program ROM (U1), optional internal ROM, 16 MiB SDRAM (U5/U6), and CD-ROM
//! drive \[1].
//!
//! # Overview
//!
//! This crate wires [`HyperScan`] (composing [`Score7`], [`Spg290`], and
//! [`CdDrive`]) into the TopEmu Exact kernel on `DomainId::HyperScan`
//! (`127,008,000,000` ticks/s, [`HyperScanTimebase`]) \[2]. Every live tick is
//! an exclusive cut. External 16 MiB SDRAM is backed by a page-dirty-tracked
//! [`MemBlock`] initialized with [`PowerOn::page_byte`] (ADR-0071 §2.2), and
//! internal chip RAMs live in dedicated volatile blocks so savestate snapshots
//! and files stay compact and lossless across partial rasters, live DMA, and
//! partial CPU cycles \[3].
//!
//! # Register / port map
//!
//! Board decode is owned by `top-hyperscan` and peripheral registers by
//! `top-spg290`:
//!
//! ```text
//! 00000000..00FFFFFF RW 16 MiB SDRAM (4,096 × 4 KiB dirty-tracked pages)
//! 08010000/08030000  RW PPU layers, local RAM and TV timing
//! 08050000           RW SPU 24 voices, 16-deep FIFO and audio DMA
//! 08060000           RW CD servo 8051 bridge, CDDSP and ring-buffer CD DMA
//! 08070000/08090000  RW MIU and buffer control
//! 080A0000           RW peripheral interrupt controller
//! 08160000..08165FFF RW timers 0..5      08170000 RW watchdog
//! 08200000           RW GPIO             08210000 RW clock control
//! 0B000000..0B007FFF R  optional internal ROM (up to 32 KiB)
//! 1E000000..1FFFFFFF R  parallel program ROM (up to 16 MiB)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Time and cuts.** Every live tick `< HyperScanTimebase::HORIZON` is an
//!    exclusive cut. A run over `[start, target)` advances the board by
//!    `target - start` exact grid ticks, closing any clock, audio, or CD
//!    deadline due at `now == deadline` on the tick that lands on it; host
//!    inputs and lid changes are admitted only at published cuts. Host optical
//!    read errors propagate via `RunFault::Media` without corrupting the clean
//!    prefix before the faulting sector \[2]\[3].
//! 2. **Canonical video output (`SourceId::Spg290`, `PixelLayout::Rgb888`).**
//!    Publish one canonical `Field` per TV field carrying `Parity`
//!    (`Progressive`, `Even`, or `Odd`), `VideoStandard` (`Ntsc` or `Pal`),
//!    and 240 active scanlines of 320 or 640 RGB888 pixels. RGB565 and RGB555
//!    widen by top-bit replication (`(c5 << 3) | (c5 >> 2)` and
//!    `(c6 << 2) | (c6 >> 4)`). `YCbCr` 4:2:2 uses a provisional integer BT.601
//!    conversion over the TV reader's latched 32-bit sample pair (cut-invariant
//!    even mid-pair). Per-field fade attenuates each RGB channel by
//!    `(c * (255 - fade)) / 255` (provisional Q6). Active-pixel SDRAM underflow
//!    emits driven black `[0, 0, 0]`, distinct from blanking \[2]\[3].
//! 3. **Canonical audio output.** Deliver 48 kHz stereo PCM (`PcmBatch`, rate
//!    48,000 Hz) from the board's exact integer box resampler mixing SPU voices,
//!    software FIFO/DMA, and 44.1 kHz CD-DA across `2,646,000`-tick intervals.
//! 4. **State and identity.** Machine tag `HSCN`, behaviour epoch 1, all chunk
//!    versions 1. Scalar chunks (`HSBD`, `HSCD` in `schemas/hyperscan.lock`;
//!    `SCR7`, `SPG2` in `schemas/shared.lock`) and volatile memory blocks
//!    (SDRAM, I/D caches, PPU RAM/frame scratch, CD 8051 DSP RAM/staged frame,
//!    CD-DA sector buffer) follow strict ascending `(path, key)` order. ROM and
//!    disc bytes never enter saved states \[2].
//!
//! # Known unknowns
//!
//! No ledger range is allocated. Open hardware questions Q1–Q10 in \[1] apply,
//! including `YCbCr` component ordering, fade transfer curve (Q6), audio DAC
//! filtering (Q7), and optical drive timing (Q5). Controllers (HS14),
//! `IntelliCard` RFID reader (HS15), session/save-units (HS16), runtime/desktop
//! registration (HS18–19), family debugger (HS21), and JPEG/MPEG-4 (HS22) are
//! outside this M2 assembly milestone.
//!
//! # References
//!
//! 1. `docs/research/hyperscan/README.md:36–58,209–308,459–461`.
//! 2. `docs/adr/0083-hyperscan-family.md`.
//! 3. `docs/research/hyperscan/plan.md:85–146,284`.
//! 4. `crates/top-hyperscan/src/lib.rs`, `crates/top-spg290/src/video.rs`,
//!    `crates/top-spg290/src/audio.rs`, `crates/top-spg290/src/cd.rs`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod output;
mod run;
mod state;
#[cfg(test)]
mod tests;

use alloc::sync::Arc;
use core::fmt;

pub use output::{
    ACTIVE_LINES, FieldTarget, MAX_LINE_PIXELS, apply_fade, decode_rgb555, decode_rgb565,
    decode_ycbcr_pair,
};
pub use run::{HyperScanExt, HyperScanSystem};
pub use state::{Parameters, Scalars};
pub use top_disc::{CdMedia, DiscSet, Lid, LidAction, LidError, MediaFault};
pub use top_hyperscan::{
    AUDIO_PERIOD, AUDIO_RATE_HZ, BoardState, CD_SECTOR_1X_TICKS, CDDA_BYTES, CDDA_SAMPLE_TICKS,
    CdDrive, DrivePhase, DriveState, HyperScan, Master, Ram, SEEK_BASE_TICKS, SEEK_MAX_TICKS,
    SPIN_UP_TICKS, Sockets,
};
pub use top_score7 as cpu;
pub use top_spg290 as soc;
pub use top_state::file::{FillProfile, PowerOn};
pub use top_time::HyperScanTimebase;

use top_score7::CACHE_BYTES;
use top_spg290::{CD_DSP_RAM_BYTES, CD_STAGED_BYTES, PPU_FRAME_BYTES, PPU_RAM_BYTES};
use top_state::{MemBlock, MemClass, MemId, PAGE};

/// Machine four-character tag (`HSCN`, ADR-0083 §3).
pub const MACHINE_TAG: [u8; 4] = *b"HSCN";
/// Behaviour epoch for this assembly (ADR-0083 §3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// External SDRAM capacity: 16 MiB (`0x0100_0000` bytes, 4,096 × 4 KiB pages).
pub const SDRAM_BYTES: usize = 16 * 1024 * 1024;
/// Maximum parallel program ROM capacity decoded at `0x1E00_0000..=0x1FFF_FFFF`.
pub const MAX_PARALLEL_ROM_BYTES: usize = 16 * 1024 * 1024;
/// Maximum optional internal ROM capacity decoded at `0x0B00_0000..=0x0B00_7FFF`.
pub const MAX_INTERNAL_ROM_BYTES: usize = 32 * 1024;

pub(crate) const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub(crate) const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
pub(crate) const SOC_PATH: [u8; 4] = [2, 0, 0, 0];
pub(crate) const DRIVE_PATH: [u8; 4] = [3, 0, 0, 0];

/// Launch inputs required to construct a powered `HyperScan` console.
pub struct Setup {
    /// Parallel boot/program ROM image (`4..=16 MiB`, 4-byte aligned length).
    pub parallel_rom: Arc<[u8]>,
    /// Optional SPG290A internal ROM image (`0..=32 KiB`, 4-byte aligned length).
    pub internal_rom: Option<Arc<[u8]>>,
    /// Attached disc set (may be empty for no-disc boot; if non-empty, disc 0
    /// starts seated under a closed lid).
    pub discs: DiscSet,
    /// Power-on volatile SDRAM fill profile and seed (ADR-0071 §2.2).
    pub power: PowerOn,
}

/// Reason why constructing a [`Machine`] was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// Parallel ROM is empty, not 4-byte aligned, or exceeds 16 MiB.
    ParallelRomSize(usize),
    /// Internal ROM is not 4-byte aligned or exceeds 32 KiB.
    InternalRomSize(usize),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParallelRomSize(len) => write!(
                f,
                "parallel ROM has invalid size {len} (expected 4..={MAX_PARALLEL_ROM_BYTES}, 4-byte aligned)"
            ),
            Self::InternalRomSize(len) => write!(
                f,
                "internal ROM has invalid size {len} (expected 0..={MAX_INTERNAL_ROM_BYTES}, 4-byte aligned)"
            ),
        }
    }
}

impl core::error::Error for BuildError {}

/// Initialize the 16 MiB SDRAM block with `PowerOn::page_byte` (ADR-0071 §2.2).
/// Zero-filled launches leave every page unstamped; non-zero fill profiles
/// populate every 4 KiB page deterministically before `Synced::new` rebases
/// dirty stamps.
fn new_sdram(power: PowerOn) -> MemBlock {
    let mut block = MemBlock::new(
        MemId {
            path: BOARD_PATH,
            key: 1,
        },
        MemClass::Volatile,
        SDRAM_BYTES,
    );
    if power.profile != FillProfile::Zeros {
        for page in (0..SDRAM_BYTES).step_by(PAGE) {
            let line: [u8; 64] =
                core::array::from_fn(|at| power.page_byte(BOARD_PATH, 1, 1, (page + at) as u64));
            let ok = block.update(page, PAGE, |dst| {
                for chunk in dst.chunks_mut(line.len()) {
                    chunk.copy_from_slice(&line);
                }
            });
            debug_assert!(ok);
        }
    }
    block
}

fn new_block(path: [u8; 4], key: u8, len: usize) -> MemBlock {
    MemBlock::new(MemId { path, key }, MemClass::Volatile, len)
}

fn seat_first_disc(board: &mut HyperScan, discs: &DiscSet) {
    if !discs.discs().is_empty() {
        board
            .move_lid(discs, LidAction::Open)
            .expect("fresh lid opens");
        board
            .move_lid(discs, LidAction::Insert(0))
            .expect("first disc seats");
        board.move_lid(discs, LidAction::Close).expect("lid closes");
    }
}

/// Dirty-tracked [`Ram`] adapter over the 16 MiB SDRAM [`MemBlock`].
pub(crate) struct SdramRam<'a>(pub(crate) &'a mut MemBlock);

impl Ram for SdramRam<'_> {
    fn read_word(&self, offset: usize) -> Option<u32> {
        let end = offset.checked_add(4)?;
        let word = self.0.bytes().get(offset..end)?;
        Some(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
    }

    fn write_word(&mut self, offset: usize, word: u32) -> bool {
        self.0.write(offset, &word.to_le_bytes())
    }
}

/// Powered Mattel `HyperScan` K4386 machine, its volatile memory blocks and
/// its immutable launch identity.
pub struct Machine {
    pub(crate) board: HyperScan,
    pub(crate) params: Parameters,
    pub(crate) parallel_rom: Arc<[u8]>,
    pub(crate) internal_rom: Option<Arc<[u8]>>,
    pub(crate) discs: DiscSet,
    pub(crate) sdram: MemBlock,
    pub(crate) icache: MemBlock,
    pub(crate) dcache: MemBlock,
    pub(crate) ppu_ram: MemBlock,
    pub(crate) ppu_frame: MemBlock,
    pub(crate) cd_dsp_ram: MemBlock,
    pub(crate) cd_staged: MemBlock,
    pub(crate) cdda_buf: MemBlock,
}

impl Machine {
    /// Construct a powered `HyperScan` machine at tick zero.
    ///
    /// # Errors
    /// Refuses empty, unaligned or oversized ROM images.
    pub fn new(setup: Setup) -> Result<Self, BuildError> {
        let plen = setup.parallel_rom.len();
        if plen == 0 || plen > MAX_PARALLEL_ROM_BYTES || plen & 3 != 0 {
            return Err(BuildError::ParallelRomSize(plen));
        }
        if let Some(ref irom) = setup.internal_rom {
            let ilen = irom.len();
            if ilen > MAX_INTERNAL_ROM_BYTES || ilen & 3 != 0 {
                return Err(BuildError::InternalRomSize(ilen));
            }
        }
        let params = Parameters::new(
            &setup.parallel_rom,
            setup.internal_rom.as_deref(),
            &setup.discs,
            setup.power,
        );
        let mut board = HyperScan::default();
        seat_first_disc(&mut board, &setup.discs);
        let mut machine = Self {
            board,
            params,
            parallel_rom: setup.parallel_rom,
            internal_rom: setup.internal_rom,
            discs: setup.discs,
            sdram: new_sdram(setup.power),
            icache: new_block(CPU_PATH, 1, CACHE_BYTES),
            dcache: new_block(CPU_PATH, 2, CACHE_BYTES),
            ppu_ram: new_block(SOC_PATH, 1, PPU_RAM_BYTES),
            ppu_frame: new_block(SOC_PATH, 2, PPU_FRAME_BYTES),
            cd_dsp_ram: new_block(SOC_PATH, 3, CD_DSP_RAM_BYTES),
            cd_staged: new_block(SOC_PATH, 4, CD_STAGED_BYTES),
            cdda_buf: new_block(DRIVE_PATH, 1, CDDA_BYTES),
        };
        machine.sync_internal_blocks();
        Ok(machine)
    }

    #[must_use]
    pub const fn board(&self) -> &HyperScan {
        &self.board
    }

    #[must_use]
    pub const fn sdram(&self) -> &MemBlock {
        &self.sdram
    }

    /// Read one aligned 32-bit little-endian word from physical SDRAM.
    #[must_use]
    pub fn sdram_word(&self, offset: usize) -> Option<u32> {
        let end = offset.checked_add(4)?;
        let word = self.sdram.bytes().get(offset..end)?;
        Some(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
    }

    #[must_use]
    pub const fn discs(&self) -> &DiscSet {
        &self.discs
    }
}
