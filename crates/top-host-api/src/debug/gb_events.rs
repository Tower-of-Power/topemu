// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color event viewer data (`#828`): a 456-dot × 154-line
//! frame event grid and per-line PPU mode / Mode-3 growth timeline.
//!
//! # Overview
//!
//! Opt-in observation only: nothing is recorded until [`super::Probe::set_gb_events`]
//! enables capture, and turning capture off restores the zero-overhead `Play`
//! path. Records are host-side debug metadata — never serialized in savestates,
//! never part of canonical A/V digests or machine identity.

use alloc::vec::Vec;

use crate::Time;

/// Dots per ordinary Game Boy scanline (4.194304 MHz PPU clock).
pub const GB_FRAME_DOTS: u16 = 456;
/// Scanlines per Game Boy raster frame (`0..=143` visible, `144..=153` `VBlank`).
pub const GB_FRAME_LINES: u16 = 154;
/// Visible scanlines per frame (`0..=143`).
pub const GB_VISIBLE_LINES: u16 = 144;
/// Nominal Mode-2 (OAM search) length on an ordinary visible scanline.
pub const GB_BASE_MODE2_DOTS: u16 = 80;
/// Nominal Mode-3 (pixel transfer) length with `SCX & 7 == 0`, no window, and no sprites.
pub const GB_BASE_MODE3_DOTS: u16 = 172;
/// Hard per-frame record cap for retained events.
pub const MAX_GB_FRAME_EVENTS: usize = 32_768;
/// Maximum number of finalized frames retained alongside the open partial frame.
pub const MAX_GB_EVENT_FRAMES: usize = 2;

/// Filter categories for the Game Boy event viewer.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GbEventCategory {
    IoWrite,
    BlockedAccess,
    StatSource,
    OamDma,
    VramDma,
}

impl GbEventCategory {
    /// All categories in UI filter order.
    pub const ALL: [Self; 5] = [
        Self::IoWrite,
        Self::BlockedAccess,
        Self::StatSource,
        Self::OamDma,
        Self::VramDma,
    ];

    /// Zero-based slot index matching [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::IoWrite => 0,
            Self::BlockedAccess => 1,
            Self::StatSource => 2,
            Self::OamDma => 3,
            Self::VramDma => 4,
        }
    }

    /// Human-readable label for the filter bar and detail card.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IoWrite => "I/O write",
            Self::BlockedAccess => "Blocked VRAM/OAM",
            Self::StatSource => "STAT / VBlank",
            Self::OamDma => "OAM DMA",
            Self::VramDma => "HDMA / GDMA",
        }
    }
}

/// Memory target of a blocked CPU access.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GbBlockedTarget {
    Vram,
    Oam,
}

impl GbBlockedTarget {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vram => "VRAM",
            Self::Oam => "OAM",
        }
    }
}

/// Hardware arbitration cause of a blocked CPU VRAM or OAM access.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GbBlockReason {
    Ppu,
    OamDma,
    PpuAndOamDma,
}

impl GbBlockReason {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ppu => "PPU lock",
            Self::OamDma => "OAM DMA",
            Self::PpuAndOamDma => "PPU + OAM DMA",
        }
    }
}

/// Bit flags identifying active `STAT` / `VBlank` sources on [`GbEventKind::StatSource`].
pub mod gb_stat_source {
    /// Mode-0 `HBlank` `STAT` source (`STAT.3`).
    pub const HBLANK: u8 = 1 << 0;
    /// Mode-1 `VBlank` `STAT` source (`STAT.4`).
    pub const VBLANK: u8 = 1 << 1;
    /// Mode-2 OAM search `STAT` source (`STAT.5`, including the line-144 OAM pulse).
    pub const OAM: u8 = 1 << 2;
    /// `LY == LYC` coincidence `STAT` source (`STAT.6`).
    pub const LYC: u8 = 1 << 3;
    /// DMG `STAT`-write transient all-enabled pulse (`R-PPU §5`).
    pub const DMG_WRITE_BUG: u8 = 1 << 4;
    /// Dedicated `VBlank` interrupt edge (`IF.0`, line 144 + 5 dots).
    pub const VBLANK_IRQ: u8 = 1 << 5;
}

