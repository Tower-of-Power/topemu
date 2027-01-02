// SPDX-License-Identifier: MPL-2.0
//! Absolute clock-domain edges and exact ordering (ADR-0002 §2).
//!
//! ## 3DO time grid
//!
//! Discrete and Anvil boards share one integer grid per video standard.
//! This layer models nominal timing and has no registers.
//!
//! 1. ARM and system-bus overclocks share the stock grid and the fixed DSPP
//!    issue cadence. The admitted ratios and grid periods follow \[1].
//! 2. Live edges exclude the terminal horizon. Field and sector deadlines
//!    stay wide while primitive clocks and line-local offsets are bounded \[1].
//!
//! Known unknowns are the physical clock phase (U-1005) and raster detail
//! (U-1006).
//!
//! ## References
//!
//! 1. `docs/adr/0026-3do-family.md:122–220`, adopted timing and wire contract.
//! 2. `crates/top-machine-tdo/src/board.rs:210–347`, nominal board clocks and
//!    range audit. The ratios admitted here follow the ADR.
#![no_std]
#![forbid(unsafe_code)]

use core::{
    cmp::Ordering,
    num::{NonZeroU32, NonZeroU64},
};

/// One MD tick is 1/(3 × MCLK).
pub const MCLK_TICKS: u32 = 3;
pub const M68000_TICKS: u32 = 21;
pub const SH2_TICKS: u32 = 7;
pub const Z80_TICKS: u32 = 45;

/// Nominal MD reference ticks per second (ADR-0002 §2): `MCLK_TICKS` (3)
/// ticks per NTSC (53,693,175 Hz) or PAL (53,203,424 Hz) master clock.
#[must_use]
pub const fn md_ticks_per_second(pal: bool) -> u64 {
    const _: () = assert!(MCLK_TICKS == 3);
    3 * if pal { 53_203_424 } else { 53_693_175 }
}

/// Board-local Md grid for PAL SC-3000 (ADR-0015, A-SG).
pub struct PalScClock;

impl PalScClock {
    pub const VIDEO_HZ: u64 = 10_738_635;
    pub const CPU_PSG_HZ: u64 = 3_580_000;
    const GCD_HZ: u64 = 5;

    pub const TICKS_PER_SECOND: u64 = Self::VIDEO_HZ / Self::GCD_HZ * Self::CPU_PSG_HZ;
    pub const VIDEO_PERIOD: NonZeroU32 = NonZeroU32::new(716_000).unwrap();
    pub const CPU_PSG_PERIOD: NonZeroU32 = NonZeroU32::new(2_147_727).unwrap();
}

/// Append-only wire tags shared by observations and state cuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DomainId {
    #[default]
    Md = 0,
    Cd = 1,
    Drive = 2,
    Ngcd = 3,
    Ngp = 4,
    /// Neo Geo MVS cartridge board (ADR-0021): 1/1,536,000,000 s ticks.
    NgMvs = 5,
    /// Neo Geo AES cartridge board (ADR-0021): 1/386,685,264,000 s ticks.
    NgAes = 6,
    /// Game Boy / Game Boy Color family board grid (ADR-0025): 2^24 Hz ticks.
    Gb = 7,
    /// 3DO family board grid with a rate selected by video standard (ADR-0026).
    Tdo = 8,
    /// Atari Lynx family crystal grid (ADR-0027): 16 MHz ticks.
    Lynx = 9,
    /// SNES 5A22 and PPU master oscillator (ADR-0028).
    SnesMaster = 10,
    /// SNES audio resonator (ADR-0028).
    SnesApu = 11,
    /// NES / Famicom / Dendy profile-local half-master grid (ADR-0029).
    Nes = 12,
    /// PC Engine family board grid (ADR-0033).
    Pce = 13,
    /// Game Boy Advance reference edge grid (ADR-0034).
    Gba = 14,
    /// Atari Jaguar and Jaguar CD region-local grid (ADR-0035).
    Jag = 15,
    /// NEC PC-FX reference grid (ADR-0037).
    Pcfx = 16,
    /// Atari 7800 profile-local board grid (ADR-0038).
    A7800 = 17,
    /// Odyssey² and Videopac grid with a rate selected by model (ADR-0048).
    Odyssey2 = 18,
    /// Tiger Game.com half-main-oscillator grid (ADR-0052): 22,118,400 Hz
    /// ticks.
    Gamecom = 19,
    /// `PlayStation` grid with a rate selected by model (ADR-0053).
    Psx = 20,
    /// Philips CD-i board grid (ADR-0054): 423,360,000,000 Hz ticks.
    Cdi = 21,
    /// Sega Saturn grid with a rate selected by video standard (ADR-0056).
    Saturn = 22,
    /// Sega Dreamcast grid (ADR-0060).
    Dc = 23,
    /// Amiga CD32 grid with one rate for both video standards (ADR-0057):
    /// 401.31 GHz ticks.
    Cd32 = 24,
    /// Nintendo 64 grid with one rate per video standard (ADR-0059).
    N64 = 25,
    /// Apple Pippin grid (ADR-0058): 9,702,000,000 Hz ticks.
    Pippin = 26,
    /// FM Towns Marty grid (ADR-0055).
    Marty = 27,
    /// Board-local arcade grid (ADR-0075).
    Arcade = 28,
    /// Mattel `HyperScan` board grid (ADR-0083): 127,008,000,000 Hz ticks.
    HyperScan = 29,
    /// Zeebo instruction cost grid (ADR-0094), 528 MHz.
    Zeebo = 30,
    /// Nokia N-Gage and N-Gage QD processor grid (ADR-0094), 104 MHz.
    Ngage = 31,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub domain: DomainId,
    pub edge: u64,
}

mod a7800;
mod arcade;
mod cd32;
mod cdi;
pub mod civil;
mod dc;
mod fixed;
mod gamecom;
pub mod gba;
mod hyperscan;
mod intv;
mod jag;
mod marty;
mod n64;
mod nes;
mod odyssey2;
mod pce;
mod pcfx;
mod pippin;
mod psx;
mod saturn;
mod snes;
mod switched;
pub use a7800::{A7800Timebase, A7800TimingProfile};
pub use arcade::{ArcadeTimebase, ClockRatio};
pub use cd32::{Cd32Standard, Cd32Timebase};
pub use cdi::{CdiStandard, CdiTimebase};
pub use dc::DcTimebase;
pub use fixed::{NgageTimebase, ZeeboTimebase};
pub use gamecom::GamecomTimebase;
pub use gba::{GbaCut, GbaTimebase};
pub use hyperscan::HyperScanTimebase;
pub use intv::{IntvTimebase, IntvTimingProfile};
pub use jag::{JagStandard, JagTimebase};
pub use marty::MartyTimebase;
pub use n64::{N64Standard, N64Timebase};
pub use nes::{NesTimebase, NesTimingProfile};
pub use odyssey2::{Odyssey2Timebase, Odyssey2TimingProfile};
pub use pce::{PceTimeError, PceTimebase};
pub use pcfx::PcfxTimebase;
pub use pippin::PippinTimebase;
pub use psx::{PsxTimebase, PsxTimingProfile};
pub use saturn::{SaturnClock, SaturnStandard, SaturnTimebase};
pub use snes::SnesTimebase;
pub use switched::{SwitchError, SwitchedClock};

impl Time {
    #[must_use]
    pub const fn pce(edge: u64) -> Self {
        Self {
            domain: DomainId::Pce,
            edge,
        }
    }

    #[must_use]
    pub const fn psx(edge: u64) -> Self {
        Self {
            domain: DomainId::Psx,
            edge,
        }
    }

    #[must_use]
    pub const fn cdi(edge: u64) -> Self {
        Self {
            domain: DomainId::Cdi,
            edge,
        }
    }

    #[must_use]
    pub const fn saturn(edge: u64) -> Self {
        Self {
            domain: DomainId::Saturn,
            edge,
        }
    }

    #[must_use]
    pub const fn n64(edge: u64) -> Self {
        Self {
            domain: DomainId::N64,
            edge,
        }
    }

    #[must_use]
    pub const fn arcade(edge: u64) -> Self {
        Self {
            domain: DomainId::Arcade,
            edge,
        }
    }

    #[must_use]
    pub const fn hyperscan(edge: u64) -> Self {
        Self {
            domain: DomainId::HyperScan,
            edge,
        }
    }

    #[must_use]
    pub const fn zeebo(edge: u64) -> Self {
        Self {
            domain: DomainId::Zeebo,
            edge,
        }
    }

    #[must_use]
    pub const fn ngage(edge: u64) -> Self {
        Self {
            domain: DomainId::Ngage,
            edge,
        }
    }

    #[must_use]
    pub const fn marty(edge: u64) -> Self {
        Self {
            domain: DomainId::Marty,
            edge,
        }
    }

    #[must_use]
    pub const fn dc(edge: u64) -> Self {
        Self {
            domain: DomainId::Dc,
            edge,
        }
    }

    #[must_use]
    pub const fn cd32(edge: u64) -> Self {
        Self {
            domain: DomainId::Cd32,
            edge,
        }
    }

    #[must_use]
    pub const fn pippin(edge: u64) -> Self {
        Self {
            domain: DomainId::Pippin,
            edge,
        }
    }

    #[must_use]
    pub const fn odyssey2(edge: u64) -> Self {
        Self {
            domain: DomainId::Odyssey2,
            edge,
        }
    }

    #[must_use]
    pub const fn a7800(edge: u64) -> Self {
        Self {
            domain: DomainId::A7800,
            edge,
        }
    }

    #[must_use]
    pub const fn gamecom(edge: u64) -> Self {
        Self {
            domain: DomainId::Gamecom,
            edge,
        }
    }

    #[must_use]
    pub const fn gba(edge: u64) -> Self {
        Self {
            domain: DomainId::Gba,
            edge,
        }
    }

    #[must_use]
    pub const fn pcfx(edge: u64) -> Self {
        Self {
            domain: DomainId::Pcfx,
            edge,
        }
    }

    #[must_use]
    pub const fn jag(edge: u64) -> Self {
        Self {
            domain: DomainId::Jag,
            edge,
        }
    }

    #[must_use]
    pub const fn nes(edge: u64) -> Self {
        Self {
            domain: DomainId::Nes,
            edge,
        }
    }

    #[must_use]
    pub const fn snes_master(edge: u64) -> Self {
        Self {
            domain: DomainId::SnesMaster,
            edge,
        }
    }

    #[must_use]
    pub const fn snes_apu(edge: u64) -> Self {
        Self {
            domain: DomainId::SnesApu,
            edge,
        }
    }

    #[must_use]
    pub const fn tdo(edge: u64) -> Self {
        Self {
            domain: DomainId::Tdo,
            edge,
        }
    }

    #[must_use]
    pub const fn lynx(edge: u64) -> Self {
        Self {
            domain: DomainId::Lynx,
            edge,
        }
    }

    #[must_use]
    pub const fn gb(edge: u64) -> Self {
        Self {
            domain: DomainId::Gb,
            edge,
        }
    }

    #[must_use]
    pub const fn ng_mvs(edge: u64) -> Self {
        Self {
            domain: DomainId::NgMvs,
            edge,
        }
    }

    #[must_use]
    pub const fn ng_aes(edge: u64) -> Self {
        Self {
            domain: DomainId::NgAes,
            edge,
        }
    }

    #[must_use]
    pub const fn ngp(edge: u64) -> Self {
        Self {
            domain: DomainId::Ngp,
            edge,
        }
    }

    #[must_use]
    pub const fn ngcd(edge: u64) -> Self {
        Self {
            domain: DomainId::Ngcd,
            edge,
        }
    }

