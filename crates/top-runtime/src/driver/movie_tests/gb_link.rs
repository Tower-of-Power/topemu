// SPDX-License-Identifier: MPL-2.0
//! Movies of a Game Boy pair and of a DMG-07 four-player adapter: record and
//! replay with every console in the manifest, dropped-record mutants, and what
//! is refused (ADR-0042 §2.12).
use sha2::{Digest as _, Sha256};
use top_core::{
    System,
    gb::{
        BootSource, Gb, GbConfig, GbExt, GbPairExt, GbProfile, GbQuadExt, MONO_BOOT_LEN,
        dmg07::{Dmg07Options, GbQuad, GbQuadSeat},
        pair::{Adapter, Fitting, GbPair, GbPairOptions, GbSeat, IrRoute, Phone, SerialTopology},
    },
};
use top_host_api::{
    HostEvent, HostEventKind, Time,
    clock::{ClockChoice, ClockSource, ClockStart, HostInstant},
};
use top_session::{
    gb::CartClock,
    gb_pair::GbPairSession,
    gb_quad::{GB_QUAD_CABLE_KEYS, GbQuadSession},
};

use super::{
    gb::{EPOCH, rebuild_movie, rom, send_event, state},
    *,
};
use crate::{
    gb_quad::{LinkedGbQuad, desk_input},
    launch::gb::{
        BOOT_ROM, CARTRIDGE, GbMedia, ReplayLaunchError, SAVE,
        link::{AMBIENT_LIGHT, DMG07, INFRARED, SERIAL, from_pair_movie, from_quad_movie},
    },
    session::linked_gb,
};

const CABLE: &str = "gb.link.cable";
const HOST: ClockChoice = ClockChoice::Host(HostInstant {
    utc: EPOCH,
    offset_seconds: 0,
});
/// `SC` of the console that gives the clock, and of one that takes it.
const INTERNAL: u8 = 0x81;
const EXTERNAL: u8 = 0x80;

/// Send the action buttons over the link for ever. `$C002` collects the bits
/// that ever came in low, `$C003` those of the own buttons, and `$C005` counts
/// the transfers, so a lost input stays visible.
fn exchange(sc: u8) -> Vec<u8> {
    let mut program = vec![
        0x3e, 0x10, 0xe0, 0x00, // Select action buttons in JOYP.
        0x3e, 0xff, 0xea, 0x02, 0xc0, 0xea, 0x03, 0xc0, // $C002 = $C003 = $FF
    ];
    let again = program.len();
    program.extend([0xf0, 0x00, 0xe0, 0x01]); // SB = JOYP
    program.extend([0x3e, sc, 0xe0, 0x02]); // Start.
    program.extend([0xf0, 0x00, 0x21, 0x03, 0xc0, 0xa6, 0x77]); // $C003 &= JOYP
    program.extend([0xf0, 0x02, 0xcb, 0x7f, 0x20, 0xf3]); // Until the end.
    program.extend([0xf0, 0x01, 0x21, 0x02, 0xc0, 0xa6, 0x77]); // $C002 &= SB
    program.extend([0x21, 0x05, 0xc0, 0x34]); // INC ($C005)
    if sc == INTERNAL {
        // The other console is ready by then.
        program.extend([0x06, 0x00, 0x05, 0x20, 0xfd]);
    }
    let back = again.wrapping_sub(program.len() + 2).to_le_bytes()[0];
    program.extend([0x18, back]);
    program
}

fn power_on(rom: &[u8], boot: BootSource) -> System<Gb> {
    let config = GbConfig {
        profile: GbProfile::DEFAULT_DMG,
        seed: GbConfig::DEFAULT_SEED,
        boot,
    };
    System::gb_power_on(config, rom.into(), None, NonZeroU64::MIN).unwrap()
}

fn handover(rom: &[u8]) -> System<Gb> {
    power_on(rom, BootSource::DeterministicHandover)
}

fn couple(seats: [System<Gb>; 2], options: GbPairOptions) -> GbPairSession {
    let system = System::<GbPair>::gb_pair_from_seats(seats, options, NonZeroU64::MIN).unwrap();
    GbPairSession::from_gb_pair_system(system)
}

