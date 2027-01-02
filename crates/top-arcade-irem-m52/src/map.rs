// SPDX-License-Identifier: MPL-2.0
//! # Irem M52 family: common part of the address map
//!
//! ## Register / port map
//!
//! ```text
//! 0000–     R    program
//! 8000–cfff      video board, see its module
//! d000–d7ff W    A1–A0 = 0 sound command, 1 flip (bit 0) and coin meters
//! d000–d7ff R    A2–A0 = 0–2 contacts, 3 and 4 DIP switches
//! e000–     RW   work RAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Flip.** The bit is exclusive-or with DIP switch 2 bit 0, which is low
//!    when the switch asks for a flip. Alpha One has no such switch.
//! 2. The coin meters are decoded and go nowhere.
//! 3. **Mirrors.** The M52 repeats the ports up to d7ff. The source gives only
//!    the first address of each port for the other boards. Here all have the
//!    mirrors, and the known programs use the first addresses. Model choice.
//! 4. **Empty socket of Alpha One.** The first instructions of the program
//!    read 7107, after its last ROM, and continue only when bit 0 is low. The
//!    other branch enters data. So 7000–7fff reads as 0 on this board, see
//!    [U-6583](../../../docs/unknowns/U-6583-alpha-one-board.md). Other
//!    addresses without a device read as ff. Model choice.
//!
//! ## References
//!
//! - MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`, single-source:
//!   `src/mame/irem/m52.cpp:607-656`, `m57.cpp:376-391`,
//!   `m58.cpp:352-372`, `travrusa.cpp:441-460`.

use crate::{Hardware, Video, m52, m57, m58, travrusa};

/// 1 mirrors the picture. The video boards use the registers before it.
pub(crate) const FLIP: usize = 6;
pub(crate) const REGISTERS: usize = 7;

impl Hardware {
    pub(crate) fn read(&self, addr: usize) -> u8 {
        if let Some(&byte) = self.main.get(addr) {
            return byte;
        }
        match addr {
            0x7000..=0x7fff if self.video == Video::Alpha => 0,
            0x8000..=0xcfff => match self.video {
                Video::M52 | Video::Alpha => m52::read(self, addr),
                Video::M57 => m57::read(self, addr),
                Video::M58 => m58::read(self, addr),
                _ => travrusa::read(self, addr),
            },
            0xd000..=0xd7ff => match addr & 7 {
                port @ 0..=2 => !(self.regs.contacts[port] | self.tied[port]),
                bank @ 3..=4 => self.dips[bank - 3],
                _ => 0xff,
            },
            0xe000.. => self
                .work
                .bytes()
                .get(addr - 0xe000)
                .copied()
                .unwrap_or(0xff),
            _ => 0xff,
        }
    }

    /// Returns whether the byte is a sound command.
    pub(crate) fn write(&mut self, addr: usize, data: u8) -> bool {
        match addr {
            0x8000..=0xcfff => match self.video {
                Video::M52 | Video::Alpha => m52::write(self, addr, data),
                Video::M57 => m57::write(self, addr, data),
                Video::M58 => m58::write(self, addr, data),
                _ => travrusa::write(self, addr, data),
            },
            0xd000..=0xd7ff => match addr & 3 {
                0 => return true,
                1 if self.video == Video::Alpha => self.regs.video[FLIP] = data & 1,
                1 => self.regs.video[FLIP] = (data ^ !self.dips[1]) & 1,
                _ => {}
            },
            0xe000.. => {
                // Nothing answers after the end of the RAM.
                let _ = self.work.set(addr - 0xe000, data);
            }
            _ => {}
        }
        false
    }

    pub(crate) fn input(&self, port: usize) -> u8 {
        if self.video == Video::ShotRiderBootleg && port == 0x11 {
            0x88
        } else {
            0xff
        }
    }

    pub(crate) fn output(&mut self, port: usize, data: u8) {
        if matches!(self.video, Video::M52 | Video::Alpha) {
            m52::output(self, port, data);
        }
    }
}
