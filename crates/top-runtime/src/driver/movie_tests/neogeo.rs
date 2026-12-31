// SPDX-License-Identifier: MPL-2.0
//! Movies of the Neo Geo AES and MVS on the common container (ADR-0042 §2.13).
//! The scenarios of the removed `NeoGeoMovie` tests are here: three fields with
//! a switch and a card change between them, a start with another date, and a
//! change of the clock. Firmware and cartridges are a few instructions written
//! for these tests.
use top_content::neogeo::{NeoFile, PreparedImage, Region};
use top_core::neogeo::{CartRamProfile, Cartridge, Upd4990a};
use top_host_api::{
    DevicePath,
    clock::{BOOT_START, CivilTime, ClockAct, ClockChoice},
    neogeo::{CARD_BYTES, CabinetAct, CabinetSwitch},
};
use top_session::{
    NeoGeoBoard, NeoGeoBoardVariant, NeoGeoControllerKind, NeoGeoFirmware, NeoGeoFirmwareClass,
    NeoGeoPowerOn, NeoGeoRtcSeed, NeoGeoSession, NeoGeoWiring, ResolvedNeoGeoSettings,
};
use top_workbench::SeatManifest;

use super::*;
use crate::{
    NeoGeoCabinetAction,
    launch::neogeo::{
        BOARD, NeoGeoMedia, ReplayLaunchError, TvStandard, from_manifest, from_movie,
    },
    movie::{SEAT, Verification},
    neogeo_desktop::{
        NeoGeoDesktop,
        tests::{firmware, game, open, words},
    },
};

const DATE: CivilTime = CivilTime::new(806_068_800).unwrap();
const OTHER_DATE: CivilTime = CivilTime::new(915_246_245).unwrap();

/// It reads the controls, the switches, the coin slots and the card for ever,
/// and keeps in work RAM a sum that depends on when each of them changed.
fn reader_game() -> Cartridge {
    let mut code = vec![0x7000, 0x7200]; // MOVEQ #0,D0; MOVEQ #0,D1
    let ports = [
        0x30_0000, // the first player
        0x30_0001, // the DIP switches
        0x32_0001, // coins, service and the calendar
        0x34_0000, // the second player
        0x38_0000, // start, select and the state of the card slot
        0x80_0001, // the first byte of the card
    ];
    let start = code.len();
    for port in ports {
        let [_, high, low @ ..] = u32::to_be_bytes(port);
        // D1 = 3 * D1 + port. A sum that only rotates comes back to the same
        // value after 16 passes, so some presses would leave no trace.
        // MOVE.B port,D0; MOVE.L D1,D2; ADD.L D1,D1; ADD.L D2,D1; ADD.L D0,D1
        code.extend([0x1039, high.into(), u16::from_be_bytes(low)]);
        code.extend([0x2401, 0xd281, 0xd282, 0xd280]);
    }
    code.extend([0x23c1, 0x0010, 0x0000]); // MOVE.L D1,$100000
    code.extend([0x13fc, 0, 0x0030, 0x0001]); // the watchdog
    let back = u16::try_from(2 * (code.len() + 1 - start)).unwrap();
    code.extend([0x6000, back.wrapping_neg()]); // BRA.W
    let mut program = vec![0; 0x10_0000];
    words(&mut program, 0x100, &code);
    Cartridge {
        p: program.into(),
        m1: vec![0x76; 0x1_0000].into(),
        ..Cartridge::default()
    }
}

fn media(cartridge: Cartridge) -> NeoGeoMedia {
    NeoGeoMedia {
        firmware: firmware(),
        cartridges: vec![Some(cartridge)],
    }
}

/// An MVS of one slot with a card in its slot and something in its backup RAM.
fn start(date: CivilTime) -> (NeoGeoPowerOn, NeoGeoRtcSeed) {
    let seed = NeoGeoRtcSeed::new(ClockChoice::Fixed(date));
    let mut start = NeoGeoPowerOn::default();
    start.cabinet.fit = NeoGeoBoardVariant::Mv1.fit();
    start.cabinet.rtc = seed.rtc;
    let mut backup = vec![0; 0x1_0000];
    backup[0x320] = 0x5a;
    start.cabinet.backup = Some(backup.into());
    start.card.inserted = true;
    start.card.image = Some(vec![0x11; CARD_BYTES].into());
    (start, seed)
}

