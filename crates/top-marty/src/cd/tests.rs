// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use core::ops::{Deref, DerefMut};

use top_disc::{CdSector, CdTrack};
use top_upd71071::{Step, Transfer as Unit};

use super::*;
use crate::dma::{Devices, Dma, Source};
use crate::map::Location;
use crate::memory::{Memory, Windows, tests::memory};

mod audio;
mod drive_times;
mod inspect;
mod subcode;

const US: u64 = MICROSECOND;
const BOTH: u8 = WITH_INTERRUPT | WITH_ANSWER;

/// The disc has data up to this frame, then audio up to the lead-out.
const AUDIO: u32 = 170;
const LEAD_OUT: u32 = 180;

/// The bytes of a sector are different at each place and in each frame.
fn raw(frame: u32) -> [u8; 2352] {
    let mut raw = [0; 2352];
    for (index, byte) in (0..).zip(&mut raw) {
        *byte = (index * 7 + index / 256 + frame * 13) as u8;
    }
    raw
}

fn disc() -> CdMedia {
    let track = |start, index_one, data| CdTrack {
        start,
        index_one,
        data,
    };
    let tracks = vec![track(0, 150, true), track(AUDIO, AUDIO, false)];
    let sectors: Vec<_> = (0..LEAD_OUT)
        .map(|frame| CdSector {
            raw: raw(frame),
            subcode: [0; 96],
        })
        .collect();
    let disc =
        CdMedia::new(tracks.into(), LEAD_OUT).and_then(|disc| disc.with_sectors(sectors.into()));
    let Some(disc) = disc else {
        panic!("not a disc");
    };
    disc
}

/// The controller with its disc.
struct Drive {
    cd: Cd,
    disc: Option<CdMedia>,
}

impl Drive {
    fn new(inserted: bool) -> Self {
        Self {
            cd: Cd::new(),
            disc: inserted.then(disc),
        }
    }

    fn set_disc(&mut self, inserted: bool) {
        self.disc = inserted.then(disc);
        self.cd.change_disc();
    }

    fn advance(&mut self, now: u64) {
        assert!(self.cd.advance(now, self.disc.as_ref()).is_ok());
        assert!(self.cd.validate(now).is_ok());
    }
}

impl Deref for Drive {
    type Target = Cd;

    fn deref(&self) -> &Cd {
        &self.cd
    }
}

impl DerefMut for Drive {
    fn deref_mut(&mut self) -> &mut Cd {
        &mut self.cd
    }
}

fn send(cd: &mut Drive, command: u8) {
    for _ in 0..PARAMETERS {
        cd.write(0x04c4, 0);
    }
    cd.write(0x04c2, command);
}

/// Run the pending command.
fn finish(cd: &mut Drive) {
    let Some(time) = cd.next_event() else {
        panic!("no command runs");
    };
    cd.advance(time);
}

fn packets(cd: &mut Drive) -> Vec<[u8; 4]> {
    let mut packets = Vec::new();
    while cd.peek(0x04c0) & ANSWER != 0 {
        packets.push([(); 4].map(|()| cd.read(0x04c2)));
    }
    packets
}

fn answer(cd: &mut Drive, command: u8) -> Vec<[u8; 4]> {
    send(cd, command);
    finish(cd);
    packets(cd)
}

#[test]
fn each_command_answers_after_its_time() {
    for (code, micros, packet) in [
        (0x80, 1500, [0x00, 0x00, 0, 0]),
        (0x81, 1500, [0x00, 0x00, 0, 0]),
        (0x85, 1500, [0x00, 0x00, 0, 0]),
        (0x87, 1500, [0x01, 0x00, 0, 0]),
        (0x86, 2000, [0x00, 0x00, 0, 0]),
        (0x1f, 2000, [0x00, 0x00, 0, 0]),
        (0x9f, 2000, [0x01, 0x00, 0, 0]),
    ] {
        let mut cd = Drive::new(true);
        cd.advance(7 * US);
        assert_eq!(cd.read(0x04c0), READY);
        send(&mut cd, code | WITH_ANSWER);
        cd.advance((6 + micros) * US);
        assert_eq!((cd.read(0x04c0), cd.read(0x04c2)), (0, 0xff), "{code:02x}");
        cd.advance((7 + micros) * US);
        assert_eq!(cd.read(0x04c0), READY | ANSWER, "{code:02x}");
        assert_eq!(packets(&mut cd), [packet], "{code:02x}");
        assert_eq!(cd.read(0x04c0), READY);
    }
}

#[test]
fn an_unknown_command_is_refused_and_changes_nothing() {
    for code in [0x07, 0x1e, 0x82, 0x88, 0x9e] {
        let mut cd = Drive::new(true);
        cd.set_disc(true);
        assert_eq!(answer(&mut cd, code | WITH_ANSWER), [[0x01, 0, 0, 0]]);
        // The change is still to be reported.
        assert_eq!(answer(&mut cd, 0xa0), [[0x21, 0x08, 0, 0]]);
    }
}

