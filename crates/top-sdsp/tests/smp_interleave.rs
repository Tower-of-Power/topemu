// SPDX-License-Identifier: MPL-2.0

use top_sdsp::{Dsp, SampleStems};
use top_spc700::{Cycle, DspPort, RamDisable, Smp};

struct Port(Dsp);

impl DspPort for Port {
    fn read_register(&mut self, address: u8) -> u8 {
        self.0.read_register(address)
    }

    fn write_register(&mut self, address: u8, value: u8) {
        self.0.write_register(address, value);
    }

    fn tick(&mut self, aram: &mut [u8]) {
        self.0.tick(aram);
    }
}

fn smp_with_program(program: &[u8]) -> Smp {
    // Synthetic reset vector to the test program in physical ARAM.
    let mut vector = [0; 64];
    vector[63] = 2;
    let mut smp = Smp::new(vector, RamDisable::Ignored);
    smp.aram_mut()[0x200..0x200 + program.len()].copy_from_slice(program);
    smp
}

fn write_program(address: u16, value: u8) -> Smp {
    let [low, high] = address.to_le_bytes();
    // MOV A,#value (2 cycles), MOV !address,A (5 cycles), STOP.
    smp_with_program(&[0xe8, value, 0xc5, low, high, 0xff])
}

fn advance_dsp(smp: &mut Smp, port: &mut Port, steps: usize) {
    for _ in 0..steps {
        port.0.tick(smp.aram_mut());
        let _ = port.0.take_sample();
    }
}

fn write_on_step(smp: &mut Smp, port: &mut Port, step: usize, address: u16, value: u8) {
    advance_dsp(smp, port, step - 6);
    for _ in 0..6 {
        let _ = smp.step_cycle(port);
    }
    assert_eq!(usize::from(port.0.step()), step % 32);
    assert_eq!(smp.step_cycle(port), Some(Cycle::Write(address, value)));
}

fn brr_race(address: u16, write_step: usize) -> i16 {
    let mut smp = write_program(address, 0x70);
    let mut port = Port(Dsp::new());
    let ram = smp.aram_mut();
    ram[0x2000..0x2004].copy_from_slice(&[0, 0x40, 0, 0x40]);
    ram[0x4000] = 0xc0; // Filter 0, shift 12.
    for (register, value) in [
        (0x00, 0x40),
        (0x07, 0x7f),
        (0x0c, 0x40),
        (0x4c, 1),
        (0x5d, 0x20),
        (0x6c, 0x20),
    ] {
        port.0.write_register(register, value);
    }

    // Startup's first group of four BRR samples is decoded in frame 3.
    write_on_step(&mut smp, &mut port, 3 * 32 + write_step, address, 0x70);
    let mut output = 0;
    for _ in 3 * 32 + write_step + 1..=8 * 32 + 27 {
        let _ = smp.step_cycle(&mut port);
        if let Some(frame) = port.0.take_sample() {
            output = frame.output[0];
        }
    }
    output
}

#[test]
fn smp_write_racing_echo_and_brr() {
    // The sample consumes the new value only if the write precedes its
    // fetch step. The S-SMP write tied to T25 or T31 follows that fetch.
    for (address, fetch, expected) in [(0x4001, 25, 1284), (0x4002, 31, 1298)] {
        assert_eq!(brr_race(address, fetch - 1), expected);
        assert_eq!(brr_race(address, fetch), 0);
        assert_eq!(brr_race(address, fetch + 1), 0);
    }

    for (channel, read, store) in [(0, 22, 29), (1, 23, 30)] {
        let address = 0x6000 + channel * 2;
        for (phase, disable, expected_input, expected_aram) in [
            (read - 1, false, 16, 0),
            (read, false, 0, 0),
            (store - 1, false, 0, 0),
            (store - 1, true, 0, 0x22),
            (store, false, 0, 0x22),
            (31, false, 0, 0x22),
        ] {
            let mut smp = write_program(address, 0x22);
            let mut port = Port(Dsp::new());
            port.0.write_register(0x6c, if disable { 0x20 } else { 0 });
            port.0.write_register(0x6d, 0x60);
            port.0.write_register(0x7f, 64);
            write_on_step(&mut smp, &mut port, 32 + phase, address, 0x22);
            let mut frame = port.0.take_sample();
            for _ in phase + 1..32 {
                let _ = smp.step_cycle(&mut port);
                frame = port.0.take_sample().or(frame);
            }
            assert_eq!(frame.unwrap().echo[usize::from(channel)], expected_input);
            assert_eq!(smp.aram()[usize::from(address)], expected_aram);
        }
    }
}

