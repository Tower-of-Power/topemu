// SPDX-License-Identifier: MPL-2.0
//! Coupled Ricoh resistor-ladder DACs (S-NES-APU §8, ADR-0029 §5.2).

use top_bus::av::SourceId;

/// Canonical AV source for the native NES APU.
pub const NES_APU_SOURCE: SourceId = SourceId::NesApu;

/// Exact rounded Q15 output for the sum of the two pulse DAC codes.
pub const PULSE_LUT: [u16; 31] = [
    0, 382, 754, 1118, 1474, 1821, 2160, 2491, 2815, 3132, 3442, 3745, 4042, 4332, 4616, 4895,
    5167, 5434, 5696, 5953, 6204, 6450, 6692, 6929, 7162, 7390, 7614, 7834, 8050, 8262, 8470,
];

/// Native digital channel levels before the two non-linear DACs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuStems {
    /// Pulse 1 DAC code (0–15).
    pub pulse1: u8,
    /// Pulse 2 DAC code (0–15).
    pub pulse2: u8,
    /// Triangle DAC code (0–15).
    pub triangle: u8,
    /// Noise DAC code (0–15).
    pub noise: u8,
    /// DMC DAC code (0–127).
    pub dmc: u8,
}

pub(crate) fn tnd(stems: ApuStems) -> u16 {
    let n = 277_111_758 * u64::from(stems.triangle.min(15))
        + 186_242_826 * u64::from(stems.noise.min(15))
        + 100_706_707 * u64::from(stems.dmc.min(127));
    let denominator = 227_979_843_306_600 + 10_000 * n;
    u16::try_from((523_583_893 * n + denominator / 2) / denominator).unwrap_or(u16::MAX)
}

/// Canonical NES / Famicom integer mixer revision bound into machine identity
/// (ADR-0029 §5.2, §7.1, `S-NES-EXP` §7).
///
/// Any change to native DAC quantization, expansion-audio weights, relative
/// polarity, or `N163` output policy that alters canonical 48 kHz PCM appends
/// a new revision discriminant here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NesMixerRevision {
    /// Baseline canonical Ricoh DAC plus signed Q15 expansion-stem mixer (`mixer_rev = 1`).
    V1 = 1,
}

impl NesMixerRevision {
    /// Current default canonical mixer revision.
    pub const CURRENT: Self = Self::V1;

    /// Decode a wire discriminant into a canonical mixer revision.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::V1),
            _ => None,
        }
    }

    /// Stable wire discriminant for machine identity and serialized snapshots.
    #[must_use]
    pub const fn wire_id(self) -> u8 {
        self as u8
    }
}

/// Console expansion-audio return routing profile (ADR-0029 §1.2, §5.2,
/// `S-NES-APU` §9, `S-NES-EXP` §7).
///
/// Distinct variants isolate stock consoles from hardware-modified consoles
/// and cartridge adapters in machine identity, leaving room for future
/// calibrated gain curves under later [`NesMixerRevision`] versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExpansionAudioRouting {
    /// Stock NES (`NES-001` / `NES-101` / PAL NES) or unrouted baseline with no cartridge audio return.
    StockNesNone = 0,
    /// Stock Famicom (`HVC-001` / `HVC-101`) cartridge pin 45/46 audio return loop.
    StockFamicomLoop = 1,
    /// Hardware-modified `NES-001` bridging bottom expansion-port pin 3 to cartridge `EXP6`.
    Nes001ExpAudioMod = 2,
    /// Cartridge adapter passthrough routing expansion audio into the console mixer.
    AdapterPassthrough = 3,
}

impl ExpansionAudioRouting {
    /// Decode a wire discriminant into an expansion-audio routing profile.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::StockNesNone),
            1 => Some(Self::StockFamicomLoop),
            2 => Some(Self::Nes001ExpAudioMod),
            3 => Some(Self::AdapterPassthrough),
            _ => None,
        }
    }

    /// Stable wire discriminant for machine identity and serialized snapshots.
    #[must_use]
    pub const fn wire_id(self) -> u8 {
        self as u8
    }

    /// Whether this console routing path admits cartridge expansion audio.
    #[must_use]
    pub const fn allows_expansion_audio(self) -> bool {
        matches!(
            self,
            Self::StockFamicomLoop | Self::Nes001ExpAudioMod | Self::AdapterPassthrough
        )
    }

    /// Apply this console routing gate to a board-scaled, signed Q15 expansion stem.
    #[must_use]
    pub const fn route_expansion(self, sample: i16) -> i16 {
        match self {
            Self::StockNesNone => 0,
            Self::StockFamicomLoop | Self::Nes001ExpAudioMod | Self::AdapterPassthrough => sample,
        }
    }
}

/// Mix both native DAC pins and an optional board-scaled, signed Q15 input.
/// The board supplies zero when its cartridge audio return is disconnected.
#[must_use]
pub fn mix(stems: ApuStems, expansion: i16) -> i32 {
    let pulse = usize::from(stems.pulse1.min(15) + stems.pulse2.min(15));
    i32::from(PULSE_LUT[pulse]) + i32::from(tnd(stems)) + i32::from(expansion)
}

/// Mix both native DAC pins and an expansion-audio stem under an explicit
/// canonical mixer revision and console routing profile (ADR-0029 §5.2).
#[must_use]
pub fn mix_versioned(
    revision: NesMixerRevision,
    routing: ExpansionAudioRouting,
    stems: ApuStems,
    expansion: i16,
) -> i32 {
    match revision {
        NesMixerRevision::V1 => mix(stems, routing.route_expansion(expansion)),
    }
}
