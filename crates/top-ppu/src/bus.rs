// SPDX-License-Identifier: MPL-2.0
//! Generic board/memory bus contract, silicon revision profiles, and dot events
//! for the Ricoh 2C02 / 2C07 / UA6538 PPU family (`S-NES-PPU` §§1, 8, 9, 10).

use top_bus::av::VideoStandard;
use top_time::{NesTimebase, NesTimingProfile};

/// PPU silicon and regional timing revision (`S-NES-PPU` §1, §8, §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PpuRevision {
    /// NTSC Ricoh `RP2C02G` (NES-001, NES-101, Famicom, AV Famicom).
    Rp2c02g = 0,
    /// PAL Ricoh `RP2C07` (PAL NES).
    Rp2c07 = 1,
    /// Dendy `UA6538`-class PAL Famiclone timing baseline.
    Ua6538 = 2,
}

impl PpuRevision {
    /// Decode a wire discriminant into a PPU revision.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Rp2c02g),
            1 => Some(Self::Rp2c07),
            2 => Some(Self::Ua6538),
            _ => None,
        }
    }

    /// Map a regional [`NesTimingProfile`] onto its baseline PPU silicon revision.
    #[must_use]
    pub const fn from_timing(timing: NesTimingProfile) -> Self {
        match timing {
            NesTimingProfile::Ntsc => Self::Rp2c02g,
            NesTimingProfile::Pal => Self::Rp2c07,
            NesTimingProfile::Dendy => Self::Ua6538,
        }
    }

    /// Regional timing profile for this PPU revision.
    #[must_use]
    pub const fn timing(self) -> NesTimingProfile {
        match self {
            Self::Rp2c02g => NesTimingProfile::Ntsc,
            Self::Rp2c07 => NesTimingProfile::Pal,
            Self::Ua6538 => NesTimingProfile::Dendy,
        }
    }

    /// Profile-local half-master timebase.
    #[must_use]
    pub const fn timebase(self) -> NesTimebase {
        NesTimebase::new(self.timing())
    }

    /// Video standard reported in canonical `FieldInfo`.
    #[must_use]
    pub const fn video_standard(self) -> VideoStandard {
        match self {
            Self::Rp2c02g => VideoStandard::Ntsc,
            Self::Rp2c07 | Self::Ua6538 => VideoStandard::Pal,
        }
    }

    /// Whether `PPUMASK` bits 5 and 6 swap Red and Green emphasis (`S-NES-PPU` §8).
    ///
    /// `RP2C02G` uses `(R, G, B)` on bits `(5, 6, 7)`; `RP2C07` and `UA6538`
    /// use `(G, R, B)`.
    #[must_use]
    pub const fn swaps_rg_emphasis(self) -> bool {
        matches!(self, Self::Rp2c07 | Self::Ua6538)
    }

    /// Whether odd rendering frames skip pre-render dot 340 (`S-NES-PPU` §1).
    #[must_use]
    pub const fn has_odd_frame_skip(self) -> bool {
        matches!(self, Self::Rp2c02g)
    }

    /// Whether lines `265..=310` force OAM refresh even with rendering off (`S-NES-PPU` §7).
    #[must_use]
    pub const fn has_forced_oam_refresh(self) -> bool {
        matches!(self, Self::Rp2c07)
    }

    /// Whether scanout applies the `RP2C07` black border encoder gate (`S-NES-PPU` §10).
    ///
    /// `UA6538` uses the `RP2C07` composite border geometry provisionally (`U-1117`)
    /// without altering fetch, hit, or mapper timing.
    #[must_use]
    pub const fn uses_pal_black_border_gate(self) -> bool {
        matches!(self, Self::Rp2c07 | Self::Ua6538)
    }

    /// Dots per full scanline (`341`).
    #[must_use]
    pub const fn dots_per_line(self) -> u16 {
        self.timebase().dots_per_line()
    }

    /// Scanlines per frame (`262` NTSC, `312` PAL / Dendy).
    #[must_use]
    pub const fn lines_per_frame(self) -> u16 {
        self.timebase().lines_per_frame()
    }

    /// Scanline on which `VBlank` sets at dot 1 (`241` NTSC / PAL, `291` Dendy).
    #[must_use]
    pub const fn vblank_start_line(self) -> u16 {
        self.timebase().vblank_start_line()
    }

    /// Pre-render scanline index (`261` NTSC, `311` PAL / Dendy).
    #[must_use]
    pub const fn pre_render_line(self) -> u16 {
        self.timebase().pre_render_line()
    }

    /// Half-master ticks per PPU dot (`8` NTSC, `10` PAL / Dendy).
    #[must_use]
    pub const fn dot_ticks(self) -> u64 {
        self.timebase().ppu_dot_ticks()
    }

    /// Carrier-phase increment in half-master ticks modulo 12 per emitted dot (`S-NES-PPU` §10).
    #[must_use]
    pub const fn dot_phase_advance(self) -> u8 {
        match self {
            Self::Rp2c02g => 8,
            Self::Rp2c07 | Self::Ua6538 => 10,
        }
    }

    /// Carrier-phase increment in half-master ticks modulo 12 per complete 341-dot line.
    #[must_use]
    pub const fn full_line_phase_advance(self) -> u8 {
        match self {
            Self::Rp2c02g => 4,
            Self::Rp2c07 | Self::Ua6538 => 2,
        }
    }
}

