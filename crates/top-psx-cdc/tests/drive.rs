// SPDX-License-Identifier: MPL-2.0
//! The drive with authored discs, seen through the four addresses.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "frames and positions are small, and user bytes wrap on purpose"
)]

use top_disc::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Frame,
    LeadIn,
    mode2::{self, SECTOR_BYTES},
    subchannel::SubQ,
};
use top_psx_cdc::{Area, Cdc, Controller, Identity, Loaded, Motion, SectorMemory};
use top_state::MemId;

const IDENTITY: Identity = Identity {
    version: [0x97, 0x01, 0x10, 0xc2],
    area: Area::Europe,
};
const SECOND: u32 = 33_868_800;
/// Clocks of a sector at single speed.
const SECTOR: u32 = SECOND / 75;
/// First response of a command with the motor on.
const FIRST: u32 = 0xc4e1;
/// Longer than anything the drive does.
const LIMIT: u32 = 8 * SECOND;

/// Track starts and the end of the disc. Track 1 is data with 260 sectors
/// after its gap; the others are audio.
const AUDIO: u32 = 410;
const LAST: u32 = 500;
const LEAD_OUT: u32 = 530;
/// A real-time audio sector among the data, and a damaged sector.
const XA_FRAME: u32 = 170;
const DAMAGED: u32 = 180;

const fn bcd(value: u32) -> u8 {
    (((value / 10) << 4) | (value % 10)) as u8
}

const fn msf(frame: u32) -> [u8; 3] {
    [bcd(frame / 4500), bcd(frame / 75 % 60), bcd(frame % 75)]
}

/// The user byte at a position of a data sector.
const fn user_byte(frame: u32, at: usize) -> u8 {
    (frame as usize * 7 + at) as u8
}

fn data_sector(frame: u32) -> [u8; SECTOR_BYTES] {
    let mut raw = [0; SECTOR_BYTES];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..15].copy_from_slice(&msf(frame));
    raw[15] = mode2::MODE;
    let submode = if frame == XA_FRAME { 0x64 } else { 0x08 };
    raw[16..24].copy_from_slice(&[1, 2, submode, 0, 1, 2, submode, 0]);
    for (at, byte) in raw[24..].iter_mut().enumerate() {
        *byte = user_byte(frame, at);
    }
    if frame == XA_FRAME {
        mode2::seal_form2(&mut raw);
    } else {
        mode2::seal_form1(&mut raw);
    }
    if frame == DAMAGED {
        raw[100] ^= 0xff;
    }
    raw
}

/// Left samples hold the frame number, right ones count down from zero.
fn audio_sector(frame: u32) -> [u8; SECTOR_BYTES] {
    let mut raw = [0; SECTOR_BYTES];
    for (pair, index) in raw.chunks_exact_mut(4).zip(0_i16..) {
        pair[..2].copy_from_slice(&(frame as i16).to_le_bytes());
        pair[2..].copy_from_slice(&(-index).to_le_bytes());
    }
    raw
}

fn sector(frame: u32) -> CdSector {
    let (track, start) = match frame {
        ..AUDIO => (1, 150),
        AUDIO..LAST => (2, AUDIO),
        _ => (3, LAST),
    };
    let control = if track == 1 { 0x41 } else { 0x01 };
    let index = u8::from(frame >= start);
    let [m, s, f] = msf(frame.abs_diff(start));
    let [am, asec, af] = msf(frame);
    let mut subcode = [0; 96];
    SubQ::sealed([control, track, index, m, s, f, 0, am, asec, af]).pack(&mut subcode);
    let raw = if track == 1 {
        data_sector(frame)
    } else {
        audio_sector(frame)
    };
    CdSector { raw, subcode }
}

fn unlicensed() -> CdMedia {
    built((0..LEAD_OUT).map(sector).collect())
}