const fn mvs(variant: NeoGeoBoardVariant) -> NeoGeoWiring {
    NeoGeoWiring {
        board: NeoGeoBoard::Mvs,
        variant: Some(variant),
        tv: TvStandard::Ntsc,
        controller: NeoGeoControllerKind::Standard,
    }
}

fn boot(
    wiring: NeoGeoWiring,
    media: NeoGeoMedia,
    start: &NeoGeoPowerOn,
    seed: Option<NeoGeoRtcSeed>,
) -> NeoGeoDesktop {
    let class = NeoGeoFirmwareClass::Stock;
    let settings = ResolvedNeoGeoSettings::new(wiring.board, class);
    let NeoGeoMedia {
        firmware,
        cartridges,
    } = media;
    let session =
        NeoGeoSession::boot_wired(wiring, firmware, cartridges, start, seed, settings).unwrap();
    NeoGeoDesktop::new(session, None).unwrap()
}

/// A cabinet of two slots. The second cartridge has battery RAM.
fn two_slots(media: NeoGeoMedia) -> NeoGeoDesktop {
    let (mut start, seed) = start(DATE);
    start.cabinet.fit = NeoGeoBoardVariant::Mv2F.fit();
    start.cart_rams = vec![top_core::neogeo::CartRamBoot::default(); 2];
    start.cart_rams[1].image = Some(vec![0x77; 0x2000].into());
    boot(mvs(NeoGeoBoardVariant::Mv2F), media, &start, Some(seed))
}

/// The second game of [`two_slots`].
fn game_with_ram() -> Cartridge {
    Cartridge {
        cart_ram: CartRamProfile::Ram8K,
        ..game(3)
    }
}

fn home_media(cartridge: Cartridge) -> NeoGeoMedia {
    let board = firmware();
    let (bios, l0) = (board.bios().into(), board.l0().into());
    NeoGeoMedia {
        firmware: NeoGeoFirmware::new(NeoGeoBoard::Aes, bios, None, None, l0).unwrap(),
        cartridges: vec![Some(cartridge)],
    }
}

fn home(media: NeoGeoMedia) -> NeoGeoDesktop {
    let wiring = NeoGeoWiring {
        board: NeoGeoBoard::Aes,
        variant: Some(NeoGeoBoardVariant::Aes),
        ..mvs(NeoGeoBoardVariant::Aes)
    };
    boot(wiring, media, &NeoGeoPowerOn::default(), None)
}

/// No file has an empty region, so a cartridge for one gets the rest of them.
fn complete(cartridge: Cartridge) -> Cartridge {
    Cartridge {
        s: vec![0; 0x2_0000].into(),
        va: vec![0; 0x1_0000].into(),
        c: vec![0; 0x10_0000].into(),
        ..cartridge
    }
}

fn neo_file(cartridge: &Cartridge) -> Vec<u8> {
    let file = NeoFile {
        ngh: 0xfff0, // no game has it
        year: 0,
        genre: 0,
        screenshot: 0,
        name: "Test".into(),
        manufacturer: String::new(),
        p: cartridge.p.to_vec(),
        s: cartridge.s.to_vec(),
        m1: cartridge.m1.to_vec(),
        va: cartridge.va.to_vec(),
        vb: None,
        c: cartridge.c.to_vec(),
    };
    file.encode().unwrap()
}

/// Unlike a `.neo` file, this one says that the cartridge has battery RAM.
fn prepared_file(cartridge: &Cartridge) -> Vec<u8> {
    let ram = u32::try_from(cartridge.cart_ram.ram_bytes()).unwrap();
    let mut image = PreparedImage::new("synthetic-movie-v1", ram).unwrap();
    for (region, bytes) in [
        (Region::P, &cartridge.p),
        (Region::S, &cartridge.s),
        (Region::M1, &cartridge.m1),
        (Region::VA, &cartridge.va),
        (Region::C, &cartridge.c),
    ] {
        image.set_region(region, bytes.to_vec()).unwrap();
    }
    image.encode()
}

