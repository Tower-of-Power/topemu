// SPDX-License-Identifier: MPL-2.0
//! Optional Atomiswave firmware boot with an empty cartridge slot. Provide the
//! unpacked `awbios` files in `TOP_ATOMISWAVE_FIRMWARE_DIR`. The recipe selects
//! the file by its hash.

use core::num::NonZeroU64;
use std::{
    env, fs,
    io::{self, Write},
};

use top_core::{Play, RunOutcome};
use top_holly::{
    bus_dma::Channel,
    sb::{SB_ISTNRM, normal},
};
use top_machine_arcade::{
    Arcade, ArcadeExt, ArcadeMachine, CabinetInput, CabinetSwitches, REGISTRY, assemble_regions,
    drivers::atomiswave::{AWBIOS, NO_CARTRIDGE},
};
use top_time::Time;

const FIRMWARE: &str = "TOP_ATOMISWAVE_FIRMWARE_DIR";
const MILLISECOND: u64 = 529_200_000;
/// The first read of the slot: 256 bytes of the program header.
const HEADER: core::ops::Range<usize> = 0x1_0000..0x1_0100;
/// Return address of the three-second wait after the firmware has drawn its
/// fatal cartridge error. No other path calls the wait from there.
const FATAL_ERROR_WAIT: u32 = 0x57A;

#[test]
fn firmware_reports_the_empty_slot() {
    let Some(directory) = env::var_os(FIRMWARE) else {
        writeln!(io::stderr(), "SKIP: {FIRMWARE} is not set").unwrap();
        return;
    };
    let files: Vec<(String, Vec<u8>)> = fs::read_dir(directory)
        .expect("read firmware directory")
        .map(|entry| entry.expect("firmware directory entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(path).expect("read firmware file"))
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let layout = REGISTRY.resolve(&AWBIOS).unwrap();
    let regions = assemble_regions(&layout, files.as_slice()).expect("the awbios set");

    // SW-2 on and Test held: neither opens a menu without a cartridge.
    for (dips, held) in [(1, 0), (3, CabinetSwitches::TEST)] {
        let mut system =
            Arcade::from_game(&NO_CARTRIDGE, &regions, &[dips], None, NonZeroU64::MIN).unwrap();
        let mut input = CabinetInput::IDLE;
        // Both coins at power-on skip the test of the main memory and the logo.
        // They also leave the display off, so this looks at the path taken.
        input.switches.bits = CabinetSwitches::COIN1 | CabinetSwitches::COIN2 | held;
        system.arcade_set_inputs(input).unwrap();
        let mut slot = system.slot();
        let target = Time::arcade(20 * MILLISECOND);
        assert_eq!(
            system.run_arcade_with_output(&mut Play, target, &mut slot, &mut ()),
            RunOutcome::Reached(target)
        );
        let ArcadeMachine::Atomiswave(cabinet) = system.machine() else {
            panic!("expected the Atomiswave");
        };
        let board = cabinet.board();
        assert_eq!(&board.main_ram().bytes()[HEADER], &[0xFF; 0x100]);
        assert!(!board.bus_dma().busy(Channel::Drive));
        assert_ne!(
            board.irq().read(SB_ISTNRM).unwrap() & (1 << normal::G1_DMA_DONE),
            0
        );
        let cpu = &board.sh4().cpu;
        assert_eq!(cpu.expevt, 0, "the firmware must not reset itself");
        assert_eq!(cpu.regs.pr & 0x1FFF_FFFF, FATAL_ERROR_WAIT);
    }
}
