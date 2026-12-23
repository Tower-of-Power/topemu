// SPDX-License-Identifier: MPL-2.0
//! The shared CD rewind cases on the 32X CD session.
use super::with_program;
use crate::{
    NativeSession, SaveWrite, WriteAck,
    cd_rewind::{
        FieldPicture,
        tests::{self as cases, Rewinds, boot_program},
    },
};
use alloc::vec::Vec;
use top_core::{CdRegion, S32xCd};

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
