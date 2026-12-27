// SPDX-License-Identifier: MPL-2.0
//! CPS-B register and graphics PAL selection.
//!
//! ## Used in
//! CPS-1 B/C board combinations. Includes S9263B conversions.
//!
//! ## Overview
//! A C-board layout selects register offsets independently of the B-board
//! socket decoder. Graphics banks are 2 MiB.
//!
//! ## Register / port map
//! Offsets below are byte addresses relative to CPS-B. Each layout describes
//! layer order, palette enables, four pen masks, optional ID and multiply ports.
//!
//! ## Behaviour and quirks
//! 1. B-04 scatters priority groups around the layer port. Single-source \[1].
//! 2. Native codes select sockets before bank-relative address wrapping.
//!    Unselected outputs are transparent. Inferred \[2].
//! 3. The EE/UE revisions move both the block and kick port \[3].
//! 4. The 12 MHz M4–M7, YYC and Xiang Long conversions duplicate system and
//!    DIP data on D0–7 and D8–15 at 800018–1f. Kicks occupy bits 8–10 and
//!    12–14 of 800176. M4 uses B+14 for layers, a common 0e enable mask,
//!    B+12/10/0e/0c for pen masks and B+0a for palette pages. The rest
//!    keep B-21. OBJ reads the fixed 910000 page in reverse list order.
//!    Map X origins move by −12, −14 and −16 dots. Single-source \[4]\[5].
//! 5. Rainbow has standard video and input lanes. Its read-only decode at
//!    200000–2fffff drives D1 at 201200 and D6 at 281200. Other words
//!    read zero. Hyper Fighting uses ordinary Champion Edition wiring.
//!    These all retain Z80, YM2151, OKI and IPL2. M7 is distinct from
//!    Magic Delta Turbo (sf2mdt), an IPL4/MSM5205 board \[4]–\[6].
//!
//! ## Known unknowns
//! - U-5605: function of the additional M6 conversion ROM.
//! - U-5603: SFZ63B is provisional.
//! - U-5610: overlapping enables and default ID reads.
//!
//! ## References
//! - \[1] docs/research/cps1/README.md:215-295, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1_v.cpp:485-519,1753-1890,1954-2016.
//! - \[2] Same revision, cps1_v.cpp:370-421,2410-2450 and PAL evidence
//!   in docs/research/cps1/README.md:296-339.
//! - \[3] docs/research/cps1/plan.md:82-115, single-source assignments.
//! - \[4] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1.cpp:257-269,2135-2176,2210-2217,3941-3997,
//!   14549-14566,14603-14607,15088,15106-15113,15140-15142, single-source.
//! - \[5] Same revision, cps1_v.cpp:498-511,1900,1920-1929,1989-1991,
//!   2292-2300,2338-2347,2774-2790, single-source.
//! - \[6] Same revision, cps1bl_5205.cpp:413-460,566-583,1386-1388.

