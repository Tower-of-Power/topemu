// SPDX-License-Identifier: MPL-2.0
//! The disk drives behind the SIO connector, driven with synthetic edges: the
//! vectors of the `top_a8::drive` header, the command mechanics, the written
//! disk, protected ATX sectors and restore between any two edges. All disks
//! are built here.

use top_a8::drive::{DiskMedia, DiskShelf, Drive, DriveModel, DriveState, Phase, TooManyDisks};
use top_a8::printer::Printer;
use top_a8::sio_port::{AttachError, InsertError, SioPort, SioUnit};
use top_sio::bus::{HostLines, Receiver, checksum};
use top_sio::delta::{Disk, DiskState};
use top_sio::media::{DiskImage, Geometry, SectorCopy, parse_disk};
use top_state::{Pod, Put};

const SLOT: u64 = 90;
/// Revolution and spin-up of the profiles under test, in slots.
const R: u64 = 372_869;
const SPIN_UP: u64 = 894_886;
/// The computer's bit cell at POKEY divisor 40.
const CELL: u64 = 94;
const HIGH_CELL: u64 = 45;
const ACK: u8 = b'A';
const NAK: u8 = b'N';
const COMPLETE: u8 = b'C';
const ERROR: u8 = b'E';
const MODELS: [DriveModel; 3] = [
    DriveModel::Atari810,
    DriveModel::Atari1050,
    DriveModel::DoubleDensity,
];

/// A, B and T of a profile.
fn timing(model: DriveModel) -> (u64, u64, u64) {
    match model {
        DriveModel::Atari1050 => (499, 983, 91),
        DriveModel::Atari810 | DriveModel::DoubleDensity => (1052, 949, 93),
        DriveModel::UsDoubler => (499, 956, 95),
        DriveModel::Xf551 => (499, 934, 93),
    }
}

/// Every sector holds its number, over 720 single-density sectors.
fn pattern(sectors: usize) -> Vec<u8> {
    (0..sectors * 128)
        .map(|i| u8::try_from((i / 128 + 1) % 251).unwrap())
        .collect()
}

fn image(sectors: usize) -> DiskImage {
    parse_disk(&pattern(sectors), Some("xfd")).unwrap()
}

fn mounted(image: DiskImage) -> DiskMedia {
    DiskMedia {
        image,
        write_protected: false,
    }
}

fn shelf(model: DriveModel, media: &[DiskMedia]) -> DiskShelf {
    DiskShelf::new(*b"DISK", media.to_vec(), &[model]).unwrap()
}

fn drive(model: DriveModel, number: u8, seed: u64) -> SioUnit {
    SioUnit::Drive(Drive::new(
        model,
        number,
        SLOT,
        seed,
        [b'D', b'0' + number, 0, 0],
    ))
}

/// `D1:` over the shelf of `media`, holding its first disk.
fn port(model: DriveModel, seed: u64, media: &[DiskMedia]) -> SioPort {
    let mut port = SioPort::new(shelf(model, media));
    port.attach(drive(model, 1, seed)).unwrap();
    if !media.is_empty() {
        port.load(1, 0).unwrap();
    }
    port
}

