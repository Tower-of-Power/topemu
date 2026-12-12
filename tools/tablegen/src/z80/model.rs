// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::model::{Map, Result, require, unique_map};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "UPPERCASE")]
pub enum Space {
    #[serde(rename = "base")]
    Base,
    Cb,
    Ed,
    Dd,
    Fd,
    Ddcb,
    Fdcb,
}

impl Space {
    pub const ALL: [Self; 7] = [
        Self::Base,
        Self::Cb,
        Self::Ed,
        Self::Dd,
        Self::Fd,
        Self::Ddcb,
        Self::Fdcb,
    ];
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Opcode,
    Operand,
    Read,
    Write,
    PortRead,
    PortWrite,
    Internal,
    Acknowledge,
    DummyM1,
    Reset,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Opcode,
        Self::Operand,
        Self::Read,
        Self::Write,
        Self::PortRead,
        Self::PortWrite,
        Self::Internal,
        Self::Acknowledge,
        Self::DummyM1,
        Self::Reset,
    ];

    pub fn reference_commit(self) -> Commit {
        match self {
            Self::Opcode => Commit::OpcodePcR,
            Self::Operand => Commit::OperandPc,
            Self::Read | Self::PortRead => Commit::ReadData,
            Self::Write | Self::PortWrite | Self::Internal | Self::Reset => Commit::None,
            Self::Acknowledge => Commit::AcknowledgeR,
            Self::DummyM1 => Commit::DummyR,
        }
    }

    fn parse(token: u8) -> Result<Self> {
        Ok(match token {
            b'm' => Self::Opcode,
            b'f' => Self::Operand,
            b'r' => Self::Read,
            b'w' => Self::Write,
            b'u' => Self::PortRead,
            b'v' => Self::PortWrite,
            b'i' => Self::Internal,
            b'a' => Self::Acknowledge,
            b'h' => Self::DummyM1,
            b'z' => Self::Reset,
            _ => return Err(format!("unknown Z80 cycle kind {:?}", char::from(token))),
        })
    }

    pub fn nominal(self) -> u8 {
        match self {
            Self::Internal => 1,
            Self::Operand | Self::Read | Self::Write | Self::Reset => 3,
            Self::Opcode | Self::PortRead | Self::PortWrite | Self::DummyM1 => 4,
            Self::Acknowledge => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub enum Commit {
    None,
    OpcodePcR,
    OperandPc,
    ReadData,
    AcknowledgeR,
    DummyR,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Wait {
    None,
    T2Falling,
    FirstAutoTwFalling,
    SecondAutoTwFalling,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Timing {
    pub t: u8,
    pub busreq: Option<u8>,
    pub wait: Wait,
    pub refresh: Option<[u8; 2]>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Cycle {
    pub kind: Kind,
    pub timing: Timing,
}

impl Cycle {
    fn parse_kind(token: &str) -> Result<(Kind, u8)> {
        let (kind, count) = token.split_at_checked(1).ok_or("missing M-cycle kind")?;
        let kind = Kind::parse(kind.as_bytes()[0])?;
        let t: u8 = count
            .parse()
            .map_err(|e| format!("bad T-state count {token}: {e}"))?;
        require(t >= kind.nominal(), || {
            format!("check 3: {token} shorter than its bus phases")
        })?;
        Ok((kind, t))
    }

    pub fn extra_clocks(self) -> u8 {
        match self.kind {
            Kind::Internal | Kind::Reset => 0,
            kind => self.timing.t - kind.nominal(),
        }
    }

    /// Description syntax records the sample positions separately from the duration.
    pub fn parse(token: &str) -> Result<Self> {
        let parts: Vec<_> = token.split('/').collect();
        let [bus, busreq, wait, refresh] = parts.as_slice() else {
            return Err(format!("expected cycle/BUSREQ/WAIT/refresh: {token}"));
        };
        let (kind, t) = Self::parse_kind(bus)?;
        let wait = match *wait {
            "-" => Wait::None,
            "2" => Wait::T2Falling,
            "w1" => Wait::FirstAutoTwFalling,
            "w2" => Wait::SecondAutoTwFalling,
            _ => return Err(format!("bad WAIT phase in {token}")),
        };
        let refresh = if *refresh == "-" {
            None
        } else {
            let (first, last) = refresh
                .split_once('-')
                .ok_or("expected first-last refresh phase")?;
            Some([phase(first)?, phase(last)?])
        };
        let busreq = if *busreq == "-" {
            None
        } else {
            Some(phase(busreq)?)
        };
        Ok(Self {
            kind,
            timing: Timing {
                t,
                busreq,
                wait,
                refresh,
            },
        })
    }

    /// Expand a v1 extract event using its signal rules.
    pub fn reference(token: &str) -> Result<Self> {
        let (kind, t) = Self::parse_kind(token)?;
        let wait = match kind {
            Kind::Opcode | Kind::Operand | Kind::Read | Kind::Write | Kind::DummyM1 => {
                Wait::T2Falling
            }
            Kind::PortRead | Kind::PortWrite => Wait::FirstAutoTwFalling,
            Kind::Acknowledge => Wait::SecondAutoTwFalling,
            Kind::Internal | Kind::Reset => Wait::None,
        };
        let refresh = match kind {
            Kind::Opcode | Kind::DummyM1 | Kind::Acknowledge => Some([3, 4]),
            _ => None,
        };
        let busreq = (kind != Kind::Reset).then_some(t);
        Ok(Self {
            kind,
            timing: Timing {
                t,
                busreq,
                wait,
                refresh,
            },
        })
    }
}

fn phase(value: &str) -> Result<u8> {
    value
        .parse()
        .map_err(|e| format!("bad sample phase {value}: {e}"))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub enum Exit {
    Boundary,
    Prefix(Space),
    IndexedOpcode,
    Repeat,
    Halt,
    Handler,
    ResetHeld,
}

impl Exit {
    pub fn interrupts(self) -> bool {
        matches!(self, Self::Boundary | Self::Repeat | Self::Halt)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    #[serde(deserialize_with = "unique_map")]
    pub condition_ids: Map<u8>,
    pub data_timed: BTreeSet<Kind>,
    pub forms: Vec<Form>,
    #[serde(deserialize_with = "unique_map")]
    pub sequences: Map<Sequence>,
    pub im0: Im0,
    pub commits: BTreeMap<Kind, Commit>,
    #[serde(deserialize_with = "unique_map")]
    pub repeat_bounds: Map<u32>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub id: u16,
    pub name: String,
    pub space: Option<Space>,
    pub pattern: Option<String>,
    pub family: String,
    pub size: String,
    pub operands: Vec<String>,
    pub roles: Vec<String>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(deserialize_with = "unique_map")]
    pub paths: Map<Path>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub sequence: String,
    pub exit: Exit,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub cycles: String,
    pub totals: [u16; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Im0 {
    pub add_t: u8,
    pub cycle: String,
}

#[derive(Deserialize)]
pub struct Extract {
    pub version: u16,
    pub cpu: String,
    #[serde(deserialize_with = "unique_map")]
    pub forms: Map<ExtractForm>,
    #[serde(deserialize_with = "unique_map")]
    pub sequences: Map<[u16; 2]>,
    #[serde(deserialize_with = "unique_map")]
    pub entries: Map<String>,
    #[serde(deserialize_with = "unique_map")]
    pub signals: Map<String>,
    #[serde(deserialize_with = "unique_map")]
    pub counts: Map<(u32, u32, String)>,
    pub im0: ExtractIm0,
}

#[derive(Deserialize)]
pub struct ExtractForm {
    pub pattern: String,
    pub space: Space,
    pub size: String,
    pub operands: Vec<String>,
    #[serde(deserialize_with = "unique_map")]
    pub paths: Map<String>,
    pub next: Option<Space>,
    pub count: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractIm0 {
    pub space: Space,
    pub replace_first: String,
    pub add_t: u8,
    pub add_m: u8,
}
