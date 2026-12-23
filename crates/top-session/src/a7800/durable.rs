// SPDX-License-Identifier: MPL-2.0
//! Confirmed-frame storage for cartridge battery RAM and profile-wide HSC SRAM.

use crate::{SaveWrite, WriteAck, persistence::SaveRam};
use alloc::string::String;
use top_core::a7800::A7800Ext;
use top_time::A7800TimingProfile;

use super::A7800Session;

pub(super) struct Battery {
    pub(super) key: [u8; 32],
    pub(super) writer: SaveRam,
    pub(super) detached: bool,
}

impl Battery {
    pub(super) fn new(key: [u8; 32], bytes: &[u8]) -> Self {
        Self {
            key,
            writer: SaveRam::new(bytes),
            detached: false,
        }
    }
}

pub(super) struct EepromStore {
    writer: SaveRam,
    pub(super) detached: bool,
}

impl EepromStore {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self {
            writer: SaveRam::new(bytes),
            detached: false,
        }
    }
}

impl A7800Session {
    #[must_use]
    pub fn battery_save_filename(&self) -> Option<String> {
        self.battery
            .as_ref()
            .map(|battery| battery_filename(battery.key))
    }

    #[must_use]
    pub fn battery_detached(&self) -> bool {
        self.battery
            .as_ref()
            .is_some_and(|battery| battery.detached)
    }

    pub fn battery_write(&mut self) -> Option<(&SaveWrite, &[u8])> {
        let battery = self.battery.as_mut().filter(|battery| !battery.detached)?;
        battery.writer.offer_with_base()
    }

    pub fn acknowledge_battery(&mut self, id: u64, ack: WriteAck) -> bool {
        self.battery
            .as_mut()
            .is_some_and(|battery| battery.writer.acknowledge(id, ack))
    }

    /// Filename of the fitted controller store, shared by all eligible
    /// cartridges under this timing profile.
    #[must_use]
    pub fn eeprom_save_filename(&self) -> Option<&'static str> {
        self.eeprom.as_ref().map(|_| eeprom_filename(self.region()))
    }

    #[must_use]
    pub fn eeprom_detached(&self) -> bool {
        self.eeprom.as_ref().is_some_and(|store| store.detached)
    }

    /// Offer confirmed pages and their persisted base for an atomic host write.
    pub fn eeprom_write(&mut self) -> Option<(&SaveWrite, &[u8])> {
        let store = self.eeprom.as_mut().filter(|store| !store.detached)?;
        store.writer.offer_with_base()
    }

    pub fn acknowledge_eeprom(&mut self, id: u64, ack: WriteAck) -> bool {
        self.eeprom
            .as_mut()
            .is_some_and(|store| store.writer.acknowledge(id, ack))
    }

    pub(super) fn confirm_battery(&mut self) {
        if let Some(battery) = self.battery.as_mut().filter(|battery| !battery.detached)
            && let Some(bytes) = self.system.a7800_cartridge_battery()
        {
            battery.writer.confirm(bytes);
        }
    }

    pub(super) fn confirm_eeprom(&mut self) {
        if let Some(store) = self.eeprom.as_mut().filter(|store| !store.detached)
            && let Some(bytes) = self.system.a7800_eeprom()
        {
            store.writer.confirm(bytes);
        }
    }

    pub(super) fn detach_divergent_battery(&mut self) {
        if let Some(battery) = &mut self.battery {
            battery.detached |=
                self.system.a7800_cartridge_battery() != Some(battery.writer.confirmed.as_slice());
        }
        if let Some(store) = &mut self.eeprom {
            store.detached |= self.system.a7800_eeprom() != Some(store.writer.confirmed.as_slice());
        }
    }
}

/// A distinct file per stripped payload and resolved battery geometry.
#[must_use]
pub fn battery_filename(key: [u8; 32]) -> String {
    use core::fmt::Write as _;
    let mut name = String::from("a7800-");
    for byte in key {
        let _ = write!(name, "{byte:02x}");
    }
    name.push_str(".ram");
    name
}

pub(super) struct HscStore {
    writer: SaveRam,
    detached: bool,
}

impl HscStore {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self {
            writer: SaveRam::new(bytes),
            detached: false,
        }
    }
}

