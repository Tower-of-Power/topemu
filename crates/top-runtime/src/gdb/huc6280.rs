// SPDX-License-Identifier: MPL-2.0
//! Little-endian `HuC6280` RSP target for the PC Engine family.
//!
//! Memory and instruction addresses are logical. The PCE probe resolves
//! the current MPR mapping for each access and uses storage identities for
//! admitted writes. See `docs/tools/gdb-stub.md` for the register map,
//! breakpoint kinds and client qualification record (U-1611).

use std::ops::RangeInclusive;

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, PCE_CPU_SOURCE,
    PCE_LOGICAL_SPACE, PceCodeAddress, Rule, RuleAction, RuleId, RuleSelector, SourceId, Time,
};
use top_session::PceSession;

use super::{ByteOrder, GdbArch, GdbRegister, GdbTarget};

const PC_INDEX: usize = 5;
const SPEED_INDEX: usize = 14;
const NAMES: [&str; 15] = [
    "A", "X", "Y", "S", "P", "PC", "MPR0", "MPR1", "MPR2", "MPR3", "MPR4", "MPR5", "MPR6", "MPR7",
    "Speed",
];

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
<architecture>huc6280</architecture>
<feature name="org.topemu.huc6280.core">
<reg name="a" bitsize="8" type="uint8"/>
<reg name="x" bitsize="8" type="uint8"/>
<reg name="y" bitsize="8" type="uint8"/>
<reg name="s" bitsize="8" type="uint8"/>
<reg name="p" bitsize="8" type="uint8"/>
<reg name="pc" bitsize="16" type="code_ptr" generic="pc"/>
<reg name="mpr0" bitsize="8" type="uint8"/>
<reg name="mpr1" bitsize="8" type="uint8"/>
<reg name="mpr2" bitsize="8" type="uint8"/>
<reg name="mpr3" bitsize="8" type="uint8"/>
<reg name="mpr4" bitsize="8" type="uint8"/>
<reg name="mpr5" bitsize="8" type="uint8"/>
<reg name="mpr6" bitsize="8" type="uint8"/>
<reg name="mpr7" bitsize="8" type="uint8"/>
<reg name="speed" bitsize="8" type="uint8"/>
</feature>
</target>
"#;

struct Huc6280;

static ARCH: Huc6280 = Huc6280;

impl GdbArch for Huc6280 {
    fn master(&self) -> SourceId {
        PCE_CPU_SOURCE
    }

    fn memory_space(&self) -> AddressSpace {
        PCE_LOGICAL_SPACE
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
            SPEED_INDEX => 1,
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
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction {
                pc: PceCodeAddress::Logical(pc).pc(),
            },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        Ok(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(PCE_LOGICAL_SPACE),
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

impl GdbTarget for PceSession {
    fn arch(&self) -> &'static dyn GdbArch {
        &ARCH
    }

    fn default_allow_writes(&self) -> bool {
        false
    }

    fn permits_gdb(&self) -> bool {
        !self.integrity_mode()
    }

    fn install_gdb_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_pce_debug_rule(rule)
    }

    fn cut(&self) -> Time {
        Self::cut(self)
    }
}
