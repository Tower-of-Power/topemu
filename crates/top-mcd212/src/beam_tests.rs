// SPDX-License-Identifier: MPL-2.0
//! Tests of the line counters and of the control programs run by them.

use crate::Mcd212;
use crate::beam::{Beam, Line};
use crate::regs::{self, Channel};
use crate::timing::{CRYSTAL_28_HZ, CRYSTAL_30_60HZ_HZ, CRYSTAL_30_HZ, Raster};
use top_state::Stateful;

const STOP: u32 = 0;
const NOP: u32 = 0x1000_0000;
const INTERRUPT: u32 = 0x6000_0000;
const DCR1: u32 = 0x004f_fff2;
const DCR2: u32 = 0x004f_ffe2;
const CSR1W: u32 = 0x004f_fff0;
const RUN_BOTH: u16 = regs::DCR_DE | regs::DCR_IC | regs::DCR_DC;

/// A backdrop load, easy to observe. Channel 1 owns the register.
const fn backdrop(color: u32) -> u32 {
    0xd800_0000 | color
}

fn chip(dcr1: u16) -> Mcd212 {
    let mut chip = Mcd212::new();
    chip.write_word(DCR1, dcr1);
    chip
}

/// Runs to the start of the next line.
fn step(chip: &mut Mcd212, memory: impl FnMut(Channel, u32) -> u32) -> Line {
    let left = chip.clk_to_line();
    chip.advance(left, memory).expect("a line starts")
}

/// Runs until `line` starts, serving `memory` to both channels.
fn run_to(chip: &mut Mcd212, line: Line, mut memory: impl FnMut(Channel, u32) -> u32) {
    for _ in 0..1000 {
        if step(chip, &mut memory) == line {
            return;
        }
    }
    panic!("{line:?} never starts");
}

const FIELD: Line = Line::Retrace { field_start: true };

/// CLK periods, retrace lines and active lines of the next whole field.
fn measure(chip: &mut Mcd212) -> (u32, u32, u32) {
    let (mut clk, mut retrace, mut active) = (0, 0, 0);
    loop {
        match chip.line() {
            Line::Retrace { .. } => retrace += 1,
            Line::Active(row) => {
                assert_eq!(row, active);
                active += 1;
            }
        }
        clk += chip.clk_to_line();
        if step(chip, |_, _| STOP) == FIELD {
            return (clk, retrace, active);
        }
    }
}

#[test]
fn field_and_line_lengths_per_format() {
    use regs::{CSR1W_ST, DCR_CF, DCR_FD, DCR_SM};
    // DCR1, CSR1W, CLK per line, active lines, retrace before odd and even.
    let formats = [
        (0, 0, 1792, 280, [32, 32]),
        (DCR_CF, 0, 1920, 280, [32, 32]),
        (DCR_CF, CSR1W_ST, 1920, 240, [72, 72]),
        (DCR_CF | DCR_SM, 0, 1920, 280, [32, 33]),
        (DCR_CF | DCR_SM, CSR1W_ST, 1920, 240, [72, 73]),
        (DCR_CF | DCR_FD, 0, 1920, 240, [22, 22]),
        // ST changes the height at 50 Hz only.
        (DCR_CF | DCR_FD, CSR1W_ST, 1920, 240, [22, 22]),
        (DCR_CF | DCR_FD | DCR_SM, 0, 1920, 240, [22, 23]),
        (DCR_FD | DCR_SM, 0, 1792, 240, [22, 23]),
    ];
    for (dcr, csr, line, active, retrace) in formats {
        let mut chip = chip(dcr);
        chip.write_word(CSR1W, csr);
        run_to(&mut chip, FIELD, |_, _| STOP);
        for _ in 0..2 {
            let odd = chip.peek_status(Channel::One) & regs::CSR1R_PA != 0;
            let blank = retrace[usize::from(!odd)];
            assert_eq!(
                measure(&mut chip),
                ((blank + active) * line, blank, active),
                "{dcr:04x} {csr:04x} odd {odd}"
            );
        }
    }
}

