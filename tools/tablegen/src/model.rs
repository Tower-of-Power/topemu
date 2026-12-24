// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

pub type Result<T> = std::result::Result<T, String>;
pub type Map<T> = BTreeMap<String, T>;

pub fn unique_map<'de, D, T>(de: D) -> std::result::Result<Map<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Unique<T> {
        type Value = Map<T>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("an object with unique keys")
        }

        fn visit_map<M: MapAccess<'de>>(
            self,
            mut entries: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut map = Map::new();
            while let Some((key, value)) = entries.next_entry::<String, T>()? {
                match map.entry(key) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(value);
                    }
                    std::collections::btree_map::Entry::Occupied(slot) => {
                        return Err(de::Error::custom(format!("duplicate key {}", slot.key())));
                    }
                }
            }
            Ok(map)
        }
    }

    de.deserialize_map(Unique(std::marker::PhantomData))
}

pub fn require(ok: bool, error: impl FnOnce() -> String) -> Result<()> {
    if ok { Ok(()) } else { Err(error()) }
}

#[derive(Deserialize)]
pub struct Extract {
    pub version: u16,
    pub cpu: String,
    #[serde(deserialize_with = "unique_map")]
    pub forms: Map<FormKey>,
    #[serde(deserialize_with = "unique_map")]
    pub sequences: Map<[Formula; 3]>,
    #[serde(deserialize_with = "unique_map")]
    pub entries: Map<String>,
    #[serde(deserialize_with = "unique_map")]
    pub exits: Map<String>,
    #[serde(deserialize_with = "unique_map")]
    pub counts: Map<Count>,
}

#[derive(Deserialize, Clone, Debug, Eq, PartialEq)]
#[serde(untagged)]
pub enum Formula {
    Constant(i32),
    Affine(String),
}

pub type Count = (u8, u8, String);

#[derive(Deserialize, Clone, Eq, PartialEq)]
#[serde(untagged)]
pub enum Pattern {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
pub struct FormKey {
    pub pattern: Pattern,
    pub size: String,
    #[serde(default)]
    pub nonzero: Option<char>,
    #[serde(default)]
    pub ea: Option<String>,
    #[serde(default)]
    pub dst: Option<String>,
    #[serde(default)]
    pub privileged: bool,
    #[serde(default)]
    pub count: Option<String>,
    #[serde(deserialize_with = "unique_map")]
    pub paths: Map<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    #[serde(deserialize_with = "unique_map")]
    pub condition_ids: Map<u8>,
    pub forms: Vec<Form>,
    #[serde(deserialize_with = "unique_map")]
    pub ea: Map<String>,
    #[serde(deserialize_with = "unique_map")]
    pub counts: Map<Count>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub id: u16,
    pub name: String,
    pub patterns: Option<Pattern>,
    pub nonzero: Option<char>,
    pub size: String,
    pub ea: Option<String>,
    pub dst: Option<String>,
    #[serde(default)]
    pub privileged: bool,
    pub count: Option<String>,
    pub source: Option<String>,
    pub destination: Option<String>,
    pub family: String,
    #[serde(deserialize_with = "unique_map")]
    pub paths: Map<Path>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub contract: Contract,
    pub code: String,
    pub totals: [Formula; 3],
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum Contract {
    PollA,
    PollB,
    PollC,
    Stop,
    Entry0,
    Entry1,
    Entry2,
    Reset,
    Halt,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Idle,
    // SPEC-QUESTION: 2. The description brackets the 124-clock pulse inside 128 clocks.
    Pin,
    StopEnter,
    Fetch,
    SupervisorFetch,
    ReadByte,
    ReadWord,
    ReadHigh,
    ReadLow,
    WriteByte,
    WriteWord,
    WriteHigh,
    WriteLow,
    ProgramByte,
    ProgramWord,
    ProgramHigh,
    ProgramLow,
    SupervisorReadWord,
    FramePcLow,
    FrameSr,
    FramePcHigh,
    FrameIr,
    FrameAddrLow,
    FrameSsw,
    FrameAddrHigh,
    VectorHigh,
    VectorLow,
    ResetVector,
    Iack,
    RmwRead,
    RmwIdle,
    RmwWrite,
}

impl Kind {
    pub const ALL: &'static [Self] = &[
        Self::Idle,
        Self::Pin,
        Self::StopEnter,
        Self::Fetch,
        Self::SupervisorFetch,
        Self::ReadByte,
        Self::ReadWord,
        Self::ReadHigh,
        Self::ReadLow,
        Self::WriteByte,
        Self::WriteWord,
        Self::WriteHigh,
        Self::WriteLow,
        Self::ProgramByte,
        Self::ProgramWord,
        Self::ProgramHigh,
        Self::ProgramLow,
        Self::SupervisorReadWord,
        Self::FramePcLow,
        Self::FrameSr,
        Self::FramePcHigh,
        Self::FrameIr,
        Self::FrameAddrLow,
        Self::FrameSsw,
        Self::FrameAddrHigh,
        Self::VectorHigh,
        Self::VectorLow,
        Self::ResetVector,
        Self::Iack,
        Self::RmwRead,
        Self::RmwIdle,
        Self::RmwWrite,
    ];