    #[must_use]
    pub const fn drive(edge: u64) -> Self {
        Self {
            domain: DomainId::Drive,
            edge,
        }
    }

    #[must_use]
    pub const fn md(edge: u64) -> Self {
        Self {
            domain: DomainId::Md,
            edge,
        }
    }

    /// The edge count of this time when it lies on `domain`'s grid.
    ///
    /// A chip bound to one board grid calls this before it changes state, so a
    /// timestamp from another grid is rejected and never reinterpreted as a tick
    /// count of the chip's own grid.
    ///
    /// # Errors
    /// [`ForeignDomain`] when the time belongs to a different grid.
    pub const fn edge_on(self, domain: DomainId) -> Result<u64, ForeignDomain> {
        if self.domain as u8 == domain as u8 {
            Ok(self.edge)
        } else {
            Err(ForeignDomain {
                expected: domain,
                found: self.domain,
            })
        }
    }
}

/// A timestamp from a grid other than the one a chip is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForeignDomain {
    pub expected: DomainId,
    pub found: DomainId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epoch {
    ref_origin: u64,
    edge_origin: u64,
    num: u64,
    den: u64,
    phase: u64,
}

impl Epoch {
    /// The reference grid itself, one edge a tick.
    pub const TICKS: Self = Self {
        ref_origin: 0,
        edge_origin: 0,
        num: 1,
        den: 1,
        phase: 0,
    };

    /// CD ratio of the ADR's NTSC example, with zero reset phase.
    pub const NTSC_CD: Self = Self {
        ref_origin: 0,
        edge_origin: 0,
        num: 567,
        den: 176,
        phase: 0,
    };

    /// Builds a validated epoch (ADR-0002 §2.3): `num/den` is reduced, both
    /// are below 2^31, and `phase < num`.
    #[must_use]
    pub const fn new(
        ref_origin: u64,
        edge_origin: u64,
        num: u64,
        den: u64,
        phase: u64,
    ) -> Option<Self> {
        if num == 0
            || den == 0
            || num >= (1 << 31)
            || den >= (1 << 31)
            || phase >= num
            || gcd(num, den) != 1
        {
            return None;
        }
        Some(Self {
            ref_origin,
            edge_origin,
            num,
            den,
            phase,
        })
    }

    /// MD tick at which this epoch starts.
    #[must_use]
    pub const fn ref_origin(self) -> u64 {
        self.ref_origin
    }

    /// Edge of the foreign domain at which this epoch starts.
    #[must_use]
    pub const fn edge_origin(self) -> u64 {
        self.edge_origin
    }

    /// Ticks per foreign edge, as the reduced fraction `num / den`.
    #[must_use]
    pub const fn ratio(self) -> (u64, u64) {
        (self.num, self.den)
    }

    /// Offset of `edge_origin` in units of 1/den tick.
    #[must_use]
    pub const fn phase(self) -> u64 {
        self.phase
    }

    /// First MD tick at or after a live foreign-domain edge.
    #[must_use]
    pub fn md_ceiling(self, edge: u64) -> u64 {
        match self.narrow(edge) {
            Some((num, den)) => num.div_ceil(den),
            None => self.md_ceiling_wide(edge),
        }
    }

    #[cold]
    #[inline(never)]
    fn md_ceiling_wide(self, edge: u64) -> u64 {
        let (num, den) = self.rational(edge);
        u64::try_from(num.div_ceil(den)).unwrap_or(u64::MAX)
    }

    /// Advances the origin by whole coincidence periods (ADR-0002 §2.4).
    /// Every comparison of live timestamps is unchanged.
    #[must_use]
    pub fn rebased(self, periods: u64) -> Option<Self> {
        Some(Self {
            ref_origin: self
                .ref_origin
                .checked_add(self.num.checked_mul(periods)?)?,
            edge_origin: self
                .edge_origin
                .checked_add(self.den.checked_mul(periods)?)?,
            ..self
        })
    }
}

/// Independent drive-domain clock specified by the Mega CD composition.
/// An edge is one cycle at 16.9344 MHz. Epoch origins and phase are
/// expressed on the same MD reference grid as the gate-array oscillator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriveClock(pub Epoch);

impl DriveClock {
    pub const SAMPLE_EDGES: u64 = 384;
    pub const SECTOR_EDGES: u64 = 588 * Self::SAMPLE_EDGES;
    pub const DOUBLE_SPEED_SECTOR_EDGES: u64 = Self::SECTOR_EDGES / 2;

    #[must_use]
    pub const fn nominal(pal: bool, phase: u64) -> Option<Self> {
        let (num, den) = if pal {
            (1_662_607, 176_400)
        } else {
            (46_875, 4_928)
        };
        match Epoch::new(0, 0, num, den, phase) {
            Some(epoch) => Some(Self(epoch)),
            None => None,
        }
    }

    /// Compare a drive event to a live CPU or gate-array timestamp.
    #[must_use]
    pub fn compare(self, edge: u64, clocks: DomainTimebase, at: Time) -> Ordering {
        let (d, dd) = self.0.rational(edge);
        let (a, ad) = clocks.rational(at);
        (d * ad).cmp(&(a * dd))
    }

    /// First MD tick at or after a live drive edge.
    #[must_use]
    pub fn md_ceiling(self, edge: u64) -> u64 {
        self.0.md_ceiling(edge)
    }

    /// First drive edge on or after a live MD or gate-array edge.
    #[must_use]
    pub fn align_up(self, clocks: DomainTimebase, at: Time) -> u64 {
        self.align_up_narrow(clocks, at)
            .unwrap_or_else(|| self.align_up_wide(clocks, at))
    }

    fn align_up_narrow(self, clocks: DomainTimebase, at: Time) -> Option<u64> {
        let (at, den) = clocks.narrow(at)?;
        let (origin, drive_den) = self.0.narrow(self.0.edge_origin)?;
        let delta = at
            .checked_mul(drive_den)?
            .saturating_sub(origin.checked_mul(den)?);
        let edges = delta.div_ceil(self.0.num.checked_mul(den)?);
        Some(self.0.edge_origin.saturating_add(edges))
    }

    #[cold]
    #[inline(never)]
    fn align_up_wide(self, clocks: DomainTimebase, at: Time) -> u64 {
        let (at, den) = clocks.rational(at);
        let (origin, drive_den) = self.0.rational(self.0.edge_origin);
        let delta = (at * drive_den).saturating_sub(origin * den);
        let edges = delta.div_ceil(u128::from(self.0.num) * den);
        self.0
            .edge_origin
            .saturating_add(u64::try_from(edges).unwrap_or(u64::MAX))
    }
}

// A crossing between two domains is a division of products that need 128 bits
// in the worst case (ADR-0002 §2.2) and 64 bits for hours of emulated time.
// The `narrow` functions do the same arithmetic in 64 bits and return `None`
// when any step would not fit. The `wide` functions then give the answer, so
// the result never depends on which one ran.
impl Epoch {
    /// [`Self::rational`] in 64 bits. `None` also for an edge behind the
    /// origin, which `rational` reports.
    #[inline]
    fn narrow(self, edge: u64) -> Option<(u64, u64)> {
        let since = edge
            .checked_sub(self.edge_origin)?
            .checked_mul(self.num)?
            .checked_add(self.phase)?;
        let origin = self.ref_origin.checked_mul(self.den)?;
        Some((origin.checked_add(since)?, self.den))
    }

    fn rational(self, edge: u64) -> (u128, u128) {
        let delta = edge
            .checked_sub(self.edge_origin)
            .expect("edge behind its epoch origin");
        let den = u128::from(self.den);
        (
            u128::from(self.ref_origin) * den
                + u128::from(delta) * u128::from(self.num)
                + u128::from(self.phase),
            den,
        )
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    p: u16,
    q: u16,
}

impl Ratio {
    pub const IDENTITY: Self = Self { p: 1, q: 1 };

    #[must_use]
    pub const fn new(p: u16, q: u16) -> Option<Self> {
        if p == 0 || q == 0 {
            None
        } else {
            Some(Self { p, q })
        }
    }

    #[must_use]
    pub const fn parts(self) -> (u16, u16) {
        (self.p, self.q)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockDef {
    pub domain: DomainId,
    pub period: NonZeroU64,
    pub phase: u64,
    pub cost: Ratio,
}

/// Clock edges are absolute. Alignment beyond the representable edge range
/// saturates at `u64::MAX`, the terminal bound for a run.
///
/// A timestamp behind its domain's epoch origin is not live (ADR-0002 §2.4).
/// Comparing one is a checked bug: implementations may panic. A composition
/// rejects such a timestamp when it validates a loaded state.
pub trait Timebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering;
    fn align_up(&self, clock: &ClockDef, at: Time) -> u64;
    fn align_after(&self, clock: &ClockDef, at: Time) -> u64;
    fn to_ref_floor(&self, t: Time) -> u64;
}

#[derive(Clone, Copy, Debug)]
pub struct DomainTimebase {
    cd: Epoch,
    drive: Option<DriveClock>,
}

impl DomainTimebase {
    #[must_use]
    pub const fn new(cd: Epoch) -> Self {
        Self { cd, drive: None }
    }

    #[must_use]
    pub const fn with_drive(cd: Epoch, drive: DriveClock) -> Self {
        Self {
            cd,
            drive: Some(drive),
        }
    }

    #[must_use]
    pub const fn cd_epoch(self) -> Epoch {
        self.cd
    }

    /// Whether `t` is at or after its domain's epoch origin. A loaded state
    /// is validated with this before any timestamp in it is compared.
    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        match t.domain {
            DomainId::Md => true,
            DomainId::Cd => t.edge >= self.cd.edge_origin,
            DomainId::Drive => matches!(self.drive, Some(d) if t.edge >= d.0.edge_origin),
            _ => false,
        }
    }

    fn rational(self, t: Time) -> (u128, u128) {
        match t.domain {
            DomainId::Md => (t.edge.into(), 1),
            DomainId::Cd => self.cd.rational(t.edge),
            DomainId::Drive => self.drive.expect("live drive domain").0.rational(t.edge),
            _ => unreachable!("foreign time on the Sega grid"),
        }
    }

