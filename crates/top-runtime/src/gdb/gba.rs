// SPDX-License-Identifier: MPL-2.0
//! Little-endian ARM7TDMI remote target for Game Boy Advance.

use std::{io, net::SocketAddr, ops::RangeInclusive};

use top_host_api::{
    AccessKind, AddressSpace, DebugError, GBA_ARM, GBA_ARM_BUS, GbaWatch, Probe, Register,
    RegisterPoke, Rule, RuleSelector, SourceId, Time,
};
use top_session::gba::GbaSession;

use super::{ByteOrder, GdbArch, GdbConfig, GdbRegister, GdbServer, GdbTarget, arm};

/// ARM-state and Thumb-state GDB descriptor.
pub struct Arm7Tdmi;

impl GdbArch for Arm7Tdmi {
    fn master(&self) -> SourceId {
        GBA_ARM
    }

    fn memory_space(&self) -> AddressSpace {
        GBA_ARM_BUS
    }

    fn byte_order(&self) -> ByteOrder {
        ByteOrder::Little
    }

    fn target_xml(&self, annex: &str) -> Option<&'static str> {
        (annex == "target.xml").then_some(arm::XML)
    }

    fn registers(&self) -> &'static [GdbRegister] {
        &arm::REGISTERS
    }

    fn pc_register(&self) -> usize {
        15
    }

    fn register_pokes(&self, values: &[Option<u64>], current: &[Register]) -> Vec<RegisterPoke> {
        let changes_mode = values.get(16).copied().flatten().is_some_and(|cpsr| {
            super::target::register_value(current, "cpsr")
                .is_some_and(|old| (old ^ cpsr) & 0x1f != 0)
        });
        self.registers()
            .iter()
            .zip(values)
            .filter_map(|(reg, value)| {
                let value = (*value)?;
                let changed = super::target::register_value(current, reg.name) != Some(value);
                (changed || (changes_mode && (8..=14).contains(&reg.number))).then_some(
                    RegisterPoke {
                        master: GBA_ARM,
                        name: reg.name,
                        value,
                    },
                )
            })
            .collect()
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        let pc = match kind {
            2 => address & !1,
            4 if address & 3 == 0 => address,
            _ => return Err(DebugError::InvalidTarget),
        };
        Ok(Rule {
            source: GBA_ARM,
            selector: RuleSelector::Instruction { pc },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        if addresses.is_empty() || kind == AccessKind::Execute {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: GBA_ARM,
            selector: RuleSelector::GbaWatch(GbaWatch {
                kind,
                addresses,
                width: None,
                value: None,
            }),
        })
    }
}

impl GdbTarget for GbaSession {
    fn arch(&self) -> &'static dyn GdbArch {
        &Arm7Tdmi
    }

    fn cut(&self) -> Time {
        self.cut().into()
    }

    fn permits_gdb(&self) -> bool {
        !self.cpus().is_empty()
    }

    fn permits_writes(&self) -> bool {
        self.permits_gdb()
    }
}

impl GdbServer {
    /// Serve one loopback GDB client attached to a native GBA session.
    ///
    /// # Errors
    /// Returns session admission, emulation, or transport errors.
    pub fn serve_gba(
        addr: SocketAddr,
        session: &mut GbaSession,
        config: GdbConfig,
    ) -> io::Result<()> {
        let server = Self::bind(addr)?;
        session.pause().map_err(|error| {
            io::Error::new(io::ErrorKind::PermissionDenied, format!("{error:?}"))
        })?;
        server.serve_target(session, config, |session| {
            session
                .advance_debugger()
                .map_err(|error| io::Error::other(format!("{error:?}")))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdb::protocol::hex_encode;

    #[test]
    fn gba_descriptor_accepts_thumb_and_arm_breakpoints_and_uses_little_endian() {
        let arch = Arm7Tdmi;
        assert_eq!(
            arch.breakpoint(0x0800_0003, 2).unwrap().selector,
            RuleSelector::Instruction { pc: 0x0800_0002 }
        );
        assert_eq!(
            arch.breakpoint(0x0800_0004, 4).unwrap().selector,
            RuleSelector::Instruction { pc: 0x0800_0004 }
        );
        assert_eq!(
            arch.breakpoint(0x0800_0002, 4),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            arch.byte_order().encode(0x0200_0000, 4),
            Some(hex_encode(&[0, 0, 0, 2]))
        );
        assert_eq!(arch.registers().last().unwrap().number, 25);
    }
}