impl A7800Session {
    /// The notice that a cartridge, controller or high-score store is no longer written, once per session.
    pub fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        if self.detach_told
            || !(self.battery_detached()
                || self.eeprom_detached()
                || self.hsc.as_ref().is_some_and(|store| store.detached))
        {
            return None;
        }
        self.detach_told = true;
        Some(crate::save_notice::detached(self.cut()))
    }

    pub fn hsc_write(&mut self) -> Option<(&SaveWrite, &[u8])> {
        let store = self.hsc.as_mut().filter(|store| !store.detached)?;
        store.writer.offer_with_base()
    }

    pub fn acknowledge_hsc(&mut self, id: u64, ack: WriteAck) -> bool {
        self.hsc
            .as_mut()
            .is_some_and(|store| store.writer.acknowledge(id, ack))
    }

    pub(super) fn confirm_hsc(&mut self) {
        if let Some(store) = self.hsc.as_mut().filter(|store| !store.detached)
            && let Some(bytes) = self.system.a7800_hsc_sram()
        {
            store.writer.confirm(bytes);
        }
    }

    pub(super) fn detach_hsc(&mut self) {
        if let Some(store) = &mut self.hsc {
            store.detached = true;
        }
    }

    pub(super) fn detach_divergent_hsc(&mut self) {
        if let Some(store) = &mut self.hsc {
            store.detached |=
                self.system.a7800_hsc_sram() != Some(store.writer.confirmed.as_slice());
        }
    }
}

/// One filename per timing profile for both stand-alone HSC and XM.
#[must_use]
pub const fn hsc_filename(region: top_core::cartridge::a7800::Region) -> &'static str {
    match region {
        top_core::cartridge::a7800::Region::Ntsc => "a7800-hsc-ntsc.ram",
        top_core::cartridge::a7800::Region::Pal => "a7800-hsc-pal.ram",
    }
}

/// Controller EEPROM storage is scoped to the 7800 timing profile.
#[must_use]
pub const fn eeprom_filename(profile: A7800TimingProfile) -> &'static str {
    match profile {
        A7800TimingProfile::Ntsc => "a7800-ntsc-savekey.eeprom",
        A7800TimingProfile::Pal => "a7800-pal-savekey.eeprom",
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_core::{
        a7800::{Config, EEPROM_LEN},
        cartridge::a7800::{Controller, Region},
    };

    use super::*;

    #[test]
    fn eeprom_stores_are_profile_scoped_and_detach_after_a_divergent_restore() {
        let mut config = Config::default();
        config.cartridge.controllers[1] = Controller::AtariVox;
        let mut ntsc = A7800Session::dma_fixture(config, NonZeroU64::MIN).unwrap();
        config.cartridge.region = Region::Pal;
        let mut pal = A7800Session::dma_fixture(config, NonZeroU64::MIN).unwrap();
        assert_eq!(
            ntsc.eeprom_save_filename(),
            Some("a7800-ntsc-savekey.eeprom")
        );
        assert_eq!(pal.eeprom_save_filename(), Some("a7800-pal-savekey.eeprom"));
        assert!(ntsc.eeprom_write().is_none());
        let mut cold = ntsc.checkpoint().unwrap();

        // Simulate the confirmed generation established by a retained frame.
        let mut confirmed = alloc::vec![0xff; EEPROM_LEN];
        confirmed[0x22] = 0x35;
        ntsc.eeprom.as_mut().unwrap().writer.confirm(&confirmed);
        let (write, base) = ntsc.eeprom_write().unwrap();
        assert_eq!(base[0x22], 0xff);
        assert_eq!(write.pages()[0].bytes[0x22], 0x35);
        let id = write.id();
        assert!(ntsc.acknowledge_eeprom(id, WriteAck::Complete));
        assert!(ntsc.eeprom_write().is_none());
        assert!(pal.eeprom_write().is_none());
        ntsc.restore_checkpoint(&mut cold).unwrap();
        assert!(ntsc.eeprom_detached());
        assert!(ntsc.take_save_notice().is_some());
        assert!(ntsc.take_save_notice().is_none());
        assert!(pal.take_save_notice().is_none());
        assert_eq!(ntsc.system.a7800_eeprom().unwrap()[0x22], 0xff);
        assert!(ntsc.eeprom_write().is_none());
    }
}
