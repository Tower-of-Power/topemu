// SPDX-License-Identifier: MPL-2.0

use top_m68000::{
    Config, Cpu, Inputs, M68000, Profile, Registers, Scalars, Scc68070, Scc68070Scalars,
};
use top_time::{ClockDef, DomainId, Ratio};

use crate::{M68000Registers, Registers as VectorRegisters, RigInputs, Vector, VectorMaster};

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

/// The MC68000's vectors also run on the SCC68070 profile.
impl VectorMaster for Cpu<Scc68070> {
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