use alloc::boxed::Box;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cps1Variant {
    Arcade,
    Changer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Profile {
    Ffight = 1,
    Sf2,
    Sf2ee,
    Sf2ue,
    Sf2ce,
    Sfzch,
    // These discriminants are part of the saved board identity.
    Rainbow = 7,
    Sf2M,
    Sf2M4,
}

/// Immutable raster wiring derived from the saved profile.
#[derive(Clone, Copy)]
pub(crate) struct VideoWiring {
    pub fixed_obj_page: Option<u16>,
    pub reverse_obj_order: bool,
    pub scroll_origins: [usize; 3],
}

impl Profile {
    #[must_use]
    pub const fn variant(self) -> Cps1Variant {
        if matches!(self, Self::Sfzch) {
            Cps1Variant::Changer
        } else {
            Cps1Variant::Arcade
        }
    }

    #[must_use]
    pub const fn main_hz(self) -> u32 {
        if matches!(
            self,
            Self::Sf2ce | Self::Sfzch | Self::Rainbow | Self::Sf2M | Self::Sf2M4
        ) {
            12_000_000
        } else {
            10_000_000
        }
    }

    #[must_use]
    pub const fn layout(self) -> Layout {
        match self {
            Self::Ffight => Layout::B04,
            Self::Sf2 => Layout::B11,
            Self::Sf2ee | Self::Sf2ue => Layout::B18,
            Self::Sf2ce | Self::Sfzch | Self::Rainbow | Self::Sf2M => Layout::B21,
            Self::Sf2M4 => Layout::M4,
        }
    }

    #[must_use]
    pub const fn pal(self) -> Pal {
        match self {
            Self::Ffight => Pal::S224B,
            Self::Sf2 | Self::Sf2ee | Self::Sf2ue => Pal::Stf29,
            Self::Sf2ce | Self::Rainbow | Self::Sf2M | Self::Sf2M4 => Pal::S9263B,
            Self::Sfzch => Pal::Sfz63B,
        }
    }

    pub(crate) const fn m_series(self) -> bool {
        matches!(self, Self::Sf2M | Self::Sf2M4)
    }

    pub(crate) const fn video_wiring(self) -> VideoWiring {
        if self.m_series() {
            VideoWiring {
                fixed_obj_page: Some(0x9100),
                reverse_obj_order: true,
                scroll_origins: [12, 14, 16],
            }
        } else {
            VideoWiring {
                fixed_obj_page: None,
                reverse_obj_order: false,
                scroll_origins: [0; 3],
            }
        }
    }

    pub(crate) const fn b_base(self) -> u32 {
        if matches!(self, Self::Sf2ee | Self::Sf2ue) {
            0x80_01c0
        } else {
            0x80_0140
        }
    }

    pub(crate) const fn kicks(self) -> Option<usize> {
        match self {
            Self::Sf2ee | Self::Sf2ue => Some(0x3c),
            Self::Sf2 | Self::Sf2ce | Self::Rainbow | Self::Sf2M | Self::Sf2M4 => Some(0x36),
            _ => None,
        }
    }

    /// Physical byte counts for program, graphics, Z80 and sample sockets.
    /// Inventory checked against the pinned media records in \[3], including
    /// the continued sound ROM, without counting the staging gap.
    #[must_use]
    pub const fn lengths(self) -> [usize; 4] {
        let (program, graphics) = match self {
            Self::Ffight => (0x10_0000, 0x20_0000),
            Self::Sf2 | Self::Sf2ee | Self::Sf2ue => (0x10_0000, 0x60_0000),
            Self::Sf2ce | Self::Rainbow | Self::Sf2M | Self::Sf2M4 => (0x18_0000, 0x60_0000),
            Self::Sfzch => (0x20_0000, 0x80_0000),
        };
        [program, graphics, 0x1_0000, 0x4_0000]
    }
}

/// Physical, contiguous regions after interleave and word swapping.
/// The audio file has no artificial gap between fixed and banked halves.
pub struct Regions {
    pub program: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub samples: Box<[u8]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Program,
    Graphics,
    Audio,
    Samples,
}

impl Regions {
    pub(crate) fn identity(&self, profile: Profile) -> Result<[u64; 4], RegionError> {
        let bytes = [&self.program, &self.graphics, &self.audio, &self.samples];
        let errors = [
            RegionError::Program,
            RegionError::Graphics,
            RegionError::Audio,
            RegionError::Samples,
        ];
        for ((region, expected), error) in bytes.into_iter().zip(profile.lengths()).zip(errors) {
            if region.len() != expected {
                return Err(error);
            }
        }
        Ok(bytes.map(|data| top_state::xxh64(0, data)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Obj,
    Scroll1,
    Scroll2,
    Scroll3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pal {
    S224B,
    Stf29,
    S9263B,
    Cc63B,
    Kr63B,
    Sfz63B,
    Tk263B,
    Lw621,
    St24M1,
}

impl Pal {
    /// Byte address of a native code, or no selected socket.
    #[must_use]
    pub fn address(self, source: Source, code: u16) -> Option<usize> {
        let code = if source == Source::Scroll3 {
            code & 0x3fff
        } else {
            code
        };
        let stride = [128, 64, 128, 512][source as usize];
        let windows: [(u16, u16, Option<usize>); 4] = match self {
            Self::S224B => [
                (0, 0x21ff, None),
                (0x4400, 0x4bff, None),
                (0x3000, 0x3fff, None),
                (0x980, 0xbff, None),
            ],
            Self::Stf29 | Self::S9263B => [
                (0, 0x8fff, None),
                (0x4000, 0x4fff, Some(2)),
                (0x2800, 0x3fff, Some(2)),
                (0x400, 0x7ff, Some(2)),
            ],
            Self::Cc63B => [
                (0, 0x7fff, None),
                (0x8000, 0xffff, None),
                (0, 0x7fff, None),
                (0x1000, 0x1fff, None),
            ],
            Self::Kr63B => [
                (0, 0x67ff, None),
                (0x8000, 0x9fff, None),
                (0, 0x67ff, None),
                (0x1a00, 0x1fff, None),
            ],
            Self::Sfz63B => [(0, 0xffff, None); 4],
            Self::Tk263B => [
                (0, 0x7fff, None),
                (0, 0xffff, None),
                (0, 0x7fff, None),
                (0, 0x1fff, None),
            ],
            Self::Lw621 => [
                (0, 0x3fff, None),
                (0, 0xffff, Some(0)),
                (0, 0xffff, Some(1)),
                (0, 0x3fff, Some(1)),
            ],
            Self::St24M1 => [
                (0, 0x27ff, None),
                (0x7000, 0x7fff, Some(1)),
                (0x2000, 0x3fff, None),
                (0, 0xfff, Some(1)),
            ],
        };
        let (first, last, bank) = windows[source as usize];
        let linear = usize::from(code) * stride;
        (first..=last)
            .contains(&code)
            .then(|| bank.map_or(linear, |n| n * 0x20_0000 + linear % 0x20_0000))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    B01,
    B02,
    B03,
    B04,
    B05,
    B11,
    B12,
    B13,
    B14,
    B15,
    B16,
    B17,
    B18,
    B21,
    Wonders,
    Knights,
    Captcomm,
    Kod,
    VarthJ,
    Cworld2J,
    Qad,
    Wof,
    Dino,
    Punisher,
    Slammast,
    Mbombrd,
    M4,
}

#[derive(Clone, Copy)]
pub(crate) struct Ports {
    pub layer: usize,
    pub palette: usize,
    pub priority: Option<[usize; 4]>,
    pub enables: [u16; 3],
    pub id: Option<(usize, u16)>,
    pub multiply: Option<[usize; 4]>,
}

fn up(base: usize) -> [usize; 4] {
    [base, base + 2, base + 4, base + 6]
}
fn down(base: usize) -> [usize; 4] {
    [base, base - 2, base - 4, base - 6]
}

fn configured(
    layer: usize,
    palette: usize,
    priority: Option<[usize; 4]>,
    enables: [u16; 3],
    multiply: Option<[usize; 4]>,
    id: Option<(usize, u16)>,
) -> Ports {
    Ports {
        layer,
        palette,
        priority,
        enables,
        id,
        multiply,
    }
}

impl Layout {
    pub(crate) fn ports(self) -> Ports {
        let regular = |layer, ascending, enables, id| Ports {
            layer,
            palette: if ascending { layer + 10 } else { layer - 10 },
            priority: Some(if ascending {
                up(layer + 2)
            } else {
                down(layer - 2)
            }),
            enables,
            id,
            multiply: None,
        };
        let standard = [2, 4, 8];
        match self {
            Self::M4 => regular(0x14, false, [0x0e; 3], None),
            Self::B01 => regular(0x26, true, standard, None),
            Self::B02 => regular(0x2c, false, standard, Some((0x20, 2))),
            Self::B03 => regular(0x30, false, [32, 16, 8], Some((0x24, 3))),
            Self::B04 => configured(
                0x2e,
                0x2a,
                Some([0x26, 0x30, 0x28, 0x32]),
                standard,
                None,
                Some((0x20, 4)),
            ),
            Self::B05 => regular(0x28, true, [2, 8, 32], Some((0x20, 5))),
            Self::B11 => regular(0x26, true, [8, 16, 32], Some((0x32, 0x401))),
            Self::B12 => regular(0x2c, false, standard, Some((0x20, 0x402))),
            Self::B13 => regular(0x22, true, [32, 2, 4], Some((0x2e, 0x403))),
            Self::B14 => regular(0x12, true, [8, 32, 16], Some((0x1e, 0x404))),
            Self::B15 => regular(2, true, [4, 2, 32], Some((0xe, 0x405))),
            Self::B16 => regular(0xc, false, [16, 10, 10], Some((0, 0x406))),
            Self::B17 => regular(0x14, false, [8, 20, 2], Some((8, 0x407))),
            Self::B18 => regular(0x1c, false, [16, 8, 2], Some((0x10, 0x408))),
            other => other.programmable(),
        }
    }

    fn programmable(self) -> Ports {
        let standard = [2, 4, 8];
        match self {
            Self::B21 => configured(
                0x26,
                0x30,
                Some(up(0x28)),
                standard,
                Some(up(0)),
                Some((0x32, 0xffff)),
            ),
            Self::Wonders => configured(
                0x28,
                0x30,
                Some(down(0x26)),
                [32, 4, 8],
                Some(down(0xe)),
                Some((0x32, 0x800)),
            ),
            Self::Knights => configured(
                0x28,
                0x30,
                Some(down(0x26)),
                [32, 16, 2],
                Some(down(6)),
                None,
            ),
            Self::Captcomm => configured(
                0x20,
                0x30,
                Some(down(0x2e)),
                [32, 18, 18],
                Some(down(6)),
                None,
            ),
            Self::Kod => configured(
                0x20,
                0x30,
                Some(down(0x2e)),
                [48, 8, 48],
                Some(down(0x1e)),
                None,
            ),
            Self::VarthJ => configured(
                0x20,
                0x30,
                Some(down(0x2e)),
                [32, 4, 2],
                Some(down(0xe)),
                Some((0x32, 0xffff)),
            ),
            Self::Cworld2J => configured(0x20, 0x30, Some(down(0x2e)), [32, 20, 20], None, None),
            Self::Qad => configured(0x2c, 0x12, None, [20, 2, 20], None, None),
            Self::Wof => configured(0x22, 0x2c, Some(up(0x24)), [16, 8, 4], None, None),
            Self::Dino => configured(0xa, 4, Some([0xc, 0xe, 0, 2]), [22; 3], None, None),
            Self::Punisher => configured(
                0x12,
                0xc,
                Some([0x14, 0x16, 8, 0xa]),
                [4, 2, 32],
                None,
                Some((0xe, 0xc00)),
            ),
            Self::Slammast => configured(
                0x16,
                0x2c,
                Some([0, 2, 0x28, 0x2a]),
                [4, 8, 16],
                None,
                Some((0x2e, 0xc01)),
            ),
            Self::Mbombrd => configured(
                0x2a,
                0x1c,
                Some(up(0x2c)),
                [4, 8, 16],
                None,
                Some((0x1e, 0xc02)),
            ),
            _ => unreachable!("fixed CPS-B revisions have no programmable layout"),
        }
    }
}
