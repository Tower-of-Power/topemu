// SPDX-License-Identifier: MPL-2.0
//! Tennokoe Bank card, board specification note 14.
//!
//! Pages 40–47 alias the same 8 KiB. Writes at offset zero in pages
//! 78–7F control access (nonzero opens, zero closes). Closed reads drive
//! FF. Reset closes the gate and retains SRAM. Box 4 is seeded from ROM
//! bytes 8800–8FFF on first use. These are the single-source M6 defaults
//! from the board's reference list (U-1647).

use top_state::{MemBlock, MemClass, MemId};

use super::{
    super::{
        cd::board::{peek_ram, write_ram},
        decode::{PortRead, PortWrite},
    },
    PAGE, PATH,
};

pub(in crate::pce) const RAM: MemId = MemId { path: PATH, key: 2 };

pub(super) struct Tennokoe {
    pub ram: MemBlock,
    pub open: bool,
}

impl Tennokoe {
    pub fn new(rom: &[u8]) -> Self {
        let mut ram = MemBlock::new(RAM, MemClass::Durable, PAGE);
        assert!(ram.fill(0, PAGE, 0xff));
        if let Some(seed) = rom.get(0x8800..0x9000) {
            assert!(ram.write(0x1800, seed));
        }
        Self { ram, open: false }
    }

    pub fn peek(&self, offset: u32) -> PortRead {
        if self.open {
            peek_ram(&self.ram, offset)
        } else {
            PortRead::driven(0xff)
        }
    }

    pub fn write(&mut self, address: usize, data: u8) -> PortWrite {
        match (address / PAGE, address % PAGE) {
            (0x78..=0x7f, 0) => self.open = data != 0,
            (0x40..=0x47, offset) if self.open => {
                return write_ram(
                    &mut self.ram,
                    u32::try_from(offset).expect("8 KiB page offset"),
                    data,
                );
            }
            _ => {}
        }
        PortWrite::IGNORED
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness::*;
    use crate::pce::{PceMapper, PceSaveStore};

    #[test]
    fn seed_gate_and_aliases() {
        let mut program = MAP_RAM.to_vec();
        program.extend(map_window(0x40));
        program.extend(store(0xaa, 0x4100)); // Ignored while closed.
        program.extend(copy(0x4100, 0x2000));
        program.extend(map_window(0x7f));
        program.extend(store(1, 0x4000)); // Enable.
        program.extend(map_window(0x47));
        program.extend(copy(0x4100, 0x2001));
        program.extend(store(0x73, 0x4100));
        program.extend(map_window(0x40));
        program.extend(copy(0x4100, 0x2002));
        program.extend(map_window(0x78));
        program.extend(store(0, 0x4000)); // Disable.
        let rom = image(5, |page| u8::try_from(page).unwrap(), &program);
        let mut sys = machine(PceMapper::TennokoeBank, &rom);
        run(&mut sys);
        assert_eq!(byte(&sys, 0x1f_0000), 0xff);
        assert_eq!(byte(&sys, 0x1f_0001), 0xff);
        assert_eq!(byte(&sys, 0x1f_0002), 0x73);
        assert_eq!(byte(&sys, 0x08_0100), 0xff);
        let ram = sys.pce_save_image(PceSaveStore::TennokoeBank).unwrap();
        assert_eq!(ram[0x100], 0x73);
        assert_eq!(&ram[0x1800..], &[4; 0x800]);
    }
}