/// Names of the source bits set in a [`gb_stat_source`] bitmask.
#[must_use]
pub fn gb_stat_source_names(mask: u8) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (bit, name) in [
        (gb_stat_source::HBLANK, "HBlank (M0)"),
        (gb_stat_source::VBLANK, "VBlank (M1)"),
        (gb_stat_source::OAM, "OAM (M2)"),
        (gb_stat_source::LYC, "LY=LYC"),
        (gb_stat_source::DMG_WRITE_BUG, "DMG STAT write bug"),
        (gb_stat_source::VBLANK_IRQ, "VBlank IRQ (IF.0)"),
    ] {
        if (mask & bit) != 0 {
            out.push(name);
        }
    }
    out
}

/// What happened at a grid event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbEventKind {
    /// CPU write to `$FF00–$FF7F` or `$FFFF` (`IE`).
    IoWrite { address: u16, value: u8 },
    /// CPU read or write to VRAM (`$8000–$9FFF`) or OAM (`$FE00–$FEFF`) denied by arbitration.
    BlockedAccess {
        target: GbBlockedTarget,
        address: u16,
        write: bool,
        value: u8,
        reason: GbBlockReason,
        ppu_mode: u8,
    },
    /// `STAT` interrupt source edge, `LY == LYC` match, `STAT` OR-gate block, or `VBlank` `IF.0`.
    StatSource {
        /// Bitmask of [`gb_stat_source`] flags involved in this edge.
        sources: u8,
        /// Writable `STAT` enable bits shifted down (`0..4`: HBlank/VBlank/OAM/LYC).
        enabled_mask: u8,
        /// `IF.1` (`STAT`) or `IF.0` (`VBlank`) rose on this edge.
        irq_fired: bool,
        /// An enabled `STAT` source rose while the `STAT` OR-gate wire was already high.
        blocked_by_wire: bool,
        ly: u8,
        lyc: u8,
    },
    /// OAM DMA (`$FF46`) transfer span from M2 start through completion or restart.
    OamDma {
        source_page: u8,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
        restarted: bool,
    },
    /// One CGB `HBlank` VRAM DMA (`HDMA`, `$FF55` bit 7 = 1) 16-byte block burst.
    HdmaBlock {
        src: u16,
        dst: u16,
        vbk: u8,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
    },
    /// One CGB General-Purpose VRAM DMA (`GDMA`, `$FF55` bit 7 = 0) burst.
    Gdma {
        src: u16,
        dst: u16,
        vbk: u8,
        blocks: u16,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
    },
}

impl GbEventKind {
    /// Filter category of this event.
    #[must_use]
    pub const fn category(self) -> GbEventCategory {
        match self {
            Self::IoWrite { .. } => GbEventCategory::IoWrite,
            Self::BlockedAccess { .. } => GbEventCategory::BlockedAccess,
            Self::StatSource { .. } => GbEventCategory::StatSource,
            Self::OamDma { .. } => GbEventCategory::OamDma,
            Self::HdmaBlock { .. } | Self::Gdma { .. } => GbEventCategory::VramDma,
        }
    }

    /// Associated hardware I/O register address, when applicable.
    #[must_use]
    pub const fn register_address(self) -> Option<u16> {
        match self {
            Self::IoWrite { address, .. } => Some(address),
            Self::StatSource { .. } => Some(0xff41),
            Self::OamDma { .. } => Some(0xff46),
            Self::HdmaBlock { .. } | Self::Gdma { .. } => Some(0xff55),
            Self::BlockedAccess { .. } => None,
        }
    }

