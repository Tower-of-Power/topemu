// SPDX-License-Identifier: MPL-2.0
//! A host that moves one byte at a time over the bus.

use alloc::{boxed::Box, vec, vec::Vec};

use top_disc::{CdMedia, CdSector, CdTrack, cdrom, mode2};
use top_scsi::{
    bus::{ScsiBus, ScsiInitiator, ScsiPhase},
    position::bcd_msf,
};
use top_state::{Pod, Put};

use super::*;

const ID: u8 = 3;
const MEMORY: MemId = MemId {
    path: *b"TEST",
    key: 1,
};
/// Data sectors, then audio sectors up to the lead-out.
const DATA: u32 = 40;
const LEAD_OUT: u32 = 44;
const DAMAGED: u8 = 30;

const INQUIRY: &[u8; 36] = b"\x05\x80\x02\x02\x1f\0\0\0MAKER   DRIVE           1.00";

fn vendor(unit: &mut Unit<'_>, cdb: &Cdb, list: Option<&[u8]>) -> Option<Reply> {
    match (cdb[0], list) {
        (0xC0, _) => Some(unit.eject().map_or_else(Reply::Error, |()| Reply::Done)),
        (0xC1, _) => Some(Reply::Data(vec![unit.last_track()])),
        (0xCE, None) => Some(Reply::Receive(2)),
        (0xCE, Some(list)) if list == [0x12, 0x34] => Some(Reply::Done),
        (0xCE, Some(_)) => Some(Reply::Error([5, 0x26, 0])),
        _ => None,
    }
}

static PROFILE: Profile = Profile {
    vendor,
    pages: &[
        Page {
            code: 0x0E,
            default: &[4, 0, 0],
            changeable: &[6, 0, 0xFF],
        },
        Page {
            code: 0x30,
            default: b"MAKER",
            changeable: &[0; 5],
        },
    ],
    formats: &[
        Format {
            density: 0,
            length: 2048,
            window: Window::User,
        },
        Format {
            density: 0,
            length: 512,
            window: Window::User,
        },
        Format {
            density: 0,
            length: 2340,
            window: Window::Raw(12),
        },
    ],
    no_medium: [2, 0xB0, 0],
    buffer: 4096,
    ..standard(INQUIRY, 4)
};

/// Byte `at` of the user data of a sector.
fn pattern(sector: u32, at: usize) -> u8 {
    (sector as usize * 7 + at / 512 * 16 + at).to_le_bytes()[0]
}

/// A stereo sample of an audio sector.
fn samples(sector: u32, sample: usize) -> [i16; 2] {
    let left = i16::try_from(sector as usize * 600 + sample).unwrap();
    [left, -left / 2]
}