#[test]
fn two_interlaced_fields_last_as_long_as_two_nominal_ones() {
    for fd in [false, true] {
        let raster = Raster {
            cf: true,
            fd,
            sm: true,
            st: false,
        };
        let whole = (raster.lines_in_field(true) + raster.lines_in_field(false)) * 1920;
        assert_eq!(whole, raster.clk_per_field() * 2);
    }
}

#[test]
fn field_rates_are_exact_ratios() {
    let rate = |crystal: (u64, u64), dcr: u16, numerator: u64, denominator: u64| {
        let clk = u64::from(Raster::from_registers(dcr, 0).clk_per_field());
        assert_eq!(crystal.0 * denominator, numerator * crystal.1 * clk);
    };
    let (cf, fd, sm) = (regs::DCR_CF, regs::DCR_FD, regs::DCR_SM);
    // 50 Hz and 60000/1001 Hz with interlace.
    rate(CRYSTAL_28_HZ, sm, 50, 1);
    rate(CRYSTAL_30_HZ, cf | sm, 50, 1);
    rate(CRYSTAL_30_60HZ_HZ, cf | fd | sm, 60_000, 1001);
    // Without interlace the field is half a line shorter.
    rate(CRYSTAL_30_HZ, cf, 15_625, 312);
}

#[test]
fn status_follows_the_counters() {
    let mut chip = chip(regs::DCR_CF);
    assert_eq!(chip.read_status(Channel::One), 0);
    run_to(&mut chip, Line::Active(0), |_, _| STOP);
    assert_eq!(chip.read_status(Channel::One), regs::CSR1R_DA);
    run_to(&mut chip, Line::Active(279), |_, _| STOP);
    let left = chip.clk_to_line();
    assert_eq!(chip.advance(left - 1, |_, _| STOP), None);
    // DA stays high to the end of the last active line.
    assert_eq!(chip.read_status(Channel::One), regs::CSR1R_DA);
    assert_eq!(chip.clk_to_line(), 1);
    assert_eq!(chip.advance(1, |_, _| STOP), Some(FIELD));
    assert_eq!(chip.read_status(Channel::One), regs::CSR1R_PA);
    run_to(&mut chip, FIELD, |_, _| STOP);
    assert_eq!(chip.read_status(Channel::One), 0);
}

#[test]
fn the_end_of_a_field_is_known_ahead() {
    use regs::{DCR_CF, DCR_FD, DCR_SM};
    for dcr in [0, DCR_CF, DCR_CF | DCR_FD, DCR_CF | DCR_SM, DCR_FD | DCR_SM] {
        let mut chip = chip(dcr);
        chip.advance(100, |_, _| STOP);
        for _ in 0..4 {
            let (expected, following) = (chip.clk_to_field(), chip.clk_in_next_field());
            let mut clk = 0;
            loop {
                let left = chip.clk_to_line();
                clk += left;
                if chip.advance(left, |_, _| STOP) == Some(FIELD) {
                    break;
                }
            }
            assert_eq!(clk, expected);
            assert_eq!(chip.clk_to_field(), following);
        }
    }
}

#[test]
#[should_panic(expected = "one line at a time")]
fn advancing_past_a_line_is_a_caller_error() {
    chip(0).advance(1793, |_, _| STOP);
}

#[test]
fn a_shorter_format_never_stalls_the_counters() {
    let mut chip = chip(regs::DCR_CF);
    chip.advance(1900, |_, _| STOP);
    chip.write_word(DCR1, 0);
    assert_eq!(chip.clk_to_line(), 1);
    // Line 290 exists at 50 Hz only.
    run_to(&mut chip, Line::Active(258), |_, _| STOP);
    chip.write_word(DCR1, regs::DCR_FD);
    assert_eq!(step(&mut chip, |_, _| STOP), FIELD);
}

#[test]
fn field_program_start_addresses() {
    let first_reads = |dcr1: u16| {
        let mut chip = chip(dcr1 | regs::DCR_DE | regs::DCR_IC);
        chip.write_word(DCR2, regs::DCR_IC);
        [(); 2].map(|()| {
            let mut reads = [0; 2];
            run_to(&mut chip, FIELD, |channel, address| {
                reads[channel.index()] = address;
                STOP
            });
            (chip.peek_status(Channel::One) & regs::CSR1R_PA != 0, reads)
        })
    };
    let odd = (true, [0x00_0400, 0x20_0400]);
    assert_eq!(first_reads(0), [odd, (false, odd.1)]);
    assert_eq!(
        first_reads(regs::DCR_SM),
        [odd, (false, [0x00_0404, 0x20_0404])]
    );
}

