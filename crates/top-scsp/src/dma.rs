// SPDX-License-Identifier: MPL-2.0
//! Internal DMA between the register file and sound RAM. See rule 15.

use top_state::{Stateful, file};

use crate::{SOUND_RAM_BYTES, Scsp, ScspState, interrupt, migrate_v4, reg};

pub(super) const EXECUTE: u16 = 1 << 12;
const TO_RAM: u16 = 1 << 13;
const GATE: u16 = 1 << 14;
const LENGTH: u16 = 0x0FFE;

// Only the programmed fields survive a write. No cut can see a busy DMA.
pub(super) const ADDRESS_BITS: u16 = 0xFFFE;
pub(super) const CONTROL_BITS: u16 = GATE | TO_RAM | LENGTH;

impl ScspState {
    pub(super) fn valid_dma(&self) -> bool {
        self.common_at(reg::DMEAL) & !ADDRESS_BITS == 0
            && self.common_at(reg::DMEAH) & !ADDRESS_BITS == 0
            && self.common_at(reg::DGATE) & !CONTROL_BITS == 0
    }
}

/// Version 5 had the same common register array but kept every written
/// bit. Its DEXE was inert, so restoring it must never issue a command.
pub(super) fn migrate_v5(prior: file::Prior<'_>, out: &mut ScspState) -> Result<(), file::Error> {
    prior.decode(
        &file::Schema {
            tag: Scsp::CHUNK,
            version: 5,
            previous: Some(migrate_v4),
        },
        out,
    )?;
    *out.common_mut(reg::DMEAL) &= ADDRESS_BITS;
    *out.common_mut(reg::DMEAH) &= ADDRESS_BITS;
    *out.common_mut(reg::DGATE) &= CONTROL_BITS;
    Ok(())
}

impl Scsp {
    pub(super) fn run_dma(&mut self) {
        let control = self.state.common_at(reg::DGATE);
        let high = self.state.common_at(reg::DMEAH);
        let ram = (u32::from(high & 0xF000) << 4) | u32::from(self.state.common_at(reg::DMEAL));
        let register = u32::from(high & 0x0FFE);
        let clear = control & GATE != 0;
        for offset in (0..u32::from(control & LENGTH)).step_by(2) {
            let port = (register + offset) & 0xFFE;
            if (reg::DMEAL..=reg::DGATE).contains(&port) {
                // Prohibited by the manual. Consume this word without
                // accessing the controller itself (U-4846).
                continue;
            }
            let at = ((ram + offset) & 0xF_FFFE) as usize;
            if control & TO_RAM != 0 {
                if at < SOUND_RAM_BYTES {
                    let value = if clear {
                        0
                    } else {
                        self.read(port).unwrap_or(0)
                    };
                    assert!(self.sound_ram.set16(at, value));
                }
            } else {
                let value = if clear || at >= SOUND_RAM_BYTES {
                    0
                } else {
                    let bytes = self.sound_ram();
                    u16::from_be_bytes([bytes[at], bytes[at + 1]])
                };
                self.write_register(port, value, u16::MAX);
            }
        }
        self.state.raise(interrupt::DMA_END);
    }
}
