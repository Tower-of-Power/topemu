// SPDX-License-Identifier: MPL-2.0
//! CPU-only throughput with a flat, zero-wait synthetic instruction loop.

use std::time::Instant;

use top_arm::gba::{GbaConfig, GbaCpu, GbaInputs};
use top_bus::{Access, Bus, Cycle, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt};
use top_time::DomainId;

#[derive(Default)]
struct LoopBus {
    retired: u32,
}

impl Bus for LoopBus {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let data = match req.addr {
            0 => 0xe280_0001, // ADD r0,r0,#1
            4 => 0xe021_1000, // EOR r1,r1,r0
            8 => 0xeaff_fffc, // B 0
            _ => 0xe1a0_0000, // Discarded fetches
        };
        let edge = req.request.edge;
        Access::Done(Cycle {
            grant: edge,
            sample: SampleAt::None,
            effect: edge,
            end: edge + 1,
            data,
            status: CycleStatus::Ok,
        })
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        unreachable!("inline benchmark bus")
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, clocks: u16) -> u32 {
        u32::from(clocks)
    }
    fn instruction_retired(&mut self, _: u64) {
        self.retired += 1;
    }
}

fn main() {
    let mut cpu = GbaCpu::new(
        GbaConfig {
            master: 0,
            domain: DomainId::Gb,
        },
        0,
    );
    let mut bus = LoopBus::default();
    let start = Instant::now();
    cpu.run(
        &mut bus,
        &GbaInputs::default(),
        Limit {
            until: 10_000_002,
            steps: u32::MAX,
        },
    );
    let elapsed = start.elapsed().as_secs_f64();
    assert_eq!(bus.retired, 6_000_000);
    assert_eq!(cpu.snapshot().architecture.r[0], 2_000_000);
    println!(
        "GBA ARM7TDMI: {:.0} instructions/second",
        f64::from(bus.retired) / elapsed
    );
}
