// SPDX-License-Identifier: MPL-2.0
//! The session with small programs and discs of our own.

use alloc::sync::Arc;

use top_core::{
    CdMedia, CdTrack, Frame, FrameSource, MediaFault,
    psx::{ConsoleRegion, MainBoard, button},
};
use top_host_api::{DeviceInput, DevicePath};

use super::*;
use crate::save_set::{DetachReason, SaveKey};

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const FIRMWARE_LEN: usize = 0x8_0000;
const RED: u32 = 0x00f8_0000;
const GREEN: u32 = 0x0000_f800;
const NTSC: ConsoleProfile = ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::NorthAmerica);
const PAL: ConsoleProfile = ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::Europe);
/// The display range of retail firmware on each kind of console.
const NTSC_LINES: u32 = 0x0704_0010;
const PAL_LINES: u32 = 0x0704_8c23;
const COLUMNS: u32 = 0x06c6_0260;

/// Stores these words at these addresses, then stays in a loop.
fn firmware(stores: &[(u32, u32)]) -> Box<[u8]> {
    // The RAM size of retail firmware first.
    let stores = [&[(0x1f80_1060, 0x0b88)], stores].concat();
    let mut code = Vec::new();
    for (address, value) in stores {
        for (register, word) in [(8, address), (9, value)] {
            // LUI register, high; ORI register, register, low.
            code.push(0x3c00_0000 | register << 16 | word >> 16);
            code.push(0x3400_0000 | register << 21 | register << 16 | word & 0xffff);
        }
        code.push(0xad09_0000); // SW T1, 0(T0)
    }
    code.extend([0x1000_ffff, 0]); // BEQ R0, R0, -1; NOP
    let mut image = vec![0; FIRMWARE_LEN];
    for (bytes, word) in image.chunks_exact_mut(4).zip(code) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    image.into()
}

/// Video memory line 0 red, line 1 green and line 2 black, shown in this
/// range and mode.
fn stripes(columns: u32, lines: u32, mode: u32) -> Box<[u8]> {
    const GP0: u32 = 0x1f80_1810;
    const GP1: u32 = 0x1f80_1814;
    firmware(&[
        (GP0, 0x0200_00f8),
        (GP0, 0x0000_0000),
        (GP0, 0x0001_0280),
        (GP0, 0x0200_f800),
        (GP0, 0x0001_0000),
        (GP0, 0x0001_0280),
        (GP1, columns),
        (GP1, lines),
        (GP1, 0x0800_0000 | mode),
        (GP1, 0x0300_0000),
    ])
}

fn with(profile: ConsoleProfile, firmware: Box<[u8]>, discs: DiscSet) -> PsxSession {
    PsxSession::boot(profile, firmware, discs, [None; 2], NonZeroU64::MIN).unwrap()
}

fn session(mode: u32) -> PsxSession {
    with(NTSC, stripes(COLUMNS, NTSC_LINES, mode), DiscSet::default())
}

struct Heard(u64, usize);

impl top_host_api::AudioSink for Heard {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// A picture as colours.
#[derive(Debug, Eq, PartialEq)]
struct Shown {
    width: usize,
    height: usize,
    words: Vec<u32>,
}

impl Shown {
    fn at(&self, x: usize, y: usize) -> u32 {
        self.words[y * self.width + x]
    }

