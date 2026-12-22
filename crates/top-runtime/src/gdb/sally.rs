// SPDX-License-Identifier: MPL-2.0
//! Loopback RSP register and logical bus layout for SALLY.

use std::ops::RangeInclusive;

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Rule, RuleAction, RuleSelector,
    SourceId, Time,
};
use top_session::A7800Session;

use super::{ByteOrder, GdbArch, GdbRegister, GdbTarget};

const PC_INDEX: usize = 5;

const NAMES: [&str; 6] = ["A", "X", "Y", "S", "P", "PC"];

const REGISTERS: [GdbRegister; NAMES.len()] = {
    let mut registers = [GdbRegister {
        number: 0,
        name: "",
        width: 1,
    }; NAMES.len()];
    let mut index = 0;
    while index < NAMES.len() {
        registers[index].number = index;
        registers[index].name = NAMES[index];
        index += 1;
    }
    registers[PC_INDEX].width = 2;
    registers
};

const TARGET_XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE target SYSTEM "gdb-target.dtd">
<target version="1.0">
<architecture>mos6502</architecture>
<feature name="org.topemu.mos6502.core">
<reg name="a" bitsize="8" type="uint8"/>
<reg name="x" bitsize="8" type="uint8"/>
<reg name="y" bitsize="8" type="uint8"/>
<reg name="s" bitsize="8" type="uint8"/>
<reg name="p" bitsize="8" type="uint8"/>
<reg name="pc" bitsize="16" type="code_ptr" generic="pc"/>
</feature>
</target>
"#;

struct Sally;

static ARCH: Sally = Sally;

impl GdbArch for Sally {
    fn master(&self) -> SourceId {
        SourceId(0)
    }

    fn memory_space(&self) -> AddressSpace {
        AddressSpace(0)
    }

    fn max_address(&self) -> u32 {
        u32::from(u16::MAX)
    }

    fn target_xml(&self, annex: &str) -> Option<&'static str> {
        (annex == "target.xml").then_some(TARGET_XML)
    }

    fn registers(&self) -> &'static [GdbRegister] {
        &REGISTERS
    }

    fn byte_order(&self) -> ByteOrder {
        ByteOrder::Little
    }

    fn pc_register(&self) -> usize {
        PC_INDEX
    }

    fn validate_register_write(&self, register: GdbRegister, value: u64) -> Result<(), DebugError> {
        let max = match register.number {
            PC_INDEX => u64::from(u16::MAX),
            _ => u64::from(u8::MAX),
        };
        if value > max {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        if !matches!(kind, 0 | 1) {
            return Err(DebugError::InvalidTarget);
        }
        let pc = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        Ok(Rule {
            source: SourceId(0),
            selector: RuleSelector::Instruction { pc: u32::from(pc) },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        Ok(Rule {
            source: SourceId(0),
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(AddressSpace(0)),
                addresses: u64::from(*addresses.start())..=u64::from(*addresses.end()),
                kind,
                lanes: 1,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

impl GdbTarget for A7800Session {
    fn arch(&self) -> &'static dyn GdbArch {
        &ARCH
    }

    fn default_allow_writes(&self) -> bool {
        false
    }

    fn permits_gdb(&self) -> bool {
        self.active_integrity_claim().is_none()
    }

    fn cut(&self) -> Time {
        Self::cut(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_six_sally_registers_and_a_sixteen_bit_logical_bus() {
        assert_eq!(
            ARCH.registers().iter().map(|reg| reg.width).sum::<usize>(),
            7
        );
        let pc = ARCH.registers()[ARCH.pc_register()];
        assert_eq!(pc.name, "PC");
        assert_eq!(ARCH.decode_single_register(pc, "34f0"), Some(0xf034));
        assert_eq!(
            ARCH.target_xml("target.xml")
                .unwrap()
                .matches("<reg ")
                .count(),
            6
        );
        assert!(ARCH.breakpoint(0xffff, 1).is_ok());
        assert_eq!(ARCH.breakpoint(0x1_0000, 1), Err(DebugError::InvalidTarget));
        assert!(matches!(
            ARCH.watchpoint(AccessKind::Write, 0x1800..=0x1801)
                .unwrap()
                .selector,
            RuleSelector::Access {
                phase: AccessPhase::Post,
                ..
            }
        ));
    }
}
