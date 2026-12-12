// SPDX-License-Identifier: MPL-2.0
use std::{hint::black_box, time::Instant};

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt, Size,
};
use top_m68000::{Inputs, M68000};
use top_vectors::{Vector, VectorMaster};

pub(super) struct BenchBus {
    memory: Box<[u8]>,
    until: u64,
    elapsed_ns: u128,
    instructions: u128,
}

impl BenchBus {
    pub(super) fn new() -> Self {
        Self {
            memory: vec![0; 1 << 24].into_boxed_slice(),
            until: 0,
            elapsed_ns: 0,
            instructions: 0,
        }
    }

    pub(super) fn measure(&mut self, vector: &Vector) {
        let Ok((mut cpu, _)) = M68000::from_vector(vector) else {
            return;
        };
        self.until = vector.clocks;
        for (&addr, &byte) in &vector.ram {
            self.memory[addr as usize] = byte;
        }
        let limit = Limit {
            until: self.until,
            steps: u32::MAX,
        };
        let inputs = Inputs::default();
        let start = Instant::now();
        black_box(cpu.run(self, &inputs, limit));
        self.elapsed_ns += start.elapsed().as_nanos();
        black_box(cpu.registers());
        black_box(&self.memory);
        self.instructions += 1;
    }

    pub(super) fn report(&self) {
        if self.instructions != 0 {
            println!(
                "Observed host ns per instruction (flat bus, no hooks, {} passing non-fault vectors): {}",
                self.instructions,
                self.elapsed_ns / self.instructions
            );
        }
    }
}

impl Bus for BenchBus {
    /// Pinned public vectors use four clocks per transfer and have no waits.
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let end = req.request.edge + u64::from(req.extra_clocks);
            return Access::Done(Cycle {
                grant: req.request.edge,
                effect: end,
                end,
                data: req.data,
                status: CycleStatus::Ok,
                sample: SampleAt::None,
            });
        }
        let addr = req.addr as usize;
        let end = req.request.edge + 4;
        let [_, _, upper, lower] = req.data.to_be_bytes();
        let next = (addr + 1) & 0xff_ffff;
        let data = if req.kind.is_write() {
            if req.size == Size::Byte {
                self.memory[addr] = lower;
            } else {
                self.memory[addr] = upper;
                self.memory[next] = lower;
            }
            req.data
        } else if req.size == Size::Byte {
            u32::from(self.memory[addr])
        } else {
            u32::from(u16::from_be_bytes([self.memory[addr], self.memory[next]]))
        };
        Access::Done(Cycle {
            grant: req.request.edge,
            sample: SampleAt::None,
            effect: end - 1,
            end,
            data,
            status: CycleStatus::Ok,
        })
    }

    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        Finish::Pending
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        at
    }

    fn granted(&self, _master: u8, _seq: u32) -> bool {
        false
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}
