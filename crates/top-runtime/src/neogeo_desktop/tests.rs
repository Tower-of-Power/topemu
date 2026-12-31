// SPDX-License-Identifier: MPL-2.0
//! The desktop's Neo Geo with files. The firmware and the cartridges are a few
//! instructions written for these tests.
use super::*;
use crate::{RuntimeSession as _, store_worker::StoreWorker};
use sha2::{Digest as _, Sha256};
use std::path::Path;
use top_core::neogeo::{Board, BoardVariant, Cartridge, ControllerKind, Firmware, rtc};
use top_host_api::{
    AudioSink, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, PcmBatch, RunControl,
    RunOutcome, VideoOut,
    clock::{CivilTime, ClockChoice, HostInstant},
};
use top_session::{
    NeoGeoFirmwareClass, NeoGeoOpenRequest, ResolvedNeoGeoSettings, neogeo_open_saves,
    neogeo_persist::{BiosChangePolicy, CabinetBody, CabinetId, CardBody, CardId, Job, Loaded},
};

const CABINET: CabinetId = CabinetId([1; 16]);
const CARD: CardId = CardId([2; 16]);

pub(crate) fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

/// It selects the cartridge's vectors and jumps to `$000100`.
pub(crate) fn firmware() -> Firmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(
        &mut bios,
        0x100,
        &[0x13fc, 0, 0x003a, 0x0013, 0x4ef9, 0, 0x0100],
    );
    Firmware::new(
        Board::Mvs,
        bios.into(),
        Some(vec![0x76; 0x2_0000].into()),
        Some(vec![0; 0x2_0000].into()),
        vec![0; 0x1_0000].into(),
    )
    .unwrap()
}

/// It writes `value` to the first byte of the backup RAM and of the card, sets
/// the calendar to its first date and waits.
pub(crate) fn game(value: u8) -> Cartridge {
    let mut code = Vec::new();
    let mut store = |byte: u8, address: u32| {
        let [_, high, low @ ..] = address.to_be_bytes();
        // MOVE.B #byte,address.l
        code.extend([
            0x13fc,
            u16::from(byte),
            u16::from(high),
            u16::from_be_bytes(low),
        ]);
    };
    store(0, 0x3a_001d); // the backup RAM is open
    store(0, 0x3a_0005); // and so are both locks of the card
    store(0, 0x3a_0017);
    store(value, 0xd0_0000);
    code.extend([0x33fc, u16::from(value), 0x0080, 0x0000]); // MOVE.W, the card has no bytes
    let mut store = |byte: u8| {
        code.extend([0x13fc, u16::from(byte), 0x0038, 0x0051]);
    };
    for bit in 0..rtc::COMMAND_BITS {
        let data = rtc::CMD_TIME_SET >> bit & 1;
        store(data);
        store(data | rtc::RTC_CLK);
    }
    store(0);
    store(rtc::RTC_STB);
    store(0);
    // The watchdog, for ever.
    code.extend([0x13fc, 0, 0x0030, 0x0001, 0x60f6]);
    let mut program = vec![0; 0x10_0000];
    words(&mut program, 0x100, &code);
    Cartridge {
        p: program.into(),
        m1: vec![0x76; 0x1_0000].into(),
        ..Cartridge::default()
    }
}

fn load(dir: &Path) -> Loaded {
    let mut store = NeoGeoStore::open(dir).unwrap();
    store.load(Some(CABINET), Some(CARD)).unwrap()
}

fn boot(dir: &Path, cartridge: Cartridge) -> NeoGeoSession {
    let clock = ClockChoice::Host(HostInstant {
        utc: now_seconds(),
        offset_seconds: 0,
    });
    boot_at(dir, cartridge, clock)
}

/// A new cabinet that keeps nothing, for the tests of its clock.
pub(crate) fn cabinet(clock: ClockChoice) -> NeoGeoDesktop {
    let dir = tempfile::tempdir().unwrap();
    NeoGeoDesktop::new(boot_at(dir.path(), game(0), clock), None).unwrap()
}

fn boot_at(dir: &Path, cartridge: Cartridge, clock: ClockChoice) -> NeoGeoSession {
    let firmware = firmware();
    let start = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Mvs,
        bios_sha256: Sha256::digest(firmware.bios()).into(),
        cabinet_id: Some(CABINET),
        card_id: Some(CARD),
        loaded: &load(dir),
        clock,
        bios_policy: BiosChangePolicy::Keep,
        fit: BoardVariant::Mv1.fit(),
        dips: 0xff,
    })
    .unwrap();
    NeoGeoSession::boot_variant_with_controller_and_saves(
        BoardVariant::Mv1,
        ControllerKind::Standard,
        firmware,
        Some(cartridge),
        start,
        ResolvedNeoGeoSettings::new(Board::Mvs, NeoGeoFirmwareClass::Stock),
    )
    .unwrap()
}

pub(crate) fn open(dir: &Path, cartridge: Cartridge) -> NeoGeoDesktop {
    let store = NeoGeoStore::open(dir).unwrap();
    NeoGeoDesktop::new(boot(dir, cartridge), Some(store)).unwrap()
}

struct Nothing;