/// Events reported when advancing one PPU dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DotEvent {
    /// Set when the dot that just executed opened a new scanline (`dot == 0`).
    pub line_start: Option<u16>,
    /// Set when the dot reached the exclusive `VBlank` frame cut (`(vblank_line, 1)`).
    pub frame_cut: bool,
    /// Set when the dot took the NTSC odd-frame skip `(261, 339) -> (0, 0)`.
    pub odd_frame_skipped: bool,
}

/// Static board and internal-RAM bus pins seen by the PPU (`S-NES-PPU` §§4, 7, 9).
///
/// Implemented generically by board adapters with zero dynamic dispatch.
pub trait PpuBus {
    /// Publish a raw 14-bit external address transition (`$0000–$3FFF`)
    /// independent of `/RD` and `/WR`, preserving `A12` edges and `$3000–$3EFF`.
    fn observe_addr(&mut self, addr14: u16);

    /// Execute an external PPU `/RD` strobe at raw 14-bit address `addr14`.
    ///
    /// For `$3F00–$3FFF` palette-refill reads (`$2007`), `addr14` preserves the
    /// original `$3Fxx` address for mapper observation; ordinary CIRAM wiring
    /// maps it to the same nametable byte as `addr14 & !0x1000`.
    fn read_vram(&mut self, addr14: u16) -> u8;

    /// Read a background tile index or one of its two pattern planes.
    /// Attribute, dummy, sprite and CPU accesses use ordinary VRAM reads.
    fn read_background(&mut self, addr14: u16) -> u8 {
        self.read_vram(addr14)
    }

    /// Execute an external PPU `/WR` strobe at raw 14-bit address `addr14` (`$0000–$3EFF`).
    fn write_vram(&mut self, addr14: u16, value: u8);

    /// Read one byte from primary OAM (`0..=255`).
    fn read_oam(&self, index: u8) -> u8;

    /// Read one byte from primary OAM during a mutable bus step (e.g. debugger capture).
    fn read_oam_mut(&mut self, index: u8) -> u8 {
        self.read_oam(index)
    }

    /// Write one byte to primary OAM (`0..=255`).
    fn write_oam(&mut self, index: u8, value: u8);

    /// Read one 6-bit entry from internal palette RAM (`index` in `0..32`, aliases resolved).
    fn read_palette(&self, index: usize) -> u8;

