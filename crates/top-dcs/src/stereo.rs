// SPDX-License-Identifier: MPL-2.0
//! ROM DCS2 external word selects. See the register map in the crate root.
use super::DcsBoard;

// The new population keeps its four memory-mapped control words in the
// block after the two SRAMs. No change to mono block sizes or scalar IDs.
const PM: usize = 0x4000 * 2;
const SDRC: usize = PM + 0x3800 * 3;
const OUTPUT: usize = SDRC + 6;
pub(super) const BYTES: usize = OUTPUT + 2;

impl DcsBoard {
    pub(super) fn clear_controls(&mut self) {
        self.store(SDRC, &[0; 8]);
    }

    pub(super) fn stereo_rom(&self, size: usize, offset: u16) -> u16 {
        let page = usize::from(self.bank());
        let at = (page * size + usize::from(offset)) * 2;
        u16::from_le_bytes([
            self.rom.get(at).copied().unwrap_or(0xff),
            self.rom.get(at + 1).copied().unwrap_or(0xff),
        ])
    }

    fn overlay(&self, address: u16) -> Option<u16> {
        let select = self.pair(SDRC);
        let base = match select & 0x23 {
            0x20 => 0,
            0x21 => 0x3000,
            0x22 => 0x3400,
            _ => return None,
        };
        let size = if base == 0 || select & 0x10 != 0 {
            1024
        } else {
            4096
        };
        let offset = address.checked_sub(base)?;
        (usize::from(offset) < size).then(|| self.stereo_rom(size, offset))
    }

    fn data_offset(&self, address: u16) -> Option<usize> {
        let select = self.pair(SDRC);
        if select & 0x800 == 0 || !(0x800..=0x37ff).contains(&address) {
            return None;
        }
        let mut word = usize::from(address) - 0x800;
        if select & 0x1000 != 0 {
            match word {
                0..=0xfff => return None,
                0x1000..=0x1fff => word += 0x2000,
                _ => {}
            }
        }
        Some(word * 2)
    }

    pub(super) fn stereo_dm(&self, address: u16) -> u16 {
        match address {
            0x400 => self.state.command.unwrap_or(0xffff),
            0x402 => self.pair(OUTPUT),
            0x403 => (u16::from(self.irq2()) << 7) | (u16::from(!self.output_full()) << 6) | 0x08,
            0x480 => self.pair(SDRC),
            0x481 => self.pair(SDRC + 2),
            0x482 => self.bank(),
            0x483 => self.pair(SDRC + 4),
            _ => self
                .overlay(address)
                .or_else(|| self.data_offset(address).map(|pos| self.pair(pos)))
                .unwrap_or(0xffff),
        }
    }

    pub(super) fn stereo_write_dm(&mut self, address: u16, value: u16) {
        let bytes = value.to_be_bytes();
        match address {
            0x400 => self.state.command = None,
            0x401 => self.state.reply = Some(value),
            0x402 => self.store(OUTPUT, &bytes),
            0x480 => self.store(SDRC, &bytes),
            0x481 => self.store(SDRC + 2, &bytes),
            0x482 => self.state.bank = value & 0x1fff,
            0x483 => self.store(SDRC + 4, &bytes),
            _ => {
                if let Some(pos) = self.data_offset(address) {
                    self.store(pos, &bytes);
                }
            }
        }
    }

    fn program_offset(&self, address: u16) -> Option<usize> {
        (self.pair(SDRC) & 0x800 != 0 && address >= 0x800)
            .then(|| PM + 3 * usize::from(address - 0x800))
    }

    pub(super) fn stereo_pm(&self, address: u16) -> u32 {
        self.program_offset(address).map_or(0xff_ffff, |pos| {
            (u32::from(self.pair(pos)) << 8) | u32::from(self.storage.bytes()[pos + 2])
        })
    }

    pub(super) fn stereo_write_pm(&mut self, address: u16, value: u32) {
        if let Some(pos) = self.program_offset(address) {
            self.store(pos, &value.to_be_bytes()[1..]);
        }
    }
}