    /// The first pixel of each of the first rows.
    fn left<const N: usize>(&self) -> [u32; N] {
        core::array::from_fn(|y| self.at(0, y))
    }
}

fn run(session: &mut PsxSession) -> (Shown, Heard) {
    let mut heard = Heard(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut heard,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAIN, &mut out);
    assert!(matches!(outcome, RunOutcome::FrameDone), "{outcome:?}");
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    assert_eq!(frame.pitch, frame.width * 4);
    assert_eq!(frame.aspect, ASPECT);
    let words = frame.pixels.chunks_exact(4);
    let shown = Shown {
        width: frame.width as usize,
        height: frame.height as usize,
        words: words
            .map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
            .collect(),
    };
    assert_eq!(shown.words.len(), shown.width * shown.height);
    (shown, heard)
}

/// The picture after the first field, in which the program sets the mode.
fn second(session: &mut PsxSession) -> Shown {
    run(session);
    run(session).0
}

fn event(session: &mut PsxSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn device(path: DevicePath, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}

fn pc(session: &PsxSession) -> u32 {
    session.system().machine().cpu().pc()
}

const START: u32 = 0xbfc0_0000;

#[test]
fn a_frame_is_a_field_with_its_sound() {
    let mut session = session(1);
    let mut next = 0;
    for index in 0..4 {
        let (shown, heard) = run(&mut session);
        assert_eq!(heard.0, next);
        // 48,000 frames in a second of 59.8 fields.
        assert!((800..=805).contains(&heard.1), "{}", heard.1);
        next += heard.1 as u64;
        assert!(session.digests().is_some());
        if index > 0 {
            assert_eq!((shown.width, shown.height), (320, 240));
            assert_eq!(shown.left(), [RED, GREEN, 0]);
            assert_eq!(shown.at(319, 0), RED);
            assert_eq!(shown.at(319, 239), 0);
        }
    }
    let info = session.av_info();
    assert_eq!((info.width, info.height), (320, 240));
    let fps = info.fps.numerator * 1_000 / info.fps.denominator.get();
    assert_eq!(fps, 59_826);
}

#[test]
fn every_dot_width_fills_the_same_window() {
    // The chip shows dots in groups of four, and 91 of them fit at 368 dots.
    let widths = [
        (0, 256, 256),
        (1, 320, 320),
        (0x40, 366, 364),
        (2, 512, 512),
        (3, 640, 640),
    ];
    for (mode, width, dots) in widths {
        let shown = second(&mut session(mode));
        assert_eq!((shown.width, shown.height), (width, 240));
        assert!((0..dots).all(|x| shown.at(x, 0) == RED), "{width}");
        assert!((dots..width).all(|x| shown.at(x, 0) == 0), "{width}");
    }
}

/// A red vertical stripe, 16 dots wide. Keep writing the initial display
/// mode long enough to reach the visible lines, then change it just once.
#[test]
fn a_mode_change_inside_a_field_gives_whole_cells_then_native_dots() {
    const GP0: u32 = 0x1f80_1810;
    const GP1: u32 = 0x1f80_1814;
    let mut stores = vec![
        (GP0, 0x0200_00f8),
        (GP0, 0),
        (GP0, 0x00f0_0010),
        (GP0, 0x0200_f800),
        (GP0, 16),
        (GP0, 0x00f0_0010),
        (GP1, COLUMNS),
        (GP1, NTSC_LINES),
        (GP1, 0x0300_0000),
    ];
    stores.extend(core::iter::repeat_n((GP1, 0x0800_0000), 512));
    stores.push((GP1, 0x0800_0001));
    let mut session = with(NTSC, firmware(&stores), DiscSet::default());

    let mixed = run(&mut session).0;
    let info = session.av_info();
    assert_eq!((info.width, info.max_width), (1_280, 1_280));
    assert_eq!((mixed.width, mixed.height), (1_280, 240));
    // Ten clocks per dot at the top, eight at the bottom. Each cell is two.
    for (row, cells) in [(0, 5), (239, 4)] {
        assert!((0..16 * cells).all(|x| mixed.at(x, row) == RED));
        assert_eq!(mixed.at(16 * cells, row), GREEN);
    }

    let native = run(&mut session).0;
    assert_eq!(native.width, 320);
    assert_eq!([15, 16].map(|x| native.at(x, 0)), [RED, GREEN]);
}

/// The program moves its picture 16 dots to the right and 3 lines down.
#[test]
fn a_moved_picture_moves() {
    let columns = COLUMNS + (16 * 8) + ((16 * 8) << 12);
    let lines = NTSC_LINES + 3;
    let shown = second(&mut with(
        NTSC,
        stripes(columns, lines, 1),
        DiscSet::default(),
    ));
    assert_eq!((shown.width, shown.height), (320, 240));
    assert_eq!(shown.left(), [0; 8]);
    assert_eq!([2, 3, 4, 5].map(|y| shown.at(16, y)), [0, RED, GREEN, 0]);
    assert_eq!([15, 16, 319].map(|x| shown.at(x, 3)), [0, RED, RED]);
}

#[test]
fn a_european_console_shows_more_lines() {
    let program = stripes(COLUMNS, PAL_LINES, 9);
    let mut session = with(PAL, program, DiscSet::default());
    // The first field has 263 lines and does not come to the end of the range,
    // so the rows of the second one go on from it.
    second(&mut session);
    let (shown, _) = run(&mut session);
    assert_eq!((shown.width, shown.height), (320, 288));
    let rows = [15, 16, 17, 18].map(|y| shown.at(0, y));
    assert_eq!(rows, [0, RED, GREEN, 0]);
    let fps = session.av_info().fps;
    assert_eq!(fps.numerator * 1_000 / fps.denominator.get(), 49_761);
}

#[test]
fn interlaced_fields_keep_their_own_rows_and_timing() {
    use top_host_api::Parity;

    let mut session = session(0x25);
    run(&mut session);
    let mut previous = *session.retained_picture().unwrap().field.unwrap();
    assert_eq!(previous.parity, Parity::Progressive);
    for (parity, first) in [
        (Parity::Odd, GREEN),
        (Parity::Even, RED),
        (Parity::Odd, GREEN),
    ] {
        let (shown, _) = run(&mut session);
        assert_eq!((shown.width, shown.height), (320, 240));
        assert_eq!(shown.left(), [first, 0, 0]);
        let info = *session.retained_picture().unwrap().field.unwrap();
        assert_eq!(info.parity, parity);
        assert_eq!(info.index, previous.index + 1);
        assert_eq!(info.start, previous.end);
        assert_eq!(info.end, session.cut());
        assert!(info.aligned && info.complete);
        assert!(session.digests().is_some());
        previous = info;
    }
    assert_eq!(session.av_info().max_height, 576);
}

#[test]
fn the_pads_and_the_button_are_declared_devices() {
    let mut session = session(1);
    let pads = [DevicePath::port(0), DevicePath::port(1)];
    assert_eq!(session.controls(pads[1]), Some(&PAD_CONTROLS));
    assert_eq!(
        session.controls(DevicePath::CONSOLE),
        Some(&CONSOLE_CONTROLS)
    );
    // The card slots declare nothing.
    assert_eq!(session.controls(DevicePath::port(2)), None);
    assert_eq!(
        event(&mut session, device(DevicePath::port(2), 0)),
        Err(EventError::Unsupported)
    );

    event(&mut session, device(pads[0], 1)).unwrap();
    event(&mut session, device(pads[1], 0x8 | 0x10)).unwrap();
    let machine = session.system().machine();
    assert_eq!(machine.buttons(0), Some(button::CROSS));
    assert_eq!(machine.buttons(1), Some(button::START | button::UP));
    let state = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, device(pads[1], 0)).unwrap();
    assert_eq!(session.device_state(pads[1]).unwrap().actions, 0);
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.device_state(pads[0]).unwrap().actions, 1);
    assert_eq!(session.device_state(pads[1]).unwrap().actions, 0x18);
    // A bit that is no button.
    assert!(event(&mut session, device(pads[0], 1 << 20)).is_err());
}

