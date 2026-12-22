// SPDX-License-Identifier: MPL-2.0
//! V810 operands for the shared debugger expression grammar.

use top_core::pcfx::PcfxProbeContext;

/// Operands sampled at one V810 probe event, or at an idle debugger cut.
pub struct PcfxExpressionContext<'a> {
    pub cpu: PcfxProbeContext<'a>,
    pub tick: u64,
    pub address: Option<u32>,
    pub status: Option<u32>,
    pub lanes: Option<u8>,
}

impl PcfxExpressionContext<'_> {
    pub(super) fn field(&self, key: super::context::Field) -> Option<i64> {
        use super::context::Field;
        match key {
            Field::Pc => Some(i64::from(self.cpu.pc)),
            Field::Tick => Some(i64::from_ne_bytes(self.tick.to_ne_bytes())),
            Field::Address => self.address.map(i64::from),
            Field::Value => self.cpu.value.map(i64::from),
            Field::Status => self.status.map(i64::from),
            Field::Lanes => self.lanes.map(i64::from),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Pc,
    General(u8),
    System(u8),
    Flag(u32),
}

pub(super) fn register(name: &str) -> Option<Operand> {
    let name = name.strip_prefix("v810.")?;
    if name.eq_ignore_ascii_case("pc") {
        return Some(Operand::Pc);
    }
    if let Some(id) = crate::v810::general_register(name) {
        return Some(Operand::General(id));
    }
    if let Some(id) = crate::v810::system_register(name) {
        return Some(Operand::System(id));
    }
    crate::v810::FLAGS.iter().find_map(|&(flag, mask)| {
        flag.eq_ignore_ascii_case(name)
            .then_some(Operand::Flag(mask))
    })
}

impl Operand {
    pub(super) fn read(self, ctx: &PcfxExpressionContext<'_>) -> i64 {
        let value = match self {
            Self::Pc => ctx.cpu.pc,
            Self::General(id) => ctx.cpu.registers[usize::from(id)],
            Self::System(id) => (ctx.cpu.system_register)(id),
            Self::Flag(mask) => {
                u32::from((ctx.cpu.system_register)(crate::v810::PSW_REGISTER) & mask != 0)
            }
        };
        i64::from(value)
    }
}
