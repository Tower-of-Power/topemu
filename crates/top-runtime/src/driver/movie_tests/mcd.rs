// SPDX-License-Identifier: MPL-2.0
//! Movies of the consoles with a Mega CD, replayed on the console that the
//! manifest describes (ADR-0042 §2.13): Mega CD, 32X CD and Mega LD.
use top_core::{
    CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, MdCd, PcbCapacity,
    PcbConfig, PcbSlot, S32xCd, S32xCdFirmware,
    cartridge::{CdBackupSize, Format},
};
use top_session::{
    CD_BRAM_LEN, MD_REGION_KEY, MdSettings, Mode1Content, NativeSession, X32CD_PROFILE_KEY,
    X32CdMode1Content,
};

use super::{a2600::state, *};
use crate::{
    launch::{
        ld,
        mcd::{
            BACKUP, BIOS, BRAM, CARTRIDGE, DISC, FIRST_DISC, LD_SIDE, MASTER, McdMedia, MldMedia,
            PCB, PCB_SAVE, ReplayLaunchError, SAVE, SLAVE, VECTORS, from_ld_movie_authored,
            from_movie, from_x32_movie,
        },
    },
    mld::{
        DecodeWorker,
        tests::{Fixture, authored, authored_bios},
    },
    tests::mars,
};

/// Folds pad 1 into work RAM for ever, from address `$200`.
const READER: [u8; 38] = [
    0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // move.b #$40,$a10009
    0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x03, // move.b #$40,$a10003
    0x70, 0x00, // moveq #0,d0
    0x72, 0x00, // moveq #0,d1
    0x10, 0x39, 0x00, 0xa1, 0x00, 0x03, // move.b $a10003,d0
    0xe3, 0x99, // rol.l #1,d1
    0xd2, 0x80, // add.l d0,d1
    0x23, 0xc1, 0x00, 0xff, 0x00, 0x00, // move.l d1,$ff0000
    0x60, 0xee, // bra.s to the move.b
];