/// An AES, an MVS and a cabinet of two slots, each with the files of its
/// cartridges from slot 1 on.
pub(super) fn machines_with_files() -> Vec<(NeoGeoDesktop, Vec<Vec<u8>>)> {
    let [reader, second] = [reader_game(), game_with_ram()].map(complete);
    let two = NeoGeoMedia {
        firmware: firmware(),
        cartridges: vec![Some(reader.clone()), Some(second.clone())],
    };
    let (start, seed) = start(DATE);
    let one = mvs(NeoGeoBoardVariant::Mv1);
    let one = boot(one, media(reader.clone()), &start, Some(seed));
    let files = vec![neo_file(&reader), prepared_file(&second)];
    vec![
        (home(home_media(reader.clone())), vec![neo_file(&reader)]),
        (one, vec![prepared_file(&reader)]),
        (two_slots(two), files),
    ]
}

/// The images of [`firmware`] as files hold them: the words of the BIOS low
/// byte first, and an L0 of twice the size that the board reads.
pub(super) fn firmware_files() -> [Vec<u8>; 4] {
    let board = firmware();
    let mut bios = board.bios().to_vec();
    for word in bios.as_chunks_mut::<2>().0 {
        word.swap(0, 1);
    }
    let mut l0 = board.l0().to_vec();
    l0.resize(2 * l0.len(), 0xff);
    let [sm1, sfix] = [board.sm1(), board.sfix()].map(|image| image.unwrap().to_vec());
    [bios, sm1, sfix, l0]
}

fn cabinet_at(date: CivilTime) -> NeoGeoDesktop {
    let (start, seed) = start(date);
    let wiring = mvs(NeoGeoBoardVariant::Mv1);
    boot(wiring, media(reader_game()), &start, Some(seed))
}

fn cabinet() -> NeoGeoDesktop {
    cabinet_at(DATE)
}

fn send(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
}

fn press(rig: &mut Rig<'_>, action: NeoGeoCabinetAction) {
    rig.driver.command(Command::NeoGeoCabinet(action)).unwrap();
}

fn hold(rig: &mut Rig<'_>, port: u32, buttons: u16) {
    send(rig, HostEventKind::Pad { port, buttons });
}

fn card_in(byte: u8) -> HostEventKind {
    HostEventKind::NeoGeoCabinet(CabinetAct::CardIn {
        image: Box::new([byte; CARD_BYTES]),
        write_protected: false,
    })
}

fn stored(rig: &mut Rig<'_>) -> (BenchMovie, u64) {
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    (BenchMovie::decode(&movie.encode().unwrap()).unwrap(), end)
}

/// Play `movie` on the machine that its own manifest describes.
fn replay(movie: &BenchMovie, media: NeoGeoMedia) -> (MovieEvent, u64) {
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(movie, media).unwrap(), None);
    player.play(movie).unwrap();
    let event = player.paused_by();
    (event, player.driver.session.state_hash().unwrap())
}

