// SPDX-License-Identifier: MPL-2.0

use super::{DspPort, PRESCALER_HALF_PERIOD, RamDisable, Smp};
use crate::{Access, Cpu, Cycle, Halt, Registers, cpu::P};

#[derive(Default)]
struct Dsp {
    reads: Option<u8>,
    writes: Option<(u8, u8)>,
    ticks: u32,
    last_under_ipl: u8,
}

impl DspPort for Dsp {
    fn read_register(&mut self, address: u8) -> u8 {
        self.reads = Some(address);
        0xa5
    }

    fn write_register(&mut self, address: u8, value: u8) {
        self.writes = Some((address, value));
    }

    fn tick(&mut self, aram: &mut [u8]) {
        self.ticks += 1;
        self.last_under_ipl = aram[0xffc0];
    }
}

fn smp_with_program(program: &[u8]) -> Smp {
    let mut ipl = [0; 64];
    ipl[63] = 2;
    let mut smp = Smp::new(ipl, RamDisable::Ignored);
    smp.aram_mut()[0x200..0x200 + program.len()].copy_from_slice(program);
    smp
}

fn step_instruction(smp: &mut Smp, dsp: &mut Dsp) -> Cycle {
    loop {
        let cycle = smp.step_cycle(dsp).expect("pending CPU cycle");
        if smp.cpu().instruction_boundary() {
            return cycle;
        }
    }
}

#[test]
fn timer_dividers_cover_all_targets_and_output_wrap() {
    for half_period in PRESCALER_HALF_PERIOD {
        for target in 0..=u8::MAX {
            let divider = if target == 0 { 256 } else { u16::from(target) };
            let mut timer = super::Timer {
                target,
                enabled: true,
                output: 15,
                ..super::Timer::default()
            };
            for _ in 1..u16::from(half_period) * divider {
                timer.clock(2, half_period, true);
            }
            assert_eq!(
                timer.output, 15,
                "target {target}, half period {half_period}"
            );
            timer.clock(2, half_period, true);
            assert_eq!((timer.divider, timer.output), (0, 0));
        }
    }
}

#[test]
fn timer_enable_only_resets_on_rising_edge() {
    let mut smp = smp_with_program(&[0x00]);
    let mut dsp = Dsp::default();
    for address in 0xfd..=0xff {
        assert_eq!(smp.read(address, &mut dsp), 15);
        assert_eq!(smp.read(address, &mut dsp), 0);
    }
    for timer in &mut smp.state.timers {
        timer.phase = 4;
        timer.stage1 = true;
        timer.divider = 7;
        timer.output = 4;
    }
    smp.write(0xf1, 0x87, &mut dsp);
    for timer in &mut smp.state.timers {
        assert_eq!(
            (timer.divider, timer.output, timer.phase, timer.stage1),
            (0, 0, 4, true)
        );
        timer.divider = 7;
        timer.output = 4;
    }
    smp.write(0xf1, 0x87, &mut dsp);
    smp.write(0xf1, 0x80, &mut dsp);
    for timer in smp.state.timers {
        assert_eq!(
            (timer.divider, timer.output, timer.phase, timer.stage1),
            (7, 4, 4, true)
        );
    }
    smp.write(0xf1, 0x87, &mut dsp);
    assert!(
        smp.state
            .timers
            .iter()
            .all(|timer| timer.divider == 0 && timer.output == 0)
    );
    smp.reset();
    for address in 0xfd..=0xff {
        assert_eq!(smp.read(address, &mut dsp), 0);
    }
}

#[test]
fn timer_read_clear_before_at_and_after_edge() {
    for (phase, expected) in [(8, 0), (10, 1), (12, 1)] {
        let mut smp = smp_with_program(&[0xe4, 0xff, 0]);
        let mut dsp = Dsp::default();
        smp.write(0xf1, 4, &mut dsp);
        smp.write(0xfc, 1, &mut dsp);
        smp.state.timers[2].phase = phase;
        smp.state.timers[2].stage1 = true;
        assert_eq!(
            step_instruction(&mut smp, &mut dsp),
            Cycle::Read(0xff, expected)
        );
        assert_eq!(smp.state.timers[2].output, 0);
        assert!(smp.step_cycle(&mut dsp).is_some());
        assert_eq!(smp.state.timers[2].output, u8::from(phase == 8));
    }
}