#[test]
fn a_missing_or_changed_disc_is_reported() {
    let mut cd = Drive::new(false);
    for command in [0xa0, 0xa1, 0xa5, 0xa6, 0xa7, 0x3f] {
        assert_eq!(
            answer(&mut cd, command),
            [[0x00, 0x09, 0, 0]],
            "{command:02x}"
        );
    }
    assert_eq!(answer(&mut cd, 0xbf), [[0x01, 0x09, 0, 0]]);
    cd.set_disc(true);
    assert_eq!(answer(&mut cd, 0xa0), [[0x21, 0x08, 0, 0]]);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, 0x00, 0, 0]]);
    // Without a disc the change waits.
    cd.set_disc(false);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, 0x09, 0, 0]]);
    cd.set_disc(true);
    assert_eq!(answer(&mut cd, 0xa7), [[0x21, 0x08, 0, 0]]);
}

#[test]
fn a_command_without_the_answer_bit_is_silent() {
    for command in [0x80, 0x80 | WITH_INTERRUPT, 0x82 | WITH_INTERRUPT] {
        let mut cd = Drive::new(true);
        cd.write(0x04c0, REQUEST_ENABLE);
        send(&mut cd, command);
        assert_eq!(cd.read(0x04c0), 0);
        finish(&mut cd);
        assert_eq!((cd.read(0x04c0), cd.interrupt()), (READY, false));
    }
}

#[test]
fn the_interrupt_needs_its_bit_and_its_enable() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    assert_eq!(answer(&mut cd, 0x80 | WITH_ANSWER).len(), 1);
    assert!(!cd.interrupt());
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    assert!(cd.interrupt());
    assert_eq!(cd.read(0x04c0), READY | ANSWER | REQUEST);
    // Reading the packet leaves the request, and so does the enable.
    packets(&mut cd);
    cd.write(0x04c0, 0);
    assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY | REQUEST));
    cd.write(0x04c0, REQUEST_ENABLE);
    assert!(cd.interrupt());
    cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY));
}

#[test]
fn every_packet_left_requests_the_interrupt_again() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    for _ in 0..2 {
        send(&mut cd, 0x80 | BOTH);
        finish(&mut cd);
        cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    }
    for _ in 0..3 {
        cd.read(0x04c2);
        assert!(!cd.interrupt());
    }
    cd.read(0x04c2);
    assert!(cd.interrupt());
    cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    assert_eq!(packets(&mut cd).len(), 1);
    assert!(!cd.interrupt());
}

#[test]
fn the_last_command_decides_the_requests_of_the_packets_left() {
    let mut cd = Drive::new(true);
    for command in [0x80 | BOTH, 0x80 | BOTH, 0x80] {
        send(&mut cd, command);
        finish(&mut cd);
        cd.write(0x04c0, REQUEST);
    }
    assert_eq!(packets(&mut cd).len(), 2);
    assert_eq!(cd.read(0x04c0), READY);
}

#[test]
fn a_command_before_the_acknowledge_keeps_the_request_bits() {
    let mut cd = Drive::new(true);
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    packets(&mut cd);
    assert_eq!(answer(&mut cd, 0x80).len(), 1);
    cd.write(0x04c0, REQUEST);
    assert_eq!(answer(&mut cd, 0x80).len(), 0);
}

#[test]
fn a_command_starts_with_its_eighth_parameter() {
    let mut cd = Drive::new(true);
    cd.write(0x04c2, 0xa0);
    for value in 1..=8 {
        assert_eq!(cd.next_event(), None);
        cd.write(0x04c4, value);
    }
    assert_eq!(cd.next_event(), Some(1500 * US));
    finish(&mut cd);
    // The window keeps the last eight.
    for value in 1..=10 {
        cd.write(0x04c4, value);
    }
    assert_eq!(cd.parameters, [3, 4, 5, 6, 7, 8, 9, 10]);
    // The table of contents does not wait for them.
    let mut cd = Drive::new(true);
    cd.write(0x04c2, TABLE_OF_CONTENTS | WITH_ANSWER);
    assert_eq!(cd.next_event(), Some(2000 * US));
}

#[test]
fn a_new_command_replaces_one_without_an_answer() {
    let mut cd = Drive::new(true);
    send(&mut cd, 0xa0);
    cd.advance(1000 * US);
    send(&mut cd, 0xa2);
    assert_eq!(cd.next_event(), Some(3000 * US));
    cd.advance(3000 * US);
    assert_eq!(packets(&mut cd), [[0x01, 0, 0, 0]]);
}