    /// Canonical hardware I/O register name, when applicable.
    #[must_use]
    pub const fn register_name(self) -> Option<&'static str> {
        match self.register_address() {
            Some(addr) => gb_io_register_name(addr),
            None => None,
        }
    }

    /// Horizontal span in PPU dots for grid rendering (`1` for point events).
    #[must_use]
    pub const fn span_dots(self) -> u16 {
        match self {
            Self::OamDma { duration_dots, .. }
            | Self::HdmaBlock { duration_dots, .. }
            | Self::Gdma { duration_dots, .. } => {
                if duration_dots == 0 {
                    1
                } else {
                    duration_dots
                }
            }
            Self::IoWrite { .. } | Self::BlockedAccess { .. } | Self::StatSource { .. } => 1,
        }
    }
}

/// One captured event positioned on the 456-dot × 154-line frame grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbFrameEvent {
    /// Monotonic sequence number within the capture epoch.
    pub seq: u64,
    /// Absolute `DomainId::Gb` tick of the event (start tick for DMA blocks).
    pub tick: u64,
    /// Physical scanline (`0..=153`).
    pub line: u8,
    /// Physical dot within the scanline (`0..=455`).
    pub dot: u16,
    /// Whether the LCD was enabled when this event occurred.
    pub lcd_enabled: bool,
    /// Issuing or active SM83 instruction PC (`$0000–$FFFF`).
    pub pc: u16,
    /// Active memory bank of `pc` when the instruction started (`BB:AAAA`).
    pub bank: u16,
    pub kind: GbEventKind,
}

impl GbFrameEvent {
    /// Associated I/O register name, when this event targets or reflects an I/O register.
    #[must_use]
    pub const fn register(&self) -> Option<&'static str> {
        self.kind.register_name()
    }

    /// Associated I/O register address, when applicable.
    #[must_use]
    pub const fn register_address(&self) -> Option<u16> {
        self.kind.register_address()
    }
}

/// Breakdown of why Mode 3 stretched past its 172-dot baseline on one visible scanline.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbMode3Penalties {
    /// Fine horizontal scroll alignment discard dots (`SCX & 7`).
    pub scx_dots: u16,
    /// Window trigger FIFO-refill and `WX == 0` stall dots.
    pub window_dots: u16,
    /// Sprite (OBJ) service wait and 6-dot fetch stall dots.
    pub sprite_dots: u16,
    /// Any remaining non-categorized Mode-3 stall dots (e.g., mid-line zero-pixel injection).
    pub other_dots: u16,
    /// Number of window triggers on this scanline.
    pub window_triggers: u8,
    /// Objects matched during Mode-2 OAM search (`0..=10`).
    pub sprites_selected: u8,
    /// Objects serviced by the Mode-3 OBJ fetcher (`0..=10`).
    pub sprites_fetched: u8,
    /// `SCX` register value latched at Mode-3 entry.
    pub scx_at_start: u8,
}

impl GbMode3Penalties {
    /// Total attributed Mode-3 growth in dots above the 172-dot baseline.
    #[must_use]
    pub const fn total_growth(self) -> u16 {
        self.scx_dots
            .saturating_add(self.window_dots)
            .saturating_add(self.sprite_dots)
            .saturating_add(self.other_dots)
    }
}

/// Per-line PPU mode durations and Mode-3 penalty breakdown for one scanline.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbLineTimeline {
    /// Physical scanline (`0..=153`).
    pub line: u8,
    /// Total PPU dots elapsed on this line (`456` ordinarily; `448`/`449` on first line after LCD-on).
    pub total_dots: u16,
    /// Dot where Mode 2 (OAM search) began (`4` ordinarily; `0` on `VBlank` or first LCD-on line).
    pub mode2_start: u16,
    /// Dots spent in Mode 2 (OAM search; `80` ordinarily, `0` on `VBlank` or first LCD-on line).
    pub mode2_dots: u16,
    /// Dot where Mode 3 (pixel transfer) began (`84` ordinarily; `78`/`79` on first LCD-on line).
    pub mode3_start: u16,
    /// Dots spent in Mode 3 (`172 + growth` on ordinary visible lines; `0` on `VBlank`).
    pub mode3_dots: u16,
    /// Dots spent in Mode 0 (`HBlank`, including the 4 pre-Mode-2 dots on ordinary visible lines).
    pub mode0_dots: u16,
    /// Dots spent in Mode 1 (`VBlank`, lines `144..=153`).
    pub mode1_dots: u16,
    /// True while the LCD remained enabled on this line.
    pub lcd_enabled: bool,
    /// True once the scanline reached its final dot; false while still open or cut off by LCD-off.
    pub complete: bool,
    /// True on line 0 immediately after LCD enable (no Mode 2; shortened line length).
    pub first_line_after_lcd_on: bool,
    /// Mode-3 growth attribution (`SCX`, window, sprites, other).
    pub penalties: GbMode3Penalties,
}