/// `movie` of [`reader_game`] passes a verification and ends on the state `end`.
/// `meanwhile` runs once it has started.
fn verify(movie: BenchMovie, end: u64, meanwhile: impl FnOnce(&mut Rig<'_>)) {
    let clock = VirtualClock::default();
    let built = from_movie(&movie, media(reader_game())).unwrap();
    let mut player = rig(&clock, built, None);
    let verify = MovieCommand::Verify {
        movie: Box::new(movie),
    };
    player.movie(verify).unwrap();
    meanwhile(&mut player);
    assert_eq!(player.paused_by(), REPRODUCED);
    let status = player.driver.movie.status().unwrap();
    assert_eq!(status.verification, Some(Verification::Verified));
    assert_eq!(player.driver.session.state_hash().unwrap(), end);
}

/// The movie without the record at `left_out`.
fn without(movie: &BenchMovie, left_out: usize) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    let first = movie.anchors[0].seats.clone();
    recorder.anchor(first, None).unwrap();
    for turn in 0..movie.end {
        for (index, record) in movie.log.records().iter().enumerate() {
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
                && index != left_out
            {
                recorder.input(*seat, Time::md(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

/// Every control of the cabinet, each some fields after the last one.
fn everything(rig: &mut Rig<'_>) {
    rig.run(2);
    hold(rig, 0, 1 << Button::Left as u8);
    rig.run(3);
    press(rig, NeoGeoCabinetAction::Coin1);
    rig.run(3);
    press(rig, NeoGeoCabinetAction::Coin2);
    rig.run(3);
    press(rig, NeoGeoCabinetAction::Service);
    rig.run(3);
    press(rig, NeoGeoCabinetAction::SetLiveDip { bit: 6, on: true });
    rig.run(3);
    press(rig, NeoGeoCabinetAction::SetCardWriteProtect(true));
    rig.run(3);
    press(rig, NeoGeoCabinetAction::EjectCard);
    rig.run(3);
    send(rig, card_in(0x22));
    rig.run(3);
}

#[test]
fn a_cabinet_records_from_power_on_and_replays_with_every_control() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.record();
    everything(&mut rig);
    let (movie, end) = stored(&mut rig);
    assert!(matches!(movie.start, MovieStart::PowerOn { .. }));
    assert_eq!((movie.end, movie.log.records().len()), (26, 8));
    assert_eq!(replay(&movie, media(reader_game())), (REPRODUCED, end));

    // The game sees each of them, so a movie without it ends elsewhere.
    for record in 0..movie.log.records().len() {
        let (event, _) = replay(&without(&movie, record), media(reader_game()));
        assert!(
            matches!(event, MovieEvent::Diverged(_)),
            "record {record}: {event:?}"
        );
    }
}

#[test]
fn a_recording_from_a_savestate_replays() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.run(3);
    // The button is held in the state and nobody presses it again.
    hold(&mut rig, 0, 1 << Button::Left as u8);
    rig.run(1);
    let state = rig.driver.session.save_user("test").unwrap();
    hold(&mut rig, 0, 0);
    rig.run(5);
    rig.driver.command(Command::Load(state)).unwrap();
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    rig.run(2);
    press(&mut rig, NeoGeoCabinetAction::Coin1);
    rig.run(4);
    let (movie, end) = stored(&mut rig);
    assert!(matches!(movie.start, MovieStart::Cut(_)));
    assert_eq!(movie.log.records().len(), 1);
    assert_eq!(replay(&movie, media(reader_game())), (REPRODUCED, end));
}

/// The old test of the private recording: three fields after one that is not in
/// the movie.
#[test]
fn three_fields_with_a_switch_and_the_card_replay_and_another_date_is_refused() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.run(1);
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    for field in 0..3 {
        hold(&mut rig, 0, 1 << (4 + field));
        if field == 1 {
            press(
                &mut rig,
                NeoGeoCabinetAction::SetLiveDip { bit: 6, on: true },
            );
            press(&mut rig, NeoGeoCabinetAction::SetCardWriteProtect(true));
        }
        rig.run(1);
    }
    let (movie, end) = stored(&mut rig);
    assert_eq!(movie.log.records().len(), 5);
    assert_eq!(replay(&movie, media(reader_game())), (REPRODUCED, end));

    let mut wrong = self::rig(&clock, cabinet_at(OTHER_DATE), None);
    let before = wrong.driver.session.state_hash().unwrap();
    assert!(matches!(
        refusal(wrong.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(_))
    ));
    assert_eq!(wrong.driver.session.state_hash().unwrap(), before);
}

#[test]
fn a_change_of_the_clock_is_in_the_movie() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.record();
    rig.run(1);
    for act in [ClockAct::Set(OTHER_DATE), ClockAct::Advance(90)] {
        let path = DevicePath::CONSOLE;
        send(&mut rig, HostEventKind::Clock { path, act });
    }
    rig.run(2);
    let (movie, end) = stored(&mut rig);
    assert_eq!(movie.log.records().len(), 2);
    assert_eq!(replay(&movie, media(reader_game())), (REPRODUCED, end));
    verify(movie, end, |_| ());
}

/// Two switches at once, two a field apart, and one that is still closed: its
/// second press is refused, so the movie does not have it.
#[test]
fn presses_that_overlap_are_in_the_movie() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.record();
    rig.run(1);
    press(&mut rig, NeoGeoCabinetAction::Coin1);
    press(&mut rig, NeoGeoCabinetAction::Coin2);
    press(&mut rig, NeoGeoCabinetAction::NextGame);
    rig.run(1);
    press(&mut rig, NeoGeoCabinetAction::PrevGame);
    let again = Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin1);
    assert!(rig.driver.command(again).is_err());
    rig.run(4);
    let (movie, end) = stored(&mut rig);
    assert_eq!(movie.log.records().len(), 4);
    assert_eq!(replay(&movie, media(reader_game())), (REPRODUCED, end));
    for record in 0..4 {
        let (event, _) = replay(&without(&movie, record), media(reader_game()));
        assert!(
            matches!(event, MovieEvent::Diverged(_)),
            "record {record}: {event:?}"
        );
    }
    verify(movie, end, |_| ());
}

