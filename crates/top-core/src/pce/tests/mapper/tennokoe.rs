// SPDX-License-Identifier: MPL-2.0
use super::harness::*;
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
