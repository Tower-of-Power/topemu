// SPDX-License-Identifier: MPL-2.0
//! Populous card RAM, board specification note 8.
//!
//! 32 KiB of volatile RAM on pages `40`–`5F`, at offset
//! `((p - 0x40) % 4) * 0x2000 + o`, so pages 40 and 44 alias. The ROM keeps
//! its linear decode elsewhere. Capacity and aperture are single-source
//! (U-1645). Board reset clears it; the card has no battery.

use top_cart::pce::POPULOUS_RAM_LEN;
use top_state::{MemBlock, MemClass};

use super::{
    super::decode::{PortRead, PortWrite},
    PAGE, RAM, storage,
};

pub(super) struct Populous {
    ram: MemBlock,
}

impl Populous {
    pub fn new() -> Self {
        Self {
            ram: MemBlock::new(RAM, MemClass::Volatile, POPULOUS_RAM_LEN),
        }
    }

    pub fn peek(&self, bank: u8, offset: usize) -> PortRead {
        let index = usize::from(bank) * PAGE + offset;
        PortRead::stored(self.ram.bytes()[index], storage(RAM, index))
    }

    pub fn write(&mut self, bank: u8, offset: usize, data: u8) -> PortWrite {
        let index = usize::from(bank) * PAGE + offset;
        assert!(
            self.ram.write(index, &[data]),
            "the plan has four RAM banks"
        );
        PortWrite {
            storage: Some(storage(RAM, index)),
            pins: None,
        }
    }

    pub fn reset(&mut self) {
        assert!(
            self.ram.fill(0, POPULOUS_RAM_LEN, 0),
            "reset covers the fixed card RAM"
        );
    }

    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_time::{PceTimebase as Grid, Time};

    use super::super::harness::*;
    use crate::{
        Play, RunOutcome,
        pce::{PceHostInput, PceMapper},
    };

    /// 512 KiB with every page filled by its number.
    fn rom(program: &[u8]) -> alloc::vec::Vec<u8> {
        image(64, |page| u8::try_from(page).unwrap(), program)
    }

    #[test]
    fn ram_mirrors_every_four_pages_up_to_5f() {
        let mut program = MAP_RAM.to_vec();
        program.extend(map_window(0x40));
        program.extend(store(0x11, 0x4123));
        program.extend(map_window(0x41));
        program.extend(store(0x22, 0x4123));
        program.extend(map_window(0x5c));
        program.extend(copy(0x4123, 0x2000));
        program.extend(map_window(0x45));
        program.extend(copy(0x4123, 0x2001));
        program.extend(map_window(0x43));
        program.extend(copy(0x4123, 0x2002));
        program.extend(map_window(0x60));
        program.extend(store(0x33, 0x4000));
        program.extend(copy(0x4000, 0x2003));
        let mut sys = machine(PceMapper::Populous, &rom(&program));
        run(&mut sys);
        assert_eq!(byte(&sys, 0x1f_0000), 0x11);
        assert_eq!(byte(&sys, 0x1f_0001), 0x22);
        assert_eq!(byte(&sys, 0x1f_0002), 0);
        // Page 60 is ROM again: source page 32, and the write is dropped.
        assert_eq!(byte(&sys, 0x1f_0003), 32);
        // Physical page 5F is bank 3, page 59 bank 1.
        assert_eq!(byte(&sys, 0x0b_e123), 0);
        assert_eq!(byte(&sys, 0x0b_2123), 0x22);
    }

    #[test]
    fn ram_is_state_and_board_reset_clears_it() {
        let mut program = MAP_RAM.to_vec();
        program.extend(map_window(0x42));
        program.extend(store(0x99, 0x4000));
        let rom = rom(&program);
        let mut sys = machine(PceMapper::Populous, &rom);
        run(&mut sys);
        assert_eq!(byte(&sys, 0x08_4000), 0x99);

        let mut tools = sys.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
        let mut restored = machine(PceMapper::Populous, &rom);
        restored.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(byte(&restored, 0x08_4000), 0x99);

        restored.pce_input(None, PceHostInput::Reset).unwrap();
        let next = Time::pce(END.edge + Grid::MASTER);
        assert_eq!(
            restored.run_pce(&mut Play, next, &mut ()),
            RunOutcome::Reached(next)
        );
        assert_eq!(byte(&restored, 0x08_4000), 0);
    }
}
