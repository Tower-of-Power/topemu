// SPDX-License-Identifier: MPL-2.0
//! The reads of `SPG_STATUS` and `SB_ISTNRM` that do not reach the board
//! (crate note 2) leave the state that they leave when each one reaches it. A
//! journal of the traffic asks for that, in the same executable.
mod common;

use core::num::NonZeroU64;

use common::{CORE, CORE_REGS, NOP, NORMAL, Program, RAM};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_machine_dc::run::{RunSinks, TrafficLog};
use top_machine_dc::{Dc, DcBlockRunner, DcExt};
use top_state::Scratch;
use top_time::Time;

/// Waits for the vertical sync and for the `VBlank` interrupt by turns, and
/// counts the fields in main memory.
fn waiting() -> Program {
    let mut program = Program::new();
    // Fields of 20 lines with 100 pixel clocks each, and the interrupt at line
    // 10.
    program
        .store(&[
            (CORE_REGS + 0x0D8, (19 << 16) | 99),
            (CORE_REGS + 0x0CC, (5 << 16) | 10),
        ])
        .set(1, NORMAL)
        .set(2, RAM)
        .set(3, CORE_REGS + 0x10C)
        .set(4, 1 << 13)
        .set(5, 1 << 3)
        .set(6, 0)
        .code(&[
            0x6032, // mov.l @r3,r0
            0x2048, // tst r4,r0
            0x89FC, // bt -4
            0x6012, // mov.l @r1,r0
            0x2058, // tst r5,r0
            0x89FC, // bt -4
            0x2152, // mov.l r5,@r1
            0x7601, // add #1,r6
            0x2262, // mov.l r6,@r2
            0xAFF5, // bra -11
            NOP,
        ]);
    program
}

fn file(system: &System<Dc>) -> Vec<u8> {
    let mut scratch = Scratch::new(system.machine().scalars());
    let (size, _) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    file
}

#[test]
fn polls_leave_the_state_of_a_run_in_which_each_one_reaches_the_board() {
    let start = || Dc::power_on(waiting().setup(ConsoleProfile::default()), NonZeroU64::MIN);
    let (mut each, mut reference, mut blocks) =
        (start().unwrap(), start().unwrap(), start().unwrap());
    let mut runner = DcBlockRunner::default();
    // Cuts inside the polls, between them and across several fields.
    for cut in [5_003, 5_004, 20_011, 41_999, 130_001] {
        let target = Time::dc(cut * CORE);

        let mut recovery = each.slot();
        let mut log = TrafficLog::default();
        log.history.gdrom.reset(1);
        let sinks = RunSinks {
            frame: &mut (),
            aux: None::<&mut ()>,
            traffic: Some(&mut log),
        };
        let mut unused = DcBlockRunner::default();
        let outcome =
            each.run_dc_blocks(&mut Play, target, &mut recovery, sinks, &mut unused, None);
        assert_eq!(outcome, RunOutcome::Reached(target));
        let expected = file(&each);

        let mut recovery = reference.slot();
        let outcome = reference.run_dc_with_output(&mut Play, target, &mut recovery, &mut ());
        assert_eq!(outcome, RunOutcome::Reached(target));
        assert!(file(&reference) == expected, "the reference loop at {cut}");

        let mut recovery = blocks.slot();
        let sinks = RunSinks {
            frame: &mut (),
            aux: None::<&mut ()>,
            traffic: None,
        };
        let outcome =
            blocks.run_dc_blocks(&mut Play, target, &mut recovery, sinks, &mut runner, None);
        assert_eq!(outcome, RunOutcome::Reached(target));
        assert!(file(&blocks) == expected, "the blocks at {cut}");
    }
    let fields = &each.machine().main_memory()[..4];
    assert!(u32::from_le_bytes(fields.try_into().unwrap()) >= 2);
}
