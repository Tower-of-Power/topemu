// SPDX-License-Identifier: MPL-2.0
//! Direct machine access for the tests of this family.

use alloc::{vec, vec::Vec};
use top_time::Time;

use super::{
    DebugObserver, DebugRequest, KEY, Machine, Snes, SnesAvStage, SnesDebugExt, SnesStateExt,
    StopOutcome,
};
use crate::System;

/// Drive or inspect the machine between runs without a debug epoch.
pub trait WithMachine {
    fn with_machine<T>(&mut self, op: impl FnOnce(&mut Machine) -> T) -> T;
}

impl WithMachine for System<Snes> {
    fn with_machine<T>(&mut self, op: impl FnOnce(&mut Machine) -> T) -> T {
        self.access(&KEY).drive(op)
    }
}

/// Cuts in both clock domains, all inside the first field. None is a shared
/// edge, so each stays in the domain it names.
pub const PARITY_CUTS: [Time; 5] = [
    Time::snes_master(3_001),
    Time::snes_apu(20_003),
    Time::snes_master(41_000),
    Time::snes_apu(90_001),
    Time::snes_master(160_000),
];

/// Run one board through the Play fast path and through the hooked reference
/// loop, and compare the whole state at every cut.
pub fn assert_play_matches_reference(boot: impl Fn() -> System<Snes>, reset_at: Option<u64>) {
    struct Hooked;
    impl DebugObserver for Hooked {}

    fn positional(sys: &System<Snes>) -> Vec<u8> {
        let mut bytes = vec![0; sys.snes_positional_len()];
        sys.save_snes_positional(&mut bytes, &mut sys.state_scratch())
            .unwrap();
        bytes
    }

    let (mut play, mut reference) = (boot(), boot());
    for sys in [&mut play, &mut reference] {
        assert!(sys.with_machine(|m| m.can_run_play_fast()));
        if let Some(edge) = reset_at {
            assert!(sys.snes_reset_at(Time::snes_master(edge)));
        }
    }
    let (mut play_stage, mut reference_stage) = (SnesAvStage::new(), SnesAvStage::new());
    for cut in PARITY_CUTS {
        let request = DebugRequest::default();
        assert_eq!(
            play_stage.run_to(&mut play, cut, request, &mut ()),
            StopOutcome::Reached(cut)
        );
        assert_eq!(
            reference_stage.run_to(&mut reference, cut, request, &mut Hooked),
            StopOutcome::Reached(cut)
        );
        assert!(positional(&play) == positional(&reference), "at {cut:?}");
    }
}