fn built(sectors: Vec<CdSector>) -> CdMedia {
    let tracks = [(0, 150, true), (AUDIO, AUDIO, false), (LAST, LAST, false)];
    let tracks = tracks.map(|(start, index_one, data)| CdTrack {
        start,
        index_one,
        data,
    });
    CdMedia::new(Box::new(tracks), LEAD_OUT)
        .unwrap()
        .with_sectors(sectors.into())
        .unwrap()
}

const LICENCE: LeadIn = LeadIn {
    disc_type: None,
    wobble: Some(*b"SCEE"),
};

fn disc() -> CdMedia {
    unlicensed().with_lead_in(LICENCE)
}

/// The disc with one level in all of its compressed audio sector.
fn disc_with_sound(coding: u8, byte: u8) -> CdMedia {
    let mut sectors: Vec<_> = (0..LEAD_OUT).map(sector).collect();
    let raw = &mut sectors[XA_FRAME as usize].raw;
    raw[19] = coding;
    raw[23] = coding;
    for group in raw[24..24 + 18 * 128].chunks_exact_mut(128) {
        group[..16].fill(0);
        group[16..].fill(byte);
    }
    mode2::seal_form2(raw);
    built(sectors).with_lead_in(LICENCE)
}

fn memory() -> SectorMemory {
    SectorMemory::new(MemId {
        path: [4, 0, 0, 0],
        key: 1,
    })
}

struct Bench {
    host: Cdc,
    controller: Controller,
    memory: SectorMemory,
    disc: CdMedia,
    /// Clocks since the last stereo pair.
    phase: u32,
    pairs: Vec<[i16; 2]>,
    /// Those of them that came while the decoder was busy.
    decoded: Vec<[i16; 2]>,
}

impl Bench {
    /// A console right after power on.
    fn cold(disc: CdMedia) -> Self {
        Self {
            host: Cdc::new(),
            controller: Controller::new(IDENTITY, true),
            memory: memory(),
            disc,
            phase: 0,
            pairs: Vec::new(),
            decoded: Vec::new(),
        }
    }

    /// A console whose disc turns, with single speed and 2,048-byte sectors.
    fn new(disc: CdMedia) -> Self {
        let mut bench = Self::cold(disc);
        bench.run(SECOND);
        assert_eq!(bench.ask(0x0e, &[0]), (3, vec![2]));
        bench
    }

    /// Another console with the saved state of this one.
    fn copy(&self, disc: CdMedia) -> Self {
        let mut copy = Self::cold(disc);
        copy.host = self.host.clone();
        copy.phase = self.phase;
        let (state, drive) = self.controller.state();
        copy.controller.restore(state, drive).unwrap();
        let block = copy.memory.block_mut();
        assert!(block.write(0, self.memory.block().bytes()));
        copy
    }

    fn step(&mut self, clocks: u32) {
        if clocks > 0 && matches!(self.controller.due(&self.disc), Some((_, 0))) {
            self.step(0);
        }
        let due = self.controller.due(&self.disc);
        let mut frame = Frame::default();
        if let Some((number, _)) = due {
            self.disc.read_frame(number, &mut frame).unwrap();
        }
        let disc = Loaded {
            media: &self.disc,
            frame: due.map(|(number, _)| (number, &frame)),
        };
        self.controller
            .step(clocks, &mut self.host, &mut self.memory, Some(disc));
    }

    /// Lets at most `clocks` pass, to the next thing that happens. Returns
    /// the clocks that passed.
    fn go(&mut self, clocks: u32) -> u32 {
        let wait = self.controller.wait(&self.host).unwrap_or(u32::MAX);
        let clocks = clocks.min(wait).min(768 - self.phase);
        self.phase += clocks;
        if self.phase == 768 {
            self.phase = 0;
            let busy = self.host.status() & 4 != 0;
            let pair = self.controller.sample(&mut self.host, &self.memory);
            self.pairs.push(pair);
            if busy {
                self.decoded.push(pair);
            }
        }
        self.step(clocks);
        clocks
    }

    fn run(&mut self, clocks: u32) {
        let mut left = clocks;
        while left > 0 {
            left -= self.go(left);
        }
    }