impl GbLineTimeline {
    /// Number of dots Mode 3 grew beyond its 172-dot baseline on this scanline.
    #[must_use]
    pub const fn mode3_growth(&self) -> u16 {
        self.mode3_dots.saturating_sub(GB_BASE_MODE3_DOTS)
    }

    /// True for `VBlank` scanlines (`144..=153`).
    #[must_use]
    pub const fn is_vblank(&self) -> bool {
        self.line >= 144
    }
}

/// Owned event and scanline capture for one finalized or open Game Boy logical frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbEventFrame {
    /// Logical frame sequence index once finalized, or `None` while open.
    pub frame_index: Option<u64>,
    /// Inclusive start cut of this retained frame interval.
    pub start: Time,
    /// Exclusive end cut of this retained frame interval.
    pub end: Time,
    /// True when the capture observed the entire logical frame without gaps.
    pub complete: bool,
    /// Events in tick order (stable in observation order at ties).
    pub events: Vec<GbFrameEvent>,
    /// Per-line PPU mode timelines in observation order (up to 154 lines).
    pub lines: Vec<GbLineTimeline>,
    /// Events dropped because [`MAX_GB_FRAME_EVENTS`] was reached.
    pub lost: u64,
}

impl GbEventFrame {
    /// Look up the recorded timeline for physical scanline `line` (`0..=153`).
    #[must_use]
    pub fn line_timeline(&self, line: u8) -> Option<&GbLineTimeline> {
        self.lines.iter().rev().find(|row| row.line == line)
    }

    /// Maximum Mode-3 duration observed across visible scanlines in this frame.
    #[must_use]
    pub fn max_mode3_dots(&self) -> u16 {
        self.lines
            .iter()
            .filter(|row| !row.is_vblank())
            .map(|row| row.mode3_dots)
            .max()
            .unwrap_or(0)
    }
}

/// Owned snapshot of the Game Boy event viewer capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbEventsView {
    /// Increments on clear, savestate load, rewind, detach, or disable/re-enable.
    pub epoch: u64,
    /// Machine cut at snapshot time.
    pub cut: Time,
    /// Up to [`MAX_GB_EVENT_FRAMES`] finalized frames (oldest first) plus one open frame.
    pub frames: Vec<GbEventFrame>,
    /// Finalized frames evicted by the bounded frame-history limit.
    pub evicted_frames: u64,
    /// Forward observation gaps (unobserved execution between captured passes).
    pub gaps: u64,
}

