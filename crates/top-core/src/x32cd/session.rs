// SPDX-License-Identifier: MPL-2.0
//! Host entry points for the internal combined session.

use super::{Profile, S32xCd, ids};
use crate::{Accessory, Board, CdBramError, InputEvent, PortId, SubmitError, System, VideoHacks};

impl System<S32xCd> {
    #[must_use]
    pub fn x32cd_board(&self) -> Board {
        self.machine.sys.md.md_board()
    }

    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.machine.sys.cd.export_bram()
    }

    #[must_use]
    pub const fn cd_bram_generation(&self) -> u64 {
        self.machine.sys.cd.bram_generation()
    }

    /// # Errors
    /// Refuses a length other than 8,192 bytes.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), CdBramError> {
        self.machine.sys.cd.import_bram(bytes)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine.sys.md.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine.sys.md.video_active_area_at()
    }

    pub fn set_audio_mix(&mut self, mix: crate::MdAudioMix) {
        self.machine.sys.md.set_audio_mix(mix);
    }

    #[must_use]
    pub fn video_hacks(&self) -> VideoHacks {
        let m = &self.machine.sys;
        m.config.policy.enabled(m.md.video_hacks_at())
    }

    #[must_use]
    pub fn fired_adapter_hacks(&self) -> u32 {
        self.machine.sys.links.x.map.boot_fired
    }

    pub fn take_video_hack_firings(&mut self) -> crate::VideoHackFirings {
        self.machine.sys.md.take_video_hack_firings_at()
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine
            .sys
            .md
            .multitap_bus_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: PortId) -> Accessory {
        self.machine
            .sys
            .md
            .accessory_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn keyboard_capacity(&self, port: PortId) -> usize {
        self.machine
            .sys
            .md
            .keyboard_capacity_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        self.machine
            .sys
            .md
            .pad_buttons_at(port, self.next_md_tick().edge)
    }

    /// # Errors
    /// Refuses a full input queue or a cut too late to schedule the release.
    pub fn submit_soft_reset(&mut self) -> Result<(), SubmitError> {
        let edge = self.next_md_tick().edge;
        // Same front-panel pulse as the standalone Mega CD.
        self.machine
            .sys
            .md
            .queue_soft_reset(edge, 132 * u64::from(top_time::M68000_TICKS))?;
        self.debug_admissions = self.debug_admissions.wrapping_add(2);
        Ok(())
    }

    /// Host source ID for diagnostics from the CD Sub domain.
    #[must_use]
    pub const fn x32cd_cd_source() -> u8 {
        ids::LocalMaster::Mc(3).combined().session_source()
    }

    #[must_use]
    pub const fn x32cd_is_sh_dma(master: u8) -> bool {
        ids::is_sh_dma(master)
    }

    #[must_use]
    pub const fn x32cd_profile(&self) -> Profile {
        self.machine.sys.config.profile
    }

    #[must_use]
    pub const fn x32cd_identity(&self) -> ([u8; 16], [u8; 32]) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.sys.config.cd.disc_set_digest(),
        )
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine.sys.md.audio_position()
    }

    #[must_use]
    pub fn sh_retirements(&self) -> [u64; 2] {
        self.machine.sys.x.retirements()
    }

    /// Submit input at the first MD edge at or after the canonical cut.
    ///
    /// # Errors
    /// Refuses an input the host queue cannot accept.
    pub fn submit_x32cd_input(
        &mut self,
        port: PortId,
        event: InputEvent,
    ) -> Result<(), SubmitError> {
        let at = self.next_md_tick();
        if at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        self.machine.sys.md.queue_input(at.edge, port, event)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Tray, selected index and ordered set size at the current cut.
    #[must_use]
    pub fn x32cd_media(&self) -> (bool, Option<u32>, u32) {
        let m = &self.machine.sys;
        (
            m.cd.tray_open(),
            m.cd.disc_index(),
            m.config.cd.disc_count(),
        )
    }

    pub fn set_x32cd_tray(&mut self, open: bool) {
        let at = self.cut();
        let m = &mut self.machine.sys;
        m.cd.set_tray(&m.config.cd, &mut m.md, at, open);
    }

    /// # Errors
    /// Refuses a closed tray or a member outside the admitted set.
    pub fn select_x32cd_disc(&mut self, index: Option<u32>) -> Result<(), SubmitError> {
        let m = &mut self.machine.sys;
        m.cd.select_disc(&m.config.cd, index)
    }

    pub fn measure_x32cd_sectors(&mut self, enabled: bool) {
        self.machine.sys.cd.measure_sectors(enabled);
    }

    pub fn drain_x32cd_sector_reads(&mut self, visit: impl FnMut(i32)) -> u64 {
        self.machine.sys.cd.drain_sector_reads(visit)
    }
}