fn program(len: usize) -> Vec<u8> {
    let mut image = vec![0; len];
    image[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    image[0x200..0x200 + READER.len()].copy_from_slice(&READER);
    image
}

/// A boot ROM of the CD unit that never starts its processor.
pub(super) fn bios_image() -> Vec<u8> {
    let mut image = program(CD_BIOS_LEN);
    image[0x70..0x72].fill(0xff);
    image
}

/// A Mega Drive cartridge with 8 KiB of save memory.
fn cartridge() -> Vec<u8> {
    let mut image = program(0x2_0000);
    image[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    image[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x3f\xff");
    image
}

fn bios() -> CdBios {
    CdBios::new(
        bios_image().into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap()
}

/// A disc whose contents nobody reads here.
fn disc(marker: u8) -> CdToc {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    CdToc::try_new(Box::new([track]), 151)
        .unwrap()
        .with_fingerprint([marker; 32])
}

fn two_discs() -> Vec<CdToc> {
    vec![disc(1), disc(2)]
}

/// The console of the recordings. The user of the replays has another one.
fn settings(options: &[(&str, &str)]) -> MdSettings {
    let mut settings = MdSettings::default();
    settings.add_x32cd_options();
    settings.select(MD_REGION_KEY, "usa").unwrap();
    for (key, value) in options {
        settings.select(key, value).unwrap();
    }
    settings
}

fn foreign_user() -> MdSettings {
    let mut settings = MdSettings::default();
    settings.select(MD_REGION_KEY, "japan").unwrap();
    settings
}

/// Backup RAM that no start gives by itself.
fn bram(marker: u8) -> Vec<u8> {
    vec![marker; CD_BRAM_LEN]
}

/// Booted from its BIOS.
pub(super) fn mega_cd(
    discs: Vec<CdToc>,
    first: Option<u32>,
    strict: bool,
    slot: Option<(CdBackupSize, Option<&[u8]>)>,
) -> NativeSession<MdCd> {
    let mut user = MdSettings::default();
    user.select(MD_REGION_KEY, "usa").unwrap();
    let mut session = user
        .load_disc_set_with_slot(bios(), strict, NonZeroU64::MIN, discs, first, slot)
        .unwrap();
    session.load_initial_cd_bram(&bram(0x35)).unwrap();
    session
}

fn send(rig: &mut Rig<'_>, kind: HostEventKind) {
    let event = HostEvent { at: None, kind };
    rig.driver.command(Command::Input(event)).unwrap();
}

/// Four fields: the second disc goes in, then the tray opens and is empty.
fn swap_discs(rig: &mut Rig<'_>) {
    send(rig, HostEventKind::DiscEjected(true));
    send(rig, HostEventKind::DiscIndex(1));
    send(rig, HostEventKind::DiscEjected(false));
    rig.run(2);
    send(rig, HostEventKind::DiscEjected(true));
    send(rig, HostEventKind::DiscIndex(2));
    rig.run(2);
}

fn tray(rig: &mut Rig<'_>) -> (bool, u32) {
    let media = rig.driver.session.core().media().unwrap();
    (media.ejected(), media.image_index())
}

fn console(movie: &BenchMovie) -> &Console {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    &seats[0].consoles[0]
}

pub(super) fn boot<'a>(movie: &'a BenchMovie, key: &str) -> Option<&'a [u8]> {
    let mut boot = console(movie).boot.iter();
    boot.find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

/// The role and the bytes of each image that the console started with.
pub(super) fn saves(movie: &BenchMovie) -> Vec<(&str, &[u8])> {
    console(movie)
        .durable
        .iter()
        .map(|image| (image.role.as_str(), image.bytes.as_slice()))
        .collect()
}

/// `movie` with these of its records, each at the turn given for it.
pub(super) fn edited(movie: &BenchMovie, records: &[(usize, u64)]) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    for turn in movie.start.turns()..movie.end {
        for (index, _) in records.iter().filter(|(_, at)| *at == turn) {
            let Record::Input { seat, event, .. } = &movie.log.records()[*index] else {
                panic!("not an input");
            };
            recorder.input(*seat, Time::md(0), event.clone());
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

/// Play `movie` on the console that `power_on` builds for it.
fn replay<S: RuntimeSession + 'static>(
    movie: &BenchMovie,
    power_on: impl FnOnce(&BenchMovie) -> Result<S, ReplayLaunchError>,
) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, power_on(&movie).unwrap(), None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

pub(super) fn first_difference(event: &MovieEvent) -> u64 {
    match event {
        MovieEvent::Diverged(divergence) => divergence.at.turns,
        other => panic!("expected a divergence, got {other:?}"),
    }
}

/// The user's files for a disc boot of a Mega CD.
struct Files {
    bios: Vec<u8>,
    discs: Vec<CdToc>,
}

impl Files {
    fn new() -> Self {
        Self {
            bios: bios_image(),
            discs: two_discs(),
        }
    }

    fn media(&self) -> McdMedia<'_> {
        McdMedia {
            cartridge: &[],
            tmss: &[],
            svp: &[],
            bios: &self.bios,
            adapter: None,
            discs: &self.discs,
        }
    }
}

#[test]
fn mega_cd_replays_timed_pads_a_port_change_and_disc_changes() {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, mega_cd(two_discs(), Some(0), false, None), None);
    recorder.record();
    recorder.run(1);
    let cut = recorder.driver.session.cut();
    let mut timed = pad(&[Button::Left]);
    timed.at = Some(Time::md(cut.edge + 30_000));
    recorder.driver.command(Command::Input(timed)).unwrap();
    recorder.run(1);
    let ports = recorder.driver.session.core().ports();
    let before = ports.device(1);
    let device = ports
        .devices(1)
        .iter()
        .map(|entry| entry.id)
        .find(|id| Some(*id) != before)
        .unwrap();
    let change = Command::SetPortDevice { port: 1, device };
    recorder.driver.command(change).unwrap();
    recorder.pad(&[Button::Up]);
    recorder.run(1);
    swap_discs(&mut recorder);
    let end = state(&mut recorder);
    assert_eq!(tray(&mut recorder), (true, 2));
    let movie = recorder.stop();
    let turns: Vec<_> = movie.log.records().iter().map(Record::turn).collect();
    assert_eq!((movie.end, &turns[..]), (7, &[1, 2, 2, 3, 3, 3, 5, 5][..]));

    // Discs are digests, and nothing else of them is in the movie.
    let media = &console(&movie).media;
    assert_eq!(media.len(), 2);
    assert!(
        media
            .iter()
            .zip([1, 2])
            .all(|(medium, marker)| medium.role == DISC && medium.digest == [marker; 32])
    );

    let files = Files::new();
    let power_on = |movie: &BenchMovie| from_movie(movie, files.media(), &foreign_user());
    assert_eq!(replay(&movie, power_on), (REPRODUCED, end));

    let kept: Vec<_> = turns.iter().copied().enumerate().collect();
    assert_eq!(replay(&edited(&movie, &kept), power_on).0, REPRODUCED);
    // Without the timed pad, without the last disc change, and with the second
    // pad three fields late.
    let mut late = kept.clone();
    late[2].1 = 5;
    for mutant in [&kept[1..], &kept[..7], &late[..]] {
        let (event, _) = replay(&edited(&movie, mutant), power_on);
        assert_eq!(first_difference(&event), 7, "{mutant:?}");
    }
    // A closed tray takes no disc.
    let mut swapped = kept;
    swapped.swap(3, 4);
    assert_eq!(
        replay(&edited(&movie, &swapped), power_on).0,
        MovieEvent::Refused {
            turn: 3,
            error: top_host_api::EventError::Unsupported,
        }
    );
}

/// The manifest names the disc of the power-on. The one that is in the tray
/// when a recording starts comes from its state.
#[test]
fn a_recording_from_here_keeps_the_disc_of_the_power_on() {
    for (first, strict) in [(Some(1), true), (None, false)] {
        let clock = VirtualClock::default();
        let mut recorder = rig(&clock, mega_cd(two_discs(), first, strict, None), None);
        recorder.run(1);
        send(&mut recorder, HostEventKind::DiscEjected(true));
        send(&mut recorder, HostEventKind::DiscIndex(0));
        send(&mut recorder, HostEventKind::DiscEjected(false));
        recorder.run(1);
        let system = "test".into();
        recorder
            .movie(MovieCommand::RecordFromHere { system })
            .unwrap();
        recorder.pad(&[Button::Down]);
        recorder.run(2);
        send(&mut recorder, HostEventKind::DiscEjected(true));
        recorder.run(2);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert!(matches!(movie.start, MovieStart::Cut(_)));
        let expected = first.map(u32::to_be_bytes);
        assert_eq!(
            boot(&movie, FIRST_DISC),
            expected.as_ref().map(|first| &first[..])
        );

        let files = Files::new();
        let power_on = |movie: &BenchMovie| from_movie(movie, files.media(), &foreign_user());
        assert_eq!(replay(&movie, power_on), (REPRODUCED, end));
    }
}

#[test]
fn mega_cd_starts_with_the_saves_of_the_movie_and_refuses_other_files() {
    let size = CdBackupSize::from_kib(64).unwrap();
    let backup = vec![0x5a; size.bytes()];
    let clock = VirtualClock::default();
    let session = mega_cd(two_discs(), Some(0), false, Some((size, Some(&backup))));
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(boot(&movie, BACKUP), Some(&64_u16.to_be_bytes()[..]));
    assert_eq!(
        saves(&movie),
        [(BRAM, &bram(0x35)[..]), (SAVE, &backup[..])]
    );

    let user = foreign_user();
    let files = Files::new();
    let power_on = |movie: &BenchMovie| from_movie(movie, files.media(), &user);
    assert_eq!(replay(&movie, power_on), (REPRODUCED, end));

    let mut other = Files::new();
    other.bios[0x1000] = 1;
    assert!(matches!(
        from_movie(&movie, other.media(), &user),
        Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == BIOS
    ));
    let mut other = Files::new();
    other.discs[1] = disc(7);
    assert!(matches!(
        from_movie(&movie, other.media(), &user),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == DISC
    ));
    other.discs.pop();
    assert!(matches!(
        from_movie(&movie, other.media(), &user),
        Err(ReplayLaunchError::MissingMedia(DISC))
    ));
    other = Files::new();
    other.bios.clear();
    assert!(matches!(
        from_movie(&movie, other.media(), &user),
        Err(ReplayLaunchError::MissingMedia(BIOS))
    ));
}

fn mode1(save: Option<&[u8]>) -> NativeSession<MdCd> {
    let mut user = MdSettings::default();
    user.select(MD_REGION_KEY, "usa").unwrap();
    let mut session = user
        .load_mode1(Mode1Content {
            bytes: &cartridge(),
            format: Format::Auto,
            tmss: Box::default(),
            irom: &[],
            bios: bios(),
            toc: disc(1),
            instance: NonZeroU64::MIN,
            save,
        })
        .unwrap();
    session.load_initial_cd_bram(&bram(0x35)).unwrap();
    session
}

#[test]
fn a_cartridge_next_to_a_mega_cd_replays_with_its_save() {
    let save = vec![0x3c; mode1(None).persisted_save().len()];
    assert!(!save.is_empty());
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, mode1(Some(&save)), None);
    recorder.record();
    recorder.run(1);
    recorder.pad(&[Button::Left]);
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    let roles: Vec<_> = console(&movie)
        .media
        .iter()
        .map(|medium| medium.role.as_str())
        .collect();
    assert_eq!(roles, [CARTRIDGE, DISC]);
    assert_eq!(saves(&movie), [(BRAM, &bram(0x35)[..]), (SAVE, &save[..])]);

    let mut files = Files::new();
    files.discs.pop();
    let cartridge = cartridge();
    let user = foreign_user();
    let media = |cartridge| McdMedia {
        cartridge,
        ..files.media()
    };
    let power_on = |movie: &BenchMovie| from_movie(movie, media(&cartridge), &user);
    assert_eq!(replay(&movie, power_on), (REPRODUCED, end));
    let (event, _) = replay(&edited(&movie, &[]), power_on);
    assert_eq!(first_difference(&event), 3);

    let mut other = cartridge.clone();
    other[0x1000] = 1;
    assert!(matches!(
        from_movie(&movie, media(&other), &user),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == CARTRIDGE
    ));
}

/// Booted from its BIOS with the first disc in the tray.
pub(super) fn x32_cd(
    options: &[(&str, &str)],
    discs: Vec<CdToc>,
    pcb: Option<(PcbConfig, &[u8])>,
) -> NativeSession<S32xCd> {
    let firmware = S32xCdFirmware {
        cd: bios(),
        adapter: mars::firmware(),
    };
    let first = (!discs.is_empty()).then_some(0);
    let mut session = settings(options)
        .load_x32cd_disc_with_pcb(firmware, discs, first, NonZeroU64::MIN, pcb)
        .unwrap();
    session.load_initial_cd_bram(&bram(0x35)).unwrap();
    session
}

#[test]
fn x32_cd_replays_pads_and_disc_changes_with_the_saves_of_the_movie() {
    let pcb = PcbConfig {
        capacity: PcbCapacity::Mib4,
        slot: PcbSlot::new(3).unwrap(),
        write_protected: true,
    };
    let battery = vec![0x77; pcb.capacity.len_bytes()];
    let files = Files::new();
    let adapter = mars::firmware();
    let media = McdMedia {
        adapter: Some(&adapter),
        ..files.media()
    };
    for pcb in [None, Some((pcb, &battery[..]))] {
        let clock = VirtualClock::default();
        let session = x32_cd(&[], files.discs.clone(), pcb);
        let mut recorder = rig(&clock, session, None);
        recorder.record();
        recorder.run(1);
        recorder.pad(&[Button::Left]);
        recorder.run(1);
        swap_discs(&mut recorder);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        assert_eq!((movie.end, movie.log.records().len()), (6, 6));
        let firmware = console(&movie).firmware.iter();
        let roles: Vec<_> = firmware.map(|medium| medium.role.as_str()).collect();
        assert_eq!(roles, [BIOS, VECTORS, MASTER, SLAVE]);
        let internal = bram(0x35);
        let mut expected = vec![(BRAM, &internal[..])];
        if pcb.is_some() {
            expected.push((PCB_SAVE, &battery[..]));
            assert_eq!(boot(&movie, PCB), Some(&[4, 3, 1][..]));
        }
        assert_eq!(saves(&movie), expected);

        let power_on = |movie: &BenchMovie| from_x32_movie(movie, media, &foreign_user());
        assert_eq!(replay(&movie, power_on), (REPRODUCED, end));
        let dropped = [(0, 1), (1, 2), (2, 2), (3, 2), (4, 4)];
        let (event, _) = replay(&edited(&movie, &dropped), power_on);
        assert_eq!(first_difference(&event), 6);
        assert!(matches!(
            from_x32_movie(&movie, files.media(), &foreign_user()),
            Err(ReplayLaunchError::MissingMedia(VECTORS))
        ));
    }
}

#[test]
fn a_32x_cartridge_next_to_a_mega_cd_replays_with_its_save() {
    let cartridge = x32::cartridge();
    let load = |save: Option<&[u8]>| {
        let mut session = settings(&[])
            .load_x32cd_mode1(X32CdMode1Content {
                bytes: &cartridge,
                tmss: Box::default(),
                firmware: S32xCdFirmware {
                    cd: bios(),
                    adapter: mars::firmware(),
                },
                discs: two_discs(),
                inserted: Some(1),
                instance: NonZeroU64::MIN,
                save,
            })
            .unwrap();
        session.load_initial_cd_bram(&bram(0x35)).unwrap();
        session
    };
    let save = vec![0x3c; load(None).persisted_cartridge_save().len()];
    assert!(!save.is_empty());
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, load(Some(&save)), None);
    recorder.record();
    recorder.run(1);
    recorder.pad(&[Button::Left]);
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(boot(&movie, FIRST_DISC), Some(&[0, 0, 0, 1][..]));
    assert_eq!(saves(&movie), [(BRAM, &bram(0x35)[..]), (SAVE, &save[..])]);

    let files = Files::new();
    let adapter = mars::firmware();
    let media = McdMedia {
        cartridge: &cartridge,
        adapter: Some(&adapter),
        ..files.media()
    };
    let power_on = |movie: &BenchMovie| from_x32_movie(movie, media, &foreign_user());
    assert_eq!(replay(&movie, power_on), (REPRODUCED, end));
}