#[test]
fn field_program_runs_one_instruction_per_sixteen_clk() {
    use regs::{DCR_CF, DCR_FD};
    // The datasheet's own example: 2640 fetches in 22 lines.
    for (dcr, expected) in [(DCR_CF | DCR_FD, 2640), (DCR_CF, 3840), (0, 32 * 112)] {
        let mut chip = chip(dcr | regs::DCR_DE | regs::DCR_IC);
        let mut reads = 0;
        let mut last = 0;
        run_to(&mut chip, FIELD, |_, address| {
            reads += 1;
            last = address;
            NOP
        });
        run_to(&mut chip, Line::Active(0), |channel, address| {
            assert_eq!(channel, Channel::One);
            assert_eq!(address, last + 4);
            reads += 1;
            last = address;
            NOP
        });
        assert_eq!(reads, expected);
        assert_eq!(last, 0x400 + (expected - 1) * 4);
    }
}

#[test]
fn field_program_jumps_and_stops() {
    let program = |stop: u32| {
        let mut chip = chip(regs::DCR_DE | regs::DCR_IC);
        chip.write_word(0x004f_fff4, 0x1234);
        let mut reads = 0;
        run_to(&mut chip, FIELD, |_, address| {
            reads += 1;
            match address {
                0x400 => 0x4000_8000,
                0x8000 => backdrop(5),
                0x8004 => stop,
                _ => panic!("{address:06x} is not part of the program"),
            }
        });
        (chip, reads)
    };
    let (chip, reads) = program(STOP);
    assert_eq!((chip.state().backdrop(), reads), (5, 3));
    // The jump leaves the display pointer alone.
    assert_eq!(chip.state().channel(Channel::One).video_start(), 0x1234);
    let (chip, reads) = program(0x5003_4568);
    assert_eq!(reads, 3);
    assert_eq!(chip.state().channel(Channel::One).video_start(), 0x03_4568);
    let (chip, reads) = program(0x3000_9000);
    assert_eq!(reads, 3);
    assert_eq!(chip.state().channel(Channel::One).dca_pointer(), 0x9000);
}

#[test]
fn a_stopped_field_program_restarts_with_the_next_field() {
    let mut chip = chip(regs::DCR_DE | regs::DCR_IC);
    let mut reads = 0;
    for _ in 0..3 {
        run_to(&mut chip, Line::Active(0), |_, _| {
            reads += 1;
            STOP
        });
    }
    // The display was enabled after the first field had started.
    assert_eq!(reads, 2);
}

/// Addresses read by channel 1 on the first `lines` active lines, with the
/// DCA at `0x1000`.
fn line_program(
    dcr1: u16,
    lines: u32,
    memory: impl Fn(u32) -> u32,
) -> (Mcd212, [[u32; 16]; 4], [usize; 4]) {
    let mut chip = chip(dcr1 | RUN_BOTH);
    chip.write_word(0x004f_fffa, 0x1000);
    run_to(&mut chip, FIELD, |_, _| STOP);
    let mut reads = [[0; 16]; 4];
    let mut counts = [0; 4];
    let mut row = 0;
    while row < lines as usize {
        let line = step(&mut chip, |_, address| {
            reads[row][counts[row]] = address;
            counts[row] += 1;
            memory(address)
        });
        if matches!(line, Line::Active(_)) {
            row += 1;
        }
    }
    (chip, reads, counts)
}

#[test]
fn line_program_length_and_step() {
    for (dcr1, length) in [(regs::DCR_CF, 16), (0, 8)] {
        let (_, reads, counts) = line_program(dcr1, 4, |_| NOP);
        assert_eq!(counts, [length; 4]);
        for (row, base) in reads.iter().zip([0x1000, 0x1040, 0x1080, 0x10c0]) {
            for (&address, offset) in row[..length].iter().zip((0..).step_by(4)) {
                assert_eq!(address, base + offset);
            }
        }
    }
}