#[test]
fn timer_dummy_read_occurs_only_for_ordinary_store() {
    for (program, expected_output) in [
        (&[0xc4, 0xff][..], 0),    // MOV $FF,A
        (&[0xcd, 0xff, 0xaf], 15), // MOV X,#$FF; MOV (X)+,A
        (&[0xfa, 0x00, 0xff], 15), // MOV $FF,$00
    ] {
        let mut smp = smp_with_program(program);
        let mut dsp = Dsp::default();
        if program[0] == 0xcd {
            step_instruction(&mut smp, &mut dsp);
        }
        assert_eq!(step_instruction(&mut smp, &mut dsp), Cycle::Write(0xff, 0));
        assert_eq!(smp.state.timers[2].output, expected_output);
    }
}

#[test]
fn test_timer_gate_and_live_target_wrap() {
    for disable in [3, 0x0b] {
        let mut smp = smp_with_program(&[0]);
        let mut dsp = Dsp::default();
        smp.write(0xf1, 4, &mut dsp);
        smp.write(0xfc, 1, &mut dsp);
        smp.write(0xf0, disable, &mut dsp);
        assert_eq!(smp.state.timers[2].output, 0);
        smp.write(0xf0, 0x0a, &mut dsp);
        smp.state.timers[2].stage1 = true;
        smp.state.cpu = Cpu::new(Registers {
            psw: P,
            ..Registers::default()
        });
        smp.write(0xf0, disable, &mut dsp);
        assert_eq!(
            (smp.state.test, smp.aram()[0xf0], smp.state.timers[2].output),
            (0x0a, disable, 0)
        );
        smp.state.cpu = Cpu::new(Registers::default());
        smp.write(0xf0, disable, &mut dsp);
        assert_eq!(smp.state.timers[2].output, 1);
    }

    let mut smp = smp_with_program(&[0]);
    let mut dsp = Dsp::default();
    smp.write(0xf1, 4, &mut dsp);
    smp.state.timers[2].divider = 5;
    smp.write(0xfc, 2, &mut dsp);
    for _ in 1..(256 - 5 + 2) {
        smp.state.timers[2].falling_edge();
    }
    assert_eq!(
        (smp.state.timers[2].divider, smp.state.timers[2].output),
        (1, 0)
    );
    smp.state.timers[2].falling_edge();
    assert_eq!(
        (smp.state.timers[2].divider, smp.state.timers[2].output),
        (0, 1)
    );
}

#[test]
fn bidirectional_ports_clear_by_pair_and_delay_late_writes() {
    let mut smp = smp_with_program(&[0xe4, 0xf4, 0xe4, 0xf4]);
    let mut dsp = Dsp::default();
    for value in 0_u8..4 {
        let port = u16::from(value);
        smp.cpu_port_write(0x217c + port, 0x80 + value, 1);
        smp.write(0xf4 + port, 0x20 + value, &mut dsp);
        assert_eq!(smp.read(0xf4 + port, &mut dsp), 0x80 + value);
        assert_eq!(smp.cpu_port_read(0x2140 + port), 0x20 + value);
    }
    assert!(smp.step_cycle(&mut dsp).is_some());
    assert!(smp.step_cycle(&mut dsp).is_some());
    smp.cpu_port_write(0x2140, 0xf0, 2);
    assert_eq!(smp.step_cycle(&mut dsp), Some(Cycle::Read(0xf4, 0x80)));
    assert_eq!(
        step_instruction(&mut smp, &mut dsp),
        Cycle::Read(0xf4, 0xf0)
    );

    smp.write(0xf1, 0x10, &mut dsp);
    assert_eq!(smp.state.cpu_to_smp, [0, 0, 0x82, 0x83]);
    smp.write(0xf1, 0x20, &mut dsp);
    assert_eq!(smp.state.cpu_to_smp, [0; 4]);
    assert_eq!(smp.state.smp_to_cpu, [0x20, 0x21, 0x22, 0x23]);
    smp.reset();
    assert_eq!(smp.state.smp_to_cpu, [0; 4]);
}

#[test]
fn ipl_overlay_writes_through_and_reset_restores_mapping() {
    let mut ipl = [0; 64];
    ipl[0] = 0x54;
    ipl[62..].copy_from_slice(&[0xc0, 0xff]);
    let mut smp = Smp::new(ipl, RamDisable::Ignored);
    let mut dsp = Dsp::default();

    assert_eq!(smp.cpu().registers().pc, 0xffc0);
    smp.write(0xffc0, 0x37, &mut dsp);
    assert_eq!(smp.aram()[0xffc0], 0x37);
    assert_eq!(smp.read(0xffc0, &mut dsp), 0x54);
    assert_eq!(smp.step_cycle(&mut dsp), Some(Cycle::Read(0xffc0, 0x54)));
    assert_eq!(dsp.last_under_ipl, 0x37);
    smp.write(0xf1, 0, &mut dsp);
    assert_eq!(smp.read(0xffc0, &mut dsp), 0x37);
    smp.reset();
    assert_eq!(smp.read(0xffc0, &mut dsp), 0x54);
    assert_eq!(smp.aram()[0xffc0], 0x37);
}

