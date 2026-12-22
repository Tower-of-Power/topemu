// SPDX-License-Identifier: MPL-2.0
//! Street Fighter II′ bank latch, board specification note 7.
//!
//! Pages `00`–`3F` are fixed. A write at physical `001FF0`–`001FFF` (page 00
//! only) latches the four low address bits, whatever the data, and pages
//! `40`–`7F` follow. `1FF0`–`1FF3` is documented; the other twelve strobes and
//! the four-bit latch are single-source (U-1646). Power and board reset select
//! bank 0.

use top_cart::pce::{CardPlan, PageTarget, sf2_source_page};

/// Values the latch can hold.
pub(super) const LATCHES: u8 = 16;

const SELECT: core::ops::RangeInclusive<usize> = 0x1ff0..=0x1fff;
const WINDOW: usize = 0x40;

#[derive(Default)]
pub(super) struct Sf2 {
    latch: u8,
}

impl Sf2 {
    pub const fn latch(&self) -> u8 {
        self.latch
    }

    pub const fn load(&mut self, latch: u8) {
        self.latch = latch;
    }

    pub const fn reset(&mut self) {
        self.latch = 0;
    }

    /// The plan shows latch 0; the window follows the live latch.
    pub fn target(&self, plan: &CardPlan, page: usize) -> PageTarget {
        match u8::try_from(page) {
            Ok(window) if page >= WINDOW => PageTarget::Rom(sf2_source_page(window, self.latch)),
            _ => plan.pages[page],
        }
    }

    pub fn write(&mut self, address: usize) {
        if SELECT.contains(&address) {
            self.latch = u8::try_from(address - *SELECT.start()).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_time::{PceTimebase as Grid, Time};

    use super::{super::PAGE, super::harness::*, *};
    use crate::{
        Play, RunOutcome,
        pce::{PceHostInput, PceMapper},
    };

    const PAGES: usize = 320;

    /// Each 512 KiB chunk carries its own number.
    fn chunk(page: usize) -> u8 {
        0xc0 | u8::try_from(page / 64).unwrap()
    }

    #[test]
    fn every_strobe_selects_its_bank_by_address() {
        // Select through page 00 mapped at $6000, then read page 40.
        let mut program = MAP_RAM.to_vec();
        program.extend([0xa9, 0x00, 0x53, 0x08]); // TAM #3: page 00 at $6000.
        program.extend(map_window(0x40));
        for latch in 0..16u8 {
            program.extend(store(0x5a, 0x7ff0 + u16::from(latch)));
            program.extend(copy(0x4000, 0x2000 + u16::from(latch)));
        }
        let rom = image(PAGES, chunk, &program);
        let mut sys = machine(PceMapper::Sf2, &rom);
        run(&mut sys);
        for latch in 0..16u32 {
            // Latch 4 reaches the fixed chunk, whose first byte is the program.
            let source = usize::from(sf2_source_page(0x40, u8::try_from(latch).unwrap()));
            assert_eq!(byte(&sys, 0x1f_0000 + latch), rom[source * PAGE], "{latch}");
        }
    }

    #[test]
    fn selector_is_write_only_and_page_zero_only() {
        let mut card = Sf2::default();
        for address in [0x1fef, 0x2000, 0x3ff1, 0x08_1ff1] {
            card.write(address);
            assert_eq!(card.latch(), 0, "{address:#x}");
        }
        card.write(0x1ff3);
        assert_eq!(card.latch(), 3);

        let mut program = MAP_RAM.to_vec();
        program.extend([0xa9, 0x00, 0x53, 0x08]);
        program.extend(copy(0x7ff2, 0x2000));
        let rom = image(PAGES, chunk, &program);
        let mut sys = machine(PceMapper::Sf2, &rom);
        run(&mut sys);
        assert_eq!(byte(&sys, 0x1f_0000), rom[0x1ff2]);
        assert_eq!(byte(&sys, 0x08_0000), chunk(64));
    }

    #[test]
    fn latch_resets_to_zero_and_survives_state() {
        let mut program = MAP_RAM.to_vec();
        program.extend([0xa9, 0x00, 0x53, 0x08]);
        program.extend(store(0, 0x7ff2));
        let rom = image(PAGES, chunk, &program);
        let mut sys = machine(PceMapper::Sf2, &rom);
        assert_eq!(byte(&sys, 0x08_0000), chunk(64));
        run(&mut sys);
        assert_eq!(byte(&sys, 0x08_0000), chunk(192));
        assert_eq!(byte(&sys, 0x0f_e000), chunk(255));

        let mut tools = sys.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
        let mut restored = machine(PceMapper::Sf2, &rom);
        restored.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(byte(&restored, 0x08_0000), chunk(192));

        // The reset leaves the program about to run again, so look right away.
        restored.pce_input(None, PceHostInput::Reset).unwrap();
        let next = Time::pce(END.edge + Grid::MASTER);
        assert_eq!(
            restored.run_pce(&mut Play, next, &mut ()),
            RunOutcome::Reached(next)
        );
        assert_eq!(byte(&restored, 0x08_0000), chunk(64));
    }
}