#[test]
fn the_console_starts_again_at_the_button_and_at_the_switch() {
    let mut session = session(1);
    let expected = second(&mut session);
    let looping = pc(&session);
    event(&mut session, device(DevicePath::CONSOLE, 1)).unwrap();
    assert_eq!(pc(&session), START);
    let held = session.device_state(DevicePath::CONSOLE).unwrap();
    assert_eq!(held.actions, 1);
    // It is still down, and the console runs.
    second(&mut session);
    event(&mut session, device(DevicePath::CONSOLE, 1)).unwrap();
    assert_ne!(pc(&session), START);
    assert_eq!(run(&mut session).0, expected);
    event(&mut session, device(DevicePath::CONSOLE, 0)).unwrap();
    assert_ne!(pc(&session), START);

    let cut = session.cut();
    event(&mut session, HostEventKind::Reset(ResetKind::Soft)).unwrap();
    assert_eq!((session.cut(), pc(&session)), (cut, START));
    second(&mut session);
    assert!((START..=looping + 4).contains(&pc(&session)));

    event(&mut session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
    assert_eq!((session.cut(), pc(&session)), (Time::psx(0), START));
    assert_eq!(session.retained_picture(), None);
    assert_eq!(second(&mut session), expected);
}

struct Blank(u8);

impl FrameSource for Blank {
    fn identity(&self) -> [u8; 32] {
        [self.0; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, _: u32, out: &mut Frame) -> Result<(), MediaFault> {
        *out = Frame::default();
        Ok(())
    }
}

fn disc(marker: u8) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    CdMedia::new(Box::new([track]), 190)
        .unwrap()
        .with_frame_source(Arc::new(Blank(marker)))
        .unwrap()
}

fn with_discs(markers: &[u8]) -> PsxSession {
    let discs = markers.iter().map(|&marker| disc(marker)).collect();
    let discs = DiscSet::new(discs).unwrap();
    with(NTSC, stripes(COLUMNS, NTSC_LINES, 1), discs)
}

#[test]
fn a_disc_changes_under_the_open_lid() {
    use HostEventKind::{DiscEjected, DiscIndex};
    let mut session = with_discs(&[1, 2]);
    let media = session.media().unwrap();
    assert_eq!((media.image_count(), media.image_index()), (2, 0));
    assert!(!media.ejected());
    assert_eq!(event(&mut session, DiscIndex(1)), Err(EventError::Refused));
    // The disc that is in the drive already.
    event(&mut session, DiscIndex(0)).unwrap();
    event(&mut session, DiscEjected(true)).unwrap();
    assert!(MediaControl::ejected(&session));
    assert_eq!(
        event(&mut session, DiscIndex(2)),
        Err(EventError::Unsupported)
    );
    event(&mut session, DiscIndex(1)).unwrap();
    let state = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, DiscEjected(false)).unwrap();
    assert_eq!(session.system().machine().lid(), (false, Some(1)));

    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.system().machine().lid(), (true, Some(1)));
    let media = session.media().unwrap();
    assert_eq!(media.image_index(), 1);
    media.set_ejected(false).unwrap();
    assert!(!media.ejected());

    // Another set of discs is another launch.
    let mut other = with_discs(&[1, 3]);
    assert_eq!(
        other.load_bytes(StateContext::File, &state),
        Err(StateError::Incompatible)
    );
}