#[test]
fn test_wait_states_ram_gates_and_aux_latches() {
    let mut smp = smp_with_program(&[0x00]);
    let mut dsp = Dsp::default();
    smp.write(0xf0, 0x9a, &mut dsp);
    assert_eq!(smp.read(0xf0, &mut dsp), 0);
    assert_eq!(smp.next_timing().input_clocks, 4);
    assert_eq!(smp.timing(Some(Access::Internal)).timer_clocks, 8);
    assert_eq!(smp.timing(Some(Access::Read(0xffc0))).input_clocks, 10);
    assert_eq!(smp.timing(Some(Access::Write(0xffc0, 1))).input_clocks, 4);
    assert!(smp.step_cycle(&mut dsp).is_some());
    assert_eq!(dsp.ticks, 2);

    smp.write(0xf0, 0x08, &mut dsp);
    smp.write(0x0300, 0x31, &mut dsp);
    smp.write(0xf8, 0x48, &mut dsp);
    assert_eq!(smp.aram()[0x0300], 0);
    assert_eq!(smp.aram()[0xf8], 0);
    assert_eq!(smp.read(0xf8, &mut dsp), 0x48);

    smp.write(0xf0, 0x0e, &mut dsp);
    for (policy, readback, underlying) in [
        (RamDisable::Ignored, 0x31, 0x31),
        (RamDisable::Read5a, 0x5a, 0),
        (RamDisable::ReadFf, 0xff, 0),
    ] {
        smp.ram_disable = policy;
        smp.aram_mut()[0x0300] = 0;
        smp.write(0x0300, 0x31, &mut dsp);
        assert_eq!(smp.read(0x0300, &mut dsp), readback);
        assert_eq!(smp.aram()[0x0300], underlying);
        assert_eq!(smp.read(0xf8, &mut dsp), 0x48);
        assert_eq!(smp.read(0xffc0, &mut dsp), 0);
    }
}

#[test]
fn dsp_window_forwards_only_low_address_writes() {
    let mut smp = smp_with_program(&[0xe4, 0xf3, 0xc4, 0xf3]);
    let mut dsp = Dsp::default();
    smp.write(0xf2, 0x95, &mut dsp);
    assert_eq!(smp.read(0xf2, &mut dsp), 0x95);
    assert_eq!(
        step_instruction(&mut smp, &mut dsp),
        Cycle::Read(0xf3, 0xa5)
    );
    assert_eq!(dsp.reads, Some(0x15));
    assert_eq!(
        step_instruction(&mut smp, &mut dsp),
        Cycle::Write(0xf3, 0xa5)
    );
    assert_eq!(dsp.writes, None);
    assert_eq!(smp.aram()[0xf3], 0xa5);
    smp.write(0xf2, 0x15, &mut dsp);
    smp.write(0xf3, 0x82, &mut dsp);
    assert_eq!(dsp.writes, Some((0x15, 0x82)));
}

#[test]
fn dsp_keeps_clocking_through_sleep_stop_and_slow_cycles() {
    for (op, halt, timer_output) in [(0xef, Halt::Sleep, 1), (0xff, Halt::Stop, 0)] {
        let mut smp = smp_with_program(&[op]);
        let mut dsp = Dsp::default();
        smp.write(0xf1, 4, &mut dsp);
        smp.write(0xfc, 1, &mut dsp);
        smp.write(0xf0, 0x8a, &mut dsp);
        step_instruction(&mut smp, &mut dsp);
        assert_eq!(smp.cpu().halted(), Some(halt));
        assert_eq!(dsp.ticks, 7);
        smp.state.timers[2].stage1 = true;
        smp.state.timers[2].phase = 14;
        let ticks = smp.next_timing().dsp_ticks();
        assert_eq!(smp.step_cycle(&mut dsp), None);
        assert_eq!(dsp.ticks, 7 + u32::from(ticks));
        assert_eq!(smp.state.timers[2].output, timer_output);
        smp.reset();
        assert_eq!(smp.cpu().halted(), None);
    }
}