/// A single-density disk that holds only the given copies.
fn copies(list: &[(u16, SectorCopy<'_>)]) -> DiskMedia {
    mounted(DiskImage::from_copies(
        Geometry::untimed(128, 720, 3),
        list.iter().copied(),
    ))
}

fn copy(status: u8, data: &[u8]) -> SectorCopy<'_> {
    SectorCopy {
        angle: Some(0),
        mfm: false,
        size: 128,
        status,
        weak: None,
        data,
    }
}

#[derive(Clone, Copy)]
enum Wire {
    Data(bool),
    Command(bool),
}

/// Edges of `bytes` sent back to back from slot `start`.
fn bytes_at(events: &mut Vec<(u64, Wire)>, start: u64, bytes: &[u8], cell: u64) {
    for (i, &byte) in (0..).zip(bytes) {
        for bit in 0..10 {
            let level = match bit {
                0 => false,
                9 => true,
                _ => byte & (1 << (bit - 1)) != 0,
            };
            events.push(((start + (i * 10 + bit) * cell) * SLOT, Wire::Data(level)));
        }
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// What a savestate holds of the drive and the shelf.
#[derive(Debug, PartialEq)]
struct Saved {
    drive: Vec<u8>,
    frames: Vec<Vec<u8>>,
    /// The scalars of every disk and the patch of its block.
    disks: Vec<(Vec<u8>, Option<Vec<u8>>)>,
}

fn pod(value: &impl Pod) -> Vec<u8> {
    let mut bytes = Bytes(Vec::new());
    value.put(&mut bytes);
    bytes.0
}

fn save(port: &mut SioPort) -> Saved {
    let disks = port
        .disks()
        .iter()
        .map(|disk| {
            let patch = disk.block().map(|b| b.export_media_patch().unwrap());
            (pod(&disk.state()), patch)
        })
        .collect();
    let drive = port.drive_mut(1).unwrap();
    let mut frames = Vec::new();
    drive.blocks(|block| frames.push(block.bytes().to_vec()));
    Saved {
        drive: pod(&drive.state()),
        frames,
        disks,
    }
}

/// Loads `saved` into a port just built from the same configuration.
fn restore(port: &mut SioPort, saved: &Saved) {
    for (index, (scalars, patch)) in (0..).zip(&saved.disks) {
        let disk = port.disks_mut().disk_mut(index).unwrap();
        let mut state = DiskState::default();
        state.get(&mut scalars.as_slice()).unwrap();
        disk.restore_state(state).unwrap();
        if let Some(patch) = patch {
            disk.block_mut().unwrap().import_media_patch(patch).unwrap();
        }
    }
    let disks = port.disks().len();
    let drive = port.drive_mut(1).unwrap();
    let mut state = DriveState::default();
    state.get(&mut saved.drive.as_slice()).unwrap();
    drive.restore_state(&state, disks).unwrap();
    let mut frames = saved.frames.iter();
    drive.blocks_mut(|block| assert!(block.write(0, frames.next().unwrap())));
}

/// The computer: the lines it drives and its own receiver on DATA IN.
struct Rig {
    port: SioPort,
    model: DriveModel,
    seed: u64,
    media: Vec<DiskMedia>,
    lines: HostLines,
    /// Slots per bit the computer listens at.
    ear_cell: u64,
    ear: Receiver,
    /// Start tick and value of every byte heard.
    heard: Vec<(u64, u8)>,
    /// Restore the drive and disks from their saved bytes after every tick.
    churn: bool,
}

impl Rig {
    fn new(model: DriveModel, seed: u64, media: Option<DiskMedia>) -> Self {
        Self::with(model, seed, media.into_iter().collect())
    }

    fn with(model: DriveModel, seed: u64, media: Vec<DiskMedia>) -> Self {
        Self {
            port: port(model, seed, &media),
            model,
            seed,
            media,
            lines: HostLines::IDLE,
            ear_cell: timing(model).2,
            ear: Receiver::default(),
            heard: Vec::new(),
            churn: false,
        }
    }

    fn drive(&mut self) -> &mut Drive {
        self.port.drive_mut(1).unwrap()
    }

    /// The first disk of the manifest.
    fn disk(&self) -> &Disk {
        self.port.disks().disk(0).unwrap()
    }

    fn tick(&mut self, now: u64) {
        self.port.transmit(now);
        let level = self.port.receive(now, self.lines);
        let cell = self.ear_cell * SLOT;
        self.ear.line(now, level, cell);
        while self.ear.deadline().is_some_and(|due| due <= now) {
            if let Some(received) = self.ear.fire() {
                self.heard
                    .push((received.data_end - 9 * cell, received.byte));
            }
        }
        if self.churn {
            self.reload();
        }
    }

    fn next(&self) -> Option<u64> {
        [self.port.deadline(), self.ear.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Runs every deadline before tick `end`.
    fn run_to(&mut self, end: u64) {
        while let Some(due) = self.next().filter(|&due| due < end) {
            self.tick(due);
        }
    }

    /// Runs until nothing is scheduled.
    fn idle(&mut self) {
        self.run_to(u64::MAX);
    }

    fn play(&mut self, mut events: Vec<(u64, Wire)>) {
        events.sort_by_key(|event| event.0);
        let mut events = events.into_iter().peekable();
        while let Some(&(now, _)) = events.peek() {
            self.run_to(now);
            while let Some((_, wire)) = events.next_if(|event| event.0 == now) {
                match wire {
                    Wire::Data(level) => self.lines.sod = level,
                    Wire::Command(level) => self.lines.command = level,
                }
            }
            self.tick(now);
        }
    }

    /// A command frame whose COMMAND pulse starts at slot `at`, released at
    /// tick `release`.
    fn frame(&mut self, at: u64, frame: [u8; 5], cell: u64, release: u64) {
        let mut events = vec![(at * SLOT, Wire::Command(false))];
        bytes_at(&mut events, at + 1000, &frame, cell);
        events.push((release, Wire::Command(true)));
        self.play(events);
    }

    /// Sends a good frame for `D1:` and returns `t0` in slots.
    fn command(&mut self, at: u64, command: u8, aux: u16) -> u64 {
        let t0 = at + 1000 + 50 * CELL + 500;
        self.frame(at, frame(command, aux), CELL, t0 * SLOT);
        t0
    }

    /// Sends a data frame from slot `at` and returns the end of its checksum
    /// byte.
    fn data(&mut self, at: u64, payload: &[u8], cell: u64) -> u64 {
        let mut bytes = payload.to_vec();
        bytes.push(checksum(payload));
        let mut events = Vec::new();
        bytes_at(&mut events, at, &bytes, cell);
        self.play(events);
        at + 10 * cell * u64::try_from(bytes.len()).unwrap()
    }

    /// The bytes heard so far, timed in slots after `t0`.
    fn take(&mut self, t0: u64) -> Vec<(u64, u8)> {
        core::mem::take(&mut self.heard)
            .into_iter()
            .map(|(tick, byte)| {
                assert_eq!(tick % SLOT, 0);
                (tick / SLOT - t0, byte)
            })
            .collect()
    }

    /// Replaces the port with a fresh one restored from the saved bytes.
    fn reload(&mut self) {
        let saved = save(&mut self.port);
        let mut fresh = port(self.model, self.seed, &self.media);
        restore(&mut fresh, &saved);
        assert_eq!(save(&mut fresh), saved);
        self.port = fresh;
    }

    /// Reads the status and returns its four bytes, after checking the frame.
    fn status(&mut self, at: u64) -> [u8; 4] {
        let t0 = self.command(at, b'S', 0);
        self.idle();
        let heard = self.take(t0);
        assert_eq!((heard[0].1, heard[1].1), (ACK, COMPLETE));
        let bytes: Vec<u8> = heard[2..].iter().map(|h| h.1).collect();
        assert_eq!(bytes.len(), 5);
        assert_eq!(bytes[4], checksum(&bytes[..4]));
        [bytes[0], bytes[1], bytes[2], bytes[3]]
    }
}

fn frame(command: u8, aux: u16) -> [u8; 5] {
    let [low, high] = aux.to_le_bytes();
    let bytes = [0x31, command, low, high];
    [0x31, command, low, high, checksum(&bytes)]
}

/// The reply slot and data of a finished command: ACK, then C or E.
fn reply(heard: &[(u64, u8)]) -> (u64, u8, Vec<u8>) {
    assert_eq!(heard[0].1, ACK);
    let data: Vec<u8> = heard[2..].iter().map(|h| h.1).collect();
    if let Some((&sum, payload)) = data.split_last() {
        assert_eq!(sum, checksum(payload));
        (heard[1].0, heard[1].1, payload.to_vec())
    } else {
        (heard[1].0, heard[1].1, data)
    }
}

#[test]
fn status_slots_of_the_810_and_1050() {
    for (model, slots, idle) in [
        (
            DriveModel::Atari810,
            [1052, 2642, 3591, 4540, 5489, 6438, 7387],
            8336,
        ),
        (
            DriveModel::Atari1050,
            [499, 1910, 2893, 3876, 4859, 5842, 6825],
            7808,
        ),
    ] {
        let mut rig = Rig::new(model, 0, Some(mounted(image(720))));
        let t0 = rig.command(0, b'S', 0);
        rig.run_to((t0 + idle) * SLOT);
        assert_eq!(rig.drive().phase(), Phase::Tail);
        rig.idle();
        assert_eq!(rig.drive().phase(), Phase::Idle);
        let heard = rig.take(t0);
        assert_eq!(heard.iter().map(|h| h.0).collect::<Vec<_>>(), slots);
        assert_eq!(
            heard.iter().map(|h| h.1).collect::<Vec<_>>(),
            [ACK, COMPLETE, 0x00, 0xdf, 0xe0, 0x00, 0xc0]
        );
    }
}

#[test]
fn status_at_power_on() {
    let enhanced = mounted(image(1040));
    let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(enhanced));
    assert_eq!(rig.status(0), [0x80, 0xdf, 0xe0, 0x00]);
    for model in [DriveModel::Atari1050, DriveModel::DoubleDensity] {
        let mut rig = Rig::new(model, 0, None);
        assert_eq!(rig.status(0), [0x00, 0x5f, 0xe0, 0x00]);
    }
}

#[test]
fn silence_for_another_device_rate_or_checksum() {
    for model in MODELS {
        let mut rig = Rig::new(model, 0, Some(mounted(image(720))));
        let release = |at: u64| (at + 8000) * SLOT;
        let mut wrong_sum = frame(b'S', 0);
        wrong_sum[4] = 0x85;
        rig.frame(0, wrong_sum, CELL, release(0));
        rig.frame(10_000, [0x35, 0x53, 0, 0, 0x88], CELL, release(10_000));
        rig.frame(20_000, frame(b'S', 0), 34, release(20_000));
        rig.frame(30_000, frame(b'S', 0), HIGH_CELL, release(30_000));
        rig.idle();
        assert_eq!(rig.heard, []);
        assert_eq!(rig.status(40_000)[1], 0xdf);
    }
}

#[test]
fn a_second_unit_with_one_address_is_refused() {
    let mut port = SioPort::default();
    let unit = |number| drive(DriveModel::Atari810, number, 0);
    port.attach(unit(2)).unwrap();
    port.attach(unit(1)).unwrap();
    assert_eq!(
        port.attach(unit(2)),
        Err(AttachError::DuplicateDeviceAddress(0x32))
    );
    assert_eq!(
        port.attach(unit(5)),
        Err(AttachError::UnsupportedDevice(0x35))
    );
    let addresses: Vec<u8> = port.units().iter().map(SioUnit::address).collect();
    assert_eq!(addresses, [0x31, 0x32]);
}

#[test]
fn read_waits_for_spin_up_seek_and_the_sector() {
    // A seed that leaves angle 0 at F for a read that starts from rest.
    for (model, seek, read, done) in [
        (DriveModel::Atari810, 39 * 9486 + 17_898, 14_891, 9192),
        (DriveModel::Atari1050, 0, 14_891, 483),
    ] {
        let to_f = 5756 + SPIN_UP + seek;
        let seed = (R - to_f % R) % R;
        let mut rig = Rig::new(model, seed, Some(mounted(image(720))));
        let (a, b, _) = timing(model);
        let t0 = rig.command(0, b'R', 1);
        rig.idle();
        let heard = rig.take(t0);
        let f = a + b + to_f;
        assert_eq!(heard[0], (a, ACK));
        assert_eq!(heard[1], (f + read + done, COMPLETE));
        assert_eq!(heard[2].0, f + read + done + b);
        assert_eq!(heard.len(), 2 + 129);
        assert_eq!(reply(&heard).2, [1; 128]);

        // The motor still runs and the head is on track 0. The 810 motor
        // idles for about 14 revolutions after a command.
        let again = 8 * R;
        let t1 = rig.command(again, b'R', 2);
        rig.idle();
        let f1 = t1 + a + b + 5756;
        let angle = (seed + f1 - (t0 + a + b)) % R;
        let wait = (178_347 + R - angle) % R;
        let (slot, result, data) = reply(&rig.take(t1));
        assert_eq!((slot, result), (f1 - t1 + wait + read + done, COMPLETE));
        assert_eq!(data, [2; 128]);
        assert_eq!(rig.status(10 * R), [0x10, 0xff, 0xe0, 0x00]);
    }
}

#[test]
fn seek_adds_steps_and_settle() {
    for (model, there, back) in [
        (DriveModel::Atari810, 36_870, 36_870),
        (DriveModel::Atari1050, 143_825, 107_815),
    ] {
        let mut rig = Rig::new(model, 0, Some(mounted(image(720))));
        let (a, b, _) = timing(model);
        let done = if model == DriveModel::Atari810 {
            9192
        } else {
            483
        };
        let first = rig.command(0, b'R', 1);
        rig.idle();
        rig.take(0);
        let motor_start = first + a + b;
        for (at, sector, seek) in [(8 * R, 37, there), (12 * R, 1, back)] {
            let t0 = rig.command(at, b'R', sector);
            rig.idle();
            let f = t0 + a + b + 5756 + seek;
            // Both sectors sit at angle 0, and the seed is 0.
            let wait = (R - (f - motor_start) % R) % R;
            let (slot, ..) = reply(&rig.take(t0));
            assert_eq!(slot, f - t0 + wait + 14_891 + done, "sector {sector}");
        }
        assert_eq!(rig.drive().head(), 0);
    }
}

/// The E slot of a failed read of `sector` from rest, with `F` and `w`.
fn failed_read(model: DriveModel, media: DiskMedia, sector: u16) -> (Rig, u64, u64, u64) {
    let mut rig = Rig::new(model, 0, Some(media));
    let (a, b, _) = timing(model);
    let seek = if model == DriveModel::Atari810 {
        39 * 9486 + 17_898
    } else {
        0
    };
    let t0 = rig.command(0, b'R', sector);
    rig.idle();
    let heard = rig.take(t0);
    let (slot, result, data) = reply(&heard);
    assert_eq!((result, data.len()), (ERROR, 128));
    let to_f = 5756 + SPIN_UP + seek;
    let wait = (R - to_f % R) % R;
    (rig, slot, a + b + to_f, wait)
}

#[test]
fn error_and_missing_sector_retries() {
    let data = [0x5a; 128];
    let bad = [(1, copy(0xf7, &data))];
    let (mut rig, slot, f, w) = failed_read(DriveModel::Atari810, copies(&bad), 1);
    assert_eq!(slot, f + w + 6 * R + 14_891 + 9192);
    assert_eq!(rig.status(20 * R), [0x14, 0xf7, 0xe0, 0x00]);
    let (mut rig, slot, f, w) = failed_read(DriveModel::Atari1050, copies(&bad), 1);
    assert_eq!(slot, f + w + R + 14_891 + 483);
    assert_eq!(rig.status(20 * R), [0x14, 0xf7, 0xe0, 0x00]);

    let (_, slot, f, _) = failed_read(DriveModel::Atari810, copies(&bad), 5);
    assert_eq!(slot, f + 10 * 934_261 + 425_796 + 9192);
    let (_, slot, f, _) = failed_read(DriveModel::Atari1050, copies(&bad), 5);
    assert_eq!(slot, f + 3 * 842_983 + 14_891 + 483);

    let deleted = [(1, copy(0xdf, &data))];
    let (mut rig, ..) = failed_read(DriveModel::Atari810, copies(&deleted), 1);
    assert_eq!(rig.status(20 * R), [0x14, 0x9f, 0xe0, 0x00]);
}

#[test]
fn duplicate_sectors_depend_on_the_angle() {
    let (first, second) = ([0x11; 128], [0x22; 128]);
    let list = [
        (1, copy(0xff, &first)),
        (
            1,
            SectorCopy {
                angle: Some(13_021),
                ..copy(0xff, &second)
            },
        ),
    ];
    for (angle, expected) in [(0, 0x11), (1, 0x22), (186_434, 0x22), (186_435, 0x11)] {
        let to_f = 5756 + SPIN_UP;
        let seed = (angle + R - to_f % R) % R;
        let mut rig = Rig::new(DriveModel::Atari1050, seed, Some(copies(&list)));
        let t0 = rig.command(0, b'R', 1);
        rig.idle();
        assert_eq!(reply(&rig.take(t0)).2, [expected; 128], "angle {angle}");
    }
}

#[test]
fn weak_bytes_follow_the_register() {
    let data = [0; 128];
    let weak = SectorCopy {
        weak: Some(4),
        ..copy(0xf7, &data)
    };
    let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(copies(&[(1, weak)])));
    let t0 = rig.command(0, b'R', 1);
    rig.idle();
    let read = reply(&rig.take(t0)).2;
    assert_eq!(read[..4], [0; 4]);
    assert_eq!(read[4..16], [1, 0, 0, 0, 0x12, 0, 0, 1, 4, 0, 0, 0x12]);
}

#[test]
fn command_naks() {
    let at = 0;
    let e = at + 1000 + 40 * CELL + 9 * CELL;
    for (negation, expected) in [(e + 1400, e + 1400 + 215), (e, e + 1253)] {
        let mut rig = Rig::new(DriveModel::Atari810, 0, Some(mounted(image(720))));
        rig.frame(at, frame(0x3f, 0), CELL, negation * SLOT);
        rig.idle();
        assert_eq!(rig.take(0), [(expected, NAK)]);
        // An unsupported command leaves the status alone.
        assert_eq!(rig.status(100_000), [0x00, 0xdf, 0xe0, 0x00]);
    }
    for (command, sector) in [(b'R', 0), (b'R', 721), (b'P', 721), (b'W', 0)] {
        let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(mounted(image(720))));
        let t0 = rig.command(0, command, sector);
        rig.idle();
        assert_eq!(rig.take(t0).iter().map(|h| h.1).collect::<Vec<_>>(), [NAK]);
        assert_eq!(rig.status(100_000)[0], 0x04);
    }
    let mut empty = Rig::new(DriveModel::Atari1050, 0, None);
    let t0 = empty.command(0, b'P', 1);
    empty.idle();
    assert_eq!(
        empty.take(t0).iter().map(|h| h.1).collect::<Vec<_>>(),
        [NAK]
    );
}

#[test]
fn read_with_no_disk_sends_the_buffer() {
    for (model, wait) in [
        (DriveModel::Atari810, SPIN_UP + 2 * R),
        (DriveModel::Atari1050, 0),
    ] {
        let mut rig = Rig::new(model, 0, None);
        let (a, b, _) = timing(model);
        let t0 = rig.command(0, b'R', 720);
        rig.idle();
        let (slot, result, data) = reply(&rig.take(t0));
        assert_eq!((slot, result), (a + b + wait, ERROR));
        assert_eq!(data, [0; 128]);
    }
}

#[test]
fn put_and_write_change_only_the_delta() {
    for (command, verify) in [(b'P', 0), (b'W', R)] {
        let mut rig = Rig::new(DriveModel::Atari810, 0, Some(mounted(image(720))));
        rig.command(0, b'R', 1);
        rig.idle();
        rig.take(0);
        let motor_start = {
            let t0 = 1000 + 50 * CELL + 500;
            t0 + 1052 + 949
        };
        let t0 = rig.command(8 * R, command, 1);
        rig.idle();
        assert_eq!(rig.take(t0), [(1052, ACK)]);
        assert_eq!(rig.drive().phase(), Phase::AwaitData);

        let payload = [0xc3; 128];
        let u = rig.data(t0 + 5000, &payload, CELL);
        rig.idle();
        let f = u + 8235;
        // Angle 0 at power-on, so the angle counts from the motor start.
        let wait = (R - (f - motor_start) % R) % R;
        assert_eq!(
            rig.take(u),
            [(1530, ACK), (f - u + wait + 10_000 + verify, COMPLETE)]
        );

        assert_eq!(rig.disk().copies(1).next().unwrap().data, payload);
        assert_eq!(rig.disk().image(), &image(720));
        assert_eq!(rig.disk().delta().revision(), 1);

        let t1 = rig.command(40 * R, b'R', 1);
        rig.idle();
        assert_eq!(reply(&rig.take(t1)).2, payload);
    }
}

/// Puts `payload` to sector 1 and returns the bytes that followed the data.
fn put(rig: &mut Rig, at: u64, payload: &[u8]) -> Vec<u8> {
    let t0 = rig.command(at, b'P', 1);
    rig.idle();
    assert_eq!(rig.take(t0).iter().map(|h| h.1).collect::<Vec<_>>(), [ACK]);
    let u = rig.data(t0 + 5000, payload, CELL);
    rig.idle();
    rig.take(u).iter().map(|h| h.1).collect()
}

#[test]
fn a_protected_disk_is_not_written() {
    let mut media = mounted(image(720));
    media.write_protected = true;
    let mut rig = Rig::new(DriveModel::Atari810, 0, Some(media));
    assert_eq!(put(&mut rig, 0, &[1; 128]), [ACK, ERROR]);
    assert!(rig.disk().delta().is_empty());
    assert_eq!(rig.status(10 * R), [0x1c, 0xbf, 0xe0, 0x00]);
}

#[test]
fn a_bad_data_checksum_ends_the_command() {
    let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(mounted(image(720))));
    let t0 = rig.command(0, b'W', 1);
    rig.idle();
    rig.take(t0);
    let mut events = Vec::new();
    bytes_at(&mut events, t0 + 5000, &[1; 129], CELL);
    rig.play(events);
    rig.idle();
    let u = t0 + 5000 + 129 * 10 * CELL;
    assert_eq!(rig.take(u), [(1530, NAK)]);
    assert!(rig.disk().delta().is_empty());
    assert_eq!(rig.drive().phase(), Phase::Idle);
}

#[test]
fn a_disk_change_before_the_search_ends_rejects_the_write() {
    // The tick the search ends, from a run that is left alone.
    let search_end = |rig: &mut Rig| {
        let t0 = rig.command(0, b'P', 1);
        rig.idle();
        rig.data(t0 + 5000, &[9; 128], CELL);
        while rig.drive().phase() != Phase::Store {
            let due = rig.next().unwrap();
            rig.tick(due);
        }
        let due = rig.drive().deadline().unwrap();
        rig.take(0);
        due
    };
    for (offset, expected) in [(-1_i64, ERROR), (0, ERROR), (1, COMPLETE)] {
        let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(mounted(image(720))));
        let due = search_end(&mut rig);
        let at = due.checked_add_signed(offset).unwrap();
        rig.run_to(at);
        assert_eq!(rig.port.eject(at, 1), Ok(Some(0)));
        rig.idle();
        assert_eq!(rig.heard.first().map(|h| h.1), Some(expected), "{offset}");
        assert_eq!(rig.disk().delta().is_empty(), expected == ERROR);
    }
}

