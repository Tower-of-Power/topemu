// SPDX-License-Identifier: MPL-2.0
//! Host input admission: the calendar queue in front of the two jacks and the
//! console switches of `ports`.

use top_cart::a7800::Controller;
use top_time::{A7800Timebase, Time};

use super::{
    A7800, Input, System,
    ports::{Device, HOST_SLOTS, InputEdge},
};
use crate::SubmitError;

impl System<A7800> {
    /// Port B of the console switches, active low: Reset bit 0, Select bit 1
    /// and Pause bit 3; the left and right difficulty A positions are bits 6
    /// and 7.
    #[must_use]
    pub const fn a7800_console_switches(&self) -> u8 {
        self.machine.sys.bus.ports.switches
    }

    /// The controllers in the two jacks once every queued attach has landed.
    /// The configuration holds the ones fitted at power-on.
    #[must_use]
    pub fn a7800_controllers(&self) -> [Controller; 2] {
        self.a7800_devices_at(u64::MAX).map(Device::controller)
    }

    fn a7800_devices_at(&self, at: u64) -> [Device; 2] {
        let mut devices = self.machine.sys.bus.ports.devices;
        for edge in self.machine.sys.board.inputs.iter().flatten() {
            if edge.at <= at
                && let Some((port, device)) = edge.attaches()
            {
                devices[port] = device;
            }
        }
        devices
    }

    /// Queue a board input. Equal-edge events retain submission order.
    ///
    /// # Errors
    /// Refuses a foreign or past timestamp, a port that does not exist or
    /// does not hold the matching device, or a full queue.
    pub fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        if !A7800Timebase::is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge
            || (at == self.cut() && self.machine.sys.maria.dma_bus() == top_maria::DmaBus::Granted)
        {
            return Err(SubmitError::Past);
        }
        let devices = self.a7800_devices_at(at.edge);
        let eeprom_slot = self.machine.sys.bus.eeprom.is_some();
        let edge = InputEdge::new(at.edge, input, devices).ok_or(SubmitError::Invalid)?;
        if !edge.valid(devices, eeprom_slot) {
            return Err(SubmitError::Invalid);
        }
        let queue = &mut self.machine.sys.board.inputs;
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
