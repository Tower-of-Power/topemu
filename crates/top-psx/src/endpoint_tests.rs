// SPDX-License-Identifier: MPL-2.0
//! The common board with an endpoint that only keeps a record.

use alloc::{boxed::Box, vec, vec::Vec};
use core::cell::Cell;

use top_psx_gpu::Generation;
use top_r3000::{Bus, Width};
use top_time::{PsxTimebase, PsxTimingProfile};

use crate::{
    CommonBoard, Device, Endpoint, MemoryProfile, Source,
    clock::SAMPLE_DIVIDER,
    endpoint::{Lines, Place, Window},
    memctl::FIRMWARE_VALUES,
};

const MIB: u32 = 1 << 20;
/// What the recorder answers to each read.
const ANSWER: u32 = 0x8765_4321;

/// A design with two banks of RAM, nothing in the controller port, and one
/// device that raises interrupt 10 when its time is over.
#[derive(Default)]
struct Recorder {
    left: Option<u32>,
    elapsed: u32,
    /// How often the board has asked for the next event.
    asked: Cell<u32>,
    lines: Lines,
    /// A read raises the line of interrupt 10.
    raises: bool,
    reads: Vec<Place>,
    writes: Vec<(Place, u32)>,
    begun: Vec<(u8, u32)>,
    ended: Vec<u8>,
    requests: bool,
    taken: u32,
}

impl Endpoint for Recorder {
    const MEMORIES: MemoryProfile = MemoryProfile::board([2 * MIB, 2 * MIB], MIB).unwrap();

    fn wait(&self) -> Option<u32> {
        self.asked.set(self.asked.get() + 1);
        self.left
    }

    fn step(&mut self, clocks: u32, _: u64) -> Option<bool> {
        self.elapsed += clocks;
        if let Some(left) = self.left {
            assert!(clocks <= left, "a round ends at the event");
            self.left = Some(left - clocks).filter(|&left| left > 0);
            self.lines.expansion = self.left.is_none();
        }
        None
    }

    fn reset(&mut self, _: u64) {
        *self = Self::default();
    }

    fn lines(&self) -> Lines {
        self.lines
    }

    fn dma_request(&self, device: Device) -> bool {
        device == Device::Expansion && self.requests
    }

    fn dma_take(&mut self, _: Device) -> u32 {
        self.taken += 1;
        self.taken
    }

    fn read(&mut self, at: Place) -> u32 {
        self.reads.push(at);
        self.lines.expansion |= self.raises;
        ANSWER
    }

    fn write(&mut self, at: Place, value: u32, _: u64) {
        self.writes.push((at, value));
    }

    fn peek(&self, window: Window, offset: u32) -> Option<u8> {
        (window == Window::Expansion1).then_some(offset as u8)
    }

    fn select(&mut self, _: Option<u8>) -> Option<bool> {
        None
    }

    fn byte_begins(&mut self, sent: u8, bit_clocks: u32) {
        self.begun.push((sent, bit_clocks));
    }

    fn byte_ends(&mut self, sent: u8) -> u8 {
        self.ended.push(sent);
        0xff
    }
}

/// A board with the memory control registers as firmware sets them, and both
/// banks of RAM enabled.
fn board() -> CommonBoard<Recorder> {
    let program: Box<[u8]> = vec![0x5a; MIB as usize].into();
    let time = PsxTimebase::new(PsxTimingProfile::Ntsc);
    let mut board = CommonBoard::new(time, Generation::Later, program, Recorder::default());
    for (register, value) in (0x1f80_1000..).step_by(4).zip(FIRMWARE_VALUES) {
        board.store(register, Width::Word, value).unwrap();
    }
    board.store(0x1f80_1060, Width::Word, 0x0c88).unwrap();
    board
}

fn requests(board: &CommonBoard<Recorder>) -> u32 {
    board.interrupts().read_stat()
}

