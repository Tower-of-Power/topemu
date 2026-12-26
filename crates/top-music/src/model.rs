// SPDX-License-Identifier: MPL-2.0
//! Versioned song, arrangement, instrument and sample data for `TopSound`.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CHANNELS: usize = 10;
pub const SCHEMA: u32 = 10;
pub const ENGINE: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    Md,
    Sms,
    Gg,
    #[serde(rename = "sg1000")]
    Sg1000,
    #[serde(rename = "sms-fm")]
    SmsFm,
    #[serde(rename = "sms-fm-rhythm")]
    SmsFmRhythm,
    #[serde(rename = "ngcd")]
    Ngcd,
    /// Neo Geo AES / MVS cartridge: YM2610 with FM, SSG, ADPCM-A and ADPCM-B.
    #[serde(rename = "neogeo")]
    NeoGeo,
    /// Atari 2600: the two TIA audio channels.
    #[serde(rename = "a2600")]
    A2600,
    /// Atari 7800 with the console TIA and one cartridge POKEY.
    A7800,
    /// Neo Geo Pocket and Pocket Color: T6W28 and two direct DACs.
    #[serde(rename = "ngp")]
    Ngp,
    /// Atari Lynx: Mikey's four 12-bit LFSR audio channels.
    #[serde(rename = "lynx")]
    Lynx,
    /// Game Boy and Game Boy Color: four-channel APU (two pulses, wave, noise).
    #[serde(rename = "gb")]
    Gb,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Expansion {
    #[default]
    None,
    MegaCd,
    X32,
}

impl Expansion {
    #[must_use]
    pub const fn audio(self) -> top_sound_rig::MdExpansion {
        match self {
            Self::None => top_sound_rig::MdExpansion::None,
            Self::MegaCd => top_sound_rig::MdExpansion::MegaCd,
            Self::X32 => top_sound_rig::MdExpansion::X32,
        }
    }

    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    #[must_use]
    pub const fn channel_names(self) -> &'static [&'static str] {
        match self {
            Self::None => &[],
            Self::MegaCd => &[
                "PCM1", "PCM2", "PCM3", "PCM4", "PCM5", "PCM6", "PCM7", "PCM8",
            ],
            Self::X32 => &["PWM L", "PWM R"],
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Mega Drive",
            Self::MegaCd => "Mega Drive + Mega CD",
            Self::X32 => "Mega Drive + 32X",
        }
    }
}

pub const DEFAULT_PWM_RATE: u32 = 22_050;

const MD_NAMES: &[&str] = &[
    "FM1", "FM2", "FM3", "FM4", "FM5", "FM6", "PSG1", "PSG2", "PSG3", "Noise",
];
const PSG_NAMES: &[&str] = &["PSG1", "PSG2", "PSG3", "Noise"];
const OPLL_NAMES: &[&str] = &[
    "PSG1", "PSG2", "PSG3", "Noise", "FM1", "FM2", "FM3", "FM4", "FM5", "FM6", "FM7", "FM8", "FM9",
];
pub const NGCD_NAMES: &[&str] = &[
    "FM1", "FM2", "FM3", "FM4", "SSG1", "SSG2", "SSG3", "ADPCM-A1", "ADPCM-A2", "ADPCM-A3",
    "ADPCM-A4", "ADPCM-A5", "ADPCM-A6",
];
/// The fourteen YM2610 channels on a Neo Geo AES / MVS cartridge.
pub const NEOGEO_NAMES: &[&str] = &[
    "FM1", "FM2", "FM3", "FM4", "SSG1", "SSG2", "SSG3", "ADPCM-A1", "ADPCM-A2", "ADPCM-A3",
    "ADPCM-A4", "ADPCM-A5", "ADPCM-A6", "ADPCM-B",
];
/// The two TIA audio channels, named for their registers.
pub const A2600_NAMES: &[&str] = &["AUD0", "AUD1"];
/// T6W28 voices, then the two direct DACs. Tone numbers are the chip's, from 1.
pub const NGP_NAMES: &[&str] = &["Tone 1", "Tone 2", "Tone 3", "Noise", "DAC L", "DAC R"];
/// Mikey's four LFSR audio channels.
pub const LYNX_NAMES: &[&str] = &["AUD0", "AUD1", "AUD2", "AUD3"];
/// The four Game Boy APU channels: Pulse 1 (with sweep), Pulse 2, Wave and Noise.
pub const GB_NAMES: &[&str] = &["Pulse 1", "Pulse 2", "Wave", "Noise"];
const RHYTHM_NAMES: &[&str] = &[
    "PSG1",
    "PSG2",
    "PSG3",
    "Noise",
    "FM1",
    "FM2",
    "FM3",
    "FM4",
    "FM5",
    "FM6",
    "Bass Drum",
    "Snare",
    "Tom",
    "Cymbal",
    "Hi-Hat",
];