    /// [`Self::rational`] in 64 bits.
    #[inline]
    fn narrow(self, t: Time) -> Option<(u64, u64)> {
        match t.domain {
            DomainId::Md => Some((t.edge, 1)),
            DomainId::Cd => self.cd.narrow(t.edge),
            DomainId::Drive => self.drive?.0.narrow(t.edge),
            _ => None,
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(self.is_live(at), "timestamp outside the Sega grid");
        assert!(
            matches!(clock.domain, DomainId::Md | DomainId::Cd)
                || clock.domain == DomainId::Drive && self.drive.is_some(),
            "clock outside the Sega grid"
        );
        if clock.domain == at.domain {
            return align_local(clock, at.edge, strict);
        }
        self.align_narrow(clock, at, strict)
            .unwrap_or_else(|| self.align_wide(clock, at, strict))
    }

    /// [`Self::align_wide`] in 64 bits, step for step.
    #[inline]
    fn align_narrow(self, clock: &ClockDef, at: Time, strict: bool) -> Option<u64> {
        let (at_num, at_den) = self.narrow(at)?;
        let epoch = match clock.domain {
            DomainId::Md => None,
            DomainId::Cd => Some(self.cd),
            DomainId::Drive => Some(self.drive?.0),
            _ => return None,
        };
        let (num, den) = if let Some(epoch) = epoch {
            let target = at_num.checked_mul(epoch.den)?;
            let origin = epoch
                .ref_origin
                .checked_mul(epoch.den)?
                .checked_add(epoch.phase)?
                .checked_mul(at_den)?;
            let Some(since) = target.checked_sub(origin) else {
                return Some(align_local(clock, epoch.edge_origin, false));
            };
            let num = epoch.num.checked_mul(at_den)?;
            (epoch.edge_origin.checked_mul(num)?.checked_add(since)?, num)
        } else {
            (at_num, at_den)
        };
        let Some(delta) = num.checked_sub(clock.phase.checked_mul(den)?) else {
            return Some(clock.phase);
        };
        let stride = clock.period.get().checked_mul(den)?;
        let periods = if strict {
            (delta / stride).checked_add(1)?
        } else {
            delta.div_ceil(stride)
        };
        periods
            .checked_mul(clock.period.get())?
            .checked_add(clock.phase)
    }

    #[cold]
    #[inline(never)]
    fn align_wide(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        let period = u128::from(clock.period.get());
        let phase = u128::from(clock.phase);
        let (num, den) = match clock.domain {
            DomainId::Md => self.rational(at),
            DomainId::Cd | DomainId::Drive => {
                let epoch = if clock.domain == DomainId::Cd {
                    self.cd
                } else {
                    self.drive.expect("live drive domain").0
                };
                let (at_num, at_den) = self.rational(at);
                let den = u128::from(epoch.den);
                let target = at_num * den;
                let origin =
                    (u128::from(epoch.ref_origin) * den + u128::from(epoch.phase)) * at_den;
                if target < origin {
                    return align_local(clock, epoch.edge_origin, false);
                }
                let num = u128::from(epoch.num) * at_den;
                (u128::from(epoch.edge_origin) * num + (target - origin), num)
            }
            _ => unreachable!("foreign clock on the Sega grid"),
        };
        if num < phase * den {
            return clock.phase;
        }
        let delta = num - phase * den;
        let stride = period * den;
        let periods = if strict {
            delta / stride + 1
        } else {
            delta.div_ceil(stride)
        };
        u64::try_from(phase + periods * period).unwrap_or(u64::MAX)
    }
}

/// Single-domain grid for the Neo Geo CD board (ADR-0016).
///
/// The board clock tree (§2 of `crates/top-core/src/ngcd/board.rs`): a
/// 24,168,000 Hz master (294 ticks) on all four initial boards, giving
/// 12,084,000 Hz 68000 clocks (master/2), 4,028,000 Hz Z80 clocks
/// (master/6), an 8,056,000 Hz YM2610 input (master/3), and a 6,042,000 Hz
/// pixel clock (master/4). One raster field is 384 dots × 264 lines =
/// 405,504 master ticks, an exact rate of 125875/2112 fields/s. The tick
/// is 1/7,105,392,000 s, the least common grid for the master, CD-DA
/// (44,100 pairs/s) and the 48 kHz canonical output. The crystal choice
/// is provisional per board (U-0703); Geolith's 59.599484 Hz presentation
/// rate and MAME's 24 MHz master are comparison cases, not CD-board
/// evidence.
#[derive(Clone, Copy, Debug, Default)]
pub struct NgcdTimebase;

impl NgcdTimebase {
    pub const TICKS_PER_SECOND: u64 = 7_105_392_000;
    pub const MASTER: u64 = 294;
    pub const M68000: NonZeroU32 = NonZeroU32::new(588).unwrap();
    pub const Z80: NonZeroU32 = NonZeroU32::new(1_764).unwrap();
    pub const YM: u64 = 882;
    pub const DOT: u64 = 1_176;
    pub const LINE: u64 = 384 * Self::DOT;
    pub const FIELD: u64 = 264 * Self::LINE;
    pub const FIELD_RATE: (u32, u32) = (125_875, 2_112);
    pub const IDLE_COMM: u64 = Self::TICKS_PER_SECOND / 64;
    pub const CDDA_PAIR: u64 = Self::TICKS_PER_SECOND / 44_100;
    pub const CDDA_SECTOR: u64 = 588 * Self::CDDA_PAIR;
    pub const DATA_SECTOR: u64 = Self::CDDA_SECTOR;
    pub const CDZ_DATA_SECTOR: u64 = Self::DATA_SECTOR / 2;
    pub const OUTPUT_PAIR: u64 = Self::TICKS_PER_SECOND / 48_000;

    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Ngcd)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Ngcd,
            "timestamp or clock outside the NGCD grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for NgcdTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the NGCD grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the NGCD grid");
        t.edge
    }
}

/// Independent integer clock grid for both Pocket models (ADR-0019).
#[derive(Clone, Copy, Debug, Default)]
pub struct NgpTimebase;

impl NgpTimebase {
    // The tick rate (12,288,000 per second) is owned by `top-ngp`, which sits
    // above this crate. Every constant below is a count of those ticks.
    pub const MASTER: u64 = 2;
    pub const Z80: NonZeroU32 = NonZeroU32::new(4).unwrap();
    pub const RTC: u64 = 375;
    pub const LINE: u64 = 515 * Self::MASTER;
    pub const FIELD: u64 = 199 * Self::LINE;
    pub const FIELD_RATE: (u32, u32) = (1_228_800, 20_497);
    pub const OUTPUT_PAIR: u64 = 256;

    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Ngp)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Ngp,
            "timestamp or clock outside the NGP grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for NgpTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the NGP grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the NGP grid");
        t.edge
    }
}

/// Integer clock grid of one Neo Geo cartridge board (ADR-0021, "Two clock
/// grids"). The MVS and the AES are two grids, each bound to its own
/// [`DomainId`]. A grid is one value of this type: every constant that depends
/// on the master-clock tick count is a method, and the grid constants
/// [`Self::MVS`] and [`Self::AES`] carry the two tick counts.
///
/// The MVS tick is 1/1,536,000,000 s (64 ticks per 24 MHz master clock, exact
/// for the 32.768 kHz calendar crystal and the 48 kHz output). The AES tick is
/// 1/386,685,264,000 s (16,000 ticks per master clock of the documented
/// 24,167,829 Hz crystal, which keeps the YM2610 at 8,055,943 Hz). Neither is
/// the Neo Geo CD unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeoGeoTimebase {
    domain: DomainId,
    master: u64,
}

impl NeoGeoTimebase {
    /// The MVS grid, tag [`DomainId::NgMvs`].
    pub const MVS: Self = Self {
        domain: DomainId::NgMvs,
        master: 64,
    };
    /// The AES grid, tag [`DomainId::NgAes`].
    pub const AES: Self = Self {
        domain: DomainId::NgAes,
        master: 16_000,
    };
    const MVS_68000: NonZeroU32 = NonZeroU32::new(128).unwrap();
    const AES_68000: NonZeroU32 = NonZeroU32::new(32_000).unwrap();
    const MVS_Z80: NonZeroU32 = NonZeroU32::new(384).unwrap();
    const AES_Z80: NonZeroU32 = NonZeroU32::new(96_000).unwrap();
    /// Master clocks per line (384 dots at 4 master clocks).
    pub const LINE_MASTER: u64 = 1_536;
    /// Master clocks per field (264 lines).
    pub const FIELD_MASTER: u64 = 405_504;
    /// Master clocks of the watchdog period (S-NG-SYS quirk 14).
    pub const WATCHDOG_MASTER: u64 = 3_244_030;

    /// The grid of a board domain.
    #[must_use]
    pub const fn of(domain: DomainId) -> Option<Self> {
        match domain {
            DomainId::NgMvs => Some(Self::MVS),
            DomainId::NgAes => Some(Self::AES),
            _ => None,
        }
    }

    #[must_use]
    pub const fn domain(self) -> DomainId {
        self.domain
    }

    /// Ticks per master clock.
    #[must_use]
    pub const fn master(self) -> u64 {
        self.master
    }

    /// Ticks per second.
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self.domain {
            DomainId::NgAes => 386_685_264_000,
            _ => 1_536_000_000,
        }
    }

    /// 68000 clock period, two master clocks.
    #[must_use]
    pub const fn m68000(self) -> NonZeroU32 {
        match self.domain {
            DomainId::NgAes => Self::AES_68000,
            _ => Self::MVS_68000,
        }
    }

    /// Z80 T-state period, six master clocks.
    #[must_use]
    pub const fn z80(self) -> NonZeroU32 {
        match self.domain {
            DomainId::NgAes => Self::AES_Z80,
            _ => Self::MVS_Z80,
        }
    }

    /// YM2610 input clock period, three master clocks.
    #[must_use]
    pub const fn ym(self) -> u64 {
        3 * self.master
    }

    #[must_use]
    pub const fn dot(self) -> u64 {
        4 * self.master
    }

    #[must_use]
    pub const fn line(self) -> u64 {
        Self::LINE_MASTER * self.master
    }

    #[must_use]
    pub const fn field(self) -> u64 {
        Self::FIELD_MASTER * self.master
    }

    /// Fields per second as the reduced fraction `(numerator, denominator)`.
    #[must_use]
    pub const fn field_rate(self) -> (u32, u32) {
        match self.domain {
            DomainId::NgAes => (8_055_943, 135_168),
            _ => (15_625, 264),
        }
    }

    /// Watchdog period.
    #[must_use]
    pub const fn watchdog(self) -> u64 {
        Self::WATCHDOG_MASTER * self.master
    }

    /// One 48 kHz stereo pair.
    #[must_use]
    pub const fn output_pair(self) -> u64 {
        self.ticks_per_second() / 48_000
    }

    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        t.domain as u8 == self.domain as u8
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == self.domain,
            "timestamp or clock outside the Neo Geo cartridge grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for NeoGeoTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Neo Geo cartridge grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(
            self.is_live(t),
            "timestamp outside the Neo Geo cartridge grid"
        );
        t.edge
    }
}

/// Single-domain integer clock grid for the Game Boy / Game Boy Color family
/// (ADR-0025 §2): `2^24 = 16,777,216` ticks per second.
///
/// A base T-cycle and a PPU dot each cost 4 ticks, an APU tick 8, a normal-speed
/// SM83 M-cycle 16, a double-speed M-cycle 8 (double-speed T-cycle 2), a scanline
/// `456 * 4 = 1,824`, and a nominal LCD field `154 * 1,824 = 280,896`.
///
/// Reference origin is zero and [`Self::HORIZON`] (`u64::MAX`) is reserved as
/// the terminal exclusive horizon: live external cuts and events lie in
/// `0..u64::MAX`, while internal alignment saturates to `u64::MAX` per
/// [`Timebase`]. The native GBA reference grid is separate (ADR-0034).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbTimebase;

impl GbTimebase {
    /// `2^24` ticks per second.
    pub const TICKS_PER_SECOND: u64 = 16_777_216;
    /// Base T-cycle (4,194,304 Hz): 4 ticks.
    pub const T_CYCLE: u64 = 4;
    /// Double-speed CGB CPU T-cycle (8,388,608 Hz): 2 ticks.
    pub const DOUBLE_T_CYCLE: u64 = 2;
    /// Normal-speed SM83 M-cycle (1,048,576 Hz): 16 ticks.
    pub const M_CYCLE: NonZeroU64 = NonZeroU64::new(16).unwrap();
    /// Double-speed SM83 M-cycle (2,097,152 Hz): 8 ticks.
    pub const DOUBLE_M_CYCLE: NonZeroU64 = NonZeroU64::new(8).unwrap();
    /// PPU dot: 4 ticks.
    pub const DOT: u64 = 4;
    /// APU base tick (2,097,152 Hz): 8 ticks.
    pub const APU_TICK: u64 = 8;
    /// Nominal scanline: 456 dots = 1,824 ticks.
    pub const LINE: u64 = 456 * Self::DOT;
    /// Nominal LCD field: 154 lines = 280,896 ticks.
    pub const FIELD: u64 = 154 * Self::LINE;
    /// Nominal fields per second as a reduced fraction (`16_777_216 / 280_896`).
    pub const FIELD_RATE: (u32, u32) = (262_144, 4_389);
    /// Reserved terminal exclusive horizon (ADR-0025 §2).
    pub const HORIZON: u64 = u64::MAX;