#[test]
fn the_memories_stay_on_the_board() {
    let mut board = board();
    for (index, address) in [0, 2 * MIB - 4, 2 * MIB, 4 * MIB - 4, 0x1f80_0000]
        .into_iter()
        .enumerate()
    {
        let value = 0x1111_0000 + index as u32;
        board.store(address, Width::Word, value).unwrap();
        board
            .store_partial(address, 0x2200_0000, 0xff00_0000)
            .unwrap();
        let expected = 0x2211_0000 + index as u32;
        assert_eq!(board.load(address, Width::Word), Ok(expected));
    }
    assert_eq!(board.ram().len() as u32, 4 * MIB);
    assert_eq!(board.fetch(0x8020_0000), Ok(0x2211_0002));
    assert_eq!(board.fetch(0xbfc0_0000), Ok(0x5a5a_5a5a));
    assert_eq!(board.load(0xbfc0_0102, Width::Half), Ok(0x5a5a));
    board.store(0xbfc0_0000, Width::Word, 0).unwrap();

    let endpoint = &board.endpoint;
    assert!(endpoint.reads.is_empty());
    assert!(endpoint.writes.is_empty());
    assert_eq!(endpoint.elapsed, 0);
    assert_eq!(endpoint.asked.get(), 0);
}

#[test]
fn a_window_gets_the_access_as_it_is() {
    // Expansion 1 and 3 and the CD controller have registers that step or do
    // not step the address. The serial port has none.
    let accesses = [
        (0x1f00_0102, Window::Expansion1, 0x102, Width::Half, true),
        (0x1f80_1801, Window::Cdrom, 1, Width::Byte, false),
        (0x1f80_1054, Window::Serial1, 4, Width::Word, false),
        (0x1f80_2021, Window::Expansion2, 0x21, Width::Byte, false),
        (0xbfa0_0000, Window::Expansion3, 0, Width::Word, true),
    ];
    let mut board = board();
    for (address, window, offset, width, steps) in accesses {
        let place = Place {
            window,
            offset,
            width,
            steps,
        };
        assert_eq!(board.load(address, width), Ok(ANSWER & width.mask()));
        assert_eq!(board.endpoint.reads.pop(), Some(place));
        board.store(address, width, ANSWER).unwrap();
        assert_eq!(board.endpoint.writes.pop(), Some((place, ANSWER)));
    }
    // Code can run from the first and the third window. An arcade BIOS opens
    // the third one to 2 MiB.
    assert!(board.fetch(0x1fb8_286c).is_err());
    board.store(0x1f80_100c, Width::Word, 0x0015_3410).unwrap();
    for (address, window, offset) in [
        (0x1f00_0010, Window::Expansion1, 0x10),
        (0x1fb8_286c, Window::Expansion3, 0x18_286c),
    ] {
        assert_eq!(board.fetch(address), Ok(ANSWER));
        let place = board.endpoint.reads.pop().unwrap();
        assert_eq!((place.window, place.offset), (window, offset));
        assert_eq!(place.width, Width::Word);
    }
    assert!(board.fetch(0x1f80_2000).is_err());
    assert!(board.endpoint.reads.is_empty());
}

#[test]
fn a_look_changes_nothing() {
    let board = board();
    assert_eq!(board.peek(0x9f00_0034), Some(0x34));
    assert_eq!(board.peek(0x1f80_1800), None);
    assert_eq!(board.peek(0x1f80_1070), None);
    assert!(board.endpoint.reads.is_empty());
}

#[test]
fn a_stretch_ends_at_an_event_of_the_endpoint() {
    const EVENT: u32 = 50;
    let mut board = board();
    board.endpoint.left = Some(EVENT);
    board.begin_stretch(u64::MAX);
    for _ in 1..EVENT {
        assert!(board.spend(1));
    }
    assert_eq!(
        board.endpoint.asked.get(),
        1,
        "once, and not per instruction"
    );
    assert_eq!(board.endpoint.elapsed, 0);
    assert!(!board.spend(1));
    assert_eq!(requests(&board), 0);
    board.finish(0);
    assert_eq!(board.endpoint.elapsed, EVENT);
    assert_eq!(requests(&board), u32::from(Source::EXPANSION.bit()));
}

