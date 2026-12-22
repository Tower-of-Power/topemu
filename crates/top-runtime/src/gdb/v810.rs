// SPDX-License-Identifier: MPL-2.0
//! Little-endian V810 remote target for the PC-FX.
//!
//! The qualified client is the V810 port of LLDB. The layout, register order
//! and breakpoint kind, with sources and confidence levels, are recorded in
//! `docs/tools/gdb-stub.md`. No public GDB with a V810 target is known
//! (`U-1723`), so the stub always serves a target description instead of
//! relying on a client's built-in register numbering.

use std::ops::RangeInclusive;

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Register, RegisterPoke, Rule,
    RuleAction, RuleSelector, SourceId, Time,
};
use top_session::{PCFX_MEMORY, PCFX_V810, PcfxSession};

use super::{ByteOrder, GdbArch, GdbRegister, GdbTarget, target::register_value};

/// The PC register number in `p`, `P` and the `g` packet.
pub const PC_INDEX: usize = 45;

/// Registers in the client's order. `sr29`..`sr31` are not exposed by the
/// session probe, so they read as unavailable and refuse writes.
pub const REGISTER_COUNT: usize = 46;

const NAMES: [&str; REGISTER_COUNT] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15", "r16", "r17", "r18", "r19", "r20", "r21", "r22", "r23", "r24", "r25", "r26", "r27",
    "r28", "r29", "r30", "r31", "EIPC", "EIPSW", "FEPC", "FEPSW", "ECR", "PSW", "PIR", "TKCW",
    "CHCW", "ADTRE", "SR29", "SR30", "SR31", "PC",
];

const REGISTERS: [GdbRegister; REGISTER_COUNT] = {
    let mut registers = [GdbRegister {
        number: 0,
        name: "",
        width: 4,
    }; REGISTER_COUNT];
    let mut index = 0;
    while index < REGISTER_COUNT {
        registers[index].number = index;
        registers[index].name = NAMES[index];
        index += 1;
    }
    registers
};

/// The `target.xml` document served over `qXfer:features:read`.
pub const TARGET_XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE target SYSTEM "gdb-target.dtd">
<target version="1.0">
<architecture>v810</architecture>
<feature name="org.topemu.v810.core">
<reg name="r0" bitsize="32" type="int"/>
<reg name="r1" bitsize="32" type="int"/>
<reg name="r2" bitsize="32" type="data_ptr" generic="fp"/>
<reg name="r3" bitsize="32" type="data_ptr" generic="sp"/>
<reg name="r4" bitsize="32" type="data_ptr"/>
<reg name="r5" bitsize="32" type="data_ptr"/>
<reg name="r6" bitsize="32" type="int" generic="arg1"/>
<reg name="r7" bitsize="32" type="int" generic="arg2"/>
<reg name="r8" bitsize="32" type="int" generic="arg3"/>
<reg name="r9" bitsize="32" type="int" generic="arg4"/>
<reg name="r10" bitsize="32" type="int"/>
<reg name="r11" bitsize="32" type="int"/>
<reg name="r12" bitsize="32" type="int"/>
<reg name="r13" bitsize="32" type="int"/>
<reg name="r14" bitsize="32" type="int"/>
<reg name="r15" bitsize="32" type="int"/>
<reg name="r16" bitsize="32" type="int"/>
<reg name="r17" bitsize="32" type="int"/>
<reg name="r18" bitsize="32" type="int"/>
<reg name="r19" bitsize="32" type="int"/>
<reg name="r20" bitsize="32" type="int"/>
<reg name="r21" bitsize="32" type="int"/>
<reg name="r22" bitsize="32" type="int"/>
<reg name="r23" bitsize="32" type="int"/>
<reg name="r24" bitsize="32" type="int"/>
<reg name="r25" bitsize="32" type="int"/>
<reg name="r26" bitsize="32" type="int"/>
<reg name="r27" bitsize="32" type="int"/>
<reg name="r28" bitsize="32" type="int"/>
<reg name="r29" bitsize="32" type="int"/>
<reg name="r30" bitsize="32" type="int"/>
<reg name="r31" bitsize="32" type="code_ptr" generic="ra"/>
<reg name="eipc" bitsize="32" type="code_ptr"/>
<reg name="eipsw" bitsize="32" type="int"/>
<reg name="fepc" bitsize="32" type="code_ptr"/>
<reg name="fepsw" bitsize="32" type="int"/>
<reg name="ecr" bitsize="32" type="int"/>
<reg name="psw" bitsize="32" type="int" generic="flags"/>
<reg name="pir" bitsize="32" type="int"/>
<reg name="tkcw" bitsize="32" type="int"/>
<reg name="chcw" bitsize="32" type="int"/>
<reg name="adtre" bitsize="32" type="int"/>
<reg name="sr29" bitsize="32" type="int"/>
<reg name="sr30" bitsize="32" type="int"/>
<reg name="sr31" bitsize="32" type="int"/>
<reg name="pc" bitsize="32" type="code_ptr" generic="pc"/>
</feature>
</target>
"#;

/// The V810 wire architecture of the PC-FX CPU.
pub struct V810;

static V810_ARCH: V810 = V810;

impl GdbArch for V810 {
    fn master(&self) -> SourceId {
        PCFX_V810
    }

    fn memory_space(&self) -> AddressSpace {
        PCFX_MEMORY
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
        if value > u64::from(u32::MAX) || (register.number == PC_INDEX && value & 1 != 0) {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn register_pokes(&self, values: &[Option<u64>], current: &[Register]) -> Vec<RegisterPoke> {
        REGISTERS
            .iter()
            .zip(values)
            .filter_map(|(register, value)| {
                let value = (*value)?;
                // A client may echo zeros for a register the session does not
                // report. Any other value goes to the session, which refuses
                // the whole batch.
                let changed =
                    register_value(current, register.name).map_or(value != 0, |old| old != value);
                changed.then_some(RegisterPoke {
                    master: PCFX_V810,
                    name: register.name,
                    value,
                })
            })
            .collect()
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        // V810 LLDB has no trap opcode and sends kind 0. A kind of 2 is the
        // V810 halfword instruction size.
        if !matches!(kind, 0 | 2) || address & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: PCFX_V810,
            selector: RuleSelector::Instruction { pc: address },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        // A rule matches the start address of a bus access, so widen to the
        // containing word and select bytes by lane. A range that crosses a
        // word boundary cannot be expressed per byte and takes every lane.
        let (start, end) = (*addresses.start(), *addresses.end());
        let base = start & !3;
        let lanes = if end - base < 4 {
            (start - base..=end - base).fold(0, |mask, bit| mask | 1 << bit)
        } else {
            0
        };
        Ok(Rule {
            source: PCFX_V810,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(PCFX_MEMORY),
                addresses: u64::from(base)..=u64::from(end),
                kind,
                lanes,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

impl GdbTarget for PcfxSession {
    fn arch(&self) -> &'static dyn GdbArch {
        &V810_ARCH
    }

    fn permits_gdb(&self) -> bool {
        !self.integrity_mode()
    }

    fn cut(&self) -> Time {
        Self::cut(self)
    }
}
