// SPDX-License-Identifier: MPL-2.0
//! Versioned song, arrangement, instrument and sample data for the MD tracker.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CHANNELS: usize = 10;
pub const SCHEMA: u32 = 1;
pub const ENGINE: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    Md,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum RenderProfile {
    #[serde(rename = "md-va3-ntsc-v1")]
    Ntsc,
    #[serde(rename = "md-va3-pal-v1")]
    Pal,
}

impl RenderProfile {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ntsc => "md-va3-ntsc-v1",
            Self::Pal => "md-va3-pal-v1",
        }
    }

    #[must_use]
    pub const fn field_mclk(self) -> u64 {
        match self {
            Self::Ntsc => 896_040,
            Self::Pal => 1_070_460,
        }
    }

    pub(crate) const fn mclk_hz(self) -> u64 {
        match self {
            Self::Ntsc => 53_693_175,
            Self::Pal => 53_203_424,
        }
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub instruments: BTreeMap<Id, Instrument>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub samples: BTreeMap<Id, Sample>,
    pub subsongs: Vec<Subsong>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub ext: toml::Table,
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
    pub orders: Vec<[Id; CHANNELS]>,
    pub patterns: [BTreeMap<Id, Vec<Row>>; CHANNELS],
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
    match instrument {
        Instrument::Fm(_) => channel < 6,
        Instrument::Psg(_) => channel >= 6,
        Instrument::Dac(_) => channel == 5,
    }
}
