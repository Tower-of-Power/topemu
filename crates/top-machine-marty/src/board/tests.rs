// SPDX-License-Identifier: MPL-2.0
use alloc::{format, string::String, vec::Vec};

use top_i386::Purpose;
use top_marty::clock::{CPU, FIELD, LINE};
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
        floppy,
        pads,
        keyboard,
        card,
        rtc,
    } = board;
    let core = format!(
        "{now} {:?} {:?} {interrupts:?} {channels:?} {interval:?} {dma:?} {:?} {:?}",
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
    let slow = format!("{floppy:?} {pads:?} {keyboard:?} {card:?} {rtc:?}");
    let picture = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        video.crtc, video.output, video.planes, video.mask, video.sprites, video.drawn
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
    ];
    (core + &sound + &slow + &picture, blocks.into())
}

struct Bench {
    board: Board,
    log: Log,
    now: u64,
}

impl Bench {
    fn new() -> Self {
        Self {
            board: Board::new(launch(&[(0, &Code::default())])),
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
    // The clock chip is ready.
    assert_eq!(bench.input(0x0070, false) & 0x80, 0x80);
    // The free counter, in microseconds.
    bench.now = 0x1234 * clock::MICROSECOND;
    assert_eq!(bench.input(0x0026, true), 0x1234);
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
    assert_eq!(bench.output(0x006c, 0), 16);
    assert_eq!(bench.output(0x0060, 0), 0);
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