#[test]
fn a_reset_drops_the_command_and_the_answers() {
    let mut cd = Drive::new(true);
    cd.set_disc(true);
    // Refused, so the change of the disc stays to be reported.
    send(&mut cd, 0x82 | BOTH);
    finish(&mut cd);
    send(&mut cd, 0x80 | BOTH);
    cd.write(0x04c4, 9);
    cd.write(0x04c0, RESET | REQUEST_ENABLE);
    assert_eq!((cd.read(0x04c0), cd.next_event()), (READY, None));
    assert!(!cd.interrupt());
    assert!(cd.validate(2000 * US).is_ok());
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    // The enable came with the reset.
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
}

#[test]
fn a_reset_or_a_new_disc_before_the_answer() {
    let mut cd = Drive::new(true);
    send(&mut cd, 0xa0);
    cd.advance(1500 * US - 1);
    cd.set_disc(true);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
    let now = cd.now;
    send(&mut cd, 0xa0);
    cd.advance(now + 1500 * US - 1);
    cd.write(0x04c0, RESET);
    cd.advance(now + 1500 * US);
    assert_eq!(cd.read(0x04c0), READY);
}

#[test]
fn an_answer_past_the_end_of_the_clock_stops_at_its_end() {
    let mut cd = Drive::new(true);
    cd.advance(u64::MAX - 1);
    send(&mut cd, 0xa0);
    assert_eq!(cd.next_event(), Some(u64::MAX));
    assert!(cd.validate(u64::MAX - 1).is_ok());
}

#[test]
fn a_full_queue_loses_the_packet() {
    let mut cd = Drive::new(true);
    // Start in the middle, so the ring wraps.
    for _ in 0..100 {
        answer(&mut cd, 0xa0);
    }
    for _ in 0..256 {
        send(&mut cd, 0xa0);
        finish(&mut cd);
    }
    send(&mut cd, 0xa2);
    finish(&mut cd);
    let all = packets(&mut cd);
    assert_eq!(all.len(), 256);
    assert!(all.iter().all(|packet| *packet == [0; 4]));
}

#[test]
fn state_validation() {
    let mut cd = Cd::new();
    assert!(cd.advance(10 * US, None).is_ok());
    for _ in 0..PARAMETERS {
        cd.write(0x04c4, 0);
    }
    cd.write(0x04c2, 0xa0);
    let ok = |change: fn(&mut Cd)| {
        let mut cd = cd;
        change(&mut cd);
        cd.validate(10 * US).is_ok()
    };
    assert!(ok(|_| {}));
    assert!(cd.validate(11 * US).is_err());
    for change in [
        |cd| cd.answer_at = Some(10 * US - 1),
        |cd| cd.answer_at = Some(2011 * US),
        |cd| cd.event_at = Some(10 * US - 1),
        |cd| cd.event_at = Some(3_000_000 * US),
        |cd| cd.holds_at = Some(400_000 * US),
        |cd| cd.enables = 4,
        |cd| cd.head = 1,
        |cd| cd.head = QUEUE,
        |cd| cd.waiting = QUEUE + 4,
        |cd| cd.parameter_count = 9,
        |cd| (cd.pending, cd.parameter_count) = (true, 8),
        |cd| cd.state = NO_DISC,
        |cd| cd.transfer = Transfer::Ready,
        |cd| (cd.transfer, cd.end) = (Transfer::Dma, SECTOR as u16 + 1),
        |cd| cd.finish_waits = true,
        |cd| (cd.event, cd.event_at) = (Event::Lose, Some(20 * US)),
        |cd| (cd.event, cd.event_at) = (Event::Finish, Some(20 * US)),
        |cd| (cd.transfer, cd.end, cd.event_at) = (Transfer::Dma, 1, Some(20 * US)),
        |cd| cd.place = FRAMES + 1,
        |cd| cd.last_frame = FRAMES,
        |cd| cd.last_frame = u32::MAX,
        |cd| (cd.frame, cd.pickup) = (2, 2),
        |cd| cd.pickup = 4,
        |cd| (cd.frame, cd.last_frame) = (1, 1),
        // The sector is handed out before the pickup has it.
        |cd| (cd.transfer, cd.end, cd.pickup_at) = (Transfer::Dma, 1, 11 * US),
        |cd| (cd.event_at, cd.pickup_at) = (Some(20 * US), 21 * US),
    ] as [fn(&mut Cd); 26]
    {
        assert!(!ok(change));
    }
}

fn bcd(value: u32) -> u8 {
    (value / 10 * 16 + value % 10) as u8
}

/// Start a read of absolute frames, and return when its answer came.
fn read(cd: &mut Drive, command: u8, first: u32, last: u32) -> u64 {
    for frame in [first, last] {
        for part in [frame / 4500, frame / 75 % 60, frame % 75] {
            cd.write(0x04c4, bcd(part));
        }
    }
    cd.write(0x04c4, 0);
    cd.write(0x04c4, 0);
    cd.write(0x04c2, command);
    finish(cd);
    cd.now
}

/// When the first sector of a read comes.
fn sector_at(cd: &Drive) -> u64 {
    assert_eq!(cd.event, Event::Sector);
    cd.event_at.unwrap_or_default()
}

