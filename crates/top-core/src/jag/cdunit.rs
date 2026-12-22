// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD adapter (ADR-0035 and the top-butch header). Butch is a ROM1
//! peripheral without a main bus master. At the sample edge the mechanism
//! publishes the FIFO, DSA and external I²S levels. At settle, its interrupt
//! is Jerry EINT0. The board ROM select applies to the low 256 KiB of ROM1.
//! See U-2860 for lane and select ambiguities and U-2863 for reset edges.
//! The low byte of `$DFFF2C` (longword) connects to the unit EEPROM.
//! The pass-through routes cartridge ROM and fitted flash independently.
//! See the `nvm` module and Butch notes 10–11 for wiring and timing.

use alloc::sync::Arc;
use top_butch::Butch;
use top_time::JagTimebase;

use crate::CdMedia;

use super::{
    bus::Beat,
    debug::{Capture, DebugEvent},
    device::{Device, Signals},
    drive::Drive,
    firmware::Image,
    nvm::{MemoryTrack, Nvm},
    save::{SaveImage, SaveKind},
};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBUT", [7, 0, 0, 0]);
pub(super) const DRIVE_CHUNK: ([u8; 4], [u8; 4]) = (*b"JDRV", [7, 1, 0, 0]);
pub(super) const NVM_CHUNK: ([u8; 4], [u8; 4]) = (*b"JNVM", [7, 2, 0, 0]);

pub(super) const NVM_VERSION: u16 = 1;
pub(super) const DRIVE_VERSION: u16 = 2;

pub(super) struct CdUnit {
    pub rom: Image,
    pub chip: Butch,
    pub drive: Drive,
    pub nvm: Nvm,
}

impl Device for CdUnit {
    fn effects(&mut self, _at: u64, signals: &mut Signals) {
        signals.jerry |= u8::from(self.chip.take_irq());
    }

    fn save_image(&self, kind: SaveKind) -> Option<SaveImage<'_>> {
        self.nvm.save_image(kind)
    }

    fn seed_save(&mut self, kind: SaveKind, bytes: &[u8]) -> bool {
        self.nvm.seed_save(kind, bytes)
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
        if offset & !3 == 0x2c {
            bytes = [
                0,
                0,
                0,
                self.nvm.eeprom_register(bytes[3], enables[3], write, at),
            ];
        } else if write {
            let held = self.chip.mechanism_reset();
            self.chip
                .write(offset & !3, u32::from_be_bytes(bytes), mask, at, turn);
            if held != self.chip.mechanism_reset() {
                self.chip.clear_transport();
                self.drive.reset(at, self.chip.mechanism_reset());
            }
        } else {
            bytes = self.chip.read(offset & !3, mask, at, turn)?.to_be_bytes();
        }
        if write {
            return Some(0);
        }
        Some(
            bytes[lane..lane + len]
                .iter()
                .fold(0, |packed, &byte| (packed << 8) | u64::from(byte)),
        )
    }
}

impl CdUnit {
    fn serial_routed(&self) -> bool {
        self.chip.route_serial() && !self.chip.mechanism_reset()
    }

    /// Jerry can read CD data while using its own bit clock. In this case
    /// take the current pin levels at Jerry's edge without scheduling CD edges.
    pub fn serial_data(&self, at: u64) -> Option<bool> {
        self.serial_routed()
            .then(|| self.drive.serial_pins(at).data)
    }

    pub fn deadline(&self, from: u64, slave: bool) -> Option<u64> {
        self.chip
            .deadline()
            .into_iter()
            .chain(self.drive.deadline(from, slave && self.serial_routed()))
            .chain(self.nvm.deadline())
            .min()
    }

    pub fn play_deadline(&self, from: u64, jerry: &top_jerry::Jerry) -> Option<u64> {
        if !self.serial_listening(jerry) {
            return self.deadline(from, false);
        }
        let serial = self
            .serial_run(from, jerry)
            .map_or_else(
                || self.drive.serial_edge(from),
                |(at, period, run)| {
                    at.saturating_add(u64::from(run.edges()).saturating_mul(period))
                },
            );
        self.chip
            .deadline()
            .into_iter()
            .chain(self.drive.deadline_with_serial(Some(serial)))
            .chain(self.nvm.deadline())
            .min()
    }

    fn serial_listening(&self, jerry: &top_jerry::Jerry) -> bool {
        self.serial_routed() && !jerry.serial_clock_internal()
    }

    /// The live CD data pin must be sampled on Jerry's internal clock edges.
    pub fn play_drives_master(&self, jerry: &top_jerry::Jerry) -> bool {
        self.serial_routed() && jerry.serial_clock_internal()
    }

    fn serial_run(
        &self,
        from: u64,
        jerry: &top_jerry::Jerry,
    ) -> Option<(u64, u64, top_jerry::SerialRun)> {
        self.drive.serial_run(from).filter(|&(_, _, run)| {
            !self.chip.irq_pending() && jerry.can_advance_serial_run(run)
        })
    }

    /// Leave any tied input for the ordinary sample phase.
    pub fn advance_play_serial(&self, jerry: &mut top_jerry::Jerry, from: u64, until: u64) {
        if self.serial_listening(jerry)
            && let Some((at, period, run)) = self.serial_run(from, jerry)
        {
            let edges = until
                .saturating_sub(at)
                .div_ceil(period)
                .min(u64::from(run.edges()));
            if let Some(prefix) = run.prefix(edges.to_le_bytes()[0]) {
                let advanced = jerry.advance_serial_run(prefix);
                debug_assert!(advanced);
            }
        }
    }

    pub fn sample_observed(
        &mut self,
        at: u64,
        slave: bool,
        signals: &mut Signals,
        debug: &mut impl Capture,
    ) {
        self.nvm.advance(at);
        let turn = self.drive.turn();
        let listening = slave && self.serial_routed();
        signals.jerry_serial = self.drive.sample(at, &mut self.chip, listening, debug);
        if let Some(command) = self.chip.take_command(at) {
            if debug.cd_enabled() {
                debug.push(DebugEvent::DsaCommand(command));
            }
            self.drive.command(command, at, &mut self.chip);
        }
        if let Some(word) = self.chip.receive(at, turn)
            && debug.cd_enabled()
        {
            debug.push(DebugEvent::DsaReply(word));
        }
    }

    pub fn new(
        rom: Image,
        discs: Arc<[CdMedia]>,
        grid: JagTimebase,
        speed: super::CdSpeed,
        memory_track: Option<MemoryTrack>,
        eeprom_seed: Option<&[u8; 128]>,
    ) -> Self {
        let mut nvm = Nvm::new(memory_track, grid.ticks_per_second());
        if let Some(bytes) = eeprom_seed {
            let seeded = nvm.seed_save(SaveKind::CdUnit, bytes);
            debug_assert!(seeded);
        }
        Self {
            rom,
            chip: Butch::default(),
            drive: Drive::new(discs, grid, speed),
            nvm,
        }
    }

    pub fn reset_at(&mut self, at: u64) {
        self.chip = Butch::default();
        self.drive.reset(at, false);
        self.nvm.reset();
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
