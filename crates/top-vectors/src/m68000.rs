// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU32;

use top_m68000::{Config, Inputs, M68000, Registers, Scalars};
use top_time::{ClockDef, DomainId, Ratio};

use crate::{M68000Registers, Registers as VectorRegisters, RigInputs, Vector, VectorMaster};

impl VectorMaster for M68000 {
    fn from_vector(vector: &Vector) -> Result<(Self, Scalars), &'static str> {
        let VectorRegisters::M68000(initial) = &vector.initial else {
            return Err("expected an MC68000 vector");
        };
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU32::MIN,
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
        let cpu = M68000::from_registers(cfg, regs, 0);
        Ok((cpu, M68000::scalar_seed(regs, 0)))
    }

    fn vector_inputs(&self, inputs: &RigInputs) -> Inputs {
        Inputs {
            reset: inputs.reset,
            ipl: inputs.lines[1],
        }
    }

    fn registers(&self) -> VectorRegisters {
        let Registers {
            d,
            a,
            usp,
            ssp,
            sr,
            au,
            ird,
            irc,
        } = M68000::registers(self);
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
}