    fn write(&mut self, bank: u8, port: u8, value: u8) {
        self.host.write(0, bank);
        self.host.write(port, value);
        self.step(0);
    }

    fn read(&mut self, port: u8) -> u8 {
        self.host.read(port, &self.memory)
    }

    fn send(&mut self, number: u8, parameters: &[u8]) {
        for &value in parameters {
            self.write(0, 2, value);
        }
        self.write(0, 1, number);
    }

    /// Runs to the next response and acknowledges it. Returns the clocks
    /// that passed, the response type and its bytes.
    fn answer(&mut self) -> (u32, u8, Vec<u8>) {
        let mut clocks = 0;
        while !self.host.pending() {
            assert!(clocks < LIMIT, "no response");
            clocks += self.go(LIMIT);
        }
        self.host.write(0, 1);
        let kind = self.read(3) & 7;
        let mut bytes = Vec::new();
        while self.host.status() & 0x20 != 0 {
            bytes.push(self.read(1));
        }
        self.write(1, 3, 0x07);
        (clocks, kind, bytes)
    }

    fn ask(&mut self, number: u8, parameters: &[u8]) -> (u8, Vec<u8>) {
        self.send(number, parameters);
        let (_, kind, bytes) = self.answer();
        (kind, bytes)
    }

    /// The response after the present one.
    fn next(&mut self) -> (u8, Vec<u8>) {
        let (_, kind, bytes) = self.answer();
        (kind, bytes)
    }

    /// Starts reading at a frame.
    fn read_from(&mut self, frame: u32) {
        assert_eq!(self.ask(0x02, &msf(frame)).0, 3);
        assert_eq!(self.ask(0x06, &[]).0, 3);
    }

    /// Takes the newest sector.
    fn take(&mut self) -> Vec<u8> {
        self.write(0, 3, 0);
        self.write(0, 3, 0x80);
        let mut bytes = Vec::new();
        while self.host.transferring() {
            assert_eq!(self.host.status() & 0x40, 0x40);
            bytes.push(self.read(2));
        }
        bytes
    }

    /// The absolute frame under the head and its track.
    fn place(&mut self) -> (u8, [u8; 3]) {
        let (kind, bytes) = self.ask(0x11, &[]);
        assert_eq!(kind, 3);
        (bytes[0], [bytes[5], bytes[6], bytes[7]])
    }
}

fn user_data(frame: u32) -> Vec<u8> {
    (0..2048).map(|at| user_byte(frame, at)).collect()
}

/// Note 18.
#[test]
fn a_disc_takes_a_second_to_start() {
    let mut bench = Bench::cold(disc());
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0]));
    assert_eq!(bench.ask(0x13, &[]), (5, vec![0x01, 0x80]));
    bench.run(SECOND);
    assert_eq!(bench.controller.motion(), Motion::Paused);
    assert_eq!(bench.ask(0x13, &[]), (3, vec![0x02, 1, 3]));
}

/// Note 25.
#[test]
fn identification() {
    let mut bench = Bench::new(disc());
    assert_eq!(bench.ask(0x1a, &[]), (3, vec![2]));
    let accepted = [&[2, 0, 0x20, 0][..], b"SCEE"].concat();
    assert_eq!(bench.answer(), (0x4a00, 2, accepted));
    assert_eq!(bench.ask(0x19, &[0x04]), (3, vec![2]));
    assert_eq!(bench.ask(0x19, &[0x05]), (3, vec![0, 0]));

    let mut bench = Bench::new(unlicensed());
    assert_eq!(bench.ask(0x19, &[0x05]), (3, vec![1, 0]));
    bench.ask(0x1a, &[]);
    assert_eq!(bench.next(), (5, vec![0x0a, 0x90, 0, 0, 0, 0, 0, 0]));
    // Only the audio bit of the mode lets it read.
    assert_eq!(bench.ask(0x06, &[]), (5, vec![0x03, 0x40]));
    bench.ask(0x0e, &[1]);
    assert_eq!(bench.ask(0x06, &[]).0, 3);
    assert_eq!(bench.next().0, 1);
}

