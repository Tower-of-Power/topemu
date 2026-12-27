// SPDX-License-Identifier: MPL-2.0
use alloc::{format, string::String, vec, vec::Vec};

use top_disc::{CdMedia, CdSector, CdTrack};
use top_i386::Purpose;
use top_marty::clock::{CPU, FIELD, LINE, MICROSECOND};
use top_marty::map::VRAM_SIZE;

use super::*;
use crate::step::Board as _;
use crate::testing::{Code, LAYERS, Log, PICTURE, launch, peek};

/// All state of a board.
pub type Snapshot = (String, Vec<Vec<u8>>);

pub fn snapshot(board: &Board) -> Snapshot {
    let Board {
        now,
        wake: _,
        enhancements,
        bus,
        memory,
        system,
        interrupts,
        channels,
        interval,
        dma,
        video,
        mixer,
        fm,
        pcm,
        cd,
        drive,
        pads,
        keyboard,
        card,
        rtc,
    } = board;
    let core = format!(
        "{now} {enhancements:?} {bus:?} {:?} {:?} {interrupts:?} {channels:?} {interval:?} {dma:?} {:?} {:?}",
        memory.latches,
        system.state,
        mixer.state(),
        mixer.volumes(),
    );
    let sound = format!(
        "{:?} {:?} {:?} {cd:?}",
        fm.state(),
        fm.chip().state(),
        pcm.state()
    );
    let floppy = board.floppy();
    let slow = format!("{floppy:?} {pads:?} {keyboard:?} {card:?} {rtc:?}");
    let picture = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        video.crtc, video.output, video.planes, video.mask, video.sprites, video.drawn, video.given
    );
    // The part of main memory that the programs use.
    let main = (0..0x8000)
        .step_by(2)
        .flat_map(|address| peek(memory, address).to_le_bytes())
        .collect();
    let blocks = [
        main,
        memory.sprite_ram().to_vec(),
        video.vram.bytes().to_vec(),
        pcm.wave().bytes().to_vec(),
        drive
            .as_ref()
            .and_then(|d| d.disk.writes())
            .unwrap_or_default(),
    ];
    (core + &sound + &slow + &picture, blocks.into())
}

/// The bytes of the sector of [`with_sector`].
fn sector() -> [u8; 2352] {
    core::array::from_fn(|index| (index * 7 + index / 256) as u8)
}

/// A board whose CD controller has the only sector of a read ready, and the
/// tick.
pub fn with_sector(launch: Launch) -> (Board, u64) {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sectors = vec![
        CdSector {
            raw: sector(),
            subcode: [0; 96],
        };
        160
    ];
    let disc = CdMedia::new(vec![track].into(), 160)
        .and_then(|disc| disc.with_sectors(sectors.into()))
        .unwrap();
    let mut cd = Cd::new();
    // Read frame 150, 00:02:00 in the time of the disc, with answers.
    for parameter in [0, 2, 0, 0, 2, 0, 0, 0] {
        cd.write(0x04c4, parameter);
    }
    cd.write(0x04c2, 0x22);
    let mut now = 0;
    // The answer, then the sector.
    for _ in 0..2 {
        now = cd.next_event().unwrap();
        cd.advance(now, Some(&disc)).unwrap();
    }
    // Clear the request and enable no interrupt.
    cd.write(0x04c0, 0xc0);
    cd.sound(now, |_, _| {});
    let mut board = Board::new(launch).unwrap();
    board.finish(now, &mut Log::default());
    board.cd = cd;
    board.settle(now);
    (board, now)
}

/// When the DMA controller makes its next unit, and the units that are left
/// after it.
pub fn next_unit(board: &Board) -> (Option<u64>, u16) {
    let count = [0xa2, 0xa3].map(|port| board.dma.peek(port));
    (board.bus.next_unit(), u16::from_le_bytes(count))
}

/// Where [`program`] puts the sector.
pub const BUFFER: u32 = 0x18_0000;

/// The writes that send the sector to [`BUFFER`] through channel 3, in a mode
/// of the controller.
pub fn program(mode: u8) -> Vec<(u16, u8)> {
    let units: u16 = if mode & 1 == 0 { 2048 } else { 1024 };
    let [low, high] = (units - 1).to_le_bytes();
    let [a0, a1, a2, a3] = BUFFER.to_le_bytes();
    vec![
        (0xa0, 0x02),
        (0xa1, 3),
        (0xaa, mode),
        (0xa2, low),
        (0xa3, high),
        (0xa4, a0),
        (0xa5, a1),
        (0xa6, a2),
        (0xa7, a3),
        (0xaf, 0x07),
        (0x04c6, 0x10),
    ]
}

