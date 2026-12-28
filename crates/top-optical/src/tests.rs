// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::{sync::Arc, vec, vec::Vec};
use top_disc::{CdTrack, FrameSource, HIGH_DENSITY_START_FAD, gdi_layout, parse_gdi};
use top_state::{Pod, Put};

use super::*;

// Synthetic grid. No wall time or hardware latency is implied.
const GRID: Timing = Timing {
    spin_up: 7,
    seek: &[(0, 0), (1, 3), (150, 11)],
    period: 24,
    single_density: 4,
    high_density: 12,
};

struct Pattern(u8);

fn subq(position: u32) -> SubQ {
    let mut q = SubQ::sealed([u8::try_from(position % 256).unwrap(); 10]);
    if position == 151 {
        q.0[11] ^= 1;
    }
    q
}

impl FrameSource for Pattern {
    fn identity(&self) -> [u8; 32] {
        [self.0; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, position: u32, out: &mut Frame) -> Result<(), MediaFault> {
        out.raw.fill(self.0);
        if self.0 == 0 {
            return Err(MediaFault {
                frame: position,
                container: "synthetic".into(),
                path: "test".into(),
                code: 1,
                reason: "partial read".into(),
            });
        }
        out.kind = if position == 153 {
            SectorKind::Audio
        } else {
            SectorKind::Mode1
        };
        out.raw[..12].copy_from_slice(&mode2::SYNC);
        out.raw[15] = if position == 150 { 1 } else { 2 };
        out.raw[18] = if position == 152 {
            mode2::SUBMODE_FORM2
        } else {
            0
        };
        out.raw[22] = out.raw[18];
        out.subcode.fill(0x81);
        subq(position).pack(&mut out.subcode);
        Ok(())
    }
}

fn disc(marker: u8) -> CdMedia {
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        },
        CdTrack {
            start: 153,
            index_one: 153,
            data: false,
        },
    ];
    CdMedia::new(tracks.into_boxed_slice(), 154)
        .unwrap()
        .with_frame_source(Arc::new(Pattern(marker)))
        .unwrap()
}

fn seated(timing: Timing, media: CdMedia) -> Drive {
    let discs = DiscSet::new(vec![media, disc(9)].into_boxed_slice()).unwrap();
    let mut drive = Drive::new(timing, discs).unwrap();
    drive.tray(LidAction::Open).unwrap();
    drive.tray(LidAction::Insert(0)).unwrap();
    drive.tray(LidAction::Close).unwrap();
    drive
}

fn step(drive: &mut Drive, ticks: u64) -> Step {
    drive.step(ticks, &mut Frame::default()).unwrap()
}

fn edge(drive: &mut Drive) -> Event {
    let delay = drive.next_event().unwrap();
    let result = step(drive, delay);
    assert_eq!(result.elapsed, delay);
    result.event.unwrap()
}

fn ready() -> Drive {
    let mut drive = seated(GRID, disc(5));
    assert!(drive.spin_up());
    assert_eq!(edge(&mut drive), Event::SpunUp);
    drive
}

#[test]
fn tray_interlocks_abort_and_replace_the_medium() {
    let mut drive = ready();
    assert!(drive.seek(150));
    let before = drive.state();
    assert_eq!(drive.tray(LidAction::Remove), Err(LidError::Closed));
    drive.tray(LidAction::Close).unwrap();
    assert_eq!(drive.state(), before);
    drive.tray(LidAction::Open).unwrap();
    assert_eq!(drive.next_event(), None);
    assert!(!drive.spin_up());
    assert_eq!(drive.tray(LidAction::Insert(2)), Err(LidError::NoSuchDisc));
    assert_eq!(drive.state().disc, Some(0));
    drive.tray(LidAction::Remove).unwrap();
    drive.tray(LidAction::Close).unwrap();
    assert!(!drive.spin_up());
    drive.tray(LidAction::Open).unwrap();
    drive.tray(LidAction::Insert(1)).unwrap();
    drive.tray(LidAction::Close).unwrap();
    assert!(drive.spin_up());
    assert_eq!(edge(&mut drive), Event::SpunUp);
    assert!(drive.read(Speed::Single));
    let mut frame = Frame::default();
    let result = drive.step(24, &mut frame).unwrap();
    assert!(matches!(
        result.event,
        Some(Event::Sector { position: 0, .. })
    ));
    assert_eq!(frame.raw[24], 9);
    drive.tray(LidAction::Open).unwrap();
    assert_eq!(step(&mut drive, u64::MAX).event, None);
}

