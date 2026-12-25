// SPDX-License-Identifier: MPL-2.0
//! The PIF against references 6 and 19 of the crate header: the commands of
//! the boot ROM, the reset button, the frame and the challenge.

use top_joybus::{Answer, Request};
use top_n64::board::{Board, ProcessorBus};
use top_n64::boot::{Refusal, START_BYTES, full};
use top_n64::clock::RCP_HZ;
use top_n64::mi::Source;
use top_n64::pi::CartridgeBus;
use top_n64::pif::{BOOT_CYCLES, Cic, Failure, Phase, Pif, RESET_CYCLES};
use top_n64::ram::Ram;
use top_n64::si::Activity;
use top_vr4300::{Cpu, Step};

/// The checksum of the 6102 (`doc-verified` \[6]).
const SUM: [u8; 6] = [0xa5, 0x36, 0xc0, 0xf1, 0xd8, 0x59];

fn command(pif: &mut Pif, byte: u8) {
    pif.ram[0x3f] = byte;
    pif.written();
}

/// A console whose program runs.
fn running(cic: Cic) -> Pif {
    let mut pif = Pif::default();
    pif.power_on_checked(cic);
    command(&mut pif, 0x08);
    assert_eq!(pif.phase(), Phase::Running);
    assert_eq!(pif.ram[0x3f], 0);
    pif
}

#[test]
fn the_commands_of_the_boot_rom() {
    let mut pif = Pif::default();
    pif.power_on(Some(Cic::Nus6102));
    assert!(pif.boot_rom_visible());
    // No disk drive, power on, PIF version, the seed twice.
    assert_eq!(pif.ram[0x24..0x28], [0, 0x04, 0x3f, 0x3f]);

    // A command out of its turn waits in the command byte.
    command(&mut pif, 0x40);
    assert_eq!((pif.phase(), pif.ram[0x3f]), (Phase::Lockout, 0x40));
    command(&mut pif, 0x10);
    assert!(!pif.boot_rom_visible());

    pif.ram[0x32..0x38].copy_from_slice(&SUM);
    command(&mut pif, 0x30);
    assert_eq!(pif.ram[0x3f], 0xb0);
    // Both the word about the cartridge and the checksum are gone.
    assert_eq!(pif.ram[..0x3f], [0; 0x3f]);

    command(&mut pif, 0x40);
    assert_eq!((pif.phase(), pif.ram[0x3f]), (Phase::Program, 0));
    let mut other = Pif::default();
    other.power_on_checked(Cic::Nus6102);
    assert_eq!(pif, other);

    // All commands at once are done one after the other.
    pif.power_on(Some(Cic::Nus6102));
    pif.ram[0x32..0x38].copy_from_slice(&SUM);
    command(&mut pif, 0x78);
    assert_eq!((pif.phase(), pif.ram[0x3f]), (Phase::Running, 0));
}

#[test]
fn what_stops_the_processor() {
    let mut board = Board::new(false);
    board.pif.power_on(None);
    assert_eq!(board.pif.failure(), Some(Failure::NoChip));
    assert!(board.stopped());

    board.pif.power_on(Some(Cic::Nus6103));
    assert!(!board.stopped());
    board.pif.ram[0x32..0x38].copy_from_slice(&SUM);
    command(&mut board.pif, 0x70);
    assert_eq!(board.pif.failure(), Some(Failure::WrongBootCode));
    assert!(board.stopped());

    board.pif.power_on_checked(Cic::Nus6103);
    assert_eq!(board.pif.next_event(), Some(BOOT_CYCLES));
    assert_eq!(u64::from(BOOT_CYCLES), 5 * RCP_HZ);
    assert!(!board.pif.pass(BOOT_CYCLES - 1));
    assert!(!board.stopped());
    assert!(!board.pif.pass(1));
    assert_eq!(board.pif.failure(), Some(Failure::BootTimeout));
    assert_eq!(board.pif.next_event(), None);
}

