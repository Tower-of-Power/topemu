// SPDX-License-Identifier: MPL-2.0
//! Debugger history and refusal rules at the owner's access boundary.
use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;

use super::{
    GgLinkOptions, GgPair, GgPairBoard, GgPairExt, GgSeat, Sms, SmsBoard, SmsExt, SmsInput, System,
    owner::KEY,
};
use crate::{SubmitError, Time};

fn boot() -> System<Sms> {
    System::sms_direct_boot(SmsBoard::Sms2ExportNtsc, Box::from([0x76]), NonZeroU64::MIN).unwrap()
}

fn boot_pair() -> System<GgPair> {
    let seat = || GgPairBoard {
        payload: Box::from([0x76]),
        wiring: None,
        save: None,
        bios: None,
        enhanced_psg: false,
    };
    GgPair::boot([seat(), seat()], GgLinkOptions::DEFAULT, NonZeroU64::MIN).unwrap()
}

/// Debug epoch and admission count.
fn history(system: &System<Sms>) -> (u64, u64) {
    let stamp = system.history_stamp();
    (stamp.epoch(), stamp.admissions())
}

#[test]
fn each_host_operation_records_only_the_history_it_changes() {
    let mut system = boot();
    let cut = system.cut();
    system.submit_input(cut, SmsInput::PadA(1)).unwrap();
    let page = vec![0x5a; top_state::PAGE];
    assert_eq!(system.sms_import_wram(0, &page), Ok(true));
    assert_eq!(history(&system), (0, 0));

    // A Pause edge at the cut can change the instruction about to start.
    system.submit_input(cut, SmsInput::Pause(true)).unwrap();
    assert_eq!(history(&system), (0, 1));
    system
        .submit_input(Time::md(cut.edge + 1), SmsInput::Pause(false))
        .unwrap();
    assert_eq!(history(&system), (0, 1));

    system.submit_input(cut, SmsInput::WarmReset).unwrap();
    assert_eq!(history(&system), (1, 1));
    let later = Time::md(cut.edge + 1);
    assert_eq!(
        system.submit_input(later, SmsInput::WarmReset),
        Err(SubmitError::Invalid)
    );
    assert_eq!(history(&system), (1, 1));
}

#[test]
fn a_provisional_machine_refuses_edits_and_admissions() {
    let mut system = boot();
    let cut = system.cut();
    let slots = system.sms_input_slots_remaining();
    let _ = system.access(&KEY).begin_pass();
    for input in [SmsInput::Pause(true), SmsInput::WarmReset] {
        assert_eq!(system.submit_input(cut, input), Err(SubmitError::Invalid));
    }
    assert_eq!(system.sms_input_slots_remaining(), slots);
    assert_eq!(history(&system), (0, 0));

    let mut pair = boot_pair();
    let cut = pair.cut();
    let _ = pair.access(&KEY).begin_pass();
    assert_eq!(pair.gg_submit_reset(cut), Err(SubmitError::Invalid));
    pair.access(&KEY).begin_pass().commit(cut);
    assert_eq!(pair.debug_epoch(), 0);
    pair.gg_submit_reset(cut).unwrap();
    assert_eq!(pair.gg_submit_reset(cut), Err(SubmitError::Full));
    pair.gg_submit_input(GgSeat::A, cut, SmsInput::PadA(1))
        .unwrap();
    assert_eq!(pair.debug_epoch(), 1);
}