fn sector(lba: u32) -> CdSector {
    let mut raw = [0; 2352];
    if lba < DATA {
        raw[..12].copy_from_slice(&mode2::SYNC);
        raw[12..15].copy_from_slice(&bcd_msf(lba + 150));
        raw[15] = 1;
        for (at, byte) in raw[16..2064].iter_mut().enumerate() {
            *byte = pattern(lba, at);
        }
        let edc = cdrom::edc(&raw[..2064]).to_le_bytes();
        raw[2064..2068].copy_from_slice(&edc);
        if lba == u32::from(DAMAGED) {
            raw[100..1500].fill(0x5A);
        }
    } else {
        for (sample, bytes) in raw.chunks_mut(4).enumerate() {
            let [left, right] = samples(lba, sample).map(i16::to_le_bytes);
            bytes.copy_from_slice(&[left[0], left[1], right[0], right[1]]);
        }
    }
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn disc() -> CdMedia {
    disc_of([true, false])
}

/// Two tracks, each with data or audio.
fn disc_of(kinds: [bool; 2]) -> CdMedia {
    let track = |start, index_one, data| CdTrack {
        start,
        index_one,
        data,
    };
    let tracks = Box::new([
        track(0, 150, kinds[0]),
        track(DATA + 150, DATA + 150, kinds[1]),
    ]);
    let gap = CdSector {
        raw: [0; 2352],
        subcode: [0; 96],
    };
    let sectors = core::iter::repeat_n(gap, 150).chain((0..LEAD_OUT).map(sector));
    CdMedia::new(tracks, LEAD_OUT + 150)
        .and_then(|media| media.with_sectors(sectors.collect()))
        .expect("a valid disc")
}

struct Host {
    drive: CdDrive,
    disc: Option<CdMedia>,
    clocks: u32,
}

impl Host {
    /// A drive with its first unit attention out of the way.
    fn new() -> Self {
        let mut host = Self {
            drive: CdDrive::new(&PROFILE, ID, MEMORY),
            disc: Some(disc()),
            clocks: 0,
        };
        assert_eq!(host.check(&[0; 6]), [6, 0x29, 0]);
        host
    }

    fn lines(&mut self, sel: bool, atn: bool, ack: bool, data: Option<u8>) {
        self.drive.drive(ScsiInitiator {
            rst: false,
            sel,
            atn,
            ack,
            data,
        });
    }

    fn select(&mut self, atn: bool) {
        self.lines(true, atn, false, Some(0x80 | 1 << ID));
        self.lines(false, atn, false, None);
    }

    /// Lets time pass until the drive wants a byte.
    fn wait(&mut self) {
        while !self.drive.target().req {
            let clocks = self.drive.clocks_to_event().expect("the drive hangs");
            self.drive
                .run(clocks, self.disc.as_ref())
                .expect("no fault");
            self.clocks += clocks;
        }
    }

    fn put(&mut self, byte: u8, atn: bool) {
        self.wait();
        self.lines(false, atn, true, Some(byte));
        self.lines(false, atn, false, None);
    }

    fn get(&mut self) -> u8 {
        self.wait();
        let byte = self.drive.target().data.expect("a driven byte");
        self.lines(false, false, true, None);
        self.lines(false, false, false, None);
        byte
    }

    /// The rest of a command after its selection: data, status.
    fn finish(&mut self, cdb: &[u8], list: &[u8]) -> (Vec<u8>, u8) {
        let mut data = Vec::new();
        let mut list = list.iter();
        for &byte in cdb {
            self.wait();
            assert_eq!(self.drive.target().phase, ScsiPhase::Command);
            self.put(byte, false);
        }
        loop {
            self.wait();
            match self.drive.target().phase {
                ScsiPhase::DataIn => {
                    let byte = self.get();
                    data.push(byte);
                }
                ScsiPhase::DataOut => self.put(*list.next().expect("list too short"), false),
                ScsiPhase::Status => break,
                phase => panic!("unexpected {phase:?}"),
            }
        }
        assert_eq!(list.next(), None);
        let status = self.get();
        assert_eq!(self.drive.target().phase, ScsiPhase::MessageIn);
        assert_eq!(self.get(), 0);
        assert_eq!(self.drive.target().phase, ScsiPhase::BusFree);
        (data, status)
    }

    fn command(&mut self, cdb: &[u8], list: &[u8]) -> (Vec<u8>, u8) {
        self.select(false);
        self.finish(cdb, list)
    }

    fn good(&mut self, cdb: &[u8]) -> Vec<u8> {
        let (data, status) = self.command(cdb, &[]);
        assert_eq!(status, 0);
        data
    }

    fn sense(&mut self) -> Vec<u8> {
        self.good(&[3, 0, 0, 0, 18, 0])
    }

    /// Runs a command that has to fail without data and returns its sense.
    fn check(&mut self, cdb: &[u8]) -> Sense {
        assert_eq!(self.command(cdb, &[]), (vec![], 2));
        let sense = self.sense();
        [sense[2], sense[12], sense[13]]
    }
}

const fn read10(block: u8, blocks: u8) -> [u8; 10] {
    [0x28, 0, 0, 0, 0, block, 0, 0, blocks, 0]
}

#[test]
fn a_read_brings_whole_sectors_and_takes_time() {
    let mut host = Host::new();
    host.clocks = 0;
    let data = host.good(&read10(5, 4));
    let expected: Vec<u8> = (5..9)
        .flat_map(|sector| (0..2048).map(move |at| pattern(sector, at)))
        .collect();
    assert_eq!(data, expected);
    let timing = &PROFILE.timing;
    let seek = timing.seek(0, 5);
    assert_eq!(
        host.clocks,
        timing.command + timing.start + seek + 4 * timing.sector
    );
    assert!((timing.short_seek..timing.short_seek + 100).contains(&seek));

    // The disc turns and the head is in place.
    host.clocks = 0;
    host.good(&[8, 0, 0, 9, 1, 0]);
    assert_eq!(host.clocks, timing.command + timing.sector);
    assert_eq!(host.drive.view().head, 10);
}

#[test]
fn a_full_buffer_holds_the_drive() {
    let mut host = Host::new();
    host.select(false);
    for byte in read10(0, 6) {
        host.put(byte, false);
    }
    while let Some(clocks) = host.drive.clocks_to_event() {
        host.drive.run(clocks, host.disc.as_ref()).unwrap();
    }
    let view = host.drive.view();
    assert_eq!((view.buffered, view.blocks_left), (4096, 4));
    for _ in 0..2048 {
        assert_eq!(host.drive.clocks_to_event(), None);
        host.get();
    }
    assert_eq!(host.drive.clocks_to_event(), Some(0));
    let (rest, status) = host.finish(&[], &[]);
    assert_eq!((rest.len(), status), (5 * 2048, 0));
    assert_eq!(rest[4 * 2048], pattern(5, 0));
}

#[test]
fn small_blocks_begin_and_end_inside_a_sector() {
    let mut host = Host::new();
    let list = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 12, 0], &list).1, 0);
    let data = host.good(&read10(6, 4));
    let expected: Vec<u8> = (1024..2048)
        .map(|at| pattern(1, at))
        .chain((0..1024).map(|at| pattern(2, at)))
        .collect();
    assert_eq!(data, expected);
    assert_eq!(
        host.good(&[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        [0, 0, 0, 175, 0, 0, 2, 0]
    );
    // A length that the profile does not have changes nothing.
    let wrong = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 1, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 12, 0], &wrong).1, 2);
    assert_eq!(host.sense()[12], 0x26);
    assert_eq!(host.good(&[0x1A, 0, 0, 0, 12, 0])[8..], [0, 0, 2, 0]);
}

