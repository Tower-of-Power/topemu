// SPDX-License-Identifier: MPL-2.0

use alloc::{string::ToString, vec::Vec};
use core::{fmt, str::FromStr};

use crate::DecodeError;

use super::{ListError, ListNote, RawPatch, Target, Width};

impl Width {
    #[must_use]
    pub const fn bytes(self) -> u32 {
        self as u32
    }

    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Half => 0xffff,
            Self::Word => u32::MAX,
        }
    }

    pub(super) const fn from_bytes(bytes: u8) -> Option<Self> {
        match bytes {
            1 => Some(Self::Byte),
            2 => Some(Self::Half),
            4 => Some(Self::Word),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Update {
    Add,
    And,
    Or,
}

impl Update {
    #[must_use]
    pub const fn apply(self, old: u32, value: u32) -> u32 {
        match self {
            Self::Add => old.wrapping_add(value),
            Self::And => old & value,
            Self::Or => old | value,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Test {
    Equal,
    NotEqual,
    SignedLess,
    SignedGreater,
    Less,
    Greater,
    AnyBits,
    NoBits,
    Never,
}

impl Test {
    #[must_use]
    pub const fn matches(self, width: Width, left: u32, right: u32) -> bool {
        let left = left & width.mask();
        let right = right & width.mask();
        let sign = (width.mask() >> 1) + 1;
        match self {
            Self::Equal => left == right,
            Self::NotEqual => left != right,
            Self::SignedLess => (left ^ sign) < (right ^ sign),
            Self::SignedGreater => (left ^ sign) > (right ^ sign),
            Self::Less => left < right,
            Self::Greater => left > right,
            Self::AnyBits => left & right != 0,
            Self::NoBits => left & right == 0,
            Self::Never => false,
        }
    }
}

/// One deterministic instruction. Branch offsets count instructions after the
/// branch. Fills and slides remain compact even for large repeat counts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Patch(RawPatch),
    RomHalf {
        offset: u32,
        value: u16,
    },
    Slide {
        start: RawPatch,
        count: u32,
        stride: u32,
        increment: u32,
    },
    Pointer {
        source: u32,
        offset: u32,
        width: Width,
        value: u32,
    },
    Update {
        patch: RawPatch,
        op: Update,
    },
    Io {
        address: u32,
        width: Width,
        value: u32,
    },
    If {
        address: u32,
        width: Width,
        value: u32,
        test: Test,
        skip: u32,
    },
    Jump(u32),
    Nop,
}

/// One validated list, with its source line numbers and admission metadata.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Program {
    pub(super) ops: Vec<(usize, Operation)>,
    pub(super) ids: Vec<(usize, u32)>,
    pub(super) notes: Vec<ListNote>,
}

impl Program {
    #[must_use]
    pub fn entries(&self) -> impl ExactSizeIterator<Item = (usize, Operation)> + '_ {
        self.ops.iter().copied()
    }

    #[must_use]
    pub fn operations(&self) -> impl ExactSizeIterator<Item = Operation> + '_ {
        self.ops.iter().map(|&(_, op)| op)
    }

    #[must_use]
    pub fn notes(&self) -> &[ListNote] {
        &self.notes
    }

    /// # Errors
    /// Reports the line of the first incompatible game ID marker.
    pub fn check_game_id(&self, id: Option<u32>) -> Result<(), ListError> {
        for &(line, expected) in &self.ids {
            if Some(expected) != id {
                return Err(ListError::new(
                    line,
                    "game ID does not match the running ROM",
                ));
            }
        }
        Ok(())
    }

    /// Append another independently decoded list, preserving branch boundaries.
    /// Diagnostics retain each list's original source line numbers.
    pub fn append(&mut self, other: Self) {
        self.ops.extend(other.ops);
        self.ids.extend(other.ids);
        self.notes.extend(other.notes);
    }

    /// # Errors
    /// Reports the first invalid instruction or branch.
    pub fn from_operations(ops: impl IntoIterator<Item = Operation>) -> Result<Self, ListError> {
        let ops: Vec<_> = ops
            .into_iter()
            .enumerate()
            .map(|(i, op)| (i + 1, op))
            .collect();
        let program = Self {
            ops,
            ..Self::default()
        };
        for (i, &(_, op)) in program.ops.iter().enumerate() {
            op.validate(program.ops.len() - i - 1)
                .map_err(|why| ListError::new(i + 1, why))?;
        }
        Ok(program)
    }
}

/// Address check shared by direct and runtime-resolved pointer writes.
#[must_use]
pub const fn ram_address(address: u32, width: Width) -> bool {
    address % width.bytes() == 0
        && matches!(address, 0x0200_0000..=0x0203_ffff | 0x0300_0000..=0x0300_7fff)
}

const fn io_address(address: u32, width: Width) -> bool {
    address % width.bytes() == 0
        && matches!(address, 0x0400_0000..=0x0400_03ff | 0x0400_0800..=0x0400_0803)
}

impl Operation {
    /// # Errors
    /// Rejects invalid targets, operands and forward branch destinations.
    pub fn validate(self, remaining: usize) -> Result<(), &'static str> {
        let valid_patch = |patch: RawPatch| {
            patch.validate().map_err(|error| match error {
                DecodeError::OddAddress => "unaligned target address",
                DecodeError::ValueTooWide => "value exceeds operation width",
                _ => "target is outside admitted cheat memory",
            })
        };
        match self {
            Self::Patch(patch) => valid_patch(patch),
            Self::RomHalf { offset, .. } if offset < 0x0200_0000 && offset % 2 == 0 => Ok(()),
            Self::Slide {
                start,
                count,
                stride,
                ..
            } => {
                valid_patch(start)?;
                if start.kind != Target::Ram || count > 0x100_0000 {
                    return Err("invalid slide");
                }
                if count > 1 {
                    let end = (count - 1)
                        .checked_mul(stride)
                        .and_then(|distance| start.address.checked_add(distance));
                    if stride % start.width.bytes() != 0
                        || !end.is_some_and(|end| {
                            end >> 24 == start.address >> 24 && ram_address(end, start.width)
                        })
                    {
                        return Err("slide leaves admitted RAM or has an unaligned target");
                    }
                }
                Ok(())
            }
            Self::Update { patch, .. } if patch.kind == Target::Ram => valid_patch(patch),
            Self::Pointer {
                source,
                width,
                value,
                ..
            } if ram_address(source, Width::Word) && value <= width.mask() => Ok(()),
            Self::Io {
                address,
                width,
                value,
            } if io_address(address, width) && width != Width::Byte && value <= width.mask() => {
                Ok(())
            }
            Self::If {
                address,
                width,
                value,
                test,
                skip,
            } => {
                if test != Test::Never
                    && !(ram_address(address, width) || io_address(address, width))
                {
                    return Err("condition source is outside admitted memory or unaligned");
                }
                if value > width.mask() {
                    return Err("condition value exceeds access width");
                }
                Self::Jump(skip).validate(remaining)
            }
            Self::Jump(skip) if skip as usize <= remaining => Ok(()),
            Self::Jump(_) => Err("condition or branch extends past the list"),
            Self::Nop => Ok(()),
            _ => Err("invalid operation target or value"),
        }
    }
}