    /// Whether `t` lies on the Game Boy grid within the live range `0..HORIZON`.
    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Gb) && t.edge < Self::HORIZON
    }

    /// Checked family-local bounds for an ordered exclusive interval `[from, target)`.
    /// Rejects foreign domains, reversed endpoints and the reserved terminal horizon.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(target) && from.edge <= target.edge {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// Checked family-local deadline `from + delta`, rejecting foreign domains,
    /// overflow and the reserved terminal horizon.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        let Some(end) = from.edge.checked_add(delta) else {
            return None;
        };
        if end < Self::HORIZON {
            Some(Time::gb(end))
        } else {
            None
        }
    }

    /// Strict reference successor `at + 1` on the Game Boy grid, rejecting
    /// foreign domains and edges whose successor would reach [`Self::HORIZON`].
    #[must_use]
    pub const fn strict_successor(self, at: Time) -> Option<Time> {
        self.checked_deadline(at, 1)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Gb && clock.phase < clock.period.get(),
            "timestamp or clock outside the Game Boy grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for GbTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Game Boy grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the Game Boy grid");
        t.edge
    }
}

/// Video standard that selects a native 3DO reference grid (ADR-0026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoStandard {
    Ntsc,
    Pal,
}

/// Single-domain integer grid shared by discrete and Anvil 3DO boards of one
/// video standard. Edges are relative to zero and live below [`Self::HORIZON`].
///
/// The clock periods follow ADR-0026's nominal profiles. Physical clock
/// phase (U-1005) and raster cadence details (U-1006) remain open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoTimebase {
    standard: TdoStandard,
}

impl TdoTimebase {
    /// Exclusive terminal edge; live timestamps satisfy `edge < HORIZON`.
    pub const HORIZON: u64 = u64::MAX;
    // ADR-0026 profile limits, independent of the shared timing widths.
    /// Largest admitted primitive `ClockDef` period (PAL 44.1 kHz).
    pub const MAX_CLOCK_PERIOD: u32 = 354_000_000;
    /// Largest admitted `FieldCut::line_ticks` (PAL 944-dot line).
    pub const MAX_LINE_TICKS: u32 = 999_129_600;
    /// Largest admitted dot period (`Span::period` / `SourceSpan::period`).
    pub const MAX_DOT_PERIOD: u32 = 1_058_400;
    /// Maximum dots per line span (PAL 944-dot line).
    pub const MAX_SPAN_DOTS: u16 = 944;
    /// Maximum total pixel codes per field (`313 * 944`).
    pub const MAX_FIELD_CODES: u32 = 313 * Self::MAX_SPAN_DOTS as u32;

    #[must_use]
    pub const fn new(standard: TdoStandard) -> Self {
        Self { standard }
    }

    #[must_use]
    pub const fn standard(self) -> TdoStandard {
        self.standard
    }

    const fn select<T: Copy>(self, ntsc: T, pal: T) -> T {
        match self.standard {
            TdoStandard::Ntsc => ntsc,
            TdoStandard::Pal => pal,
        }
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        self.select(264_600_000_000, 15_611_400_000_000)
    }

    /// System oscillator S (50 MHz in both standards).
    #[must_use]
    pub const fn system_root(self) -> u32 {
        self.select(5_292, 312_228)
    }

    /// Stock B period and fixed DSPP issue period.
    #[must_use]
    pub const fn dspp(self) -> u32 {
        2 * self.system_root()
    }

    /// Unstretched stock ARM60 period.
    #[must_use]
    pub const fn arm60(self) -> u32 {
        2 * self.dspp()
    }

    /// Video oscillator period, including the Anvil NTSC root.
    #[must_use]
    pub const fn video_root(self, anvil: bool) -> u32 {
        self.select(if anvil { 5_390 } else { 10_780 }, 264_600)
    }

    #[must_use]
    pub const fn video_bus(self) -> u32 {
        self.dot() / 2
    }

    /// Encoder-input pixel period.
    #[must_use]
    pub const fn dot(self) -> u32 {
        self.select(21_560, 1_058_400)
    }

    #[must_use]
    pub const fn line(self) -> u32 {
        self.select(780u32, 944) * self.dot()
    }

    #[must_use]
    pub const fn half_line(self) -> u32 {
        self.line() / 2
    }

    #[must_use]
    pub const fn xaclk(self) -> u32 {
        self.select(15_625, 921_875)
    }

    /// Stock DAC and CD-DA stereo pair period (44.1 kHz).
    #[must_use]
    pub const fn cdda_pair(self) -> u32 {
        384 * self.xaclk()
    }

    /// Canonical stereo pair period (48 kHz).
    #[must_use]
    pub const fn output_pair(self) -> u32 {
        self.select(5_512_500, 325_237_500)
    }

    #[must_use]
    pub const fn field(self) -> u64 {
        self.ticks_per_second() / self.select(60_000u64, 50) * self.select(1_001u64, 1)
    }

    /// Audio or data sector period at 75 sectors per second.
    #[must_use]
    pub const fn sector_75(self) -> u64 {
        self.ticks_per_second() / 75
    }

    /// Data sector period at 150 sectors per second.
    #[must_use]
    pub const fn sector_150(self) -> u64 {
        self.ticks_per_second() / 150
    }

    /// Unstretched ARM60 and effective MADAM/CLIO bus periods for an admitted
    /// multiplier. The other clocks, including DSPP issue, keep their stock periods.
    #[must_use]
    pub fn arm_bus_periods(self, multiplier: Ratio) -> Option<(u32, u32)> {
        let (p, q) = multiplier.parts();
        let (p, q) = (u64::from(p), u64::from(q));
        let divisor = gcd(p, q);
        let bus = match (p / divisor, q / divisor) {
            (1, 1) => self.dspp(),
            (6, 5) => self.select(8_820, 520_380),
            (3, 2) => self.select(7_056, 416_304),
            (8, 5) => self.select(6_615, 390_285),
            (9, 5) => self.select(5_880, 346_920),
            (2, 1) => self.select(5_292, 312_228),
            (3, 1) => self.select(3_528, 208_152),
            (4, 1) => self.select(2_646, 156_114),
            _ => return None,
        };
        Some((2 * bus, bus))
    }

    /// Validate raw primitive clock fields before constructing a [`ClockDef`].
    #[must_use]
    pub const fn valid_clock_fields(period: u64, phase: u64) -> bool {
        period != 0 && period <= Self::MAX_CLOCK_PERIOD as u64 && phase < period
    }

    /// Validate a raw line length and line-local cut against ADR-0026.
    #[must_use]
    pub const fn valid_field_cut(line_ticks: u64, offset: u64) -> bool {
        line_ticks <= Self::MAX_LINE_TICKS as u64 && offset <= line_ticks
    }

    /// Validate the line-local extent of a frame span or source span against
    /// ADR-0026. The start includes any retained prefix.
    #[must_use]
    pub const fn valid_span(line_ticks: u64, start: u64, count: u64, period: u64) -> bool {
        if count > Self::MAX_SPAN_DOTS as u64 || period > Self::MAX_DOT_PERIOD as u64 {
            return false;
        }
        // The caps above bound the product. The caller's start is still wide.
        match start.checked_add(count * period) {
            Some(end) => Self::valid_field_cut(line_ticks, end),
            None => false,
        }
    }

    /// Validate the total code count of a field before narrowing source indices.
    #[must_use]
    pub const fn valid_field_codes(count: u64) -> bool {
        count <= Self::MAX_FIELD_CODES as u64
    }

    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Tdo) && t.edge < Self::HORIZON
    }

    /// Checked bounds for an ordered family-local interval `[from, target)`.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(target) && from.edge <= target.edge {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// Checked local deadline, rejecting foreign, terminal and overflowing edges.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        let Some(end) = from.edge.checked_add(delta) else {
            return None;
        };
        if end < Self::HORIZON {
            Some(Time::tdo(end))
        } else {
            None
        }
    }

    /// Strict reference successor within the live grid.
    #[must_use]
    pub const fn strict_successor(self, at: Time) -> Option<Time> {
        self.checked_deadline(at, 1)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Tdo && clock.phase < clock.period.get(),
            "timestamp or clock outside the 3DO grid"
        );
        align_local(clock, at.edge, strict)
    }
}

const _: () = {
    assert!(TdoTimebase::MAX_CLOCK_PERIOD < u32::MAX);
    assert!(TdoTimebase::MAX_LINE_TICKS < u32::MAX);
    assert!(TdoTimebase::MAX_DOT_PERIOD < u32::MAX);
    assert!(TdoTimebase::MAX_SPAN_DOTS < u16::MAX);
    assert!(TdoTimebase::MAX_FIELD_CODES < u32::MAX);
    let ntsc = TdoTimebase::new(TdoStandard::Ntsc);
    let pal = TdoTimebase::new(TdoStandard::Pal);
    assert!(pal.cdda_pair() == TdoTimebase::MAX_CLOCK_PERIOD);
    assert!(pal.dot() == TdoTimebase::MAX_DOT_PERIOD);
    assert!(pal.line() == TdoTimebase::MAX_LINE_TICKS);
    let grids = [ntsc, pal];
    let mut i = 0;
    while i < grids.len() {
        let grid = grids[i];
        let periods = [
            grid.system_root(),
            grid.dspp(),
            grid.arm60(),
            grid.video_root(false),
            grid.video_root(true),
            grid.video_bus(),
            grid.dot(),
            grid.xaclk(),
            grid.cdda_pair(),
            grid.output_pair(),
        ];
        let mut j = 0;
        while j < periods.len() {
            assert!(TdoTimebase::valid_clock_fields(periods[j] as u64, 0));
            j += 1;
        }
        i += 1;
    }
    assert!(TdoTimebase::valid_span(
        ntsc.line() as u64,
        0,
        780,
        ntsc.dot() as u64,
    ));
    assert!(TdoTimebase::valid_span(
        pal.line() as u64,
        0,
        TdoTimebase::MAX_SPAN_DOTS as u64,
        pal.dot() as u64,
    ));
};

impl Timebase for TdoTimebase {
    /// # Panics
    /// Either timestamp is outside the live 3DO grid.
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the 3DO grid"
        );
        a.edge.cmp(&b.edge)
    }

    /// # Panics
    /// The timestamp is outside the live 3DO grid, or the clock has a foreign
    /// tag or an invalid phase.
    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    /// # Panics
    /// The timestamp is outside the live 3DO grid, or the clock has a foreign
    /// tag or an invalid phase.
    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    /// # Panics
    /// The timestamp is outside the live 3DO grid.
    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the 3DO grid");
        t.edge
    }
}

/// Atari Lynx I/II's single 16 MHz crystal grid (ADR-0027 §1.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LynxTimebase;

impl LynxTimebase {
    pub const TICKS_PER_SECOND: u64 = 16_000_000;
    pub const MASTER: u64 = 1;
    pub const CPU_PAGE: u64 = 4;
    pub const CPU_NORMAL: u64 = 5;
    pub const PIXEL: u64 = 12;
    pub const DMA_BURST: u64 = 28;
    pub const DMA_CADENCE: u64 = 192;
    pub const REFRESH: u64 = 256;
    pub const STD_LINE_60HZ: u64 = 2_544;
    pub const STD_FRAME_60HZ: u64 = 105 * Self::STD_LINE_60HZ;
    /// Reserved terminal exclusive horizon for external cuts.
    pub const HORIZON: u64 = u64::MAX;