#[test]
fn raw_blocks_hold_the_header() {
    let mut host = Host::new();
    let list = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0x09, 0x24];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 12, 0], &list).1, 0);
    let data = host.good(&read10(3, 1));
    assert_eq!(data.len(), 2340);
    assert_eq!(data[..5], [0, 2, 3, 1, pattern(3, 0)]);
}

#[test]
fn reads_stop_at_the_end_at_audio_and_at_damage() {
    let mut host = Host::new();
    assert_eq!(host.check(&read10(43, 2)), [5, 0x21, 0]);
    assert_eq!(host.check(&read10(200, 0)), [5, 0x21, 0]);
    assert_eq!(host.good(&read10(5, 0)), []);

    for (first, blocks, expected) in [(38, 2, [5, 0x64, 0]), (DAMAGED, 0, [3, 0x11, 0])] {
        let (data, status) = host.command(&read10(first, 4), &[]);
        assert_eq!((data.len(), status), (blocks * 2048, 2));
        let sense = host.sense();
        assert_eq!([sense[2], sense[12], sense[13]], expected);
        assert_eq!(sense[0], 0xF0);
        assert_eq!(usize::from(sense[6]), usize::from(first) + blocks);
        // It is gone after one look.
        assert_eq!(host.sense()[..8], [0x70, 0, 0, 0, 0, 0, 0, 10]);
    }
}

#[test]
fn contents_and_headers() {
    let mut host = Host::new();
    let toc = host.good(&[0x43, 0, 0, 0, 0, 0, 0, 0, 100, 0]);
    let expected = [
        [0, 26, 1, 2, 0, 0x14, 1, 0, 0, 0, 0, 0].as_slice(),
        &[0, 0x10, 2, 0, 0, 0, 0, 40],
        &[0, 0x10, 0xAA, 0, 0, 0, 0, 44],
    ];
    assert_eq!(toc, expected.concat());
    let cut = host.good(&[0x43, 2, 0, 0, 0, 0, 2, 0, 12, 0]);
    assert_eq!(cut, [0, 18, 1, 2, 0, 0x10, 2, 0, 0, 0, 2, 40]);
    assert_eq!(
        host.check(&[0x43, 0, 0, 0, 0, 0, 3, 0, 12, 0]),
        [5, 0x24, 0]
    );
    let header = host.good(&[0x44, 2, 0, 0, 0, 9, 0, 0, 8, 0]);
    assert_eq!(header, [1, 0, 0, 0, 0, 0, 2, 9]);
    assert_eq!(
        host.check(&[0x44, 0, 0, 0, 0, 41, 0, 0, 8, 0]),
        [5, 0x64, 0]
    );
}