#[test]
fn format_times_two_passes_per_track() {
    for (model, passes) in [(DriveModel::Atari810, 161), (DriveModel::Atari1050, 163)] {
        let mut rig = Rig::new(model, 0, Some(mounted(image(720))));
        let (a, b, _) = timing(model);
        // Leave the head on track 0.
        rig.command(0, b'R', 1);
        rig.idle();
        rig.take(0);
        let t0 = rig.command(8 * R, b'!', 0);
        rig.idle();
        let (slot, result, data) = reply(&rig.take(t0));
        assert_eq!((slot, result), (a + b + 1000 + passes * R, COMPLETE));
        assert_eq!(data, [0xff; 128]);
        assert_eq!(rig.disk().copies(1).next().unwrap().data, [0; 128]);
        assert_eq!(rig.disk().image(), &image(720));
    }
}

#[test]
fn a_protected_format_returns_the_refused_frame() {
    let mut media = mounted(image(720));
    media.write_protected = true;
    let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(media));
    let t0 = rig.command(0, b'"', 0);
    rig.idle();
    let (_, result, data) = reply(&rig.take(t0));
    assert_eq!(
        (result, data.len(), &data[..3]),
        (ERROR, 128, &[0xff, 0xff, 0][..])
    );
    assert_eq!(rig.status(100_000)[1], 0xbf);
}