#[test]
fn a_movie_of_a_cabinet_is_verified() {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, cabinet(), None);
    recorder.record();
    everything(&mut recorder);
    let (movie, end) = stored(&mut recorder);

    verify(movie, end, |player| {
        // The hands of the player do not reach the machine.
        let coin = Command::NeoGeoCabinet(NeoGeoCabinetAction::Coin1);
        assert!(player.driver.command(coin).is_err());
    });
}

#[test]
fn a_playback_keeps_its_hands_off_the_store_of_the_player() {
    let dir = tempfile::tempdir().unwrap();
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, open(dir.path(), game(0x66)), None);
    rig.record();
    rig.run(2);
    // A card of the store is in the movie with its bytes.
    press(
        &mut rig,
        NeoGeoCabinetAction::InsertCard {
            id: [7; 16],
            sealed: None,
            expected_head: 0,
            write_protected: true,
        },
    );
    rig.run(2);
    let active = rig.driver.session.neogeo_status().unwrap().active_card_id;
    assert_eq!(active, Some([7; 16]));
    let (movie, end) = stored(&mut rig);
    assert!(movie.log.records().iter().any(|record| matches!(
        record,
        Record::Input {
            seat: SEAT,
            event: HostEvent {
                kind: HostEventKind::NeoGeoCabinet(CabinetAct::CardIn {
                    write_protected: true,
                    ..
                }),
                ..
            },
            ..
        }
    )));
    assert_eq!(refusal(rig.play(&movie)), MovieRefusal::Saves);
    assert_eq!(replay(&movie, media(game(0x66))), (REPRODUCED, end));
}

#[test]
fn a_cabinet_of_several_slots_replays_with_the_change_of_the_game() {
    let media = NeoGeoMedia {
        firmware: firmware(),
        cartridges: vec![Some(reader_game()), Some(game_with_ram())],
    };
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, two_slots(media.clone()), None);
    rig.record();
    rig.run(2);
    let next = CabinetAct::Press(CabinetSwitch::NextGame);
    send(&mut rig, HostEventKind::NeoGeoCabinet(next));
    rig.run(4);
    let (movie, end) = stored(&mut rig);
    let console = &seat(&movie).consoles[0];
    let durable: Vec<_> = console.durable.iter().map(|row| &*row.role).collect();
    assert_eq!(durable, ["backup", "card", "slot2.ram"]);
    assert_eq!(replay(&movie, media), (REPRODUCED, end));
}

#[test]
fn a_console_replays_and_has_no_cabinet_in_its_row() {
    let media = home_media(reader_game());
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, home(media.clone()), None);
    rig.record();
    rig.run(2);
    hold(&mut rig, 1, 1 << Button::Right as u8);
    send(&mut rig, card_in(0x33));
    rig.run(3);
    let (movie, end) = stored(&mut rig);
    let console = &seat(&movie).consoles[0];
    let firmware: Vec<_> = console.firmware.iter().map(|row| &*row.role).collect();
    assert_eq!(firmware, ["bios", "l0"]);
    let cabinet = |key: &str| matches!(key, "cabinet" | "neogeo.rtc" | BOOT_START);
    assert!(!console.boot.iter().any(|(key, _)| cabinet(key)));
    assert_eq!(replay(&movie, media.clone()), (REPRODUCED, end));

    // The firmware of a cabinet does not even fit this board.
    let other = NeoGeoMedia {
        firmware: self::firmware(),
        ..media
    };
    assert_eq!(
        launch_mismatch(seat(&movie), other),
        Mismatch::Firmware("sm1".into())
    );
}

pub(super) fn seat(movie: &BenchMovie) -> &SeatManifest {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recording is bound")
    };
    &seats[0]
}

