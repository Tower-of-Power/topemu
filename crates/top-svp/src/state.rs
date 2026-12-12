// SPDX-License-Identifier: MPL-2.0
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};

use crate::{Config, Svp};

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(crate) enum Phase {
    Reset,
    Boundary,
    Opcode,
    Extension,
    Speculate,
    ProgramData,
    Execute,
    Write,
    Delay,
}

pod_enum!(Phase: u8 {
    Reset = 0, Boundary = 1, Opcode = 2, Extension = 3, Speculate = 4,
    ProgramData = 5, Execute = 6, Write = 7, Delay = 8,
});

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pipeline {
    pub phase: Phase,
    pub left: u8,
    pub opcode: u16,
    pub operand: u16,
    pub program_address: u16,
}

impl Pipeline {
    pub const fn at(phase: Phase) -> Self {
        Self {
            phase,
            left: 1,
            opcode: 0,
            operand: 0,
            program_address: 0,
        }
    }
}

pod_struct!(Pipeline {
    1 => phase: Phase, 2 => left: u8 => 1..6, 3 => opcode: u16,
    4 => operand: u16, 5 => program_address: u16,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Descriptor {
    pub cursor: u32,
    pub mode: u16,
}

impl Descriptor {
    const ZERO: Self = Self { cursor: 0, mode: 0 };
}

pod_struct!(Descriptor { 1 => cursor: u32 => 0..0x20_0000, 2 => mode: u16 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PmcPhase {
    Address,
    Mode,
    Armed,
}

pod_enum!(PmcPhase: u8 { Address = 0, Mode = 1, Armed = 2 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Pmc {
    pub phase: PmcPhase,
    pub address: u16,
    pub mode: u16,
    pub displacement: i16,
}

pod_struct!(Pmc {
    1 => phase: PmcPhase, 2 => address: u16, 3 => mode: u16, 4 => displacement: i16,
});

/// Mutable scalar state, including partially executed instructions and PM accesses.
#[derive(Clone, Copy, Debug)]
pub struct Scalars {
    pub x: u16,
    pub y: u16,
    pub a: u32,
    pub st: u16,
    pub pc: u16,
    pub pointers: [u8; 8],
    pub stack: [u16; 6],
    pub depth: u8,
    pub(crate) next: u64,
    pub(crate) inputs: u8,
    pub(crate) pending: u8,
    pub(crate) pipe: Pipeline,
    pub(crate) reads: [Descriptor; 6],
    pub(crate) writes: [Descriptor; 6],
    pub(crate) pmc: Pmc,
    pub(crate) xst: u16,
    pub(crate) status: u16,
    pub(crate) halt_word: u16,
    pub(crate) halted: bool,
    pub(crate) dma_word: u16,
}

impl Scalars {
    #[must_use]
    pub const fn power(next: u64) -> Self {
        Self {
            x: 0,
            y: 0,
            a: 0,
            st: 0,
            pc: 0,
            pointers: [0; 8],
            stack: [0; 6],
            depth: 0,
            next,
            inputs: 0,
            pending: 0,
            pipe: Pipeline::at(Phase::Reset),
            reads: [Descriptor::ZERO; 6],
            writes: [Descriptor::ZERO; 6],
            pmc: Pmc {
                phase: PmcPhase::Address,
                address: 0,
                mode: 0,
                displacement: 0,
            },
            xst: 0,
            status: 0,
            halt_word: 0,
            halted: false,
            dma_word: 0,
        }
    }
}

pod_struct!(Scalars {
    1 => x: u16, 2 => y: u16, 3 => a: u32, 4 => st: u16, 5 => pc: u16,
    6 => pointers: [u8; 8], 7 => stack: [u16; 6], 8 => depth: u8 => 0..7,
    9 => next: u64, 10 => inputs: u8 => 0..4, 11 => pending: u8 => 0..8,
    12 => pipe: Pipeline, 13 => reads: [Descriptor; 6], 14 => writes: [Descriptor; 6],
    15 => pmc: Pmc, 16 => xst: u16, 17 => status: u16, 18 => halt_word: u16,
    19 => halted: bool, 20 => dma_word: u16,
});

impl Stateful for Svp<'_> {
    type Scalars = Scalars;
    type Config = Config;

    const CHUNK: [u8; 4] = *b"SVP ";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.s;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.s = *src;
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        if s.depth > 6
            || s.st & 0x0c00 != 0
            || s.inputs > 3
            || s.pending > 7
            || s.halted != config.halt.active(s.halt_word)
            || s.reads
                .iter()
                .chain(&s.writes)
                .any(|d| d.cursor > 0x1f_ffff || d.mode & 0x03ff != 0)
            || !super::dsp::valid_pipeline(s, config.cartridge_boot)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for block in [&self.data, &self.iram, &self.dram] {
            f(block);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for block in [&mut self.data, &mut self.iram, &mut self.dram] {
            f(block);
        }
    }
}
