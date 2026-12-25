// SPDX-License-Identifier: MPL-2.0
//! MADAM CEL engine (`I-MADAM-CEL1`/`I-MADAM-CEL2`/`I-MADAM-CEL3`/`I-MADAM-CEL4`):
//! full CCB list walking, unpacked and packed coded/uncoded 1/2/4/6/8/16 bpp CEL
//! projection, `PLUT` and `PLUTA` decoding, `LRFORM` paired rows, full `PIXC`
//! pixel processing (blending, translucency, shadows, `USEAV`, `PXOR`,
//! `POVER`, `CFBDSUB`, `FB_LSB_SHIFT`, framebuffer read-modify-write via
//! `REGCTL2`), subpixel Q16.20 shared-edge perspective scan conversion,
//! coupled/dual corner engines (`LCE`/`ACE`), degenerate/bowtie winding with
//! `ACW`/`ACCW`/`TWD` and `MARIA`, four-edge `REGCTL1` clipping and
//! `ACSC`/`ALSC`/`ASCALL` super-clipping, `SPRSTRT`/`SPRSTOP`/`SPRCNTU`/
//! `SPRPAUS` control, and resumable per-CCB / per-packet / per-pixel / mid-RMW
//! timing (`crates/top-madam/src/lib.rs` notes 4–10, ADR-0026).
//!
//! # Scope and deferred boundaries
//!
//! - **Implemented in CEL1 (`#614`):** full CCB header and optional-word
//!   walking (`NEXTPTR`, `NPABS`/`SPABS`/`PPABS`, `LDSIZE`/`LDPRS`/`LDPPMP`/
//!   `LDPLUT`, `CCBPRE`, `YOXY`, `SKIP`, `LAST`, `BGND`, `NOBLK`, `PLUTPOS`,
//!   `ACW`/`ACCW`/`TWD`, `ACSC`/`ALSC`, `MARIA`, `USEAV`, `PRE0`/`PRE1`),
//!   `REGCTL0..=3` stride/clipping/bases, `CCOBCTL0` output bit 15 / bit 0 /
//!   `SWAPHV` / `ASCALL`, unpacked uncoded 8 bpp (`REP8`) and 16 bpp (`TLLSB`,
//!   `LRFORM`, `SKIPX`) pixel rendering, and resumable per-CCB / per-pixel
//!   timing with `STATBITS` polling (no CLIO IRQ on Green MADAM; `INT0` bit 9
//!   is `TIMINT3`, see `crates/top-madam/src/lib.rs` note 10).
//! - **Implemented in CEL2 (`#627`):** coded (`PRE0.LINEAR == 0`)
//!   1/2/4/6/8/16 bpp `PLUT` decoding (`LDPLUT`, `PLUTA`, `PLUTPOS`, `IPNLSB`,
//!   `BGND`/`NOBLK`), packed (`CCB_PACKED == 1`) MSB-first packet streams
//!   (`00` EOL, `01` literal, `10` transparent bypass, `11` repeat,
//!   `WOFFSET8`/`WOFFSET10` row headers, `SKIPX`, row DMA length bounds),
//!   unpacked 1/2/4/6/8/16 bpp (`WOFFSET8`/`WOFFSET10`), and 16 bpp plus
//!   sub-16 bpp `LRFORM` paired-row decoding (`U-1029`), with resumable
//!   per-packet / per-pixel timing. `BPP` `0` decodes
//!   as 1 bpp. Reserved `BPP` `7` and reserved
//!   `PRE0.LINEAR == 1` below 8 bpp (`U-1030`) finish cleanly without
//!   drawing.
//! - **Implemented here in CEL3 (`#640`):** full `PIXC` (`PPMPC`) pixel
//!   processor (`LDPPMP`, `POVER` `00` per-pixel / `01` reserved fallback to
//!   per-pixel per `U-1031` / `10` forced `0` / `11` forced `1`,
//!   `1S`/`2S` source selection, `MS` with `PMV`, coded 8/16 `AMV` or `1`,
//!   and decoded component upper/low bits per note 7 / `U-1031`, `MF`/`DF`,
//!   `USEAV` secondary divider / 5-bit sign-extend / subtract / wrap vs
//!   `0..=31` clamp, `2D` halving, `PXOR`, `FB_LSB_SHIFT`, `CFBDSUB`,
//!   `BGND`/`NOBLK` black promotion, translucency, shadows, and resumable
//!   timed framebuffer read-modify-write via `REGCTL2` / `REGCTL0[7:0]`).
//! - **Implemented here in CEL4 (`#654`):** full Q16.20 subpixel edge
//!   accumulation and half-open shared-edge scan conversion (zero gaps and zero
//!   double-draws across adjacent CELs and perspective quads), coupled/dual
//!   corner-engine tracking (`LCE`/`ACE` + `LRFORM` forced coupling),
//!   degenerate/pinched/bowtie quads with per-lobe `ACW`/`ACCW` and
//!   first-region `TWD`, row-start and per-line `ACSC`/`ALSC`/`ASCALL`
//!   super-clipping across all four `REGCTL1` bounds, and the resumable MADAM
//!   matrix engine (`crates/top-madam/src/matrix.rs`).

use top_bus::av::draw::{Quad, Target};
use top_state::{MemBlock, Pod};

use crate::Madam;
use crate::state::{
    DMA_CEL_CUR_INDEX, DMA_CEL_FETCH_A_ADDR_INDEX, DMA_CEL_FETCH_A_CNT_INDEX,
    DMA_CEL_FETCH_B_CNT_INDEX, DMA_CEL_NEXT_INDEX, DMA_CEL_PLUT_INDEX, DMA_CEL_SRC_INDEX,
    MadamState,
};
use crate::{RamAddress, RamLayout};

mod run;
#[cfg(test)]
mod shortcut_tests;

pub use run::{CelRun, CelWindow};

/// `PRIV` (`0x0024`) bit 5: CEL address range fault.
pub const PRIV_CEL_RANGE: u32 = 1 << 5;
/// `PRIV` (`0x0024`) bit 6: CEL address arithmetic fault (reserved; not yet raised in CEL1).
pub const PRIV_CEL_ARITH: u32 = 1 << 6;

/// Mask for word-aligned 24-bit physical CCB / source / PLUT addresses.
pub(crate) const CEL_ADDR_MASK: u32 = 0x00FF_FFFC;
/// Mask for halfword-aligned 24-bit physical framebuffer pixel addresses.
pub(crate) const CEL_HALFWORD_MASK: u32 = 0x00FF_FFFE;

/// Bus hold in 25 MHz B-ticks for one CCB header fetch beat.
pub const CEL_CCB_FETCH_B_TICKS: u64 = 2;
/// Bus hold in 25 MHz B-ticks for one CCB header fetch beat under `Fast` CEL.
pub const FAST_CEL_CCB_FETCH_B_TICKS: u64 = 1;
/// Vendor nominal CCB setup budget in 25 MHz B-ticks (spec note 10, `U-1033`).
pub const CEL_CCB_SETUP_B_TICKS: u64 = 44;
/// Same-page RAM read hold in 25 MHz B-ticks for one PIXC framebuffer RMW read
/// beat (spec note 10).
pub const CEL_PIXEL_READ_B_TICKS: u64 = 2;
/// Same-page RAM read hold in 25 MHz B-ticks for one PIXC framebuffer RMW read
/// beat under `Fast` CEL.
pub const FAST_CEL_PIXEL_READ_B_TICKS: u64 = 1;
/// Vendor ideal paired pixel write hold in 25 MHz B-ticks (spec note 10).
pub const CEL_PIXEL_WRITE_B_TICKS: u64 = 1;

/// MADAM CEL engine timing policy (`ADR-0026`, `ADR-0005`, `U-1033`).
///
/// `Exact` models the documented per-CCB setup, fetch, packet, PIXC RMW, and
/// pixel write latencies. `Fast` is a machine-altering policy that reduces
/// CCB setup, pipeline, RMW read, and pixel write latency deterministically
/// while preserving identical PIXC/geometry/pixel output and RAM arbitration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CelTimingPolicy {
    /// Stock hardware-timed per-CCB, per-packet, per-pixel, and RMW costs.
    #[default]
    Exact = 0,
    /// Reduced-latency machine-altering CEL timing policy.
    Fast = 1,
}

impl CelTimingPolicy {
    /// Returns `true` when the machine-altering fast-CEL policy is active.
    #[must_use]
    pub const fn is_fast(self) -> bool {
        matches!(self, Self::Fast)
    }

    /// Reference-tick hold duration for one CCB header fetch beat.
    #[must_use]
    pub const fn ccb_fetch_ticks(self, bus_period: u64) -> u64 {
        match self {
            Self::Exact => CEL_CCB_FETCH_B_TICKS.saturating_mul(bus_period),
            Self::Fast => FAST_CEL_CCB_FETCH_B_TICKS.saturating_mul(bus_period),
        }
    }

    /// Remaining setup pipeline ticks after a CCB header fetch commits.
    #[must_use]
    pub const fn ccb_setup_remainder_ticks(self, bus_period: u64, plut_words: u64) -> u64 {
        match self {
            Self::Exact => {
                let rem = (CEL_CCB_SETUP_B_TICKS - CEL_CCB_FETCH_B_TICKS)
                    .saturating_add(plut_words.saturating_mul(2));
                rem.saturating_mul(bus_period)
            }
            Self::Fast => 0,
        }
    }

    /// Reference-tick hold duration for one PIXC framebuffer RMW read beat.
    #[must_use]
    pub const fn pixel_read_ticks(self, bus_period: u64) -> u64 {
        match self {
            Self::Exact => CEL_PIXEL_READ_B_TICKS.saturating_mul(bus_period),
            Self::Fast => FAST_CEL_PIXEL_READ_B_TICKS.saturating_mul(bus_period),
        }
    }

    /// Reference-tick hold duration for one 16-bit CEL pixel write beat.
    #[must_use]
    pub const fn pixel_write_ticks(self, bus_period: u64) -> u64 {
        match self {
            Self::Exact => CEL_PIXEL_WRITE_B_TICKS.saturating_mul(bus_period),
            Self::Fast => {
                let half = bus_period / 2;
                if half == 0 { 1 } else { half }
            }
        }
    }

    /// Reference-tick pipeline delay for non-writing CEL steps (transparent,
    /// clipped, packed header/opcode/EOL).
    #[must_use]
    pub const fn pipeline_charge_ticks(self, bus_period: u64, exact_b_ticks: u64) -> u64 {
        match self {
            Self::Exact => exact_b_ticks.saturating_mul(bus_period),
            Self::Fast => {
                let half = bus_period / 2;
                if half == 0 { 1 } else { half }
            }
        }
    }
}
/// Pipeline cost in 25 MHz B-ticks for a decoded transparent pixel (spec note 10).
pub const CEL_TRANSPARENT_B_TICKS: u64 = 2;
/// Pipeline cost in 25 MHz B-ticks for a clipped or zero-area source sample.
pub const CEL_CLIPPED_B_TICKS: u64 = 1;
/// Pipeline cost in 25 MHz B-ticks to fetch one packed row offset header
/// (`WOFFSET8` or `WOFFSET10`, same-page RAM word read per spec note 10).
pub const CEL_PACKED_ROW_HDR_B_TICKS: u64 = 2;
/// Pipeline cost in 25 MHz B-ticks to decode a packed literal (`01`) or
/// repeat (`11`) packet header.
pub const CEL_PACKED_PKT_HDR_B_TICKS: u64 = 1;
/// Pipeline cost in 25 MHz B-ticks for an explicit packed transparent (`10`)
/// packet run, bypassing per-pixel decoding (spec note 10).
pub const CEL_PACKED_TRANSPARENT_PKT_B_TICKS: u64 = 1;
/// Pipeline cost in 25 MHz B-ticks to decode a packed `00` EOL or end of row.
pub const CEL_PACKED_EOL_B_TICKS: u64 = 1;
/// Maximum consecutive pixel memory beats (reads and writes) before yielding to a waiting CPU.
pub const CEL_BURST_MAX: u8 = 4;
/// Upper bound in 25 MHz B-ticks on `cel_ready_at - cut` (`44` setup + `16 * 2` PLUT + margin).
pub const MAX_CEL_DELAY_B_TICKS: u64 = 80;
/// Maximum 32-bit words read during one CCB setup (6 mandatory + 4 size + 2 prs
/// + 1 PIXC + 2 preamble + 16 PLUT).
pub const MAX_CEL_FETCH_WORDS: usize = 31;

/// Maximum valid source row or column cursor (`2 * 1024 = 2048` for `LRFORM`).
pub(crate) const MAX_CEL_EXTENT: u16 = 2048;
/// Minimum packed row bit length (`(0 + 2) * 32 = 64` bits).
const MIN_PACKED_ROW_BITS: u16 = 64;
/// Maximum packed row bit length (`(1023 + 2) * 32 = 32_800` bits).
const MAX_PACKED_ROW_BITS: u16 = (0x03FF + 2) * 32;
/// Maximum output sample count encoded by a 6-bit packed packet count (`63 + 1`).
const MAX_PACKED_PKT_SAMPLES: u8 = 64;
/// Maximum `PRE0.SKIPX` discard count (`0..=15`).
const MAX_SKIPX: u8 = 15;

/// MADAM `Status` (`0x0028`) CEL status bit masks.
pub mod cel_status {
    /// Bit 4: CEL engine running (`SPRON`).
    pub const SPRON: u32 = 1 << 4;
    /// Bit 5: CEL engine paused at a CCB boundary (`SPRPAU`).
    pub const SPRPAU: u32 = 1 << 5;
    /// Bit 6: CEL list ended or stopped at a paused CCB boundary (`SPREND`).
    pub const SPREND: u32 = 1 << 6;
    /// Bit 7: Pause request latched (`SPRPRQ`).
    pub const SPRPRQ: u32 = 1 << 7;
    /// Alias for the request latch named after the `SPRPAUS` strobe.
    pub const SPRPAUS: u32 = SPRPRQ;
}

