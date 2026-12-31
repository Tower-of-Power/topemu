// SPDX-License-Identifier: MPL-2.0
//! Host entry points for the internal combined session.

use alloc::collections::BTreeSet;

use super::{Profile, S32xCd, ids};
use crate::{Accessory, Board, CdBramError, InputEvent, PortId, SubmitError, System, VideoHacks};

impl System<S32xCd> {
    #[must_use]
    pub fn x32cd_board(&self) -> Board {
        self.machine().md.md_board()
    }

    /// Boot settings before the VDP filters out non-video options.
    #[must_use]
    pub fn md_options(&self) -> crate::MdOptions {
        self.machine().md.md_options()
    }

    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.machine().expansion.island.export_bram()
    }

    #[must_use]
    pub const fn cd_bram_generation(&self) -> u64 {
        self.machine().expansion.island.bram_generation()
    }

    /// # Errors
    /// Refuses a length other than 8,192 bytes.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), crate::EditError<CdBramError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.expansion
                .island
                .import_bram(bytes)
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine().md.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine().md.video_active_area_at()
    }

    pub fn set_audio_mix(&mut self, mix: crate::MdAudioMix) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_audio_mix(mix));
    }

    /// The board whose analogue output filter this machine models
    /// (`top_audio::md::filter`). It shapes the sound for the host: saved
    /// states carry it, and the state hash leaves it out, so movies and
    /// netplay do not have to agree on it. States saved before the filter
    /// existed load as the bypass.
    #[must_use]
    pub const fn board_filter(&self) -> top_audio::MdBoardFilter {
        self.machine().md.board_filter()
    }

    /// Select the board output filter between two runs. A new value drops
    /// the filter history, and the next kept sample starts from its own
    /// input. Power-on is the bypass; `MdBoardFilter::COMMON` is the usual
    /// console.
    pub fn set_board_filter(&mut self, board: top_audio::MdBoardFilter) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_board_filter(board));
    }

    #[must_use]
    pub fn video_hacks(&self) -> VideoHacks {
        self.machine().md.video_hacks_at()
    }

    pub fn take_video_hack_firings(&mut self) -> crate::VideoHackFirings {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.take_video_hack_firings_at())
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine().md.multitap_bus_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: PortId) -> Accessory {
        self.machine()
            .md
            .accessory_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn keyboard_capacity(&self, port: PortId) -> usize {
        self.machine()
            .md
            .keyboard_capacity_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        self.machine()
            .md
            .pad_buttons_at(port, self.next_md_tick().edge)
    }

    /// # Errors
    /// Refuses a full input queue or a cut too late to schedule the release.
    pub fn submit_soft_reset(&mut self) -> Result<(), SubmitError> {
        let edge = self.next_md_tick().edge;
        // Same front-panel pulse as the standalone Mega CD.
        let pulse = 132 * u64::from(top_time::M68000_TICKS);
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.md.queue_soft_reset(edge, pulse),
        )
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
        self.machine().config.profile
    }

    /// Strict video is frozen at boot, even if a pending preference changes.
    #[must_use]
    pub const fn x32cd_strict_video(&self) -> bool {
        self.machine().config.strict
    }

    #[must_use]
    pub const fn x32cd_identity(&self) -> ([u8; 16], [u8; 32]) {
        (
            self.state().configuration_fingerprint(),
            self.machine().config.cd.disc_set_digest(),
        )
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine().md.audio_position()
    }

    #[must_use]
    pub fn sh_retirements(&self) -> [u64; 2] {
        self.machine().slot.island.retirements()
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
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.md.queue_input(at.edge, port, event),
        )
    }

    /// The program and ordered discs bound at power-on.
    #[must_use]
    pub fn cd_mounts(&self) -> crate::CdMounts<'_> {
        let machine = self.machine();
        machine.config.cd.mounts(&machine.md)
    }

    /// The cartridge and the TMSS boot ROM, when the console runs one.
    #[must_use]
    pub fn mounted_media(&self) -> alloc::vec::Vec<crate::MdMedium> {
        self.machine().md.mounted_media()
    }

    /// The board in the cartridge slot of the adapter.
    ///
    /// # Errors
    /// Refuses a machine without a native cartridge.
    pub fn cartridge_board(&self) -> Result<top_cart::Board, top_cart::CartError> {
        self.machine().md.cartridge_board()
    }

    /// The RAM cartridge in the slot of the adapter, in disc boot.
    #[must_use]
    pub const fn pcb_config(&self) -> Option<super::ram_cart::PcbConfig> {
        self.machine().config.pcb
    }

    /// Whether the cartridge is a Mega `EverDrive` PRO.
    #[must_use]
    pub const fn has_pro(&self) -> bool {
        self.machine().config.pro.is_some()
    }

    /// SHA-256 and length of the three adapter ROMs, in the order of
    /// [`S32xFirmware`](crate::S32xFirmware): 68000 vectors, master SH-2,
    /// slave SH-2.
    #[must_use]
    pub const fn adapter_firmware(&self) -> [([u8; 32], u64); 3] {
        self.machine().config.adapter_firmware
    }

    /// Tray, selected index and ordered set size at the current cut.
    #[must_use]
    pub fn x32cd_media(&self) -> (bool, Option<u32>, u32) {
        let m = self.machine();
        (
            m.expansion.island.tray_open(),
            m.expansion.island.disc_index(),
            m.config.cd.disc_count(),
        )
    }

    pub fn set_x32cd_tray(&mut self, open: bool) {
        let at = self.cut();
        self.access(&crate::md::OWNER_KEY).drive(|m| {
            m.expansion
                .island
                .set_tray(&m.config.cd, &mut m.md, at, open);
        });
    }

    /// # Errors
    /// Refuses a closed tray or a member outside the admitted set.
    pub fn select_x32cd_disc(&mut self, index: Option<u32>) -> Result<(), SubmitError> {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.expansion.island.select_disc(&m.config.cd, index))
    }

    pub fn measure_x32cd_sectors(&mut self, enabled: bool) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.expansion.island.measure_sectors(enabled));
    }

    pub fn drain_x32cd_sector_reads(&mut self, visit: impl FnMut(i32)) -> u64 {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.expansion.island.drain_sector_reads(visit))
    }

    /// Live PCB battery bytes.
    #[must_use]
    pub fn x32cd_pcb_battery(&self) -> Option<&[u8]> {
        let cart = self.machine().md.pcb_ram_cart()?;
        Some(cart.sram.bytes())
    }

    /// Live Mega `EverDrive` PRO battery bytes.
    #[must_use]
    pub fn x32cd_pro_battery(&self) -> Option<&[u8]> {
        self.machine().md.pro().map(crate::x32::pro::Cart::battery)
    }

    /// Drain dirty pages in the mounted PRO battery span.
    pub fn take_x32cd_pro_writes(&mut self) -> BTreeSet<usize> {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.pro_mut().map(crate::x32::pro::Cart::take_written))
            .unwrap_or_default()
    }

    /// Drain physical 4 KiB pages written by the guest since the last drain.
    /// Snapshot restoration itself is never reported as a battery write.
    pub fn take_x32cd_pcb_writes(&mut self) -> BTreeSet<usize> {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| {
                m.md.pcb_ram_cart_mut()
                    .map(|cart| core::mem::take(&mut cart.written_pages))
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;

    use top_state::Stateful;

    use super::S32xCd;
    use crate::x32cd::ram_cart::{PcbCapacity, PcbConfig, PcbSlot};

    #[test]
    fn pcb_restores_sram_and_pages_in_all_three_state_formats() {
        use crate::x32cd::{
            Boot, Machine, Profile,
            tests::{build, power},
        };

        let build_pcb = |pcb| {
            let mut params = power(Boot::Disc, Profile::Play);
            params.pcb = Some((pcb, Box::default()));
            build(params).unwrap()
        };
        let pcb = PcbConfig {
            capacity: PcbCapacity::Mib8,
            slot: PcbSlot::FIRST,
            write_protected: false,
        };
        let mut system = build_pcb(pcb);
        let mut other = build_pcb(pcb);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [3, 2];
        assert!(cart.sram.set16(0x20_0200, 0x42c9)); // outside both mapped windows
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut scratch = system.state_scratch();
        let mut positional = alloc::vec![0; system.x32cd_positional_len()];
        system.encode_x32cd(&mut positional, &mut scratch).unwrap();
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = alloc::vec![0; tools.size_bound()];
        let len = system.save_x32cd_file(&mut file, &mut tools).unwrap();

        let check = |system: &crate::System<S32xCd>| {
            let cart = system.machine.sys.md.pcb_ram_cart().unwrap();
            assert_eq!(cart.pages, [3, 2]);
            assert_eq!(&cart.sram.bytes()[0x20_0200..0x20_0202], &[0x42, 0xc9]);
            assert!(cart.written_pages.is_empty());
        };
        other.load_x32cd_file(&file[..len], &mut tools).unwrap();
        check(&other);
        other.decode_x32cd(&positional, &mut scratch).unwrap();
        check(&other);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [0, 1];
        assert!(cart.sram.set16(0x20_0200, 0));
        system.load(&mut slot).unwrap();
        check(&system);

        let machine = &system.machine.sys;
        let mut scalars = <S32xCd as crate::Composition>::scalar_seed(machine);
        scalars.pcb_pages = Some([3, 4]);
        assert_eq!(
            Machine::validate(&scalars, machine.config()),
            Err(top_state::StateError::InvalidScalar)
        );
        for different in [
            PcbConfig {
                slot: PcbSlot::new(2).unwrap(),
                ..pcb
            },
            PcbConfig {
                write_protected: true,
                ..pcb
            },
            PcbConfig {
                capacity: PcbCapacity::Mib4,
                ..pcb
            },
        ] {
            let mut incompatible = build_pcb(different);
            let mut tools = incompatible.x32cd_file_tools(0).unwrap();
            assert!(
                incompatible
                    .load_x32cd_file(&file[..len], &mut tools)
                    .is_err()
            );
            assert_eq!(
                incompatible.machine.sys.md.pcb_ram_cart().unwrap().pages,
                [0, 1]
            );
        }
    }
}
