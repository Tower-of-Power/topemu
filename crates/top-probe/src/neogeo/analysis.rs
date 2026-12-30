// SPDX-License-Identifier: MPL-2.0
//! Neo Geo entry conventions and direction-sensitive bus references.
//!
//! 1. Vector zero is the initial stack. Header slots contain executable
//!    jumps. The eye-catcher mode and bank bytes are not code pointers.
//! 2. A 68000 word can select two byte-wide input registers. A long
//!    touches two words. A read-modify-write can select different devices.
//! 3. Z80 port selectors use the low byte. Bank selection is a cartridge
//!    read. An `OUT` to port 08 controls NMI.
//!
//! References and confidence:
//! - Header (single-source): [Neo Geo Development Wiki](https://wiki.neogeodev.org/index.php?oldid=9154),
//!   `crates/top-probe/src/neogeo/names.rs:51-74`.
//! - Cartridge decode (consensus): `crates/top-neogeo/src/board.rs:83-202`.
//! - CD decode (single-source): `crates/top-core/src/ngcd/board.rs:1537-1554,1680-1837`.
//! - Video (official map and documented aliases): `crates/top-lspc/src/lib.rs:65-98`.

use super::{Board, m68k, port};
use crate::analyze::MAX_INSTRUCTION_BYTES_CAP;
use crate::{
    flow::{
        AccessRole::{Compare, Read, ReadModifyWrite, Write},
        EffectiveAddress, Width,
    },
    listing::{self, Cpu},
};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Root {
    pub name: &'static str,
    pub pc: u32,
    pub source: u32,
}

fn pointer(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

/// Each lookup returns only the contiguous tail of one mapped ROM window.
/// CD entry points come exclusively from captured instruction consumption.
#[must_use]
pub fn roots<'a>(board: Board, cpu: Cpu, lookup: impl Fn(u32) -> Option<&'a [u8]>) -> Vec<Root> {
    let mut result = Vec::new();
    if board == Board::Cd {
        return result;
    }
    let valid = |pc| {
        (cpu == Cpu::Z80 || (pc >= 0x100 && pc & 1 == 0))
            && lookup(pc).is_some_and(|bytes| {
                listing::decode_facts(
                    cpu,
                    pc,
                    &bytes[..bytes.len().min(MAX_INSTRUCTION_BYTES_CAP)],
                )
                .is_ok()
            })
    };
    if cpu == Cpu::Z80 {
        for pc in (0..=0x38).step_by(8).chain([0x66]) {
            if valid(pc) {
                let name = match pc {
                    0 => "RESET",
                    0x66 => "NMI",
                    _ => "RST",
                };
                result.push(Root {
                    name,
                    pc,
                    source: pc,
                });
            }
        }
        return result;
    }
    if cpu != Cpu::M68k {
        return result;
    }
    for source in (4..0x100).step_by(4) {
        if let Some(pc) = lookup(source).and_then(pointer).filter(|&pc| valid(pc)) {
            result.push(Root {
                name: if source == 4 { "RESET" } else { "VECTOR" },
                pc,
                source,
            });
        }
    }
    if !lookup(0x100).is_some_and(|bytes| bytes.starts_with(b"NEO-GEO")) {
        return result;
    }
    for pc in [0x122, 0x128, 0x12e, 0x134] {
        let Some([0x4e, 0xf9, tail @ ..]) = lookup(pc) else {
            continue;
        };
        let Some(name) = m68k(board, pc, false) else {
            continue;
        };
        if pointer(tail).is_some_and(valid) {
            result.push(Root {
                name,
                pc,
                source: pc,
            });
        }
    }
    if let Some(pc) = lookup(0x182).and_then(pointer).filter(|&pc| valid(pc)) {
        result.push(Root {
            name: "SECURITY_POINTER",
            pc,
            source: 0x182,
        });
    }
    result
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Access {
    pub register: &'static str,
    pub address: u32,
    pub write: bool,
    /// Only immediate `MOVE` and sampled bus payloads supply a value.
    pub value: Option<u32>,
}

fn canonical(board: Board, address: u32, write: bool) -> u32 {
    if board == Board::Cd {
        return match address {
            0xf0_0000..=0xff_ffff => 0xff_0000 | (address & 0x1ff),
            0x40_0000..=0x7f_ffff => 0x40_0000 | (address & 0x1fff),
            _ => address,
        };
    }
    match address {
        0x30_0000..=0x31_ffff => 0x30_0000 | (address & if write { 1 } else { 0x81 }),
        0x32_0000..=0x35_ffff => address & 0xfe_0001,
        0x38_0000..=0x39_ffff => 0x38_0000 | (address & if write { 0xff } else { 1 }),
        0x3a_0000..=0x3b_ffff => 0x3a_0000 | (address & 0x1f),
        0x3c_0000..=0x3d_ffff => 0x3c_0000 | (address & 15),
        0x40_0000..=0x7f_ffff => 0x40_0000 | (address & 0x1fff),
        _ => address,
    }
}

fn register(board: Board, address: u32, write: bool) -> Option<&'static str> {
    match address {
        0x30_0000 if !write => Some("REG_P1CNT"),
        0x30_0001 if !write => (board == Board::Mvs).then_some("REG_DIPSW"),
        0x32_0000 => Some("REG_SOUND"),
        0x2f_fff0..=0x40_1fff | 0xff_0000..=0xff_01ff => {
            m68k(board, address, write).filter(|&name| name != "NGCD_REGISTERS")
        }
        _ => None,
    }
}