#[test]
fn generic_drive_percom_and_high_speed() {
    let sd = [0x28, 1, 0, 0x12, 0, 0, 0, 0x80, 0xff, 0, 0, 0];
    let dd = [0x28, 1, 0, 0x12, 0, 4, 1, 0, 0xff, 0, 0, 0];
    let mut rig = Rig::new(DriveModel::DoubleDensity, 0, Some(mounted(image(720))));
    let t0 = rig.command(0, b'N', 0);
    rig.idle();
    let (slot, result, data) = reply(&rig.take(t0));
    assert_eq!((slot, result), (1052 + 949 + 787 - 93, COMPLETE));
    assert_eq!(data, sd);

    // Write it at high speed: the ACK stays at 19,200.
    let t0 = rig.command(100_000, 0xcf, 0);
    rig.idle();
    assert_eq!(rig.take(t0), [(1052, ACK)]);
    rig.ear_cell = HIGH_CELL;
    let u = rig.data(t0 + 5000, &dd, HIGH_CELL);
    rig.idle();
    assert_eq!(rig.take(u), [(1530, ACK), (1530 + 451 + 450, COMPLETE)]);

    // The PERCOM block applies at the next format.
    rig.ear_cell = 93;
    let t0 = rig.command(200_000, b'!', 0);
    rig.idle();
    let (_, result, data) = reply(&rig.take(t0));
    assert_eq!((result, data.len()), (COMPLETE, 256));
    let status = rig.status(400 * R);
    assert_eq!(status[0] & 0x20, 0x20);

    // A high-speed status: ACK slowly, then Complete and data fast.
    let t0 = rig.command(500 * R, 0xd3, 0);
    rig.run_to((t0 + 2001) * SLOT);
    rig.ear_cell = HIGH_CELL;
    rig.idle();
    let heard = rig.take(t0);
    assert_eq!(heard[0], (1052, ACK));
    assert_eq!(heard[1], (1052 + 949 + 734 - 93, COMPLETE));
    assert_eq!(heard[2].0, heard[1].0 + 451);
    assert_eq!(heard.len(), 7);
}