/// Note 25.
#[test]
fn the_table_of_contents() {
    let mut bench = Bench::new(disc());
    assert_eq!(bench.ask(0x13, &[]), (3, vec![2, 1, 3]));
    assert_eq!(bench.ask(0x14, &[0]), (3, vec![2, 0, 7]));
    assert_eq!(bench.ask(0x14, &[1]), (3, vec![2, 0, 2]));
    assert_eq!(bench.ask(0x14, &[3]), (3, vec![2, 0, 6]));
    assert_eq!(bench.ask(0x14, &[4]), (5, vec![3, 0x10]));
    assert_eq!(bench.ask(0x14, &[0x0a]), (5, vec![3, 0x10]));
    for (point, entry) in [
        (0xa0, [0x41, 0, 0xa0, 0, 0, 0, 0, 1, 0, 0, 0]),
        (0xa1, [0x01, 0, 0xa1, 0, 0, 0, 0, 3, 0, 0, 0]),
        (0xa2, [0x01, 0, 0xa2, 0, 0, 0, 0, 0, 7, 5, 0]),
        (0x02, [0x01, 0, 0x02, 0, 0, 0, 0, 0, 5, 0x35, 0]),
    ] {
        assert_eq!(bench.ask(0x1d, &[1, point]), (3, vec![2]));
        assert_eq!(bench.next(), (2, entry.to_vec()));
    }
    bench.ask(0x1d, &[1, 9]);
    let (clocks, kind, bytes) = bench.answer();
    assert_eq!((clocks, kind, bytes), (6 * SECOND, 5, vec![0x06, 0x04]));

    bench.ask(0x19, &[0x04]);
    assert_eq!(bench.ask(0x1e, &[]).0, 3);
    assert_eq!(bench.next(), (2, vec![2]));
    assert_eq!(bench.ask(0x19, &[0x05]), (3, vec![1, 1]));

    let first = Identity {
        version: [0x94, 0x09, 0x19, 0xc0],
        area: Area::Unnamed,
    };
    bench.controller = Controller::new(first, true);
    bench.run(SECOND);
    assert_eq!(bench.ask(0x1d, &[1, 2]), (5, vec![3, 0x40]));
    assert_eq!(bench.ask(0x1e, &[]), (5, vec![3, 0x40]));
}

/// Notes 21 and 22.
#[test]
fn a_data_seek_ends_at_the_header_it_looks_for() {
    let mut bench = Bench::new(disc());
    assert_eq!(bench.ask(0x10, &[]), (5, vec![0x03, 0x80]));
    bench.ask(0x02, &[0, 2, 4]);
    assert_eq!(bench.ask(0x15, &[]), (3, vec![2]));
    // Twenty thousand clocks and the start from a pause, then two sectors.
    let seek = 20_000 + 2 * 1_237_952;
    assert_eq!(bench.answer(), (seek + 2 * SECTOR, 2, vec![2]));
    assert_eq!(bench.controller.motion(), Motion::Standby);
    let header = vec![0, 2, 4, 2, 1, 2, 8, 0];
    assert_eq!(bench.ask(0x10, &[]), (3, header));
    let place = vec![1, 1, 0, 0, 6, 0, 2, 6];
    assert_eq!(bench.ask(0x11, &[]), (3, place));
    for _ in 0..30 {
        bench.run(SECTOR);
        let (track, [_, second, frame]) = bench.place();
        assert_eq!((track, second), (1, if frame > 0x70 { 1 } else { 2 }));
        assert!(frame <= 6 || frame > 0x70, "{frame:x}");
    }
}