#[test]
fn mode_pages_keep_what_the_profile_fixes() {
    let mut host = Host::new();
    let header = [0, 0, 0, 0];
    assert_eq!(
        host.good(&[0x1A, 8, 0x3F, 0, 255, 0]),
        [
            [15].as_slice(),
            &header[1..],
            &[0x0E, 3, 4, 0, 0, 0x30, 5],
            b"MAKER"
        ]
        .concat()
    );
    let list = [0, 0, 0, 0, 0x0E, 3, 0xFF, 0xFF, 0x77];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 9, 0], &list).1, 0);
    let page = |host: &mut Host, values: u8| host.good(&[0x1A, 8, values << 6 | 0x0E, 0, 9, 0]);
    assert_eq!(page(&mut host, 0)[6..], [6, 0, 0x77]);
    assert_eq!(page(&mut host, 1)[6..], [6, 0, 0xFF]);
    assert_eq!(page(&mut host, 2)[6..], [4, 0, 0]);
    assert_eq!(host.check(&[0x1A, 8, 0xCE, 0, 9, 0]), [5, 0x39, 0]);
    assert_eq!(host.check(&[0x1A, 8, 0x0D, 0, 9, 0]), [5, 0x24, 0]);
    host.drive.reset();
    assert_eq!(host.check(&[0x1A, 8, 0x0E, 0, 9, 0]), [6, 0x29, 0]);
    assert_eq!(page(&mut host, 0)[6..], [4, 0, 0]);
}