#[test]
fn f2_f3_mirror_and_tied_echo_latch() {
    // MOV A,#imm / MOV $dp,A pairs; MOV A,$F3; STOP.
    let mut smp = smp_with_program(&[
        0xe8, 0x6c, 0xc4, 0xf2, 0xe8, 0x20, 0xc4, 0xf3, 0xe8, 0xec, 0xc4, 0xf2, 0xe8, 0x00, 0xc4,
        0xf3, 0xe4, 0xf3, 0xff,
    ]);
    let mut port = Port(Dsp::new());
    port.0.write_register(0x6c, 0);
    port.0.write_register(0x6d, 0x60);
    advance_dsp(&mut smp, &mut port, 32 + 17);
    smp.aram_mut()[0x6000..0x6004].fill(0x7e);

    for _ in 0..5 {
        let _ = smp.step_cycle(&mut port);
    }
    assert_eq!(smp.step_cycle(&mut port), Some(Cycle::Write(0xf2, 0x6c)));
    let mut restored_smp = smp.clone();
    let mut restored_port = Port(port.0.clone());
    for cycle in 6..=26 {
        let effect = smp.step_cycle(&mut port);
        assert_eq!(effect, restored_smp.step_cycle(&mut restored_port));
        match cycle {
            11 => assert_eq!(effect, Some(Cycle::Write(0xf3, 0x20))),
            23 => assert_eq!(effect, Some(Cycle::Write(0xf3, 0))),
            26 => assert_eq!(effect, Some(Cycle::Read(0xf3, 0x20))),
            _ => {}
        }
    }
    assert_eq!(smp.aram()[0xf3], 0);
    assert_eq!(&smp.aram()[0x6000..0x6004], &[0, 0, 0x7e, 0x7e]);
    assert_eq!(smp, restored_smp);
    assert_eq!(port.0, restored_port.0);
}

fn ensemble() -> (Smp, Port) {
    // NOP; BRA back to NOP.
    let mut smp = smp_with_program(&[0, 0x2f, 0xfd]);
    let mut port = Port(Dsp::new());
    for voice in 0..8_u8 {
        let base = voice << 4;
        for (register, value) in [
            (0, 0x50 + voice),
            (1, 0xd0 - voice),
            (2, voice * 29),
            (3, 0x11),
            (4, voice),
            (5, if voice & 1 == 0 { 0x8f } else { 0 }),
            (6, 0xe0),
            (7, 0x70),
            (15, 0x0a + voice),
        ] {
            port.0.write_register(base + register, value);
        }
        let block = 0x4000 + u16::from(voice) * 16;
        let [lo, hi] = block.to_le_bytes();
        let entry = 0x2000 + usize::from(voice) * 4;
        let ram = smp.aram_mut();
        ram[entry..entry + 4].copy_from_slice(&[lo, hi, lo, hi]);
        let start = usize::from(block);
        let header = 0xa3 | ((voice & 3) << 2);
        ram[start..start + 9]
            .copy_from_slice(&[header, 0x63, 0x25, 0xac, 0xbd, 0x94, 0x01, 0x4e, 0x37]);
    }
    for (address, value) in [
        (0x0c, 0x70),
        (0x1c, 0x70),
        (0x2c, 0x60),
        (0x3c, 0x50),
        (0x4c, 0xff),
        (0x0d, 0x50),
        (0x2d, 0xfe),
        (0x3d, 0x88),
        (0x4d, 0x55),
        (0x5d, 0x20),
        (0x6c, 0x1f),
        (0x6d, 0x80),
        (0x7d, 0), // Exercise the feedback loop within this short run.
    ] {
        port.0.write_register(address, value);
    }
    smp.aram_mut()[0x8000..0x8004].copy_from_slice(&[0x00, 0x10, 0x00, 0xf0]);
    (smp, port)
}

fn run(smp: &mut Smp, port: &mut Port, steps: usize) -> Vec<SampleStems> {
    let mut frames = Vec::new();
    for _ in 0..steps {
        let _ = smp.step_cycle(port);
        frames.extend(port.0.take_sample());
    }
    frames
}

fn voice_digests(frames: &[SampleStems]) -> [u64; 8] {
    let mut hashes = [0xcbf2_9ce4_8422_2325_u64; 8];
    for frame in frames {
        for (hash, stem) in hashes.iter_mut().zip(frame.voices) {
            for byte in stem.into_iter().flat_map(i32::to_le_bytes) {
                *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    hashes
}

#[test]
fn restore_every_phase_and_slot_with_active_voices() {
    const WARM_UP: usize = 32 * 14;
    const STEPS: usize = 32 * 42;
    let (mut baseline_smp, mut baseline_port) = ensemble();
    let baseline = run(&mut baseline_smp, &mut baseline_port, STEPS);
    assert_eq!(baseline.len(), 42);
    for voice in 0..8 {
        assert!(baseline.iter().any(|frame| frame.voices[voice] != [0; 2]));
    }
    assert!(baseline.iter().any(|frame| frame.echo != [0; 2]));
    let baseline_digest = voice_digests(&baseline);

    for phase in 0..32 {
        for second_slot in [false, true] {
            let (mut original_smp, mut original_port) = ensemble();
            let cut = WARM_UP + phase;
            let mut frames = run(&mut original_smp, &mut original_port, cut);
            if second_slot {
                original_port.0.tick_slot(original_smp.aram_mut());
            }
            let mut restored_smp = original_smp.clone();
            let mut restored_port = Port(original_port.0.clone());
            frames.extend(run(&mut restored_smp, &mut restored_port, STEPS - cut));

            assert_eq!(frames, baseline, "phase {phase}, second slot {second_slot}");
            assert_eq!(voice_digests(&frames), baseline_digest);
            assert_eq!(restored_smp, baseline_smp); // Includes the shared ARAM.
            for address in 0..=0x7f {
                assert_eq!(
                    restored_port.0.read_register(address),
                    baseline_port.0.read_register(address)
                );
            }
            assert_eq!(restored_port.0, baseline_port.0);
        }
    }
}