/// Run the drive until it needs software.
fn settle(cd: &mut Drive) {
    while cd.next_event().is_some() {
        finish(cd);
    }
}

fn acknowledge(cd: &mut Drive) {
    cd.write(0x04c0, REQUEST | DMA_END | ENABLES);
}

/// Take the sector that is ready with the processor.
fn by_processor(cd: &mut Drive) -> Vec<u8> {
    cd.write(0x04c6, START_PROCESSOR);
    let mut bytes = Vec::new();
    while cd.read(0x04c0) & PROCESSOR != 0 {
        bytes.push(cd.read(0x04c4));
    }
    bytes
}

struct NoWindows;

impl Windows for NoWindows {
    fn read(&mut self, _: Location, _: bool) -> u16 {
        panic!("no window");
    }

    fn write(&mut self, _: Location, _: u16, _: bool) {
        panic!("no window");
    }
}

struct Board<'a>(&'a mut Cd);

impl Devices for Board<'_> {
    fn read(&mut self, source: Source, word: bool) -> u16 {
        assert_eq!(source, Source::Cd);
        self.0.dma_read(word)
    }

    fn write(&mut self, _: Source, _: u16, _: bool) {
        panic!("the CD controller takes no data");
    }
}

/// Take the sector that is ready through channel 3, programmed for `units`.
fn by_dma(cd: &mut Drive, word: bool, units: u16) -> Vec<u8> {
    const ADDRESS: u32 = 0x18_0000;
    let mut memory: Memory = memory();
    let mut dma = Dma::POWER_ON;
    let [low, high] = (units - 1).to_le_bytes();
    let mode = if word { 0x05 } else { 0x04 };
    let control = if word { 2 } else { 0 };
    for (port, value) in [
        (0xa0, control),
        (0xa1, 3),
        (0xaa, mode),
        (0xa2, low),
        (0xa3, high),
    ] {
        dma.write(port, value);
    }
    for (port, value) in (0xa4..).zip(ADDRESS.to_le_bytes()) {
        dma.write(port, value);
    }
    dma.write(0xaf, 0x07);
    cd.write(0x04c6, START_DMA);
    let mut count = 0;
    loop {
        dma.set_request(Source::Cd, cd.dma_request());
        if !dma.bus_request() {
            break;
        }
        if let Step::Transfer(Unit { terminal_count, .. }) =
            dma.step(&mut memory, &mut NoWindows, &mut Board(cd))
        {
            count += 1 + u32::from(word);
            if terminal_count {
                cd.dma_terminal_count();
            }
        }
    }
    (0..count)
        .map(|offset| memory.read(ADDRESS + offset, false, &mut NoWindows) as u8)
        .collect()
}

#[test]
fn both_transfers_give_the_same_bytes() {
    for (code, bytes) in [
        (READ_MODE_1, 16..2064),
        (READ_MODE_2, 16..2352),
        (READ_RAW, 12..2352),
    ] {
        for kind in 0..3 {
            let mut cd = Drive::new(true);
            read(&mut cd, code | WITH_ANSWER, 152, 153);
            assert_eq!(packets(&mut cd), [[0x00, IDLE, 0, 0]]);
            for frame in [152, 153] {
                finish(&mut cd);
                assert_eq!(packets(&mut cd), [[0x22, 0x02, 0, 0]]);
                let taken = match kind {
                    0 => by_processor(&mut cd),
                    // The controller ends the transfer, not the count.
                    1 => by_dma(&mut cd, false, 4095),
                    _ => by_dma(&mut cd, true, 2047),
                };
                assert!(taken == raw(frame)[bytes.clone()], "{code} {kind} {frame}");
                assert_eq!(cd.read(0x04c0) & DMA_END != 0, kind != 0);
                assert_eq!(cd.read(0x04c0) & (DMA | PROCESSOR), 0);
            }
            settle(&mut cd);
            assert_eq!(packets(&mut cd), [[0x06, 0x02, 0, 0]]);
        }
    }
}

