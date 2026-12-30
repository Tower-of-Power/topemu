// SPDX-License-Identifier: MPL-2.0
//! The chip owns both `SRAMs`. The board owns external memory and the
//! counterpart of any already accepted transaction.
use crate::{
    Cpu,
    bus::{D_FILL, I_FILL},
    fpu::CONTROL,
};
use top_state::{MemBlock, StateError, Stateful};

impl Stateful for Cpu {
    type Scalars = Self;
    type Config = u16;
    const CHUNK: [u8; 4] = *b"R460";
    const VERSION: u16 = 1;
    fn config(&self) -> &u16 {
        &self.cp0.mode
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }
    fn validate(s: &Self, mode: &u16) -> Result<(), StateError> {
        if s.cp0.mode != *mode {
            return Err(StateError::Identity);
        }
        if s.regs.get(0) != 0
            || (s.regs.delay_slot && s.regs.nullify_next)
            || s.regs
                .reservation
                .is_some_and(|p| p >= 1 << 36 || p & 3 != 0)
            || s.fpu.control & !CONTROL != 0
            || !s.cp0.valid()
            || !s.tlb.valid()
            || !s.port.valid()
            || !s.timing.valid()
            || !s.icache.valid(&s.port, I_FILL)
            || !s.dcache.valid(&s.port, D_FILL)
            || (s.port.explicit_fill && (s.port.req.kind != I_FILL || s.instruction.is_none()))
            || ((s.regs.nullify_next || s.waiting) && s.instruction.is_some())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