#[test]
fn vendor_commands_come_from_the_profile() {
    let mut host = Host::new();
    let vendor = |op| [op, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(host.good(&vendor(0xC1)), [2]);
    assert_eq!(host.command(&vendor(0xCE), &[0x12, 0x34]).1, 0);
    assert_eq!(host.command(&vendor(0xCE), &[0x12, 0x35]).1, 2);
    assert_eq!(host.sense()[12], 0x26);
    assert_eq!(host.check(&vendor(0xC5)), [5, 0x20, 0]);

    host.good(&[0x1E, 0, 0, 0, 1, 0]);
    assert!(host.drive.locked());
    assert_eq!(host.check(&vendor(0xC0)), [5, 0x53, 2]);
    assert_eq!(host.check(&[0x1B, 0, 0, 0, 2, 0]), [5, 0x53, 2]);
    assert!(!host.drive.take_eject());
    host.good(&[0x1E, 0, 0, 0, 0, 0]);
    host.good(&vendor(0xC0));
    assert!(host.drive.take_eject() && !host.drive.take_eject());
}

#[test]
fn a_change_of_the_disc_is_reported_once() {
    let mut host = Host::new();
    host.disc = None;
    host.drive.media_changed();
    // INQUIRY leaves it pending.
    assert_eq!(host.good(&[0x12, 0, 0, 0, 36, 0]), INQUIRY);
    assert_eq!(host.check(&[0; 6]), [6, 0x28, 0]);
    assert_eq!(host.check(&[0; 6]), [2, 0xB0, 0]);
    assert_eq!(host.check(&read10(0, 1)), [2, 0xB0, 0]);
    host.disc = Some(disc());
    host.drive.media_changed();
    assert_eq!(host.sense()[12], 0x28);
    assert_eq!(host.good(&[0; 6]), []);
}

#[test]
fn a_change_during_a_read_ends_it() {
    let mut host = Host::new();
    host.select(false);
    for byte in read10(0, 6) {
        host.put(byte, false);
    }
    host.get();
    host.disc = None;
    host.drive.media_changed();
    let (rest, status) = host.finish(&[], &[]);
    assert_eq!((rest.len(), status), (2047, 2));
    assert_eq!(host.sense()[12], 0x28);
    assert_eq!(host.check(&[0; 6]), [2, 0xB0, 0]);
}

#[test]
fn messages_name_the_unit_and_others_are_rejected() {
    let mut host = Host::new();
    host.select(true);
    host.wait();
    assert_eq!(host.drive.target().phase, ScsiPhase::MessageOut);
    host.put(0x80, true);
    for byte in [1, 3, 1, 25, 8] {
        host.put(byte, byte != 8);
    }
    assert_eq!(host.drive.target().phase, ScsiPhase::MessageIn);
    assert_eq!(host.get(), 7);
    assert_eq!(host.finish(&[0; 6], &[]), (vec![], 0));

    // Unit 2, by message and by command block.
    host.select(true);
    host.put(0x82, false);
    let (data, status) = host.finish(&[0x12, 0, 0, 0, 1, 0], &[]);
    assert_eq!((data, status), (vec![0x7F], 0));
    assert_eq!(host.good(&[0x12, 0x40, 0, 0, 1, 0]), [0x7F]);
    assert_eq!(host.command(&[0, 0x40, 0, 0, 0, 0], &[]).1, 2);
    assert_eq!(host.good(&[3, 0x40, 0, 0, 18, 0])[12], 0x25);

    // ABORT, and a selection of somebody else.
    host.select(true);
    host.put(6, false);
    assert_eq!(host.drive.target().phase, ScsiPhase::BusFree);
    host.lines(true, false, false, Some(0x80 | 1 << 4));
    host.lines(false, false, false, None);
    assert_eq!(host.drive.target().phase, ScsiPhase::BusFree);
}

#[test]
fn abort_in_the_middle_of_a_read() {
    let mut host = Host::new();
    host.select(false);
    for byte in read10(0, 6) {
        host.put(byte, false);
    }
    host.wait();
    // Attention comes with a byte; the drive asks for the message after it.
    host.lines(false, true, true, None);
    host.lines(false, true, false, None);
    assert_eq!(host.drive.target().phase, ScsiPhase::MessageOut);
    host.put(6, false);
    assert_eq!(host.drive.target().phase, ScsiPhase::BusFree);
    assert_eq!(host.drive.clocks_to_event(), None);
    assert_eq!(host.good(&read10(7, 1))[0], pattern(7, 0));
}

#[test]
fn bus_reset_ends_everything() {
    let mut host = Host::new();
    host.select(false);
    host.put(0x28, false);
    host.drive.drive(ScsiInitiator {
        rst: true,
        ..ScsiInitiator::default()
    });
    assert_eq!(host.drive.target().phase, ScsiPhase::BusFree);
    host.lines(false, false, false, None);
    assert_eq!(host.check(&[0; 6]), [6, 0x29, 0]);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn wire(state: &State) -> Vec<u8> {
    let mut bytes = Bytes(Vec::new());
    state.put(&mut bytes);
    bytes.0
}

#[test]
fn a_restored_drive_goes_on_with_the_read() {
    let mut host = Host::new();
    host.select(false);
    for byte in read10(10, 5) {
        host.put(byte, false);
    }
    for _ in 0..700 {
        host.get();
    }
    let mut copy = Host::new();
    copy.drive.load_state(host.drive.state()).unwrap();
    let bytes = host.drive.buffer().bytes();
    assert!(copy.drive.buffer_mut().write(0, bytes));
    assert_eq!(host.finish(&[], &[]), copy.finish(&[], &[]));
    assert_eq!(wire(&host.drive.state()), wire(&copy.drive.state()));

    let mut wrong = host.drive.state();
    wrong.format = 9;
    assert!(copy.drive.load_state(wrong).is_err());

    // A bus that nobody holds asks for no byte.
    let mut wrong = CdDrive::new(&PROFILE, ID, MEMORY).state();
    assert!(copy.drive.load_state(wrong).is_ok());
    wrong.req = true;
    assert!(copy.drive.load_state(wrong).is_err());
}

/// The outputs of a console: a page for them.
static WITH_OUTPUTS: Profile = Profile {
    pages: &[Page {
        code: 0x0E,
        default: &[4, 0, 0, 0, 0, 0, 1, 0xFF, 2, 0xFF, 0, 0, 0, 0],
        changeable: &[0xFF; 14],
    }],
    ..standard(INQUIRY, 4)
};

/// PLAY AUDIO of the whole audio track and a part of it.
const PLAY_ALL: [u8; 10] = [0x45, 0, 0, 0, 0, 40, 0, 0, 4, 0];
const PLAY_TWO: [u8; 10] = [0x45, 0, 0, 0, 0, 40, 0, 0, 2, 0];

impl Host {
    fn run(&mut self, clocks: u32) {
        self.drive.run(clocks, self.disc.as_ref()).unwrap();
    }

    /// Runs the seek before the audio.
    fn start_audio(&mut self, cdb: &[u8]) {
        assert_eq!(self.good(cdb), []);
        assert_eq!(self.drive.output(), [0; 2]);
        self.run(self.drive.clocks_to_event().unwrap());
    }

    /// The status of the audio, the track, the index and both positions.
    fn audio(&mut self) -> (u8, [u8; 3], [u32; 2]) {
        let reply = self.good(&[0x42, 0, 0x40, 1, 0, 0, 0, 0, 16, 0]);
        assert_eq!(reply[2..5], [0, 12, 1]);
        let word = |at: usize| u32::from_be_bytes(reply[at..at + 4].try_into().unwrap());
        (
            reply[1],
            reply[5..8].try_into().unwrap(),
            [word(8), word(12)],
        )
    }
}

#[test]
fn audio_plays_while_the_host_asks() {
    let mut host = Host::new();
    assert_eq!(host.audio().0, 0x15);
    host.start_audio(&PLAY_TWO);
    assert_eq!(host.drive.output(), samples(40, 0));
    host.run(383);
    assert_eq!(host.drive.output(), samples(40, 0));
    host.run(1);
    assert_eq!(host.drive.output(), samples(40, 1));
    assert_eq!(host.drive.clocks_to_event(), Some(587 * 384));
    host.run(586 * 384);
    assert_eq!(host.drive.output(), samples(40, 587));
    host.run(384);
    assert_eq!(host.drive.output(), samples(41, 0));
    assert_eq!(host.audio(), (0x11, [0x10, 2, 1], [41, 1]));
    let view = host.drive.view();
    assert_eq!((view.audio, view.audio_sector), (Audio::Playing, 41));
    // In minutes, seconds and frames: only the absolute one counts from the
    // start of the timeline.
    let times = host.good(&[0x42, 2, 0x40, 1, 0, 0, 0, 0, 16, 0]);
    assert_eq!(times[8..], [0, 0, 2, 41, 0, 0, 0, 1]);
    host.run(SECTOR_CLOCKS);
    assert_eq!(host.drive.output(), [0; 2]);
    assert_eq!(host.drive.clocks_to_event(), None);
    // The end is told once.
    assert_eq!(host.audio().0, 0x13);
    assert_eq!(host.audio().0, 0x15);
}

#[test]
fn the_subchannel_has_four_formats() {
    let mut host = Host::new();
    host.start_audio(&PLAY_ALL);
    let ask = |format, sub_q, length| [0x42, 0, sub_q, format, 0, 0, 2, 0, length, 0];
    assert_eq!(host.good(&ask(1, 0, 255)), [0, 0x11, 0, 0]);
    let position = [0x10, 2, 1, 0, 0, 0, 40, 0, 0, 0, 0];
    let zeros = [0; 32];
    for (format, start) in [
        (0, [[0, 0x11, 0, 44, 0].as_slice(), &position, &zeros]),
        (1, [&[0, 0x11, 0, 12, 1], &position, &[]]),
        (2, [&[0, 0x11, 0, 20, 2], &zeros[..19], &[]]),
        (3, [&[0, 0x11, 0, 20, 3, 0x10, 2], &zeros[..17], &[]]),
    ] {
        let reply = host.good(&ask(format, 0x40, 255));
        assert_eq!(reply, start.concat(), "{format}");
        assert_eq!(host.good(&ask(format, 0x40, 6)), reply[..6]);
    }
    assert_eq!(host.check(&ask(4, 0x40, 255)), [5, 0x24, 0]);
}

#[test]
fn audio_does_not_depend_on_the_parts_of_the_time() {
    let [mut whole, mut parts] = [Host::new(), Host::new()];
    for host in [&mut whole, &mut parts] {
        assert_eq!(host.good(&PLAY_ALL), []);
    }
    let seek = whole.drive.clocks_to_event().unwrap();
    for host in [&mut whole, &mut parts] {
        host.run(seek - 1_000);
    }
    for step in 0..600 {
        whole.run(1_700);
        for clocks in [1, 699, 1_000] {
            // Through a saved state.
            let state = parts.drive.state();
            let memory = parts.drive.buffer().bytes().to_vec();
            parts.drive = CdDrive::new(&PROFILE, ID, MEMORY);
            parts.drive.load_state(state).unwrap();
            assert!(parts.drive.buffer_mut().write(0, &memory));
            parts.run(clocks);
        }
        assert_eq!(whole.drive.output(), parts.drive.output(), "{step}");
        assert_eq!(whole.drive.view(), parts.drive.view(), "{step}");
    }
    assert_eq!(whole.drive.view().audio, Audio::Completed);
}

#[test]
fn a_pause_keeps_the_place() {
    let mut host = Host::new();
    let pause = |resume| [0x4B, 0, 0, 0, 0, 0, 0, 0, resume, 0];
    assert_eq!(host.check(&pause(0)), [5, 0x2C, 0]);
    host.start_audio(&PLAY_ALL);
    host.run(SECTOR_CLOCKS + 10 * 384);
    host.good(&pause(0));
    let at = host.drive.state();
    assert_eq!(host.drive.output(), [0; 2]);
    assert_eq!(host.drive.clocks_to_event(), None);
    host.run(SECTOR_CLOCKS * 9);
    assert_eq!(host.audio(), (0x12, [0x10, 2, 1], [41, 1]));
    host.good(&pause(1));
    assert_eq!(host.drive.state().audio_timer, at.audio_timer);
    let sample = 588 - at.audio_timer.div_ceil(384) as usize;
    assert!(sample >= 10);
    assert_eq!(host.drive.output(), samples(41, sample));
}

#[test]
fn a_command_that_moves_the_head_ends_the_audio() {
    let mut host = Host::new();
    for cdb in [
        read10(3, 1).as_slice(),
        &[0x0B, 0, 0, 3, 0, 0],
        &[0x1B, 0, 0, 0, 0, 0],
    ] {
        host.start_audio(&PLAY_ALL);
        host.good(cdb);
        assert_eq!(host.drive.view().audio, Audio::Stopped);
        assert_eq!(host.audio().0, 0x15);
    }
    host.start_audio(&PLAY_ALL);
    host.drive.media_changed();
    assert_eq!(host.drive.output(), [0; 2]);
    assert_eq!(host.check(&[0; 6]), [6, 0x28, 0]);
}

#[test]
fn a_play_command_can_wait_for_the_end() {
    let mut host = Host::new();
    let list = [0, 0, 0, 0, 0x0E, 3, 0, 0, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 9, 0], &list).1, 0);
    host.clocks = 0;
    host.good(&PLAY_TWO);
    let timing = &PROFILE.timing;
    let before = timing.command + timing.start + timing.seek(0, 40);
    assert_eq!(host.clocks, before + 2 * SECTOR_CLOCKS);
    assert_eq!(host.audio().0, 0x13);

    // A saved state may stand inside the command.
    host.select(false);
    for byte in PLAY_TWO {
        host.put(byte, false);
    }
    while host.drive.output() == [0; 2] {
        host.run(host.drive.clocks_to_event().unwrap());
        assert!(host.drive.load_state(host.drive.state()).is_ok());
    }
    assert_eq!(host.finish(&[], &[]), (vec![], 0));

    // An abort of the command ends the audio.
    host.select(true);
    host.put(0x80, false);
    for byte in PLAY_ALL {
        host.put(byte, false);
    }
    while host.drive.output() == [0; 2] {
        host.run(host.drive.clocks_to_event().unwrap());
    }
    host.lines(false, true, false, None);
    host.put(6, false);
    assert_eq!(host.drive.target().phase, ScsiPhase::BusFree);
    assert_eq!(host.drive.view().audio, Audio::Stopped);
}