#[test]
fn a_transfer_shows_its_kind_and_data() {
    let mut cd = Drive::new(true);
    // Nothing to transfer yet.
    cd.write(0x04c6, START_DMA | START_PROCESSOR);
    assert_eq!((cd.read(0x04c0), cd.read(0x04c4)), (READY, 0));
    assert_eq!(cd.dma_read(true), 0xffff);
    read(&mut cd, READ_MODE_1, 150, 160);
    finish(&mut cd);
    packets(&mut cd);
    acknowledge(&mut cd);
    cd.write(0x04c6, 0xe7);
    assert_eq!((cd.read(0x04c0), cd.read(0x04c4)), (READY, 0));
    // DMA wins, and the second start does nothing.
    cd.write(0x04c6, START_DMA | START_PROCESSOR);
    cd.write(0x04c6, START_PROCESSOR);
    assert_eq!((cd.read(0x04c0), cd.dma_request()), (READY | DMA, true));
    assert_eq!(cd.read(0x04c4), 0);
    let data = raw(150);
    assert_eq!(cd.dma_read(false), u16::from(data[16]));
    assert_eq!(cd.dma_read(true).to_le_bytes(), data[17..19]);
    // The count ends early: the rest of the sector is lost.
    cd.dma_terminal_count();
    assert_eq!(
        (cd.read(0x04c0), cd.dma_request()),
        (READY | DMA_END, false)
    );
    finish(&mut cd);
    cd.write(0x04c6, START_PROCESSOR);
    assert_eq!(cd.read(0x04c0) & (DMA | PROCESSOR), PROCESSOR);
    assert_eq!(cd.dma_read(true), 0xffff);
    cd.dma_terminal_count();
    assert_eq!(
        (cd.peek(0x04c4), cd.read(0x04c4)),
        (raw(151)[16], raw(151)[16])
    );
    assert_eq!(cd.read(0x04c4), raw(151)[17]);
}

#[test]
fn the_read_ends_without_the_last_transfer() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, ENABLES);
    read(&mut cd, READ_MODE_1 | BOTH, 150, 150);
    let start = sector_at(&cd);
    acknowledge(&mut cd);
    finish(&mut cd);
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd).len(), 2);
    acknowledge(&mut cd);
    finish(&mut cd);
    assert_eq!(cd.now, start + 800 * US);
    assert_eq!(cd.next_event(), None);
    // The packet is there, but its request waits for the transfer.
    assert_eq!((cd.read(0x04c0), cd.interrupt()), (READY | ANSWER, false));
    assert_eq!(by_processor(&mut cd), raw(150)[16..2064]);
    assert_eq!(
        (cd.read(0x04c0), cd.interrupt()),
        (READY | ANSWER | REQUEST, true)
    );
    assert_eq!(packets(&mut cd), [[0x06, 0x02, 0, 0]]);
    // Only once.
    settle(&mut cd);
    assert_eq!(packets(&mut cd).len(), 0);
}

#[test]
fn the_read_ends_after_a_last_transfer_that_runs() {
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    let start = sector_at(&cd);
    finish(&mut cd);
    packets(&mut cd);
    cd.write(0x04c6, START_PROCESSOR);
    cd.read(0x04c4);
    settle(&mut cd);
    assert_eq!(packets(&mut cd).len(), 0);
    cd.advance(start + 5000 * US);
    for _ in 1..2048 {
        cd.read(0x04c4);
    }
    finish(&mut cd);
    assert_eq!(cd.now, start + 6000 * US);
    assert_eq!(packets(&mut cd), [[0x06, 0x02, 0, 0]]);
}

#[test]
fn the_buffer_holds_three_sectors() {
    // Software takes the first sector after `wait` microseconds and the others
    // at once.
    let arrivals = |wait: u64| {
        let mut cd = Drive::new(true);
        read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 156);
        let start = sector_at(&cd);
        finish(&mut cd);
        cd.advance(start + wait * US);
        let mut times = Vec::new();
        while times.len() < 6 {
            by_processor(&mut cd);
            finish(&mut cd);
            times.push(cd.now - start);
        }
        times
    };
    let ms = 1000 * US;
    // A fast reader gets each sector when the pickup has read it.
    assert_eq!(arrivals(0), [1, 2, 3, 4, 5, 6].map(|n| n * CD_SECTOR));
    // One more sector came during the wait. The pickup did not stop.
    assert_eq!(
        arrivals(20_000)[..4],
        [21 * ms, 2 * CD_SECTOR, 3 * CD_SECTOR, 4 * CD_SECTOR]
    );
    // The full buffer stopped it, and one free place starts it again.
    let wait = 90 * ms;
    let again = wait + CD_SECTOR;
    assert_eq!(
        arrivals(90_000)[..4],
        [wait + ms, wait + 2 * ms, again, again + CD_SECTOR]
    );
}

#[test]
fn a_sector_that_nobody_takes_is_lost() {
    for (command, interrupt) in [
        (READ_MODE_1 | BOTH, true),
        (READ_MODE_1 | WITH_ANSWER, false),
    ] {
        let mut cd = Drive::new(true);
        cd.write(0x04c0, ENABLES);
        read(&mut cd, command, 150, 160);
        let start = sector_at(&cd);
        packets(&mut cd);
        acknowledge(&mut cd);
        finish(&mut cd);
        // One packet is half read.
        assert_eq!([(); 2].map(|()| cd.read(0x04c2)), [0x22, 0x02]);
        cd.advance(start + 100_000 * US - 1);
        assert_eq!(cd.waiting, 2);
        cd.advance(start + 100_000 * US);
        assert_eq!((cd.interrupt(), cd.next_event()), (interrupt, None));
        assert_eq!([(); 2].map(|()| cd.read(0x04c2)), [0, 0]);
        assert_eq!(packets(&mut cd), [[0x21, 0x0f, 0, 0]]);
        cd.write(0x04c6, START_PROCESSOR);
        assert_eq!(cd.read(0x04c0) & PROCESSOR, 0);
    }
    // A transfer that started in time may take longer.
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
    finish(&mut cd);
    cd.write(0x04c6, START_PROCESSOR);
    assert_eq!(cd.next_event(), None);
}