/// Note 21.
#[test]
fn a_data_seek_into_audio_fails() {
    let mut bench = Bench::new(disc());
    bench.ask(0x02, &msf(AUDIO + 5));
    bench.ask(0x15, &[]);
    assert_eq!(bench.next(), (5, vec![0x06, 0x04]));
    // The other seek command needs no header.
    bench.ask(0x02, &msf(AUDIO + 5));
    bench.ask(0x16, &[]);
    assert_eq!(bench.next(), (2, vec![2]));
    assert_eq!(bench.ask(0x10, &[]), (5, vec![0x03, 0x80]));
    assert_eq!(bench.place().0, 1, "nine frames before the target");
}

/// Notes 23 and 26.
#[test]
fn sectors_reach_the_program() {
    let mut bench = Bench::new(disc());
    bench.read_from(154);
    assert_eq!(bench.next(), (1, vec![0x22]));
    assert_eq!(bench.take(), user_data(154));
    // Past the end the same byte repeats.
    assert_eq!(bench.host.status() & 0x40, 0);
    let repeated = user_byte(154, 2040);
    assert_eq!([bench.read(2), bench.read(2)], [repeated; 2]);
    // The same sector again, from its first byte.
    assert_eq!(bench.take(), user_data(154));
    let (clocks, kind, _) = bench.answer();
    assert_eq!((clocks, kind), (SECTOR, 1));
    assert_eq!(bench.take(), user_data(155));
    // One that is not taken is lost to the next.
    bench.next();
    bench.next();
    assert_eq!(bench.take(), user_data(157));

    bench.ask(0x0e, &[0xa0]);
    bench.next();
    bench.next();
    let whole = bench.take();
    assert_eq!(whole.len(), 2340);
    let frame = whole[2];
    assert_eq!(whole[..2], [0, 2]);
    assert_eq!(whole[3], 2);
    let number = 150 + u32::from(frame >> 4) * 10 + u32::from(frame & 15);
    assert_eq!(whole, data_sector(number)[12..]);
}

/// Note 23.
#[test]
fn damaged_and_real_time_sectors() {
    let mut bench = Bench::new(disc());
    bench.ask(0x0e, &[0x80]);
    bench.read_from(DAMAGED);
    assert_eq!(bench.answer().1, 1);
    assert_eq!(bench.take(), user_data(DAMAGED));

    for (mode, next) in [(0x80, XA_FRAME), (0xc0, XA_FRAME + 1)] {
        bench.ask(0x0e, &[mode]);
        bench.read_from(XA_FRAME - 1);
        assert_eq!(bench.next().0, 1);
        assert_eq!(bench.take(), user_data(XA_FRAME - 1));
        let (clocks, kind, _) = bench.answer();
        assert_eq!((clocks, kind), (SECTOR / 2 * (next - XA_FRAME + 1), 1));
        assert_eq!(bench.take(), user_data(next));
    }
}

/// Notes 9 and 19.
#[test]
fn pause_and_stop() {
    let mut bench = Bench::new(disc());
    bench.read_from(200);
    bench.next();
    bench.send(0x09, &[]);
    let (clocks, kind, bytes) = bench.answer();
    assert_eq!((clocks, kind, bytes), (FIRST, 3, vec![0x22]));
    assert_eq!(bench.answer(), (0x21_181c, 2, vec![2]));
    bench.ask(0x09, &[]);
    assert_eq!(bench.answer(), (0x1df2, 2, vec![2]));
    // Reading goes on where it stopped.
    assert_eq!(bench.ask(0x06, &[]).0, 3);
    assert_eq!(bench.next().0, 1);
    let sector = bench.take();
    let resumed = (199..203).find(|&frame| sector == user_data(frame));
    assert!(resumed.is_some());

    assert_eq!(bench.ask(0x07, &[]), (5, vec![0x23, 0x20]));
    assert_eq!(bench.ask(0x08, &[]).0, 3);
    assert_eq!(bench.answer(), (0xd3_8aca, 2, vec![0]));
    bench.ask(0x08, &[]);
    assert_eq!(bench.answer(), (0x1d7b, 2, vec![0]));
    assert_eq!(bench.ask(0x07, &[]).0, 3);
    assert_eq!(bench.answer(), (3_386_880, 2, vec![2]));
}