/// The ticks around the end of a command frame (ADR-0039 section 4).
#[test]
fn coincident_frame_edges() {
    let e = (1000 + 40 * CELL + 9 * CELL) * SLOT;
    for (release, t0) in [(e - 1, e), (e, e), (e + 1, e + 1)] {
        let mut rig = Rig::new(DriveModel::Atari810, 0, Some(mounted(image(720))));
        rig.frame(0, frame(b'S', 0), CELL, release);
        rig.run_to(t0 + 2000 * SLOT);
        assert_eq!(rig.heard.first(), Some(&(t0 + 1052 * SLOT, ACK)));
    }
    // A byte admitted on the tick COMMAND falls belongs to the new frame.
    let admitted = (1000 + 9 * CELL) * SLOT;
    for (assert_at, answers) in [(admitted, true), (admitted + 1, false)] {
        let mut rig = Rig::new(DriveModel::Atari810, 0, Some(mounted(image(720))));
        let mut events = vec![
            (assert_at, Wire::Command(false)),
            ((1000 + 50 * CELL + 500) * SLOT, Wire::Command(true)),
        ];
        bytes_at(&mut events, 1000, &frame(b'S', 0), CELL);
        rig.play(events);
        rig.idle();
        assert_eq!(!rig.heard.is_empty(), answers);
    }
}

