// SPDX-License-Identifier: MPL-2.0
//! Confirmed-frame storage. HSC (#704) and EEPROM (#725) can each attach a
//! separate store here, keyed by timing profile instead of cartridge.

use crate::{SaveWrite, WriteAck, persistence::SaveRam};
use alloc::string::String;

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

    pub(super) fn confirm_battery(&mut self) {
        if let Some(battery) = self.battery.as_mut().filter(|battery| !battery.detached)
            && let Some(bytes) = self.system.a7800_cartridge_battery()
        {
            battery.writer.confirm(bytes);
        }
    }

    pub(super) fn detach_divergent_battery(&mut self) {
        if let Some(battery) = &mut self.battery {
            battery.detached |=
                self.system.a7800_cartridge_battery() != Some(battery.writer.confirmed.as_slice());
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
