// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;
use core::fmt;

use super::{
    Operation, Program, RawPatch, Target, Test, Update, Width,
    cipher::{CodeBreaker, action_replay},
};

const GAME_ID: u32 = 0x001d_c0de;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceFormat {
    CodeBreaker,
    ActionReplayV1,
    ActionReplayV3,
    RawV1,
    RawV3,
}

impl DeviceFormat {
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "code-breaker" | "codebreaker" => Some(Self::CodeBreaker),
            "game-shark-v1" | "game-shark-v2" | "action-replay-v1" | "action-replay-v2" => {
                Some(Self::ActionReplayV1)
            }
            "action-replay-v3" => Some(Self::ActionReplayV3),
            "action-replay-v1-raw" | "action-replay-v2-raw" => Some(Self::RawV1),
            "action-replay-v3-raw" => Some(Self::RawV3),
            _ => None,
        }
    }

    /// The games-index string [`DeviceFormat::from_key`] reads back.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CodeBreaker => "code-breaker",
            Self::ActionReplayV1 => "action-replay-v1",
            Self::ActionReplayV3 => "action-replay-v3",
            Self::RawV1 => "action-replay-v1-raw",
            Self::RawV3 => "action-replay-v3-raw",
        }
    }

    fn width(self) -> usize {
        if self == Self::CodeBreaker { 12 } else { 16 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListError {
    pub line: usize,
    pub reason: &'static str,
}

impl ListError {
    pub(super) const fn new(line: usize, reason: &'static str) -> Self {
        Self { line, reason }
    }
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line {}: {}", self.line, self.reason)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListNote {
    pub line: usize,
    pub message: &'static str,
}

fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.bytes().all(|byte| byte.is_ascii_whitespace()))
        .map(|(i, line)| (i + 1, line))
}

fn words(line: &str) -> Result<([u32; 2], usize), &'static str> {
    let mut digits = 0;
    let mut pair = [0, 0];
    for byte in line.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let digit = char::from(byte)
            .to_digit(16)
            .ok_or("expected hexadecimal digits")?;
        if digits == 16 {
            return Err("expected 12 or 16 hexadecimal digits");
        }
        let word = &mut pair[usize::from(digits >= 8)];
        *word = (*word << 4) | digit;
        digits += 1;
    }
    if !matches!(digits, 12 | 16) {
        return Err("expected 12 or 16 hexadecimal digits");
    }
    Ok((pair, digits))
}

/// Detect CodeBreaker by line width or encrypted Action Replay by its game ID.
///
/// # Errors
/// Reports malformed, mixed, unmarked or ambiguous lists.
pub fn detect_device(text: &str) -> Result<DeviceFormat, ListError> {
    let mut first = None;
    let mut raw = false;
    let mut v1 = false;
    let mut v3 = false;
    for (line, input) in lines(text) {
        let (pair, digits) = words(input).map_err(|why| ListError::new(line, why))?;
        let &mut (_, width) = first.get_or_insert((line, digits));
        if digits != width {
            return Err(ListError::new(line, "mixed GBA cheat line widths"));
        }
        if width == 16 {
            raw |= pair[1] == GAME_ID;
            v1 |= action_replay(pair, false)[1] == GAME_ID;
            v3 |= action_replay(pair, true)[1] == GAME_ID;
        }
    }
    let (line, width) = first.ok_or(ListError::new(1, "empty cheat list"))?;
    match (width, raw, v1, v3) {
        (12, _, _, _) => Ok(DeviceFormat::CodeBreaker),
        (_, false, true, false) => Ok(DeviceFormat::ActionReplayV1),
        (_, false, false, true) => Ok(DeviceFormat::ActionReplayV3),
        (_, true, false, false) => {
            Err(ListError::new(line, "choose raw Action Replay v1/v2 or v3"))
        }
        _ => Err(ListError::new(
            line,
            "choose the Action Replay format explicitly",
        )),
    }
}

/// Decode a complete device list. The session checks game ID markers against
/// the loaded cartridge before installing the program.
///
/// # Errors
/// Reports the source line and reason when the list cannot be admitted.
pub fn decode_device(format: DeviceFormat, text: &str) -> Result<Program, ListError> {
    Decoder {
        format,
        lines: lines(text).collect(),
        pos: 0,
        cipher: None,
        program: Program::default(),
        starts: Vec::new(),
        branches: Vec::new(),
        block: None,
        slots: 0,
        ended: false,
    }
    .decode()
}