#[test]
fn audio_begins_and_ends_where_the_command_says() {
    let range = |cdb: &[u8]| {
        let mut host = Host::new();
        assert_eq!(host.good(cdb), []);
        let state = host.drive.state();
        (state.audio_sector, state.audio_end)
    };
    assert_eq!(range(&PLAY_TWO), (40, 42));
    assert_eq!(range(&[0xA5, 0, 0, 0, 0, 41, 0, 0, 0, 3, 0, 0]), (41, 44));
    assert_eq!(range(&[0x47, 0, 0, 0, 2, 41, 0, 2, 43, 0]), (41, 43));
    // Beyond the lead-out.
    assert_eq!(range(&[0x47, 0, 0, 0, 2, 41, 9, 2, 43, 0]), (41, 44));
    assert_eq!(range(&[0x48, 0, 0, 0, 2, 1, 0, 2, 1, 0]), (40, 44));
    assert_eq!(range(&[0x48, 0, 0, 0, 2, 1, 0, 99, 99, 0]), (40, 44));
    // No length, no audio.
    assert_eq!(range(&[0x45, 0, 0, 0, 0, 40, 0, 0, 0, 0]), (0, 0));

    let mut host = Host::new();
    for (cdb, sense) in [
        ([0x45, 0, 0, 0, 0, 39, 0, 0, 3, 0], [5, 0x64, 0]),
        ([0x45, 0, 0, 0, 0, 43, 0, 0, 2, 0], [5, 0x21, 0]),
        ([0x47, 0, 0, 0, 2, 43, 0, 2, 41, 0], [5, 0x24, 0]),
        ([0x47, 0, 0, 0, 2, 75, 0, 3, 0, 0], [5, 0x24, 0]),
        ([0x47, 0, 0, 0, 1, 0, 0, 3, 0, 0], [5, 0x21, 0]),
        ([0x48, 0, 0, 0, 3, 1, 0, 3, 1, 0], [5, 0x21, 0]),
        ([0x48, 0, 0, 0, 2, 1, 0, 1, 1, 0], [5, 0x24, 0]),
    ] {
        assert_eq!(host.check(&cdb), sense, "{cdb:x?}");
        assert_eq!(host.drive.view().audio, Audio::Stopped);
    }
    // All ones go on from the place of the head.
    host.start_audio(&PLAY_TWO);
    host.run(SECTOR_CLOCKS);
    host.good(&[0x45, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 3, 0]);
    let state = host.drive.state();
    assert_eq!((state.audio_sector, state.audio_end), (41, 44));
}