#[test]
fn requests_of_a_read() {
    // The answer goes to the interrupt line whatever the command asks, and a
    // sector sets the request without the line.
    for command in [0, WITH_ANSWER, WITH_INTERRUPT, BOTH] {
        let mut cd = Drive::new(true);
        cd.write(0x04c0, ENABLES);
        read(&mut cd, command | READ_MODE_1, 150, 150);
        assert!(cd.interrupt());
        acknowledge(&mut cd);
        packets(&mut cd);
        acknowledge(&mut cd);
        finish(&mut cd);
        assert_eq!(cd.read(0x04c0), READY | ANSWER | REQUEST);
        assert_eq!(cd.interrupt(), command == BOTH);
        packets(&mut cd);
        by_dma(&mut cd, false, 2048);
        assert_eq!(cd.read(0x04c0), READY | DMA_END | REQUEST);
        // The end of the transfer has its own enable and its own clear.
        cd.write(0x04c0, REQUEST | DMA_END_ENABLE);
        assert!(cd.interrupt());
        cd.write(0x04c0, REQUEST_ENABLE);
        assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY | DMA_END));
        cd.write(0x04c0, DMA_END | ENABLES);
        assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY));
        finish(&mut cd);
        let asked = command & WITH_ANSWER != 0;
        assert_eq!(cd.read(0x04c0) & REQUEST != 0, asked, "{command:02x}");
        assert_eq!(cd.interrupt(), command == BOTH);
        assert_eq!(packets(&mut cd), [[0x06, 0x02, 0, 0]]);
    }
    // Without the enable, the answer of the read sets no request.
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | BOTH, 150, 150);
    assert_eq!(cd.read(0x04c0), READY | ANSWER);
}

#[test]
fn a_request_stays_on_the_line_when_a_packet_without_it_follows() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, ENABLES);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    finish(&mut cd);
    assert!(cd.interrupt());
    acknowledge(&mut cd);
    assert!(!cd.interrupt());
}

#[test]
fn reads_that_fail() {
    let answers = |first, last| {
        let mut cd = Drive::new(true);
        let start = read(&mut cd, READ_MODE_1 | BOTH, first, last);
        settle(&mut cd);
        (cd.now - start, packets(&mut cd))
    };
    let accepted = [0x00, 0x00, 0, 0];
    let failed = [0x21, 0x80, 0, 0];
    // The end comes before the start.
    assert_eq!(answers(151, 150), (0, vec![[0x01, 0, 0, 0]]));
    // The lead-in: the drive never answers. The lead-out.
    assert_eq!(answers(149, 151), (0, vec![accepted]));
    let late = 2_650_000 * US;
    assert_eq!(answers(LEAD_OUT, LEAD_OUT), (late, vec![accepted, failed]));
    // Audio.
    let mut cd = Drive::new(true);
    let start = read(&mut cd, READ_MODE_1 | BOTH, AUDIO, AUDIO);
    let audio = sector_at(&cd) - start + 2 * drive::turn(AUDIO);
    assert_eq!(answers(AUDIO, AUDIO), (audio, vec![accepted, failed]));
    // The drive reads on after an error.
    settle(&mut cd);
    packets(&mut cd);
    acknowledge(&mut cd);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    finish(&mut cd);
    let ready = [[0x00, HOLDS, 0, 0], [0x22, READS, 0, 0]];
    assert_eq!(packets(&mut cd), ready);
    assert_eq!(by_processor(&mut cd), raw(150)[16..2064]);
    // Not a decimal position.
    let mut cd = Drive::new(true);
    for byte in [0, 2, 0x0a, 0, 2, 0x10, 0, 0] {
        cd.write(0x04c4, byte);
    }
    cd.write(0x04c2, READ_MODE_1);
    settle(&mut cd);
    assert_eq!(packets(&mut cd), [[0x01, 0, 0, 0]]);
    // No disc.
    let mut cd = Drive::new(false);
    read(&mut cd, READ_MODE_1 | BOTH, 150, 150);
    assert_eq!((cd.next_event(), cd.read(0x04c0)), (None, READY | ANSWER));
    assert_eq!(packets(&mut cd), [[0x21, 0x09, 0, 0]]);
}

#[test]
fn a_read_reaches_the_audio_after_the_data() {
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, AUDIO - 1, AUDIO + 5);
    finish(&mut cd);
    by_processor(&mut cd);
    settle(&mut cd);
    let kinds: Vec<_> = packets(&mut cd)
        .iter()
        .map(|packet| packet[..2].to_vec())
        .collect();
    assert_eq!(kinds, [[0x00, 0x00], [0x22, 0x02], [0x21, 0x80]]);
    // The drive holds its position after an error.
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
}