pub fn assert_sector(memory: &Memory) {
    let words = (0..2048).step_by(2);
    let got: Vec<u8> = words
        .flat_map(|offset| peek(memory, BUFFER + offset).to_le_bytes())
        .collect();
    assert!(got == sector()[16..2064], "the sector");
}

/// Single transfers from the device to memory, by bytes.
pub const SINGLE: u8 = 0x44;
/// The same in demand mode.
pub const DEMAND: u8 = 0x04;

struct Bench {
    board: Board,
    log: Log,
    now: u64,
}

impl Bench {
    fn new() -> Self {
        Self {
            board: Board::new(launch(&[(0, &Code::default())])).unwrap(),
            log: Log::default(),
            now: 100 * CPU,
        }
    }

    /// One cycle, two clocks after the one before.
    fn cycle(&mut self, access: Access) -> Answer {
        self.now += 2 * CPU;
        let mut cycles = Cycles {
            board: &mut self.board,
            sink: &mut self.log,
        };
        cycles.call(access, self.now)
    }

    /// One cycle when the bus is free, at `now` or later. `now` is its end
    /// after it. Returns the delay.
    fn compete(&mut self, access: Access) -> u64 {
        let mut cycles = Cycles {
            board: &mut self.board,
            sink: &mut self.log,
        };
        let Some(granted) = cycles.grant(access, self.now, u64::MAX) else {
            panic!("no grant");
        };
        let Answer { wait, .. } = cycles.call(access, granted);
        let delay = granted - self.now;
        self.now = granted + u64::from(2 + wait) * CPU;
        delay
    }

    fn input(&mut self, port: u32, word: bool) -> u16 {
        self.cycle(Access::PortIn { port, word }).value
    }

    fn output(&mut self, port: u16, value: u8) -> u32 {
        let access = Access::PortOut {
            port: port.into(),
            value: value.into(),
            word: false,
        };
        self.cycle(access).wait
    }

    fn read(&mut self, address: u32, word: bool) -> u16 {
        let purpose = Purpose::Data;
        let access = Access::Read {
            address,
            word,
            purpose,
        };
        self.cycle(access).value
    }

    fn write(&mut self, address: u32, value: u16, word: bool) {
        let purpose = Purpose::Data;
        self.cycle(Access::Write {
            address,
            value,
            word,
            purpose,
        });
    }

    fn start_picture(&mut self) {
        for (register, value) in PICTURE {
            let [low, high] = value.to_le_bytes();
            self.output(0x0440, register);
            self.output(0x0442, low);
            self.output(0x0443, high);
        }
        for (port, value) in LAYERS {
            self.output(port, value);
        }
    }

    /// Go to a share, in percent, of a line of [`PICTURE`] in a field.
    fn go_to(&mut self, field: u64, line: u64, share: u64) {
        // The counters start at half line 6.
        self.now = field * FIELD + (line - 3) * LINE + LINE * share / 100;
    }
}

#[test]
fn a_port_reaches_its_device() {
    let mut bench = Bench::new();
    // The interrupt controllers have a mask after their four command bytes.
    for (first, line) in [(0x0000, 0x80), (0x0010, 0x07)] {
        bench.output(first, 0x11);
        for value in [0x40, line, 0x01] {
            bench.output(first + 2, value);
        }
    }
    let ports = [
        (0x0002, 0x5a),
        (0x0012, 0x5a),
        (0x006a, 0x5a),
        (0x00a4, 0x5a),
        (0x0440, 0x1f),
        (0x0448, 0x01),
        (0x0450, 0x05),
        (0x0458, 0x01),
        (0x045a, 0x5a),
        (0x0480, 0x03),
        (0x0490, 0x15),
        (0x0494, 0x02),
        (0x04d5, 0x03),
        (0x04ea, 0x5a),
        (0x3ffe, 0x5a),
        (0xfd90, 0x5a),
        (0xfda4, 0x01),
        (0xff81, 0x5a),
        (0xff99, 0x01),
    ];
    for (port, value) in ports {
        assert_ne!(bench.input(port.into(), false), value.into(), "{port:04x}");
        bench.output(port, value);
    }
    for (port, value) in ports {
        assert_eq!(bench.input(port.into(), false), value.into(), "{port:04x}");
    }
}

