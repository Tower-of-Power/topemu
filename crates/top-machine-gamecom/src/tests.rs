// SPDX-License-Identifier: MPL-2.0
//! The console running programs assembled here by hand. The two firmware
//! images are made in the tests.

use alloc::{vec, vec::Vec};

use top_gamecom::board::Board;
use top_sm8521::lcd::COLUMNS;

use super::*;

/// Ticks of the warm-up after a reset (ADR-0052 §2).
pub(crate) const WARM_UP: u64 = 524_288;
/// Ticks of a line and of a picture at the values software is known to
/// write (ADR-0052 §2).
pub(crate) const LINE: u64 = 1_280;
pub(crate) const PICTURE: u64 = 264_960;

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct Log {
    /// Tick, column and the level of the top pixel.
    pub(crate) columns: Vec<(u64, usize, u8)>,
    pub(crate) pictures: Vec<u64>,
    pub(crate) sounds: Vec<(u64, u16)>,
    pub(crate) serial: Vec<(u64, bool)>,
}

impl Sink for Log {
    fn column(&mut self, tick: u64, column: usize, levels: &[u8; ROWS]) {
        self.columns.push((tick, column, levels[0]));
    }

    fn picture(&mut self, tick: u64) {
        self.pictures.push(tick);
    }

    fn sound(&mut self, tick: u64, level: u16) {
        self.sounds.push((tick, level));
    }

    fn serial_tx(&mut self, tick: u64, high: bool) {
        self.serial.push((tick, high));
    }
}

/// MOV file, #value.
pub(crate) const fn set(file: u8, value: u8) -> [u8; 3] {
    [0x58, value, file]
}

/// HALT, then BR T back to it.
pub(crate) const WAIT: [u8; 3] = [0xf1, 0xd8, 0xfd];

/// Images with `program` at the reset address and each of `patches` at its
/// address.
pub(crate) fn media(program: &[u8], patches: &[(usize, &[u8])]) -> Media {
    let mut internal = vec![0xff; 0x1000];
    for (address, bytes) in [(0x1020, program)].iter().chain(patches) {
        internal[address - 0x1000..][..bytes.len()].copy_from_slice(bytes);
    }
    Media {
        internal_rom: internal.into(),
        system_rom: vec![0; 0x4_0000].into(),
        cartridges: [None, None],
    }
}

fn console(media: Media) -> Machine {
    Machine::new(Model::Original, media).unwrap()
}

/// The D/A register goes up by one on each interrupt of timer 0, every
/// 3 x 1024 main periods.
pub(crate) fn sample_player() -> Media {
    let program = [
        set(0x1d, 0xf0).as_slice(),
        &set(0x40, 0x88),
        &set(0x51, 3),
        &set(0x50, 0x81),
        &set(0x10, 0x40),
        &set(0x1f, 0x01),
        &WAIT,
    ]
    .concat();
    // INC 4Eh; IRET.
    media(
        &program,
        &[(0x1002, &[0x10, 0x80]), (0x1080, &[0x08, 0x4e, 0xf9])],
    )
}

#[test]
fn time_grid() {
    let main = TICKS_PER_SECOND / TICKS_PER_PERIOD;
    assert_eq!(main, 11_059_200);
    // The sub oscillator is a whole number of ticks.
    assert_eq!(TICKS_PER_SECOND % 32_768, 0);
    assert_eq!(TICKS_PER_SECOND / 32_768, 675);
    assert_eq!(PICTURE, 207 * LINE);
}

#[test]
#[should_panic(expected = "level <= 4")]
fn gamecom_native_column_refuses_a_level_above_black() {
    let mut levels = [0; ROWS];
    levels[ROWS - 1] = 5;
    let _ = lcd_pixels(&levels);
}

#[test]
fn launch_refusals() {
    let refused = |model, media| Machine::new(model, media).map(|_| ()).unwrap_err();
    let mut short = media(&[], &[]);
    short.system_rom = vec![0; 16].into();
    assert_eq!(
        refused(Model::Original, short),
        LaunchError::Firmware(FirmwareError::External(16))
    );
    let mut second = media(&[], &[]);
    second.cartridges[1] = Some(Cartridge::new(vec![0; 0x8000].into()).unwrap());
    assert!(Machine::new(Model::Original, second.clone()).is_ok());
    assert_eq!(refused(Model::PocketPro, second), LaunchError::NoSlot(1));
}

