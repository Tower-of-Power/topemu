// SPDX-License-Identifier: MPL-2.0
//! The shared CD rewind cases on the 32X CD session.
use super::with_program;
use crate::{
    NativeSession, SaveWrite, WriteAck,
    cd_rewind::{
        FieldPicture,
        tests::{self as cases, Rewinds, boot_program, fault_program},
    },
};
use alloc::vec::Vec;
use top_core::{CdRegion, S32xCd};
use top_host_api::{RunOutcome, StateError, StepUnit};

fn session() -> NativeSession<S32xCd> {
    with_program(CdRegion::Usa, [7, 8], &boot_program(), None)
}

impl Rewinds for NativeSession<S32xCd> {
    cases::common!();
    fn bram_offer(&mut self) -> Option<SaveWrite> {
        self.cd_bram_write().cloned()
    }
    fn bram_saved(&mut self, id: u64) -> bool {
        self.acknowledge_cd_bram(id, WriteAck::Complete)
    }
    fn shown(&mut self) -> Option<FieldPicture> {
        FieldPicture::new(&self.native_composite()?)
    }
    fn load(&mut self, slot: &[u8]) {
        self.load_slot(slot).unwrap();
    }
}

#[test]
fn x32cd_fault_leaves_the_history() {
    cases::fault_leaves_the_history(|| with_program(CdRegion::Usa, [7, 8], &fault_program(), None));
}

#[test]
fn x32cd_rewinds_across_a_disc_change() {
    cases::disc_change(&mut session());
}

#[test]
fn x32cd_rewinds_across_a_tray_open() {
    cases::tray_open(&mut session());
}

#[test]
fn x32cd_rewinds_across_the_bios_to_game_transition() {
    cases::bios_to_game(&mut session());
}

#[test]
fn x32cd_rewinds_across_a_save_ram_write() {
    cases::save_ram_write(&mut session());
}

#[test]
fn x32cd_rewinds_to_a_queued_input() {
    cases::pending_input(&mut session());
}

#[test]
fn x32cd_claims_refuse_rewind() {
    cases::claims_refuse(session);
}

#[test]
fn x32cd_state_load_clears_the_history() {
    cases::state_load_clears(&mut session());
}

#[test]
fn x32cd_rewind_resets_the_debugger_timeline() {
    // Main loops while the Sub stays in reset, so the step stays pending.
    let mut session = super::exact(&[0x60, 0xfe]);
    assert!(session.configure_rewind(64 << 20, 10));
    session.capture_rewind().unwrap().unwrap();
    let start = session.cut();
    assert_eq!(super::debug_frame(&mut session), RunOutcome::FrameDone);
    let probe = session.attach_x32cd_debugger().unwrap();
    let master = crate::SUB_68K;
    probe.step(StepUnit::Instruction { master }).unwrap();
    assert!(probe.armed());
    session.rewind(1).unwrap();
    assert_eq!(session.cut(), start);
    assert!(!session.attach_x32cd_debugger().unwrap().armed());
}

#[test]
fn x32cd_graphics_board_refuses_rewind() {
    let mut session = super::graphics_board();
    assert!(!session.configure_rewind(64 << 20, 10));
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind(1), Err(StateError::Unsupported));
}
