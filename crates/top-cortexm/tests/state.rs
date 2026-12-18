// SPDX-License-Identifier: MPL-2.0
//! Determinism and savestate: a run split at every instruction boundary with a `Pod` save and
//! restore in between ends in the same state, and invalid states are refused.

mod common;

use common::{Mem, boot};
use top_cortexm::{Cpu, NO_LOAD, Profile, State, Stop};
use top_state::{Pod, Put, StateError};

struct Sink(Vec<u8>);

impl Put for Sink {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn save(cpu: &Cpu) -> Vec<u8> {
    let mut sink = Sink(Vec::new());
    cpu.state().put(&mut sink);
    sink.0
}

fn load(profile: Profile, bytes: &[u8]) -> Cpu {
    let mut state = State::reset();
    let mut source: &[u8] = bytes;
    state.get(&mut source).expect("decodes");
    assert!(source.is_empty(), "the encoding has the length of the type");
    let mut cpu = Cpu::new(profile);
    cpu.restore(&state).expect("a saved state restores");
    cpu
}

fn finish(cpu: &mut Cpu, mem: &mut Mem) {
    loop {
        match cpu.step(mem) {
            Ok(_) => {}
            Err(Stop::Bkpt(0)) => return,
            Err(stop) => panic!("unexpected {stop:?}"),
        }
    }
}

fn split_everywhere(image: &[u8], profile: Profile) {
    let (mut straight, mut straight_mem) = boot(image, profile);
    finish(&mut straight, &mut straight_mem);
    let (mut cpu, mut mem) = boot(image, profile);
    loop {
        mem.log.clear();
        // Save, restore into a fresh core and finish the run from here.
        let mut resumed = load(profile, &save(&cpu));
        assert_eq!(resumed.state(), cpu.state());
        let mut resumed_mem = mem.clone();
        finish(&mut resumed, &mut resumed_mem);
        assert_eq!(
            resumed.state(),
            straight.state(),
            "split at {:#x}",
            cpu.registers()[15]
        );
        assert!(
            resumed_mem.ram == straight_mem.ram,
            "memory after the split run"
        );
        match cpu.step(&mut mem) {
            Ok(_) => {}
            Err(Stop::Bkpt(0)) => return,
            Err(stop) => panic!("unexpected {stop:?}"),
        }
    }
}

macro_rules! split {
    ($test:ident, $name:literal) => {
        #[test]
        fn $test() {
            let image: &[u8] = include_bytes!(concat!(
                "../../../testroms/a2600/elf/core/",
                $name,
                ".thumb"
            ));
            for profile in [Profile::Unit, Profile::M4] {
                split_everywhere(image, profile);
            }
        }
    };
}

split!(split_t0_alu, "t0_alu");
split!(split_t0_mem, "t0_mem");
split!(split_t0_branch, "t0_branch");
split!(split_t1_dp, "t1_dp");
split!(split_t1_mem, "t1_mem");
split!(split_t1_it_blocks, "t1_it");
split!(split_t1_timing_pipelining, "t1_timing");

#[test]
fn the_encoding_has_the_declared_length() {
    let cpu = Cpu::new(Profile::M4);
    assert_eq!(save(&cpu).len(), <State as Pod>::WIRE_LEN);
    assert_eq!(cpu.state().last_load, NO_LOAD);
}

#[test]
fn restore_refuses_states_the_core_never_produces() {
    let mut cpu = Cpu::new(Profile::M4);
    let good = State::reset();
    assert_eq!(cpu.restore(&good), Ok(()));
    let bad = [
        State {
            r: {
                let mut r = [0; 16];
                r[15] = 1;
                r
            },
            ..good
        },
        State { apsr: 1, ..good },
        State {
            itstate: 0x80,
            ..good
        },
        State { primask: 2, ..good },
        State {
            basepri: 256,
            ..good
        },
        State {
            faultmask: 2,
            ..good
        },
        State { control: 4, ..good },
        State {
            last_load: 15,
            ..good
        },
    ];
    for state in bad {
        assert_eq!(
            cpu.restore(&state),
            Err(StateError::InvalidScalar),
            "{state:?}"
        );
    }
}

#[test]
fn xpsr_shows_flags_it_state_and_the_thumb_bit() {
    let mut cpu = Cpu::new(Profile::M4);
    assert_eq!(cpu.xpsr(), 1 << 24);
    // N and Z, GE = 0b1010, T, IT = 0b0000_1000 | firstcond 0b0001 (IT state 0x18).
    let it = 0x18u32;
    let value = 0xC00A_0000 | 1 << 24 | (it & 3) << 25 | (it >> 2) << 10;
    cpu.set_xpsr(value).unwrap();
    assert_eq!(cpu.xpsr(), value);
    assert_eq!(cpu.state().itstate, 0x18);
    assert_eq!(cpu.state().apsr, 0xC00A_0000);
    // A clear T bit asks for Arm state.
    assert!(matches!(cpu.set_xpsr(0), Err(Stop::InvalidState { .. })));
    // The register accessors drop bit 0 of the PC.
    cpu.set_register(15, 0x1235);
    assert_eq!(cpu.registers()[15], 0x1234);
    cpu.reset();
    assert_eq!(cpu.state(), &State::reset());
}