#[test]
fn spin_and_seek_stop_at_each_deadline_in_both_directions() {
    let mut drive = seated(GRID, disc(5));
    assert!(!drive.seek(150));
    assert!(drive.spin_up());
    assert!(!drive.spin_up());
    assert_eq!(step(&mut drive, 6).event, None);
    assert!(!drive.read(Speed::Single));
    assert_eq!(
        step(&mut drive, 8),
        Step {
            elapsed: 1,
            event: Some(Event::SpunUp)
        }
    );
    assert!(drive.seek(149));
    assert_eq!(drive.next_event(), Some(3));
    assert!(drive.seek(150));
    assert_eq!(step(&mut drive, 10).event, None);
    assert_eq!(drive.state().position, 0);
    assert!(!drive.seek(154));
    assert_eq!(edge(&mut drive), Event::Arrived(150));
    assert!(drive.seek(150));
    assert_eq!(step(&mut drive, 0).event, Some(Event::Arrived(150)));
    assert!(drive.seek(0));
    assert_eq!(drive.next_event(), Some(11));
    assert_eq!(edge(&mut drive), Event::Arrived(0));
}

#[test]
fn sequential_mode_one_xa_audio_and_unrepaired_q() {
    let mut drive = ready();
    assert!(drive.seek(150));
    assert_eq!(edge(&mut drive), Event::Arrived(150));
    assert!(drive.read(Speed::Single));
    let mut frame = Frame::default();
    for (position, channel) in [
        (150, Channel::Data(SectorFormat::Mode1)),
        (151, Channel::Data(SectorFormat::Mode2Form1)),
        (152, Channel::Data(SectorFormat::Mode2Form2)),
        (153, Channel::Audio),
    ] {
        assert_eq!(step(&mut drive, 23).event, None);
        let result = drive.step(50, &mut frame).unwrap();
        assert_eq!(result.elapsed, 1);
        let q = subq(position);
        assert_eq!(q.is_valid(), position != 151);
        assert_eq!(
            result.event,
            Some(Event::Sector {
                position,
                channel,
                q,
                last: position == 153
            })
        );
        assert_eq!(frame.raw[24..], [5; 2328]);
        assert!(frame.subcode.iter().all(|symbol| symbol & !0x40 == 0x81));
    }
    assert_eq!(drive.state().position, 153);
    assert_eq!(drive.state().phase, Phase::Ready);
    assert_eq!(step(&mut drive, 24).event, None);
}

#[test]
fn density_gap_requires_seek_and_high_area_has_its_own_rate() {
    let tracks = parse_gdi(b"2\n1 0 4 2048 a 0\n2 45000 4 2048 b 0\n").unwrap();
    let media = gdi_layout(&tracks, &[1, 2])
        .unwrap()
        .with_frame_source(Arc::new(Pattern(5)))
        .unwrap();
    let mut drive = seated(GRID, media);
    assert!(drive.spin_up());
    assert_eq!(edge(&mut drive), Event::SpunUp);
    assert!(drive.seek(150));
    assert_eq!(edge(&mut drive), Event::Arrived(150));
    assert!(drive.read(Speed::Area));
    assert_eq!(drive.next_event(), Some(6));
    assert!(matches!(edge(&mut drive), Event::Sector { last: true, .. }));
    assert!(!drive.seek(151));
    assert!(drive.seek(HIGH_DENSITY_START_FAD));
    assert_eq!(edge(&mut drive), Event::Arrived(HIGH_DENSITY_START_FAD));
    assert!(drive.read(Speed::Area));
    assert_eq!(drive.next_event(), Some(2));
    assert!(matches!(
        edge(&mut drive),
        Event::Sector { last: false, .. }
    ));
    assert_eq!(drive.next_event(), Some(2));
}