#[test]
fn a_console_without_a_disc_has_a_lid() {
    let mut session = session(1);
    let media = session.media().unwrap();
    assert_eq!((media.image_count(), media.image_index()), (0, 0));
    assert_eq!(media.set_image_index(0), Err(ControlError::Invalid));
    media.set_ejected(true).unwrap();
    assert!(media.ejected());
}

#[test]
fn a_state_file_cannot_change_the_gpu_in_the_same_console_profile() {
    use top_core::psx::GpuGeneration;

    let boot = |gpu| {
        let profile = ConsoleProfile {
            gpu,
            ..ConsoleProfile::new(MainBoard::Pu8Early, ConsoleRegion::NorthAmerica)
        };
        with(profile, stripes(COLUMNS, NTSC_LINES, 1), DiscSet::default())
    };
    let mut early = boot(GpuGeneration::Early);
    let mut later = boot(GpuGeneration::Later);
    run(&mut early);
    let saved = early.save_bytes(StateContext::File).unwrap();
    let before = later.state_hash().unwrap();
    assert_eq!(
        later.load_bytes(StateContext::File, &saved),
        Err(StateError::Incompatible)
    );
    assert_eq!(later.state_hash().unwrap(), before);
    let mut resumed = boot(GpuGeneration::Early);
    resumed.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(resumed.state_hash().unwrap(), early.state_hash().unwrap());
    assert_eq!(run(&mut resumed).0, run(&mut early).0);
}

