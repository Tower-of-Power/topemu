// SPDX-License-Identifier: MPL-2.0
//! Big-endian SH-2 remote target for the 32X: the master as thread 1, the slave
//! as thread 2.
//!
//! Register numbers are those of GDB's SH target (`gdb/sh-tdep.h`), recorded
//! with their confidence in `docs/tools/gdb-stub.md`.

use std::ops::RangeInclusive;

use top_core::S32xProfile;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Rule, RuleAction, RuleSelector,
    SourceId, Time,
};
use top_session::{NativeSession, SH_MASTER, SH_MASTER_SPACE, SH_SLAVE, SH_SLAVE_SPACE};

use super::{ByteOrder, GdbArch, GdbRegister, GdbTarget};

/// The PC register number in `p` and the `g` packet.
pub const PC_INDEX: usize = 16;

/// Names the session's probe uses, in GDB's order.
const NAMES: [&str; 23] = [
    "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14",
    "R15", "PC", "PR", "GBR", "VBR", "MACH", "MACL", "SR",
];

const REGISTERS: [GdbRegister; NAMES.len()] = {
    let mut registers = [GdbRegister {
        number: 0,
        name: "",
        width: 4,
    }; NAMES.len()];
    let mut index = 0;
    while index < NAMES.len() {
        registers[index].number = index;
        registers[index].name = NAMES[index];
        index += 1;
    }
    registers
};

/// The `target.xml` document. GDB's SH target has a fixed register layout for
/// each processor and reads only the architecture from here.
pub const TARGET_XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE target SYSTEM "gdb-target.dtd">
<target version="1.0">
<architecture>sh2</architecture>
</target>
"#;

/// Wire architecture of one SH-2.
pub struct Sh2 {
    master: SourceId,
    space: AddressSpace,
}

static MASTER: Sh2 = Sh2 {
    master: SH_MASTER,
    space: SH_MASTER_SPACE,
};
static SLAVE: Sh2 = Sh2 {
    master: SH_SLAVE,
    space: SH_SLAVE_SPACE,
};

impl GdbArch for Sh2 {
    fn master(&self) -> SourceId {
        self.master
    }

    fn memory_space(&self) -> AddressSpace {
        self.space
    }

    fn target_xml(&self, annex: &str) -> Option<&'static str> {
        (annex == "target.xml").then_some(TARGET_XML)
    }

    fn registers(&self) -> &'static [GdbRegister] {
        &REGISTERS
    }

    fn byte_order(&self) -> ByteOrder {
        ByteOrder::Big
    }

    fn pc_register(&self) -> usize {
        PC_INDEX
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        // Kind 2 is the size of an SH-2 instruction.
        if kind != 2 || address & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: self.master,
            selector: RuleSelector::Instruction { pc: address },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        Ok(Rule {
            source: self.master,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(self.space),
                addresses: u64::from(*addresses.start())..=u64::from(*addresses.end()),
                kind,
                // The session compares each byte of an access with the range.
                lanes: 0xf,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

impl<const PEER: bool> GdbTarget for NativeSession<S32xProfile<false, true, PEER>> {
    fn arch(&self) -> &'static dyn GdbArch {
        &MASTER
    }

    fn additional_cpus(&self) -> &'static [&'static dyn GdbArch] {
        const CPUS: &[&dyn GdbArch] = &[&SLAVE];
        CPUS
    }

    fn permits_gdb(&self) -> bool {
        !self.has_accelerator() && !self.integrity_mode()
    }

    fn permits_writes(&self) -> bool {
        false
    }

    fn cut(&self) -> Time {
        Self::cut(self)
    }
}