enum Reach {
    Codes(usize),
    Lines(usize),
    End,
    Instruction(usize),
}

struct Block {
    test: usize,
    otherwise: Option<usize>,
}

struct Decoder<'a> {
    format: DeviceFormat,
    lines: Vec<(usize, &'a str)>,
    pos: usize,
    cipher: Option<CodeBreaker>,
    program: Program,
    starts: Vec<(usize, usize)>,
    branches: Vec<(usize, usize, Reach)>,
    block: Option<Block>,
    slots: u8,
    ended: bool,
}

impl Decoder<'_> {
    fn take(&mut self, parent: usize) -> Result<(usize, [u32; 2]), ListError> {
        let &(line, text) = self
            .lines
            .get(self.pos)
            .ok_or(ListError::new(parent, "missing continuation line"))?;
        self.pos += 1;
        let (pair, digits) = words(text).map_err(|why| ListError::new(line, why))?;
        if digits != self.format.width() {
            return Err(ListError::new(
                line,
                "wrong line width for the selected format",
            ));
        }
        let plain = match self.format {
            DeviceFormat::ActionReplayV1 => action_replay(pair, false),
            DeviceFormat::ActionReplayV3 => action_replay(pair, true),
            DeviceFormat::CodeBreaker => self
                .cipher
                .as_ref()
                .map_or(pair, |cipher| cipher.decrypt(pair)),
            DeviceFormat::RawV1 | DeviceFormat::RawV3 => pair,
        };
        Ok((line, plain))
    }

    fn decode(mut self) -> Result<Program, ListError> {
        if self.lines.is_empty() {
            return Err(ListError::new(1, "empty cheat list"));
        }
        while let Some(&(line, _)) = self.lines.get(self.pos) {
            if self.ended {
                return Err(ListError::new(line, "unexpected line after end of list"));
            }
            self.starts.push((self.pos, self.program.ops.len()));
            let (_, [word, value]) = self.take(line)?;
            match self.format {
                DeviceFormat::CodeBreaker => self.codebreaker(line, word, value)?,
                _ if value == GAME_ID => {
                    self.program.ids.push((line, word));
                    self.push(line, Operation::Nop)?;
                }
                _ if word == 0xdead_face => {
                    return Err(ListError::new(line, "unsupported DEADFACE seed change"));
                }
                DeviceFormat::RawV1 | DeviceFormat::ActionReplayV1 => self.v1(line, word, value)?,
                DeviceFormat::RawV3 | DeviceFormat::ActionReplayV3 => self.v3(line, word, value)?,
            }
        }
        self.close_block(self.program.ops.len());
        let end = self.program.ops.len();
        self.starts.push((self.lines.len(), end));
        for (index, code, reach) in self.branches {
            let (line, op) = &mut self.program.ops[index];
            let to = match reach {
                Reach::Codes(count) => self.starts.get(code + 1 + count).map(|&(_, i)| i),
                Reach::Lines(count) => self
                    .starts
                    .binary_search_by_key(&(self.starts[code].0 + 1 + count), |&(start, _)| start)
                    .ok()
                    .map(|i| self.starts[i].1),
                Reach::End => Some(end),
                Reach::Instruction(to) => Some(to),
            }
            .ok_or(ListError::new(
                *line,
                "condition extends past the list or into a continuation",
            ))?;
            let skip = u32::try_from(to - index - 1)
                .map_err(|_| ListError::new(*line, "cheat list is too long"))?;
            match op {
                Operation::If { skip: target, .. } | Operation::Jump(target) => *target = skip,
                _ => unreachable!("only branches are resolved"),
            }
        }
        Ok(self.program)
    }

    fn push(&mut self, line: usize, op: Operation) -> Result<(), ListError> {
        op.validate(0).map_err(|why| ListError::new(line, why))?;
        self.program.ops.push((line, op));
        Ok(())
    }

    fn note(&mut self, line: usize, message: &'static str) -> Result<(), ListError> {
        self.program.notes.push(ListNote { line, message });
        self.push(line, Operation::Nop)
    }

    fn hook(&mut self, line: usize) -> Result<(), ListError> {
        self.note(line, "Hook accepted. The list runs once per field.")
    }

    fn branch(&mut self, line: usize, op: Operation, reach: Reach) -> Result<(), ListError> {
        let index = self.program.ops.len();
        self.push(line, op)?;
        self.branches.push((index, self.starts.len() - 1, reach));
        Ok(())
    }

    fn close_block(&mut self, end: usize) {
        if let Some(block) = self.block.take() {
            let index = block.otherwise.unwrap_or(block.test);
            self.branches.push((index, 0, Reach::Instruction(end)));
        }
    }

    fn codebreaker(&mut self, line: usize, word: u32, value: u32) -> Result<(), ListError> {
        let address = word & 0x0fff_ffff;
        let half = ram(address, Width::Half, value);
        let op = match word >> 28 {
            0 if address <= 0xffff && value <= 0xf => {
                return self.note(line, "Master code accepted. Cartridge CRC is unchecked.");
            }
            1 if value <= 0xf => return self.hook(line),
            2 => Operation::Update {
                patch: half,
                op: Update::Or,
            },
            3 if value <= 0xff => Operation::Patch(ram(address, Width::Byte, value)),
            4 => {
                let (_, [counts, stride]) = self.take(line)?;
                Operation::Slide {
                    start: half,
                    count: counts & 0xffff,
                    stride,
                    increment: counts >> 16,
                }
            }
            5 => return Err(ListError::new(line, "unsupported CodeBreaker super write")),
            6 => Operation::Update {
                patch: half,
                op: Update::And,
            },
            8 => Operation::Patch(half),
            9 => {
                self.cipher = Some(CodeBreaker::seed([word, value]));
                Operation::Nop
            }
            0xe => Operation::Update {
                patch: half,
                op: Update::Add,
            },
            kind => {
                let (address, test) = match kind {
                    7 => (address, Test::Equal),
                    0xa => (address, Test::NotEqual),
                    0xb => (address, Test::SignedGreater),
                    0xc => (address, Test::SignedLess),
                    0xd if address == 0x20 => (0x0400_0130, Test::NoBits),
                    0xf => (address, Test::AnyBits),
                    _ => {
                        return Err(ListError::new(
                            line,
                            "unsupported CodeBreaker code or reserved digits",
                        ));
                    }
                };
                return self.branch(
                    line,
                    condition(address, Width::Half, value, test),
                    Reach::Codes(1),
                );
            }
        };
        self.push(line, op)
    }

    fn v1(&mut self, line: usize, word: u32, value: u32) -> Result<(), ListError> {
        let address = word & 0x0fff_ffff;
        let op = match word >> 28 {
            0 if value <= 0xff => Operation::Patch(ram(address, Width::Byte, value)),
            1 if value <= 0xffff => Operation::Patch(ram(address, Width::Half, value)),
            2 => Operation::Patch(ram(address, Width::Word, value)),
            3 if (2..=0xffff).contains(&address) => {
                let count = address - 1;
                for i in (0..count).step_by(2) {
                    let (line, [first, second]) = self.take(line)?;
                    self.push(line, Operation::Patch(ram(first, Width::Word, value)))?;
                    if i + 1 < count {
                        self.push(line, Operation::Patch(ram(second, Width::Word, value)))?;
                    } else if second != 0 {
                        return Err(ListError::new(
                            line,
                            "expected zero padding in the final address line",
                        ));
                    }
                }
                return Ok(());
            }
            6 if matches!(value >> 16, 0 | 0x1000) => {
                self.claim_slot(line, 0)?;
                rom(word, value)
            }
            0xd if value <= 0xffff => {
                return self.branch(
                    line,
                    condition(address, Width::Half, value, Test::Equal),
                    Reach::Codes(1),
                );
            }
            0xe if address >> 24 == 0 && value >> 28 == 0 => {
                let count = ((address >> 16) & 0xff) as usize;
                if count != 0 && self.pos == self.lines.len() {
                    return Err(ListError::new(line, "condition has no following code"));
                }
                return self.branch(
                    line,
                    condition(value, Width::Half, address & 0xffff, Test::Equal),
                    Reach::Lines(count),
                );
            }
            0xf if value & !0xf03 == 0 && value & 3 != 0 => return self.hook(line),
            _ => {
                return Err(ListError::new(
                    line,
                    "unsupported Action Replay v1/v2 code or reserved digits",
                ));
            }
        };
        self.push(line, op)
    }

    fn v3(&mut self, line: usize, word: u32, value: u32) -> Result<(), ListError> {
        if word == 0 {
            return self.special(line, value);
        }
        let top = word >> 24;
        let address = v3_address(word);
        let size = (word >> 25) & 3;
        let width = width_for(size);
        let group = word >> 30;
        let comparison = (word >> 27) & 7;
        if comparison != 0 {
            let test = if size == 3 {
                Test::Never
            } else {
                [
                    Test::Equal,
                    Test::NotEqual,
                    Test::SignedLess,
                    Test::SignedGreater,
                    Test::Less,
                    Test::Greater,
                    Test::AnyBits,
                ][(comparison - 1) as usize]
            };
            let op = condition(address, width, value & width.mask(), test);
            return match group {
                0 | 1 => self.branch(line, op, Reach::Codes(group as usize + 1)),
                2 if self.block.is_none() => {
                    self.block = Some(Block {
                        test: self.program.ops.len(),
                        otherwise: None,
                    });
                    self.push(line, op)
                }
                2 => Err(ListError::new(line, "unsupported nested condition block")),
                _ => self.branch(line, op, Reach::End),
            };
        }
        let patch = ram(address, width, value & width.mask());
        let extra = match width {
            Width::Byte => value >> 8,
            Width::Half => value >> 16,
            Width::Word => 0,
        };
        let op = match top {
            0 | 2 => Operation::Slide {
                start: patch,
                count: extra + 1,
                stride: width.bytes(),
                increment: 0,
            },
            4 => Operation::Patch(patch),
            0x40 | 0x42 | 0x44 => Operation::Pointer {
                source: address,
                offset: extra * width.bytes(),
                width,
                value: patch.value,
            },
            0x80 if address == 0 && value == 0 => Operation::Nop,
            0x80 | 0x82 | 0x84 => Operation::Update {
                patch,
                op: Update::Add,
            },
            0xc4 | 0xc5 => return self.hook(line),
            0xc6 | 0xc7 => Operation::Io {
                address: 0x0400_0000 | (word & 0x00ff_ffff),
                width: if top == 0xc6 {
                    Width::Half
                } else {
                    Width::Word
                },
                value: if top == 0xc6 { value & 0xffff } else { value },
            },
            _ => return Err(ListError::new(line, "unsupported Action Replay v3 code")),
        };
        self.push(line, op)
    }

    fn claim_slot(&mut self, line: usize, slot: u32) -> Result<(), ListError> {
        let bit = 1 << slot;
        if self.slots & bit != 0 {
            return Err(ListError::new(
                line,
                "ROM patch slot already used in this list",
            ));
        }
        self.slots |= bit;
        Ok(())
    }

    fn special(&mut self, line: usize, value: u32) -> Result<(), ListError> {
        let top = value >> 24;
        let op = match value {
            0 => {
                self.ended = true;
                Operation::Nop
            }
            0x4000_0000 if self.block.is_some() => {
                self.close_block(self.program.ops.len() + 1);
                Operation::Nop
            }
            0x6000_0000 => {
                let block = self
                    .block
                    .as_mut()
                    .filter(|block| block.otherwise.is_none())
                    .ok_or(ListError::new(
                        line,
                        "ELSE requires an open block without an ELSE",
                    ))?;
                let index = self.program.ops.len();
                block.otherwise = Some(index);
                self.branches
                    .push((block.test, 0, Reach::Instruction(index + 1)));
                Operation::Jump(0)
            }
            _ => match top {
                0x18 | 0x1a | 0x1c | 0x1e => {
                    self.claim_slot(line, (top - 0x18) / 2)?;
                    let (continuation, [half, reserved]) = self.take(line)?;
                    if half > 0xffff || reserved != 0 {
                        return Err(ListError::new(
                            continuation,
                            "ROM patch continuation requires a halfword and zero",
                        ));
                    }
                    rom(value, half)
                }
                0x80 | 0x82 | 0x84 => {
                    let (_, [start, params]) = self.take(line)?;
                    let width = width_for((top - 0x80) / 2);
                    Operation::Slide {
                        start: ram(v3_address(value), width, start & width.mask()),
                        count: (params >> 16) & 0xff,
                        stride: (params & 0xffff) * width.bytes(),
                        increment: params >> 24,
                    }
                }
                _ => {
                    return Err(ListError::new(
                        line,
                        "unsupported Action Replay v3 special code",
                    ));
                }
            },
        };
        self.push(line, op)
    }
}