#[test]
fn a_loaded_state_goes_on_as_before() {
    let card = vec![0x5a; CARD_LEN];
    let cards = [None, card.first_chunk().map(|card| ([7; 32], card))];
    let boot = || {
        let program = stripes(COLUMNS, NTSC_LINES, 1);
        PsxSession::boot(NTSC, program, DiscSet::default(), cards, NonZeroU64::MIN).unwrap()
    };
    let mut session = boot();
    assert_eq!(session.card(0), None);
    assert_eq!(session.card(1), Some(&card[..]));
    second(&mut session);
    let state = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    let picture = run(&mut session).0;
    let digests = session.digests().unwrap();

    let mut other = boot();
    other.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(other.retained_picture(), None);
    assert_eq!(other.state_hash().unwrap(), hash);
    assert_eq!(run(&mut other).0, picture);
    assert_eq!(other.digests(), Some(digests));

    assert!(other.load_bytes(StateContext::File, &state[1..]).is_err());
    assert!(
        other
            .load_bytes(StateContext::File, &state[..state.len() / 2])
            .is_err()
    );
    assert_eq!(
        other.load_bytes(StateContext::Netplay, &state),
        Err(StateError::Unsupported)
    );
    assert_eq!(other.digests(), Some(digests));
}

#[test]
fn input_acts_at_the_cut_only() {
    let mut session = session(1);
    run(&mut session);
    let at = |edge| HostEvent {
        at: Some(Time::psx(edge)),
        kind: HostEventKind::DiscEjected(true),
    };
    let cut = session.cut().edge;
    assert_eq!(session.push_event(at(cut - 1)), Err(EventError::Past));
    assert_eq!(
        session.push_event(at(cut + 1)),
        Err(EventError::Unsupported)
    );
    assert!(!MediaControl::ejected(&session));
    session.push_event(at(cut)).unwrap();
    assert!(MediaControl::ejected(&session));
}

fn card(fill: u8) -> Box<[u8; CARD_LEN]> {
    vec![fill; CARD_LEN].into_boxed_slice().try_into().unwrap()
}

/// A console with a blank card in the first slot.
fn with_card(unit: UnitTag) -> PsxSession {
    let program = stripes(COLUMNS, NTSC_LINES, 1);
    let blank = card(0);
    let cards = [Some((unit, &*blank)), None];
    PsxSession::boot(NTSC, program, DiscSet::default(), cards, NonZeroU64::MIN).unwrap()
}

/// What a program does over many fields.
fn write(session: &mut PsxSession, slot: usize, unit: UnitTag, fill: u8) {
    session
        .system
        .psx_insert_card(slot, unit, &card(fill))
        .unwrap();
}

fn host_event(kind: HostEventKind) -> HostEvent {
    HostEvent { at: None, kind }
}

fn insert(slot: usize, unit: UnitTag, image: ImageDigest) -> HostEvent {
    host_event(HostEventKind::Insert {
        path: card_id(slot).at,
        device: MEMORY_CARD,
        medium: unit,
        image,
        protected: false,
        away: 0,
    })
}

fn take(slot: usize) -> HostEvent {
    host_event(HostEventKind::Attach {
        path: card_id(slot).at,
        device: 0,
    })
}

const A: UnitTag = [0xa; 32];
const B: UnitTag = [0xb; 32];

