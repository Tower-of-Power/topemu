// SPDX-License-Identifier: MPL-2.0
//! Tennokoe 2 rear backup expansion, board specification notes 3 and 14.
//!
//! The 2 KiB battery RAM occupies F7:0000–07FF when enabled. A read of
//! 1803 closes the gate and a write to 1807 controls it via bit 7. The
//! control read leaves the data bus open. Power and board reset close the
//! gate without erasing RAM. The backup-only unit asserts the presence
//! strap and has no CD drive or work RAM (H6, U-1651).

use top_state::MemBlock;

use crate::{
    cd::{BRAM_START, BramState, PORT_START, new_bram, peek_ram, write_ram},
    port::{PortRead, PortWrite},
};

pub struct Tennokoe2 {
    pub ram: MemBlock,
    pub gate: BramState,
}

impl Tennokoe2 {
    pub fn new() -> Self {
        Self {
            ram: {
                let mut ram = new_bram(None);
                assert!(ram.write(5, &[0xa0]));
                ram
            },
            gate: BramState { locked: true },
        }
    }

    pub fn peek(&self, address: u32) -> PortRead {
        match address {
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                peek_ram(&self.ram, address - BRAM_START)
            }
            _ => PortRead::OPEN,
        }
    }

    pub fn read(&mut self, address: u32) -> PortRead {
        if address == PORT_START + 3 {
            self.gate.locked = true;
        }
        self.peek(address)
    }

    pub fn write(&mut self, address: u32, data: u8) -> PortWrite {
        match address {
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                return write_ram(&mut self.ram, address - BRAM_START, data);
            }
            address if address == PORT_START + 7 => self.gate.locked = data & 0x80 == 0,
            _ => {}
        }
        PortWrite::IGNORED
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_huc6280::Read;

    #[test]
    fn only_a_real_control_read_locks_and_data_survives() {
        let mut backup = Tennokoe2::new();
        assert!(backup.gate.locked);
        assert!(backup.write(BRAM_START, 0x54).storage.is_none());
        backup.write(PORT_START + 7, 0x80);
        assert_eq!(backup.peek(BRAM_START).value, Read::Driven(b'H'));
        backup.write(BRAM_START, 0x54);
        backup.peek(PORT_START + 3);
        assert_eq!(backup.peek(BRAM_START).value, Read::Driven(0x54));
        backup.read(PORT_START + 3);
        assert!(backup.gate.locked);
        assert!(backup.peek(BRAM_START).storage.is_none());
        backup.write(PORT_START + 7, 0x80);
        assert_eq!(backup.peek(BRAM_START).value, Read::Driven(0x54));
        assert!(backup.peek(BRAM_START + 0x800).storage.is_none());
    }
}