#[test]
fn line_program_stop_and_pointer_reload() {
    let (chip, reads, counts) = line_program(regs::DCR_CF, 4, |address| match address {
        // Reload without stop does nothing in the DCA.
        0x1000 => 0x2000_7000,
        0x1040 => 0x3000_2000,
        0x2000 => 0x4000_5678,
        0x2004 => 0x5000_9abc,
        _ => STOP,
    });
    assert_eq!(counts, [2, 1, 2, 1]);
    assert_eq!(
        reads.map(|row| row[0]),
        [0x1000, 0x1040, 0x2000, 0x2040],
        "a stop ends the row only, and a reload replaces the step"
    );
    assert_eq!(chip.state().channel(Channel::One).video_start(), 0x9abc);
    // The register holds the start of the next field's table.
    assert_eq!(chip.state().channel(Channel::One).dca_pointer(), 0x2000);
}

#[test]
fn the_first_row_acts_on_the_first_active_line() {
    let (chip, ..) = line_program(0, 1, |address| match address {
        0x1000 => backdrop(9),
        _ => STOP,
    });
    assert_eq!(chip.line(), Line::Active(0));
    assert_eq!(chip.state().backdrop(), 9);
}

#[test]
fn channel_one_wins_a_shared_register() {
    let mut chip = chip(RUN_BOTH);
    chip.write_word(DCR2, regs::DCR_IC | regs::DCR_DC);
    run_to(&mut chip, Line::Active(0), |_, _| STOP);
    step(&mut chip, |channel, _| match channel {
        Channel::One => 0xd000_0001,
        Channel::Two => 0xd000_0002,
    });
    assert_eq!(chip.state().matte(0), 1);
}

#[test]
fn both_programs_raise_the_interrupt_and_the_read_clears_it() {
    let mut chip = chip(RUN_BOTH);
    chip.write_word(DCR2, regs::DCR_IC);
    // Channel 2 in the ICA.
    run_to(&mut chip, FIELD, |channel, address| {
        match (channel, address) {
            (Channel::Two, 0x20_0400) => INTERRUPT,
            _ => STOP,
        }
    });
    assert!(chip.interrupt());
    assert_eq!(chip.read_status(Channel::Two), regs::CSR2R_IT2);
    assert!(!chip.interrupt());
    // Channel 1 in the DCA.
    run_to(&mut chip, Line::Active(0), |_, _| STOP);
    assert!(!chip.interrupt());
    step(
        &mut chip,
        |_, address| {
            if address == 0x40 { INTERRUPT } else { STOP }
        },
    );
    assert!(chip.interrupt());
    chip.flag_bus_error();
    assert_eq!(
        chip.read_status(Channel::Two),
        regs::CSR2R_IT1 | regs::CSR2R_BE
    );
    assert_eq!(chip.read_status(Channel::Two), 0);
}

#[test]
fn a_saved_raster_continues_where_it_was() {
    let mut original = chip(RUN_BOTH | regs::DCR_CF);
    run_to(&mut original, FIELD, |_, _| NOP);
    original.advance(700, |_, _| NOP);
    let mut saved = *original.state();
    original.save_scalars(&mut saved);
    Mcd212::validate(&saved, &()).expect("a reachable state");
    let mut copy = Mcd212::new();
    copy.load_scalars(&saved);
    for _ in 0..400 {
        assert_eq!(copy.clk_to_line(), original.clk_to_line());
        let (mut left, mut right) = (0, 0);
        let a = step(&mut original, |_, address| {
            left += address;
            NOP
        });
        let b = step(&mut copy, |_, address| {
            right += address;
            NOP
        });
        assert_eq!((a, left), (b, right));
    }
    assert_eq!(copy.state(), original.state());
}

#[test]
fn reset_restarts_the_raster() {
    let mut chip = chip(RUN_BOTH);
    run_to(&mut chip, FIELD, |_, _| NOP);
    chip.advance(100, |_, _| NOP);
    chip.reset();
    assert_eq!(chip.state().beam, Beam::START);
    assert_eq!(chip.clk_to_line(), 1792);
    assert_eq!(chip.line(), FIELD);
}