#[test]
fn card_browser_tracks_the_inserted_card_without_writing_it() {
    let mut session = with_card(A);
    let probe = session.probe().unwrap().psx_ext().unwrap();
    assert!(probe.psx_card_directory(1).is_none());
    assert!(probe.psx_card_directory(usize::MAX).is_none());
    let blank = probe.psx_card_directory(0).unwrap();
    assert!(!blank.formatted);
    assert_eq!(blank.free_blocks, 0);
    assert!(blank.files.is_empty());

    // A one-block save with a two-frame icon, plus a truncated second file.
    let mut bytes = card(0);
    bytes[..2].copy_from_slice(b"MC");
    bytes[127] = b'M' ^ b'C';
    for block in 1..=15 {
        let frame = &mut bytes[block * 128..][..128];
        frame[0] = 0xa0;
        frame[8..10].fill(0xff);
        if block <= 2 {
            frame[0] = 0x51;
            frame[5] = 0x20;
            frame[10] = if block == 1 { b'A' } else { b'B' };
            if block == 2 {
                frame[8..10].copy_from_slice(&15_u16.to_le_bytes());
            }
        }
        frame[127] = frame[..127].iter().fold(0, |sum, byte| sum ^ byte);
    }
    let data = &mut bytes[8192..16384];
    data[..6].copy_from_slice(b"SC\x12\x01\x82\x60");
    data[98..100].copy_from_slice(&0x801f_u16.to_le_bytes());
    data[256] = 1;
    data[8191] = 0xa5;
    let image = session.saves().shelve(bytes.to_vec().into());
    session.push_event(insert(1, B, image)).unwrap();
    let before = session.save_bytes(StateContext::File).unwrap();
    let directory = session.psx_ext().unwrap().psx_card_directory(1).unwrap();
    assert!(directory.formatted);
    assert_eq!(directory.free_blocks, 13);
    assert_eq!(directory.files.len(), 2);
    let file = &directory.files[0];
    assert_eq!((file.first_block, file.blocks), (1, 1));
    assert_eq!(file.name, b"A");
    assert_eq!(file.title, b"\x82\x60");
    assert_eq!(file.icons.len(), 2);
    assert_eq!(file.icons[0][0], 0);
    assert_eq!(file.icons[1][0], 0x801f);
    let exported = file.export().unwrap();
    assert_eq!(exported, bytes[8192..16384]);
    assert_eq!(directory.files[1].name, b"B");
    assert!(directory.files[1].export().is_none());
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), before);
    assert_eq!(session.saves().waiting().count(), 0);
    session.push_event(take(1)).unwrap();
    assert!(session.psx_ext().unwrap().psx_card_directory(1).is_none());
    assert_eq!(exported[8191], 0xa5);
}

#[test]
fn a_card_goes_to_its_file_until_a_state_brings_other_bytes() {
    let mut session = with_card(A);
    let first = card_id(0);
    run(&mut session);
    assert_eq!(session.saves().waiting().count(), 0, "nothing was written");
    let old = session.save_bytes(StateContext::File).unwrap();

    write(&mut session, 0, A, 1);
    assert_eq!(session.saves().waiting().count(), 0, "not at a field's end");
    run(&mut session);
    let offer = session.saves().offer(first).unwrap();
    assert!(offer.image.iter().all(|&byte| byte == 1));
    session
        .saves()
        .acknowledge(first, offer.write, crate::WriteAck::Complete);

    // A state of the same contents changes nothing; an older one does.
    let same = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &same).unwrap();
    assert_eq!(session.saves().detached(first), None);
    session
        .load_bytes(StateContext::SameInstance, &old)
        .unwrap();
    assert_eq!(session.saves().detached(first), None);
    session.load_bytes(StateContext::File, &old).unwrap();
    assert_eq!(session.saves().detached(first), Some(DetachReason::Loaded));
    run(&mut session);
    assert_eq!(session.saves().offer(first), None);
}