#[test]
fn initialisation_rests_the_head_at_the_start() {
    let mut bench = Bench::new(disc());
    bench.read_from(300);
    bench.next();
    bench.send(0x0a, &[]);
    while bench.answer().1 != 3 {}
    assert_eq!(bench.answer(), (4_100_000, 2, vec![2]));
    assert_eq!(bench.controller.motion(), Motion::Paused);
    assert_eq!(bench.controller.mode(), 0x20);
}

/// Note 24.
#[test]
fn audio_plays_with_reports_and_ends_with_its_track() {
    let mut bench = Bench::new(disc());
    assert_eq!(bench.ask(0x04, &[]), (5, vec![0x03, 0x80]));
    bench.ask(0x0e, &[0x07]);
    bench.pairs.clear();
    assert_eq!(bench.ask(0x03, &[2]), (3, vec![2]));
    // Frame 464 is the first after the wait, 470 the first with new tens.
    let absolute = vec![0x82, 2, 1, 0, 6, 0x20, 0xd6, 0x01];
    assert_eq!(bench.next(), (1, absolute));
    // The pipe is full of audio. Neither slot is a data sector to inspect.
    let (_, drive) = bench.controller.state();
    assert!(drive.buffered_data(&bench.memory, 0).is_none());
    assert!(drive.buffered_data(&bench.memory, 1).is_none());
    let relative = vec![0x82, 2, 1, 0, 0x80, 0x70, 0xe0, 0x01];
    assert_eq!(bench.next(), (1, relative));
    assert_eq!(bench.next().1[4..6], [6, 0x40]);
    assert_eq!(bench.next(), (4, vec![0x82]));
    assert_eq!(bench.controller.motion(), Motion::Paused);
    assert_eq!(bench.place(), (3, [0, 6, 0x50]));

    let start = bench.pairs.iter().position(|pair| *pair != [0; 2]).unwrap();
    let heard = &bench.pairs[start..];
    for (index, pair) in heard.iter().take(588 * 60).enumerate() {
        let frame = AUDIO as usize + index / 588;
        assert_eq!(*pair, [frame as i16, -((index % 588) as i16)], "{index}");
    }

    // To the end of the disc, muted.
    bench.ask(0x0e, &[0x01]);
    bench.ask(0x0b, &[]);
    bench.pairs.clear();
    assert_eq!(bench.ask(0x03, &[]).0, 3);
    assert_eq!(bench.next(), (4, vec![2]));
    assert!(bench.pairs.iter().all(|pair| *pair == [0; 2]));
}

/// Note 19.
#[test]
fn a_search_skips_frames() {
    let mut bench = Bench::new(disc());
    bench.ask(0x0e, &[0x01]);
    bench.ask(0x03, &[2]);
    while bench.controller.motion() != Motion::Playing {
        bench.run(SECTOR);
    }
    let frame = |bench: &mut Bench| {
        let (_, [_, second, frame]) = bench.place();
        u32::from(second) * 75 + u32::from(frame >> 4) * 10 + u32::from(frame & 15)
    };
    let from = frame(&mut bench);
    assert_eq!(bench.ask(0x04, &[]), (3, vec![0x82]));
    bench.run(3 * SECTOR);
    let to = frame(&mut bench);
    assert!((from + 24..from + 40).contains(&to), "{from} {to}");
    assert_eq!(bench.ask(0x05, &[]), (3, vec![0x82]));
    bench.run(4 * SECTOR);
    assert!(frame(&mut bench) < to);
}

/// Note 14.
#[test]
fn an_opened_lid_stops_the_drive() {
    let mut bench = Bench::new(disc());
    bench.read_from(160);
    bench.next();
    bench.controller.set_lid(true, true);
    bench.step(0);
    assert_eq!(bench.next(), (5, vec![0x11, 0x08]));
    assert_eq!(bench.ask(0x06, &[]), (5, vec![0x11, 0x80]));
    bench.controller.set_lid(false, true);
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0x10]));
    bench.run(SECOND);
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0x02]));
    bench.read_from(160);
    bench.next();
    assert_eq!(bench.take(), user_data(160));
}

