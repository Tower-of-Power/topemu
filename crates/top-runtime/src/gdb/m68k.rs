// SPDX-License-Identifier: MPL-2.0
//! The 68000 target description and register encoding for the GDB stub.
//!
//! The stub exposes eighteen 32-bit registers in GDB order: `d0`..`d7`,
//! `a0`..`a5`, `fp` (alias of `A6`), `sp` (alias of the architectural
//! `A7`), `ps` (the status register, zero-extended) and `pc` (the 24-bit
//! program counter, zero-extended). At cut 0 — before the first
//! instruction boundary — the session reports no program counter at all;
//! the stub then encodes `pc` as `xxxxxxxx`, the standard RSP encoding for
//! an unavailable register, instead of fabricating a value.

use std::{io, net::SocketAddr, ops::RangeInclusive};

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Register, RegisterPoke, Rule,
    RuleAction, RuleSelector, SourceId,
};
use top_session::{DebugSession, M68K, M68K_SPACE};

use super::{
    GdbServer,
    target::{self, ByteOrder, GdbArch, GdbRegister, register_value},
};

pub use super::target::{memory_map_read, memory_map_xml};

/// The 68000 wire architecture bound to one probe CPU and address space.
pub struct M68k {
    master: SourceId,
    space: AddressSpace,
}

impl M68k {
    /// Bind the 68000 codec to this CPU's register and memory context.
    #[must_use]
    pub const fn new(master: SourceId, space: AddressSpace) -> Self {
        Self { master, space }
    }
}

/// The context shared by the existing Mega Drive and Neo Geo GDB targets.
pub const DEFAULT_M68K: M68k = M68k::new(M68K, M68K_SPACE);

/// The number of registers in the 68000 GDB register list.
pub const REGISTER_COUNT: usize = 18;

/// GDB register index for the active stack pointer (`sp` / `A7`).
pub const SP_INDEX: usize = 15;
/// GDB register index for the status register (`ps` / `SR`).
pub const SR_INDEX: usize = 16;
/// GDB register index for the program counter (`pc` / `PC`).
pub const PC_INDEX: usize = 17;

const ADDRESS_MAX: u32 = 0x00ff_ffff;

const fn register(number: usize, name: &'static str) -> GdbRegister {
    GdbRegister {
        number,
        name,
        width: 4,
    }
}

const REGISTERS: [GdbRegister; REGISTER_COUNT] = [
    register(0, "D0"),
    register(1, "D1"),
    register(2, "D2"),
    register(3, "D3"),
    register(4, "D4"),
    register(5, "D5"),
    register(6, "D6"),
    register(7, "D7"),
    register(8, "A0"),
    register(9, "A1"),
    register(10, "A2"),
    register(11, "A3"),
    register(12, "A4"),
    register(13, "A5"),
    register(14, "A6"),
    register(SP_INDEX, "A7"),
    register(SR_INDEX, "SR"),
    register(PC_INDEX, "PC"),
];

/// Look up the [`top_host_api::Probe`] register name for a GDB register index.
#[must_use]
pub fn register_name(index: usize) -> Option<&'static str> {
    REGISTERS.get(index).map(|reg| reg.name)
}

/// The `target.xml` document served over `qXfer:features:read`.
pub const TARGET_XML: &str = concat!(
    "<?xml version=\"1.0\"?>\n",
    "<!DOCTYPE target SYSTEM \"gdb-target.dtd\">\n",
    "<target version=\"1.0\">\n",
    "<architecture>m68k</architecture>\n",
    "<feature name=\"org.gnu.gdb.m68k.core\">\n",
    "<reg name=\"d0\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d1\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d2\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d3\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d4\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d5\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d6\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d7\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"a0\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a1\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a2\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a3\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a4\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a5\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"fp\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"sp\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"ps\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"pc\" bitsize=\"32\" type=\"code_ptr\"/>\n",
    "</feature>\n",
    "</target>\n",
);

impl GdbArch for M68k {
    fn master(&self) -> SourceId {
        self.master
    }

    fn memory_space(&self) -> AddressSpace {
        self.space
    }

    fn max_address(&self) -> u32 {
        ADDRESS_MAX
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

    fn decode_single_register(&self, register: GdbRegister, hex: &str) -> Option<u64> {
        // The original stub also accepted short hexadecimal values in P.
        if hex.len() < register.width * 2 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return u64::from_str_radix(hex, 16).ok();
        }
        self.byte_order().decode(hex, register.width)
    }

    fn validate_register_write(&self, register: GdbRegister, value: u64) -> Result<(), DebugError> {
        match register.number {
            SR_INDEX if value > 0xffff => Err(DebugError::InvalidTarget),
            PC_INDEX if value > u64::from(ADDRESS_MAX) || value & 1 != 0 => {
                Err(DebugError::InvalidTarget)
            }
            _ => Ok(()),
        }
    }

    fn register_pokes(&self, values: &[Option<u64>], current: &[Register]) -> Vec<RegisterPoke> {
        let sr_swapped = match (
            values.get(SR_INDEX).copied().flatten(),
            register_value(current, "SR"),
        ) {
            (Some(new_sr), Some(old_sr)) => (new_sr ^ old_sr) & 0x2000 != 0,
            _ => false,
        };
        // A0-mut §4.1 order. When SR.S flips it swaps the active stack pointer,
        // so write A7 after SR even if the requested A7 matched the old value.
        (0..SP_INDEX)
            .chain([SR_INDEX, SP_INDEX, PC_INDEX])
            .filter_map(|index| {
                let value = values.get(index).copied().flatten()?;
                let name = REGISTERS.get(index)?.name;
                let force = index == SP_INDEX && sr_swapped;
                (force || register_value(current, name) != Some(value)).then_some(RegisterPoke {
                    master: self.master,
                    name,
                    value,
                })
            })
            .collect()
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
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
                lanes: 3,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

/// Encode every register for the `g` packet, using `xxxxxxxx` when unavailable.
#[must_use]
pub fn format_registers(registers: &[Register]) -> String {
    target::format_registers(&DEFAULT_M68K, registers)
}

/// Encode one register for the `p` packet, or `xxxxxxxx` when unavailable.
/// Returns `None` for an out-of-range index.
#[must_use]
pub fn format_register(registers: &[Register], index: usize) -> Option<String> {
    Some(target::format_register(
        *REGISTERS.get(index)?,
        ByteOrder::Big,
        registers,
    ))
}

/// Serve an RSP feature read for the 68000 `target.xml` document.
#[must_use]
pub fn features_read(packet: &str) -> String {
    target::features_read(&DEFAULT_M68K, packet)
}

impl GdbServer {
    /// Bind `addr`, wrap `system` in a [`DebugSession`] and serve one
    /// client session.
    ///
    /// # Errors
    /// Propagates bind, accept and stream errors. See [`GdbServer::bind`].
    pub fn serve_md(addr: SocketAddr, system: top_core::System<top_core::Md>) -> io::Result<()> {
        let server = Self::bind(addr)?;
        let mut session = DebugSession::new(system);
        server.serve(&mut session)
    }
}
