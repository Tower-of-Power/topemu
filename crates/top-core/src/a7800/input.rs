// SPDX-License-Identifier: MPL-2.0
//! Host input admission: the calendar queue in front of the two jacks and the
//! console switches of `ports`.

use top_time::{A7800Timebase, Time};

use super::{
    Input, Machine,
    ports::{Device, HOST_SLOTS, InputEdge},
};
use crate::SubmitError;

impl Machine {
    /// The devices in the two jacks once every attach queued up to `at` has landed.
    pub(super) fn devices_at(&self, at: u64) -> [Device; 2] {
        let mut devices = self.bus.ports.devices;
        for edge in self.board.inputs.iter().flatten() {
            if edge.at <= at
                && let Some((port, device)) = edge.attaches()
            {
                devices[port] = device;
            }
        }
        devices
    }

    /// Queue an input behind the ones already due at its edge.
    pub(super) fn submit_input(
        &mut self,
        cut: Time,
        at: Time,
        input: Input,
    ) -> Result<(), SubmitError> {
        if !A7800Timebase::is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge || (at == cut && self.maria.dma_bus() == top_maria::DmaBus::Granted) {
            return Err(SubmitError::Past);
        }
        let devices = self.devices_at(at.edge);
        let eeprom_slot = self.bus.eeprom.is_some();
        let edge = InputEdge::new(at.edge, input, devices).ok_or(SubmitError::Invalid)?;
        if !edge.valid(devices, eeprom_slot) {
            return Err(SubmitError::Invalid);
        }
        let queue = &mut self.board.inputs;
        if let Some((port, _)) = edge.attaches() {
            // Past this swap and up to the jack's next one, what is queued
            // for the jack belonged to the unplugged device.
            let mut swapped_again = false;
            let mut kept = 0;
            for index in 0..HOST_SLOTS {
                let Some(queued) = queue[index] else {
                    continue;
                };
                if queued.at > edge.at && queued.port() == Some(port) {
                    swapped_again |= queued.attaches().is_some();
                    if !swapped_again {
                        continue;
                    }
                }
                queue[kept] = Some(queued);
                kept += 1;
            }
            queue[kept..].fill(None);
        }
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let insert = queue.partition_point(|edge| edge.is_some_and(|edge| edge.at <= at.edge));
        queue[insert..].rotate_right(1);
        queue[insert] = Some(edge);
        Ok(())
    }
}