/// CCB word 0 (`FLAGS`) bit masks (`crates/top-madam/src/lib.rs` CCB table).
pub mod ccb_flags {
    /// Bit 31: Skip projection and XY update.
    pub const SKIP: u32 = 1 << 31;
    /// Bit 30: Last CCB in the linked list.
    pub const LAST: u32 = 1 << 30;
    /// Bit 29: `NEXTPTR` is absolute (1) vs field-relative (0).
    pub const NPABS: u32 = 1 << 29;
    /// Bit 28: `SOURCEPTR` is absolute (1) vs field-relative (0).
    pub const SPABS: u32 = 1 << 28;
    /// Bit 27: `PLUTPTR` is absolute (1) vs field-relative (0).
    pub const PPABS: u32 = 1 << 27;
    /// Bit 26: Load `HDX`, `HDY`, `VDX`, `VDY`.
    pub const LDSIZE: u32 = 1 << 26;
    /// Bit 25: Load `HDDX`, `HDDY`.
    pub const LDPRS: u32 = 1 << 25;
    /// Bit 24: Load `PPMPC` (`PIXC`).
    pub const LDPPMP: u32 = 1 << 24;
    /// Bit 23: Load `PLUT` from `PLUTPTR`.
    pub const LDPLUT: u32 = 1 << 23;
    /// Bit 22: Preamble words reside inside the CCB.
    pub const CCBPRE: u32 = 1 << 22;
    /// Bit 21: Update `XPOS`/`YPOS` from CCB words 4–5.
    pub const YOXY: u32 = 1 << 21;
    /// Bit 20: Entire CEL super-clipping (requires `CCOBCTL0.ASCALL`).
    pub const ACSC: u32 = 1 << 20;
    /// Bit 19: Source line super-clipping (requires `CCOBCTL0.ASCALL`).
    pub const ALSC: u32 = 1 << 19;
    /// Bit 18: Allow clockwise winding.
    pub const ACW: u32 = 1 << 18;
    /// Bit 17: Allow counter-clockwise winding.
    pub const ACCW: u32 = 1 << 17;
    /// Bit 16: Terminate CEL on wrong winding.
    pub const TWD: u32 = 1 << 16;
    /// Bit 15: Lock/couple corner engines.
    pub const LCE: u32 = 1 << 15;
    /// Bit 14: Allow second corner engine.
    pub const ACE: u32 = 1 << 14;
    /// Bit 12: `MARIA` single-point fill.
    pub const MARIA: u32 = 1 << 12;
    /// Bit 11: `PXOR` PIXC XOR arithmetic mode.
    pub const PXOR: u32 = 1 << 11;
    /// Bit 10: `USEAV` PIXC secondary math control.
    pub const USEAV: u32 = 1 << 10;
    /// Bit 9: Packed data stream (`WOFFSET8`/`WOFFSET10` row headers and packet opcodes).
    pub const PACKED: u32 = 1 << 9;
    /// Bits 8:7: `POVER` PIXC half selector (`00`=decoded P, `01`=reserved / falls back to decoded P per `U-1031`, `10`=0, `11`=1).
    pub const POVER_MASK: u32 = 0b11 << 7;
    /// Bit 6: Take output V/H subposition bits from decoded pixel/PLUT.
    pub const PLUTPOS: u32 = 1 << 6;
    /// Bit 5: Admit decoded RGB zero (black) instead of treating it as transparent.
    pub const BGND: u32 = 1 << 5;
    /// Bit 4: Preserve output black (`0x0000`) instead of promoting to `0x0400`.
    pub const NOBLK: u32 = 1 << 4;
    /// Bits 3:0: High `PLUT` address prefix for small coded depths (`1`/`2`/`4` bpp).
    pub const PLUTA_MASK: u32 = 0x0F;
}

/// `CCOBCTL0` (`0x0110`) global CEL control masks.
pub mod cel_ctl0 {
    /// Shift of `[31:30]` output bit 15 selector (`0`=0, `1`=1, `2`=reserved, `3`=V position).
    pub const BIT15_SHIFT: u32 = 30;
    /// Shift of `[29:28]` output bit 0 selector (`0`=0, `1`=1, `2`=math blue LSB, `3`=H position).
    pub const BIT0_SHIFT: u32 = 28;
    /// Bit 27: Swap output H/V subposition bits unless unpacked with `PRE1.NOSWAP`.
    pub const SWAPHV: u32 = 1 << 27;
    /// Bit 26: Global super-clipping gate (`ASCALL`).
    pub const ASCALL: u32 = 1 << 26;
    /// Bit 24: Use framebuffer position bits when framebuffer feeds PIXC (`CFBDSUB`).
    pub const CFBDSUB: u32 = 1 << 24;
    /// Shift of `[23:22]` framebuffer blue LSB selector (`0`=0, `1`=bit 0, `2`=bit 4, `3`=bit 5).
    pub const FB_LSB_SHIFT: u32 = 22;
    /// Shift of `[21:20]` source blue LSB selector (`IPNLSB`: `0`=0, `1`=bit 0, `2`=bit 4, `3`=bit 5).
    pub const IPNLSB_SHIFT: u32 = 20;
}

const PRE0_LINEAR: u32 = 1 << 4;
const PRE0_REP8: u32 = 1 << 3;
const PRE0_BPP_MASK: u32 = 0x7;
const PRE1_NOSWAP: u32 = 1 << 14;
const PRE1_LRFORM: u32 = 1 << 11;

/// Decodes as [`BPP_1`] (spec note 6, U-1030).
const BPP_0: u32 = 0;
const BPP_1: u32 = 1;
const BPP_2: u32 = 2;
const BPP_4: u32 = 3;
const BPP_6: u32 = 4;
const BPP_8: u32 = 5;
const BPP_16: u32 = 6;

/// Effective corner-engine pairing mode derived from `CCB.FLAGS` (`ACE`/`LCE`)
/// and `PRE1.LRFORM` (spec notes 5 & 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CelCornerEngineMode {
    /// Single corner engine active (`ACE == 0` and not `LRFORM`).
    Single,
    /// Dual corner engines active without lockstep coupling (`ACE == 1`, `LCE == 0`, not `LRFORM`).
    DualUncoupled,
    /// Dual corner engines locked in step (`ACE == 1` and `LCE == 1`, or forced by `LRFORM`).
    DualCoupled,
}

/// Derives the effective corner-engine mode from `CCB.FLAGS` and `PRE1`.
#[must_use]
pub const fn cel_corner_engine_mode(flags: u32, pre1: u32) -> CelCornerEngineMode {
    if is_lrform(flags, pre1) {
        CelCornerEngineMode::DualCoupled
    } else if (flags & ccb_flags::ACE) == 0 {
        CelCornerEngineMode::Single
    } else if (flags & ccb_flags::LCE) != 0 {
        CelCornerEngineMode::DualCoupled
    } else {
        CelCornerEngineMode::DualUncoupled
    }
}

/// Resumable state-machine phase of MADAM's CEL engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum CelPhase {
    /// Engine idle or paused at a CCB boundary (no runnable CEL work).
    Idle = 0,
    /// Waiting to grant or commit a CCB header/optional/preamble/PLUT fetch.
    FetchCcb = 1,
    /// Spending remaining CCB setup pipeline ticks before rasterization.
    SetupWait = 2,
    /// Iterating source samples and committing projected pixels one at a time.
    ScanPixel = 3,
    /// Completing the current CCB, checking `LAST`/`SPRPAUS`, and chaining.
    EndCcb = 4,
}

/// Resumable packet-decoder mode for packed (`CCB_PACKED == 1`) CEL rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum CelPacketMode {
    /// Unpacked CEL or engine idle.
    Inactive = 0,
    /// Waiting to read the current packed row's `WOFFSET8`/`WOFFSET10` header.
    NeedRowHeader = 1,
    /// Waiting to decode the next 2-bit packet opcode in the current row.
    NeedPacket = 2,
    /// Emitting literal (`01`) samples from the current packed row bitstream.
    Literal = 3,
    /// Emitting repeated (`11`) copies of the latched packet sample.
    Repeat = 4,
}

/// Resumable framebuffer read-modify-write state for PIXC pixel commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum CelRmwState {
    /// No framebuffer read-modify-write in progress (write-only beat if `cel_effect` is `Some`).
    None = 0,
    /// Framebuffer read beat is granted on the RAM port (`cel_effect` is `Some`).
    ReadingFb = 1,
    /// Framebuffer read committed and PIXC output pixel is latched, awaiting write grant.
    WriteReady = 2,
}

/// One physical 32-bit word fetched during CCB setup (for `OBSERVED` probes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelFetchWord {
    /// Physical word-aligned RAM address read.
    pub addr: u32,
    /// Big-endian 32-bit word read from RAM.
    pub data: u32,
}

/// Metadata for one completed CCB fetch beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelFetchRecord {
    /// Observation sequence number on `MADAM_CEL_MASTER_ID`.
    pub seq: u32,
    /// Physical address of the fetched CCB.
    pub ccb_addr: u32,
    /// Resolved physical address of the next CCB.
    pub next_ccb: u32,
    /// Latched `FLAGS` word of the fetched CCB.
    pub flags: u32,
    /// Grant tick of the CCB fetch beat.
    pub grant: u64,
    /// Number of 32-bit words recorded in the caller's fetch log.
    pub word_count: usize,
}

/// Metadata for one committed 16-bit PIXC framebuffer read beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelFbRead {
    /// Observation sequence number on `MADAM_CEL_MASTER_ID`.
    pub seq: u32,
    /// Physical halfword-aligned DRAM or VRAM read-surface address fetched.
    pub addr: u32,
    /// 16-bit big-endian RGB555+P framebuffer pixel read.
    pub pixel: u16,
    /// Grant tick of the framebuffer read beat.
    pub grant: u64,
}

/// Metadata for one committed 16-bit CEL pixel write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelPixelCommit {
    /// Observation sequence number on `MADAM_CEL_MASTER_ID`.
    pub seq: u32,
    /// Physical halfword-aligned DRAM or VRAM address written.
    pub addr: u32,
    /// 16-bit big-endian RGB555+P pixel written.
    pub pixel: u16,
    /// Grant tick of the pixel write beat.
    pub grant: u64,
}

/// Metadata emitted when one CCB completes, pauses, or ends the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelEndRecord {
    /// Physical address of the finished CCB (`0` when `SPRSTRT` launched an empty head).
    pub ccb_addr: u32,
    /// Resolved next CCB pointer (`0` when list ended).
    pub next_ccb: u32,
    /// Settled MADAM `Status` (`0x0028`) register after ending this CCB.
    pub status: u32,
}

/// Outcome of committing one granted CEL RAM beat at `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CelCommitOutcome {
    /// No CEL RAM beat was due at `at`.
    None,
    /// A CCB fetch beat committed at `at`.
    FetchedCcb(CelFetchRecord),
    /// One 16-bit PIXC framebuffer read committed from RAM at `at`.
    ReadFbPixel(CelFbRead),
    /// One 16-bit pixel write committed to RAM at `at`.
    WrotePixel(CelPixelCommit),
}

/// Passive, side-effect-free inspection view of MADAM's live CEL engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelSnapshot {
    pub phase: CelPhase,
    pub rmw_state: CelRmwState,
    pub status: u32,
    pub ccb_addr: u32,
    pub next_ccb: u32,
    pub source_ptr: u32,
    pub flags: u32,
    pub pre0: u32,
    pub pre1: u32,
    pub cel_ctl0: u32,
    pub ppmpc: u32,
    pub regctl: [u32; 4],
    pub src_x: u16,
    pub src_y: u16,
    pub quad_x: u16,
    pub quad_y: u16,
    pub active_effect: Option<u64>,
    pub ready_at: u64,
}