// Single-source configuration, inferred open ports (quirk 98, U-4765).
#[test]
fn car_marty_has_no_drive_ports_interrupt_or_dma_request() {
    let mut start = crate::testing::launch_model(Model::Car, &[]);
    start.serial_rom[SERIAL_ROM_SIZE - 1] = 1;
    let mut bench = Bench {
        board: Board::new(start).unwrap(),
        log: Log::default(),
        now: 0,
    };
    assert!(bench.board.drive.is_none());
    assert_eq!(bench.input(0x32, false), 1);
    assert_eq!(bench.input(0x05e8, false), 0xff);
    bench.write(0x20_0000, 0x1234, true);
    assert_eq!(bench.read(0x20_0000, true), 0xffff);
    for port in 0x0200..=0x020e {
        assert_eq!(port::decode_for(Model::Car, port), Device::Open);
        assert_eq!(port::decode_for(Model::Console, port), Device::Floppy);
        bench.output(port, 0x5a);
        assert_eq!(bench.input(port.into(), false), 0xff);
    }
    // Select, spin up, enable IRQ and issue a read-sector command.
    for (port, value) in [(0x20c, 1), (0x208, 0x11), (0x200, 0x80)] {
        bench.output(port, value);
    }
    bench.now = FIELD;
    assert_eq!(bench.input(0x0200, true), 0xffff);
    assert_eq!(bench.board.interrupts.controllers()[0].levels & 0x40, 0);
    for polarity in [0x40, 0] {
        bench.output(0xa8, polarity);
        assert_eq!(bench.input(0xab, false) & 0x10, 0);
    }
    // A software request on channel 0 still transfers the open bus byte.
    for (port, value) in [
        (0xa0, 2),
        (0xa1, 0),
        (0xaa, SINGLE),
        (0xa2, 0),
        (0xa3, 0),
        (0xa4, 0),
        (0xa5, 5),
        (0xa6, 0),
        (0xa7, 0),
        (0xaf, 0x0e),
        (0xae, 1),
    ] {
        bench.output(port, value);
    }
    bench.now += 100 * MICROSECOND;
    bench.board.finish(bench.now, &mut bench.log);
    assert_eq!(peek(bench.board.memory(), 0x500), 0xff);
}

#[test]
fn a_port_without_a_latch_has_its_value() {
    let mut bench = Bench::new();
    // The timers return their enable bits at another place.
    bench.output(0x0060, 0x07);
    assert_eq!(bench.input(0x0060, false) & 0x1c, 0x1c);
    assert_eq!(bench.input(0x0400, false), 0xfe);
    assert_eq!(bench.input(0x006c, false), 0x00);
    assert_eq!(bench.input(0x0ffe, true), 0xffff);
    // No pad in the second port.
    assert_eq!(bench.input(0x04d2, false) & 0x0f, 0x0f);
    assert_eq!(bench.input(0xffa0, false), 0x00);
    // The free counter, in microseconds.
    bench.now = 0x1234 * MICROSECOND;
    assert_eq!(bench.input(0x0026, true), 0x1234);
    // The clock chip is ready after the count at power-on.
    assert_eq!(bench.input(0x0070, false) & 0x80, 0x80);
    // Vertical sync, and the digital palette until it is read.
    bench.now = FIELD;
    assert_eq!(bench.input(0xfda0, false) & 1, 1);
    bench.output(0xfd98, 1);
    assert_eq!(bench.input(0x044c, false), 0x80);
    assert_eq!(bench.input(0x044c, false), 0x00);
}

#[test]
fn a_word_at_the_ports_is_two_bytes() {
    let mut bench = Bench::new();
    bench.output(0x0440, 0x04);
    let access = Access::PortOut {
        port: 0x0442,
        value: 0x1234,
        word: true,
    };
    bench.cycle(access);
    assert_eq!(bench.input(0x0442, true), 0x1234);
    assert_eq!(bench.input(0x0443, false), 0x12);
    // The port after the last one is the first one, a request register.
    assert_eq!(bench.input(0xffff, true), 0x00ff);
}

#[test]
fn the_wait_port_holds_the_processor() {
    let mut bench = Bench::new();
    assert_eq!(bench.output(0x006c, 0), 14);
    assert_eq!(bench.output(0x0ffe, 0), 4);
}