#[test]
fn the_reset_button() {
    // A press before the end of the boot phase is lost, also when the player
    // goes on holding the button.
    let mut pif = Pif::default();
    pif.power_on_checked(Cic::Nus6102);
    pif.press();
    command(&mut pif, 0x08);
    pif.press();
    assert_eq!(pif.phase(), Phase::Running);
    assert!(!pif.release());

    // What the program leaves in the places that the PIF uses.
    pif.ram[0x24..0x28].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    pif.ram[0x32..0x38].copy_from_slice(&[0x55; 6]);
    pif.press();
    assert!(pif.reset_warning());
    assert_eq!(pif.ram[0x3f], 0x80);
    assert_eq!(u64::from(RESET_CYCLES), RCP_HZ / 2);
    assert!(!pif.pass(RESET_CYCLES));
    assert_eq!(pif.next_event(), None);
    assert!(pif.release());

    assert!(pif.boot_rom_visible());
    assert!(!pif.reset_warning());
    // The upper half of the second byte stays. The reset bit is set.
    assert_eq!(pif.ram[0x24..0x28], [0x11, 0x26, 0x3f, 0x3f]);
    assert_eq!(pif.ram[0x32..0x38], [0; 6]);
    pif.ram[0x32..0x38].copy_from_slice(&SUM);
    command(&mut pif, 0x70);
    assert_eq!(pif.phase(), Phase::Program);
    // The second command gave the old bytes back.
    assert_eq!(pif.ram[0x24..0x28], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(pif.ram[0x32..0x38], [0x55; 6]);

    // A short press: the reset comes when the time is over.
    command(&mut pif, 0x08);
    pif.press();
    assert!(!pif.release());
    assert!(!pif.pass(RESET_CYCLES - 1));
    assert_eq!(pif.next_event(), Some(1));
    assert!(pif.pass(1));
}

#[test]
fn warm_boot_checked_completes_handshake_and_preserves_ram() {
    let mut pif = running(Cic::Nus6102);
    // Calling outside `Phase::Lockout` does nothing.
    assert!(!pif.warm_boot_checked());
    assert_eq!(pif.phase(), Phase::Running);

    pif.ram[0x00] = 0xab;
    pif.ram[0x24..0x28].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    pif.ram[0x32..0x38].copy_from_slice(&[0x55; 6]);
    pif.ram[0x3e] = 0xcd;

    pif.press();
    assert!(!pif.release());
    assert!(pif.pass(RESET_CYCLES));
    assert_eq!(pif.phase(), Phase::Lockout);
    assert_eq!(pif.ram[0x24..0x28], [0x11, 0x26, 0x3f, 0x3f]);

    assert!(pif.warm_boot_checked());
    assert_eq!(pif.phase(), Phase::Program);
    assert_eq!(pif.next_event(), Some(BOOT_CYCLES));
    assert!(!pif.boot_rom_visible());
    assert_eq!(pif.ram[0x00], 0xab);
    assert_eq!(pif.ram[0x24..0x28], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(pif.ram[0x32..0x38], [0x55; 6]);
    assert_eq!(pif.ram[0x3e], 0xcd);
    assert_eq!(pif.ram[0x3f], 0);

    // A second warm reset still reports reset and preserves the bytes.
    command(&mut pif, 0x08);
    pif.press();
    assert!(!pif.release());
    assert!(pif.pass(RESET_CYCLES));
    assert!(pif.warm_boot_checked());
    assert_eq!(pif.phase(), Phase::Program);
    assert_eq!(pif.ram[0x24..0x28], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(pif.ram[0x32..0x38], [0x55; 6]);
    assert_eq!(pif.ram[0x3f], 0);
}

#[test]
fn a_frame_runs_at_each_block_read() {
    let mut board = Board::new(false);
    // Without this the main memory does not answer.
    board.ram.boot();
    board.pif = running(Cic::Nus6102);
    let mut frame = [0; 64];
    frame[..8].copy_from_slice(&[0xff, 1, 4, 1, 0xff, 0xff, 0xff, 0xff]);
    frame[8] = 0xfe;
    frame[63] = 1;
    board.ram.write(0x100, &frame);
    board.write_device(0x0480_0000, 0x100);
    board.write_device(0x0480_0010, 0);
    assert_eq!(board.si.activity(), Activity::ToPif);
    board.finish_serial(|_, _, _| unreachable!("a write only parses the frame"));
    assert_eq!(board.pif.ram[63], 0);

    for buttons in [0x80, 0x40] {
        board.write_device(0x0480_0004, 0);
        board.finish_serial(|channel, request, reply| {
            assert_eq!((channel, request), (0, Request::Command(&[1])));
            reply[..4].copy_from_slice(&[buttons, 0, 1, 2]);
            Answer::Bytes(4)
        });
        assert!(board.mi.pending(Source::Si));
        let mut read = [0; 8];
        board.ram.read(0x100, &mut read);
        assert_eq!(read, [0xff, 1, 4, 1, buttons, 0, 1, 2]);
    }
}

#[test]
fn a_challenge_replaces_the_frame() {
    let mut pif = running(Cic::Nus6105);
    pif.ram[..7].copy_from_slice(&[1, 4, 1, 0, 0, 0, 0]);
    pif.ram[7] = 0xfe;
    command(&mut pif, 1);
    // The first vector of tests/boot.rs.
    pif.ram[0x2e] = 0x0f;
    pif.ram[0x2f] = 0x0f;
    for (byte, value) in pif.ram[0x30..0x3f].iter_mut().zip(0..) {
        *byte = value;
    }
    command(&mut pif, 2);
    assert_eq!(pif.ram[0x3f], 2);
    pif.before_block_read(|_, _, _| unreachable!("no frame runs"));
    assert_eq!(pif.ram[0x2e..0x33], [0, 0, 0xbf, 0x94, 0xe0]);
    assert_eq!(pif.ram[0x3d..], [0x72, 0xae, 0]);

    let mut asked = 0;
    pif.before_block_read(|_, _, _| {
        asked += 1;
        Answer::NoDevice
    });
    assert_eq!(asked, 1);
}

struct Empty;

impl CartridgeBus for Empty {
    fn read(&mut self, _: u32) -> u16 {
        0
    }

    fn write(&mut self, _: u32, _: u16) {}
}

#[test]
fn a_cartridge_without_a_known_chip_does_not_start() {
    let mut board = Board::new(false);
    let result = full(&mut board, &[0; START_BYTES]);
    assert_eq!(result, Err(Refusal::UnknownBootCode));
    assert_eq!(board.pif.phase(), Phase::Off);
}

/// The full start with a program of our own in the place of the boot ROM. It
/// sends the commands that the boot ROM sends.
#[test]
fn a_processor_starts_through_the_boot_rom() {
    let words =
        |words: &[u32]| -> Vec<u8> { words.iter().flat_map(|word| word.to_be_bytes()).collect() };
    let rom = words(&[
        0x3c08_bfc0, // lui   t0, 0xbfc0
        0x8d11_07e4, // lw    s1, 0x7e4(t0)
        0x3c0a_a400, // lui   t2, 0xa400
        0x354a_1000, // ori   t2, t2, 0x1000
        0x0140_0008, // jr    t2
        0x0000_0000, // nop
    ]);
    // The rest runs from signal processor memory, as the boot ROM does.
    let rest = words(&[
        0x3409_0010, // ori   t1, zero, 0x10
        0xad09_07fc, // sw    t1, 0x7fc(t0)
        0x8d12_0000, // lw    s2, 0(t0)
        0x3409_a536, // ori   t1, zero, 0xa536
        0xad09_07f0, // sw    t1, 0x7f0(t0)
        0x3c09_c0f1, // lui   t1, 0xc0f1
        0x3529_d859, // ori   t1, t1, 0xd859
        0xad09_07f4, // sw    t1, 0x7f4(t0)
        0x3409_0030, // ori   t1, zero, 0x30
        0xad09_07fc, // sw    t1, 0x7fc(t0)
        0x8d0b_07fc, // lw    t3, 0x7fc(t0)
        0x316b_0080, // andi  t3, t3, 0x80
        0x1160_fffd, // beq   t3, zero, -3
        0x0000_0000, // nop
        0x3409_0040, // ori   t1, zero, 0x40
        0xad09_07fc, // sw    t1, 0x7fc(t0)
        0x3413_0001, // ori   s3, zero, 1
    ]);
    let mut cpu = Cpu::new(0x0b22);
    let mut board = Board::new(false);
    board.signal.instructions[..rest.len()].copy_from_slice(&rest);
    board.pif.power_on(Some(Cic::Nus6102));
    let mut cartridge = Empty;
    for _ in 0..40 {
        let mut bus = ProcessorBus::new(&mut board, &mut cartridge, &rom);
        assert!(matches!(cpu.step(&mut bus), Step::Done(_)));
        if board.si.activity() == Activity::Write {
            board.finish_serial(|_, _, _| Answer::NoDevice);
        }
        if cpu.registers.gpr[19] == 1 {
            break;
        }
    }
    assert_eq!(cpu.registers.gpr[17], 0x0004_3f3f);
    // The boot ROM is hidden by then.
    assert_eq!(cpu.registers.gpr[18], 0);
    assert_eq!(cpu.registers.gpr[19], 1);
    assert_eq!(board.pif.phase(), Phase::Program);
    assert!(!board.stopped());
}
