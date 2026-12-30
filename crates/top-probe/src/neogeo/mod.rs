// SPDX-License-Identifier: MPL-2.0
//! Neo Geo listing names and board analysis. Display annotations never
//! supply execution evidence, branch targets or user symbols.

use alloc::{string::String, vec::Vec};

use crate::{
    flow::{AccessRole, EffectiveAddress, Register, Update, Width},
    listing::{self, Cpu},
};

pub mod analysis;
mod names;
mod symbols;
pub use names::{m68k, port};
pub use symbols::SymbolStore;
pub mod physical;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    Aes,
    Mvs,
    Cd,
}

/// Caller assertions for this listing only. Never filled from CPU state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Bases {
    pub a5: Option<u32>,
    pub a6: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Site {
    Instruction,
    Memory,
    Port,
}

/// One candidate. A port address denotes only its low byte. A base register
/// identifies an inference independently of the origin of the display name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reference {
    pub site: Site,
    pub address: u32,
    pub base: Option<u16>,
    pub builtin: Option<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Name {
    Builtin(&'static str),
    User(String),
    Unnamed,
}

impl Reference {
    /// Resolve an exact memory symbol first. Preserve unnamed inferences,
    /// but omit direct references for which there is no display information.
    pub fn resolve(self, user: impl FnOnce(u32) -> Option<String>) -> Option<Name> {
        let symbol = (self.site != Site::Port)
            .then(|| user(self.address))
            .flatten();
        symbol
            .map(Name::User)
            .or_else(|| self.builtin.map(Name::Builtin))
            .or_else(|| self.base.map(|_| Name::Unnamed))
    }
}

/// A missing logical PC (physical CDL listing) suppresses both PC labels
/// and relative operands. Only fully decoded instructions supply references.
#[must_use]
pub fn references(
    board: Board,
    cpu: Cpu,
    pc: Option<u32>,
    bytes: &[u8],
    bases: Bases,
) -> Vec<Reference> {
    let mut result = Vec::new();
    let Ok(facts) = listing::decode_facts(cpu, pc.unwrap_or(0), bytes) else {
        return result;
    };
    if let (Cpu::M68k, Some(address)) = (cpu, pc) {
        result.push(Reference {
            site: Site::Instruction,
            address,
            base: None,
            builtin: m68k(board, address, false),
        });
    }
    for operand in facts.operands {
        let write = matches!(
            operand.role,
            AccessRole::Write | AccessRole::ReadModifyWrite
        );
        let (address, base) = match operand.ea {
            EffectiveAddress::PortImmediate(low) if cpu == Cpu::Z80 => {
                result.push(Reference {
                    site: Site::Port,
                    address: u32::from(low),
                    base: None,
                    builtin: port(board, low, write),
                });
                continue;
            }
            _ if cpu != Cpu::M68k => continue,
            EffectiveAddress::Absolute { address, .. } => (address, None),
            EffectiveAddress::Relative {
                base, index: None, ..
            } if pc.is_some() => (base, None),
            EffectiveAddress::Indirect {
                register: Register::Address(reg @ (5 | 6)),
                displacement,
                index: None,
                update: Update::None,
            } if listing::is_displacement(bytes, operand.role) => {
                let Some(value) = (if reg == 5 { bases.a5 } else { bases.a6 }) else {
                    continue;
                };
                (
                    value.wrapping_add_signed(displacement) & cpu.mask(),
                    Some(reg),
                )
            }
            _ => continue,
        };
        let builtin = if address == 0x30_0000 && write && operand.width != Width::Byte {
            Some("WATCHDOG")
        } else if operand.role == AccessRole::AddressAnchor {
            m68k(board, address, true).or_else(|| m68k(board, address, false))
        } else {
            m68k(board, address, write)
        };
        result.push(Reference {
            site: Site::Memory,
            address,
            base,
            builtin,
        });
    }
    result
}