#[test]
fn audio_stops_at_data() {
    let mut host = Host::new();
    host.disc = Some(disc_of([false, true]));
    let play = [0x45, 0, 0, 0, 0, 39, 0, 0, 3, 0];
    host.start_audio(&play);
    host.run(SECTOR_CLOCKS);
    assert_eq!(host.drive.view().audio, Audio::Failed);
    assert_eq!(host.audio().0, 0x14);
    assert_eq!(host.audio().0, 0x15);

    // With a status at the end it names the block.
    let list = [0, 0, 0, 0, 0x0E, 3, 0, 0, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 9, 0], &list).1, 0);
    assert_eq!(host.command(&play, &[]).1, 2);
    let sense = host.sense();
    assert_eq!((sense[2], sense[6], sense[12]), (5, 40, 0x64));

    // Or it stops with the track.
    let list = [0, 0, 0, 0, 0x0E, 3, 6, 0, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 9, 0], &list).1, 0);
    host.start_audio(&play);
    host.run(SECTOR_CLOCKS);
    assert_eq!(host.audio().0, 0x13);
}

#[test]
fn the_page_of_the_outputs_mixes_the_channels() {
    let mut host = Host::new();
    host.drive = CdDrive::new(&WITH_OUTPUTS, ID, MEMORY);
    assert_eq!(host.check(&[0; 6]), [6, 0x29, 0]);
    host.start_audio(&PLAY_ALL);
    let [left, right] = samples(40, 0);
    assert_eq!(host.drive.output(), [left, right]);
    for (ports, wanted) in [
        ([2, 0xFF, 1, 0xFF], [right, left]),
        ([1, 51, 0, 0xFF], [left / 5, 0]),
        ([3, 0xFF, 2, 0], [(left + right) / 2, 0]),
    ] {
        host.drive.state.pages[0][6..10].copy_from_slice(&ports);
        assert_eq!(host.drive.output(), wanted, "{ports:?}");
    }
}

