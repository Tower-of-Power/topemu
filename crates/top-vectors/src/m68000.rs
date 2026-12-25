// SPDX-License-Identifier: MPL-2.0

use top_m68000::{
    Config, Cpu, Inputs, M68000, Profile, Registers, Scalars, Scc68070, Scc68070Scalars,
};
use top_time::{ClockDef, DomainId, Ratio};

use crate::{
    M68000Registers, Registers as VectorRegisters, RigInputs, RowKind, Trace, TransactionRow,
    Vector, VectorMaster,
};

impl VectorMaster for M68000 {
    fn from_vector(vector: &Vector) -> Result<(Self, Scalars), &'static str> {
        load(vector)
    }
    fn vector_inputs(&self, inputs: &RigInputs) -> Inputs {
        lines(inputs)
    }
    fn registers(&self) -> VectorRegisters {
        registers(self)
    }
}

/// The MC68000's vectors also run on the SCC68070 profile, for their results.
/// Leave out those of [`differs_on_scc68070`]. A CD-i board has 24 address bits.
impl VectorMaster for Cpu<Scc68070> {
    const RESULTS_ONLY: bool = true;
    const ADDRESS_MASK: u32 = 0x00ff_ffff;

    fn from_vector(vector: &Vector) -> Result<(Self, Scc68070Scalars), &'static str> {
        load(vector).map(|(cpu, seed)| (cpu, seed.into()))
    }
    fn vector_inputs(&self, inputs: &RigInputs) -> Inputs {
        lines(inputs)
    }
    fn registers(&self) -> VectorRegisters {
        registers(self)
    }
}

/// Whether an MC68000 vector ends in another state on the SCC68070: `RTE`, and
/// everything that enters an exception, because the frames differ. An entry is a
/// longword read from the vector table followed by a fetch at its value.
#[must_use]
pub fn differs_on_scc68070(vector: &Vector) -> bool {
    const RTE: u16 = 0x4e73;
    let (VectorRegisters::M68000(initial), Trace::M68000(rows)) = (&vector.initial, &vector.trace)
    else {
        return false;
    };
    let entry = |rows: &[TransactionRow]| {
        let [high, low, fetch] = rows else {
            return false;
        };
        rows.iter().all(|row| row.kind == RowKind::Read)
            && (high.signals.function_code, high.addr % 4) == (5, 0)
            && high.addr < 0x400
            && (low.signals.function_code, low.addr) == (5, high.addr + 2)
            && fetch.signals.function_code == 6
            && fetch.addr == (high.data << 16 | low.data) & 0x00ff_fffe
    };
    initial.ird == RTE || rows.windows(3).any(entry)
}

fn load<P: Profile>(vector: &Vector) -> Result<(Cpu<P>, Scalars), &'static str> {
    let VectorRegisters::M68000(initial) = &vector.initial else {
        return Err("expected an MC68000 vector");
    };
    let cfg = Config {
        master: 0,
        clock: ClockDef {
            domain: DomainId::Md,
            period: core::num::NonZeroU64::MIN,
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    };
    let regs = Registers {
        d: initial.d,
        a: initial.a,
        usp: initial.usp,
        ssp: initial.ssp,
        sr: initial.sr,
        au: initial.au,
        ird: initial.ird,
        irc: initial.irc,
    };
    let cpu = Cpu::from_registers(cfg, regs, 0);
    Ok((cpu, Cpu::<P>::scalar_seed(regs, 0)))
}

fn lines(inputs: &RigInputs) -> Inputs {
    Inputs {
        reset: inputs.reset,
        ipl: inputs.lines[1],
    }
}

fn registers<P: Profile>(cpu: &Cpu<P>) -> VectorRegisters {
    let Registers {
        d,
        a,
        usp,
        ssp,
        sr,
        au,
        ird,
        irc,
    } = cpu.registers();
    VectorRegisters::M68000(M68000Registers {
        d,
        a,
        usp,
        ssp,
        sr,
        au,
        ird,
        irc,
    })
}