fn launch_mismatch(row: &SeatManifest, media: NeoGeoMedia) -> Mismatch {
    match from_manifest(row, media).map(drop) {
        Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
        other => panic!("no mismatch: {other:?}"),
    }
}

#[test]
fn a_launch_names_what_is_not_the_movies() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, cabinet(), None);
    rig.record();
    rig.run(1);
    let movie = rig.stop();
    let row = seat(&movie);

    let board = firmware();
    let mut bios = board.bios().to_vec();
    bios[0x1_0000] ^= 1;
    let other = NeoGeoFirmware::new(
        NeoGeoBoard::Mvs,
        bios.into(),
        board.sm1().map(Into::into),
        board.sfix().map(Into::into),
        board.l0().into(),
    );
    let other = NeoGeoMedia {
        firmware: other.unwrap(),
        ..media(reader_game())
    };
    assert_eq!(
        launch_mismatch(row, other),
        Mismatch::Firmware("bios".into())
    );
    assert_eq!(
        launch_mismatch(row, media(game(1))),
        Mismatch::Medium("slot1.p".into())
    );

    let changed = |key: &str, value: Option<Vec<u8>>| {
        let mut row = row.clone();
        let boot = &mut row.consoles[0].boot;
        let at = boot.iter().position(|(name, _)| name == key).unwrap();
        match value {
            Some(value) => boot[at].1 = value,
            None => drop(boot.remove(at)),
        }
        row
    };
    for (key, value) in [
        (BOARD, Some(vec![2])),
        ("variant", Some(b"mv-0".to_vec())),
        ("tv", None),
        ("panel", Some(vec![2])),
        ("card", Some(vec![1])),
        ("cabinet", None),
        ("neogeo.rtc", Some(vec![0; 3])),
    ] {
        let result = from_manifest(&changed(key, value), media(reader_game()));
        assert!(
            matches!(result.map(drop), Err(ReplayLaunchError::Unsupported)),
            "{key}"
        );
    }
    assert_eq!(
        launch_mismatch(&changed(BOOT_START, Some(vec![9])), media(reader_game())),
        Mismatch::Boot(BOOT_START.into())
    );

    // The date of the chip is not in the digest of the seat (ADR-0069 M2).
    let chip = Upd4990a::inert().to_battery_bytes(0);
    let other_date = changed("neogeo.rtc", Some(chip.into()));
    assert_eq!(seat_identity(&other_date), seat_identity(row));
}

#[test]
fn an_empty_vb_is_not_an_absent_one() {
    // Without a `vb`, the ADPCM-B bus reads `va`. With an empty one it reads 0.
    let absent = media(reader_game());
    let empty = media(Cartridge {
        vb: Some(Box::default()),
        ..reader_game()
    });
    let recorded = |media: &NeoGeoMedia| {
        let (start, seed) = start(DATE);
        let wiring = mvs(NeoGeoBoardVariant::Mv1);
        let clock = VirtualClock::default();
        let machine = boot(wiring, media.clone(), &start, Some(seed));
        let mut rig = rig(&clock, machine, None);
        rig.record();
        rig.run(2);
        stored(&mut rig)
    };
    let (without, without_end) = recorded(&absent);
    let (with, with_end) = recorded(&empty);
    let roles = |movie: &BenchMovie| -> Vec<_> {
        let media = &seat(movie).consoles[0].media;
        media.iter().map(|medium| medium.role.clone()).collect()
    };
    let expected = ["p", "s", "m1", "va", "c"].map(|region| format!("slot1.{region}"));
    assert_eq!(roles(&without), expected);
    let expected = ["p", "s", "m1", "va", "vb", "c"].map(|region| format!("slot1.{region}"));
    assert_eq!(roles(&with), expected);

    // The refusal names the first region of the movie that is not in its place.
    for (movie, other, region) in [(&without, &empty, "slot1.c"), (&with, &absent, "slot1.vb")] {
        assert_eq!(
            launch_mismatch(seat(movie), other.clone()),
            Mismatch::Medium(region.into())
        );
    }
    assert_eq!(replay(&without, absent), (REPRODUCED, without_end));
    assert_eq!(replay(&with, empty), (REPRODUCED, with_end));
}