#[test]
fn the_state_during_and_after_a_read() {
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 151);
    packets(&mut cd);
    // The question for the state leaves the read alone.
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, READS, 0, 0]]);
    for _ in 0..2 {
        finish(&mut cd);
        by_processor(&mut cd);
    }
    settle(&mut cd);
    let end = cd.now;
    assert_eq!(packets(&mut cd).last(), Some(&[0x06, 0x02, 0, 0]));
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, READS, 0, 0]]);
    cd.advance(end + drive::turn(151) - 1500 * US);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, HOLDS, 0, 0]]);
}

#[test]
fn another_command_stops_a_read() {
    for start in [false, true] {
        let mut cd = Drive::new(true);
        read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
        finish(&mut cd);
        if start {
            cd.write(0x04c6, START_DMA);
        }
        packets(&mut cd);
        send(&mut cd, 0xa1);
        // The transfer can go on until the answer.
        assert_eq!(cd.dma_request(), start);
        settle(&mut cd);
        assert!(!cd.dma_request());
        assert_eq!(packets(&mut cd), [[0x00, 0x02, 0, 0]]);
        cd.write(0x04c6, START_PROCESSOR);
        assert_eq!(cd.read(0x04c0) & PROCESSOR, 0);
    }
    // The sector ends before the answer, and no other follows.
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
    finish(&mut cd);
    packets(&mut cd);
    send(&mut cd, 0xa1);
    by_processor(&mut cd);
    settle(&mut cd);
    assert_eq!(packets(&mut cd).len(), 1);
}

#[test]
fn a_reset_or_another_disc_stops_a_read() {
    for reset in [false, true] {
        for ready in [false, true] {
            let mut cd = Drive::new(true);
            read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
            if ready {
                finish(&mut cd);
                by_dma(&mut cd, false, 2048);
                finish(&mut cd);
                cd.write(0x04c6, START_DMA);
            }
            packets(&mut cd);
            if reset {
                cd.write(0x04c0, RESET);
            } else {
                cd.set_disc(true);
            }
            assert_eq!((cd.next_event(), cd.dma_request()), (None, false));
            // The end of the DMA transfer stays.
            assert_eq!(cd.read(0x04c0) & DMA_END != 0, ready);
            let packet = if reset {
                [0, READS, 0, 0]
            } else {
                [0x21, 0x08, 0, 0]
            };
            assert_eq!(answer(&mut cd, 0xa0), [packet]);
        }
    }
}

#[test]
fn one_long_step_equals_many_short_ones() {
    let mut long = Drive::new(true);
    read(&mut long, READ_MODE_1 | BOTH, 150, 151);
    let mut short = Drive::new(true);
    read(&mut short, READ_MODE_1 | BOTH, 150, 151);
    for cd in [&mut long, &mut short] {
        send(cd, 0xa0);
    }
    let end = short.now + 300_000 * US;
    settle(&mut short);
    short.advance(end);
    long.advance(end);
    assert_eq!(long.cd, short.cd);
}

#[test]
fn every_state_of_a_read_is_valid() {
    let mut cd = Drive::new(true);
    read(&mut cd, 0x62, 150, 158);
    for sector in 0.. {
        let Some(time) = cd.next_event() else {
            break;
        };
        for time in [time - 1, time] {
            cd.advance(time);
            assert!(cd.validate(time).is_ok(), "sector {sector}");
        }
        if cd.peek(0x04c0) & ANSWER == 0 {
            continue;
        }
        packets(&mut cd);
        // Some transfers are quick, others let the buffer fill.
        cd.advance(time + sector % 3 * 45_000 * US);
        cd.write(0x04c6, START_DMA);
        assert!(cd.validate(cd.now).is_ok(), "sector {sector}");
        cd.dma_terminal_count();
        assert!(cd.validate(cd.now).is_ok(), "sector {sector}");
    }
    assert!(cd.finished);
}

#[test]
fn a_host_that_cannot_read_stops_the_time() {
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 150);
    // The same disc without its sectors.
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let empty = CdMedia::new(vec![track].into(), LEAD_OUT);
    let time = cd.next_event();
    assert!(cd.cd.advance(u64::MAX, empty.as_ref()).is_err());
    assert_eq!((cd.next_event(), Some(cd.now)), (time, time));
    assert!(cd.validate(cd.now).is_ok());
    finish(&mut cd);
    assert_eq!(packets(&mut cd).len(), 2);
}