/// Canonical DMG/CGB hardware I/O register name for `$FF00–$FF7F` and `$FFFF`.
#[must_use]
pub const fn gb_io_register_name(address: u16) -> Option<&'static str> {
    match address {
        0xff00 => Some("P1"),
        0xff01 => Some("SB"),
        0xff02 => Some("SC"),
        0xff04 => Some("DIV"),
        0xff05 => Some("TIMA"),
        0xff06 => Some("TMA"),
        0xff07 => Some("TAC"),
        0xff0f => Some("IF"),
        0xff10 => Some("NR10"),
        0xff11 => Some("NR11"),
        0xff12 => Some("NR12"),
        0xff13 => Some("NR13"),
        0xff14 => Some("NR14"),
        0xff16 => Some("NR21"),
        0xff17 => Some("NR22"),
        0xff18 => Some("NR23"),
        0xff19 => Some("NR24"),
        0xff1a => Some("NR30"),
        0xff1b => Some("NR31"),
        0xff1c => Some("NR32"),
        0xff1d => Some("NR33"),
        0xff1e => Some("NR34"),
        0xff20 => Some("NR41"),
        0xff21 => Some("NR42"),
        0xff22 => Some("NR43"),
        0xff23 => Some("NR44"),
        0xff24 => Some("NR50"),
        0xff25 => Some("NR51"),
        0xff26 => Some("NR52"),
        0xff30 => Some("WAVE0"),
        0xff31 => Some("WAVE1"),
        0xff32 => Some("WAVE2"),
        0xff33 => Some("WAVE3"),
        0xff34 => Some("WAVE4"),
        0xff35 => Some("WAVE5"),
        0xff36 => Some("WAVE6"),
        0xff37 => Some("WAVE7"),
        0xff38 => Some("WAVE8"),
        0xff39 => Some("WAVE9"),
        0xff3a => Some("WAVEA"),
        0xff3b => Some("WAVEB"),
        0xff3c => Some("WAVEC"),
        0xff3d => Some("WAVED"),
        0xff3e => Some("WAVEE"),
        0xff3f => Some("WAVEF"),
        0xff40 => Some("LCDC"),
        0xff41 => Some("STAT"),
        0xff42 => Some("SCY"),
        0xff43 => Some("SCX"),
        0xff44 => Some("LY"),
        0xff45 => Some("LYC"),
        0xff46 => Some("DMA"),
        0xff47 => Some("BGP"),
        0xff48 => Some("OBP0"),
        0xff49 => Some("OBP1"),
        0xff4a => Some("WY"),
        0xff4b => Some("WX"),
        0xff4c => Some("KEY0"),
        0xff4d => Some("KEY1"),
        0xff4f => Some("VBK"),
        0xff50 => Some("BOOT"),
        0xff51 => Some("HDMA1"),
        0xff52 => Some("HDMA2"),
        0xff53 => Some("HDMA3"),
        0xff54 => Some("HDMA4"),
        0xff55 => Some("HDMA5"),
        0xff56 => Some("RP"),
        0xff68 => Some("BCPS"),
        0xff69 => Some("BCPD"),
        0xff6a => Some("OCPS"),
        0xff6b => Some("OCPD"),
        0xff6c => Some("OPRI"),
        0xff70 => Some("SVBK"),
        0xff72 => Some("FF72"),
        0xff73 => Some("FF73"),
        0xff74 => Some("FF74"),
        0xff75 => Some("FF75"),
        0xff76 => Some("PCM12"),
        0xff77 => Some("PCM34"),
        0xffff => Some("IE"),
        _ => None,
    }
}