/// A battery cartridge with a save on the first console, and one with a clock
/// and no save on the second.
fn open_pair(roms: [&[u8]; 2], save: &[u8], options: GbPairOptions) -> GbPairSession {
    let mut seats = roms.map(handover);
    let (_, first) = CartClock::open(&mut seats[0], Some(save), HOST).unwrap();
    let (_, second) = CartClock::open(&mut seats[1], None, HOST).unwrap();
    let mut pair = couple(seats, options);
    pair.set_clock(GbSeat::A, first);
    pair.set_clock(GbSeat::B, second);
    pair
}

fn media(cartridge: &[u8]) -> GbMedia<'_> {
    GbMedia {
        cartridge,
        boot: &[],
    }
}

fn pad_on(port: u32, buttons: u16) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    }
}

fn option(key: &str, value: &str) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    }
}

fn consoles(movie: &BenchMovie) -> &[Console] {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    let [row] = &seats[..] else {
        panic!("a link is one seat");
    };
    &row.consoles
}

/// Every order that leaves out one record.
fn dropped(movie: &BenchMovie) -> impl Iterator<Item = Vec<usize>> {
    let count = movie.log.records().len();
    (0..count).map(move |gone| (0..count).filter(|&index| index != gone).collect())
}

fn assert_diverged(event: &MovieEvent, movie: &BenchMovie, what: &[usize]) {
    assert!(
        matches!(event, MovieEvent::Diverged(at) if at.at.turns == movie.end),
        "{what:?}: {event:?}"
    );
}