#[test]
fn a_window_reaches_its_memory() {
    let mut bench = Bench::new();
    for address in [0x1234, 0xa0_1234, 0xb0_5678, 0xc0_1234] {
        bench.write(address, 0x1234, true);
        assert_eq!(bench.read(address, true), 0x1234, "{address:06x}");
        assert_eq!(bench.read(address + 1, false), 0x12);
    }
    // The planes that a write changes, in memory and at the ports.
    bench.write(0xc_ff81, 0x0f, false);
    assert_eq!(bench.input(0xff81, false), 0x0f);
    bench.write(0xc_0000, 0xff, false);
    assert_eq!(bench.read(0xa0_0000, true), 0xffff);
    // Only the linear views have the write mask.
    bench.output(0x0458, 0);
    bench.output(0x045a, 0xf0);
    bench.write(0xa0_0000, 0, true);
    assert_eq!(bench.read(0xa0_0000, true), 0x000f);
    // Wave memory has one byte in a word.
    bench.write(0xf8_0010, 0x125a, true);
    assert_eq!(bench.read(0xf8_0010, true), 0x005a);
    // No card.
    assert_eq!(bench.read(0xd0_0000, true), 0xffff);
    assert_eq!(bench.board.video.vram.len(), VRAM_SIZE as usize);
}

#[test]
fn a_colour_changes_at_the_beam() {
    let mut bench = Bench::new();
    bench.start_picture();
    // The middle of the window on line 100.
    bench.go_to(1, 100, 23);
    bench.output(0xfd90, 0);
    bench.output(0xfd94, 0xf0);
    let beam = bench.board.video.drawn;
    assert_eq!(beam.line, 100);
    bench.go_to(2, 4, 0);
    bench.input(0xfd90, false);
    let line: Vec<_> = bench
        .log
        .strips
        .iter()
        .filter(|s| s.0 == 1 && s.1 == 100)
        .collect();
    let [left, right] = line[..] else {
        panic!("{} strips", line.len());
    };
    assert_eq!((left.2, right.2), (300, beam.clock));
    assert_eq!(left.3.len() + right.3.len(), 256);
    assert!(left.3.iter().all(|colour| *colour == 0));
    assert!(right.3.iter().all(|colour| *colour == 0xff_0000));
}

#[test]
fn a_line_shows_memory_at_its_end() {
    let mut bench = Bench::new();
    bench.start_picture();
    // Colour 15 of layer 1 is white, and the lines are 128 bytes long.
    bench.output(0xfd90, 15);
    for port in [0xfd92, 0xfd94, 0xfd96] {
        bench.output(port, 0xf0);
    }
    // Line 40 of the picture is line 10 of the window.
    let place = 0xa4_0000 + 10 * 128;
    bench.go_to(1, 40, 90);
    bench.write(place, 0xffff, true);
    bench.go_to(1, 41, 5);
    bench.write(place, 0x0000, true);
    bench.go_to(3, 4, 0);
    bench.input(0xfd90, false);
    // The next field shows the later value.
    let lines: Vec<_> = bench.log.strips.iter().filter(|s| s.1 == 40).collect();
    let white = |field: usize| {
        lines
            .iter()
            .filter(|s| s.0 == field)
            .flat_map(|s| &s.3)
            .filter(|c| **c != 0)
            .count()
    };
    assert_eq!((white(1), white(2)), (4, 0));
}

/// A bench with the sector ready and channel 3 started in a mode.
fn transferring(mode: u8) -> Bench {
    let (board, now) = with_sector(launch(&[(0, &Code::default())]));
    let mut bench = Bench {
        board,
        log: Log::default(),
        now,
    };
    for (port, value) in program(mode) {
        bench.compete(Access::PortOut {
            port: port.into(),
            value: value.into(),
            word: false,
        });
    }
    bench
}

impl Bench {
    /// The CD controller reports the end of the transfer.
    fn ended(&self) -> bool {
        self.board.cd.peek(0x04c0) & 0x40 != 0
    }
}

const fn data(address: u32, write: bool) -> Access {
    let (word, purpose) = (true, Purpose::Data);
    if write {
        Access::Write {
            address,
            value: 0,
            word,
            purpose,
        }
    } else {
        Access::Read {
            address,
            word,
            purpose,
        }
    }
}

#[test]
fn a_sector_takes_its_time_whatever_the_processor_does() {
    let idle = 3900 * MICROSECOND..=4000 * MICROSECOND;
    let busy = 3850 * MICROSECOND..=4050 * MICROSECOND;
    let mut bench = transferring(SINGLE);
    let start = bench.now;
    while !bench.ended() {
        bench.now += 10 * MICROSECOND;
        bench.board.finish(bench.now, &mut bench.log);
    }
    assert!(idle.contains(&(bench.now - start)));
    assert_sector(bench.board.memory());

    // The end of the bus time of a unit, on the next clock.
    let longest = 26 * CPU;
    for access in [
        data(0x1000, true),
        data(0x1000, false),
        data(0xa0_0000, true),
        data(0xa0_0000, false),
    ] {
        let mut bench = transferring(SINGLE);
        let (start, mut cycles) = (bench.now, 0);
        while !bench.ended() {
            let delay = bench.compete(access);
            assert!(delay <= longest, "{access:?} {delay}");
            cycles += 1;
        }
        let time = bench.now - start;
        assert!(busy.contains(&time), "{access:?} {}", time / MICROSECOND);
        // At least one between two units.
        assert!(cycles >= 2047, "{access:?} {cycles}");
        assert_sector(bench.board.memory());
    }
}