impl AudioSink for Nothing {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Nothing {
    fn stage(&mut self, _: Effect) {}
}

fn field(desktop: &mut NeoGeoDesktop) {
    let outcome = desktop.core().run_frame(
        RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Nothing,
            effects: &mut Nothing,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
}

fn text(effect: Option<Effect>) -> String {
    match effect.map(|effect| effect.kind) {
        Some(EffectKind::Message(message)) => message.text,
        _ => String::new(),
    }
}

/// The first bytes of the backup RAM and of the card on the disk.
fn saved(dir: &Path) -> (u8, u8) {
    let loaded = load(dir);
    let cabinet = CabinetBody::open(&loaded.cabinet.unwrap()).unwrap().0;
    let card = CardBody::open(&loaded.card.unwrap()).unwrap().0;
    (cabinet.backup[0], card.bytes[0])
}

#[test]
fn backup_ram_card_and_calendar_are_there_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let before = now_seconds();
    let mut first = open(dir.path(), game(0x5a));
    for _ in 0..3 {
        field(&mut first);
        first.poll_durable();
    }
    first.finish_console().unwrap();
    drop(first);
    assert_eq!(saved(dir.path()), (0x5a, 0x5a));
    let cabinet = CabinetBody::open(&load(dir.path()).cabinet.unwrap())
        .unwrap()
        .0;
    assert!((before..=now_seconds()).contains(&cabinet.anchor));
    let chip = rtc::Upd4990a::from_battery_bytes(&cabinet.rtc).unwrap();
    assert_eq!(chip.calendar(), rtc::Calendar::MIN);

    // The next session has them before its first field, with the guest's date
    // and not the host's.
    let next = open(dir.path(), game(0));
    assert_eq!(next.session().backup_ram().unwrap()[0], 0x5a);
    assert_eq!(next.session().export_card()[0], 0x5a);
    let kept = next.session().replay_identity().rtc_seed.unwrap();
    let host = rtc::Calendar::new(CivilTime::new(now_seconds()).unwrap());
    assert_ne!(kept.start_calendar.year, host.year);
}

#[test]
fn a_hold_writes_what_is_confirmed_and_the_game_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = open(dir.path(), game(0x33));
    field(&mut desktop);
    field(&mut desktop);
    desktop.commit_durable().unwrap();
    assert_eq!(saved(dir.path()), (0x33, 0x33));
    field(&mut desktop);
    desktop.finish_console().unwrap();
}

/// Passes of the core loop until `done`, as with a paused game.
fn passes(desktop: &mut NeoGeoDesktop, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "nothing was written");
        desktop.poll_durable();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_running_game_writes_without_a_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = open(dir.path(), game(0x66));
    field(&mut desktop);
    field(&mut desktop);
    passes(&mut desktop, || load(dir.path()).cabinet.is_some());
    assert_eq!(saved(dir.path()), (0x66, 0x66));
    // And again after the first write.
    let protect = HostEvent {
        at: None,
        kind: HostEventKind::NeoGeoCabinet(CabinetAct::CardProtect(true)),
    };
    desktop.core().push_event(protect).unwrap();
    field(&mut desktop);
    field(&mut desktop);
    passes(&mut desktop, || {
        CardBody::open(&load(dir.path()).card.unwrap())
            .unwrap()
            .0
            .write_protected
    });
}

/// A session whose worker does what `publish` says.
fn with_worker(
    dir: &Path,
    value: u8,
    publish: impl FnMut(&Job) -> (u64, Outcome) + Send + 'static,
) -> NeoGeoDesktop {
    let mut desktop = NeoGeoDesktop::new(boot(dir, game(value)), None).unwrap();
    desktop.worker = Some(StoreWorker::spawn("test", publish).unwrap());
    field(&mut desktop);
    field(&mut desktop);
    desktop
}

/// A store that fails `left` times first.
fn failing(dir: &Path, mut left: u32) -> impl FnMut(&Job) -> (u64, Outcome) + Send + 'static {
    let mut store = NeoGeoStore::open(dir).unwrap();
    move |job| {
        if left > 0 {
            left -= 1;
            return (job.id, Outcome::Failed { attempt: None });
        }
        (job.id, store.publish(job))
    }
}

#[test]
fn a_failed_write_is_offered_again() {
    // By the running game,
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = with_worker(dir.path(), 0x44, failing(dir.path(), 1));
    passes(&mut desktop, || load(dir.path()).cabinet.is_some());
    assert!(text(desktop.take_save_notice()).contains("could not be written"));
    assert_eq!(saved(dir.path()), (0x44, 0x44));
    // and by a close, which gives up in the end.
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = with_worker(dir.path(), 0x45, failing(dir.path(), 2));
    desktop.finish_console().unwrap();
    assert_eq!(saved(dir.path()), (0x45, 0x45));
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = with_worker(dir.path(), 0x46, failing(dir.path(), u32::MAX));
    assert!(desktop.finish_console().is_err());
}

#[test]
fn a_close_reports_a_worker_that_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = with_worker(dir.path(), 0x55, |_| panic!("the test ends this thread"));
    let end = Instant::now() + Duration::from_secs(30);
    while !desktop.stopped {
        assert!(Instant::now() < end);
        desktop.poll_durable();
    }
    assert!(text(desktop.take_save_notice()).contains("stopped"));
    desktop.poll_durable();
    assert!(desktop.take_save_notice().is_none(), "said once");
    assert!(desktop.commit_durable().is_err());
    assert!(desktop.finish_console().is_err());
}

#[test]
fn of_two_sessions_the_first_to_write_keeps_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = open(dir.path(), game(0x11));
    let mut second = open(dir.path(), game(0x22));
    for desktop in [&mut first, &mut second] {
        field(desktop);
        field(desktop);
        desktop.finish_console().unwrap();
    }
    assert!(!first.session().saves_detached());
    assert!(second.session().saves_detached());
    assert!(!text(second.take_save_notice()).is_empty());
    assert_eq!(saved(dir.path()), (0x11, 0x11));
}