/// The notation of the active-entry list (ADR-0042 §2.4): `gba:` and the words
/// of [`Operation::to_record`], which movies keep.
impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let record = self.to_record();
        f.write_str("gba")?;
        record[..Self::record_len(record[0])]
            .iter()
            .try_for_each(|word| write!(f, ":{word:016X}"))
    }
}

/// Reads the notation back. Only the text that [`fmt::Display`] writes passes.
/// [`Program::from_operations`] checks the operands and the branches.
impl FromStr for Operation {
    type Err = DecodeError;

    fn from_str(text: &str) -> Result<Self, DecodeError> {
        let words = text
            .strip_prefix("gba:")
            .ok_or(DecodeError::MissingSeparator)?;
        let mut record = [0; 3];
        for (slot, word) in record.iter_mut().zip(words.split(':')) {
            *slot = u64::from_str_radix(word, 16).map_err(|_| DecodeError::WrongLength)?;
        }
        Self::from_record(record)
            .filter(|operation| operation.to_string() == text)
            .ok_or(DecodeError::WrongLength)
    }
}

impl Operation {
    /// Stable instruction encoding for machine snapshots and movie events.
    /// Raw patches retain their original single-word encoding.
    #[must_use]
    pub fn to_record(self) -> [u64; 3] {
        let header = |op: u8, address: u32, width: Width| {
            (0xf << 60)
                | (u64::from(op) << 40)
                | (u64::from(width as u8) << 32)
                | u64::from(address)
        };
        let pair = |lo, hi| u64::from(lo) | (u64::from(hi) << 32);
        match self {
            Self::Patch(patch) => {
                let tag =
                    u32::from(patch.width as u8) | (u32::from(patch.kind == Target::Rom) << 3);
                [pair(patch.value, patch.address | (tag << 28)), 0, 0]
            }
            Self::Slide {
                start,
                count,
                stride,
                increment,
            } => [
                header(0, start.address, start.width),
                pair(start.value, count),
                pair(stride, increment),
            ],
            Self::Pointer {
                source,
                offset,
                width,
                value,
            } => [header(1, source, width), pair(value, offset), 0],
            Self::Update { patch, op } => [
                header(2 + op as u8, patch.address, patch.width),
                u64::from(patch.value),
                0,
            ],
            Self::Io {
                address,
                width,
                value,
            } => [header(5, address, width), u64::from(value), 0],
            Self::If {
                address,
                width,
                value,
                test,
                skip,
            } => [header(6 + test as u8, address, width), pair(value, skip), 0],
            Self::Jump(skip) => [header(15, 0, Width::Byte), u64::from(skip), 0],
            Self::Nop => [header(16, 0, Width::Byte), 0, 0],
            Self::RomHalf { offset, value } => {
                [header(17, offset, Width::Half), u64::from(value), 0]
            }
        }
    }