    /// Whether a timestamp belongs to the Lynx crystal grid.
    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Lynx)
    }

    /// Convert an ordered exclusive interval to local ticks. External cuts
    /// must lie below the terminal horizon.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from)
            && self.is_live(target)
            && from.edge <= target.edge
            && target.edge < Self::HORIZON
        {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Lynx && clock.phase < clock.period.get(),
            "timestamp or clock outside the Atari Lynx grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for LynxTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Atari Lynx grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the Atari Lynx grid");
        t.edge
    }
}

fn align_local(clock: &ClockDef, edge: u64, strict: bool) -> u64 {
    let phase = clock.phase;
    let period = clock.period.get();
    let Some(delta) = edge.checked_sub(phase) else {
        return phase;
    };
    let periods = if strict {
        (delta / period).saturating_add(1)
    } else {
        delta.div_ceil(period)
    };
    phase.saturating_add(periods.saturating_mul(period))
}

/// Scales an offset by the cycle's already charged length (ADR-0002 §9).
/// A nominal duration of zero has no cycle offsets.
#[must_use]
pub fn scale(offset: u16, charged: u32, nominal: u16) -> Option<u32> {
    if nominal == 0 || offset > nominal {
        return None;
    }
    let scaled = u64::from(offset) * u64::from(charged) / u64::from(nominal);
    u32::try_from(scaled.max(1)).ok()
}

impl DomainTimebase {
    #[cold]
    fn cmp_across(&self, a: Time, b: Time) -> Ordering {
        let (a, ad) = self.rational(a);
        let (b, bd) = self.rational(b);
        (a * bd).cmp(&(b * ad))
    }

    #[cold]
    #[inline(never)]
    fn to_ref_floor_wide(self, t: Time) -> u64 {
        let (num, den) = self.rational(t);
        u64::try_from(num / den).unwrap_or(u64::MAX)
    }
}

impl Timebase for DomainTimebase {
    // Two instants of one domain are the common case, on every line sample.
    #[inline]
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Sega grid"
        );
        if a.domain == b.domain {
            return a.edge.cmp(&b.edge);
        }
        self.cmp_across(a, b)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the Sega grid");
        match self.narrow(t) {
            Some((num, den)) => num / den,
            None => self.to_ref_floor_wide(t),
        }
    }
}

#[cfg(test)]
mod tdo_tests {
    extern crate std;

    use super::*;
    use std::panic::{RefUnwindSafe, catch_unwind};

    const NTSC: TdoTimebase = TdoTimebase::new(TdoStandard::Ntsc);
    const PAL: TdoTimebase = TdoTimebase::new(TdoStandard::Pal);
    const FOREIGN: [DomainId; 8] = [
        DomainId::Md,
        DomainId::Cd,
        DomainId::Drive,
        DomainId::Ngcd,
        DomainId::Ngp,
        DomainId::NgMvs,
        DomainId::NgAes,
        DomainId::Gb,
    ];
    const CLOCK: ClockDef = ClockDef {
        domain: DomainId::Tdo,
        period: NonZeroU64::new(4).unwrap(),
        phase: 1,
        cost: Ratio::IDENTITY,
    };

    #[test]
    fn domain_tags_are_append_only() {
        for (tag, domain) in FOREIGN.into_iter().chain([DomainId::Tdo]).enumerate() {
            assert_eq!(usize::from(domain as u8), tag);
        }
        assert_eq!(Time::tdo(42).edge_on(DomainId::Tdo), Ok(42));
    }

    #[test]
    fn unified_grid_and_extreme_foreign_alignment() {
        for (rate, ticks) in [(44_100, 7_788_000_000), (48_000, 7_155_225_000)] {
            assert_eq!(ticks * rate, 343_450_800_000_000);
            let clock = ClockDef {
                period: NonZeroU64::new(ticks).unwrap(),
                phase: ticks - 1,
                ..CLOCK
            };
            assert_eq!(PAL.align_up(&clock, Time::tdo(ticks - 1)), ticks - 1);
            assert_eq!(PAL.align_after(&clock, Time::tdo(ticks - 1)), 2 * ticks - 1);
            assert_eq!(PAL.align_after(&clock, Time::tdo(u64::MAX - 1)), u64::MAX);
        }
        let max = (1 << 31) - 1;
        let epoch = Epoch::new(0, 0, max, max - 1, 0).unwrap();
        let grid = DomainTimebase::with_drive(
            epoch,
            DriveClock(Epoch::new(0, 0, max - 1, max, 0).unwrap()),
        );
        let clock = ClockDef {
            domain: DomainId::Cd,
            period: NonZeroU64::MAX,
            phase: 7_788_000_000,
            ..CLOCK
        };
        assert_eq!(
            grid.align_after(&clock, Time::drive(u64::MAX - 1)),
            u64::MAX
        );
    }

    #[test]
    fn stock_periods_match_adr_0026() {
        assert_eq!(NTSC.standard(), TdoStandard::Ntsc);
        assert_eq!(PAL.standard(), TdoStandard::Pal);
        assert_eq!(
            (NTSC.ticks_per_second(), PAL.ticks_per_second()),
            (264_600_000_000, 15_611_400_000_000)
        );
        assert_eq!((NTSC.system_root(), PAL.system_root()), (5_292, 312_228));
        assert_eq!((NTSC.dspp(), PAL.dspp()), (10_584, 624_456));
        assert_eq!((NTSC.arm60(), PAL.arm60()), (21_168, 1_248_912));
        assert_eq!(
            (NTSC.video_root(false), PAL.video_root(false)),
            (10_780, 264_600)
        );
        assert_eq!(
            (NTSC.video_root(true), PAL.video_root(true)),
            (5_390, 264_600)
        );
        assert_eq!((NTSC.video_bus(), PAL.video_bus()), (10_780, 529_200));
        assert_eq!((NTSC.dot(), PAL.dot()), (21_560, 1_058_400));
        assert_eq!((NTSC.line(), PAL.line()), (16_816_800, 999_129_600));
        assert_eq!(
            (NTSC.half_line(), PAL.half_line()),
            (8_408_400, 499_564_800)
        );
        assert_eq!((NTSC.xaclk(), PAL.xaclk()), (15_625, 921_875));
        assert_eq!(
            (NTSC.cdda_pair(), PAL.cdda_pair()),
            (6_000_000, 354_000_000)
        );
        assert_eq!(
            (NTSC.output_pair(), PAL.output_pair()),
            (5_512_500, 325_237_500)
        );
        assert_eq!(
            (NTSC.field(), PAL.field()),
            (4_414_410_000, 312_228_000_000)
        );
        assert_eq!(
            (NTSC.sector_75(), PAL.sector_75()),
            (3_528_000_000, 208_152_000_000)
        );
        assert_eq!(
            (NTSC.sector_150(), PAL.sector_150()),
            (1_764_000_000, 104_076_000_000)
        );
    }

    #[test]
    fn only_admitted_arm_overclocks_scale_arm_and_bus() {
        for (p, q, ntsc, pal) in [
            (1, 1, (21_168, 10_584), (1_248_912, 624_456)),
            (6, 5, (17_640, 8_820), (1_040_760, 520_380)),
            (3, 2, (14_112, 7_056), (832_608, 416_304)),
            (8, 5, (13_230, 6_615), (780_570, 390_285)),
            (9, 5, (11_760, 5_880), (693_840, 346_920)),
            (2, 1, (10_584, 5_292), (624_456, 312_228)),
            (3, 1, (7_056, 3_528), (416_304, 208_152)),
            (4, 1, (5_292, 2_646), (312_228, 156_114)),
        ] {
            let ratio = Ratio::new(p, q).unwrap();
            assert_eq!(NTSC.arm_bus_periods(ratio), Some(ntsc));
            assert_eq!(PAL.arm_bus_periods(ratio), Some(pal));
        }
        for grid in [NTSC, PAL] {
            assert_eq!(
                grid.arm_bus_periods(Ratio::new(12, 10).unwrap()),
                grid.arm_bus_periods(Ratio::new(6, 5).unwrap())
            );
            for (p, q) in [
                (1, 2),
                (3, 5),
                (7, 10),
                (4, 5),
                (9, 10),
                (11, 10),
                (5, 1),
                (12_001, 10_000),
            ] {
                assert_eq!(grid.arm_bus_periods(Ratio::new(p, q).unwrap()), None);
            }
        }
    }

    #[test]
    fn validates_narrow_fields_before_conversion() {
        let period = u64::from(TdoTimebase::MAX_CLOCK_PERIOD);
        assert!(TdoTimebase::valid_clock_fields(period, period - 1));
        assert!(!TdoTimebase::valid_clock_fields(period, period));
        assert!(!TdoTimebase::valid_clock_fields(period + 1, 0));
        assert!(!TdoTimebase::valid_clock_fields(0, 0));
        assert!(!TdoTimebase::valid_clock_fields(u64::MAX, 0));

        let line = u64::from(TdoTimebase::MAX_LINE_TICKS);
        assert!(TdoTimebase::valid_field_cut(line, line));
        assert!(!TdoTimebase::valid_field_cut(line, line + 1));
        assert!(!TdoTimebase::valid_field_cut(line + 1, 0));
        assert!(!TdoTimebase::valid_field_cut(10_990_425_600, 0));
        assert!(!TdoTimebase::valid_field_cut(u64::MAX, 0));

        let dot = u64::from(TdoTimebase::MAX_DOT_PERIOD);
        let count = u64::from(TdoTimebase::MAX_SPAN_DOTS);
        assert!(TdoTimebase::valid_span(line, 0, count, dot));
        assert!(TdoTimebase::valid_span(line, dot, count - 1, dot));
        assert!(!TdoTimebase::valid_span(line, 1, count, dot));
        assert!(!TdoTimebase::valid_span(line, 0, count + 1, 1));
        assert!(!TdoTimebase::valid_span(line, 0, 1, dot + 1));
        assert!(!TdoTimebase::valid_span(line, 0, u64::MAX, dot));
        assert!(!TdoTimebase::valid_span(line, 0, count, u64::MAX));
        assert!(!TdoTimebase::valid_span(line, u64::MAX, count, dot));
        assert!(TdoTimebase::valid_field_codes(295_472));
        assert!(!TdoTimebase::valid_field_codes(295_473));
        assert!(!TdoTimebase::valid_field_codes(u64::MAX));
    }

    #[test]
    fn local_times_round_trip_and_alignment_saturates() {
        for grid in [NTSC, PAL] {
            let end = Time::tdo(u64::MAX - 1);
            let horizon = Time::tdo(u64::MAX);
            assert!(grid.is_live(end));
            assert!(!grid.is_live(horizon));
            for edge in [0, 1, 16, u64::MAX - 1] {
                let at = Time::tdo(edge);
                assert_eq!(grid.to_ref_floor(at), edge);
                assert_eq!(grid.cmp(at, at), Ordering::Equal);
            }
            assert_eq!(grid.cmp(Time::tdo(0), end), Ordering::Less);
            assert_eq!(grid.cmp(end, Time::tdo(0)), Ordering::Greater);
            assert_eq!(
                grid.reference_bounds(Time::tdo(3), Time::tdo(8)),
                Some((3, 8))
            );
            assert_eq!(
                grid.reference_bounds(Time::tdo(3), Time::tdo(3)),
                Some((3, 3))
            );
            assert_eq!(grid.reference_bounds(Time::tdo(8), Time::tdo(3)), None);
            assert_eq!(grid.reference_bounds(end, horizon), None);
            assert_eq!(grid.reference_bounds(horizon, horizon), None);
            assert_eq!(grid.checked_deadline(Time::tdo(3), 5), Some(Time::tdo(8)));
            assert_eq!(grid.checked_deadline(end, 2), None);
            assert_eq!(grid.checked_deadline(horizon, 0), None);
            assert_eq!(grid.strict_successor(Time::tdo(3)), Some(Time::tdo(4)));
            assert_eq!(grid.strict_successor(end), None);

            for (edge, up, after) in [(0, 1, 1), (1, 1, 5), (2, 5, 5), (5, 5, 9)] {
                assert_eq!(grid.align_up(&CLOCK, Time::tdo(edge)), up);
                assert_eq!(grid.align_after(&CLOCK, Time::tdo(edge)), after);
            }
            assert_eq!(grid.align_up(&CLOCK, end), u64::MAX);
            assert_eq!(grid.align_after(&CLOCK, end), u64::MAX);
            let terminal = ClockDef { phase: 3, ..CLOCK };
            assert_eq!(grid.align_up(&terminal, end), u64::MAX);
            assert_eq!(grid.align_after(&terminal, end), u64::MAX);
            let last_live = ClockDef { phase: 2, ..CLOCK };
            assert_eq!(grid.align_up(&last_live, end), u64::MAX - 1);
            assert_eq!(grid.align_after(&last_live, end), u64::MAX);
        }
    }