const fn ram(address: u32, width: Width, value: u32) -> RawPatch {
    RawPatch {
        kind: Target::Ram,
        address,
        width,
        value,
    }
}

fn rom(word: u32, value: u32) -> Operation {
    let [low, high, ..] = value.to_le_bytes();
    Operation::RomHalf {
        offset: (word & 0x00ff_ffff) << 1,
        value: u16::from_le_bytes([low, high]),
    }
}

const fn condition(address: u32, width: Width, value: u32, test: Test) -> Operation {
    Operation::If {
        address,
        width,
        value,
        test,
        skip: 0,
    }
}

const fn v3_address(word: u32) -> u32 {
    ((word & 0x00f0_0000) << 4) | (word & 0x000f_ffff)
}

const fn width_for(size: u32) -> Width {
    match size {
        0 => Width::Byte,
        1 => Width::Half,
        _ => Width::Word,
    }
}

/// Decode one list written as `kind`: a named device format, a detected
/// one (`Par`), or raw RAM or ROM patches.
///
/// # Errors
/// Reports the source line and reason when the list cannot be admitted.
pub fn decode_list(kind: crate::Kind, text: &str) -> Result<Program, ListError> {
    match kind {
        crate::Kind::Ram | crate::Kind::Rom => decode_raw_list(kind, text),
        crate::Kind::Par => decode_device(detect_device(text)?, text),
        crate::Kind::Device(format) => decode_device(format, text),
        crate::Kind::GameGenie => Err(ListError::new(
            1,
            "the Game Boy Advance has no Game Genie codes",
        )),
    }
}