impl System {
    #[must_use]
    pub const fn channel_names(self) -> &'static [&'static str] {
        match self {
            Self::Md => MD_NAMES,
            Self::Sms | Self::Gg | Self::Sg1000 => PSG_NAMES,
            Self::SmsFm => OPLL_NAMES,
            Self::SmsFmRhythm => RHYTHM_NAMES,
            Self::Ngcd => NGCD_NAMES,
            Self::NeoGeo => NEOGEO_NAMES,
            Self::A2600 => A2600_NAMES,
            Self::A7800 => &["TIA0", "TIA1", "POKEY1", "POKEY2", "POKEY3", "POKEY4"],
            Self::Ngp => NGP_NAMES,
            Self::Lynx => LYNX_NAMES,
            Self::Gb => GB_NAMES,
        }
    }

    #[must_use]
    pub const fn has_opll(self) -> bool {
        matches!(self, Self::SmsFm | Self::SmsFmRhythm)
    }

    #[must_use]
    pub const fn volume_max(self, channel: usize) -> u8 {
        if matches!(self, Self::Ngcd | Self::NeoGeo) {
            match channel {
                0..=3 => 127,
                7..=12 => 31,
                13 if matches!(self, Self::NeoGeo) => 255,
                _ => 15,
            }
        } else if (matches!(self, Self::Md) && channel < 6) || matches!(self, Self::Lynx) {
            127
        } else {
            15
        }
    }

    #[must_use]
    pub const fn compatible(self, instrument: &Instrument, channel: usize) -> bool {
        if channel >= self.channel_names().len() {
            return false;
        }
        match instrument {
            Instrument::Fm(_) => {
                (matches!(self, Self::Md) && channel < 6)
                    || (matches!(self, Self::Ngcd | Self::NeoGeo) && channel < 4)
            }
            Instrument::Psg(_) => {
                if matches!(self, Self::Md) {
                    channel >= 6
                } else if matches!(self, Self::Ngcd | Self::NeoGeo) {
                    matches!(channel, 4..7)
                } else if matches!(self, Self::Ngp) {
                    channel < 4
                } else {
                    !matches!(self, Self::A2600 | Self::A7800 | Self::Lynx | Self::Gb)
                        && channel < 4
                }
            }
            Instrument::Tia(_) => matches!(self, Self::A2600 | Self::A7800) && channel < 2,
            Instrument::Pokey(_) => matches!(self, Self::A7800) && channel >= 2,
            Instrument::Lynx(_) => matches!(self, Self::Lynx),
            Instrument::Gb(_) => matches!(self, Self::Gb),
            Instrument::AdpcmA(_) => {
                matches!(self, Self::Ngcd | Self::NeoGeo) && matches!(channel, 7..13)
            }
            Instrument::AdpcmB(_) => matches!(self, Self::NeoGeo) && channel == 13,
            Instrument::Dac(_) => {
                (matches!(self, Self::Md) && channel == 5)
                    || (matches!(self, Self::Ngp) && matches!(channel, 4..=5))
            }
            Instrument::Pcm(_) | Instrument::Pwm(_) => false,
            Instrument::Ym2413(_) => {
                self.has_opll()
                    && channel >= 4
                    && !(matches!(self, Self::SmsFmRhythm) && channel >= 10)
            }
            Instrument::Rhythm(_) => matches!(self, Self::SmsFmRhythm) && channel >= 10,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum RenderProfile {
    #[serde(rename = "md-va3-ntsc-v1")]
    Ntsc,
    #[serde(rename = "md-va3-pal-v1")]
    Pal,
    #[serde(rename = "sms-ntsc-v1")]
    SmsNtsc,
    #[serde(rename = "sms-pal-v1")]
    SmsPal,
    #[serde(rename = "gg-ntsc-v1")]
    GgNtsc,
    #[serde(rename = "sg1000-ntsc-v1")]
    SgNtsc,
    #[serde(rename = "sms-fm-ntsc-v1")]
    SmsFmNtsc,
    #[serde(rename = "ngcd-v1")]
    NgcdV1,
    #[serde(rename = "neogeo-mvs-v1")]
    NeoGeoMvs,
    #[serde(rename = "neogeo-aes-v1")]
    NeoGeoAes,
    #[serde(rename = "a2600-ntsc-v1")]
    A2600Ntsc,
    #[serde(rename = "a2600-pal-v1")]
    A2600Pal,
    #[serde(rename = "a7800-ntsc-v1")]
    A7800Ntsc,
    #[serde(rename = "a7800-pal-v1")]
    A7800Pal,
    #[serde(rename = "ngp-v1")]
    NgpV1,
    #[serde(rename = "lynx1-v1")]
    Lynx1V1,
    #[serde(rename = "lynx2-v1")]
    Lynx2V1,
    #[serde(rename = "gb-dmg-v1")]
    GbDmg,
    #[serde(rename = "gb-cgb-v1")]
    GbCgb,
}

/// Scanlines in one driver field of the Atari 2600 export, by region.
pub const A2600_NTSC_LINES: u64 = 262;
pub const A2600_PAL_LINES: u64 = 312;
/// Game Boy family scheduler ticks per second (`2^24 Hz`, ADR-0025 §2).
pub const GB_TICKS_PER_SECOND: u64 = top_sound_rig::gb::TICKS_PER_SECOND;
/// Scheduler ticks per 2,097,152 Hz Game Boy APU step.
pub const GB_APU_TICK: u64 = top_sound_rig::gb::APU_TICK;
/// Scheduler ticks in one nominal Game Boy VBlank field (`154 * 456 * 4`).
pub const GB_FIELD_TICKS: u64 = top_sound_rig::gb::FIELD_TICKS;

impl RenderProfile {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ntsc => "md-va3-ntsc-v1",
            Self::Pal => "md-va3-pal-v1",
            Self::SmsNtsc => "sms-ntsc-v1",
            Self::SmsPal => "sms-pal-v1",
            Self::GgNtsc => "gg-ntsc-v1",
            Self::SgNtsc => "sg1000-ntsc-v1",
            Self::SmsFmNtsc => "sms-fm-ntsc-v1",
            Self::NgcdV1 => "ngcd-v1",
            Self::NeoGeoMvs => "neogeo-mvs-v1",
            Self::NeoGeoAes => "neogeo-aes-v1",
            Self::A2600Ntsc => "a2600-ntsc-v1",
            Self::A2600Pal => "a2600-pal-v1",
            Self::A7800Ntsc => "a7800-ntsc-v1",
            Self::A7800Pal => "a7800-pal-v1",
            Self::NgpV1 => "ngp-v1",
            Self::Lynx1V1 => "lynx1-v1",
            Self::Lynx2V1 => "lynx2-v1",
            Self::GbDmg => "gb-dmg-v1",
            Self::GbCgb => "gb-cgb-v1",
        }
    }

    #[must_use]
    pub const fn is_a2600(self) -> bool {
        matches!(self, Self::A2600Ntsc | Self::A2600Pal)
    }

    #[must_use]
    pub const fn is_a7800(self) -> bool {
        matches!(self, Self::A7800Ntsc | Self::A7800Pal)
    }

    #[must_use]
    pub const fn is_lynx(self) -> bool {
        matches!(self, Self::Lynx1V1 | Self::Lynx2V1)
    }

    #[must_use]
    pub const fn lynx_board(self) -> Option<top_sound_rig::lynx::Board> {
        match self {
            Self::Lynx1V1 => Some(top_sound_rig::lynx::Board::LynxI),
            Self::Lynx2V1 => Some(top_sound_rig::lynx::Board::LynxII),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_neogeo(self) -> bool {
        matches!(self, Self::NeoGeoMvs | Self::NeoGeoAes)
    }

    #[must_use]
    pub const fn neogeo_board(self) -> Option<top_sound_rig::neogeo::Board> {
        match self {
            Self::NeoGeoMvs => Some(top_sound_rig::neogeo::Board::Mvs),
            Self::NeoGeoAes => Some(top_sound_rig::neogeo::Board::Aes),
            _ => None,
        }
    }

    /// The single Neo Geo Pocket profile.
    #[must_use]
    pub const fn is_ngp(self) -> bool {
        matches!(self, Self::NgpV1)
    }

    /// Game Boy (DMG or CGB) profiles.
    #[must_use]
    pub const fn is_gb(self) -> bool {
        matches!(self, Self::GbDmg | Self::GbCgb)
    }

    /// Silicon variant for a Game Boy profile.
    #[must_use]
    pub const fn gb_variant(self) -> Option<top_gb_apu::Variant> {
        match self {
            Self::GbDmg => Some(top_gb_apu::Variant::Dmg),
            Self::GbCgb => Some(top_gb_apu::Variant::CgbE),
            _ => None,
        }
    }

    const fn is_sega_clock(self) -> bool {
        !matches!(self, Self::NgcdV1 | Self::NgpV1)
            && !self.is_neogeo()
            && !self.is_a2600()
            && !self.is_a7800()
            && !self.is_lynx()
            && !self.is_gb()
    }

    /// Master clocks per field for MD and 8-bit Sega boards. Use
    /// [`Self::field_ticks`] for board-independent timing.
    #[must_use]
    pub const fn field_mclk(self) -> u64 {
        debug_assert!(
            self.is_sega_clock(),
            "MD/SMS clock helper called for another board"
        );
        if self.is_pal() { 1_070_460 } else { 896_040 }
    }

    #[must_use]
    pub const fn is_pal(self) -> bool {
        matches!(
            self,
            Self::Pal | Self::SmsPal | Self::A2600Pal | Self::A7800Pal
        )
    }

    #[must_use]
    pub const fn matches_target(self, target: System) -> bool {
        matches!(
            (self, target),
            (Self::Ntsc | Self::Pal, System::Md)
                | (Self::SmsNtsc | Self::SmsPal, System::Sms)
                | (Self::GgNtsc, System::Gg)
                | (Self::SgNtsc, System::Sg1000)
                | (Self::SmsFmNtsc, System::SmsFm | System::SmsFmRhythm)
                | (Self::NgcdV1, System::Ngcd)
                | (Self::NeoGeoMvs | Self::NeoGeoAes, System::NeoGeo)
                | (Self::A2600Ntsc | Self::A2600Pal, System::A2600)
                | (Self::A7800Ntsc | Self::A7800Pal, System::A7800)
                | (Self::NgpV1, System::Ngp)
                | (Self::Lynx1V1 | Self::Lynx2V1, System::Lynx)
                | (Self::GbDmg | Self::GbCgb, System::Gb)
        )
    }

    #[must_use]
    pub const fn sms_board(self) -> Option<top_sound_rig::sms::Board> {
        use top_sound_rig::sms::Board;
        match self {
            Self::Ntsc
            | Self::Pal
            | Self::NgcdV1
            | Self::NeoGeoMvs
            | Self::NeoGeoAes
            | Self::A2600Ntsc
            | Self::A2600Pal
            | Self::A7800Ntsc
            | Self::A7800Pal
            | Self::NgpV1
            | Self::Lynx1V1
            | Self::Lynx2V1
            | Self::GbDmg
            | Self::GbCgb => None,
            Self::SmsNtsc => Some(Board::SmsNtsc),
            Self::SmsPal => Some(Board::SmsPal),
            Self::GgNtsc => Some(Board::GameGear),
            Self::SgNtsc => Some(Board::Sg1000),
            Self::SmsFmNtsc => Some(Board::SmsFm),
        }
    }

    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        match self {
            Self::NgcdV1 => top_sound_rig::ngcd::FIELD_TICKS,
            Self::NeoGeoMvs => top_sound_rig::neogeo::Board::Mvs.field_ticks(),
            Self::NeoGeoAes => top_sound_rig::neogeo::Board::Aes.field_ticks(),
            Self::A2600Ntsc => A2600_NTSC_LINES * top_sound_rig::a2600::LINE_TICKS,
            Self::A2600Pal => A2600_PAL_LINES * top_sound_rig::a2600::LINE_TICKS,
            Self::A7800Ntsc | Self::A7800Pal => {
                top_sound_rig::a7800::timebase(self.is_pal()).maria_field()
            }
            Self::NgpV1 => top_sound_rig::ngp::FIELD_TICKS,
            Self::Lynx1V1 | Self::Lynx2V1 => top_sound_rig::lynx::FIELD_TICKS,
            Self::GbDmg | Self::GbCgb => GB_FIELD_TICKS,
            _ => self.field_mclk() * 3,
        }
    }

    #[must_use]
    pub const fn tick_hz(self) -> u64 {
        match self {
            Self::NgcdV1 => top_sound_rig::ngcd::TICKS_PER_SECOND,
            Self::NeoGeoMvs => top_sound_rig::neogeo::Board::Mvs.ticks_per_second(),
            Self::NeoGeoAes => top_sound_rig::neogeo::Board::Aes.ticks_per_second(),
            Self::A2600Ntsc | Self::A2600Pal => {
                top_sound_rig::a2600::ticks_per_second(matches!(self, Self::A2600Pal))
            }
            Self::A7800Ntsc | Self::A7800Pal => {
                top_sound_rig::a7800::timebase(self.is_pal()).ticks_per_second()
            }
            Self::NgpV1 => top_sound_rig::ngp::TICKS_PER_SECOND,
            Self::Lynx1V1 | Self::Lynx2V1 => top_sound_rig::lynx::TICKS_PER_SECOND,
            Self::GbDmg | Self::GbCgb => GB_TICKS_PER_SECOND,
            _ => match self.sms_board() {
                Some(board) => board.ticks_per_second(),
                None => top_sound_rig::ticks_per_second(self.is_pal()),
            },
        }
    }

    /// Z80 and PSG input clock for MD and 8-bit Sega boards, rounded to the
    /// nearest hertz. Use [`Self::tick_hz`] for board-independent timing.
    #[must_use]
    pub const fn chip_hz(self) -> u64 {
        debug_assert!(
            self.is_sega_clock(),
            "MD/SMS clock helper called for another board"
        );
        (self.tick_hz() + 22) / 45
    }

    pub(crate) const fn mclk_hz(self) -> u64 {
        debug_assert!(
            self.is_sega_clock(),
            "MD/SMS clock helper called for another board"
        );
        self.tick_hz() / 3
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Id(pub u8);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    pub version: u32,
    pub engine: u32,
    pub render_profile: RenderProfile,
    pub target: System,
    #[serde(default, skip_serializing_if = "Expansion::is_none")]
    pub expansion: Expansion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pwm_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub instruments: BTreeMap<Id, Instrument>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub samples: BTreeMap<Id, Sample>,
    pub subsongs: Vec<Subsong>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub ext: toml::Table,
}

impl Song {
    #[must_use]
    pub const fn layout(&self) -> Layout {
        Layout {
            target: self.target,
            expansion: self.expansion,
        }
    }

    #[must_use]
    pub const fn channel_names(&self) -> &'static [&'static str] {
        self.layout().channel_names()
    }

    #[must_use]
    pub const fn compatible(&self, instrument: &Instrument, channel: usize) -> bool {
        self.layout().compatible(instrument, channel)
    }

    #[must_use]
    pub const fn volume_max(&self, channel: usize) -> u8 {
        self.layout().volume_max(channel)
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub target: System,
    pub expansion: Expansion,
}

impl Layout {
    #[must_use]
    pub const fn channel_names(self) -> &'static [&'static str] {
        match self.expansion {
            Expansion::None => self.target.channel_names(),
            Expansion::MegaCd => &[
                "FM1", "FM2", "FM3", "FM4", "FM5", "FM6", "PSG1", "PSG2", "PSG3", "Noise", "PCM1",
                "PCM2", "PCM3", "PCM4", "PCM5", "PCM6", "PCM7", "PCM8",
            ],
            Expansion::X32 => &[
                "FM1", "FM2", "FM3", "FM4", "FM5", "FM6", "PSG1", "PSG2", "PSG3", "Noise", "PWM L",
                "PWM R",
            ],
        }
    }

    #[must_use]
    pub const fn compatible(self, instrument: &Instrument, channel: usize) -> bool {
        if channel < self.target.channel_names().len() {
            return self.target.compatible(instrument, channel);
        }
        channel < self.channel_names().len()
            && matches!(
                (self.expansion, instrument),
                (Expansion::MegaCd, Instrument::Pcm(_)) | (Expansion::X32, Instrument::Pwm(_))
            )
    }

    #[must_use]
    pub const fn volume_max(self, channel: usize) -> u8 {
        if matches!(self.expansion, Expansion::MegaCd) && channel >= CHANNELS {
            255
        } else {
            self.target.volume_max(channel)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentFile {
    pub version: u32,
    pub engine: u32,
    pub render_profile: RenderProfile,
    pub target: System,
    pub instrument: Instrument,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub samples: BTreeMap<Id, Sample>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub ext: toml::Table,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subsong {
    pub speed: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grooves: BTreeMap<Id, Vec<u8>>,
    pub orders: Vec<Vec<Id>>,
    pub patterns: Vec<BTreeMap<Id, Vec<Row>>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Note {
    #[default]
    Empty,
    Off,
    Pitch(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Effect {
    pub command: u8,
    pub value: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub note: Note,
    pub instrument: Option<Id>,
    pub volume: Option<u8>,
    pub effects: Vec<Option<Effect>>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            note: Note::Empty,
            instrument: None,
            volume: None,
            effects: vec![None],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Instrument {
    Fm(FmInstrument),
    Psg(PsgInstrument),
    Dac(DacInstrument),
    Pcm(DacInstrument),
    Pwm(DacInstrument),
    #[serde(rename = "adpcm-a")]
    AdpcmA(DacInstrument),
    #[serde(rename = "adpcm-b")]
    AdpcmB(DacInstrument),
    Ym2413(Ym2413Instrument),
    Rhythm(RhythmInstrument),
    Tia(TiaInstrument),
    Pokey(PokeyInstrument),
    Lynx(LynxInstrument),
    Gb(GbInstrument),
}

const fn default_lynx_pan() -> u8 {
    0xff
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
const fn is_default_lynx_pan(pan: &u8) -> bool {
    *pan == 0xff
}

/// One Atari Lynx Mikey LFSR voice.
///
/// `feedback` packs the nine hardware feedback taps into bits `0..=8`:
/// bits `0..=5` map to `AUDcSHFTFB[5:0]` (LFSR bits `0..=5`), bit `6` maps to
/// `AUDcCTL.7` (LFSR bit `7`), and bits `7..=8` map to `AUDcSHFTFB[7:6]`
/// (LFSR bits `10..=11`). `shift_init` is the 12-bit initial LFSR seed
/// (`0..=4095`), `integrate` enables saturating integration (`AUDcCTL.5`),
/// `volume` is the default `AUDcVOL` level (`0..=127`), and `pan` is the
/// Lynx II `ATTEN` byte (`high` nibble left `0..=15`, `low` nibble right
/// `0..=15`; ignored on Lynx I).
///
/// The `noise` macro lane replaces `feedback` on each tick (`0..=511`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LynxInstrument {
    /// Nine-bit feedback tap mask (`0..=511`).
    pub feedback: u16,
    /// Twelve-bit initial LFSR state (`0..=4095`).
    #[serde(default)]
    pub shift_init: u16,
    /// Saturating integrate mode (`AUDcCTL.5`).
    #[serde(default)]
    pub integrate: bool,
    /// Default `AUDcVOL` magnitude (`0..=127`).
    pub volume: u8,
    /// Lynx II `ATTEN` stereo attenuation (`0xLLRR`, default `0xFF`).
    #[serde(
        default = "default_lynx_pan",
        skip_serializing_if = "is_default_lynx_pan"
    )]
    pub pan: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<MacroTarget, Macro>,
}

/// Default 16-byte (32 × 4-bit nibble) triangle waveform for Game Boy CH3 Wave RAM.
pub const GB_DEFAULT_WAVE: [u8; 16] = [
    0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54, 0x32, 0x10,
];

/// One Game Boy APU voice patch (pulse, wave or noise).
///
/// Unused channel-specific fields (such as `sweep` on CH2–CH4 or `wave` on
/// pulse/noise channels) are ignored by that channel's compiler path.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GbInstrument {
    /// Pulse duty cycle (`0..=3`: 12.5%, 25%, 50%, 75%), written to `NRx1[7:6]`.
    #[serde(default)]
    pub duty: u8,
    /// Initial channel volume (`0..=15`). On CH3, mapped to `NR32[6:5]` (0/25/50/100%).
    pub volume: u8,
    /// Hardware envelope pace (`0..=7`, `NRx2[2:0]`). Zero disables the hardware envelope.
    #[serde(default)]
    pub env_pace: u8,
    /// Hardware envelope direction (`NRx2.3`): `false` decays, `true` rises.
    #[serde(default)]
    pub env_up: bool,
    /// Optional hardware length reload (`0..=63` masked on CH1/CH2/CH4, `0..=255` on CH3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u8>,
    /// CH1 hardware sweep (`NR10`, bits `6..0`: `pace[6:4] | negate[3] | shift[2:0]`).
    #[serde(default)]
    pub sweep: u8,
    /// CH4 LFSR width (`NR43.3`): `false` = 15-bit white noise, `true` = 7-bit metallic noise.
    #[serde(default)]
    pub noise_short: bool,
    /// CH3 programmable Wave RAM (16 bytes = 32 × 4-bit samples, high nibble first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave: Option<[u8; 16]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<MacroTarget, Macro>,
}

/// POKEY uses the same four-bit waveform and volume lanes as TIA.
/// Waveform selects AUDC bits 7–4 (10 for a pure tone), volume bits 3–0.
pub type PokeyInstrument = TiaInstrument;

/// One TIA voice: a waveform (the AUDC value), the volume (AUDV) and macros.
///
/// The `noise` macro lane replaces the waveform on each tick. It is the one
/// way to change AUDC inside a note, so a lane value is 0–15.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TiaInstrument {
    /// AUDC, 0–15.
    pub waveform: u8,
    /// AUDV, 0–15.
    pub volume: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<MacroTarget, Macro>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ym2413Instrument {
    /// 1–15 select the chip's presets. Zero selects `custom`.
    pub preset: u8,
    pub volume: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<[u8; 8]>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RhythmInstrument {
    pub volume: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FmInstrument {
    pub algorithm: u8,
    pub feedback: u8,
    pub ams: u8,
    pub fms: u8,
    pub operators: [Operator; 4],
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<MacroTarget, Macro>,
}

/// Carrier mask in musical operator order for each of the eight FM algorithms.
pub const FM_CARRIERS: [u8; 8] = [8, 8, 8, 8, 10, 14, 14, 15];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operator {
    pub detune: u8,
    pub multiplier: u8,
    pub tl: u8,
    pub rate_scale: u8,
    pub attack: u8,
    pub am: bool,
    pub decay: u8,
    pub sustain_rate: u8,
    pub sustain_level: u8,
    pub release: u8,
    pub ssg_eg: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PsgInstrument {
    pub volume: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<MacroTarget, Macro>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DacInstrument {
    pub sample: Id,
    pub root_note: u8,
}

impl Instrument {
    #[must_use]
    pub const fn sample_patch(&self) -> Option<DacInstrument> {
        match self {
            Self::Dac(patch)
            | Self::Pcm(patch)
            | Self::Pwm(patch)
            | Self::AdpcmA(patch)
            | Self::AdpcmB(patch) => Some(*patch),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroTarget {
    Volume,
    Arp,
    Pitch,
    Noise,
    Tl1,
    Tl2,
    Tl3,
    Tl4,
}

impl MacroTarget {
    pub const TL: [Self; 4] = [Self::Tl1, Self::Tl2, Self::Tl3, Self::Tl4];
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Macro {
    pub values: Vec<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_start: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sample {
    pub rate: u32,
    pub pcm: Vec<u8>,
    pub loop_bounds: Option<SampleLoop>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleLoop {
    pub start: u32,
    pub end: u32,
}

#[must_use]
pub fn compatible(instrument: &Instrument, channel: usize) -> bool {
    System::Md.compatible(instrument, channel)
}
