// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD adapter (ADR-0035 and the top-butch header). Butch is a ROM1
//! peripheral without a main bus master. At the sample edge the mechanism
//! publishes the FIFO, DSA and external I²S levels. At settle, its interrupt
//! is Jerry EINT0. The board ROM select applies to the low 256 KiB of ROM1.
//! See U-2860 for lane and select ambiguities and U-2863 for reset edges.

use alloc::sync::Arc;
use top_butch::Butch;
use top_time::JagTimebase;

use crate::CdMedia;

use super::{
    bus::Beat,
    device::{Device, Signals},
    drive::Drive,
    firmware::Image,
};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBUT", [7, 0, 0, 0]);
pub(super) const DRIVE_CHUNK: ([u8; 4], [u8; 4]) = (*b"JDRV", [7, 1, 0, 0]);
pub(super) const NVM_CHUNK: ([u8; 4], [u8; 4]) = (*b"JNVM", [7, 2, 0, 0]);

pub(super) struct CdUnit {
    pub rom: Image,
    pub chip: Butch,
    pub drive: Drive,
}

impl Device for CdUnit {
    fn deadline(&self) -> Option<u64> {
        self.chip
            .deadline()
            .into_iter()
            .chain(self.drive.deadline())
            .min()
    }

    fn sample(&mut self, at: u64, signals: &mut Signals) {
        let turn = self.drive.turn();
        signals.jerry_serial = self.drive.sample(at, &mut self.chip);
        if let Some(command) = self.chip.take_command(at) {
            self.drive.command(command, at, &mut self.chip);
        }
        self.chip.receive(at, turn);
    }

    fn effects(&mut self, _at: u64, signals: &mut Signals) {
        signals.jerry |= u8::from(self.chip.take_irq());
    }

    fn mmio(&mut self, beat: Beat, write: bool, at: u64) -> Option<u64> {
        let offset = beat.addr.to_le_bytes()[0];
        let lane = usize::from(offset & 3);
        let len = usize::from(beat.len);
        if lane + len > 4 {
            return None;
        }
        let mut bytes = [0; 4];
        let mut enables = [0; 4];
        for i in 0..len {
            if beat.byte_enable & (0x80 >> i) != 0 {
                bytes[lane + i] = beat.data[i];
                enables[lane + i] = 0xff;
            }
        }
        let mask = u32::from_be_bytes(enables);
        let turn = self.drive.turn();
        if write {
            let held = self.chip.mechanism_reset();
            self.chip
                .write(offset & !3, u32::from_be_bytes(bytes), mask, at, turn);
            if held != self.chip.mechanism_reset() {
                self.chip.clear_transport();
                self.drive.reset(at, self.chip.mechanism_reset());
            }
            return Some(0);
        }
        bytes = self.chip.read(offset & !3, mask, at, turn)?.to_be_bytes();
        Some(
            bytes[lane..lane + len]
                .iter()
                .fold(0, |packed, &byte| (packed << 8) | u64::from(byte)),
        )
    }
}

impl CdUnit {
    pub fn new(
        rom: Image,
        discs: Arc<[CdMedia]>,
        grid: JagTimebase,
        speed: super::CdSpeed,
    ) -> Self {
        Self {
            rom,
            chip: Butch::default(),
            drive: Drive::new(discs, grid, speed),
        }
    }

    pub fn reset_at(&mut self, at: u64) {
        self.chip = Butch::default();
        self.drive.reset(at, false);
    }

    pub fn set_tray(&mut self, open: bool, disc: Option<u16>, at: u64) -> bool {
        if self.drive.state.open == open && self.drive.state.disc == disc {
            return true;
        }
        if !self
            .drive
            .set_tray(open, disc, at, self.chip.mechanism_reset())
        {
            return false;
        }
        self.chip.clear_transport();
        true
    }

    pub fn read_rom(&self, beat: Beat, base: u32) -> u64 {
        super::board::read_image(Some(&self.rom), beat, base)
    }
}