/// Note 27.
#[test]
fn sessions() {
    let mut bench = Bench::new(disc());
    assert_eq!(bench.ask(0x12, &[0]), (5, vec![0x03, 0x10]));
    bench.ask(0x12, &[1]);
    assert_eq!(bench.next(), (2, vec![2]));
    bench.ask(0x12, &[2]);
    assert_eq!(bench.next(), (5, vec![0x06, 0x40]));
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0]));

    let tracks = [(0, 150, true, 400), (400, AUDIO, false, LAST)];
    let extents = tracks.map(|(start, index_one, _, end)| CdTrackExtent {
        start,
        stored_start: start,
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices: Box::new([CdIndex {
            number: 1,
            absolute: index_one,
        }]),
        stored_pregap: CdRawStatus::Stored,
        virtual_pregap: CdRawStatus::Synthesized,
    });
    let session = |start, track, lead_out| CdSession {
        start,
        first_track: track,
        last_track: track,
        lead_out,
    };
    let sessions = [session(0, 1, 400), session(400, 2, LAST)];
    let layout = CdLayout::new(Box::new(sessions), Box::new(extents)).unwrap();
    let tracks = tracks.map(|(start, index_one, data, _)| CdTrack {
        start,
        index_one,
        data,
    });
    let sectors: Vec<_> = (0..LAST).map(sector).collect();
    let disc = CdMedia::with_layout(Box::new(tracks), layout.into())
        .unwrap()
        .with_sectors(sectors.into())
        .unwrap();
    let mut bench = Bench::new(disc);
    assert_eq!(bench.ask(0x13, &[]), (3, vec![2, 1, 1]));
    bench.ask(0x12, &[2]);
    assert_eq!(bench.next(), (2, vec![2]));
    assert_eq!(bench.ask(0x13, &[]), (3, vec![2, 2, 2]));
    bench.ask(0x12, &[4]);
    assert_eq!(bench.next(), (5, vec![0x06, 0x20]));
}

/// Sends the unlock sequence with these last words.
fn unlock(bench: &mut Bench, region: &[u8]) {
    let words: [&[u8]; 7] = [
        b"",
        b"Licensed by",
        b"Sony",
        b"Computer",
        b"Entertainment",
        region,
        b"",
    ];
    for (number, words) in (0x50..).zip(words) {
        assert_eq!(bench.ask(number, words), (5, vec![0x03, 0x40]));
    }
}

/// Whether a read command is refused.
fn refuses(bench: &mut Bench) -> bool {
    bench.ask(0x02, &msf(190));
    bench.ask(0x06, &[]) == (5, vec![0x03, 0x40])
}

/// Note 32.
#[test]
fn the_unlock_sequence() {
    let mut bench = Bench::new(unlicensed());
    assert!(refuses(&mut bench));
    unlock(&mut bench, b"of America");
    assert!(refuses(&mut bench));
    unlock(&mut bench, b"(Europe)");
    // Identification still tells the truth.
    bench.ask(0x1a, &[]);
    assert_eq!(bench.next().0, 5);
    assert!(!refuses(&mut bench));
    assert_eq!(bench.next().0, 1);
    assert_eq!(bench.take(), user_data(190));
    bench.ask(0x09, &[]);
    bench.next();
    bench.ask(0x57, &[]);
    assert!(refuses(&mut bench));
}

/// Note 32: controllers without the sequence stay locked.
#[test]
fn some_controllers_do_not_unlock() {
    for (area, last) in [(Area::Japan, 0xc2), (Area::Europe, 0xc0)] {
        let identity = Identity {
            version: [0x97, 0x01, 0x10, last],
            area,
        };
        let mut bench = Bench::cold(unlicensed());
        bench.controller = Controller::new(identity, true);
        bench.run(SECOND);
        for region in [b"Inc.".as_slice(), b"(Europe)"] {
            unlock(&mut bench, region);
            assert!(refuses(&mut bench));
        }
    }
}