/// Classify one bus operation, using CPU byte order for the optional payload.
#[must_use]
pub fn accesses(
    board: Board,
    cpu: Cpu,
    address: u32,
    width: Width,
    write: bool,
    value: Option<u32>,
) -> Vec<Access> {
    let mut result = Vec::new();
    if cpu == Cpu::Z80 {
        let low = address.to_le_bytes()[0];
        if let Some(register) = port(board, low, write) {
            result.push(Access {
                register,
                address: u32::from(low),
                write,
                value,
            });
        }
        return result;
    }
    if cpu != Cpu::M68k || (width != Width::Byte && address & 1 != 0) {
        return result;
    }
    let words = 1 + u32::from(width == Width::Long);
    for n in 0..words {
        let at = canonical(board, address.wrapping_add(2 * n), write);
        let payload = value.map(|v| (v >> (16 * (words - 1 - n))) & 0xffff);
        let word = width != Width::Byte;
        if word && write && (0x38_0000..0x3c_0000).contains(&at) {
            continue;
        }
        if board == Board::Cd
            && !write
            && ((word && at == 0x32_0000) || (!word && (0x3c_0000..=0x3c_000e).contains(&at)))
        {
            continue;
        }
        let split = word
            && ((0x30_0000..0x38_0000).contains(&at)
                || (board == Board::Cd
                    && (0xff_0104..=0xff_01ff).contains(&at)
                    && !matches!(at, 0xff_011c | 0xff_0188 | 0xff_018a)));
        for lane in 0..=u32::from(split) {
            let address = at + lane;
            let Some(register) = register(board, address, write) else {
                continue;
            };
            let value = payload.map(|v| {
                if split {
                    (v >> (8 * (1 - lane))) & 255
                } else {
                    v
                }
            });
            result.push(Access {
                register,
                address,
                write,
                value,
            });
        }
    }
    result
}

/// Only a complete instruction supplies static candidates. No guessed
/// register contents, indirect ports, address anchors or control targets.
#[must_use]
pub fn decoded(board: Board, cpu: Cpu, pc: u32, bytes: &[u8]) -> Vec<Access> {
    let mut result = Vec::new();
    let Ok(facts) = listing::decode_facts(cpu, pc, bytes) else {
        return result;
    };
    if facts.byte_len != bytes.len() {
        return result;
    }
    let literal = match facts.operands.first().map(|operand| operand.ea) {
        Some(EffectiveAddress::Immediate(value)) if matches!(bytes.first(), Some(0x10..=0x3f)) => {
            Some(value)
        }
        _ => None,
    };
    for operand in facts.operands {
        let address = match (cpu, operand.ea) {
            (Cpu::Z80, EffectiveAddress::PortImmediate(low)) => u32::from(low),
            (Cpu::M68k, ea) => {
                let Some(at) = ea.address() else { continue };
                at
            }
            _ => continue,
        };
        if matches!(operand.role, Read | Compare | ReadModifyWrite) {
            result.extend(accesses(board, cpu, address, operand.width, false, None));
        }
        if matches!(operand.role, Write | ReadModifyWrite) {
            result.extend(accesses(board, cpu, address, operand.width, true, literal));
        }
    }
    result
}