#[test]
fn a_card_comes_out_and_goes_into_the_other_slot() {
    let mut session = with_card(A);
    run(&mut session);
    write(&mut session, 0, A, 1);
    session.push_event(take(0)).unwrap();
    session.push_event(take(0)).unwrap();
    assert_eq!(session.card(0), None);
    run(&mut session);
    assert!(session.saves().waiting().all(|waiting| waiting.out));
    // The bytes at the cut are the last ones.
    let last = card(1);
    let key = SaveKey::Unit(A);
    assert_eq!(session.saves().image(key), Some(&last[..]));
    let image = session.saves().shelve(last.to_vec().into());
    session.push_event(insert(1, A, image)).unwrap();
    assert_eq!(session.card(1), Some(&last[..]));
    run(&mut session);
    let offer = session.saves().offer(card_id(1)).unwrap();
    assert_eq!((offer.key, &offer.image[..]), (key, &last[..]));

    // It goes out with the power on and stays out with the power off.
    session.push_event(take(1)).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!((session.card(0), session.card(1)), (None, None));
}

#[test]
fn an_event_that_cannot_happen_changes_nothing() {
    let mut session = with_card(A);
    run(&mut session);
    let image = session.saves().shelve(card(2).to_vec().into());
    let short = session.saves().shelve([1, 2, 3].into());
    let hash = session.state_hash().unwrap();
    let with = |change: fn(&mut HostEventKind)| {
        let mut event = insert(1, B, image);
        change(&mut event.kind);
        event
    };
    for (event, error) in [
        (insert(1, B, [0; 32]), EventError::Refused),
        (insert(1, B, short), EventError::Refused),
        (insert(0, B, image), EventError::Refused),
        // The card is in the other slot.
        (insert(1, A, image), EventError::Refused),
        (
            with(|kind| {
                if let HostEventKind::Insert { path, .. } = kind {
                    *path = DevicePath::port(0);
                }
            }),
            EventError::Unsupported,
        ),
        (
            with(|kind| {
                if let HostEventKind::Insert { protected, .. } = kind {
                    *protected = true;
                }
            }),
            EventError::Unsupported,
        ),
        (
            host_event(HostEventKind::Attach {
                path: card_id(1).at,
                device: MEMORY_CARD,
            }),
            EventError::Unsupported,
        ),
    ] {
        assert_eq!(session.push_event(event.clone()), Err(error), "{event:?}");
    }
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.saves().unit(card_id(1)), None);
    session.push_event(insert(1, B, image)).unwrap();
}

/// ADR-0070 T3, and its acceptance test 3.
#[test]
fn a_state_with_another_card_is_refused_before_anything_changes() {
    let mut session = with_card(A);
    run(&mut session);
    let with_a = session.save_bytes(StateContext::File).unwrap();
    session.push_event(take(0)).unwrap();
    run(&mut session);
    let empty = session.save_bytes(StateContext::File).unwrap();
    let image = session.saves().shelve(card(2).to_vec().into());
    let refused = |session: &mut PsxSession, state: &[u8], unit| {
        let hash = session.state_hash().unwrap();
        let waiting: Vec<_> = session.saves().waiting().collect();
        let error = StateError::OtherUnit {
            at: card_id(0).at,
            unit,
        };
        for context in [StateContext::File, StateContext::SameInstance] {
            assert_eq!(session.load_bytes(context, state), Err(error));
        }
        assert_eq!(session.state_hash().unwrap(), hash);
        assert!(session.saves().waiting().eq(waiting));
    };
    refused(&mut session, &with_a, Some(A));
    session.push_event(insert(0, B, image)).unwrap();
    refused(&mut session, &with_a, Some(A));
    refused(&mut session, &empty, None);
    assert_eq!(session.card(0), Some(&card(2)[..]));
    assert_eq!(session.saves().detached(card_id(0)), None);

    session.push_event(take(0)).unwrap();
    session.load_bytes(StateContext::File, &empty).unwrap();
    let blank = session.saves().shelve(card(0).to_vec().into());
    session.push_event(insert(0, A, blank)).unwrap();
    session.load_bytes(StateContext::File, &with_a).unwrap();
    assert_eq!(session.saves().detached(card_id(0)), None);
}