/// The Play profile is for local play only (ADR-0076 §4).
#[test]
fn the_play_profile_of_the_32x_cd_records_no_movie() {
    let clock = VirtualClock::default();
    let session = x32_cd(&[(X32CD_PROFILE_KEY, "play")], Vec::new(), None);
    let mut fast = rig(&clock, session, None);
    let system = "test".into();
    let record = MovieCommand::RecordFromPowerOn { system };
    assert_eq!(refusal(fast.movie(record)), MovieRefusal::CannotRecord);
}

#[test]
fn mega_ld_replays_pads_and_side_changes_with_and_without_run_ahead() {
    let fixture = Fixture::new();
    let worker = DecodeWorker::new(Arc::clone(&fixture.media)).unwrap();
    let sides = ld::sides_from_mmi(&fixture.media);
    let mut session = authored(sides, Some(0), Some(Box::new(worker))).unwrap();
    session.load_initial_cd_bram(&bram(0x11)).unwrap();
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(3);
    let cut = recorder.driver.session.cut();
    let mut timed = pad(&[Button::Left]);
    timed.at = Some(Time::md(cut.edge + 30_000));
    recorder.driver.command(Command::Input(timed)).unwrap();
    recorder.run(1);
    swap_discs(&mut recorder);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (8, 6));
    assert_eq!(
        console(&movie).media,
        ld::side_media_from_mmi(&fixture.media)
    );
    assert!(
        console(&movie)
            .media
            .iter()
            .all(|side| side.role == LD_SIDE)
    );
    assert_eq!(saves(&movie), [(BRAM, &bram(0x11)[..])]);

    let bios = authored_bios();
    let media = MldMedia {
        bios: &bios,
        mmi: Some(Arc::clone(&fixture.media)),
    };
    let with = |lead: u8| {
        let media = media.clone();
        move |movie: &BenchMovie| {
            let mut session = from_ld_movie_authored(movie, media, authored)?;
            let depth = std::num::NonZeroU8::new(lead);
            session.set_run_ahead_depth(depth).unwrap();
            Ok(session)
        }
    };
    for lead in [0, 2] {
        assert_eq!(replay(&movie, with(lead)), (REPRODUCED, end), "{lead}");
    }

    // The timed pad is gone, then the last change of the side.
    let kept = [(0, 3), (1, 4), (2, 4), (3, 4), (4, 6), (5, 6)];
    for mutant in [&kept[1..], &kept[..5]] {
        let (event, _) = replay(&edited(&movie, mutant), with(0));
        assert_eq!(first_difference(&event), 8, "{mutant:?}");
    }
    let empty = MldMedia {
        bios: &bios,
        mmi: None,
    };
    assert!(matches!(
        from_ld_movie_authored(&movie, empty, authored),
        Err(ReplayLaunchError::MissingMedia(LD_SIDE))
    ));
}