#[test]
fn faster_cd_scales_seek_and_data_read_while_keeping_audio_stock() {
    let run_read_at = |speed: CdSpeed| -> (u64, Vec<u64>, Vec<u8>) {
        let mut cd = Drive::new(true);
        // Read four Mode 1 sectors (150..=153) via processor port 04C4h.
        let params = [0x00, 0x02, 0x00, 0x00, 0x02, 0x03, 0, 0];
        for byte in params {
            cd.write(0x04c4, byte);
        }
        cd.write(0x04c2, READ_MODE_1 | BOTH);
        let mut arrivals = Vec::new();
        let mut data = Vec::new();
        let mut finished_at = 0;
        while let Some(time) = cd.next_event() {
            cd.cd
                .advance_with_speed(time, cd.disc.as_ref(), speed)
                .unwrap();
            assert_eq!(cd.cd.validate(time), Ok(()));
            while cd.peek(0x04c0) & ANSWER != 0 {
                let pkt: [u8; 4] = core::array::from_fn(|_| cd.cd.read_with_speed(0x04c2, speed));
                if pkt[0] == SECTOR_READY {
                    arrivals.push(time);
                    cd.write(0x04c6, START_PROCESSOR);
                    for _ in 0..MODE_1_BYTES {
                        data.push(cd.cd.read_with_speed(0x04c4, speed));
                    }
                } else if pkt[0] == READ_FINISHED {
                    finished_at = time;
                }
            }
        }
        (finished_at, arrivals, data)
    };

    // Stock X1 via advance_with_speed matches advance bit-for-bit.
    let (stock_end, stock_arrivals, stock_data) = run_read_at(CdSpeed::X1);
    assert_eq!(stock_arrivals.len(), 4);
    assert_eq!(stock_data.len(), 4 * usize::from(MODE_1_BYTES));
    assert_eq!(stock_arrivals[2] - stock_arrivals[1], CD_SECTOR);
    assert_eq!(stock_arrivals[3] - stock_arrivals[2], CD_SECTOR);

    let mut prev_end = stock_end;
    for speed in [CdSpeed::X2, CdSpeed::X4, CdSpeed::X8] {
        let (end, arrivals, data) = run_read_at(speed);
        assert_eq!(data, stock_data, "{speed:?} must deliver identical bytes");
        assert_eq!(arrivals.len(), 4);
        assert!(end < prev_end, "{speed:?}: {end} < {prev_end}");
        assert_eq!(arrivals[2] - arrivals[1], speed.sector_time());
        assert_eq!(arrivals[3] - arrivals[2], speed.sector_time());
        prev_end = end;
    }

    // Seek timing scales down deterministically with CdSpeed.
    let run_seek_at = |speed: CdSpeed| -> u64 {
        let mut cd = Drive::new(true);
        let params = [0x00, 0x02, 0x19, 0, 0, 0, 0, 0]; // frame 175
        for byte in params {
            cd.write(0x04c4, byte);
        }
        cd.write(0x04c2, SEEK | BOTH);
        let mut arrived = 0;
        while let Some(time) = cd.next_event() {
            cd.cd
                .advance_with_speed(time, cd.disc.as_ref(), speed)
                .unwrap();
            assert_eq!(cd.cd.validate(time), Ok(()));
            while cd.peek(0x04c0) & ANSWER != 0 {
                let pkt: [u8; 4] = core::array::from_fn(|_| cd.cd.read_with_speed(0x04c2, speed));
                if pkt[0] == SEEK_FINISHED {
                    arrived = time;
                }
            }
        }
        arrived
    };
    let seek_1x = run_seek_at(CdSpeed::X1);
    let seek_2x = run_seek_at(CdSpeed::X2);
    let seek_4x = run_seek_at(CdSpeed::X4);
    let seek_8x = run_seek_at(CdSpeed::X8);
    assert!(seek_1x > seek_2x && seek_2x > seek_4x && seek_4x > seek_8x);

    // CD-DA audio playback stays strictly stock 1× even under CdSpeed::X8.
    let play_audio_at = |speed: CdSpeed| -> (u64, Vec<(u64, [i16; 2])>) {
        let mut cd = Drive::new(true);
        let params = [0x00, 0x02, 0x20, 0x00, 0x02, 0x22, 0, 0]; // frames 170..172 (audio track)
        for byte in params {
            cd.write(0x04c4, byte);
        }
        cd.write(0x04c2, PLAY | BOTH);
        let mut levels = Vec::new();
        let mut ended = 0;
        while let Some(time) = cd.next_event() {
            cd.cd.sound(time, |t, s| levels.push((t, s)));
            cd.cd
                .advance_with_speed(time, cd.disc.as_ref(), speed)
                .unwrap();
            assert_eq!(cd.cd.validate(time), Ok(()));
            while cd.peek(0x04c0) & ANSWER != 0 {
                let pkt: [u8; 4] = core::array::from_fn(|_| cd.cd.read_with_speed(0x04c2, speed));
                if pkt[0] == PLAY_FINISHED {
                    ended = time;
                }
            }
        }
        (ended, levels)
    };
    assert_eq!(play_audio_at(CdSpeed::X8), play_audio_at(CdSpeed::X1));
}