    pub fn parse(token: &str) -> Result<Self> {
        Ok(match token {
            "i" => Self::Idle,
            "pin" => Self::Pin,
            "stop" => Self::StopEnter,
            "p" => Self::Fetch,
            "ps" => Self::SupervisorFetch,
            "rb" => Self::ReadByte,
            "rw" => Self::ReadWord,
            "rh" => Self::ReadHigh,
            "rl" => Self::ReadLow,
            "wb" => Self::WriteByte,
            "ww" => Self::WriteWord,
            "wh" => Self::WriteHigh,
            "wl" => Self::WriteLow,
            "fb" => Self::ProgramByte,
            "fw" => Self::ProgramWord,
            "fh" => Self::ProgramHigh,
            "fl" => Self::ProgramLow,
            "rs" => Self::SupervisorReadWord,
            "wPCl" => Self::FramePcLow,
            "wSR" => Self::FrameSr,
            "wPCh" => Self::FramePcHigh,
            // The word at offset 6: the MC68000 group 0 frame holds IR there, and
            // the SCC68070 frames their format and vector. Other words of its long
            // frame have no kind of their own and use this one.
            "wIR" | "wFV" => Self::FrameIr,
            "wAL" => Self::FrameAddrLow,
            "wSSW" => Self::FrameSsw,
            "wAH" => Self::FrameAddrHigh,
            "vh" => Self::VectorHigh,
            "vl" => Self::VectorLow,
            "vs" => Self::ResetVector,
            "a" => Self::Iack,
            "tr" => Self::RmwRead,
            "ti" => Self::RmwIdle,
            "tw" => Self::RmwWrite,
            _ => return Err(format!("unknown cycle {token:?}")),
        })
    }

    pub fn has_bus(self) -> bool {
        self.totals()[1..] != [0, 0]
    }

    pub fn is_byte(self) -> bool {
        matches!(
            self,
            Self::ReadByte
                | Self::WriteByte
                | Self::ProgramByte
                | Self::RmwRead
                | Self::RmwWrite
                | Self::Iack
        )
    }

    pub fn totals(self) -> [i32; 3] {
        match self {
            Self::Idle | Self::Pin | Self::StopEnter | Self::RmwIdle => [2, 0, 0],
            Self::WriteByte
            | Self::WriteWord
            | Self::WriteHigh
            | Self::WriteLow
            | Self::FramePcLow
            | Self::FrameSr
            | Self::FramePcHigh
            | Self::FrameIr
            | Self::FrameAddrLow
            | Self::FrameSsw
            | Self::FrameAddrHigh
            | Self::RmwWrite => [4, 0, 1],
            _ => [4, 1, 0],
        }
    }

    fn reference(self) -> Self {
        match self {
            Self::Pin | Self::StopEnter => Self::Idle,
            _ => self,
        }
    }
}

pub const POLL: u8 = 1;
pub const ADDR_AU: u8 = 2;
pub const ADDR_T: u8 = 4;
pub const SHIFT: u8 = 8;
pub const LOAD_IRC: u8 = 16;
pub const ADV: u8 = 32;
pub const INL: u8 = 64;
pub const LOAD_IRD: u8 = 128;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Op {
    pub kind: Kind,
    pub flags: u8,
    pub stage: String,
    pub live: String,
    // SPEC-QUESTION: 4. Per-form architectural visibility at a fault is
    // incomplete. Describe the successful path and preserve the stage in the digest.
    pub commit: String,
}

impl Op {
    pub fn parse(token: &str) -> Result<Self> {
        let mut parts = token.split('/');
        let bus = parts.next().unwrap_or_default();
        let stage = parts.next().unwrap_or("-");
        let live = parts.next().unwrap_or("-");
        let commit = parts.next().unwrap_or("-");
        require(parts.next().is_none(), || format!("bad step: {token}"))?;
        let (bus, modifiers) = bus.split_once(':').unwrap_or((bus, ""));
        let (poll, bus) = bus
            .strip_prefix('!')
            .map_or((false, bus), |bus| (true, bus));
        // A locked read/modify/write is three steps, and each step has its own slot.
        // No syntax can put two bus cycles or two samples in one slot.
        if bus.contains(['&', '!']) {
            return Err(format!("check 3: multiple cycles or samples in {token}"));
        }
        let kind = Kind::parse(bus)?;
        // A class B poll is on the write, after the earlier fetch shifted IR.
        // Only a fetch can move IRC into IR.
        let mut flags = if poll { POLL | INL } else { 0 };
        if matches!(kind, Kind::Fetch | Kind::SupervisorFetch) {
            flags |= match modifiers {
                "" => ADDR_AU | SHIFT | LOAD_IRC | ADV | INL,
                // The target fetch replaces IRC before the next fetch shifts it into IR.
                "t" => ADDR_T | LOAD_IRC | ADV,
                "d" => ADDR_AU,
                "x" => ADDR_T,
                _ => return Err(format!("bad prefetch flags in {token}")),
            };
        } else {
            require(modifiers.is_empty(), || format!("bad flags in {token}"))?;
        }
        Ok(Self {
            kind,
            flags,
            stage: stage.into(),
            live: live.into(),
            commit: commit.into(),
        })
    }