#[test]
fn a_busy_drive_ignores_command() {
    let mut rig = Rig::new(DriveModel::Atari810, 0, Some(mounted(image(720))));
    let t0 = rig.command(0, b'R', 1);
    rig.command(t0 + 3000, b'S', 0);
    rig.idle();
    assert_eq!(rig.take(t0).len(), 2 + 129);
}

/// Restoring the drive between any two edges changes nothing.
#[test]
fn restore_between_any_two_edges() {
    let session = |churn: bool| {
        let mut rig = Rig::new(DriveModel::DoubleDensity, 12_345, Some(mounted(image(3))));
        rig.churn = churn;
        let mut heard = Vec::new();
        assert_eq!(put(&mut rig, 0, &[0x3c; 128]), [ACK, COMPLETE]);
        for (at, command, sector) in [(10 * R, b'R', 1), (20 * R, b'S', 0), (30 * R, b'!', 0)] {
            let t0 = rig.command(at, command, sector);
            rig.idle();
            heard.extend(rig.take(t0));
        }
        (heard, save(&mut rig.port))
    };
    let straight = session(false);
    let restored = session(true);
    assert_eq!(restored.0, straight.0);
    assert_eq!(restored.1, straight.1);
}

/// One FM track of sectors `(number, file status, angle, fill)`, as an ATX
/// image, with the weak offsets `(entry, offset)`.
fn atx(sectors: &[(u8, u8, u16, u8)], weak: &[(u8, u16)]) -> DiskMedia {
    let count = sectors.len();
    let list = 8 + 8 * count;
    let data = 32 + list + 8 * weak.len() + 8;
    let size = data + 128 * count + 8;
    let word = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let mut file = vec![0; 48 + 32];
    file[..4].copy_from_slice(b"AT8X");
    file[28] = 48;
    file[48..52].copy_from_slice(&word(size));
    file[58] = u8::try_from(count).unwrap();
    file[68] = 32;
    file.extend_from_slice(&word(list));
    file.extend_from_slice(&[1, 0, 0, 0]);
    for (i, &(number, status, angle, _)) in sectors.iter().enumerate() {
        file.extend_from_slice(&[number, status]);
        file.extend_from_slice(&angle.to_le_bytes());
        file.extend_from_slice(&word(data + 128 * i));
    }
    for &(entry, offset) in weak {
        file.extend_from_slice(&word(8));
        file.extend_from_slice(&[0x10, entry]);
        file.extend_from_slice(&offset.to_le_bytes());
    }
    file.extend_from_slice(&word(8 + 128 * count));
    file.extend_from_slice(&[0; 4]);
    for &(.., fill) in sectors {
        file.extend_from_slice(&[fill; 128]);
    }
    file.extend_from_slice(&[0; 8]);
    mounted(parse_disk(&file, None).unwrap())
}

/// Reads `sector` and returns the reply, the data and the controller status.
/// The slowest read, a missing sector on the 810, takes 30 revolutions.
fn read(rig: &mut Rig, at: u64, sector: u16) -> (u8, Vec<u8>, u8) {
    let t0 = rig.command(at, b'R', sector);
    rig.idle();
    let (_, result, data) = reply(&rig.take(t0));
    let controller = rig.status(at + 35 * R)[1];
    (result, data, controller)
}