/// Plays the compressed sector of a disc and returns what was heard of it.
fn listen(disc: CdMedia, mode: u8, filter: [u8; 2], prepare: impl Fn(&mut Bench)) -> Bench {
    let mut bench = Bench::new(disc);
    prepare(&mut bench);
    bench.ask(0x0e, &[mode]);
    bench.ask(0x0d, &filter);
    bench.read_from(XA_FRAME - 1);
    bench.run(SECOND);
    assert_eq!(bench.pairs.last(), Some(&[0; 2]));
    bench
}

/// The level 0x4000 after the filter, which takes a tenth away.
const LEVEL: std::ops::RangeInclusive<i16> = 0x39f2..=0x3a0e;

/// Notes 29 and 30.
#[test]
fn compressed_audio_plays_at_its_rate() {
    // Left 4, right -4 in four bits: 2,016 pairs.
    let bench = listen(disc_with_sound(0x01, 0xc4), 0xc0, [0; 2], |_| {});
    assert_eq!(bench.decoded.len(), 2016 * 7 / 6);
    assert_eq!(bench.decoded[0], [0; 2]);
    for [left, right] in &bench.decoded[100..] {
        assert!(LEVEL.contains(left), "{left}");
        assert!((left + right).abs() <= 1, "{left} {right}");
    }
    // Eight bits, one channel and half the rate: 2,016 samples.
    let bench = listen(disc_with_sound(0x14, 0x40), 0xc0, [0; 2], |_| {});
    assert_eq!(bench.decoded.len(), 2016 * 7 / 3);
    for [left, right] in &bench.decoded[100..] {
        assert!(LEVEL.contains(left), "{left}");
        assert_eq!(left, right);
    }
}

/// Note 28. The sector is file 1, channel 2.
#[test]
fn the_filter_selects_compressed_audio() {
    for (mode, filter, heard) in [
        (0xc8, [1, 2], true),
        (0xc8, [1, 3], false),
        (0xc8, [0, 2], false),
        (0xc0, [1, 3], true),
        (0x88, [1, 2], false),
    ] {
        let bench = listen(disc_with_sound(0x01, 0xc4), mode, filter, |_| {});
        assert_eq!(!bench.decoded.is_empty(), heard, "{mode:x} {filter:?}");
    }
}

/// Note 31.
#[test]
fn a_muted_decoder_goes_on() {
    let ways: [fn(&mut Bench); 2] = [
        |bench| assert_eq!(bench.ask(0x0b, &[]).0, 3),
        |bench| bench.write(3, 3, 1),
    ];
    for way in ways {
        let bench = listen(disc_with_sound(0x01, 0xc4), 0xc0, [0; 2], way);
        assert_eq!(bench.decoded, vec![[0; 2]; 2352]);
    }
}

#[test]
fn a_restored_decoder_plays_on() {
    let disc = || disc_with_sound(0x01, 0x71);
    let mut bench = Bench::new(disc());
    bench.ask(0x0e, &[0xc0]);
    bench.read_from(XA_FRAME - 1);
    while bench.decoded.len() < 1000 {
        bench.go(LIMIT);
    }
    let mut copy = bench.copy(disc());
    copy.run(SECOND / 10);
    let before = bench.pairs.len();
    bench.run(SECOND / 10);
    assert_eq!(copy.pairs, bench.pairs[before..]);
    assert_eq!(copy.controller, bench.controller);
    assert_eq!(copy.decoded.len(), 2352 - 1000);
}

#[test]
fn a_restored_drive_reads_on() {
    let mut bench = Bench::new(disc());
    bench.read_from(190);
    for part in [100_000, SECTOR, 2_000_000, 3 * SECTOR] {
        bench.run(part);
        let mut copy = bench.copy(disc());
        for _ in 0..3 {
            assert_eq!(copy.answer(), bench.answer());
            assert_eq!(copy.take(), bench.take());
        }
        assert_eq!(copy.controller, bench.controller);
    }
}