#[test]
fn retained_ram_requires_one_complete_image() {
    for len in [0, EXTENDED_RAM_LEN - 1, EXTENDED_RAM_LEN + 1] {
        let kept = vec![0x5a; len];
        let start = Machine::new_kept(Model::Original, media(&WAIT, &[]), Some(&kept));
        assert_eq!(start.err(), Some(LaunchError::ExtendedRam(len)));
    }
}

/// Read the last byte into R1, then copy eight pixels starting there to
/// video RAM. The second byte wraps to the start of the same block.
#[test]
fn cpu_and_dma_see_the_retained_ram_on_the_first_run() {
    let program = [
        &[0x38, 0x88, 0xff, 0xff][..], // MOV R1, @FFFFh
        &set(0x35, 252),
        &set(0x36, 127),
        &set(0x37, 7),
        &set(0x3b, 0xe4), // Identity palette.
        &set(0x34, 0x85), // Extended to video RAM, overwrite zero too.
        &WAIT,
    ]
    .concat();
    let mut kept = vec![0; EXTENDED_RAM_LEN];
    kept[0] = 0x1b;
    kept[0x1fff] = 0xe4;
    for model in [Model::Original, Model::PocketPro] {
        let images = media(&program, &[]);
        let fresh = Machine::new(model, images.clone()).unwrap();
        let mut next = Machine::new_kept(model, images, Some(&kept)).unwrap();
        assert_eq!(fresh.identity().fingerprint, next.identity().fingerprint);
        assert!(fresh.extended_ram().iter().all(|&byte| byte == 0));
        assert_eq!(next.extended_ram(), kept);
        // At the reset divider one line spans only 20 CPU cycles. Allow
        // the program to reach HALT and the pending copy to complete.
        next.run_until(WARM_UP + PICTURE, &mut ()).unwrap();
        assert_eq!(next.board().memory.ram.bytes()[1], 0xe4);
        assert_eq!(next.board().memory.registers.dma.control, 0x05);
        assert_eq!(&next.board().memory.video.bytes()[..2], &[0xe4, 0x1b]);
        next.reset();
        assert_eq!(next.extended_ram(), kept);
    }
}

/// Note 1: a sample written from a timer interrupt is heard when the
/// instruction that wrote it ends. The board stepped alone gives those
/// times.
#[test]
fn samples_from_a_timer_interrupt() {
    let end = WARM_UP + 200_000;
    let mut machine = console(sample_player());
    let mut log = Log::default();
    machine.run_until(end, &mut log).unwrap();

    let images = sample_player();
    let mut board = Board::new(Model::Original, images.internal_rom, images.system_rom).unwrap();
    let (mut now, mut direct, mut expected) = (0, 0, Vec::new());
    while now < end {
        now += TICKS_PER_PERIOD * u64::from(board.step(1 << 20).unwrap().periods);
        let value = board.memory.registers.cells[0x4e];
        if value != direct {
            direct = value;
            expected.push((now, 2 * u16::from(value)));
        }
    }
    let heard = &log.sounds;
    assert!(heard.len() > 25, "{}", heard.len());
    // The board alone does not end at the target.
    assert!(expected.starts_with(heard));
    assert!(expected.len() - heard.len() <= 1);

    // The rate is the timer's, within the length of an instruction.
    let first = heard[0].0;
    for (count, &(tick, level)) in (0..).zip(heard) {
        assert_eq!(u64::from(level), 2 * (count + 1));
        assert!(tick.abs_diff(first + count * 6_144) < 1_024, "{count}");
    }
}

/// Note 2: with the core in HALT, each picture is 200 columns, one line
/// apart, and one end of picture.
#[test]
fn pictures_in_halt() {
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, 0x27),
        &set(0x30, 0x80),
        &[0xf1],
    ]
    .concat();
    let mut machine = console(media(&program, &[]));
    machine.run_until(WARM_UP, &mut Log::default()).unwrap();
    let mut log = Log::default();
    machine.run_until(WARM_UP + 3 * PICTURE, &mut log).unwrap();

    assert_eq!(log.pictures.len(), 3);
    assert_eq!(log.pictures[1] - log.pictures[0], PICTURE);
    let start = log.pictures[0] + 7 * LINE;
    let whole: Vec<_> = log
        .columns
        .iter()
        .copied()
        .filter(|&(tick, ..)| (start..start + PICTURE).contains(&tick))
        .collect();
    let expected: Vec<_> = (0..COLUMNS)
        .map(|column| (start + LINE * column as u64, column, 0))
        .collect();
    assert_eq!(whole, expected);
    assert_eq!(log.pictures[1], start + 200 * LINE);
}

