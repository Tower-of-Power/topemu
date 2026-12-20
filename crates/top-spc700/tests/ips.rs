// SPDX-License-Identifier: MPL-2.0

use std::{hint::black_box, time::Instant};

use top_spc700::{DspPort, RamDisable, Smp};

struct SilentDsp;

impl DspPort for SilentDsp {
    fn read_register(&mut self, _: u8) -> u8 {
        0
    }

    fn write_register(&mut self, _: u8, _: u8) {}

    fn tick(&mut self, _: &mut [u8]) {}
}

#[test]
#[ignore = "host IPS measurement, run in release mode"]
fn spc700_ips() {
    const INSTRUCTIONS: u128 = 5_000_000;
    // The synthetic IPL supplies a reset vector into ARAM.
    let mut ipl = [0; 64];
    ipl[63] = 2;
    let mut smp = Smp::new(ipl, RamDisable::Ignored);
    let program = [
        0xe8, 0x37, // MOV A,#$37
        0xc4, 0x20, // MOV $20,A
        0x88, 0x43, // ADC A,#$43
        0xab, 0x20, // INC $20
        0x3a, 0x22, // INCW $22
        0x2f, 0xf4, // BRA back to MOV
    ];
    smp.aram_mut()[0x200..0x200 + program.len()].copy_from_slice(&program);
    let mut dsp = SilentDsp;
    let mut cycles = 0_u128;
    let start = Instant::now();
    for _ in 0..INSTRUCTIONS {
        loop {
            assert!(smp.step_cycle(&mut dsp).is_some());
            cycles += 1;
            if smp.cpu().instruction_boundary() {
                break;
            }
        }
    }
    let nanos = start.elapsed().as_nanos().max(1);
    black_box(&smp);
    assert_eq!(cycles, INSTRUCTIONS / 6 * 22 + 6);
    let ips = INSTRUCTIONS * 1_000_000_000 / nanos;
    println!("{ips} SPC700 instructions/s ({INSTRUCTIONS} instructions, {cycles} bus cycles)");
}