fn replay_pair(movie: &BenchMovie, media: [GbMedia<'_>; 2]) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let pair = from_pair_movie(&movie, media).unwrap();
    let mut player = rig(&clock, linked_gb(pair), None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

#[test]
fn gb_pair_movie_replays_both_consoles_and_checks_mutants() {
    let first = rom(0x03, 2, 0, &exchange(INTERNAL));
    let second = rom(0x10, 2, 0, &exchange(EXTERNAL));
    let roms = [&first[..], &second[..]];
    let files = roms.map(media);
    let save = vec![0x5a; 0x2000];
    let clock = VirtualClock::default();
    let pair = open_pair(roms, &save, GbPairOptions::default());
    let mut recorder = rig(&clock, linked_gb(pair), None);
    recorder.record();
    recorder.run(1);
    let script = [
        [pad_on(0, 1 << 8), pad_on(0, 0)],
        [option(CABLE, "disconnected"), pad_on(1, 1)],
        [pad_on(1, 0), option(CABLE, "connected")],
    ];
    for event in script.into_iter().flatten() {
        send_event(&mut recorder, event);
        recorder.run(2);
    }
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (13, 6));

    let [a, b] = consoles(&movie) else {
        panic!("a pair has two consoles");
    };
    assert_eq!((&a.ports[..], &b.ports[..]), (&[0][..], &[1][..]));
    for (console, rom) in [(a, &first), (b, &second)] {
        assert_eq!(console.media[0].role, CARTRIDGE);
        assert_eq!(
            console.media[0].digest,
            <[u8; 32]>::from(Sha256::digest(rom))
        );
    }
    assert_eq!((a.durable.len(), b.durable.len()), (1, 0));
    assert_eq!(a.durable[0].role, SAVE);
    assert_eq!(a.durable[0].bytes, save);
    assert!(ClockStart::from_boot(&a.boot).unwrap().is_none());
    let started = ClockStart::from_boot(&b.boot).unwrap().unwrap();
    assert_eq!(started.source, ClockSource::Host);

    assert_eq!(replay_pair(&movie, files), (REPRODUCED, end));
    for order in dropped(&movie) {
        let (event, _) = replay_pair(&rebuild_movie(&movie, &order), files);
        assert_diverged(&event, &movie, &order);
    }
    // With all of them it is the same movie.
    let whole = rebuild_movie(&movie, &[0, 1, 2, 3, 4, 5]);
    assert_eq!(replay_pair(&whole, files).0, REPRODUCED);

    // Another link and another save are named.
    let apart = GbPairOptions {
        serial: SerialTopology::Disconnected,
        ..GbPairOptions::default()
    };
    let other_save = vec![0xa5; 0x2000];
    for (save, options, expected) in [
        (&save, apart, Mismatch::Boot(SERIAL.into())),
        (
            &other_save,
            GbPairOptions::default(),
            Mismatch::Durable(SAVE.into()),
        ),
    ] {
        let mut other = rig(&clock, linked_gb(open_pair(roms, save, options)), None);
        assert_eq!(
            refusal(other.play(&movie)),
            MovieRefusal::Mismatch(expected)
        );
    }
    let mut wrong = second.clone();
    wrong[0x7fff] ^= 1;
    assert!(matches!(
        from_pair_movie(&movie, [files[0], media(&wrong)]),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == CARTRIDGE
    ));
    // A pair is not a four-player adapter.
    assert!(matches!(
        from_quad_movie(&movie, &files),
        Err(ReplayLaunchError::Unsupported)
    ));
}

#[test]
fn gb_pair_movie_from_here_binds_the_boot_roms() {
    let roms = [INTERNAL, EXTERNAL].map(|sc| rom(0, 0, 0, &exchange(sc)));
    let mut stub = vec![0u8; MONO_BOOT_LEN];
    stub[..4].copy_from_slice(&[0x3e, 0x01, 0xe0, 0x50]); // LD A,1; LDH ($50),A
    let boot = || BootSource::TestStub(stub.clone().into_boxed_slice());
    let seats = [&roms[0], &roms[1]].map(|rom| power_on(rom, boot()));
    let clock = VirtualClock::default();
    let pair = couple(seats, GbPairOptions::default());
    let mut recorder = rig(&clock, linked_gb(pair), None);
    recorder.run(3);
    let system = "gb".into();
    recorder
        .movie(MovieCommand::RecordFromHere { system })
        .unwrap();
    send_event(&mut recorder, pad_on(1, 1 << 8));
    recorder.run(3);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert!(matches!(&movie.start, MovieStart::Cut(file) if file.turns == 3));
    for console in consoles(&movie) {
        let [firmware] = &console.firmware[..] else {
            panic!("a boot ROM ran");
        };
        assert_eq!(firmware.role, BOOT_ROM);
        assert_eq!(firmware.digest, <[u8; 32]>::from(Sha256::digest(&stub)));
    }

    let files = [&roms[0], &roms[1]].map(|rom| GbMedia {
        cartridge: rom,
        boot: &stub,
    });
    assert_eq!(replay_pair(&movie, files), (REPRODUCED, end));
    assert!(matches!(
        from_pair_movie(&movie, [files[0], media(&roms[1])]),
        Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == BOOT_ROM
    ));
}

#[test]
fn gb_pair_movie_starts_again_with_each_link() {
    let program = rom(0, 0, 0, &exchange(INTERNAL));
    let files = [media(&program); 2];
    let clock = VirtualClock::default();
    let (dark, facing) = (IrRoute::Disconnected, IrRoute::PairFacing);
    for (value, serial, infrared, ambient_light) in [
        (0, SerialTopology::Disconnected, dark, false),
        (1, SerialTopology::PeerConsole, facing, false),
        (2, SerialTopology::Printer(GbSeat::A), dark, true),
        (3, SerialTopology::Printer(GbSeat::B), facing, true),
    ] {
        let options = GbPairOptions {
            serial,
            infrared,
            ambient_light,
            ..GbPairOptions::default()
        };
        let pair = couple([&program, &program].map(|rom| handover(rom)), options);
        let mut recorder = rig(&clock, linked_gb(pair), None);
        recorder.record();
        recorder.run(2);
        let end = state(&mut recorder);
        let movie = recorder.stop();
        let boot = &consoles(&movie)[0].boot;
        for (key, value) in [
            (SERIAL, value),
            (INFRARED, u8::from(infrared == facing)),
            (AMBIENT_LIGHT, u8::from(ambient_light)),
        ] {
            assert!(boot.contains(&(key.into(), vec![value])), "{key}");
        }
        assert_eq!(replay_pair(&movie, files), (REPRODUCED, end));
    }
}

#[test]
fn gb_pair_refuses_a_movie_that_would_miss_something() {
    let clock = VirtualClock::default();
    let refused = |pair| {
        let mut rig = rig(&clock, linked_gb(pair), None);
        let system = "gb".into();
        refusal(rig.movie(MovieCommand::RecordFromPowerOn { system }))
    };
    let plain = rom(0, 0, 0, &[0x18, 0xfe]);
    // Nobody knows with which save this cartridge started.
    let battery = rom(0x03, 2, 0, &[0x18, 0xfe]);
    let seats = [&plain, &battery].map(|rom| handover(rom));
    let pair = couple(seats, GbPairOptions::default());
    assert_eq!(refused(pair), MovieRefusal::CannotRecord);
    // No event holds what the service of the adapter answers.
    let options = GbPairOptions {
        serial: SerialTopology::MobileAdapter(GbSeat::A),
        mobile: Fitting {
            adapter: Adapter::Blue,
            phone: Phone::NoService,
        },
        ..GbPairOptions::default()
    };
    let pair = couple([&plain, &plain].map(|rom| handover(rom)), options);
    assert_eq!(refused(pair), MovieRefusal::CannotRecord);
}

/// Consoles in the first and third place, the third with a battery save.
fn open_quad(roms: [&[u8]; 2], save: &[u8], options: Dmg07Options) -> LinkedGbQuad {
    let [first, mut third] = roms.map(handover);
    let (_, clock) = CartClock::open(&mut third, Some(save), HOST).unwrap();
    let mut seats: [Option<System<Gb>>; 4] = std::array::from_fn(|_| None);
    seats[0] = Some(first);
    seats[2] = Some(third);
    let system = System::<GbQuad>::gb_quad_from_seats(seats, options, NonZeroU64::MIN).unwrap();
    let mut quad = GbQuadSession::from_gb_quad_system(system);
    quad.set_clock(GbQuadSeat::C, clock);
    LinkedGbQuad::without_saves(quad)
}

fn pressing(changes: &[(u64, u8, Button, bool)]) -> Input {
    let mut script = ScriptedInput::default();
    for &(field, seat, button, pressed) in changes {
        let control = Control::Gamepad(seat, button);
        script.push(field, ControlChange { control, pressed });
    }
    desk_input(script)
}

fn replay_quad(
    movie: &BenchMovie,
    media: &[GbMedia<'_>],
    input: Option<Input>,
) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let quad = LinkedGbQuad::without_saves(from_quad_movie(&movie, media).unwrap());
    let mut player = rig(&clock, quad, input);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

#[test]
fn gb_quad_movie_records_the_live_pads_and_checks_mutants() {
    let first = rom(0, 0, 0, &exchange(EXTERNAL));
    let third = rom(0x03, 2, 0, &exchange(EXTERNAL));
    let roms = [&first[..], &third[..]];
    let files = roms.map(media);
    let save = vec![0x5a; 0x2000];
    let input = pressing(&[
        (1, 2, Button::A, true),
        (2, 2, Button::A, false),
        (3, 0, Button::B, true),
        (4, 0, Button::B, false),
    ]);
    let clock = VirtualClock::default();
    let quad = open_quad(roms, &save, Dmg07Options::default());
    let mut recorder = rig(&clock, quad, Some(input));
    recorder.record();
    recorder.run(2);
    let cable = GB_QUAD_CABLE_KEYS[0];
    send_event(&mut recorder, option(cable, "disconnected"));
    recorder.run(3);
    send_event(&mut recorder, option(cable, "connected"));
    recorder.run(2);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!(movie.end, 7);

    let [a, c] = consoles(&movie) else {
        panic!("two places are taken");
    };
    assert_eq!((&a.ports[..], &c.ports[..]), (&[0][..], &[2][..]));
    assert!(a.durable.is_empty());
    assert_eq!(c.durable[0].bytes, save);

    assert_eq!(replay_quad(&movie, &files, None), (REPRODUCED, end));
    // The pads of the player do not reach a movie that plays.
    let held = pressing(&[(0, 0, Button::Start, true), (0, 2, Button::B, true)]);
    assert_eq!(replay_quad(&movie, &files, Some(held)), (REPRODUCED, end));

    let marked: Vec<_> = (0..movie.log.records().len())
        .filter(|&index| match &movie.log.records()[index] {
            Record::Input { event, .. } => match &event.kind {
                HostEventKind::Pad { buttons, .. } => *buttons != 0,
                kind => matches!(kind, HostEventKind::Option { .. }),
            },
            _ => false,
        })
        .collect();
    assert_eq!(marked.len(), 4);
    for (gone, order) in dropped(&movie).enumerate() {
        if marked.contains(&gone) {
            let (event, _) = replay_quad(&rebuild_movie(&movie, &order), &files, None);
            assert_diverged(&event, &movie, &order);
        }
    }

    let mut other = rig(
        &clock,
        open_quad(roms, &save, Dmg07Options { attached: 1 }),
        None,
    );
    assert_eq!(
        refusal(other.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot(DMG07.into()))
    );
    assert!(matches!(
        from_quad_movie(&movie, &files[..1]),
        Err(ReplayLaunchError::Unsupported)
    ));
}
