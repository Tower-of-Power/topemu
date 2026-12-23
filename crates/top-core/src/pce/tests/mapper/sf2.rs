// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_time::{PceTimebase as Grid, Time};

use top_cart::pce::sf2_source_page;

use super::harness::*;
use crate::{
    Play, RunOutcome,
    pce::{PceHostInput, PceMapper, mapper::PAGE},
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
fn selector_is_write_only() {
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