    /// The number of words occupied by the encoded instruction.
    #[must_use]
    pub const fn record_len(first: u64) -> usize {
        if first >> 60 == 0xf { 3 } else { 1 }
    }

    /// Decode a canonical record. Callers also validate the entire program's
    /// branch targets and operation operands before admitting it.
    #[must_use]
    pub fn from_record(record: [u64; 3]) -> Option<Self> {
        let [first, second, third] = record;
        let bytes = first.to_le_bytes();
        let patch = |kind, address, width, value| RawPatch {
            kind,
            address,
            width,
            value,
        };
        let low = |value: u64| {
            let [a, b, c, d, ..] = value.to_le_bytes();
            u32::from_le_bytes([a, b, c, d])
        };
        let high = |value: u64| (value >> 32) as u32;
        let op = if Self::record_len(first) == 1 {
            let width = Width::from_bytes((bytes[7] >> 4) & 7)?;
            let kind = if bytes[7] & 0x80 == 0 {
                Target::Ram
            } else {
                Target::Rom
            };
            Self::Patch(patch(kind, high(first) & 0x0fff_ffff, width, low(first)))
        } else {
            let address = low(first);
            let width = Width::from_bytes(bytes[4])?;
            let value = low(second);
            let operand = patch(Target::Ram, address, width, value);
            match bytes[5] {
                0 => Self::Slide {
                    start: operand,
                    count: high(second),
                    stride: low(third),
                    increment: high(third),
                },
                1 => Self::Pointer {
                    source: address,
                    offset: high(second),
                    width,
                    value,
                },
                2..=4 => Self::Update {
                    patch: operand,
                    op: [Update::Add, Update::And, Update::Or][usize::from(bytes[5] - 2)],
                },
                5 => Self::Io {
                    address,
                    width,
                    value,
                },
                6..=14 => Self::If {
                    address,
                    width,
                    value,
                    skip: high(second),
                    test: [
                        Test::Equal,
                        Test::NotEqual,
                        Test::SignedLess,
                        Test::SignedGreater,
                        Test::Less,
                        Test::Greater,
                        Test::AnyBits,
                        Test::NoBits,
                        Test::Never,
                    ][usize::from(bytes[5] - 6)],
                },
                15 => Self::Jump(value),
                16 => Self::Nop,
                17 => Self::RomHalf {
                    offset: address,
                    value: u16::try_from(value).ok()?,
                },
                _ => return None,
            }
        };
        (op.to_record() == record).then_some(op)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notation_of_every_instruction_reads_back() {
        let ram = |address, width| RawPatch {
            kind: Target::Ram,
            address,
            width,
            value: 0x5a,
        };
        let operations = [
            Operation::Patch(ram(0x0200_0000, Width::Byte)),
            Operation::RomHalf {
                offset: 0x01ff_fffe,
                value: 0xffff,
            },
            Operation::Slide {
                start: ram(0x0300_0000, Width::Word),
                count: 4,
                stride: 8,
                increment: u32::MAX,
            },
            Operation::Pointer {
                source: 0x0300_0004,
                offset: 0x10,
                width: Width::Half,
                value: 7,
            },
            Operation::Update {
                patch: ram(0x0200_0002, Width::Half),
                op: Update::Or,
            },
            Operation::Io {
                address: 0x0400_0000,
                width: Width::Half,
                value: 3,
            },
            Operation::If {
                address: 0x0200_0000,
                width: Width::Byte,
                value: 1,
                test: Test::Never,
                skip: 2,
            },
            Operation::Jump(1),
            Operation::Nop,
        ];
        assert!(Program::from_operations(operations).is_ok());
        for operation in operations {
            assert_eq!(operation.to_string().parse(), Ok(operation));
        }
    }

    #[test]
    fn a_damaged_notation_is_refused() {
        let whole = Operation::Nop.to_string();
        let (short, _) = whole.rsplit_once(':').unwrap();
        for text in [
            "",
            "gba",
            "gba:",
            "ram:02000000:01",
            "gba:0000000000000000",
            "gba:1200000000000002:0000000000000000",
            "gba:+200000000000002",
            "gba:120000000000000g",
            short,
            &whole.to_lowercase(),
            &alloc::format!("{whole}:0000000000000000"),
        ] {
            assert!(text.parse::<Operation>().is_err(), "{text}");
        }
        assert!("gba:1200000000000002".parse::<Operation>().is_ok());
    }
}