/// Note 3: 100 lines without a blank.
#[test]
fn short_picture() {
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, 0x00),
        &set(0x30, 0x80),
        &[0xf1],
    ]
    .concat();
    let mut machine = console(media(&program, &[]));
    machine
        .run_until(WARM_UP + LINE, &mut Log::default())
        .unwrap();
    let mut log = Log::default();
    machine.run_until(WARM_UP + 201 * LINE, &mut log).unwrap();
    assert_eq!(log.pictures.len(), 2);
    assert_eq!(log.pictures[1] - log.pictures[0], 100 * LINE);
    assert!(log.columns.iter().all(|&(_, column, _)| column < 100));
    assert!((199..=201).contains(&log.columns.len()));
}

/// Note 5: the output and the state do not depend on where runs are cut.
/// The program plays samples and a wave, with the picture on.
#[test]
fn cuts_change_nothing() {
    let mut images = sample_player();
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, 0x27),
        &set(0x30, 0x80),
        // A ramp in the first bytes of wave 0, time constant 200.
        &set(0x60, 0x10),
        &set(0x61, 0x32),
        &set(0x62, 0x54),
        &set(0x47, 200),
        &set(0x42, 31),
        &set(0x40, 0x81),
        &set(0x54, 0x80),
        &set(0x11, 0x10),
        &WAIT,
    ]
    .concat();
    for wave in [false, true] {
        if wave {
            images = media(&program, &[]);
        }
        let end = WARM_UP + 2 * PICTURE + 77;
        let mut whole = console(images.clone());
        let mut expected = Log::default();
        whole.run_until(end, &mut expected).unwrap();
        assert!(expected.sounds.len() > 50);

        let mut pieces = console(images.clone());
        let mut log = Log::default();
        for tick in (0..end).step_by(337) {
            pieces.run_until(tick, &mut log).unwrap();
        }
        pieces.run_until(end, &mut log).unwrap();
        assert_eq!(log, expected);
        assert_eq!(pieces.now(), whole.now());
        let [a, b] = [&whole, &pieces].map(Machine::board);
        assert_eq!(a.cpu.registers(), b.cpu.registers());
        assert_eq!(a.memory.registers, b.memory.registers);
        assert_eq!(a.memory.ram.bytes(), b.memory.ram.bytes());
    }
}

/// Note 4: in STOP nothing is drawn or played.
#[test]
fn stop_is_silent() {
    let program = [set(0x40, 0x88), set(0x4e, 9), [0xf0, 0xff, 0xff]].concat();
    let mut machine = console(media(&program, &[]));
    let mut log = Log::default();
    machine.run_until(WARM_UP + 20_000, &mut log).unwrap();
    assert_eq!(log.sounds.len(), 1);
    let columns = log.columns.len();
    machine.run_until(WARM_UP + 2_000_000, &mut log).unwrap();
    assert_eq!((log.sounds.len(), log.columns.len()), (1, columns));
}

/// The reset button silences the output at once and starts the warm-up.
#[test]
fn reset_button() {
    let mut machine = console(sample_player());
    machine
        .run_until(WARM_UP + 50_000, &mut Log::default())
        .unwrap();
    let at = machine.now().edge;
    machine.reset();
    let mut log = Log::default();
    machine.run_until(at + WARM_UP, &mut log).unwrap();
    assert_eq!(log.sounds, [(at, 0)]);
    assert_eq!(machine.board().cpu.registers().pc, 0x1020);
}

/// Note 6.
#[test]
fn unknown_instruction() {
    let mut machine = console(media(&[0x2d], &[]));
    let stop = Err(Unsupported {
        address: 0x1020,
        opcode: 0x2d,
    });
    for _ in 0..2 {
        assert_eq!(machine.run_until(1_000_000, &mut Log::default()), stop);
        assert_eq!(machine.now().edge, WARM_UP);
    }
}