    #[test]
    fn foreign_and_terminal_times_are_rejected_before_fast_paths() {
        let local = Time::tdo(4);
        let horizon = Time::tdo(u64::MAX);
        for grid in [NTSC, PAL] {
            for invalid in FOREIGN
                .into_iter()
                .map(|domain| Time { domain, edge: 4 })
                .chain([horizon])
            {
                assert!(!grid.is_live(invalid));
                assert_eq!(grid.reference_bounds(invalid, local), None);
                assert_eq!(grid.reference_bounds(local, invalid), None);
                assert_eq!(grid.checked_deadline(invalid, 0), None);
                assert!(catch_unwind(|| grid.to_ref_floor(invalid)).is_err());
                assert!(catch_unwind(|| grid.align_up(&CLOCK, invalid)).is_err());
                assert!(catch_unwind(|| grid.align_after(&CLOCK, invalid)).is_err());
                for (a, b) in [(local, invalid), (invalid, local), (invalid, invalid)] {
                    assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
                }
            }
            for domain in FOREIGN {
                let clock = ClockDef { domain, ..CLOCK };
                assert!(catch_unwind(|| grid.align_up(&clock, local)).is_err());
                assert!(catch_unwind(|| grid.align_after(&clock, local)).is_err());
            }
            let bad_phase = ClockDef {
                phase: CLOCK.period.get(),
                ..CLOCK
            };
            assert!(catch_unwind(|| grid.align_up(&bad_phase, local)).is_err());
            assert!(catch_unwind(|| grid.align_after(&bad_phase, local)).is_err());
        }
    }