/// Quirk 28: file status, then the controller status of the 810 and generic
/// profiles and of the 1050.
#[test]
fn controller_status_of_every_condition() {
    for (file, older, newer) in [
        (0x00, 0xff, 0xff),
        (0x08, 0xf7, 0xf7),
        (0x20, 0x9f, 0xdf),
        (0x28, 0x97, 0xd7),
        (0x04, 0xfc, 0xf9),
        (0x0c, 0xfc, 0xf1),
        (0x24, 0x9c, 0xd9),
        (0x18, 0xe7, 0xe7),
        (0x10, 0xef, 0xef),
    ] {
        let media = atx(&[(1, file, 0, 0x5a)], &[]);
        for model in MODELS {
            let status = if model == DriveModel::Atari1050 {
                newer
            } else {
                older
            };
            let result = if status == 0xff { COMPLETE } else { ERROR };
            let mut rig = Rig::new(model, 0, Some(media.clone()));
            let (reply, data, controller) = read(&mut rig, 0, 1);
            assert_eq!(
                (reply, controller, data.len()),
                (result, status, 128),
                "{file:#04x} {model:?}"
            );
            // A long sector shows its first 128 bytes; a sector without a
            // data field or a good address leaves the buffer as it was.
            let fill = if file & 0x10 == 0 { 0x5a } else { 0 };
            assert_eq!(data, [fill; 128], "{file:#04x} {model:?}");
        }
    }
    // A sector with no entry at all.
    for model in MODELS {
        let mut rig = Rig::new(model, 0, Some(atx(&[(1, 0, 0, 1)], &[])));
        let (reply, _, controller) = read(&mut rig, 0, 2);
        assert_eq!((reply, controller), (ERROR, 0xef), "{model:?}");
    }
}

/// The bytes of two reads of a weak sector.
fn weak_reads(model: DriveModel, seed: u64) -> [Vec<u8>; 2] {
    let media = atx(&[(1, 0x08, 0, 0)], &[(0, 4)]);
    let mut rig = Rig::new(model, seed, Some(media));
    [0, 40 * R].map(|at| {
        let (result, data, controller) = read(&mut rig, at, 1);
        assert_eq!((result, controller, &data[..4]), (ERROR, 0xf7, &[0; 4][..]));
        data
    })
}

#[test]
fn weak_sectors_replay_from_the_seed() {
    for model in MODELS {
        let [first, second] = weak_reads(model, 7);
        assert_ne!(first, second);
        assert_eq!(weak_reads(model, 7), [first.clone(), second]);
        assert_ne!(weak_reads(model, 8)[0], first);
    }
}

#[test]
fn a_write_changes_the_first_copy_and_makes_it_good() {
    // Two entries for sector 1, a CRC error on the last one, which is the
    // first copy.
    let media = atx(&[(1, 0x00, 0, 0x11), (1, 0x08, 13_021, 0x22)], &[]);
    let mut rig = Rig::new(DriveModel::Atari1050, 0, Some(media));
    assert_eq!(put(&mut rig, 0, &[0x33; 128]), [ACK, COMPLETE]);
    let after: Vec<(u8, u8)> = rig
        .disk()
        .copies(1)
        .map(|c| (c.data[0], c.status))
        .collect();
    assert_eq!(after, [(0x33, 0xff), (0x11, 0xff)]);
    let (result, _, controller) = read(&mut rig, 10 * R, 1);
    assert_eq!((result, controller), (COMPLETE, 0xff));
}

#[test]
fn a_disk_keeps_its_contents_out_of_the_drive() {
    let media = vec![mounted(image(720)), mounted(image(720))];
    let mut rig = Rig::with(DriveModel::Atari1050, 0, media);
    assert_eq!(put(&mut rig, 0, &[0x44; 128]), [ACK, COMPLETE]);
    assert_eq!(rig.port.insert(10 * R * SLOT, 1, 1), Ok(Some(0)));
    let (_, data, _) = read(&mut rig, 11 * R, 1);
    assert_eq!(data, [1; 128]);
    assert_eq!(rig.port.insert(50 * R * SLOT, 1, 0), Ok(Some(1)));
    let (_, data, _) = read(&mut rig, 51 * R, 1);
    assert_eq!(data, [0x44; 128]);
    assert!(rig.port.disks().disk(1).unwrap().delta().is_empty());
}

#[test]
fn a_disk_is_in_one_drive_and_the_manifest_is_bounded() {
    let model = DriveModel::Atari810;
    let mut port = port(model, 0, &[mounted(image(720))]);
    port.attach(drive(model, 2, 0)).unwrap();
    assert_eq!(port.load(2, 0), Err(InsertError::DiskInUse { drive: 1 }));
    assert_eq!(port.load(2, 1), Err(InsertError::NoSuchDisk(1)));
    assert_eq!(port.load(3, 0), Err(InsertError::NoSuchDrive(3)));
    assert_eq!(port.eject(0, 1), Ok(Some(0)));
    assert_eq!(port.insert(1, 2, 0), Ok(None));

    let many = vec![mounted(image(1)); 256];
    let refused = DiskShelf::new(*b"DISK", many, &[model]);
    assert_eq!(refused.err(), Some(TooManyDisks(256)));
}

#[test]
fn a_format_that_does_not_fit_the_disk_is_refused() {
    let dsdd_80 = [0x50, 1, 0, 0x12, 1, 4, 1, 0, 0xff, 0, 0, 0];
    let mut rig = Rig::new(DriveModel::DoubleDensity, 0, Some(mounted(image(720))));
    let t0 = rig.command(0, b'O', 0);
    rig.idle();
    rig.take(t0);
    rig.data(t0 + 5000, &dsdd_80, CELL);
    rig.idle();
    rig.heard.clear();
    let t0 = rig.command(200_000, b'!', 0);
    rig.idle();
    let (_, result, data) = reply(&rig.take(t0));
    assert_eq!(
        (result, data.len(), &data[..2]),
        (ERROR, 128, &[0xff, 0xff][..])
    );
    assert!(rig.disk().delta().is_empty());
}