#[test]
fn an_impossible_audio_state_is_refused() {
    let mut host = Host::new();
    host.start_audio(&PLAY_ALL);
    let good = host.drive.state();
    assert!(host.drive.load_state(good).is_ok());
    let changes: [fn(&mut State); 6] = [
        |state| state.job = READ,
        |state| state.audio_timer = SECTOR_CLOCKS + 1,
        |state| state.audio_end = 40,
        |state| state.audio = Audio::Stopped as u8,
        |state| (state.audio, state.job) = (Audio::Paused as u8, PLAY),
        |state| {
            state.end_audio(Audio::Completed);
            state.job = PLAY;
        },
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut state = good;
        change(&mut state);
        assert!(host.drive.load_state(state).is_err(), "{index}");
    }
}

/// A state file can name any sector, far behind the lead-out too.
#[test]
fn audio_at_the_last_sector_numbers_does_not_overflow() {
    let ask = [0x42, 0, 0x40, 1, 0, 0, 0, 0, 16, 0];
    let pause = |resume| [0x4B, 0, 0, 0, 0, 0, 0, 0, resume, 0];
    let mut host = Host::new();
    host.start_audio(&PLAY_ALL);
    let playing = host.drive.state();

    let mut paused = playing;
    paused.audio = Audio::Paused as u8;
    (paused.audio_sector, paused.audio_end) = (u32::MAX - 1, u32::MAX);
    host.drive.load_state(paused).unwrap();
    assert_eq!(host.check(&ask), [5, 0x21, 0]);

    // A pause of a scan at the last number leaves no sector after it.
    let mut scanning = playing;
    scanning.audio = Audio::Scanning as u8;
    (scanning.audio_sector, scanning.audio_scan_step) = (u32::MAX, 1);
    host.drive.load_state(scanning).unwrap();
    for resume in [0, 1] {
        assert_eq!(host.good(&pause(resume)), []);
    }
    host.run(SECTOR_CLOCKS);
    assert_eq!(host.audio().0, 0x13);

    // A command that waits for the end names the block where it failed.
    let list = [0, 0, 0, 0, 0x0E, 3, 0, 0, 0];
    assert_eq!(host.command(&[0x15, 0x10, 0, 0, 9, 0], &list).1, 0);
    host.select(false);
    for byte in PLAY_ALL {
        host.put(byte, false);
    }
    while host.drive.state().job != PLAY {
        host.run(host.drive.clocks_to_event().unwrap());
    }
    let mut waiting = host.drive.state();
    waiting.format = 1;
    (waiting.audio_sector, waiting.audio_end) = (u32::MAX - 1, u32::MAX);
    host.drive.load_state(waiting).unwrap();
    assert_eq!(host.finish(&[], &[]), (vec![], 2));
    let sense = host.sense();
    assert_eq!((sense[2], sense[12]), (5, 0x64));
    assert_eq!(sense[3..7], [0xFF; 4]);
}