/// What the draw list of ADR-0044 says about the pending CEL pixel write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CelDraw {
    /// The write surface: `REGCTL3` base, `REGCTL0` write stride, and the
    /// `REGCTL1` clip. Corners carry 20 fractional bits.
    pub target: Target,
    /// Outline of the source sample being drawn.
    pub quad: Quad,
    /// Dot the pending pixel write addresses, as `[x, y]`.
    pub dot: [u16; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DecodedPixel {
    r: u16,
    g: u16,
    b: u16,
    pos_v: u16,
    pos_h: u16,
    amv: [u16; 3],
}

/// Decodes one 8-bit `REGCTL0` width byte into a pixel stride (`lib.rs` lines 91–95).
///
/// Bits `0..=3` contribute `32, 512, 256, 1024`; bits `4..=7` contribute
/// `64, 128, 256, 1024`. For example, `0x14` yields `256 + 64 = 320`.
#[must_use]
pub const fn decode_regctl0_width(code: u8) -> u32 {
    const WEIGHTS: [u32; 8] = [32, 512, 256, 1024, 64, 128, 256, 1024];
    let mut width = 0u32;
    let mut bit = 0usize;
    while bit < 8 {
        if ((code >> bit) & 1) != 0 {
            width += WEIGHTS[bit];
        }
        bit += 1;
    }
    width
}

impl MadamState {
    /// Current CEL engine state-machine phase.
    #[must_use]
    pub const fn cel_phase(&self) -> CelPhase {
        self.cel_phase
    }

    /// Effect edge of the currently granted CEL RAM beat, if any.
    #[must_use]
    pub const fn cel_effect(&self) -> Option<u64> {
        self.cel_effect
    }

    /// Earliest reference tick when the next CEL pipeline step may proceed.
    #[must_use]
    pub const fn cel_ready_at(&self) -> u64 {
        self.cel_ready_at
    }

    /// Number of consecutive pixel memory beats (reads and writes) committed since the last yield check.
    #[must_use]
    pub const fn cel_burst_count(&self) -> u8 {
        self.cel_burst_count
    }

    /// Current packed CEL packet-decoder mode.
    #[must_use]
    pub const fn cel_pkt_mode(&self) -> CelPacketMode {
        self.cel_pkt_mode
    }

    /// Word-aligned physical address of the current packed CEL row.
    #[must_use]
    pub const fn cel_pkt_row_addr(&self) -> u32 {
        self.cel_pkt_row_addr
    }

    /// Current MSB-first bit offset within the active packed CEL row.
    #[must_use]
    pub const fn cel_pkt_bit_pos(&self) -> u16 {
        self.cel_pkt_bit_pos
    }

    /// Total bit length of the active packed CEL row.
    #[must_use]
    pub const fn cel_pkt_row_bits(&self) -> u16 {
        self.cel_pkt_row_bits
    }

    /// Remaining samples in the active packed literal or repeat packet.
    #[must_use]
    pub const fn cel_pkt_rem(&self) -> u8 {
        self.cel_pkt_rem
    }

    /// Current PIXC framebuffer read-modify-write continuation state.
    #[must_use]
    pub const fn cel_rmw_state(&self) -> CelRmwState {
        self.cel_rmw_state
    }

    /// Whether the active CCB has already accepted a first renderable region (`TWD` gate).
    #[must_use]
    pub const fn cel_rendered_any(&self) -> bool {
        self.cel_rendered_any
    }

    /// Reference-tick duration of whichever MADAM DMA master currently holds
    /// the physical RAM port under `bus_period` and `cel_timing`, or `0` if free.
    #[must_use]
    pub const fn active_dma_ticks(&self, bus_period: u64, cel_timing: CelTimingPolicy) -> u64 {
        if self.pbus_effect.is_some() || self.audio_effect.is_some() {
            2u64.saturating_mul(bus_period)
        } else if self.cel_effect.is_some() {
            match self.cel_phase {
                CelPhase::FetchCcb => cel_timing.ccb_fetch_ticks(bus_period),
                CelPhase::ScanPixel => {
                    if matches!(self.cel_rmw_state, CelRmwState::ReadingFb) {
                        cel_timing.pixel_read_ticks(bus_period)
                    } else {
                        cel_timing.pixel_write_ticks(bus_period)
                    }
                }
                CelPhase::Idle | CelPhase::SetupWait | CelPhase::EndCcb => 0,
            }
        } else {
            0
        }
    }

    #[must_use]
    pub(crate) const fn valid_cel(&self) -> bool {
        if (self.cel_ccb_addr & !CEL_ADDR_MASK) != 0
            || (self.cel_next_ccb & !CEL_ADDR_MASK) != 0
            || (self.cel_source_ptr & !CEL_ADDR_MASK) != 0
            || self.cel_ready_at == u64::MAX
            || self.cel_src_y > MAX_CEL_EXTENT
            || self.cel_src_x > MAX_CEL_EXTENT
            || self.cel_quad_y > self.cel_quad_y_end
            || self.cel_quad_y_end > MAX_CEL_EXTENT
            || self.cel_quad_x > self.cel_quad_x_end
            || self.cel_quad_x_end > MAX_CEL_EXTENT
            || self.cel_burst_count > CEL_BURST_MAX
            || !self.valid_cel_packet()
        {
            return false;
        }
        if !matches!(self.cel_phase, CelPhase::ScanPixel)
            && !matches!(self.cel_rmw_state, CelRmwState::None)
        {
            return false;
        }
        if matches!(
            self.cel_phase,
            CelPhase::Idle | CelPhase::FetchCcb | CelPhase::SetupWait
        ) && self.cel_rendered_any
        {
            return false;
        }
        if matches!(self.cel_phase, CelPhase::Idle)
            && (self.cel_effect.is_some()
                || self.cel_ready_at != 0
                || self.cel_burst_count != 0
                || self.cel_quad_y != 0
                || self.cel_quad_y_end != 0
                || self.cel_quad_x != 0
                || self.cel_quad_x_end != 0)
        {
            return false;
        }
        let valid_pending = (self.cel_pending_addr & !CEL_HALFWORD_MASK) == 0;
        let in_quad =
            self.cel_quad_x < self.cel_quad_x_end && self.cel_quad_y < self.cel_quad_y_end;
        match self.cel_rmw_state {
            CelRmwState::ReadingFb => {
                let Some(effect) = self.cel_effect else {
                    return false;
                };
                effect != u64::MAX
                    && self.pbus_effect.is_none()
                    && self.audio_effect.is_none()
                    && valid_pending
                    && self.cel_pending_pixel == 0
                    && in_quad
                    && !matches!(self.cel_pkt_mode, CelPacketMode::NeedRowHeader)
            }
            CelRmwState::WriteReady => {
                self.cel_effect.is_none()
                    && valid_pending
                    && in_quad
                    && !matches!(self.cel_pkt_mode, CelPacketMode::NeedRowHeader)
            }
            CelRmwState::None => match self.cel_effect {
                Some(effect) => {
                    if effect == u64::MAX
                        || self.pbus_effect.is_some()
                        || self.audio_effect.is_some()
                    {
                        return false;
                    }
                    match self.cel_phase {
                        CelPhase::FetchCcb => {
                            self.cel_ccb_addr != 0
                                && self.cel_pending_addr == 0
                                && self.cel_pending_pixel == 0
                        }
                        CelPhase::ScanPixel => {
                            valid_pending
                                && !matches!(self.cel_pkt_mode, CelPacketMode::NeedRowHeader)
                        }
                        CelPhase::Idle | CelPhase::SetupWait | CelPhase::EndCcb => false,
                    }
                }
                None => self.cel_pending_addr == 0 && self.cel_pending_pixel == 0,
            },
        }
    }

    #[must_use]
    const fn valid_cel_packet(&self) -> bool {
        if (self.cel_pkt_row_addr & !CEL_ADDR_MASK) != 0
            || self.cel_pkt_row_bits > MAX_PACKED_ROW_BITS
            || (self.cel_pkt_row_bits & 31) != 0
            || self.cel_pkt_bit_pos > self.cel_pkt_row_bits
            || self.cel_pkt_rem > MAX_PACKED_PKT_SAMPLES
            || self.cel_pkt_skip_rem > MAX_SKIPX
        {
            return false;
        }
        let packed_scan = matches!(self.cel_phase, CelPhase::ScanPixel)
            && (self.cel_flags & ccb_flags::PACKED) != 0;
        if !packed_scan {
            return matches!(self.cel_pkt_mode, CelPacketMode::Inactive)
                && self.cel_pkt_row_addr == 0
                && self.cel_pkt_bit_pos == 0
                && self.cel_pkt_row_bits == 0
                && self.cel_pkt_rem == 0
                && self.cel_pkt_skip_rem == 0
                && self.cel_pkt_sample == 0;
        }
        match self.cel_pkt_mode {
            CelPacketMode::Inactive => false,
            CelPacketMode::NeedRowHeader => {
                self.cel_pkt_bit_pos == 0
                    && self.cel_pkt_row_bits == 0
                    && self.cel_pkt_rem == 0
                    && self.cel_pkt_skip_rem == 0
                    && self.cel_pkt_sample == 0
            }
            CelPacketMode::NeedPacket => {
                self.cel_pkt_row_bits >= MIN_PACKED_ROW_BITS
                    && self.cel_pkt_rem == 0
                    && self.cel_pkt_sample == 0
            }
            CelPacketMode::Literal => {
                self.cel_pkt_row_bits >= MIN_PACKED_ROW_BITS
                    && self.cel_pkt_rem >= 1
                    && self.cel_pkt_sample == 0
            }
            CelPacketMode::Repeat => {
                self.cel_pkt_row_bits >= MIN_PACKED_ROW_BITS && self.cel_pkt_rem >= 1
            }
        }
    }
}

impl Madam {
    /// Passive, side-effect-free view of MADAM's live CEL engine.
    #[must_use]
    pub const fn peek_cel_state(&self) -> CelSnapshot {
        let s = &self.state;
        CelSnapshot {
            phase: s.cel_phase,
            rmw_state: s.cel_rmw_state,
            status: s.status,
            ccb_addr: s.cel_ccb_addr,
            next_ccb: s.cel_next_ccb,
            source_ptr: s.cel_source_ptr,
            flags: s.cel_flags,
            pre0: s.cel_pre0,
            pre1: s.cel_pre1,
            cel_ctl0: s.cel_ctl0,
            ppmpc: s.ppmpc,
            regctl: s.regctl,
            src_x: s.cel_src_x,
            src_y: s.cel_src_y,
            quad_x: s.cel_quad_x,
            quad_y: s.cel_quad_y,
            active_effect: s.cel_effect,
            ready_at: s.cel_ready_at,
        }
    }

    /// Passive view of the pixel the engine is about to write, for the draw
    /// list (ADR-0044). It reads state only and is meant to be taken before
    /// the write beat commits, while the sample and the dot are still latched.
    ///
    /// - `flat` is the test the engine itself makes before a pixel: the PIXC
    ///   half selected for this sample reads no framebuffer pixel.
    /// - `spread` also needs both windings enabled and no `MARIA` point fill,
    ///   so that no part of the outline can be culled.
    #[must_use]
    pub fn peek_cel_draw(&self) -> CelDraw {
        let s = &self.state;
        let decoded = self.decode_sample_raw(s.cel_cur_pixel);
        let flat = !pixc_needs_fb(s.cel_flags, s.ppmpc, decoded.pos_v);
        let both = ccb_flags::ACW | ccb_flags::ACCW;
        let whole = (s.cel_flags & ccb_flags::MARIA) == 0 && (s.cel_flags & both) == both;
        let (clip_x, clip_y) = self.clip_bounds();
        let [_, stride, ..] = s.regctl[0].to_le_bytes();
        CelDraw {
            target: Target {
                surface: s.regctl[3] & CEL_ADDR_MASK,
                width: u16::try_from(decode_regctl0_width(stride)).unwrap_or(u16::MAX),
                height: clip_y.saturating_add(1),
                clip: [clip_x, clip_y],
                frac_bits: 20,
            },
            quad: Quad {
                corners: self.sample_corners().map(|(x, y)| [x, y]),
                flat,
                spread: flat && whole,
            },
            dot: [s.cel_quad_x, s.cel_quad_y],
        }
    }

    /// Reports whether the CEL engine is currently running (`Status.SPRON`).
    #[must_use]
    pub const fn cel_busy(&self) -> bool {
        (self.state.status & cel_status::SPRON) != 0
    }

    /// Reports whether the CEL engine is paused at a CCB boundary (`Status.SPRPAU`).
    #[must_use]
    pub const fn cel_paused(&self) -> bool {
        (self.state.status & cel_status::SPRPAU) != 0
    }

    /// Reports whether the CEL state machine is in a non-idle phase.
    #[must_use]
    pub const fn cel_active(&self) -> bool {
        !matches!(self.state.cel_phase, CelPhase::Idle)
    }

    /// Passive read-only view of MADAM's 32-entry 16-bit PLUT / PIP palette.
    #[must_use]
    pub const fn plut(&self) -> &[u16; 32] {
        &self.state.plut
    }

    /// Effective corner-engine pairing mode of the active or most recent CCB.
    #[must_use]
    pub const fn corner_engine_mode(&self) -> CelCornerEngineMode {
        cel_corner_engine_mode(self.state.cel_flags, self.state.cel_pre1)
    }

    /// Handles a CPU write to `SPRSTRT` (`0x0100`).
    ///
    /// Per spec note 10, `SPRSTRT` is ignored while `SPRON` is already set.
    pub(crate) fn write_sprstrt(&mut self) {
        if (self.state.status & cel_status::SPRON) != 0 {
            return;
        }
        self.state.status &= !(cel_status::SPRPAU | cel_status::SPREND);
        self.state.status |= cel_status::SPRON;
        let head = self.state.dma_stack[DMA_CEL_NEXT_INDEX] & CEL_ADDR_MASK;
        self.clear_cel_transient();
        self.state.cel_ccb_addr = head;
        self.state.cel_next_ccb = head;
        self.state.dma_stack[DMA_CEL_CUR_INDEX] = head;
        self.state.cel_phase = CelPhase::FetchCcb;
    }

    /// Handles a CPU write to `SPRSTOP` (`0x0104`), discarding in-flight work and pointers.
    pub(crate) fn write_sprstop(&mut self) {
        self.state.status &= !(cel_status::SPRON | cel_status::SPRPAU);
        self.clear_cel_transient();
        self.state.cel_phase = CelPhase::Idle;
        self.state.cel_ccb_addr = 0;
        self.state.cel_next_ccb = 0;
        self.state.cel_source_ptr = 0;
        for idx in DMA_CEL_CUR_INDEX..=DMA_CEL_FETCH_B_CNT_INDEX {
            self.state.dma_stack[idx] = 0;
        }
    }

    /// Handles a CPU write to `SPRCNTU` (`0x0108`), clearing pause and resuming from `NEXTCCB`.
    pub(crate) fn write_sprcntu(&mut self) {
        if (self.state.status & cel_status::SPRPAU) != 0 {
            self.state.status &= !(cel_status::SPRPAU | cel_status::SPREND);
            self.state.status |= cel_status::SPRON;
            let next = self.state.dma_stack[DMA_CEL_NEXT_INDEX] & CEL_ADDR_MASK;
            self.clear_cel_transient();
            self.state.cel_ccb_addr = next;
            self.state.cel_next_ccb = next;
            self.state.dma_stack[DMA_CEL_CUR_INDEX] = next;
            self.state.cel_phase = CelPhase::FetchCcb;
        }
    }

    /// Handles a CPU write to `SPRPAUS` (`0x010C`), latching pause for the next CCB boundary.
    pub(crate) fn write_sprpaus(&mut self) {
        self.state.status |= cel_status::SPRPRQ;
    }

    /// Halts in-flight CEL work on software reset while preserving registers and DMA stack.
    pub(crate) fn reset_cel_for_soft_reset(&mut self) {
        self.state.status &= !(cel_status::SPRON | cel_status::SPRPAU | cel_status::SPRPAUS);
        self.clear_cel_transient();
        self.state.cel_phase = CelPhase::Idle;
    }

    fn clear_cel_transient(&mut self) {
        self.state.cel_effect = None;
        self.state.cel_ready_at = 0;
        self.state.cel_src_x = 0;
        self.state.cel_src_y = 0;
        self.state.cel_quad_x = 0;
        self.state.cel_quad_x_end = 0;
        self.state.cel_quad_y = 0;
        self.state.cel_quad_y_end = 0;
        self.state.cel_cur_pixel = 0;
        self.state.cel_pending_addr = 0;
        self.state.cel_pending_pixel = 0;
        self.state.cel_burst_count = 0;
        self.state.cel_rmw_state = CelRmwState::None;
        self.state.cel_rendered_any = false;
        self.clear_cel_packed_transient();
    }

    fn clear_cel_packed_transient(&mut self) {
        self.state.cel_pkt_mode = CelPacketMode::Inactive;
        self.state.cel_pkt_row_addr = 0;
        self.state.cel_pkt_bit_pos = 0;
        self.state.cel_pkt_row_bits = 0;
        self.state.cel_pkt_rem = 0;
        self.state.cel_pkt_skip_rem = 0;
        self.state.cel_pkt_sample = 0;
    }

    fn enter_end_ccb(&mut self, ready_at: u64) {
        self.clear_cel_packed_transient();
        self.state.cel_rmw_state = CelRmwState::None;
        self.state.cel_phase = CelPhase::EndCcb;
        self.state.cel_ready_at = ready_at;
    }

    /// Commits a held CEL RAM beat whose effect edge equals `at`.
    ///
    /// When `fetch_log` is `Some`, every 32-bit word read during a CCB fetch is
    /// recorded for `OBSERVED` probes; `Play` mode passes `None` for zero overhead.
    ///
    #[must_use]
    pub fn commit_cel(
        &mut self,
        at: u64,
        bus_period: u64,
        dram: &mut MemBlock,
        vram: &mut MemBlock,
        fetch_log: Option<&mut [CelFetchWord; MAX_CEL_FETCH_WORDS]>,
    ) -> CelCommitOutcome {
        self.commit_cel_with_range_check::<false>(at, bus_period, dram, vram, fetch_log)
            .0
    }

    /// Commit a CEL beat, optionally reporting the first unfitted RAM address
    /// used by the CCB fetch or named by one of its live pointers.
    #[must_use]
    #[inline]
    pub fn commit_cel_with_range_check<const CHECK: bool>(
        &mut self,
        at: u64,
        bus_period: u64,
        dram: &mut MemBlock,
        vram: &mut MemBlock,
        fetch_log: Option<&mut [CelFetchWord; MAX_CEL_FETCH_WORDS]>,
    ) -> (CelCommitOutcome, Option<u32>) {
        if self.state.cel_effect != Some(at) {
            return (CelCommitOutcome::None, None);
        }
        self.state.cel_effect = None;
        match self.state.cel_phase {
            CelPhase::FetchCcb => {
                let (rec, missing) = self.commit_ccb_fetch::<CHECK>(
                    at,
                    bus_period,
                    CelRam::new(self.ram_layout(), dram, vram),
                    fetch_log,
                );
                (CelCommitOutcome::FetchedCcb(rec), missing)
            }
            CelPhase::ScanPixel => {
                if self.state.cel_rmw_state == CelRmwState::ReadingFb {
                    let rd = self.commit_fb_read(
                        at,
                        bus_period,
                        CelRam::new(self.ram_layout(), dram, vram),
                    );
                    (CelCommitOutcome::ReadFbPixel(rd), None)
                } else {
                    let outcome = self
                        .commit_pixel_write(at, bus_period, dram, vram)
                        .map_or(CelCommitOutcome::None, CelCommitOutcome::WrotePixel);
                    (outcome, None)
                }
            }
            CelPhase::Idle | CelPhase::SetupWait | CelPhase::EndCcb => {
                (CelCommitOutcome::None, None)
            }
        }
    }

    /// Advances non-RAM-port CEL transitions due at or before `at`
    /// (`SetupWait`, empty-head `FetchCcb`, and `EndCcb`).
    #[must_use]
    pub fn advance_cel_internal(&mut self, at: u64) -> Option<CelEndRecord> {
        self.advance_cel_internal_with_fiq(at, false)
    }

    /// Advances a CEL edge with the board's CLIO FIQ level at the boundary.
    #[must_use]
    pub fn advance_cel_internal_with_fiq(&mut self, at: u64, fiq: bool) -> Option<CelEndRecord> {
        if self.state.cel_effect.is_some() || at < self.state.cel_ready_at {
            return None;
        }
        match self.state.cel_phase {
            CelPhase::FetchCcb if self.state.cel_ccb_addr == 0 => {
                self.state.cel_flags |= ccb_flags::LAST;
                self.state.cel_next_ccb = 0;
                Some(self.finish_ccb(at, fiq))
            }
            CelPhase::SetupWait => self.enter_scan_or_end(at, fiq),
            CelPhase::EndCcb => Some(self.finish_ccb(at, fiq)),
            CelPhase::Idle | CelPhase::FetchCcb | CelPhase::ScanPixel => None,
        }
    }

    /// Arbitrates and grants the next CEL RAM beat when the physical RAM port is
    /// free at `at`, or advances one non-writing pipeline step (transparent/clipped
    /// sample, `ALSC` row skip, or `TWD`/row exhaustion).
    ///
    /// Returns `true` if a RAM beat (`cel_effect`) was granted at `at`.
    #[must_use]
    pub fn grant_cel(
        &mut self,
        at: u64,
        bus_period: u64,
        dram: &MemBlock,
        vram: &MemBlock,
        yield_to_cpu: bool,
    ) -> bool {
        if self.state.active_dma_effect().is_some() || at < self.state.cel_ready_at {
            return false;
        }
        if matches!(
            self.state.cel_phase,
            CelPhase::Idle | CelPhase::SetupWait | CelPhase::EndCcb
        ) {
            return false;
        }
        if yield_to_cpu {
            self.state.cel_ready_at = at.saturating_add(bus_period).min(u64::MAX - 1);
            self.state.cel_burst_count = 0;
            return false;
        }
        match self.state.cel_phase {
            CelPhase::FetchCcb => {
                if self.state.cel_ccb_addr == 0 {
                    return false;
                }
                let effect = at.saturating_add(self.cel_timing.ccb_fetch_ticks(bus_period));
                if effect == u64::MAX {
                    return false;
                }
                self.state.cel_effect = Some(effect);
                true
            }
            CelPhase::ScanPixel => {
                self.step_scan_pixel(at, bus_period, CelRam::new(self.ram_layout(), dram, vram))
            }
            CelPhase::Idle | CelPhase::SetupWait | CelPhase::EndCcb => false,
        }
    }

    /// Delays the engine for CPU bus cycles of `cycle` ticks, for a schedule
    /// that does not run the CPU beside it. After a full burst the CPU takes
    /// one cycle. In a pause between pixels it takes the bus until the first
    /// end of a cycle at which the engine is ready, unless it is `idle`. Most
    /// steps have neither, so `idle` is asked only in a pause.
    #[inline]
    pub fn yield_cel_to_cpu(&mut self, at: u64, cycle: u64, idle: impl FnOnce() -> bool) {
        let state = &mut self.state;
        let pause = state.cel_ready_at.saturating_sub(at);
        let burst = state.cel_burst_count >= CEL_BURST_MAX;
        if pause == 0 && !burst || state.cel_phase != CelPhase::ScanPixel {
            return;
        }
        if pause != 0 && idle() {
            return;
        }
        if burst {
            state.cel_burst_count = 0;
        }
        let cycles = pause.div_ceil(cycle).max(1);
        state.cel_ready_at = at.saturating_add(cycles * cycle).min(u64::MAX - 1);
    }

    fn commit_ccb_fetch<const CHECK: bool>(
        &mut self,
        at: u64,
        bus_period: u64,
        ram: CelRam<'_>,
        fetch_log: Option<&mut [CelFetchWord; MAX_CEL_FETCH_WORDS]>,
    ) -> (CelFetchRecord, Option<u32>) {
        let ccb_addr = self.state.cel_ccb_addr;
        let grant = at.saturating_sub(self.cel_timing.ccb_fetch_ticks(bus_period));
        let mut reader = CcbReader::<CHECK>::new(ram, fetch_log);

        let Some(flags) = reader.read(ccb_addr) else {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.state.cel_flags = ccb_flags::SKIP | ccb_flags::LAST;
            self.state.cel_next_ccb = 0;
            self.enter_end_ccb(at);
            let seq = self.next_cel_seq();
            return (
                CelFetchRecord {
                    seq,
                    ccb_addr,
                    next_ccb: 0,
                    flags: self.state.cel_flags,
                    grant,
                    word_count: reader.count,
                },
                reader.missing,
            );
        };

        let raw_next = reader.read_or_zero(ccb_addr.wrapping_add(4));
        let raw_src = reader.read_or_zero(ccb_addr.wrapping_add(8));
        let raw_plut = reader.read_or_zero(ccb_addr.wrapping_add(12));
        let raw_x = reader.read_or_zero(ccb_addr.wrapping_add(16));
        let raw_y = reader.read_or_zero(ccb_addr.wrapping_add(20));

        let next_ccb = resolve_ccb_ptr(
            ccb_addr.wrapping_add(8),
            raw_next,
            flags & ccb_flags::NPABS != 0,
        );
        let source_ptr = resolve_ccb_ptr(
            ccb_addr.wrapping_add(12),
            raw_src,
            flags & ccb_flags::SPABS != 0,
        );
        let plut_ptr = resolve_ccb_ptr(
            ccb_addr.wrapping_add(16),
            raw_plut,
            flags & ccb_flags::PPABS != 0,
        );

        self.state.cel_flags = flags;
        self.state.cel_next_ccb = next_ccb;
        self.state.dma_stack[DMA_CEL_CUR_INDEX] = ccb_addr;
        self.state.dma_stack[DMA_CEL_NEXT_INDEX] = next_ccb;
        self.state.dma_stack[DMA_CEL_PLUT_INDEX] = plut_ptr;
        self.state.dma_stack[DMA_CEL_SRC_INDEX] = source_ptr;

        if (flags & ccb_flags::SKIP) == 0 && (flags & ccb_flags::YOXY) != 0 {
            let (pos_int, pos_frac) = pack_q16_pair(raw_x, raw_y);
            self.state.cel_geom[0] = pos_int;
            self.state.cel_geom[1] = pos_frac;
        }

        let plut_words = self.load_ccb_optional_and_plut(
            ccb_addr.wrapping_add(24),
            flags,
            source_ptr,
            plut_ptr,
            &mut reader,
        );

        if CHECK {
            // Null pointers use the existing termination/empty-source paths.
            // LAST and SKIP make the next and source pointers inert respectively.
            if flags & ccb_flags::LAST == 0 {
                reader.check_pointer(next_ccb);
            }
            if flags & ccb_flags::SKIP == 0 {
                reader.check_pointer(self.state.cel_source_ptr);
            }
        }

        let rem_ticks = self
            .cel_timing
            .ccb_setup_remainder_ticks(bus_period, plut_words);
        self.state.cel_ready_at = at.saturating_add(rem_ticks).min(u64::MAX - 1);
        self.state.cel_phase = CelPhase::SetupWait;
        let seq = self.next_cel_seq();

        (
            CelFetchRecord {
                seq,
                ccb_addr,
                next_ccb,
                flags,
                grant,
                word_count: reader.count,
            },
            reader.missing,
        )
    }

    fn load_ccb_optional_and_plut<const CHECK: bool>(
        &mut self,
        mut cursor: u32,
        flags: u32,
        source_ptr: u32,
        plut_ptr: u32,
        reader: &mut CcbReader<'_, CHECK>,
    ) -> u64 {
        let skipped = (flags & ccb_flags::SKIP) != 0;
        if (flags & ccb_flags::LDSIZE) != 0 {
            (self.state.cel_geom[4], self.state.cel_geom[5]) = pack_q16_pair(
                reader.read_or_zero(cursor),
                reader.read_or_zero(cursor.wrapping_add(4)),
            );
            let vd_x = reader.read_or_zero(cursor.wrapping_add(8));
            let vd_y = reader.read_or_zero(cursor.wrapping_add(12));
            let (vd_int, vd_frac) = pack_q16_pair(vd_x, vd_y);
            self.state.cel_geom[2] = vd_int;
            self.state.cel_geom[3] = vd_frac;
            cursor = cursor.wrapping_add(16);
        }
        if (flags & ccb_flags::LDPRS) != 0 {
            (self.state.cel_geom[6], self.state.cel_geom[7]) = pack_q16_pair(
                reader.read_or_zero(cursor),
                reader.read_or_zero(cursor.wrapping_add(4)),
            );
            cursor = cursor.wrapping_add(8);
        }
        if (flags & ccb_flags::LDPPMP) != 0 {
            self.state.ppmpc = reader.read_or_zero(cursor);
            cursor = cursor.wrapping_add(4);
        }

        let packed = (flags & ccb_flags::PACKED) != 0;
        let mut data_ptr = source_ptr;
        if (flags & ccb_flags::CCBPRE) != 0 {
            self.state.cel_pre0 = reader.read_or_zero(cursor);
            if !packed {
                self.state.cel_pre1 = reader.read_or_zero(cursor.wrapping_add(4));
            }
        } else if !skipped && source_ptr != 0 {
            if let Some(pre0) = reader.read(source_ptr) {
                self.state.cel_pre0 = pre0;
                data_ptr = source_ptr.wrapping_add(4) & CEL_ADDR_MASK;
                if !packed {
                    if let Some(pre1) = reader.read(data_ptr) {
                        self.state.cel_pre1 = pre1;
                    }
                    data_ptr = data_ptr.wrapping_add(4) & CEL_ADDR_MASK;
                }
            } else {
                self.record_priv_fault(PRIV_CEL_RANGE);
            }
        }
        self.state.cel_source_ptr = data_ptr;
        self.state.dma_stack[DMA_CEL_FETCH_A_ADDR_INDEX] = data_ptr;
        self.state.dma_stack[DMA_CEL_FETCH_A_CNT_INDEX] = 0;

        self.load_ccb_plut(flags, plut_ptr, reader)
    }

    fn load_ccb_plut<const CHECK: bool>(
        &mut self,
        flags: u32,
        plut_ptr: u32,
        reader: &mut CcbReader<'_, CHECK>,
    ) -> u64 {
        if (flags & ccb_flags::LDPLUT) == 0 || plut_ptr == 0 {
            return 0;
        }
        let words = plut_word_count(self.state.cel_pre0 & PRE0_BPP_MASK);
        for idx in 0..words {
            let addr = plut_ptr.wrapping_add(u32::try_from(idx * 4).unwrap_or(0));
            if let Some(word) = reader.read(addr) {
                let [b3, b2, b1, b0] = word.to_be_bytes();
                self.state.plut[idx * 2] = u16::from_be_bytes([b3, b2]);
                self.state.plut[idx * 2 + 1] = u16::from_be_bytes([b1, b0]);
            } else {
                self.record_priv_fault(PRIV_CEL_RANGE);
                break;
            }
        }
        u64::try_from(words).unwrap_or(0)
    }

    fn enter_scan_or_end(&mut self, at: u64, fiq: bool) -> Option<CelEndRecord> {
        let flags = self.state.cel_flags;
        let pre0 = self.state.cel_pre0;
        let pre1 = self.state.cel_pre1;

        let skipped = (flags & ccb_flags::SKIP) != 0;
        let packed = (flags & ccb_flags::PACKED) != 0;
        let supported_format = is_supported_format(pre0);
        let winding_enabled = (flags & (ccb_flags::ACW | ccb_flags::ACCW)) != 0;

        if skipped || !supported_format || !winding_enabled || self.state.cel_source_ptr == 0 {
            return Some(self.finish_ccb(at, fiq));
        }

        let total_rows = total_source_rows(flags, pre0, pre1);
        if total_rows == 0 || (!packed && retained_row_width(pre0, pre1) == 0) {
            return Some(self.finish_ccb(at, fiq));
        }

        let (pos_x, pos_y) = unpack_q16_pair(self.state.cel_geom[0], self.state.cel_geom[1]);
        let (hd_x, hd_y) = unpack_q16_pair(self.state.cel_geom[4], self.state.cel_geom[5]);

        self.state.cel_row_ox = i64::from(pos_x) << 4;
        self.state.cel_row_oy = i64::from(pos_y) << 4;
        self.state.cel_row_dx = i64::from(hd_x);
        self.state.cel_row_dy = i64::from(hd_y);

        // Entire-CEL super-clipping (ACSC, gated by CCOBCTL0.ASCALL; bypassed on LRFORM per spec).
        if self.is_cel_super_clipped() {
            return Some(self.finish_ccb(at, fiq));
        }

        self.state.cel_src_y = 0;
        self.state.cel_src_x = 0;
        self.state.cel_quad_x = 0;
        self.state.cel_quad_x_end = 0;
        self.state.cel_quad_y = 0;
        self.state.cel_quad_y_end = 0;
        self.state.cel_cur_pixel = 0;
        self.state.cel_burst_count = 0;
        self.state.cel_rendered_any = false;
        self.clear_cel_packed_transient();
        if packed {
            self.state.cel_pkt_mode = CelPacketMode::NeedRowHeader;
            self.state.cel_pkt_row_addr = self.state.cel_source_ptr;
        }
        self.state.cel_phase = CelPhase::ScanPixel;
        None
    }

    fn step_scan_pixel(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        if self.state.cel_rmw_state == CelRmwState::WriteReady {
            return self.grant_rmw_write(at, bus_period);
        }
        let total_rows = total_source_rows(
            self.state.cel_flags,
            self.state.cel_pre0,
            self.state.cel_pre1,
        );
        if self.state.cel_src_y >= total_rows {
            self.enter_end_ccb(at);
            return false;
        }

        if self.advance_active_quad_to_next_pixel() {
            let decoded = self.decode_sample_raw(self.state.cel_cur_pixel);
            return self.stage_current_quad_pixel(decoded, at, bus_period);
        }
        if self.state.cel_src_y >= total_rows {
            self.enter_end_ccb(at);
            return false;
        }
        if self.state.cel_src_x == 0
            && self.state.cel_quad_y_end == 0
            && self.is_cel_super_clipped()
        {
            self.enter_end_ccb(at);
            return false;
        }

        if (self.state.cel_flags & ccb_flags::PACKED) != 0 {
            self.step_packed_scan(at, bus_period, ram)
        } else {
            self.step_unpacked_scan(at, bus_period, ram)
        }
    }

    fn step_unpacked_scan(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        let Some(raw) = self.read_unpacked_sample(ram) else {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.advance_source_sample();
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            return false;
        };
        self.process_decoded_sample(raw, at, bus_period)
    }

    fn step_packed_scan(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        match self.state.cel_pkt_mode {
            CelPacketMode::NeedRowHeader => self.step_packed_row_header(at, bus_period, ram),
            CelPacketMode::NeedPacket => self.step_packed_opcode(at, bus_period, ram),
            CelPacketMode::Literal | CelPacketMode::Repeat => {
                self.step_packed_sample(at, bus_period, ram)
            }
            CelPacketMode::Inactive => {
                self.enter_end_ccb(at);
                false
            }
        }
    }

    fn step_packed_row_header(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        let bpp = self.state.cel_pre0 & PRE0_BPP_MASK;
        let row_addr = self.state.cel_pkt_row_addr;
        let header = if bpp >= BPP_8 {
            read_ram_halfword(row_addr, ram).map(|h| (u32::from(h & 0x03FF), 16u16))
        } else {
            read_ram_byte(row_addr, ram).map(|b| (u32::from(b), 8u16))
        };
        let Some((woffset, start_bit)) = header else {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.enter_end_ccb(at);
            return false;
        };
        let row_bits = u16::try_from((woffset + 2) * 32).unwrap_or(MAX_PACKED_ROW_BITS);
        self.state.cel_pkt_row_bits = row_bits;
        self.state.cel_pkt_bit_pos = start_bit;
        self.state.cel_pkt_rem = 0;
        self.state.cel_pkt_skip_rem = ((self.state.cel_pre0 >> 24) & 0x0F).to_le_bytes()[0];
        self.state.cel_pkt_sample = 0;
        self.state.cel_pkt_mode = CelPacketMode::NeedPacket;
        self.state.dma_stack[DMA_CEL_FETCH_A_ADDR_INDEX] = row_addr;
        self.state.dma_stack[DMA_CEL_FETCH_A_CNT_INDEX] = (woffset + 2) * 4;
        self.charge_pipeline(at, bus_period, CEL_PACKED_ROW_HDR_B_TICKS);
        false
    }

    fn step_packed_opcode(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        if self.state.cel_src_x >= MAX_CEL_EXTENT {
            self.finish_packed_row(at, bus_period);
            return false;
        }
        let row_addr = self.state.cel_pkt_row_addr;
        let row_bits = u32::from(self.state.cel_pkt_row_bits);
        let mut bit_pos = u32::from(self.state.cel_pkt_bit_pos);
        if bit_pos + 2 > row_bits {
            self.finish_packed_row(at, bus_period);
            return false;
        }
        let Some(opcode) = read_ram_bits(row_addr, bit_pos, 2, ram) else {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.finish_packed_row(at, bus_period);
            return false;
        };
        bit_pos += 2;
        if opcode == 0 {
            self.finish_packed_row(at, bus_period);
            return false;
        }
        if bit_pos + 6 > row_bits {
            self.finish_packed_row(at, bus_period);
            return false;
        }
        let Some(cnt_m1) = read_ram_bits(row_addr, bit_pos, 6, ram) else {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.finish_packed_row(at, bus_period);
            return false;
        };
        bit_pos += 6;
        let count = cnt_m1.to_le_bytes()[0] + 1;

        match opcode {
            2 => {
                // Explicit transparent run (`10`): bypasses PIXC/BGND and advances X.
                self.state.cel_pkt_bit_pos = u16::try_from(bit_pos).unwrap_or(MAX_PACKED_ROW_BITS);
                let skip = self.state.cel_pkt_skip_rem;
                let discarded = count.min(skip);
                self.state.cel_pkt_skip_rem = skip - discarded;
                let advance = u16::from(count - discarded);
                self.state.cel_src_x = self.state.cel_src_x.saturating_add(advance);
                if self.state.cel_src_x >= MAX_CEL_EXTENT {
                    self.finish_packed_row(at, bus_period);
                } else {
                    self.charge_pipeline(at, bus_period, CEL_PACKED_TRANSPARENT_PKT_B_TICKS);
                }
            }
            1 => {
                self.state.cel_pkt_bit_pos = u16::try_from(bit_pos).unwrap_or(MAX_PACKED_ROW_BITS);
                self.state.cel_pkt_mode = CelPacketMode::Literal;
                self.state.cel_pkt_rem = count;
                self.state.cel_pkt_sample = 0;
                self.charge_pipeline(at, bus_period, CEL_PACKED_PKT_HDR_B_TICKS);
            }
            _ => {
                let Some(bits) = bpp_bit_width(self.state.cel_pre0 & PRE0_BPP_MASK) else {
                    self.finish_packed_row(at, bus_period);
                    return false;
                };
                if bit_pos + u32::from(bits) > row_bits {
                    self.finish_packed_row(at, bus_period);
                    return false;
                }
                let Some(sample) = read_ram_bits(row_addr, bit_pos, bits, ram) else {
                    self.record_priv_fault(PRIV_CEL_RANGE);
                    self.finish_packed_row(at, bus_period);
                    return false;
                };
                bit_pos += u32::from(bits);
                self.state.cel_pkt_bit_pos = u16::try_from(bit_pos).unwrap_or(MAX_PACKED_ROW_BITS);
                self.state.cel_pkt_mode = CelPacketMode::Repeat;
                self.state.cel_pkt_rem = count;
                self.state.cel_pkt_sample = sample;
                self.charge_pipeline(at, bus_period, CEL_PACKED_PKT_HDR_B_TICKS);
            }
        }
        false
    }

    fn step_packed_sample(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> bool {
        if self.state.cel_src_x >= MAX_CEL_EXTENT {
            self.finish_packed_row(at, bus_period);
            return false;
        }
        let raw = if self.state.cel_pkt_mode == CelPacketMode::Literal {
            let Some(bits) = bpp_bit_width(self.state.cel_pre0 & PRE0_BPP_MASK) else {
                self.finish_packed_row(at, bus_period);
                return false;
            };
            let bit_pos = u32::from(self.state.cel_pkt_bit_pos);
            if bit_pos + u32::from(bits) > u32::from(self.state.cel_pkt_row_bits) {
                self.finish_packed_row(at, bus_period);
                return false;
            }
            let Some(sample) = read_ram_bits(self.state.cel_pkt_row_addr, bit_pos, bits, ram)
            else {
                self.record_priv_fault(PRIV_CEL_RANGE);
                self.finish_packed_row(at, bus_period);
                return false;
            };
            self.state.cel_pkt_bit_pos =
                u16::try_from(bit_pos + u32::from(bits)).unwrap_or(MAX_PACKED_ROW_BITS);
            sample
        } else {
            self.state.cel_pkt_sample
        };

        self.state.cel_pkt_rem = self.state.cel_pkt_rem.saturating_sub(1);
        if self.state.cel_pkt_rem == 0 {
            self.state.cel_pkt_mode = CelPacketMode::NeedPacket;
            self.state.cel_pkt_sample = 0;
        }
        if self.state.cel_pkt_skip_rem > 0 {
            self.state.cel_pkt_skip_rem -= 1;
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            return false;
        }
        self.process_decoded_sample(raw, at, bus_period)
    }

    fn finish_packed_row(&mut self, at: u64, bus_period: u64) {
        self.advance_source_row();
        let total_rows = total_source_rows(
            self.state.cel_flags,
            self.state.cel_pre0,
            self.state.cel_pre1,
        );
        let ready = at
            .saturating_add(
                self.cel_timing
                    .pipeline_charge_ticks(bus_period, CEL_PACKED_EOL_B_TICKS),
            )
            .min(u64::MAX - 1);
        if self.state.cel_src_y >= total_rows {
            self.enter_end_ccb(ready);
        } else {
            self.state.cel_ready_at = ready;
        }
    }

    fn process_decoded_sample(&mut self, raw: u16, at: u64, bus_period: u64) -> bool {
        let Some(decoded) = self.decode_sample(raw) else {
            // Decoded RGB zero with BGND clear: transparent pixel (spec note 10).
            self.advance_source_sample();
            self.charge_pipeline(at, bus_period, CEL_TRANSPARENT_B_TICKS);
            return false;
        };

        let corners = self.sample_corners();
        let (clip_x, clip_y) = self.clip_bounds();
        if self.is_line_super_clipped(corners, clip_x, clip_y) {
            self.advance_source_row();
            let total_rows = total_source_rows(
                self.state.cel_flags,
                self.state.cel_pre0,
                self.state.cel_pre1,
            );
            let ready = at
                .saturating_add(
                    self.cel_timing
                        .pipeline_charge_ticks(bus_period, CEL_CLIPPED_B_TICKS),
                )
                .min(u64::MAX - 1);
            if self.state.cel_src_y >= total_rows {
                self.enter_end_ccb(ready);
            } else {
                self.state.cel_ready_at = ready;
            }
            return false;
        }

        self.state.cel_cur_pixel = raw;
        self.begin_sample_quad(decoded, corners, (clip_x, clip_y), at, bus_period)
    }

    fn is_cel_super_clipped(&self) -> bool {
        let flags = self.state.cel_flags;
        let ascall = (self.state.cel_ctl0 & cel_ctl0::ASCALL) != 0;
        let lrform = is_lrform(flags, self.state.cel_pre1);
        if !ascall || lrform || (flags & ccb_flags::ACSC) == 0 {
            return false;
        }
        let (clip_x, clip_y) = self.clip_bounds();
        let (vd_x, vd_y) = unpack_q16_pair(self.state.cel_geom[2], self.state.cel_geom[3]);
        let (dd_x, dd_y) = unpack_q16_pair(self.state.cel_geom[6], self.state.cel_geom[7]);
        let (dd_x, dd_y) = (i64::from(dd_x), i64::from(dd_y));
        let [x_drift, y_drift] = [vd_x, vd_y].map(|step| i64::from(step) << 4);
        let ox = self.state.cel_row_ox;
        let oy = self.state.cel_row_oy;
        let dx = self.state.cel_row_dx;
        let dy = self.state.cel_row_dy;
        let super_x = (ox < 0 && dx <= 0 && x_drift <= 0 && dd_x <= 0)
            || ((ox >> 20) > i64::from(clip_x) && dx >= 0 && x_drift >= 0 && dd_x >= 0);
        let super_y = (oy < 0 && dy <= 0 && y_drift <= 0 && dd_y <= 0)
            || ((oy >> 20) > i64::from(clip_y) && dy >= 0 && y_drift >= 0 && dd_y >= 0);
        super_x || super_y
    }

    fn is_line_super_clipped(&self, corners: [(i64, i64); 4], clip_x: u16, clip_y: u16) -> bool {
        let ascall = (self.state.cel_ctl0 & cel_ctl0::ASCALL) != 0;
        let lrform = is_lrform(self.state.cel_flags, self.state.cel_pre1);
        if !ascall || lrform || (self.state.cel_flags & ccb_flags::ALSC) == 0 {
            return false;
        }
        let (dd_x, dd_y) = unpack_q16_pair(self.state.cel_geom[6], self.state.cel_geom[7]);
        let next_horizontal_step = self.state.cel_row_dx + i64::from(dd_x);
        let next_vertical_step = self.state.cel_row_dy + i64::from(dd_y);
        let out_left = corners[0].0 < 0
            && corners[3].0 < 0
            && self.state.cel_row_dx <= 0
            && next_horizontal_step <= 0;
        let out_right = (corners[0].0 >> 20) > i64::from(clip_x)
            && (corners[3].0 >> 20) > i64::from(clip_x)
            && self.state.cel_row_dx >= 0
            && next_horizontal_step >= 0;
        let out_top = corners[0].1 < 0
            && corners[3].1 < 0
            && self.state.cel_row_dy <= 0
            && next_vertical_step <= 0;
        let out_bottom = (corners[0].1 >> 20) > i64::from(clip_y)
            && (corners[3].1 >> 20) > i64::from(clip_y)
            && self.state.cel_row_dy >= 0
            && next_vertical_step >= 0;
        out_left || out_right || out_top || out_bottom
    }

    fn begin_sample_quad(
        &mut self,
        decoded: DecodedPixel,
        corners: [(i64, i64); 4],
        (clip_x, clip_y): (u16, u16),
        at: u64,
        bus_period: u64,
    ) -> bool {
        self.shape_moved = false;
        if (self.state.cel_flags & ccb_flags::MARIA) != 0 {
            let px = corners[0].0 >> 20;
            let py = corners[0].1 >> 20;
            if px >= 0 && px <= i64::from(clip_x) && py >= 0 && py <= i64::from(clip_y) {
                let x = u16::try_from(px).unwrap_or(0);
                let y = u16::try_from(py).unwrap_or(0);
                self.state.cel_quad_y = y;
                self.state.cel_quad_y_end = y + 1;
                self.state.cel_quad_x = x;
                self.state.cel_quad_x_end = x + 1;
                self.state.cel_rendered_any = true;
                return self.stage_current_quad_pixel(decoded, at, bus_period);
            }
            self.advance_source_sample();
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            return false;
        }

        let y_min_fp = corners[0]
            .1
            .min(corners[1].1)
            .min(corners[2].1)
            .min(corners[3].1);
        let y_max_fp = corners[0]
            .1
            .max(corners[1].1)
            .max(corners[2].1)
            .max(corners[3].1);
        let y_start = ceil_q20(y_min_fp).max(0);
        let y_end = ceil_q20(y_max_fp).min(i64::from(clip_y) + 1);
        if y_start >= y_end {
            self.advance_source_sample();
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            return false;
        }

        self.state.cel_quad_y = u16::try_from(y_start).unwrap_or(0);
        self.state.cel_quad_y_end = u16::try_from(y_end).unwrap_or(0);
        self.state.cel_quad_x = 0;
        self.state.cel_quad_x_end = 0;

        let flags = self.state.cel_flags;
        let first = !self.state.cel_rendered_any && flags & ccb_flags::TWD != 0;
        let winding_mask = ccb_flags::ACW | ccb_flags::ACCW;
        let scan_flags = if first { flags | winding_mask } else { flags };
        if let Some(winding) = self.find_scanline_span(corners, clip_x, scan_flags) {
            if flags & winding == 0 {
                self.enter_end_ccb(at);
                return false;
            }
            self.state.cel_rendered_any = true;
            self.stage_current_quad_pixel(decoded, at, bus_period)
        } else {
            self.advance_source_sample();
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            false
        }
    }

    fn advance_active_quad_to_next_pixel(&mut self) -> bool {
        if self.state.cel_quad_x < self.state.cel_quad_x_end {
            return true;
        }
        if self.state.cel_quad_y_end == 0 {
            return false;
        }
        let corners = self.sample_corners();
        let (clip_x, _) = self.clip_bounds();
        if (self.state.cel_flags & ccb_flags::MARIA) == 0 && self.may_have_second_span(corners) {
            if let Some((x_lo, x_hi, _)) = scanline_next_span(
                corners,
                i64::from(self.state.cel_quad_y),
                self.state.cel_quad_x_end,
                clip_x,
                self.state.cel_flags,
            ) {
                self.state.cel_quad_x = x_lo;
                self.state.cel_quad_x_end = x_hi;
                return true;
            }
        }
        self.state.cel_quad_y = self.state.cel_quad_y.saturating_add(1);
        if self.state.cel_quad_y >= self.state.cel_quad_y_end {
            self.state.cel_quad_y = 0;
            self.state.cel_quad_y_end = 0;
            self.state.cel_quad_x = 0;
            self.state.cel_quad_x_end = 0;
            self.advance_source_sample();
            return false;
        }
        if self
            .find_scanline_span(corners, clip_x, self.state.cel_flags)
            .is_some()
        {
            true
        } else {
            self.state.cel_quad_y = 0;
            self.state.cel_quad_y_end = 0;
            self.state.cel_quad_x = 0;
            self.state.cel_quad_x_end = 0;
            self.advance_source_sample();
            false
        }
    }

    fn find_scanline_span(
        &mut self,
        corners: [(i64, i64); 4],
        clip_x: u16,
        flags: u32,
    ) -> Option<u32> {
        while self.state.cel_quad_y < self.state.cel_quad_y_end {
            let y = i64::from(self.state.cel_quad_y);
            if let Some((x_lo, x_hi, winding)) = scanline_next_span(corners, y, 0, clip_x, flags) {
                self.state.cel_quad_x = x_lo;
                self.state.cel_quad_x_end = x_hi;
                return Some(winding);
            }
            self.state.cel_quad_y += 1;
        }
        self.state.cel_quad_y = 0;
        self.state.cel_quad_y_end = 0;
        self.state.cel_quad_x = 0;
        self.state.cel_quad_x_end = 0;
        None
    }

    fn current_fb_read_addr(&self) -> u32 {
        let width_byte = (self.state.regctl[0] & 0xFF).to_le_bytes()[0];
        fb_pixel_addr(
            self.state.regctl[2],
            width_byte,
            self.state.cel_quad_x,
            self.state.cel_quad_y,
        )
    }

    fn current_fb_write_addr(&self) -> u32 {
        let width_byte = ((self.state.regctl[0] >> 8) & 0xFF).to_le_bytes()[0];
        fb_pixel_addr(
            self.state.regctl[3],
            width_byte,
            self.state.cel_quad_x,
            self.state.cel_quad_y,
        )
    }

    fn grant_rmw_write(&mut self, at: u64, bus_period: u64) -> bool {
        let effect = at.saturating_add(self.cel_timing.pixel_write_ticks(bus_period));
        if effect == u64::MAX {
            return false;
        }
        self.state.cel_rmw_state = CelRmwState::None;
        self.state.cel_effect = Some(effect);
        true
    }

    fn stage_current_quad_pixel(
        &mut self,
        decoded: DecodedPixel,
        at: u64,
        bus_period: u64,
    ) -> bool {
        let write_phys = self.current_fb_write_addr();
        if self.ram_layout().decode(write_phys).is_none() {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.step_after_pixel_commit(at);
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
            return false;
        }

        if pixc_needs_fb(self.state.cel_flags, self.state.ppmpc, decoded.pos_v) {
            let read_phys = self.current_fb_read_addr();
            if self.ram_layout().decode(read_phys).is_none() {
                self.record_priv_fault(PRIV_CEL_RANGE);
                self.step_after_pixel_commit(at);
                self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
                return false;
            }
            let effect = at.saturating_add(self.cel_timing.pixel_read_ticks(bus_period));
            if effect == u64::MAX {
                return false;
            }
            self.state.cel_rmw_state = CelRmwState::ReadingFb;
            self.state.cel_pending_addr = read_phys & CEL_HALFWORD_MASK;
            self.state.cel_pending_pixel = 0;
            self.state.cel_effect = Some(effect);
            return true;
        }

        let effect = at.saturating_add(self.cel_timing.pixel_write_ticks(bus_period));
        if effect == u64::MAX {
            return false;
        }
        let out_pixel = self.evaluate_pixc(decoded, None);
        self.state.cel_rmw_state = CelRmwState::None;
        self.state.cel_pending_addr = write_phys & CEL_HALFWORD_MASK;
        self.state.cel_pending_pixel = out_pixel;
        self.state.cel_effect = Some(effect);
        true
    }

    fn commit_fb_read(&mut self, at: u64, bus_period: u64, ram: CelRam<'_>) -> CelFbRead {
        let addr = self.state.cel_pending_addr;
        let fb_pixel = read_ram_halfword(addr, ram);
        let fb_raw = fb_pixel.unwrap_or(0);
        let decoded = self.decode_sample_raw(self.state.cel_cur_pixel);
        let out_pixel = self.evaluate_pixc(decoded, Some(fb_raw));

        self.state.cel_burst_count = self
            .state
            .cel_burst_count
            .saturating_add(1)
            .min(CEL_BURST_MAX);

        let write_phys = self.current_fb_write_addr();
        if fb_pixel.is_none() || self.ram_layout().decode(write_phys).is_none() {
            self.record_priv_fault(PRIV_CEL_RANGE);
            self.state.cel_rmw_state = CelRmwState::None;
            self.state.cel_pending_addr = 0;
            self.state.cel_pending_pixel = 0;
            self.step_after_pixel_commit(at);
            self.charge_pipeline(at, bus_period, CEL_CLIPPED_B_TICKS);
        } else {
            self.state.cel_rmw_state = CelRmwState::WriteReady;
            self.state.cel_pending_addr = write_phys & CEL_HALFWORD_MASK;
            self.state.cel_pending_pixel = out_pixel;
        }

        let grant = at.saturating_sub(self.cel_timing.pixel_read_ticks(bus_period));
        let seq = self.next_cel_seq();
        CelFbRead {
            seq,
            addr,
            pixel: fb_raw,
            grant,
        }
    }

    fn commit_pixel_write(
        &mut self,
        at: u64,
        bus_period: u64,
        dram: &mut MemBlock,
        vram: &mut MemBlock,
    ) -> Option<CelPixelCommit> {
        let addr = self.state.cel_pending_addr;
        let pixel = self.state.cel_pending_pixel;
        self.state.cel_pending_addr = 0;
        self.state.cel_pending_pixel = 0;

        let bytes = pixel.to_be_bytes();
        let written = match self.ram_layout().decode(addr) {
            Some(RamAddress::Dram(offset)) => dram.write(offset, &bytes),
            Some(RamAddress::Vram(offset)) => vram.write(offset, &bytes),
            None => false,
        };
        if !written {
            self.record_priv_fault(PRIV_CEL_RANGE);
        }

        self.state.cel_burst_count = self
            .state
            .cel_burst_count
            .saturating_add(1)
            .min(CEL_BURST_MAX);
        self.step_after_pixel_commit(at);

        let grant = at.saturating_sub(self.cel_timing.pixel_write_ticks(bus_period));
        let seq = self.next_cel_seq();
        written.then_some(CelPixelCommit {
            seq,
            addr,
            pixel,
            grant,
        })
    }

    fn step_after_pixel_commit(&mut self, at: u64) {
        self.state.cel_quad_x = self.state.cel_quad_x.saturating_add(1);
        if self.state.cel_quad_x >= self.state.cel_quad_x_end {
            let has_more_on_row = (self.state.cel_flags & ccb_flags::MARIA) == 0 && {
                let (clip_x, _) = self.clip_bounds();
                let corners = self.sample_corners();
                self.may_have_second_span(corners)
                    && scanline_next_span(
                        corners,
                        i64::from(self.state.cel_quad_y),
                        self.state.cel_quad_x_end,
                        clip_x,
                        self.state.cel_flags,
                    )
                    .is_some()
            };
            if !has_more_on_row
                && self.state.cel_quad_y.saturating_add(1) >= self.state.cel_quad_y_end
            {
                self.state.cel_quad_y = 0;
                self.state.cel_quad_y_end = 0;
                self.state.cel_quad_x = 0;
                self.state.cel_quad_x_end = 0;
                self.advance_source_sample();
                let total_rows = total_source_rows(
                    self.state.cel_flags,
                    self.state.cel_pre0,
                    self.state.cel_pre1,
                );
                if self.state.cel_src_y >= total_rows {
                    self.enter_end_ccb(at);
                }
            }
        }
    }

    fn finish_ccb(&mut self, at: u64, fiq: bool) -> CelEndRecord {
        let ccb_addr = self.state.cel_ccb_addr;
        let next_ccb = self.state.cel_next_ccb;
        let last = (self.state.cel_flags & ccb_flags::LAST) != 0 || next_ccb == 0;
        let pause_req = (self.state.status & cel_status::SPRPRQ) != 0;

        if ccb_addr != 0 && self.state.cel_flags & ccb_flags::SKIP == 0 {
            self.write_back_cel_shape();
        }
        self.clear_cel_transient();
        if last {
            self.state.status &= !(cel_status::SPRON | cel_status::SPRPAU);
            self.state.status |= cel_status::SPREND;
            self.state.cel_phase = CelPhase::Idle;
        } else if fiq || pause_req {
            if !fiq {
                self.state.status &= !cel_status::SPRPRQ;
            }
            self.state.status |= cel_status::SPRPAU | cel_status::SPREND;
            self.state.cel_phase = CelPhase::Idle;
            self.state.cel_ccb_addr = next_ccb;
            self.state.dma_stack[DMA_CEL_NEXT_INDEX] = next_ccb;
        } else {
            self.state.cel_ccb_addr = next_ccb;
            self.state.dma_stack[DMA_CEL_CUR_INDEX] = next_ccb;
            self.state.cel_phase = CelPhase::FetchCcb;
            self.state.cel_ready_at = at;
        }

        CelEndRecord {
            ccb_addr,
            next_ccb: if last { 0 } else { next_ccb },
            status: self.state.status,
        }
    }

    fn write_back_cel_shape(&mut self) {
        let rows = i32::from(total_source_rows(
            self.state.cel_flags,
            self.state.cel_pre0,
            self.state.cel_pre1,
        ));
        let geom = &mut self.state.cel_geom;
        for (start, delta) in [(0, 2), (4, 6)] {
            let (x, y) = unpack_q16_pair(geom[start], geom[start + 1]);
            let (dx, dy) = unpack_q16_pair(geom[delta], geom[delta + 1]);
            (geom[start], geom[start + 1]) = pack_q16_pair(
                u32::from_ne_bytes(x.wrapping_add(rows.wrapping_mul(dx)).to_ne_bytes()),
                u32::from_ne_bytes(y.wrapping_add(rows.wrapping_mul(dy)).to_ne_bytes()),
            );
        }
    }

    fn advance_source_sample(&mut self) {
        if (self.state.cel_flags & ccb_flags::PACKED) != 0 {
            self.state.cel_src_x = self.state.cel_src_x.saturating_add(1);
            return;
        }
        let width = retained_row_width(self.state.cel_pre0, self.state.cel_pre1);
        self.state.cel_src_x = self.state.cel_src_x.saturating_add(1);
        if self.state.cel_src_x >= width {
            self.advance_source_row();
        }
    }

    fn advance_source_row(&mut self) {
        self.state.cel_src_x = 0;
        self.state.cel_src_y = self.state.cel_src_y.saturating_add(1);
        let (vd_x, vd_y) = unpack_q16_pair(self.state.cel_geom[2], self.state.cel_geom[3]);
        let (dd_x, dd_y) = unpack_q16_pair(self.state.cel_geom[6], self.state.cel_geom[7]);
        self.state.cel_row_ox = self.state.cel_row_ox.wrapping_add(i64::from(vd_x) << 4);
        self.state.cel_row_oy = self.state.cel_row_oy.wrapping_add(i64::from(vd_y) << 4);
        self.state.cel_row_dx = self.state.cel_row_dx.wrapping_add(i64::from(dd_x));
        self.state.cel_row_dy = self.state.cel_row_dy.wrapping_add(i64::from(dd_y));
        if (self.state.cel_flags & ccb_flags::PACKED) != 0 {
            let row_bytes = u32::from(self.state.cel_pkt_row_bits >> 3);
            let next_row = self.state.cel_pkt_row_addr.wrapping_add(row_bytes) & CEL_ADDR_MASK;
            self.state.cel_pkt_row_addr = next_row;
            self.state.cel_pkt_bit_pos = 0;
            self.state.cel_pkt_row_bits = 0;
            self.state.cel_pkt_rem = 0;
            self.state.cel_pkt_skip_rem = 0;
            self.state.cel_pkt_sample = 0;
            self.state.cel_pkt_mode = CelPacketMode::NeedRowHeader;
        }
    }

    fn charge_pipeline(&mut self, at: u64, bus_period: u64, ticks: u64) {
        self.state.cel_ready_at = at
            .saturating_add(self.cel_timing.pipeline_charge_ticks(bus_period, ticks))
            .min(u64::MAX - 1);
    }

    fn next_cel_seq(&mut self) -> u32 {
        let seq = self.state.cel_seq;
        self.state.cel_seq = seq.wrapping_add(1);
        seq
    }

    fn clip_bounds(&self) -> (u16, u16) {
        let reg1 = self.state.regctl[1];
        let clip_x = (reg1 & 0x07FF).to_le_bytes();
        let clip_y = ((reg1 >> 16) & 0x07FF).to_le_bytes();
        (
            u16::from_le_bytes([clip_x[0], clip_x[1]]),
            u16::from_le_bytes([clip_y[0], clip_y[1]]),
        )
    }

    /// Whether the current scanline can hold a span past the one just drawn.
    /// Two edges make one span, unless the CPU has moved them meanwhile.
    fn may_have_second_span(&self, corners: [(i64, i64); 4]) -> bool {
        self.shape_moved || crosses_twice(corners, self.state.cel_quad_y)
    }

    /// The first of [`Self::sample_corners`].
    fn sample_origin(&self) -> (i64, i64) {
        let col = i64::from(self.state.cel_src_x);
        (
            self.state.cel_row_ox + col * self.state.cel_row_dx,
            self.state.cel_row_oy + col * self.state.cel_row_dy,
        )
    }

    fn sample_corners(&self) -> [(i64, i64); 4] {
        let col = i64::from(self.state.cel_src_x);
        let (vd_x, vd_y) = unpack_q16_pair(self.state.cel_geom[2], self.state.cel_geom[3]);
        let (dd_x, dd_y) = unpack_q16_pair(self.state.cel_geom[6], self.state.cel_geom[7]);
        let (dd_x, dd_y) = (i64::from(dd_x), i64::from(dd_y));

        let ox = self.state.cel_row_ox;
        let oy = self.state.cel_row_oy;
        let dx = self.state.cel_row_dx;
        let dy = self.state.cel_row_dy;

        let next_origin_x = ox.wrapping_add(i64::from(vd_x) << 4);
        let next_origin_y = oy.wrapping_add(i64::from(vd_y) << 4);
        let next_step_x = dx.wrapping_add(dd_x);
        let next_step_y = dy.wrapping_add(dd_y);

        let p00 = (ox + col * dx, oy + col * dy);
        let p10 = (ox + (col + 1) * dx, oy + (col + 1) * dy);
        let p11 = (
            next_origin_x + (col + 1) * next_step_x,
            next_origin_y + (col + 1) * next_step_y,
        );
        let p01 = (
            next_origin_x + col * next_step_x,
            next_origin_y + col * next_step_y,
        );
        [p00, p10, p11, p01]
    }

    fn read_unpacked_sample(&self, ram: CelRam<'_>) -> Option<u16> {
        let pre0 = self.state.cel_pre0;
        let pre1 = self.state.cel_pre1;
        let bpp = pre0 & PRE0_BPP_MASK;
        let bits = bpp_bit_width(bpp)?;
        let skipx = (pre0 >> 24) & 0x0F;
        // PRE1: bits [31:24] = WOFFSET8 for 1/2/4/6 bpp, bits [25:16] = WOFFSET10 for 8/16 bpp.
        let woffset = if bpp >= BPP_8 {
            (pre1 >> 16) & 0x03FF
        } else {
            (pre1 >> 24) & 0x00FF
        };
        let row_stride = (woffset + 2) * 4;
        let lrform = is_lrform(self.state.cel_flags, pre1);
        let sample_col = skipx + u32::from(self.state.cel_src_x);
        let bit_offset = sample_col.wrapping_mul(u32::from(bits));
        let row = u32::from(self.state.cel_src_y);
        let base = self.state.cel_source_ptr;

        if lrform {
            let pair = row >> 1;
            let lane_off = (row & 1) << 1;
            let pair_base = base.wrapping_add(pair.wrapping_mul(row_stride));
            read_ram_bits_lrform(pair_base, lane_off, bit_offset, bits, ram)
        } else {
            let row_base = base.wrapping_add(row.wrapping_mul(row_stride));
            read_ram_bits(row_base, bit_offset, bits, ram)
        }
    }

    /// Decodes a coded (1/2/4/6/8/16 bpp via `PLUT`/`PLUTA`, depth code 0 as
    /// 1 bpp) or uncoded (8/16 bpp)
    /// source sample to RGB555, `V`/`H` subposition bits, and per-channel AMV
    /// factors (`1..=8`, spec note 6).
    fn decode_sample_raw(&self, raw: u16) -> DecodedPixel {
        let flags = self.state.cel_flags;
        let pre0 = self.state.cel_pre0;
        let bpp = pre0 & PRE0_BPP_MASK;
        let linear = (pre0 & PRE0_LINEAR) != 0;

        if linear {
            if bpp == BPP_16 {
                let r = (raw >> 10) & 0x1F;
                let g = (raw >> 5) & 0x1F;
                let b = raw & 0x1F;
                DecodedPixel {
                    r,
                    g,
                    b,
                    pos_v: (raw >> 15) & 1,
                    pos_h: raw & 1,
                    amv: [1, 1, 1],
                }
            } else {
                let r3 = (raw >> 5) & 0x07;
                let g3 = (raw >> 2) & 0x07;
                let b2 = raw & 0x03;
                let (r, g, b) = if (pre0 & PRE0_REP8) != 0 {
                    (
                        (r3 << 2) | (r3 >> 1),
                        (g3 << 2) | (g3 >> 1),
                        (b2 << 3) | (b2 << 1) | (b2 >> 1),
                    )
                } else {
                    (r3 << 2, g3 << 2, b2 << 3)
                };
                // Decoded blue LSB for PLUTPOS H (spec note 8, U-1031).
                DecodedPixel {
                    r,
                    g,
                    b,
                    pos_v: 0,
                    pos_h: b & 1,
                    amv: [1, 1, 1],
                }
            }
        } else {
            let idx = plut_index(bpp, flags, raw);
            let entry = self.state.plut[idx];
            let r = (entry >> 10) & 0x1F;
            let g = (entry >> 5) & 0x1F;
            let b = entry & 0x1F;
            // Spec note 6: P comes from PLUT bit 15 for 1/2/4/coded 8 bpp,
            // source bit 5 for coded 6 bpp, and source bit 15 for coded 16 bpp.
            let pos_v = match bpp {
                BPP_6 => (raw >> 5) & 1,
                BPP_16 => (raw >> 15) & 1,
                _ => (entry >> 15) & 1,
            };
            // Spec note 6: Coded 8 uses source [7:5] as common AMV; coded 16 uses
            // [13:11]/[10:8]/[7:5] as R/G/B AMVs; formats without AMV use factor 1.
            let amv = match bpp {
                BPP_8 => {
                    let common = ((raw >> 5) & 0x07) + 1;
                    [common, common, common]
                }
                BPP_16 => [
                    ((raw >> 11) & 0x07) + 1,
                    ((raw >> 8) & 0x07) + 1,
                    ((raw >> 5) & 0x07) + 1,
                ],
                _ => [1, 1, 1],
            };
            DecodedPixel {
                r,
                g,
                b,
                pos_v,
                pos_h: entry & 1,
                amv,
            }
        }
    }

    /// Decodes a source sample and applies the post-PLUT RGB zero transparency
    /// test (`BGND` clear drops RGB zero before PIXC, spec notes 6 & 8).
    fn decode_sample(&self, raw: u16) -> Option<DecodedPixel> {
        let decoded = self.decode_sample_raw(raw);
        if (decoded.r | decoded.g | decoded.b) == 0 && (self.state.cel_flags & ccb_flags::BGND) == 0
        {
            return None;
        }
        Some(decoded)
    }

    /// Decodes a 16-bit framebuffer pixel using `CCOBCTL0.FB_LSB_SHIFT`.
    fn decode_fb_pixel(&self, fb_raw: u16) -> (u16, u16, u16) {
        let fb_r = (fb_raw >> 10) & 0x1F;
        let fb_g = (fb_raw >> 5) & 0x1F;
        let lsb_sel = (self.state.cel_ctl0 >> cel_ctl0::FB_LSB_SHIFT) & 0x3;
        let fb_b = (fb_raw & 0x1E) | select_blue_lsb(fb_raw, lsb_sel);
        (fb_r, fb_g, fb_b)
    }

    /// Evaluates the full MADAM PIXC pixel processor across R/G/B channels and
    /// routes corner/PLUT/`CFBDSUB` subposition bits (`lib.rs` notes 7–8, `U-1031`).
    fn evaluate_pixc(&self, mut decoded: DecodedPixel, fb_raw: Option<u16>) -> u16 {
        let flags = self.state.cel_flags;
        let sel = if flags & ccb_flags::PACKED != 0 {
            (self.state.cel_ctl0 >> cel_ctl0::IPNLSB_SHIFT) & 3
        } else {
            (self.state.cel_pre1 >> 12) & 3
        };
        let rgb = (decoded.r << 10) | (decoded.g << 5) | decoded.b;
        decoded.b = (decoded.b & 0x1E) | select_blue_lsb(rgb, sel);
        let pover = (flags & ccb_flags::POVER_MASK) >> 7;
        let fb_word = fb_raw.unwrap_or(0);
        // Spec table (`lib.rs` CCB word 0): 00 per pixel, 01 reserved (falls back
        // to per-pixel P pending U-1031 hardware capture), 10 force 0, 11 force 1.
        let p_bit = match pover {
            0 | 1 => decoded.pos_v,
            2 => 0,
            _ => 1,
        };
        let pixc = select_pixc_half(self.state.ppmpc, p_bit);
        let (out_r, out_g, out_b) = if pixc_copies_source(pixc) {
            (decoded.r, decoded.g, decoded.b)
        } else {
            let (fb_r, fb_g, fb_b) = self.decode_fb_pixel(fb_word);
            (
                eval_pixc_channel(decoded.r, fb_r, decoded.amv[0], pixc, flags),
                eval_pixc_channel(decoded.g, fb_g, decoded.amv[1], pixc, flags),
                eval_pixc_channel(decoded.b, fb_b, decoded.amv[2], pixc, flags),
            )
        };

        let fb_sub = (self.state.cel_ctl0 & cel_ctl0::CFBDSUB) != 0 && pixc_half_reads_fb(pixc);
        let (pos_v, pos_h) = if fb_sub {
            ((fb_word >> 15) & 1, fb_word & 1)
        } else if (flags & ccb_flags::PLUTPOS) != 0 {
            (decoded.pos_v, decoded.pos_h)
        } else {
            let origin = self.sample_origin();
            (
                u16::from(((origin.1 >> 19) & 1) != 0),
                u16::from(((origin.0 >> 19) & 1) != 0),
            )
        };

        self.format_output_pixel(out_r, out_g, out_b, pos_v, pos_h)
    }

    /// Applies black promotion (`NOBLK`), `CCOBCTL0` bit 15 / bit 0 selection,
    /// and `SWAPHV` / `PRE1.NOSWAP` subposition routing (spec note 8).
    fn format_output_pixel(
        &self,
        mut r: u16,
        g: u16,
        b: u16,
        mut pos_v: u16,
        mut pos_h: u16,
    ) -> u16 {
        let flags = self.state.cel_flags;
        let bit0_sel = (self.state.cel_ctl0 >> cel_ctl0::BIT0_SHIFT) & 0x3;
        let blue = if bit0_sel == 2 { b } else { b & 0x1E };
        if (r | g | blue) == 0 && (flags & ccb_flags::NOBLK) == 0 {
            r = 1; // Promote output black 0x0000 -> 0x0400 (red bit 0).
        }

        let swaphv = (self.state.cel_ctl0 & cel_ctl0::SWAPHV) != 0;
        let noswap = (flags & ccb_flags::PACKED) == 0 && (self.state.cel_pre1 & PRE1_NOSWAP) != 0;
        if swaphv && !noswap {
            core::mem::swap(&mut pos_v, &mut pos_h);
        }

        let bit15_sel = (self.state.cel_ctl0 >> cel_ctl0::BIT15_SHIFT) & 0x3;
        let bit15 = match bit15_sel {
            1 => 1u16,
            3 => pos_v,
            _ => 0u16,
        };

        let bit0 = match bit0_sel {
            1 => 1u16,
            2 => b & 1,
            // Emits PLUTPOS/CFBDSUB/corner H, superseding IPNLSB (U-1031).
            3 => pos_h,
            _ => 0u16,
        };

        (bit15 << 15) | (r << 10) | (g << 5) | (b & 0x1E) | bit0
    }
}

struct CcbReader<'a, const CHECK: bool> {
    ram: CelRam<'a>,
    log: Option<&'a mut [CelFetchWord; MAX_CEL_FETCH_WORDS]>,
    count: usize,
    missing: Option<u32>,
}

impl<'a, const CHECK: bool> CcbReader<'a, CHECK> {
    fn new(ram: CelRam<'a>, log: Option<&'a mut [CelFetchWord; MAX_CEL_FETCH_WORDS]>) -> Self {
        Self {
            ram,
            log,
            count: 0,
            missing: None,
        }
    }

    fn check_pointer(&mut self, addr: u32) {
        if addr != 0 && self.missing.is_none() && self.ram.slice(addr).is_none() {
            self.missing = Some(addr);
        }
    }

    fn read(&mut self, addr: u32) -> Option<u32> {
        let word = read_ram_word(addr, self.ram);
        if CHECK && word.is_none() && self.missing.is_none() {
            self.missing = Some(addr & CEL_ADDR_MASK);
        }
        let word = word?;
        if let Some(buf) = self.log.as_deref_mut() {
            if self.count < MAX_CEL_FETCH_WORDS {
                buf[self.count] = CelFetchWord { addr, data: word };
                self.count += 1;
            }
        }
        Some(word)
    }

    fn read_or_zero(&mut self, addr: u32) -> u32 {
        self.read(addr).unwrap_or(0)
    }
}

const fn resolve_ccb_ptr(after_field: u32, raw: u32, absolute: bool) -> u32 {
    let resolved = if absolute {
        raw
    } else {
        after_field.wrapping_add(raw)
    };
    resolved & CEL_ADDR_MASK
}

const fn bpp_bit_width(bpp: u32) -> Option<u8> {
    match bpp {
        BPP_0 | BPP_1 => Some(1),
        BPP_2 => Some(2),
        BPP_4 => Some(4),
        BPP_6 => Some(6),
        BPP_8 => Some(8),
        BPP_16 => Some(16),
        _ => None,
    }
}

const fn is_supported_format(pre0: u32) -> bool {
    let bpp = pre0 & PRE0_BPP_MASK;
    if (pre0 & PRE0_LINEAR) != 0 {
        bpp == BPP_8 || bpp == BPP_16
    } else {
        matches!(bpp, BPP_0 | BPP_1 | BPP_2 | BPP_4 | BPP_6 | BPP_8 | BPP_16)
    }
}

const fn is_lrform(flags: u32, pre1: u32) -> bool {
    (flags & ccb_flags::PACKED) == 0 && (pre1 & PRE1_LRFORM) != 0
}

const fn select_blue_lsb(word: u16, sel: u32) -> u16 {
    match sel & 0x3 {
        0 => 0,
        1 => word & 1,
        2 => (word >> 4) & 1,
        _ => (word >> 5) & 1,
    }
}

fn select_pixc_half(ppmpc: u32, p_bit: u16) -> u16 {
    let half = if p_bit != 0 { ppmpc >> 16 } else { ppmpc };
    let [lo, hi, ..] = half.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

const fn pixc_half_reads_fb(pixc: u16) -> bool {
    let primary_sel = (pixc >> 15) & 1;
    let second_sel = (pixc >> 6) & 3;
    primary_sel == 1 || second_sel == 2
}

/// Whether this half passes the source through: a constant factor that its own
/// divider cancels, a zero second operand and no halving. `USEAV` and `PXOR`
/// change nothing then, because both only act on that operand or on a carry.
const fn pixc_copies_source(pixc: u16) -> bool {
    // 1S, MS, 2S and 2D clear; MF + 1 and the divider are 8/8, 4/4 or 2/2.
    pixc & 0xE0C1 == 0 && matches!((pixc >> 8) & 0x1F, 0b1_1111 | 0b0_1110 | 0b0_0101)
}

fn pixc_needs_fb(flags: u32, ppmpc: u32, decoded_p: u16) -> bool {
    let pover = (flags & ccb_flags::POVER_MASK) >> 7;
    let p_bit = match pover {
        // POVER=01 is reserved (`lib.rs` CCB table, U-1031) and falls back to
        // per-pixel P without forcing a framebuffer read.
        0 | 1 => decoded_p,
        2 => 0,
        _ => 1,
    };
    pixc_half_reads_fb(select_pixc_half(ppmpc, p_bit))
}

const fn primary_div_shift(div_code: u16) -> u32 {
    match div_code & 0x3 {
        0 => 4, // /16
        1 => 1, // /2
        2 => 2, // /4
        _ => 3, // /8
    }
}

fn eval_pixc_channel(src_val: u16, fb_val: u16, amv_factor: u16, pixc: u16, flags: u32) -> u16 {
    let primary_sel = (pixc >> 15) & 1;
    let ms_sel = (pixc >> 13) & 3;
    let mf_bits = (pixc >> 10) & 7;
    let div_code = (pixc >> 8) & 3;
    let second_sel = (pixc >> 6) & 3;
    let av_bits = (pixc >> 1) & 0x1F;
    let final_halve = (pixc & 1) != 0;
    let useav = (flags & ccb_flags::USEAV) != 0;
    let pxor = (flags & ccb_flags::PXOR) != 0;

    let primary_in = if primary_sel != 0 { fb_val } else { src_val };
    let (mult_factor, pdv_code) = match ms_sel {
        0 => (mf_bits + 1, div_code),
        1 => (amv_factor, div_code),
        // Spec note 7 / U-1031: Opera fallback uses upper 3 decoded bits as MF
        // and, for MS=2, the low 2 decoded bits as DF.
        2 => (((src_val >> 2) & 7) + 1, src_val & 3),
        _ => (((src_val >> 2) & 7) + 1, div_code),
    };
    let primary_scaled = i32::from((primary_in * mult_factor) >> primary_div_shift(pdv_code));

    let second_raw = match second_sel {
        0 => 0,
        // Spec note 7 / U-1031: AV is an unsigned immediate when USEAV is clear;
        // under USEAV=1 the AV field carries math controls, so 2S=01 yields 0.
        1 => {
            if useav {
                0
            } else {
                av_bits
            }
        }
        2 => fb_val,
        _ => src_val,
    };

    let (second_scaled, subtract, wrap_out) = if useav {
        let sec_div = (av_bits >> 3) & 3;
        let wrap_out = (av_bits & 4) != 0;
        let sign_extend = (av_bits & 2) != 0;
        let subtract = (av_bits & 1) != 0;
        let second_val = if sign_extend && second_raw >= 16 {
            i32::from(second_raw) - 32
        } else {
            i32::from(second_raw)
        };
        let second_shift = match sec_div {
            0 => 0u32,
            1 => 1u32,
            2 => 2u32,
            // Spec note 7 / U-1031: USEAV secondary divider code 3 derives the
            // shift factor from the decoded component's low 2 bits (/1, /2, /4, /8).
            _ => u32::from(src_val & 3),
        };
        (second_val >> second_shift, subtract, wrap_out)
    } else {
        (i32::from(second_raw), false, false)
    };

    let combined = if pxor {
        // Spec note 7 / U-1031: 7-bit primary scaled value XOR 5-bit secondary.
        (primary_scaled & 0x7F) ^ (second_scaled & 0x1F)
    } else if subtract {
        primary_scaled - second_scaled
    } else {
        primary_scaled + second_scaled
    };

    let shifted = if final_halve { combined >> 1 } else { combined };
    let result = if wrap_out {
        shifted & 0x1F
    } else {
        shifted.clamp(0, 31)
    };
    u16::try_from(result).unwrap_or(0)
}

fn fb_pixel_addr(base: u32, width_code: u8, x: u16, y: u16) -> u32 {
    let width = decode_regctl0_width(width_code);
    let x32 = u32::from(x);
    let y32 = u32::from(y);
    let word_offset = (x32.saturating_add(width.saturating_mul(y32 >> 1))).saturating_mul(4);
    let half_offset = (y32 & 1) << 1;
    (base & CEL_ADDR_MASK)
        .saturating_add(word_offset)
        .saturating_add(half_offset)
}

fn plut_index(bpp: u32, flags: u32, raw: u16) -> usize {
    let pluta = flags & ccb_flags::PLUTA_MASK;
    let raw32 = u32::from(raw);
    let idx = match bpp {
        BPP_0 | BPP_1 => ((pluta & 0x0F) << 1) | (raw32 & 0x01),
        BPP_2 => ((pluta & 0x0E) << 1) | (raw32 & 0x03),
        BPP_4 => ((pluta & 0x08) << 1) | (raw32 & 0x0F),
        _ => raw32 & 0x1F,
    };
    usize::from((idx & 0x1F).to_le_bytes()[0])
}

const fn plut_word_count(bpp: u32) -> usize {
    match bpp {
        BPP_0 | BPP_1 | BPP_2 => 4,
        BPP_4 => 8,
        _ => 16,
    }
}

fn retained_row_width(pre0: u32, pre1: u32) -> u16 {
    let skipx = ((pre0 >> 24) & 0x0F).to_le_bytes()[0];
    let raw_w = (pre1 & 0x07FF).to_le_bytes();
    let total = u16::from_le_bytes([raw_w[0], raw_w[1]]) + 1;
    total.saturating_sub(u16::from(skipx))
}

fn total_source_rows(flags: u32, pre0: u32, pre1: u32) -> u16 {
    let raw_v = ((pre0 >> 6) & 0x03FF).to_le_bytes();
    let vcnt_plus_one = u16::from_le_bytes([raw_v[0], raw_v[1]]) + 1;
    if is_lrform(flags, pre1) {
        vcnt_plus_one.saturating_mul(2)
    } else {
        vcnt_plus_one
    }
}

const fn pack_q16_pair(x_bits: u32, y_bits: u32) -> (u32, u32) {
    let int_word = (x_bits & 0xFFFF_0000) | (y_bits >> 16);
    let frac_word = ((x_bits & 0x0000_FFFF) << 16) | (y_bits & 0x0000_FFFF);
    (int_word, frac_word)
}

fn unpack_q16_pair(int_word: u32, frac_word: u32) -> (i32, i32) {
    let x_bits = (int_word & 0xFFFF_0000) | (frac_word >> 16);
    let y_bits = ((int_word & 0x0000_FFFF) << 16) | (frac_word & 0x0000_FFFF);
    (bits_to_i32(x_bits), bits_to_i32(y_bits))
}

fn bits_to_i32(bits: u32) -> i32 {
    i32::from_be_bytes(bits.to_be_bytes())
}

const fn ceil_q20(value: i64) -> i64 {
    value.saturating_add((1 << 20) - 1) >> 20
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct EdgeCrossing {
    x_fp: i64,
    going_down: bool,
}

fn clockwise_rectangle([a, b, c, d]: [(i64, i64); 4]) -> bool {
    a.0 == d.0 && b.0 == c.0 && a.1 == b.1 && d.1 == c.1 && a.0 < b.0 && a.1 < d.1
}

/// Whether all four edges cross scanline `y`, so that it can hold a second
/// span. An edge crosses when only one of its ends is at or above the line.
fn crosses_twice(corners: [(i64, i64); 4], y: u16) -> bool {
    let y_fp = i64::from(y) << 20;
    let above = corners.map(|corner| corner.1 <= y_fp);
    above[0] != above[1] && above[1] != above[2] && above[2] != above[3]
}

/// Computes the next half-open clipped horizontal pixel run `[x_lo, x_hi)` with
/// `x_lo >= min_x` on scanline `y` directly in Q16.20 fixed-point precision.
///
/// Every non-horizontal edge is canonically oriented top-to-bottom (`top.1 < bot.1`)
/// with half-open vertical membership `top.1 <= (y << 20) < bot.1` and ceiling
/// horizontal conversion, guaranteeing zero gaps and zero double-draws across any
/// shared edge between adjacent source samples or adjacent CELs, while gating each
/// span's lobe winding against `ACW`/`ACCW`.
fn scanline_next_span(
    corners: [(i64, i64); 4],
    y: i64,
    min_x: u16,
    clip_x: u16,
    flags: u32,
) -> Option<(u16, u16, u32)> {
    let y_fp = y << 20;
    if clockwise_rectangle(corners) {
        // The two vertical crossings have constant X and positive winding.
        // Use the same half-open membership, clipping and ceiling as below.
        if flags & ccb_flags::ACW == 0 || y_fp < corners[0].1 || y_fp >= corners[3].1 {
            return None;
        }
        let start = ceil_q20(corners[0].0).max(0);
        let end = ceil_q20(corners[1].0).min(i64::from(clip_x) + 1);
        if start >= i64::from(min_x) && start < end {
            return Some((
                u16::try_from(start).ok()?,
                u16::try_from(end).ok()?,
                ccb_flags::ACW,
            ));
        }
        return None;
    }
    let mut crossings = [EdgeCrossing {
        x_fp: 0,
        going_down: false,
    }; 4];
    let mut count = 0usize;

    for edge in 0..4usize {
        let a = corners[edge];
        let b = corners[(edge + 1) & 3];
        let (top, bot, going_down) = match a.1.cmp(&b.1) {
            core::cmp::Ordering::Less => (a, b, true),
            core::cmp::Ordering::Greater => (b, a, false),
            core::cmp::Ordering::Equal => continue,
        };
        if y_fp < top.1 || y_fp >= bot.1 {
            continue;
        }
        // Vertical edges and samples at the top endpoint have zero
        // displacement under the same half-open crossing rule.
        let x_fp = if top.0 == bot.0 || y_fp == top.1 {
            top.0
        } else {
            let (dx, dy) = (bot.0 - top.0, bot.1 - top.1);
            let step = if let Some(product) = (y_fp - top.1).checked_mul(dx) {
                product.div_euclid(dy)
            } else {
                let product = i128::from(y_fp - top.1) * i128::from(dx);
                i64::try_from(product.div_euclid(i128::from(dy))).unwrap_or(0)
            };
            top.0.saturating_add(step)
        };
        crossings[count] = EdgeCrossing { x_fp, going_down };
        count += 1;
    }

    if count < 2 {
        return None;
    }

    for i in 1..count {
        let key = crossings[i];
        let mut j = i;
        while j > 0 && crossings[j - 1].x_fp > key.x_fp {
            crossings[j] = crossings[j - 1];
            j -= 1;
        }
        crossings[j] = key;
    }

    let clip_hi = i64::from(clip_x) + 1;
    let min_x_i64 = i64::from(min_x);

    let mut pair = 0usize;
    while pair + 1 < count {
        let left = crossings[pair];
        let right = crossings[pair + 1];
        pair += 2;
        if left.x_fp >= right.x_fp {
            continue;
        }
        let winding = match (left.going_down, right.going_down) {
            (false, true) => ccb_flags::ACW,
            (true, false) => ccb_flags::ACCW,
            _ => continue,
        };
        if flags & winding == 0 {
            continue;
        }
        let x_lo = ceil_q20(left.x_fp).max(0);
        let x_hi = ceil_q20(right.x_fp).min(clip_hi);
        if x_lo < x_hi && x_lo >= min_x_i64 {
            return Some((
                u16::try_from(x_lo).unwrap_or(0),
                u16::try_from(x_hi).unwrap_or(0),
                winding,
            ));
        }
    }
    None
}

fn read_ram_word(addr: u32, ram: CelRam<'_>) -> Option<u32> {
    let aligned = addr & CEL_ADDR_MASK;
    let (slice, offset) = ram.slice(aligned)?;
    let end = offset.checked_add(4)?;
    if end > slice.len() {
        return None;
    }
    Some(u32::from_be_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
    ]))
}

fn read_ram_halfword(addr: u32, ram: CelRam<'_>) -> Option<u16> {
    let aligned = addr & CEL_HALFWORD_MASK;
    let (slice, offset) = ram.slice(aligned)?;
    let end = offset.checked_add(2)?;
    if end > slice.len() {
        return None;
    }
    Some(u16::from_be_bytes([slice[offset], slice[offset + 1]]))
}

fn read_ram_byte(addr: u32, ram: CelRam<'_>) -> Option<u8> {
    let masked = addr & 0x00FF_FFFF;
    let (slice, offset) = ram.slice(masked)?;
    slice.get(offset).copied()
}

fn read_ram_bits(base: u32, bit_offset: u32, width: u8, ram: CelRam<'_>) -> Option<u16> {
    let byte_off = bit_offset >> 3;
    let bit_in_byte = bit_offset & 7;
    let width_u32 = u32::from(width);
    let needed = (bit_in_byte + width_u32).div_ceil(8);
    let mut acc = 0u32;
    for idx in 0..needed {
        let byte = read_ram_byte(base.wrapping_add(byte_off).wrapping_add(idx), ram)?;
        acc = (acc << 8) | u32::from(byte);
    }
    let shift = needed * 8 - bit_in_byte - width_u32;
    let mask = (1u32 << width_u32) - 1;
    let value = (acc >> shift) & mask;
    let [lo, hi, ..] = value.to_le_bytes();
    Some(u16::from_le_bytes([lo, hi]))
}

fn read_ram_bits_lrform(
    pair_base: u32,
    lane_off: u32,
    bit_offset: u32,
    width: u8,
    ram: CelRam<'_>,
) -> Option<u16> {
    let byte_off = bit_offset >> 3;
    let bit_in_byte = bit_offset & 7;
    let width_u32 = u32::from(width);
    let needed = (bit_in_byte + width_u32).div_ceil(8);
    let mut acc = 0u32;
    for idx in 0..needed {
        let logical = byte_off.wrapping_add(idx);
        let phys = pair_base
            .wrapping_add((logical >> 1).wrapping_mul(4))
            .wrapping_add(lane_off)
            .wrapping_add(logical & 1);
        let byte = read_ram_byte(phys, ram)?;
        acc = (acc << 8) | u32::from(byte);
    }
    let shift = needed * 8 - bit_in_byte - width_u32;
    let mask = (1u32 << width_u32) - 1;
    let value = (acc >> shift) & mask;
    let [lo, hi, ..] = value.to_le_bytes();
    Some(u16::from_le_bytes([lo, hi]))
}

#[derive(Clone, Copy)]
struct CelRam<'a> {
    layout: RamLayout,
    dram: &'a [u8],
    vram: &'a [u8],
}

impl<'a> CelRam<'a> {
    fn new(layout: RamLayout, dram: &'a MemBlock, vram: &'a MemBlock) -> Self {
        Self {
            layout,
            dram: dram.bytes(),
            vram: vram.bytes(),
        }
    }

    fn slice(self, addr: u32) -> Option<(&'a [u8], usize)> {
        match self.layout.decode(addr)? {
            RamAddress::Dram(offset) => Some((self.dram, offset)),
            RamAddress::Vram(offset) => Some((self.vram, offset)),
        }
    }
}