    /// Read one 6-bit palette entry during a mutable bus step (e.g. debugger capture).
    fn read_palette_mut(&mut self, index: usize) -> u8 {
        self.read_palette(index)
    }

    /// Write one 6-bit entry to internal palette RAM (`index` in `0..32`, aliases resolved).
    fn write_palette(&mut self, index: usize, value: u8);
}

/// Self-contained array-backed [`PpuBus`] for standalone `top-ppu` execution and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayPpuBus {
    /// 8 KiB CHR ROM/RAM (`$0000–$1FFF`).
    pub chr: [u8; 8_192],
    /// 2 KiB console nametable RAM (`$2000–$3FFF`).
    pub ciram: [u8; 2_048],
    /// 256-byte primary OAM.
    pub oam: [u8; 256],
    /// 32-byte internal palette RAM.
    pub palette: [u8; 32],
    /// `true` for vertical mirroring (`CIRAM A10 = PPU A10`), `false` for horizontal.
    pub vertical_mirroring: bool,
    /// Whether CHR writes (`$0000–$1FFF`) are permitted (CHR-RAM vs CHR-ROM).
    pub chr_writable: bool,
    /// Last raw 14-bit address published on the external PPU bus.
    pub last_observed_addr: u16,
    /// Total count of `observe_addr` transitions seen on the external PPU bus.
    pub observe_count: u64,
    /// Total count of `read_vram` `/RD` strobes seen on the external PPU bus.
    pub read_count: u64,
    /// Total count of `write_vram` `/WR` strobes seen on the external PPU bus.
    pub write_count: u64,
}

impl ArrayPpuBus {
    /// Construct a zero-initialized bus with writable CHR-RAM and horizontal mirroring.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            chr: [0; 8_192],
            ciram: [0; 2_048],
            oam: [0; 256],
            palette: [0; 32],
            vertical_mirroring: false,
            chr_writable: true,
            last_observed_addr: 0,
            observe_count: 0,
            read_count: 0,
            write_count: 0,
        }
    }

    #[must_use]
    const fn ciram_offset(&self, addr14: u16) -> usize {
        let offset = addr14 & 0x0fff;
        let idx = if self.vertical_mirroring {
            offset & 0x07ff
        } else {
            ((offset & 0x0800) >> 1) | (offset & 0x03ff)
        };
        #[allow(
            clippy::cast_lossless,
            reason = "From<u16> for usize is not const on stable Rust"
        )]
        {
            idx as usize
        }
    }
}

impl Default for ArrayPpuBus {
    fn default() -> Self {
        Self::new()
    }
}

impl PpuBus for ArrayPpuBus {
    fn observe_addr(&mut self, addr14: u16) {
        self.last_observed_addr = addr14 & 0x3fff;
        self.observe_count = self.observe_count.wrapping_add(1);
    }

    fn read_vram(&mut self, addr14: u16) -> u8 {
        let addr = addr14 & 0x3fff;
        self.read_count = self.read_count.wrapping_add(1);
        if addr < 0x2000 {
            self.chr[usize::from(addr)]
        } else {
            self.ciram[self.ciram_offset(addr)]
        }
    }

    fn write_vram(&mut self, addr14: u16, value: u8) {
        let addr = addr14 & 0x3fff;
        self.write_count = self.write_count.wrapping_add(1);
        if addr < 0x2000 {
            if self.chr_writable {
                self.chr[usize::from(addr)] = value;
            }
        } else {
            let offset = self.ciram_offset(addr);
            self.ciram[offset] = value;
        }
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.oam[usize::from(index)]
    }

    fn write_oam(&mut self, index: u8, value: u8) {
        self.oam[usize::from(index)] = value;
    }

    fn read_palette(&self, index: usize) -> u8 {
        self.palette[index & 0x1f] & 0x3f
    }

    fn write_palette(&mut self, index: usize, value: u8) {
        self.palette[index & 0x1f] = value & 0x3f;
    }
}