    fn event(&self) -> Event {
        Event(self.kind.reference(), self.flags & POLL != 0)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Term {
    Step(Op),
    Loop { body: Vec<Op>, subtract: u8 },
}

impl Term {
    pub fn parse(code: &str, reference: bool) -> Result<Vec<Self>> {
        let mut terms = Vec::new();
        for term in code.split_whitespace() {
            let (body, repeat) = term.split_once('*').unwrap_or((term, "1"));
            let body = if reference && body == "tas" {
                ["tr", "ti", "tw"]
                    .into_iter()
                    .map(Op::parse)
                    .collect::<Result<Vec<_>>>()?
            } else {
                body.split('+').map(Op::parse).collect::<Result<Vec<_>>>()?
            };
            if let Some(k) = repeat.strip_prefix('k') {
                let subtract = if k.is_empty() {
                    0
                } else {
                    k.strip_prefix('-')
                        .ok_or_else(|| format!("bad count {k}"))?
                        .parse::<u8>()
                        .map_err(|e| e.to_string())?
                };
                terms.push(Self::Loop { body, subtract });
            } else {
                let n = repeat.parse::<u8>().map_err(|e| e.to_string())?;
                require(n > 0, || format!("check 3: zero-clock run {term}"))?;
                for _ in 0..n {
                    terms.extend(body.iter().cloned().map(Self::Step));
                }
            }
        }
        Ok(terms)
    }
}

// The transfer kind retains FC, byte/word, lane rule and longword half.
// A POLL is part of that event, so counting idles also fixes the sample index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Event(Kind, bool);

#[derive(Debug, Eq, PartialEq)]
pub struct Run {
    events: Vec<Event>,
    fixed: i32,
    slope: i32,
}

pub fn signature(terms: &[Term]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for term in terms {
        let (events, fixed, slope) = match term {
            Term::Step(op) => (vec![op.event()], 1, 0),
            Term::Loop { body, subtract } => (
                body.iter().map(Op::event).collect(),
                -i32::from(*subtract),
                1,
            ),
        };
        if let Some(last) = runs
            .last_mut()
            .filter(|r| r.events.len() == 1 && r.events == events)
        {
            last.fixed += fixed;
            last.slope += slope;
        } else {
            runs.push(Run {
                events,
                fixed,
                slope,
            });
        }
    }
    runs
}

fn coefficients(value: &Formula) -> Result<(i32, i32)> {
    match value {
        Formula::Constant(n) if *n >= 0 => Ok((*n, 0)),
        Formula::Affine(s) => s
            .strip_suffix("*k")
            .and_then(|s| s.split_once('+'))
            .and_then(|(b, a)| Some((b.parse::<u16>().ok()?.into(), a.parse::<u16>().ok()?.into())))
            .ok_or_else(|| format!("bad timing formula {s:?}")),
        other @ Formula::Constant(_) => Err(format!("bad timing formula {other:?}")),
    }
}

pub fn totals(runs: &[Run], printed: &[Formula; 3]) -> Result<()> {
    let mut actual = [(0, 0); 3];
    for run in runs {
        for event in &run.events {
            for ((fixed, slope), delta) in actual.iter_mut().zip(event.0.totals()) {
                *fixed += run.fixed * delta;
                *slope += run.slope * delta;
            }
        }
    }
    let [a, b, c] = printed;
    let expected = [coefficients(a)?, coefficients(b)?, coefficients(c)?];
    require(actual == expected, || {
        format!("check 2: totals {actual:?}, expected {expected:?}")
    })
}

impl fmt::Display for Contract {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{self:?}")
    }
}