#[test]
fn the_lines_are_interrupts_2_8_and_10() {
    for (lines, bit) in [
        (
            Lines {
                disc: true,
                ..Lines::default()
            },
            2,
        ),
        (
            Lines {
                serial: true,
                ..Lines::default()
            },
            8,
        ),
        (
            Lines {
                expansion: true,
                ..Lines::default()
            },
            10,
        ),
    ] {
        let mut board = board();
        board.endpoint.lines = lines;
        board.sync_interrupts();
        assert_eq!(requests(&board), 1 << bit);
    }
}

#[test]
fn a_fetch_from_expansion_1_takes_the_interrupt_it_raises() {
    const BIT: u32 = 1 << 10;
    let mut board = board();
    board.store(0x1f80_1074, Width::Word, BIT).unwrap();
    assert_eq!(board.fetch(0x1f00_0000), Ok(ANSWER));
    assert_eq!(requests(&board), 0);
    assert!(!board.cpu_line());
    board.endpoint.raises = true;
    assert_eq!(board.fetch(0x1f00_0004), Ok(ANSWER));
    assert_eq!(requests(&board), BIT);
    assert!(board.cpu_line(), "before the board runs on");
}

#[test]
fn an_empty_controller_port_has_no_identity() {
    const BIT: u32 = 0x88;
    let mut board = board();
    board.store(0x1f80_104e, Width::Half, BIT).unwrap();
    board.store(0x1f80_104a, Width::Half, 0x1003).unwrap();
    for (sent, times) in [(0x01, 1), (0x42, 2)] {
        board.store(0x1f80_1040, Width::Byte, sent).unwrap();
        assert_eq!(board.endpoint.begun.len(), times);
        assert_eq!(board.endpoint.begun.last(), Some(&(sent as u8, BIT)));
        board.run(8 * BIT - 1);
        assert_eq!(board.endpoint.ended.len(), times - 1);
        board.run(1);
        assert_eq!(board.endpoint.ended.last(), Some(&(sent as u8)));
        let status = board.load(0x1f80_1044, Width::Half).unwrap();
        assert_eq!(status & 0x82, 0x02, "a byte, and no acknowledge");
        assert_eq!(board.load(0x1f80_1040, Width::Byte), Ok(0xff));
    }
    assert_eq!(requests(&board) & u32::from(Source::Controller.bit()), 0);
}

#[test]
fn channel_5_takes_the_words_of_the_endpoint() {
    let mut board = board();
    board.store(0x1f80_10f0, Width::Word, 0x07e5_4321).unwrap();
    board
        .store(0x1f80_10d0, Width::Word, 2 * MIB + 0x10)
        .unwrap();
    board.store(0x1f80_10d4, Width::Word, 0x0001_0003).unwrap();
    board.store(0x1f80_10d8, Width::Word, 0x0100_0200).unwrap();
    board.serve_transfer();
    assert_eq!(board.endpoint.taken, 0, "no request yet");
    board.endpoint.requests = true;
    board.serve_transfer();
    assert_eq!(board.endpoint.taken, 3);
    for index in 0..3 {
        let word = board.load(2 * MIB + 0x10 + index * 4, Width::Word);
        assert_eq!(word, Ok(index + 1));
    }
    assert!(board.stopped > 0);
    assert!(board.stopped < SAMPLE_DIVIDER);
}

#[test]
fn a_reset_reaches_the_endpoint() {
    let mut board = board();
    board.endpoint.left = Some(1);
    board.run(1);
    assert!(board.endpoint.lines.expansion);
    board.reset();
    assert_eq!(board.endpoint.lines, Lines::default());
    assert_eq!(board.endpoint.elapsed, 0);
    assert_eq!(requests(&board), 0);
}