/// Resolve a Game Boy I/O register name or alias (case-insensitive) to its 16-bit address.
#[must_use]
pub fn gb_io_register_address(name: &str) -> Option<u16> {
    const ALIASES: &[(&str, u16)] = &[
        ("P1", 0xff00),
        ("JOYP", 0xff00),
        ("SB", 0xff01),
        ("SC", 0xff02),
        ("DIV", 0xff04),
        ("TIMA", 0xff05),
        ("TMA", 0xff06),
        ("TAC", 0xff07),
        ("IF", 0xff0f),
        ("NR10", 0xff10),
        ("NR11", 0xff11),
        ("NR12", 0xff12),
        ("NR13", 0xff13),
        ("NR14", 0xff14),
        ("NR21", 0xff16),
        ("NR22", 0xff17),
        ("NR23", 0xff18),
        ("NR24", 0xff19),
        ("NR30", 0xff1a),
        ("NR31", 0xff1b),
        ("NR32", 0xff1c),
        ("NR33", 0xff1d),
        ("NR34", 0xff1e),
        ("NR41", 0xff20),
        ("NR42", 0xff21),
        ("NR43", 0xff22),
        ("NR44", 0xff23),
        ("NR50", 0xff24),
        ("NR51", 0xff25),
        ("NR52", 0xff26),
        ("LCDC", 0xff40),
        ("STAT", 0xff41),
        ("SCY", 0xff42),
        ("SCX", 0xff43),
        ("LY", 0xff44),
        ("LYC", 0xff45),
        ("DMA", 0xff46),
        ("BGP", 0xff47),
        ("OBP0", 0xff48),
        ("OBP1", 0xff49),
        ("WY", 0xff4a),
        ("WX", 0xff4b),
        ("KEY0", 0xff4c),
        ("SYS", 0xff4c),
        ("KEY1", 0xff4d),
        ("SPD", 0xff4d),
        ("VBK", 0xff4f),
        ("BOOT", 0xff50),
        ("BANK", 0xff50),
        ("HDMA1", 0xff51),
        ("HDMA2", 0xff52),
        ("HDMA3", 0xff53),
        ("HDMA4", 0xff54),
        ("HDMA5", 0xff55),
        ("RP", 0xff56),
        ("BCPS", 0xff68),
        ("BGPI", 0xff68),
        ("BCPD", 0xff69),
        ("BGPD", 0xff69),
        ("OCPS", 0xff6a),
        ("OBPI", 0xff6a),
        ("OCPD", 0xff6b),
        ("OBPD", 0xff6b),
        ("OPRI", 0xff6c),
        ("SVBK", 0xff70),
        ("WBK", 0xff70),
        ("PCM12", 0xff76),
        ("PCM34", 0xff77),
        ("IE", 0xffff),
    ];
    let trimmed = name.trim();
    ALIASES
        .iter()
        .find(|&&(reg, _)| reg.eq_ignore_ascii_case(trimmed))
        .map(|&(_, addr)| addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_names_and_aliases_round_trip() {
        assert_eq!(gb_io_register_name(0xff40), Some("LCDC"));
        assert_eq!(gb_io_register_name(0xff43), Some("SCX"));
        assert_eq!(gb_io_register_name(0xff55), Some("HDMA5"));
        assert_eq!(gb_io_register_name(0xffff), Some("IE"));
        assert_eq!(gb_io_register_name(0xff03), None);
        assert_eq!(gb_io_register_address("joyp"), Some(0xff00));
        assert_eq!(gb_io_register_address("BGPI"), Some(0xff68));
        assert_eq!(gb_io_register_address("wbk"), Some(0xff70));
        assert_eq!(gb_io_register_address("ie"), Some(0xffff));
    }

    #[test]
    fn categories_index_matches_all() {
        for (slot, category) in GbEventCategory::ALL.into_iter().enumerate() {
            assert_eq!(category.index(), slot);
        }
        assert_eq!(
            GbEventKind::IoWrite {
                address: 0xff43,
                value: 3
            }
            .register_name(),
            Some("SCX")
        );
        assert_eq!(
            GbEventKind::HdmaBlock {
                src: 0xc000,
                dst: 0x8000,
                vbk: 0,
                bytes: 16,
                duration_dots: 36,
                completed: true,
            }
            .span_dots(),
            36
        );
    }

    #[test]
    fn mode3_penalties_and_growth_reconcile() {
        let line = GbLineTimeline {
            line: 10,
            total_dots: 456,
            mode2_start: 4,
            mode2_dots: 80,
            mode3_start: 84,
            mode3_dots: 193,
            mode0_dots: 183,
            mode1_dots: 0,
            lcd_enabled: true,
            complete: true,
            first_line_after_lcd_on: false,
            penalties: GbMode3Penalties {
                scx_dots: 5,
                window_dots: 6,
                sprite_dots: 10,
                other_dots: 0,
                window_triggers: 1,
                sprites_selected: 1,
                sprites_fetched: 1,
                scx_at_start: 5,
            },
        };
        assert_eq!(line.mode3_growth(), 21);
        assert_eq!(line.penalties.total_growth(), 21);
        assert!(!line.is_vblank());
    }
}
