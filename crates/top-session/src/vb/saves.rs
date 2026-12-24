// SPDX-License-Identifier: MPL-2.0
//! The battery RAM of the game pak, offered to the host after each frame.

use top_host_api::Effect;

use super::VbSession;
use crate::{SaveWrite, WriteAck, persistence::SaveRam};

pub(super) struct Battery {
    writer: SaveRam,
    /// A restored state holds another image, so the file is left alone.
    detached: bool,
    /// The player was told.
    told: bool,
}

impl Battery {
    pub(super) fn new(image: &[u8]) -> Self {
        Self {
            writer: SaveRam::new(image),
            detached: false,
            told: false,
        }
    }
}

impl VbSession {
    /// The battery RAM at the cut, if the pak has one.
    #[must_use]
    pub fn battery_ram(&self) -> Option<&[u8]> {
        let pak = &self.system.machine().parts().pak;
        pak.ram().map(top_state::MemBlock::bytes)
    }

    /// Whether the save file is no longer written in this session.
    #[must_use]
    pub fn battery_detached(&self) -> bool {
        self.battery
            .as_ref()
            .is_some_and(|battery| battery.detached)
    }

    /// The pages that changed and the image they apply to. Nothing until a
    /// program changes the RAM, so a pak without a battery leaves no file.
    pub fn battery_write(&mut self) -> Option<(&SaveWrite, &[u8])> {
        let battery = self.battery.as_mut().filter(|battery| !battery.detached)?;
        battery.writer.offer_with_base()
    }

    pub fn acknowledge_battery(&mut self, id: u64, ack: WriteAck) -> bool {
        self.battery
            .as_mut()
            .is_some_and(|battery| battery.writer.acknowledge(id, ack))
    }

    /// The notice that the save file is no longer written, once per session.
    pub fn take_save_notice(&mut self) -> Option<Effect> {
        let cut = self.cut();
        let battery = self.battery.as_mut()?;
        if !battery.detached || battery.told {
            return None;
        }
        battery.told = true;
        Some(crate::save_notice::detached(cut))
    }

    /// The RAM at the end of a frame is what the file should hold.
    pub(super) fn confirm_battery(&mut self) {
        let pak = &self.system.machine().parts().pak;
        if let Some(battery) = self.battery.as_mut().filter(|battery| !battery.detached)
            && let Some(ram) = pak.ram()
        {
            battery.writer.confirm(ram.bytes());
        }
    }

    pub(super) fn detach_divergent_battery(&mut self) {
        let pak = &self.system.machine().parts().pak;
        if let Some(battery) = &mut self.battery {
            battery.detached |= pak
                .ram()
                .is_none_or(|ram| ram.bytes() != battery.writer.confirmed);
        }
    }
}