    #[test]
    fn existing_timebases_reject_tdo_timestamps_and_clocks() {
        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        let grids: [(&(dyn Timebase + RefUnwindSafe), Time); 6] = [
            (&sega, Time::md(4)),
            (&NgcdTimebase, Time::ngcd(4)),
            (&NgpTimebase, Time::ngp(4)),
            (&NeoGeoTimebase::MVS, Time::ng_mvs(4)),
            (&NeoGeoTimebase::AES, Time::ng_aes(4)),
            (&GbTimebase, Time::gb(4)),
        ];
        let foreign = Time::tdo(4);
        for (grid, local) in grids {
            for (a, b) in [(local, foreign), (foreign, local), (foreign, foreign)] {
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
            }
            assert!(catch_unwind(|| grid.to_ref_floor(foreign)).is_err());
            let local_clock = ClockDef {
                domain: local.domain,
                ..CLOCK
            };
            for (clock, at) in [(&CLOCK, local), (&local_clock, foreign), (&CLOCK, foreign)] {
                assert!(catch_unwind(|| grid.align_up(clock, at)).is_err());
                assert!(catch_unwind(|| grid.align_after(clock, at)).is_err());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pal_sc_grid_divides_both_nominal_oscillators_exactly() {
        assert_eq!(gcd(PalScClock::VIDEO_HZ, PalScClock::CPU_PSG_HZ), 5);
        for (hz, period) in [
            (10_738_635, PalScClock::VIDEO_PERIOD),
            (3_580_000, PalScClock::CPU_PSG_PERIOD),
        ] {
            assert_eq!(hz * u64::from(period.get()), PalScClock::TICKS_PER_SECOND);
            let clock = ClockDef {
                domain: DomainId::Md,
                period: period.into(),
                phase: 0,
                cost: Ratio::IDENTITY,
            };
            let at = Time::md(PalScClock::TICKS_PER_SECOND * 3);
            let timebase = DomainTimebase::new(Epoch::NTSC_CD);
            assert_eq!(timebase.align_up(&clock, at), at.edge);
            assert_eq!(
                timebase.align_after(&clock, at),
                at.edge + u64::from(period.get())
            );
        }
    }

    #[test]
    fn drive_coincidences_on_both_boards_survive_independent_rebases() {
        for (pal, cd) in [
            (false, Epoch::NTSC_CD),
            (true, Epoch::new(0, 0, 4_987_821, 1_562_500, 0).unwrap()),
        ] {
            let nominal = DriveClock::nominal(pal, 0).unwrap();
            let d = 5292 * 1_000_000;
            let c = 15625 * 1_000_000;
            for k in [0, 2] {
                let drive = DriveClock(nominal.0.rebased(k).unwrap());
                let tb = DomainTimebase::new(cd.rebased(k).unwrap());
                for (offset, order, ceil) in [
                    (0, Ordering::Greater, d),
                    (1, Ordering::Equal, d),
                    (2, Ordering::Less, d + 1),
                ] {
                    let at = Time {
                        domain: DomainId::Cd,
                        edge: c - 1 + offset,
                    };
                    assert_eq!(drive.compare(d, tb, at), order);
                    assert_eq!(drive.align_up(tb, at), ceil);
                }
            }
            let phased = DriveClock::nominal(pal, 1).unwrap();
            assert_eq!(
                phased.compare(0, DomainTimebase::new(cd), Time::md(0)),
                Ordering::Greater
            );
        }
    }

    #[test]
    fn cd_sub_edge_is_not_simultaneous_with_md_tick() {
        let timebase = DomainTimebase::new(Epoch::NTSC_CD);
        let sub = Time {
            domain: DomainId::Cd,
            edge: 4,
        };
        let main = ClockDef {
            domain: DomainId::Md,
            phase: 12,
            period: NonZeroU64::new(u64::from(M68000_TICKS)).unwrap(),
            cost: Ratio::IDENTITY,
        };
        assert_eq!(timebase.to_ref_floor(sub), 12);
        assert_eq!(timebase.cmp(Time::md(12), sub), Ordering::Less);
        assert_eq!(timebase.align_up(&main, sub), 33);
        assert_eq!(timebase.align_after(&main, Time::md(12)), 33);
    }

    #[test]
    fn cd_clock_aligns_to_md_time_without_flooring() {
        let timebase = DomainTimebase::new(Epoch::NTSC_CD);
        // The sub-68000 clock: four CD edges, so one clock is 567/44 ticks.
        let sub = ClockDef {
            domain: DomainId::Cd,
            phase: 0,
            period: NonZeroU64::new(4).unwrap(),
            cost: Ratio::IDENTITY,
        };
        // CD edge 4 is at 12 + 39/44 ticks: after tick 12, before tick 13.
        assert_eq!(timebase.align_up(&sub, Time::md(12)), 4);
        assert_eq!(timebase.align_up(&sub, Time::md(13)), 8);
        // Tick 567 is CD edge 176 exactly, a coincidence.
        assert_eq!(timebase.align_up(&sub, Time::md(567)), 176);
        assert_eq!(timebase.align_after(&sub, Time::md(567)), 180);
        assert_eq!(timebase.align_up(&sub, Time::md(0)), 0);
        assert_eq!(timebase.align_after(&sub, Time::md(0)), 4);
    }

    #[test]
    fn sub_tick_phase_orders_and_aligns_exactly() {
        // CD edge 0 sits 100/176 tick after MD tick 0.
        let epoch = Epoch::new(0, 0, 567, 176, 100).unwrap();
        let timebase = DomainTimebase::new(epoch);
        let cd = |edge| Time {
            domain: DomainId::Cd,
            edge,
        };
        assert_eq!(timebase.cmp(Time::md(0), cd(0)), Ordering::Less);
        assert_eq!(timebase.cmp(Time::md(1), cd(0)), Ordering::Greater);
        assert_eq!(timebase.to_ref_floor(cd(0)), 0);
        let md = ClockDef {
            domain: DomainId::Md,
            phase: 0,
            period: NonZeroU64::new(1).unwrap(),
            cost: Ratio::IDENTITY,
        };
        assert_eq!(timebase.align_up(&md, cd(0)), 1);
        let one_edge = ClockDef {
            domain: DomainId::Cd,
            ..md
        };
        // Tick 0 is before CD edge 0; tick 1 is after it and before edge 1.
        assert_eq!(timebase.align_up(&one_edge, Time::md(0)), 0);
        assert_eq!(timebase.align_up(&one_edge, Time::md(1)), 1);
    }

    /// Every crossing in 64 bits gives the 128-bit answer or none at all.
    #[test]
    fn narrow_crossings_agree_with_the_wide_ones() {
        let cds = [
            Epoch::NTSC_CD,
            Epoch::NTSC_CD.rebased(3_000_000).unwrap(),
            Epoch::new(7, 11, 567, 176, 100).unwrap(),
            Epoch::new(0, 0, 4_987_821, 1_562_500, 0).unwrap(),
            Epoch::new(5_000, 0, 4_987_821, 1_562_500, 4_987_820).unwrap(),
        ];
        // Around small values, one field, one hour and the limit of each width.
        let centres = [
            0,
            12,
            567,
            3_420 * 3 * 262,
            580_000_000_000,
            u64::MAX / 4_987_821,
            u64::MAX / 1_562_500,
            u64::MAX / 567,
            u64::MAX / 176,
            u64::MAX - 400,
        ];
        let (mut narrow, mut wide) = (0_u32, 0_u32);
        let mut check = |fast: Option<u64>, slow: u64| match fast {
            Some(fast) => {
                assert_eq!(fast, slow);
                narrow += 1;
            }
            None => wide += 1,
        };
        for (i, cd) in cds.into_iter().enumerate() {
            let drive = DriveClock::nominal(i > 2, i as u64).unwrap();
            let tb = DomainTimebase::with_drive(cd, drive);
            let edges = centres
                .into_iter()
                .flat_map(|centre| (0..400).step_by(7).map(move |n| centre + n));
            for edge in edges {
                for domain in [DomainId::Md, DomainId::Cd, DomainId::Drive] {
                    let at = Time { domain, edge };
                    if !tb.is_live(at) {
                        continue;
                    }
                    check(
                        tb.narrow(at).map(|(num, den)| num / den),
                        tb.to_ref_floor_wide(at),
                    );
                    check(drive.align_up_narrow(tb, at), drive.align_up_wide(tb, at));
                    for (to, period, phase) in [
                        (DomainId::Md, 21, 12),
                        (DomainId::Md, 1, 0),
                        (DomainId::Cd, 4, 0),
                        (DomainId::Cd, 1, 3),
                        (DomainId::Drive, 384, 5),
                        (DomainId::Cd, u64::MAX / 3, 1_000),
                    ] {
                        let clock = ClockDef {
                            domain: to,
                            period: NonZeroU64::new(period).unwrap(),
                            phase,
                            cost: Ratio::IDENTITY,
                        };
                        for strict in [false, true] {
                            check(
                                tb.align_narrow(&clock, at, strict),
                                tb.align_wide(&clock, at, strict),
                            );
                        }
                    }
                }
                for epoch in [cd, drive.0] {
                    if edge >= epoch.edge_origin {
                        check(
                            epoch.narrow(edge).map(|(num, den)| num.div_ceil(den)),
                            epoch.md_ceiling_wide(edge),
                        );
                    }
                }
            }
        }
        // The values reach both sides of the limit.
        assert!(narrow > 10_000 && wide > 10_000, "{narrow} {wide}");
    }

    #[test]
    fn epoch_rejects_unreduced_wide_or_out_of_phase_ratios() {
        assert!(Epoch::new(0, 0, 567, 176, 0).is_some());
        assert!(Epoch::new(0, 0, 1134, 352, 0).is_none());
        assert!(Epoch::new(0, 0, 567, 176, 567).is_none());
        assert!(Epoch::new(0, 0, 1 << 31, 1, 0).is_none());
        assert!(Epoch::new(0, 0, 0, 1, 0).is_none());
    }

    #[test]
    fn a_rebased_epoch_marks_earlier_edges_as_not_live() {
        let timebase = DomainTimebase::new(Epoch::NTSC_CD.rebased(1).unwrap());
        let cd = |edge| Time {
            domain: DomainId::Cd,
            edge,
        };
        assert!(!timebase.is_live(cd(175)));
        assert!(timebase.is_live(cd(176)));
        assert!(timebase.is_live(Time::md(0)));
    }

    #[test]
    fn coincidence_survives_rebase() {
        let cd = Time {
            domain: DomainId::Cd,
            edge: 352,
        };
        let md = Time::md(1134);
        for epoch in [Epoch::NTSC_CD, Epoch::NTSC_CD.rebased(1).unwrap()] {
            assert_eq!(DomainTimebase::new(epoch).cmp(md, cd), Ordering::Equal);
        }
    }
}

#[cfg(test)]
mod ngcd_tests {
    extern crate std;
    use super::*;
    use std::panic::catch_unwind;

    #[test]
    fn exact_grid_and_alignment() {
        let grid = NgcdTimebase;
        let clock = ClockDef {
            domain: DomainId::Ngcd,
            period: NgcdTimebase::M68000.into(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        assert_eq!(
            NgcdTimebase::MASTER * 24_168_000,
            NgcdTimebase::TICKS_PER_SECOND
        );
        assert_eq!(NgcdTimebase::LINE, 451_584);
        assert_eq!(NgcdTimebase::FIELD, 119_218_176);
        assert_eq!(NgcdTimebase::IDLE_COMM, 111_021_750);
        assert_eq!(NgcdTimebase::DATA_SECTOR, 94_738_560);
        assert_eq!(NgcdTimebase::CDZ_DATA_SECTOR, 47_369_280);
        assert_eq!(NgcdTimebase::CDDA_PAIR, 161_120);
        assert_eq!(NgcdTimebase::OUTPUT_PAIR, 148_029);
        assert_eq!(grid.align_up(&clock, Time::ngcd(587)), 588);
        assert_eq!(grid.align_up(&clock, Time::ngcd(588)), 588);
        assert_eq!(grid.align_after(&clock, Time::ngcd(588)), 1176);
        assert_eq!(grid.align_up(&clock, Time::ngcd(u64::MAX)), u64::MAX);
        assert_eq!(grid.to_ref_floor(Time::ngcd(589)), 589);
    }

    #[test]
    fn pocket_grid_rejects_foreign_times_and_clocks() {
        let grid = NgpTimebase;
        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        let t = Time::ngp(4);
        let clock = ClockDef {
            domain: t.domain,
            period: NgpTimebase::Z80.into(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        assert_eq!(NgpTimebase::FIELD, 204_970);
        assert_eq!(grid.align_up(&clock, Time::ngp(1)), 4);
        assert_eq!(grid.align_after(&clock, t), 8);
        assert_eq!(grid.to_ref_floor(t), 4);
        for domain in [DomainId::Md, DomainId::Cd, DomainId::Drive, DomainId::Ngcd] {
            let other = Time { domain, edge: 4 };
            let foreign = ClockDef { domain, ..clock };
            for (a, b) in [(t, other), (other, t), (other, other)] {
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
            }
            assert!(catch_unwind(|| grid.to_ref_floor(other)).is_err());
            assert!(catch_unwind(|| grid.align_up(&clock, other)).is_err());
            assert!(catch_unwind(|| grid.align_after(&foreign, t)).is_err());
        }
        for (a, b) in [(t, Time::md(4)), (Time::md(4), t), (t, t)] {
            assert!(catch_unwind(|| sega.cmp(a, b)).is_err());
            assert!(catch_unwind(|| NgcdTimebase.cmp(a, b)).is_err());
        }
        assert!(catch_unwind(|| sega.align_up(&clock, Time::md(4))).is_err());
        assert!(catch_unwind(|| NgcdTimebase.align_up(&clock, Time::ngcd(4))).is_err());
    }

    #[test]
    fn both_grids_reject_foreign_instants_before_equal_edge_comparison() {
        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        let grid = NgcdTimebase;
        let ngcd = Time::ngcd(0);
        let md = Time::md(0);
        assert!(!sega.is_live(ngcd));
        assert!(!grid.is_live(md));
        for (a, b) in [(md, ngcd), (ngcd, md)] {
            assert!(catch_unwind(|| sega.cmp(a, b)).is_err());
            assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
        }
        assert!(catch_unwind(|| sega.cmp(ngcd, ngcd)).is_err());
        assert!(catch_unwind(|| grid.cmp(md, md)).is_err());
        let ngcd_clock = ClockDef {
            domain: DomainId::Ngcd,
            period: NgcdTimebase::M68000.into(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        let md_clock = ClockDef {
            domain: DomainId::Md,
            ..ngcd_clock
        };
        assert!(catch_unwind(|| sega.align_up(&md_clock, ngcd)).is_err());
        assert!(catch_unwind(|| sega.align_after(&ngcd_clock, md)).is_err());
        assert!(catch_unwind(|| grid.align_up(&ngcd_clock, md)).is_err());
        assert!(catch_unwind(|| grid.align_after(&md_clock, ngcd)).is_err());
    }

    #[test]
    fn edge_on_accepts_only_the_bound_grid() {
        assert_eq!(Time::ngcd(7).edge_on(DomainId::Ngcd), Ok(7));
        assert_eq!(Time::ngp(7).edge_on(DomainId::Ngp), Ok(7));
        assert_eq!(
            Time::md(7).edge_on(DomainId::Ngcd),
            Err(ForeignDomain {
                expected: DomainId::Ngcd,
                found: DomainId::Md
            })
        );
        assert_eq!(
            Time::ngcd(7).edge_on(DomainId::Md),
            Err(ForeignDomain {
                expected: DomainId::Md,
                found: DomainId::Ngcd
            })
        );
    }

    #[test]
    fn neogeo_grids_follow_the_adr_table() {
        let (mvs, aes) = (NeoGeoTimebase::MVS, NeoGeoTimebase::AES);
        assert_eq!(mvs.ticks_per_second(), 24_000_000 * mvs.master());
        assert_eq!(aes.ticks_per_second(), 24_167_829 * aes.master());
        assert_eq!(
            (mvs.m68000().get(), mvs.z80().get(), mvs.ym(), mvs.dot()),
            (128, 384, 192, 256)
        );
        assert_eq!(
            (aes.m68000().get(), aes.z80().get(), aes.ym(), aes.dot()),
            (32_000, 96_000, 48_000, 64_000)
        );
        assert_eq!((mvs.line(), mvs.field()), (98_304, 25_952_256));
        assert_eq!((aes.line(), aes.field()), (24_576_000, 6_488_064_000));
        assert_eq!(mvs.watchdog(), 207_617_920);
        assert_eq!(aes.watchdog(), 51_904_480_000);
        assert_eq!((mvs.output_pair(), aes.output_pair()), (32_000, 8_055_943));
        assert_eq!(aes.output_pair() * 48_000, aes.ticks_per_second());
        for grid in [mvs, aes] {
            let (num, den) = grid.field_rate();
            assert_eq!(
                u128::from(grid.ticks_per_second()) * u128::from(den),
                u128::from(grid.field()) * u128::from(num)
            );
        }
        assert_eq!(NeoGeoTimebase::of(DomainId::NgMvs), Some(mvs));
        assert_eq!(NeoGeoTimebase::of(DomainId::NgAes), Some(aes));
        assert_eq!(NeoGeoTimebase::of(DomainId::Ngcd), None);
    }

    #[test]
    fn neogeo_grids_reject_every_other_tag_in_both_orders() {
        let all = [
            DomainId::Md,
            DomainId::Cd,
            DomainId::Drive,
            DomainId::Ngcd,
            DomainId::Ngp,
            DomainId::NgMvs,
            DomainId::NgAes,
            DomainId::Gb,
            DomainId::Tdo,
            DomainId::Lynx,
            DomainId::SnesMaster,
            DomainId::SnesApu,
            DomainId::Nes,
            DomainId::Pce,
            DomainId::Gba,
            DomainId::Jag,
            DomainId::A7800,
            DomainId::Odyssey2,
            DomainId::Gamecom,
            DomainId::Psx,
            DomainId::Cdi,
            DomainId::Saturn,
            DomainId::Dc,
            DomainId::Cd32,
            DomainId::N64,
            DomainId::Pippin,
            DomainId::Marty,
            DomainId::Arcade,
            DomainId::HyperScan,
            DomainId::Zeebo,
            DomainId::Ngage,
        ];
        for (grid, own) in [
            (NeoGeoTimebase::MVS, DomainId::NgMvs),
            (NeoGeoTimebase::AES, DomainId::NgAes),
        ] {
            let mine = Time {
                domain: own,
                edge: 4,
            };
            let clock = ClockDef {
                domain: own,
                period: grid.z80().into(),
                phase: 0,
                cost: Ratio::IDENTITY,
            };
            assert_eq!(
                grid.align_up(
                    &clock,
                    Time {
                        domain: own,
                        edge: 1
                    }
                ),
                u64::from(grid.z80().get())
            );
            for domain in all.into_iter().filter(|d| *d != own) {
                let other = Time { domain, edge: 4 };
                assert!(!grid.is_live(other));
                for (a, b) in [(mine, other), (other, mine), (other, other)] {
                    assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
                }
                assert!(catch_unwind(|| grid.to_ref_floor(other)).is_err());
                assert!(catch_unwind(|| grid.align_up(&clock, other)).is_err());
                let foreign = ClockDef { domain, ..clock };
                assert!(catch_unwind(|| grid.align_after(&foreign, mine)).is_err());
                // The older grids reject the cartridge tags too.
                assert!(catch_unwind(|| NgcdTimebase.cmp(mine, other)).is_err());
                assert!(catch_unwind(|| NgpTimebase.cmp(other, mine)).is_err());
                assert!(
                    catch_unwind(|| DomainTimebase::new(Epoch::NTSC_CD).cmp(mine, other)).is_err()
                );
            }
            assert_eq!(mine.edge_on(own), Ok(4));
            for domain in all.into_iter().filter(|d| *d != own) {
                assert_eq!(
                    mine.edge_on(domain),
                    Err(ForeignDomain {
                        expected: domain,
                        found: own
                    })
                );
                assert_eq!(
                    Time { domain, edge: 4 }.edge_on(own),
                    Err(ForeignDomain {
                        expected: own,
                        found: domain
                    })
                );
            }
        }
        // Equal numeric edges on the two cartridge grids stay distinct.
        assert!(
            catch_unwind(|| NeoGeoTimebase::MVS.cmp(Time::ng_mvs(7), Time::ng_aes(7))).is_err()
        );
        assert!(
            catch_unwind(|| NeoGeoTimebase::AES.cmp(Time::ng_mvs(7), Time::ng_aes(7))).is_err()
        );
        assert!(!DomainTimebase::new(Epoch::NTSC_CD).is_live(Time::ng_mvs(0)));
        assert!(!DomainTimebase::new(Epoch::NTSC_CD).is_live(Time::ng_aes(0)));
    }

    #[test]
    fn md_ticks_per_second_matches_ntsc_and_pal_master_clocks() {
        assert_eq!(md_ticks_per_second(false), 3 * 53_693_175);
        assert_eq!(md_ticks_per_second(true), 3 * 53_203_424);
    }

    #[test]
    fn lynx_grid_follows_adr_0027_constants_and_bounds() {
        let grid = LynxTimebase;
        let clock = ClockDef {
            domain: DomainId::Lynx,
            period: NonZeroU64::new(4).unwrap(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        let horizon = Time::lynx(LynxTimebase::HORIZON);
        assert_eq!(DomainId::Lynx as u8, 9);
        assert_eq!(LynxTimebase::TICKS_PER_SECOND, 16_000_000);
        assert_eq!(LynxTimebase::STD_FRAME_60HZ, 267_120);
        assert_eq!(grid.cmp(Time::lynx(4), Time::lynx(8)), Ordering::Less);
        assert_eq!(grid.cmp(Time::lynx(8), Time::lynx(4)), Ordering::Greater);
        assert_eq!(grid.to_ref_floor(Time::lynx(9)), 9);
        assert_eq!(grid.align_up(&clock, Time::lynx(3)), 4);
        assert_eq!(grid.align_up(&clock, Time::lynx(4)), 4);
        assert_eq!(grid.align_after(&clock, Time::lynx(4)), 8);
        assert_eq!(grid.align_up(&clock, Time::lynx(u64::MAX - 1)), u64::MAX);
        assert_eq!(grid.align_after(&clock, horizon), u64::MAX);
        assert_eq!(
            grid.reference_bounds(Time::lynx(4), Time::lynx(8)),
            Some((4, 8))
        );
        assert_eq!(
            grid.reference_bounds(Time::lynx(4), Time::lynx(4)),
            Some((4, 4))
        );
        assert_eq!(grid.reference_bounds(Time::lynx(8), Time::lynx(4)), None);
        assert_eq!(grid.reference_bounds(Time::lynx(0), horizon), None);
    }

    #[test]
    fn lynx_timebase_rejects_foreign_in_both_orders() {
        let grid = LynxTimebase;
        let own = Time::lynx(4);
        let clock = ClockDef {
            domain: own.domain,
            period: NonZeroU64::new(4).unwrap(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        for foreign in [
            Time::md(4),
            Time {
                domain: DomainId::Cd,
                edge: 4,
            },
            Time::drive(4),
            Time::ngcd(4),
            Time::ngp(4),
            Time::ng_mvs(4),
            Time::ng_aes(4),
            Time::gb(4),
            Time::tdo(4),
        ] {
            let foreign_clock = ClockDef {
                domain: foreign.domain,
                ..clock
            };
            assert!(!grid.is_live(foreign));
            for (a, b) in [(own, foreign), (foreign, own), (foreign, foreign)] {
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
                assert_eq!(grid.reference_bounds(a, b), None);
            }
            assert!(catch_unwind(|| grid.to_ref_floor(foreign)).is_err());
            assert!(catch_unwind(|| grid.align_up(&clock, foreign)).is_err());
            assert!(catch_unwind(|| grid.align_after(&clock, foreign)).is_err());
            assert!(catch_unwind(|| grid.align_up(&foreign_clock, own)).is_err());
            assert!(catch_unwind(|| grid.align_after(&foreign_clock, own)).is_err());
        }

        let md = Time::md(4);
        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        assert!(!sega.is_live(own));
        assert!(!NgcdTimebase.is_live(own));
        assert!(!NgpTimebase.is_live(own));
        assert!(!NeoGeoTimebase::MVS.is_live(own));
        assert!(!NeoGeoTimebase::AES.is_live(own));
        assert!(!GbTimebase.is_live(own));
        assert!(!TdoTimebase::new(TdoStandard::Ntsc).is_live(own));
        assert!(!TdoTimebase::new(TdoStandard::Pal).is_live(own));
        for (a, b) in [(md, own), (own, md), (own, own)] {
            assert!(catch_unwind(|| sega.cmp(a, b)).is_err());
        }
    }

    #[test]
    fn gb_grid_follows_adr_0025_constants_and_bounds() {
        let grid = GbTimebase;
        assert_eq!(DomainId::Gb as u8, 7);
        assert_eq!(GbTimebase::TICKS_PER_SECOND, 1 << 24);
        assert_eq!(GbTimebase::T_CYCLE, 4);
        assert_eq!(GbTimebase::DOUBLE_T_CYCLE, 2);
        assert_eq!(GbTimebase::M_CYCLE.get(), 16);
        assert_eq!(GbTimebase::DOUBLE_M_CYCLE.get(), 8);
        assert_eq!(GbTimebase::DOT, 4);
        assert_eq!(GbTimebase::APU_TICK, 8);
        assert_eq!(GbTimebase::LINE, 1_824);
        assert_eq!(GbTimebase::FIELD, 280_896);
        let (num, den) = GbTimebase::FIELD_RATE;
        assert_eq!(gcd(u64::from(num), u64::from(den)), 1);
        assert_eq!(
            u128::from(GbTimebase::TICKS_PER_SECOND) * u128::from(den),
            u128::from(GbTimebase::FIELD) * u128::from(num)
        );

        let clock = ClockDef {
            domain: DomainId::Gb,
            period: GbTimebase::M_CYCLE,
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        assert_eq!(grid.align_up(&clock, Time::gb(15)), 16);
        assert_eq!(grid.align_up(&clock, Time::gb(16)), 16);
        assert_eq!(grid.align_after(&clock, Time::gb(16)), 32);
        assert_eq!(grid.align_up(&clock, Time::gb(u64::MAX - 1)), u64::MAX);
        assert_eq!(grid.align_after(&clock, Time::gb(u64::MAX - 1)), u64::MAX);
        assert_eq!(grid.to_ref_floor(Time::gb(17)), 17);
        assert_eq!(grid.cmp(Time::gb(4), Time::gb(8)), Ordering::Less);
        assert_eq!(grid.cmp(Time::gb(8), Time::gb(8)), Ordering::Equal);

        // Reserved terminal horizon is rejected on external bounds and live checks.
        let horizon = Time::gb(GbTimebase::HORIZON);
        assert!(!grid.is_live(horizon));
        assert!(grid.is_live(Time::gb(GbTimebase::HORIZON - 1)));
        assert_eq!(
            grid.reference_bounds(Time::gb(0), Time::gb(16)),
            Some((0, 16))
        );
        assert_eq!(grid.reference_bounds(Time::gb(16), Time::gb(15)), None);
        assert_eq!(grid.reference_bounds(Time::gb(0), horizon), None);
        assert_eq!(grid.reference_bounds(horizon, horizon), None);
        assert_eq!(
            grid.checked_deadline(Time::gb(10), 280_896),
            Some(Time::gb(280_906))
        );
        assert_eq!(grid.checked_deadline(Time::gb(u64::MAX - 10), 10), None);
        assert_eq!(grid.strict_successor(Time::gb(4)), Some(Time::gb(5)));
        assert_eq!(grid.strict_successor(Time::gb(u64::MAX - 1)), None);
        assert_eq!(grid.strict_successor(horizon), None);
        assert!(catch_unwind(|| grid.cmp(horizon, horizon)).is_err());
        assert!(catch_unwind(|| grid.to_ref_floor(horizon)).is_err());
        assert!(catch_unwind(|| grid.align_up(&clock, horizon)).is_err());

        // Out-of-range clock phase is rejected before computing an edge.
        let bad_phase = ClockDef {
            phase: GbTimebase::M_CYCLE.get(),
            ..clock
        };
        assert!(catch_unwind(|| grid.align_up(&bad_phase, Time::gb(0))).is_err());
        assert!(catch_unwind(|| grid.align_after(&bad_phase, Time::gb(0))).is_err());
    }

    #[test]
    fn gb_grid_rejects_foreign_domains_in_both_orders() {
        let grid = GbTimebase;
        let clock = ClockDef {
            domain: DomainId::Gb,
            period: GbTimebase::M_CYCLE,
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        // Foreign domains are rejected in both orders and on equal-operand fast paths.
        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        let gb = Time::gb(4);
        assert!(!sega.is_live(gb));
        assert!(!NgcdTimebase.is_live(gb));
        assert!(!NgpTimebase.is_live(gb));
        assert!(!NeoGeoTimebase::MVS.is_live(gb));
        assert!(!NeoGeoTimebase::AES.is_live(gb));
        assert_eq!(gb.edge_on(DomainId::Gb), Ok(4));
        for domain in [
            DomainId::Md,
            DomainId::Cd,
            DomainId::Drive,
            DomainId::Ngcd,
            DomainId::Ngp,
            DomainId::NgMvs,
            DomainId::NgAes,
        ] {
            let other = Time { domain, edge: 4 };
            let foreign_clock = ClockDef { domain, ..clock };
            assert!(!grid.is_live(other));
            assert_eq!(grid.reference_bounds(gb, other), None);
            assert_eq!(grid.reference_bounds(other, gb), None);
            assert_eq!(grid.reference_bounds(other, other), None);
            assert_eq!(grid.checked_deadline(other, 1), None);
            assert_eq!(grid.strict_successor(other), None);
            assert_eq!(
                gb.edge_on(domain),
                Err(ForeignDomain {
                    expected: domain,
                    found: DomainId::Gb
                })
            );
            assert_eq!(
                other.edge_on(DomainId::Gb),
                Err(ForeignDomain {
                    expected: DomainId::Gb,
                    found: domain
                })
            );
            for (a, b) in [(gb, other), (other, gb), (other, other)] {
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
            }
            assert!(catch_unwind(|| grid.to_ref_floor(other)).is_err());
            assert!(catch_unwind(|| grid.align_up(&clock, other)).is_err());
            assert!(catch_unwind(|| grid.align_after(&foreign_clock, gb)).is_err());
        }
        // Existing timebases independently reject Gb, including identical Gb pairs.
        for (a, b) in [(gb, Time::md(4)), (Time::md(4), gb), (gb, gb)] {
            assert!(catch_unwind(|| sega.cmp(a, b)).is_err());
            assert!(catch_unwind(|| NgcdTimebase.cmp(a, b)).is_err());
            assert!(catch_unwind(|| NgpTimebase.cmp(a, b)).is_err());
            assert!(catch_unwind(|| NeoGeoTimebase::MVS.cmp(a, b)).is_err());
            assert!(catch_unwind(|| NeoGeoTimebase::AES.cmp(a, b)).is_err());
        }
        assert!(catch_unwind(|| sega.align_up(&clock, Time::md(4))).is_err());
        assert!(catch_unwind(|| NgcdTimebase.align_up(&clock, Time::ngcd(4))).is_err());
        assert!(catch_unwind(|| NgpTimebase.align_up(&clock, Time::ngp(4))).is_err());
        assert!(catch_unwind(|| NeoGeoTimebase::MVS.align_up(&clock, Time::ng_mvs(4))).is_err());
        assert!(catch_unwind(|| NeoGeoTimebase::AES.align_up(&clock, Time::ng_aes(4))).is_err());
    }
}