/// Parse an ordered raw RAM or ROM list with source-line diagnostics.
///
/// # Errors
/// Reports the first invalid raw patch or an empty list.
pub fn decode_raw_list(kind: crate::Kind, text: &str) -> Result<Program, ListError> {
    let mut program = Program::default();
    for (line, input) in lines(text) {
        let patch = super::decode_raw(kind, input).map_err(|error| {
            let reason = match error {
                crate::DecodeError::OddAddress => "unaligned raw patch",
                crate::DecodeError::OutOfRange(_) => "raw patch is outside admitted cheat memory",
                _ => "invalid raw patch, expected ADDRESS:VALUE",
            };
            ListError::new(line, reason)
        })?;
        program.ops.push((line, Operation::Patch(patch)));
    }
    if program.ops.is_empty() {
        return Err(ListError::new(1, "empty cheat list"));
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_order_and_marker_detection() {
        let v1 = "40CA9C2C 0425B83A\n89EC6F20 9693B97D\n361E3586CD38BA79";
        assert_eq!(detect_device(v1), Ok(DeviceFormat::ActionReplayV1));
        assert!(detect_device("361E3586CD38BA79").is_err());
        assert!(detect_device("454B4D41 001DC0DE").is_err());
        let hash = [7; 20];
        let entry = crate::IndexEntry {
            served_for: hash,
            validated: Some(hash),
            kind: "game-shark",
            codes: &[v1],
        };
        let program = crate::admit_gba_index_entry(&hash, &entry).unwrap();
        assert_eq!(program.notes()[0].line, 2);
        assert!(program.check_game_id(Some(0x454b_4d41)).is_ok());
        assert_eq!(program.check_game_id(None).unwrap_err().line, 1);
        assert_eq!(
            program.operations().last(),
            Some(Operation::Patch(ram(0x0202_5bcc, Width::Half, 0x44)))
        );
        assert_eq!(
            crate::admit_gba_index_entry(&[1; 20], &entry),
            Err(crate::AdmitError::HashMismatch)
        );

        let v3 = "A86CDBA5 19BA49B3\nBB0C2FFA D24902D2\n78DA95DF 44018CB4";
        assert_eq!(detect_device(v3), Ok(DeviceFormat::ActionReplayV3));
        let program = decode_device(DeviceFormat::ActionReplayV3, v3).unwrap();
        assert_eq!(program.operations().last(), Some(rom(0x1804_2785, 0x2100)));

        let cb = "9F50A234 5E0D\nC5091D9C 0F9C\n941A1AEE 77B1\n0E5B395C 1A96";
        assert_eq!(detect_device(cb), Ok(DeviceFormat::CodeBreaker));
        let program = decode_device(DeviceFormat::CodeBreaker, cb).unwrap();
        assert_eq!(
            program.operations().last(),
            Some(Operation::Patch(ram(0x0300_4420, Width::Byte, 1)))
        );
    }

    #[test]
    fn conditions_resolve_complete_codes_and_physical_lines() {
        let code = "72000000 0001\n42000004 0002\n00010003 0002\n8200000A 00AB";
        let program = decode_device(DeviceFormat::CodeBreaker, code).unwrap();
        assert_eq!(
            program.operations().collect::<Vec<_>>(),
            [
                Operation::If {
                    address: 0x0200_0000,
                    width: Width::Half,
                    value: 1,
                    test: Test::Equal,
                    skip: 1
                },
                Operation::Slide {
                    start: ram(0x0200_0004, Width::Half, 2),
                    count: 3,
                    stride: 2,
                    increment: 1
                },
                Operation::Patch(ram(0x0200_000a, Width::Half, 0xab)),
            ]
        );
        let suffix = "\n30000003 12345678\n02000004 02000008";
        for (count, valid) in [('1', false), ('2', true), ('3', false)] {
            let text = alloc::format!("E00{count}0000 02000000{suffix}");
            assert_eq!(decode_device(DeviceFormat::RawV1, &text).is_ok(), valid);
        }
    }

    #[test]
    fn device_errors_are_line_specific() {
        for (format, text, line) in [
            (DeviceFormat::CodeBreaker, "\n52000000 0001", 2),
            (DeviceFormat::CodeBreaker, "42000000 0000", 1),
            (DeviceFormat::CodeBreaker, "42000000 0000\n00000002 0001", 1),
            (
                DeviceFormat::RawV1,
                "DEADFACE 00000102\n02000000 00000001",
                1,
            ),
            (DeviceFormat::RawV1, "D4000130 000003F9", 1),
            (DeviceFormat::RawV3, "00000000 60000000", 1),
            (
                DeviceFormat::RawV3,
                "00000000 00000000\n02200000 00000001",
                2,
            ),
            (
                DeviceFormat::RawV3,
                "00000000 18000000\n00001234 00000000\n00000000 18000001",
                3,
            ),
        ] {
            assert_eq!(decode_device(format, text).unwrap_err().line, line);
        }
    }

    #[test]
    fn a_list_kind_round_trips_its_key_and_reports_the_failing_line() {
        for format in [
            DeviceFormat::CodeBreaker,
            DeviceFormat::ActionReplayV1,
            DeviceFormat::ActionReplayV3,
            DeviceFormat::RawV1,
            DeviceFormat::RawV3,
        ] {
            assert_eq!(DeviceFormat::from_key(format.key()), Some(format));
            let kind = crate::Kind::Device(format);
            assert_eq!(crate::Kind::from_key(kind.key()), Some(kind));
        }
        let raw = decode_list(crate::Kind::Ram, "02000000:01\n\n03000000:0203").unwrap();
        assert_eq!(raw.operations().len(), 2);
        let bad = decode_list(crate::Kind::Ram, "02000000:01\nnot a code").unwrap_err();
        assert_eq!(bad.line, 2);
        assert!(decode_list(crate::Kind::GameGenie, "AAAA-AAAA").is_err());
        assert!(
            crate::decode(
                crate::System::GameBoyAdvance,
                crate::Kind::Ram,
                "02000000:01"
            )
            .is_err()
        );
    }
}