#[test]
fn restore_in_the_middle_of_a_reply() {
    let media = atx(&[(1, 0x08, 0, 0)], &[(0, 4)]);
    let mut straight = Rig::new(DriveModel::Atari1050, 99, Some(media.clone()));
    let mut restored = Rig::new(DriveModel::Atari1050, 99, Some(media));
    let mut heard = Vec::new();
    for rig in [&mut straight, &mut restored] {
        let t0 = rig.command(0, b'R', 1);
        while rig.drive().phase() != Phase::Data {
            let due = rig.next().unwrap();
            rig.tick(due);
        }
        // Half a data frame further, between two bit edges.
        let middle = rig.next().unwrap() + 64 * 983 * SLOT + 1;
        rig.run_to(middle);
        assert_eq!(rig.drive().phase(), Phase::Data);
        if !heard.is_empty() {
            rig.reload();
        }
        rig.idle();
        heard.push((rig.take(t0), save(&mut rig.port)));
    }
    assert_eq!(heard[0], heard[1]);
}

#[test]
fn the_us_doubler_answers_a_fast_command_at_the_fast_rate() {
    const FAST: u64 = 34;
    let mut rig = Rig::new(DriveModel::UsDoubler, 0, Some(mounted(image(720))));
    rig.ear_cell = FAST;
    let t0 = 1000 + 50 * FAST + 500;
    rig.frame(0, frame(b'?', 0), FAST, t0 * SLOT);
    rig.idle();
    // ACK, then Complete 450 slots after the ACK slot, then the index.
    let complete = 499 + 394 + 450;
    let data = complete + 394 + 132;
    assert_eq!(
        rig.take(t0),
        [
            (499, ACK),
            (complete, COMPLETE),
            (data, 10),
            (data + 394, 10)
        ]
    );
}

#[test]
fn the_us_doubler_still_answers_at_the_standard_rate() {
    let mut rig = Rig::new(DriveModel::UsDoubler, 0, Some(mounted(image(720))));
    assert_eq!(rig.status(0), [0x00, 0xdf, 0xe0, 0x00]);
}

#[test]
fn the_xf551_moves_complete_and_data_to_the_fast_rate_by_bit_7() {
    let mut rig = Rig::new(DriveModel::Xf551, 0, Some(mounted(image(720))));
    let t0 = rig.command(0, 0xd3, 0);
    rig.run_to((t0 + 499 + 934) * SLOT);
    rig.ear_cell = HIGH_CELL;
    rig.idle();
    let complete = 499 + 934 + 1987 - 93;
    let data = complete + 451 + 2112;
    let heard = rig.take(t0);
    assert_eq!(heard[..2], [(499, ACK), (complete, COMPLETE)]);
    assert_eq!(heard[2], (data, 0x00));
    let bytes: Vec<u8> = heard[2..].iter().map(|h| h.1).collect();
    assert_eq!(bytes, [0x00, 0xff, 0xfe, 0x00, 0xfe]);
}

/// A rig with only the printer on the connector.
fn printer_rig() -> Rig {
    let mut rig = Rig::new(DriveModel::Atari810, 0, None);
    rig.port = SioPort::default();
    rig.port
        .attach(SioUnit::Printer(Printer::new(SLOT, *b"P1  ")))
        .unwrap();
    rig.ear_cell = 93;
    rig
}

fn printer_command(rig: &mut Rig, command: u8, aux1: u8) -> u64 {
    let t0 = 1000 + 50 * CELL + 500;
    let bytes = [0x40, command, aux1, 0];
    let frame = [0x40, command, aux1, 0, checksum(&bytes)];
    rig.frame(0, frame, CELL, t0 * SLOT);
    t0
}

#[test]
fn printer_status_vector() {
    let mut rig = printer_rig();
    let t0 = printer_command(&mut rig, b'S', 0);
    rig.idle();
    assert_eq!(
        rig.take(t0),
        [
            (0, ACK),
            (1382, COMPLETE),
            (2314, 0x00),
            (3246, 0x00),
            (4178, 0x10),
            (5110, 0x00),
            (6042, 0x10)
        ]
    );
}

#[test]
fn printer_captures_a_line_up_to_its_end_once() {
    let mut rig = printer_rig();
    let t0 = printer_command(&mut rig, b'W', b'N');
    rig.run_to((t0 + 2000) * SLOT);
    assert_eq!(rig.take(t0), [(0, ACK)]);
    let mut payload = [0x20; 40];
    payload[0] = 0x41;
    payload[1] = 0x9b;
    rig.data(t0 + 2000, &payload, CELL);
    rig.idle();
    let heard = rig.take(t0);
    assert_eq!((heard[0].1, heard[1].1), (ACK, COMPLETE));
    assert_eq!(heard[1].0 - heard[0].0, 932 + 450);
    let printer = rig.port.printer_mut().unwrap();
    let capture = printer.take_capture().unwrap();
    assert_eq!(capture.orientation, b'N');
    assert_eq!(capture.bytes, [0x41, 0x9b]);
    assert!(printer.take_capture().is_none());
}

#[test]
fn printer_is_silent_on_unknown_commands_and_naks_a_bad_orientation() {
    let mut rig = printer_rig();
    let t0 = printer_command(&mut rig, b'R', 0);
    rig.idle();
    assert_eq!(rig.take(t0), []);
    let mut rig = printer_rig();
    let t0 = printer_command(&mut rig, b'W', b'X');
    rig.idle();
    assert_eq!(rig.take(t0), [(0, NAK)]);
}