#[test]
fn pause_freezes_double_speed_and_stop_and_reset_cancel_work() {
    let mut drive = ready();
    assert!(drive.read(Speed::Double));
    assert_eq!(step(&mut drive, 5).event, None);
    drive.pause();
    let paused = drive.state();
    assert_eq!(step(&mut drive, u64::MAX).event, None);
    assert_eq!(drive.state(), paused);
    drive.resume();
    assert_eq!(drive.next_event(), Some(7));
    assert!(matches!(
        edge(&mut drive),
        Event::Sector { position: 0, .. }
    ));
    assert_eq!(drive.next_event(), Some(12));
    drive.stop();
    assert_eq!(drive.next_event(), None);
    assert!(drive.spin_up());
    drive.reset();
    assert_eq!(
        drive.state(),
        State {
            disc: Some(0),
            ..State::default()
        }
    );
    drive.tray(LidAction::Open).unwrap();
    drive.reset();
    assert!(drive.state().open);
}

#[test]
fn partial_host_read_cannot_commit_position_time_or_bytes() {
    let mut drive = seated(GRID, disc(0));
    assert!(drive.spin_up());
    assert_eq!(edge(&mut drive), Event::SpunUp);
    assert!(drive.read(Speed::Single));
    assert_eq!(step(&mut drive, 23).event, None);
    let before = drive.state();
    let mut out = Frame::default();
    out.raw.fill(42);
    for _ in 0..2 {
        assert_eq!(drive.step(8, &mut out).unwrap_err().frame, 0);
        assert_eq!(drive.state(), before);
        assert_eq!(out.raw, [42; 2352]);
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn round_trip(state: State) -> Drive {
    let mut bytes = Bytes::default();
    state.put(&mut bytes);
    assert_eq!(bytes.0.len(), 21);
    let mut decoded = State::default();
    decoded.get(&mut bytes.0.as_slice()).unwrap();
    assert_eq!(decoded, state);
    let mut file = Bytes::default();
    state.put_file(&mut file);
    assert_eq!(file.0.len(), 70);
    let mut decoded = State::default();
    decoded.get_file(&mut file.0.as_slice()).unwrap();
    assert_eq!(decoded, state);
    let mut restored = seated(GRID, disc(5));
    restored.restore(decoded).unwrap();
    assert_eq!(restored.state(), state);
    restored
}

#[test]
fn both_state_codecs_resume_at_identical_edges_and_bytes() {
    let mut drive = seated(GRID, disc(5));
    assert!(drive.spin_up());
    assert_eq!(step(&mut drive, 4).event, None);
    let mut restored = round_trip(drive.state());
    assert_eq!(edge(&mut drive), edge(&mut restored));
    assert!(drive.seek(150));
    assert_eq!(step(&mut drive, 2).event, None);
    let mut restored = round_trip(drive.state());
    assert_eq!(edge(&mut drive), edge(&mut restored));
    assert!(drive.read(Speed::Double));
    assert_eq!(step(&mut drive, 3).event, None);
    drive.pause();
    let mut restored = round_trip(drive.state());
    drive.resume();
    restored.resume();
    let mut original = Frame::default();
    let mut replay = Frame::default();
    for ticks in [8, 1, 12, 4, 8, 13, 30] {
        let expected = drive.step(ticks, &mut original).unwrap();
        assert_eq!(restored.step(ticks, &mut replay).unwrap(), expected);
        assert_eq!(original.raw, replay.raw);
        assert_eq!(original.subcode, replay.subcode);
        assert_eq!(original.kind, replay.kind);
        assert_eq!(drive.state(), restored.state());
        restored = round_trip(restored.state());
    }
}

#[test]
fn bad_profiles_and_impossible_cuts_are_refused_atomically() {
    for timing in [
        Timing { seek: &[], ..GRID },
        Timing {
            seek: &[(1, 1)],
            ..GRID
        },
        Timing {
            seek: &[(0, 1), (0, 2)],
            ..GRID
        },
        Timing {
            seek: &[(0, 1), (2, 2), (1, 3)],
            ..GRID
        },
        Timing {
            single_density: 0,
            ..GRID
        },
        Timing {
            high_density: 0,
            ..GRID
        },
        Timing { period: 11, ..GRID },
        Timing { period: 0, ..GRID },
    ] {
        assert!(Drive::new(timing, DiscSet::default()).is_none());
    }
    let mut drive = ready();
    assert!(drive.read(Speed::Double));
    let state = drive.state();
    for invalid in [
        State {
            open: true,
            ..state
        },
        State {
            disc: Some(2),
            ..state
        },
        State {
            disc: None,
            ..state
        },
        State {
            remaining: 0,
            ..state
        },
        State {
            remaining: 13,
            ..state
        },
        State { target: 3, ..state },
        State {
            position: 154,
            target: 154,
            ..state
        },
        State {
            phase: Phase::Ready,
            ..state
        },
        State {
            phase: Phase::Stopped,
            speed: Speed::Single,
            ..state
        },
        State {
            phase: Phase::Seeking,
            remaining: 1,
            target: 150,
            ..state
        },
        State {
            phase: Phase::Seeking,
            speed: Speed::Single,
            target: 154,
            ..state
        },
    ] {
        assert_eq!(drive.validate(invalid), Err(StateError::InvalidScalar));
        assert_eq!(drive.restore(invalid), Err(StateError::InvalidScalar));
        assert_eq!(drive.state(), state);
    }
}

#[test]
fn validate_before_commit_and_seek_over_a_pending_stream() {
    let mut drive = ready();
    for paused in [false, true] {
        assert!(drive.read(Speed::Double));
        assert_eq!(step(&mut drive, 11).event, None);
        if paused {
            drive.pause();
        }
        let stream = drive.state();
        assert!(drive.seek(150));
        let seek = drive.state();
        assert_eq!(seek.speed, Speed::Single);
        assert_eq!(drive.validate(stream), Ok(()));
        assert_eq!(drive.state(), seek);
        assert_eq!(edge(&mut drive), Event::Arrived(150));
        drive.restore(stream).unwrap();
        assert_eq!(drive.state(), stream);
        assert!(drive.seek(0));
        assert_eq!(edge(&mut drive), Event::Arrived(0));
    }
}

#[test]
fn zero_wait_spin_and_provisional_access_table() {
    // Dreamcast board placeholders, project choice (U-5261), on a 900 Hz
    // test grid. See crates/top-machine-dc/src/schedule.rs:240–246.
    let timing = Timing {
        spin_up: 900,
        seek: &[(0, 0), (1, 90)],
        period: 12,
        ..GRID
    };
    let mut drive = seated(timing, disc(5));
    assert!(drive.spin_up());
    assert_eq!(drive.next_event(), Some(900));
    assert_eq!(edge(&mut drive), Event::SpunUp);
    assert!(drive.seek(150));
    assert_eq!(drive.next_event(), Some(90));
    assert_eq!(edge(&mut drive), Event::Arrived(150));
    assert!(drive.seek(150));
    assert_eq!(drive.next_event(), Some(0));
    drive.restore(drive.state()).unwrap();
    assert_eq!(edge(&mut drive), Event::Arrived(150));

    let mut instant = seated(Timing { spin_up: 0, ..GRID }, disc(5));
    assert!(instant.spin_up());
    instant.restore(instant.state()).unwrap();
    assert_eq!(
        step(&mut instant, 42),
        Step {
            elapsed: 0,
            event: Some(Event::SpunUp)
        }
    );
}

#[test]
fn version_one_wire_order_and_pending_wait_validation() {
    let mut drive = ready();
    assert!(drive.seek(150));
    assert_eq!(step(&mut drive, 2).event, None);
    let mut bytes = Bytes::default();
    let state = drive.state();
    state.put(&mut bytes);
    assert_eq!(SCHEMA.tag, *b"ODRV");
    assert_eq!(SCHEMA.version, 1);
    assert_eq!(
        bytes.0,
        [
            0, 1, 0, 3, // closed, first disc, seeking
            0, 0, 0, 0, 0, 0, 0, 150, // origin and target
            0, 0, 0, 0, 0, 0, 0, 9, 0, // ticks and speed
        ]
    );
    for remaining in [0, 12] {
        assert_eq!(
            drive.restore(State { remaining, ..state }),
            Err(StateError::InvalidScalar)
        );
    }
    bytes.0[3] = 6;
    assert_eq!(
        State::default().get(&mut bytes.0.as_slice()),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(drive.state(), state);
}