#[test]
fn a_unit_moves_a_word_in_the_time_of_a_byte() {
    let mut bench = transferring(SINGLE | 1);
    let start = bench.now;
    while !bench.ended() {
        bench.now += 10 * MICROSECOND;
        bench.board.finish(bench.now, &mut bench.log);
    }
    let time = (bench.now - start) / MICROSECOND;
    assert!((1950..=2000).contains(&time), "{time}");
    assert_sector(bench.board.memory());
}

#[test]
fn demand_mode_keeps_the_bus_to_the_end() {
    let mut bench = transferring(DEMAND);
    let start = bench.now;
    // A target in the transfer: no grant yet, however often one asks.
    let access = data(0x1000, false);
    for micros in [1, 500, 500, 3000] {
        let mut cycles = Cycles {
            board: &mut bench.board,
            sink: &mut bench.log,
        };
        let target = start + micros * MICROSECOND;
        assert_eq!(cycles.grant(access, start, target), None);
        assert!(!bench.ended());
    }
    let delay = bench.compete(access);
    assert!(bench.ended());
    assert!((3900..=4000).contains(&(delay / MICROSECOND)), "{delay}");
    assert_sector(bench.board.memory());
}

/// Only the processor could end this request, and it has no bus to do it.
#[test]
fn a_cascade_that_does_not_end_keeps_the_bus() {
    let mut bench = Bench::new();
    // Channel 0 in cascade mode, with the request of the idle floppy drive
    // inverted.
    for (port, value) in [(0xa1, 0), (0xaa, 0xc0), (0xa8, 0x40)] {
        bench.output(port, value);
    }
    bench.compete(data(0x1000, false));
    bench.output(0xaf, 0x0e);
    let start = bench.now + 10 * CPU;
    let mut cycles = Cycles {
        board: &mut bench.board,
        sink: &mut bench.log,
    };
    for millis in [1, 100] {
        let target = start + millis * 1000 * MICROSECOND;
        assert_eq!(cycles.grant(data(0x1000, false), start, target), None);
    }
}

#[test]
fn a_locked_sequence_keeps_the_controller_out() {
    let mut bench = transferring(SINGLE);
    for _ in 0..10 {
        bench.compete(data(0x1000, false));
    }
    let count = |bench: &Bench| [0xa2, 0xa3].map(|port| bench.board.dma.peek(port));
    let before = count(&bench);
    bench.compete(Access::Hold { allowed: false });
    let locked = count(&bench);
    bench.now += 50 * MICROSECOND;
    assert_eq!(bench.compete(data(0x1000, false)), 0);
    assert_eq!(count(&bench), locked);
    assert_ne!(before, [0xff, 0x07]);
    bench.compete(Access::Hold { allowed: true });
    assert_eq!(count(&bench), locked);
    // One request waited for the lock.
    assert!(bench.compete(data(0x1000, false)) > 0);
    assert_ne!(count(&bench), locked);
}

#[test]
fn cycles_in_video_memory_hold_the_sprites_back() {
    let end = |address: Option<u32>| {
        let mut bench = Bench::new();
        bench.start_picture();
        // One entry in each field.
        for (register, value) in [(0, 0xff), (1, 0x83)] {
            bench.output(0x0450, register);
            bench.output(0x0452, value);
        }
        bench.now = FIELD + 10 * MICROSECOND;
        bench.board.finish(bench.now, &mut bench.log);
        let busy = |bench: &Bench| bench.board.video.sprites.status() & 2 != 0;
        assert!(busy(&bench));
        while busy(&bench) {
            if let Some(address) = address {
                bench.compete(data(address, true));
            } else {
                bench.now += MICROSECOND / 4;
                bench.board.finish(bench.now, &mut bench.log);
            }
        }
        bench.now
    };
    let alone = end(None);
    assert!(end(Some(0xa0_0000)) > alone + 10 * MICROSECOND);
    // Clearing the half and one entry take 127 µs.
    let time = alone - FIELD;
    assert!((120..140).contains(&(time / MICROSECOND)), "{time}");
}
