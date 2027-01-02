// SPDX-License-Identifier: MPL-2.0
use crate::{
    Arcade, ArcadeExt, BoardId, CabinetInput, CabinetSwitches as Switch, PlayerInput as Player,
    REGISTRY, Sink, assemble_regions, test_board,
};
use alloc::{vec, vec::Vec};
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use top_bus::work::{Job, Shuffled, Workers};
use top_core::{Exec, Play, RunOutcome, Silent, System, WithWorkers};
use top_state::{StateError, file::Directory};
use top_time::Time;

fn boot(dips: u8, battery: Option<&[u8]>) -> Result<System<Arcade>, StateError> {
    let layout = REGISTRY
        .resolve(REGISTRY.game("test_board").unwrap().set)
        .unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    Arcade::power_on(BoardId::TestBoard, &regions, dips, battery, NonZeroU64::MIN)
}

#[derive(Default, Debug, Eq, PartialEq)]
pub(crate) struct Output {
    pub(crate) frames: Vec<(u64, Vec<u32>)>,
    pub(crate) samples: Vec<(u64, [i16; 2])>,
}
impl Sink for Output {
    fn frame(&mut self, tick: u64, pixels: &[u32]) {
        self.frames.push((tick, pixels.to_vec()));
    }
    fn audio(&mut self, tick: u64, sample: [i16; 2]) {
        self.samples.push((tick, sample));
    }
}

pub(crate) fn run(system: &mut System<Arcade>, until: u64) -> Output {
    run_with(&mut Play, system, until)
}

fn run_with(exec: &mut impl Exec<Obs = Silent>, system: &mut System<Arcade>, until: u64) -> Output {
    let mut output = Output::default();
    let target = Time::arcade(until);
    let mut slot = system.slot();
    assert_eq!(
        system.run_arcade_with_output(exec, target, &mut slot, &mut output),
        RunOutcome::Reached(target)
    );
    assert_eq!(system.machine().now(), target);
    output
}

/// The saved file of a machine and the number of its directory entries.
fn save(system: &System<Arcade>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(len);
    (file, count)
}

/// Counts the batches that reach an executor.
struct Counted {
    inner: Shuffled,
    batches: AtomicUsize,
}

impl Workers for Counted {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches.fetch_add(1, Relaxed);
        self.inner.run(jobs);
    }
}

/// Runs a machine that starts one render from power on, with executors of
/// several widths, with and without the proved paths of Balanced. Each one must
/// get the render and change neither the output nor the state (ADR-0068 §3.5).
fn every_executor_draws_the_same(boot: &dyn Fn() -> System<Arcade>, until: u64) {
    let mut model = boot();
    let expected = (run(&mut model, until), save(&model));
    for balanced in [false, true] {
        for width in [1, 2, 4] {
            let workers = Counted {
                inner: Shuffled { seed: 5, width },
                batches: AtomicUsize::new(0),
            };
            let mut exec = WithWorkers {
                exec: Play,
                workers: &workers,
            };
            let mut system = boot();
            system.arcade_set_balanced(balanced).unwrap();
            let found = (run_with(&mut exec, &mut system, until), save(&system));
            // The pictures and the files are too large to print.
            assert!(found == expected, "width {width}, balanced {balanced}");
            assert_eq!(workers.batches.into_inner(), 1, "width {width}");
        }
    }
}

/// Runs a machine with the proved paths of Balanced beside one without them, to
/// cuts at uneven distances, and returns the first with the number of its
/// instructions that ran in blocks. Both must give the same picture and sound
/// and end in the same state. On the way the first one takes over a state of the
/// other, and leaves Balanced for a while.
fn run_balanced_beside_exact(
    boot: &dyn Fn() -> System<Arcade>,
    until: u64,
) -> (System<Arcade>, u64) {
    const CORE: u64 = top_arcade_naomi::io::CORE_PERIOD;
    let compare = |blocks: &System<Arcade>, model: &System<Arcade>, cut: u64| {
        let (file, count) = save(model);
        let (found, _) = save(blocks);
        let differ = found.iter().zip(&file).position(|(a, b)| a != b);
        assert_eq!((differ, found.len()), (None, file.len()), "state at {cut}");
        (file, count)
    };
    let mut model = boot();
    let mut blocks = boot();
    let slices = [
        until / 5,
        1,
        977 * CORE,
        CORE,
        until / 9,
        3 * CORE + 1,
        12_345 * CORE,
    ];
    let (mut cut, mut turn, mut in_blocks) = (0, 0, 0);
    while cut < until {
        blocks.arcade_set_balanced(turn % 7 != 5).unwrap();
        // The counter goes away with the blocks, so each slice counts alone.
        let before = blocks.machine().block_instructions();
        cut = until.min(cut + slices[turn % 7]);
        let expected = run(&mut model, cut);
        // The pictures are too large to print.
        assert!(run(&mut blocks, cut) == expected, "output up to {cut}");
        in_blocks += blocks.machine().block_instructions() - before;
        if turn == 2 {
            let (file, count) = compare(&blocks, &model, cut);
            let mut scratch = blocks.state_scratch();
            blocks
                .arcade_load_file(&file, &mut scratch, &mut Directory::new(count))
                .unwrap();
        }
        turn += 1;
    }
    compare(&blocks, &model, cut);
    (blocks, in_blocks)
}

#[test]
fn arcade_tick_splits_preserve_samples_frames_and_controls() {
    let mut system = boot(0, None).unwrap();
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = Player::RIGHT | Player::BUTTONS;
    input.players[1].bits = Player::UP | Player::START;
    input.switches.bits = Switch::COIN1 | Switch::COIN4;
    system.arcade_set_inputs(input).unwrap();
    let mut split = run(&mut system, 799);
    assert!(split.frames.is_empty());
    let tail = run(&mut system, 1600);
    split.frames.extend(tail.frames);
    split.samples.extend(tail.samples);
    let mut whole = boot(0, None).unwrap();
    whole.arcade_set_inputs(input).unwrap();
    assert_eq!(split, run(&mut whole, 1600));
    assert_eq!(split.samples.len(), 1600);
    assert_eq!(split.samples[48], (48, [-4096; 2]));
    assert_eq!(split.samples[96], (96, [4096; 2]));
    assert_eq!(split.frames.len(), 2);
    let (tick, pixels) = &split.frames[0];
    assert_eq!(*tick, 799);
    assert_eq!(pixels.len(), 320 * 224);
    assert_eq!(pixels[108 * 320 + 78], 0xff50_78f0);
    assert_eq!(pixels[106 * 320 + 236], 0xffe0_7020);
    assert_eq!(pixels[4], 0xff42_2010);
    assert_eq!(pixels[5], 0xffff_ffff);
    assert_eq!(&system.machine().nvram()[..4], &[1, 0, 0, 1]);
}

#[test]
fn arcade_credit_edges_service_test_tilt_and_battery_reset() {
    let mut battery = [0; test_board::NVRAM_LEN];
    battery[0] = 255;
    battery[255] = 42;
    let mut system = boot(2, Some(&battery)).unwrap();
    let mut input = CabinetInput::IDLE;
    input.switches.bits = Switch::COIN1;
    system.arcade_set_inputs(input).unwrap();
    assert_eq!(run(&mut system, 800).frames[0].1[9], 0xff42_2010);
    assert_eq!(system.machine().nvram()[0], 0);
    system.arcade_reset().unwrap();
    assert_eq!(run(&mut system, 1600).frames[0].1[0], 0xffff_ffff);
    assert_eq!(system.machine().nvram()[0], 0);
    assert_eq!(system.machine().nvram()[255], 42);
    input.switches.bits = Switch::SERVICE2;
    system.arcade_set_inputs(input).unwrap();
    let output = run(&mut system, 2400);
    assert_eq!(output.frames[0].1[0], 0xff42_2010);
    assert_eq!(output.frames[0].1[5], 0xff00_0000);
    input.switches.bits = Switch::TILT | Switch::TEST;
    system.arcade_set_inputs(input).unwrap();
    let output = run(&mut system, 3200);
    assert_eq!(output.frames[0].1[0], 0xffff_ffff);
    assert_eq!(output.frames[0].1[321], 0xff00_0000);
    assert_eq!(
        output.frames[0].1,
        run(&mut boot(1, None).unwrap(), 800).frames[0].1
    );
}

#[test]
fn arcade_file_and_rewind_resume_mid_frame_without_repeating_coin() {
    let mut system = boot(0, None).unwrap();
    let mut input = CabinetInput::IDLE;
    input.switches.bits = Switch::COIN2;
    input.players[1].bits = Player::LEFT;
    system.arcade_set_inputs(input).unwrap();
    run(&mut system, 843);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut directory = Directory::new(count);
    let expected = run(&mut system, 2400);
    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(run(&mut system, 2400), expected);
    let mut other = boot(0, None).unwrap();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(run(&mut other, 2400), expected);
    assert_eq!(other.machine().nvram()[1], 1);
    let mut wrong = boot(1, None).unwrap();
    assert!(
        wrong
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert!(wrong.arcade_decode(&rewind, &mut scratch).is_err());
    assert_eq!(wrong.cut(), Time::arcade(0));
}

#[test]
fn arcade_refuses_foreign_cuts_bad_dips_inputs_and_batteries() {
    assert!(boot(4, None).is_err());
    assert!(boot(0, Some(&[1; 255])).is_err());
    let mut system = boot(0, None).unwrap();
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = 0x800;
    assert_eq!(
        system.arcade_set_inputs(input),
        Err(StateError::InvalidScalar)
    );
    let mut slot = system.slot();
    assert_eq!(
        system.run_arcade_with_output(&mut Play, Time::md(800), &mut slot, &mut ()),
        RunOutcome::InvalidTarget
    );
    assert_eq!(system.cut(), Time::arcade(0));
}

#[test]
fn cps1_socket_lanes_fill_every_bank_exactly_once() {
    use crate::{LoadOp, RegionId, romset::cps1};
    use top_arcade_cps1::Profile;
    // Single-source (MAME) inventory. A bit per destination byte detects
    // overlaps, off-by-one lane changes and holes without any game media.
    for (set, profile, expected) in [
        (&cps1::FFIGHT, Profile::Ffight, 12),
        (&cps1::SF2, Profile::Sf2, 23),
        (&cps1::SF2EE, Profile::Sf2ee, 23),
        (&cps1::SF2UE, Profile::Sf2ue, 23),
        (&cps1::SF2CE, Profile::Sf2ce, 18),
        (&cps1::SFZCH, Profile::Sfzch, 23),
    ] {
        let layout = REGISTRY.resolve(set).unwrap();
        assert_eq!(layout.loads().len(), expected);
        if matches!(profile, Profile::Sf2ee | Profile::Sf2ue) {
            assert_eq!(layout.sets[0].set_name, "sf2");
            assert_eq!(set.entries.len(), 6);
        }
        let ids = [
            RegionId::MainCpu,
            RegionId::Graphics,
            RegionId::AudioCpu,
            RegionId::Samples,
        ];
        for (region, len) in ids.into_iter().zip(profile.lengths()) {
            let mut covered = vec![0_u8; len / 8];
            for load in layout.loads().iter().filter(|l| l.entry.region == region) {
                let entry = load.entry;
                let (lane, width, stride) = match (region, entry.op) {
                    (RegionId::MainCpu, LoadOp::Byte16Low) => (0, 1, 2),
                    (RegionId::MainCpu, LoadOp::Byte16High) => (1, 1, 2),
                    (RegionId::MainCpu, LoadOp::Word16Swap) => (0, 2, 2),
                    (RegionId::Graphics, LoadOp::Group { width: 2, skip: 6 }) => (0, 2, 8),
                    (RegionId::AudioCpu | RegionId::Samples, LoadOp::Raw) => (0, 1, 1),
                    _ => panic!("unexpected socket type"),
                };
                for i in 0..load.signature.unwrap().length {
                    let at = entry.offset + lane + (i / width) * stride + (i % width);
                    let mask = 1 << (at % 8);
                    assert_eq!(covered[at / 8] & mask, 0, "overlap in {}", entry.name);
                    covered[at / 8] |= mask;
                }
            }
            assert!(
                covered.iter().all(|&bits| bits == 255),
                "{} {region:?}",
                set.set_name
            );
        }
    }
}

#[test]
fn frogger_clone_sockets_and_signature_checks() {
    use crate::{RegionId, ScreenOrientation, frogger};
    for (name, main) in [
        ("frogger", &[0x5976_96d6, 0xb6e6_fcc3, 0xaca2_2ae0][..]),
        ("froggers1", &[0x5976_96d6, 0xb6e6_fcc3, 0xed86_6bab][..]),
        (
            "froggers2",
            &[0xefab_0c79, 0xaeca_9c13, 0xdd25_1066, 0xbf29_3a02][..],
        ),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::Frogger);
        assert_eq!(game.driver.screen.orientation, ScreenOrientation::Rot270);
        let layout = REGISTRY.resolve(game.set).unwrap();
        assert_eq!(layout.loads().len(), main.len() + 6);
        for load in layout.loads() {
            let e = load.entry;
            let (length, crc) = match e.region {
                RegionId::MainCpu => (4096, main[e.offset / 4096]),
                RegionId::AudioCpu => (
                    2048,
                    [0xe8ab_0256, 0x7380_a48f, 0x31d7_eb27][e.offset / 2048],
                ),
                RegionId::Graphics => (2048, [0x05f7_d883, 0xf524_ee30][e.offset / 2048]),
                RegionId::Other(0) => (32, 0x4137_03bf),
                _ => panic!("unexpected socket"),
            };
            assert_eq!((e.length, e.crc32), (length, crc));
            assert_ne!(e.sha1, [0; 20]);
        }
        assert!(assemble_regions(&layout, &[][..]).is_err());
    }
    let empty =
        assemble_regions(&REGISTRY.resolve(test_board::GAME.set).unwrap(), &[][..]).unwrap();
    assert!(Arcade::from_game(&frogger::GAME, &empty, &[0], None, NonZeroU64::MIN).is_err());
    let layout = REGISTRY.resolve(frogger::DIAGNOSTIC.set).unwrap();
    let [mut main, sound] = frogger::diagnostic_programs();
    main[1] ^= 1;
    assert!(matches!(
        assemble_regions(
            &layout,
            &[("6ae1aecf", main.as_slice()), ("sound", sound.as_slice())][..]
        ),
        Err(crate::RomError::WrongHash(_))
    ));
}

#[test]
fn frogger_file_and_rewind_resume_both_cpus_mid_scanline() {
    use crate::frogger;
    let game = REGISTRY.game("frogger_diag").unwrap();
    let [main, sound] = frogger::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("main", main.as_slice()), ("sound", sound.as_slice())][..],
    )
    .unwrap();
    let boot = |dips| Arcade::from_game(game, &regions, &[dips], None, NonZeroU64::MIN).unwrap();
    assert!(Arcade::from_game(game, &regions, &[0], Some(&[]), NonZeroU64::MIN).is_err());
    let mut system = boot(0xff);
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = Player::UP | Player::START;
    input.players[1].bits = Player::LEFT;
    input.switches.bits = Switch::COIN2 | Switch::SERVICE1;
    system.arcade_set_inputs(input).unwrap();
    run(&mut system, 51_239);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut directory = Directory::new(count);
    let expected = run(&mut system, frogger::FRAME_TICKS * 2);
    assert_eq!(expected.frames.len(), 2);
    assert_eq!(expected.frames[0].0, 240 * 384 - 1);
    assert_eq!(expected.frames[0].1[0], 0xff00_0047);
    assert_eq!(expected.frames[0].1[128], 0xff00_0000);
    assert!(expected.samples.iter().any(|(_, s)| s[0] != 0));
    system.arcade_reset().unwrap();
    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(run(&mut system, frogger::FRAME_TICKS * 2), expected);
    let mut other = boot(0xff);
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(other.machine().inputs(), input);
    assert_eq!(run(&mut other, frogger::FRAME_TICKS * 2), expected);
    let mut wrong = boot(0xfe);
    assert!(
        wrong
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert!(wrong.arcade_decode(&rewind, &mut scratch).is_err());
    assert_eq!(wrong.cut(), Time::arcade(0));
}

#[test]
fn irem_m52_sets_fill_their_sockets_and_read_every_switch() {
    use crate::{RegionId, irem_m52};
    let patrol: &[_] = &[
        (RegionId::MainCpu, 0, 0x4000),
        (RegionId::AudioCpu, 0x7000, 0x8000),
        (RegionId::Other(0), 0, 0x2000),
        (RegionId::Other(1), 0, 0x2000),
        (RegionId::Other(2), 0, 0x3000),
        (RegionId::Other(3), 0, 0x340),
    ];
    let football: &[_] = &[
        (RegionId::MainCpu, 0, 0x6000),
        (RegionId::AudioCpu, 0, 0x8000),
        (RegionId::Other(0), 0, 0x6000),
        (RegionId::Other(1), 0, 0xc000),
        (RegionId::Other(3), 0, 0x520),
    ];
    let road = |sound| {
        vec![
            (RegionId::MainCpu, 0, 0x8000),
            (RegionId::AudioCpu, sound, 0x8000),
            (RegionId::Other(0), 0, 0x6000),
            (RegionId::Other(1), 0, 0x6000),
            (RegionId::Other(3), 0, 0x320),
        ]
    };
    let (traverse, shot) = (road(0x7000), road(0x6000));
    let mut alpha = patrol.to_vec();
    for (at, end) in [(0, 0x7000), (3, 0x3000), (4, 0x4000)] {
        alpha[at].2 = end;
    }
    let mut angel = shot.clone();
    angel[3].2 = 0xc000;
    let (traverse, shot) = (traverse.as_slice(), shot.as_slice());
    for (name, own, count, sockets, levels) in [
        ("mpatrol", 16, 16, patrol, [0xfe, 0xfd]),
        ("mpatrolw", 7, 16, patrol, [0xfe, 0xfd]),
        ("mranger", 3, 16, patrol, [0xfe, 0xfd]),
        // Switches 1 and 2 of bank 1 have no setting here.
        ("10yard", 22, 22, football, [0xfc, 0xfd]),
        ("10yardj", 3, 22, football, [0xfc, 0xfd]),
        ("10yard85", 7, 22, football, [0xfc, 0xfd]),
        ("vs10yard", 6, 22, football, [0xff, 0xfd]),
        ("vs10yardj", 6, 22, football, [0xff, 0xfd]),
        ("vs10yardu", 7, 22, football, [0xff, 0xfd]),
        ("travrusa", 14, 14, traverse, [0xf7, 0xfd]),
        ("travrusab", 8, 14, traverse, [0xf7, 0xfd]),
        ("travrusab2", 2, 14, traverse, [0xf7, 0xfd]),
        ("mototour", 7, 14, traverse, [0xf7, 0xfd]),
        ("motorace", 8, 14, traverse, [0xf7, 0xdd]),
        ("shtrider", 15, 15, shot, [0x1f, 0x0f]),
        ("shtridera", 3, 15, shot, [0x1f, 0x0f]),
        ("shtriderb", 14, 14, shot, [0x1f, 0x0f]),
        // Switches 4 and 6 to 8 of bank 1 have no setting here.
        ("alpha1v", 21, 21, alpha.as_slice(), [0x06, 0x00]),
        // Switches 4 and 6 of bank 2 have no setting here.
        ("troangel", 18, 18, angel.as_slice(), [0xff, 0xd5]),
        ("newtangl", 8, 18, angel.as_slice(), [0xff, 0xd5]),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::IremM52);
        assert_eq!(game.set.entries.len(), own);
        let layout = REGISTRY.resolve(game.set).unwrap();
        assert_eq!(layout.loads().len(), count);
        for &(region, start, end) in sockets {
            let mut parts: Vec<_> = layout
                .loads()
                .iter()
                .map(|load| load.entry)
                .filter(|entry| entry.region == region)
                .map(|entry| (entry.offset, entry.length))
                .collect();
            parts.sort_unstable();
            let reached = parts.iter().fold(start, |at, &(offset, length)| {
                assert_eq!(offset, at, "{name} {region:?}");
                at + length
            });
            assert_eq!(reached, end, "{name} {region:?}");
        }
        // The open switches, as the ports read them.
        let open: Vec<_> = game
            .driver
            .dips
            .iter()
            .map(|bank| bank.pack(&[]).unwrap())
            .collect();
        assert_eq!(open, levels);
        let screen = irem_m52::video(game).screen();
        let spec = game.driver.screen;
        let size = [spec.width, spec.height].map(usize::from);
        assert_eq!([screen.width, screen.height], size);
    }
    let regions = irem_regions();
    let boot = |dips: &[u8]| {
        Arcade::from_game(&irem_m52::DIAGNOSTIC, &regions, dips, None, NonZeroU64::MIN)
    };
    assert!(boot(&[0xfe]).is_err());
    // No coinage has this code.
    assert!(boot(&[0x8e, 0xfd]).is_err());
    assert!(boot(&[0xfe, 0xfc]).is_ok());
}

fn irem_regions() -> crate::LoadedRegions {
    use crate::irem_m52;
    let [main, sound, vector, colour] = irem_m52::diagnostic_programs();
    assemble_regions(
        &REGISTRY.resolve(irem_m52::DIAGNOSTIC.set).unwrap(),
        &[
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vector", vector.as_slice()),
            ("colour", colour.as_slice()),
        ][..],
    )
    .unwrap()
}

#[test]
fn irem_m52_file_and_rewind_resume_both_cpus_mid_scanline() {
    use crate::irem_m52::{self, FRAME_TICKS};
    use top_arcade_irem_m52::Video;
    let regions = irem_regions();
    let boot = |dips: [u8; 2]| {
        Arcade::from_game(
            &irem_m52::DIAGNOSTIC,
            &regions,
            &dips,
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut system = boot([0xfe, 0xfd]);
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = Player::RIGHT | Player::START | 0x10;
    input.players[1].bits = Player::LEFT | 0x20;
    input.switches.bits = Switch::COIN2 | Switch::SERVICE1;
    assert_eq!(
        irem_m52::contacts(Video::M52, input).ports,
        [0x05, 0x81, 0x32]
    );
    system.arcade_set_inputs(input).unwrap();
    run(&mut system, 51_239);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut directory = Directory::new(count);
    let expected = run(&mut system, FRAME_TICKS * 2);
    assert_eq!(expected.frames.len(), 2);
    assert_eq!(expected.frames[1].0, FRAME_TICKS + 274 * 384 - 1);
    // Opaque text, then the backdrop.
    assert_eq!(expected.frames[1].1[49 * 240], 0xff00_0000);
    assert_eq!(expected.frames[1].1[50 * 240], 0xff00_c800);
    assert!(expected.samples.iter().any(|(_, s)| s[0] != 0));
    system.arcade_reset().unwrap();
    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(run(&mut system, FRAME_TICKS * 2), expected);
    let mut other = boot([0xfe, 0xfd]);
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(other.machine().inputs(), input);
    assert_eq!(run(&mut other, FRAME_TICKS * 2), expected);
    let mut wrong = boot([0xfe, 0xfc]);
    assert!(
        wrong
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert!(wrong.arcade_decode(&rewind, &mut scratch).is_err());
    assert_eq!(wrong.cut(), Time::arcade(0));
}

#[test]
fn irem_m57_and_m58_show_their_colour_and_resume_from_a_file() {
    use top_arcade_irem_m52::Video;
    irem_resumes("m57_diag", [0xff, 0xd5], Video::M57, 248, 240 * 240);
    let picture = irem_resumes("m58_diag", [0xfc, 0xfd], Video::M58, 266, 256 * 224);
    // The field and the panel.
    assert_eq!(picture[207..=208], [0xff00_00ff, 0xff00_0000]);
}

/// The second frame after a load.
fn irem_resumes(
    name: &str,
    dips: [u8; 2],
    video: top_arcade_irem_m52::Video,
    blank: u64,
    pixels: usize,
) -> Vec<u32> {
    use crate::irem_m52::{self, FRAME_TICKS};
    let game = REGISTRY.game(name).unwrap();
    let [main, sound, vector, _] = irem_m52::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vector", vector.as_slice()),
            ("colour", irem_m52::M58_COLOUR.as_slice()),
        ][..],
    )
    .unwrap();
    let boot = || Arcade::from_game(game, &regions, &dips, None, NonZeroU64::MIN).unwrap();
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = Player::UP | 0x20;
    input.players[1].bits = Player::DOWN;
    // The M57 has no contacts for up and down.
    let ports = match video {
        top_arcade_irem_m52::Video::M57 => [0, 0x20, 0],
        _ => [0, 0x28, 0x04],
    };
    assert_eq!(irem_m52::contacts(video, input).ports, ports);
    let mut system = boot();
    system.arcade_set_inputs(input).unwrap();
    run(&mut system, 51_239);
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let expected = run(&mut system, FRAME_TICKS * 2);
    assert_eq!(expected.frames.len(), 2);
    let (at, picture) = &expected.frames[1];
    assert_eq!(*at, FRAME_TICKS + blank * 384 - 1);
    assert_eq!(picture.len(), pixels);
    assert_eq!(picture[0], 0xff00_00ff);
    assert!(expected.samples.iter().any(|(_, s)| s[0] != 0));
    let mut other = boot();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(run(&mut other, FRAME_TICKS * 2), expected);
    picture.clone()
}

#[test]
fn irem_traverse_usa_has_a_tall_screen_and_its_own_contacts() {
    use crate::{ScreenOrientation, irem_m52, irem_m52::FRAME_TICKS};
    use top_arcade_irem_m52::Video;
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = Player::LEFT | Player::UP | 0x10;
    input.players[1].bits = Player::RIGHT | Player::START | 0x20;
    input.switches.bits = Switch::COIN1 | Switch::COIN2 | Switch::SERVICE1;
    for (video, ports) in [
        (Video::Alpha, [0x0e, 0x8a, 0x11]),
        (Video::Traverse, [0x0e, 0x22, 0x91]),
        (Video::ShotRider, [0x8a, 0x26, 0x08]),
        (Video::ShotRiderBootleg, [0x8a, 0x26, 0x08]),
    ] {
        assert_eq!(irem_m52::contacts(video, input).ports, ports);
    }
    let shot = REGISTRY.game("shtrider").unwrap().driver.screen;
    assert_eq!(shot.orientation, ScreenOrientation::Rot90FlipX);
    let game = REGISTRY.game("travrusa_diag").unwrap();
    assert_eq!(game.driver.screen.orientation, ScreenOrientation::Rot90);
    let programs = irem_m52::diagnostic_programs();
    let members = ["main", "sound", "vector", "colour"];
    let members: Vec<_> = members
        .into_iter()
        .zip(programs.iter().map(Vec::as_slice))
        .collect();
    let regions =
        assemble_regions(&REGISTRY.resolve(game.set).unwrap(), members.as_slice()).unwrap();
    let boot = || Arcade::from_game(game, &regions, &[0xf7, 0xfd], None, NonZeroU64::MIN).unwrap();
    let mut system = boot();
    system.arcade_set_inputs(input).unwrap();
    run(&mut system, 51_239);
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let expected = run(&mut system, FRAME_TICKS * 2);
    let (at, picture) = &expected.frames[1];
    assert_eq!(*at, FRAME_TICKS + 256 * 384 - 1);
    assert_eq!(picture.len(), 240 * 256);
    assert!(picture.iter().all(|&pixel| pixel == 0xff00_ff00));
    assert!(expected.samples.iter().any(|(_, s)| s[0] != 0));
    let mut other = boot();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(run(&mut other, FRAME_TICKS * 2), expected);
}

#[test]
fn paperboy_sets_fill_their_sockets_and_start_with_their_switches() {
    use crate::RegionId;
    for (name, own) in [("paperboy", 27), ("paperboyr2", 3), ("paperboyr1", 9)] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::AtariSystem2);
        let layout = REGISTRY.resolve(game.set).unwrap();
        let names: Vec<_> = game.set.entries.iter().map(|e| e.name).collect();
        assert_eq!(names.iter().filter(|name| !name.is_empty()).count(), own);
        // A revision replaces sockets and never adds one.
        assert_eq!(layout.loads().len(), 27);
        for (region, bytes) in [
            (RegionId::MainCpu, 0x2_8000),
            (RegionId::AudioCpu, 0xc000),
            (RegionId::Graphics, 0x1_8000),
            (RegionId::Other(0), 0x4_0000),
            (RegionId::Other(1), 0x2000),
            (RegionId::NvramDefault, 0x200),
        ] {
            let loads = layout.loads().iter().map(|load| load.entry);
            let sum: usize = loads
                .filter(|entry| entry.region == region)
                .map(|entry| entry.length)
                .sum();
            assert_eq!(sum, bytes, "{name} {region:?}");
        }
        let banks = game.driver.dips.iter();
        let dips: Vec<_> = banks.map(|bank| bank.pack(&[]).unwrap()).collect();
        assert_eq!(dips, [0x00, 0xc0]);
    }
}

#[test]
fn sprint_sets_fill_their_sockets_and_start_with_their_switches() {
    use crate::RegionId;
    for (name, own) in [
        ("ssprint", 28),
        ("ssprint3", 3),
        ("ssprint1", 7),
        ("ssprintg", 7),
        ("ssprintg1", 7),
        ("ssprintf", 8),
        ("ssprints", 8),
        ("csprint", 28),
        ("csprint2", 4),
        ("csprint1", 4),
        ("csprintg", 4),
        ("csprintg1", 4),
        ("csprintf", 4),
        ("csprints", 4),
        ("csprints1", 4),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::AtariSystem2);
        let layout = REGISTRY.resolve(game.set).unwrap();
        let entries = game.set.entries.iter();
        assert_eq!(entries.filter(|e| !e.name.is_empty()).count(), own);
        // A revision replaces sockets and never adds one.
        assert_eq!(layout.loads().len(), 28, "{name}");
        for (region, sockets) in [
            (RegionId::MainCpu, 8),
            (RegionId::AudioCpu, 2),
            (RegionId::Graphics, 8),
            (RegionId::Other(0), 8),
            (RegionId::Other(1), 1),
            (RegionId::NvramDefault, 1),
        ] {
            let loads = layout.loads().iter().map(|load| load.entry);
            let count = loads.filter(|entry| entry.region == region).count();
            assert_eq!(count, sockets, "{name} {region:?}");
        }
        let banks = game.driver.dips.iter();
        let start: Vec<_> = banks.map(|bank| bank.pack(&[]).unwrap()).collect();
        assert_eq!(start, [0, 0]);
    }
}

/// The project diagnostic does not use a wheel, and runs in any cabinet.
#[test]
fn sprint_wheels_turn_by_their_speed_wherever_the_run_is_cut() {
    use crate::{ArcadeMachine, atarisy2};
    use top_arcade_atarisy2::FIELD;
    let regions = atari_regions();
    let boot = |game| Arcade::from_game(game, &regions, &[0, 0], None, NonZeroU64::MIN).unwrap();
    let counts = |system: &System<Arcade>| {
        let ArcadeMachine::AtariSystem2(cabinet) = system.machine() else {
            panic!("wrong board");
        };
        cabinet.counts()
    };
    let mut whole = boot(&atarisy2::SSPRINT);
    assert!(whole.arcade_set_yoke([0x80, 0x80]).is_err());
    assert!(whole.arcade_set_wheel(3, [0x80, 0]).is_err());
    assert!(whole.arcade_set_wheel(0, [0x80, 0x40]).is_err());
    let mut two = boot(&atarisy2::CSPRINT);
    assert!(two.arcade_set_wheel(1, [0x80, 0]).is_ok());
    assert!(two.arcade_set_wheel(2, [0x80, 0]).is_err());
    assert_eq!(counts(&two), [0, 0, 0xff, 0xff]);
    let mut apb = boot(&atarisy2::APB);
    assert!(apb.arcade_set_wheel(1, [0x80, 0]).is_err());
    apb.arcade_set_wheel(0, [0x01, 0x3f]).unwrap();
    run(&mut apb, FIELD * 2);
    assert_eq!(counts(&apb), [248, 0xff, 0xff, 0xff]);

    let mut split = boot(&atarisy2::SSPRINT);
    for system in [&mut whole, &mut split] {
        system.arcade_set_wheel(0, [0xff, 0x3f]).unwrap();
        system.arcade_set_wheel(1, [0x01, 0]).unwrap();
        system.arcade_set_wheel(2, [0xa0, 0x10]).unwrap();
    }
    // Four counts in a field at full speed, a quarter of that for 32.
    let expected = run(&mut whole, FIELD * 4);
    assert_eq!(counts(&whole), [16, 240, 4, 0xff]);
    let mut output = Output::default();
    for cut in [
        1,
        FIELD / 4,
        FIELD / 4 + 1,
        FIELD / 2 - 1,
        FIELD * 2,
        FIELD * 4,
    ] {
        let part = run(&mut split, cut);
        output.frames.extend(part.frames);
        output.samples.extend(part.samples);
    }
    assert_eq!(output, expected);
    assert_eq!(counts(&split), counts(&whole));

    let mut scratch = whole.state_scratch();
    let (size, count) = whole.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = whole
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut other = boot(&atarisy2::SSPRINT);
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(counts(&other), counts(&whole));
    run(&mut whole, FIELD * 6 + 5);
    run(&mut other, FIELD * 6 + 5);
    assert_eq!(counts(&other), counts(&whole));
    // A wheel that nobody turns keeps its counter.
    other.arcade_set_wheel(0, [0x80, 0]).unwrap();
    let before = counts(&other)[0];
    run(&mut other, FIELD * 8);
    assert_eq!(counts(&other)[0], before);
}

#[test]
fn skate_and_police_sets_fill_their_sockets_and_start_with_their_switches() {
    use crate::{RegionId, ScreenOrientation};
    for (name, own) in [
        ("720", 37),
        ("720r3", 6),
        ("720r2", 6),
        ("720r1", 6),
        ("720g", 5),
        ("720gr1", 7),
        ("apb", 36),
        ("apb6", 2),
        ("apb5", 2),
        ("apb4", 2),
        ("apb3", 5),
        ("apb2", 5),
        ("apb1", 7),
        ("apbg", 5),
        ("apbf", 2),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::AtariSystem2);
        let layout = REGISTRY.resolve(game.set).unwrap();
        let entries = game.set.entries.iter();
        assert_eq!(entries.filter(|e| !e.name.is_empty()).count(), own);
        let skate = name.starts_with("720");
        let (image, dips, orientation) = if skate {
            (1, [0, 0x55], ScreenOrientation::Rot0)
        } else {
            (0, [0, 0], ScreenOrientation::Rot90)
        };
        for (region, sockets) in [
            (RegionId::MainCpu, 8),
            (RegionId::AudioCpu, 3),
            (RegionId::Graphics, 8),
            (RegionId::Other(0), 16),
            (RegionId::Other(1), 1),
            (RegionId::NvramDefault, image),
        ] {
            let loads = layout.loads().iter().map(|load| load.entry);
            let count = loads.filter(|entry| entry.region == region).count();
            assert_eq!(count, sockets, "{name} {region:?}");
        }
        let banks = game.driver.dips.iter();
        let start: Vec<_> = banks.map(|bank| bank.pack(&[]).unwrap()).collect();
        assert_eq!(start, dips);
        assert_eq!(game.driver.screen.orientation, orientation);
    }
}

#[test]
fn skate_stick_turns_by_the_shorter_way_and_counts_the_top() {
    use crate::{ArcadeMachine, atarisy2};
    use top_arcade_atarisy2::FIELD;
    let regions = atari_regions();
    let boot = || {
        let game = &atarisy2::SEVEN20;
        Arcade::from_game(game, &regions, &[0, 0], None, NonZeroU64::MIN).unwrap()
    };
    let counts = |system: &System<Arcade>| {
        let ArcadeMachine::AtariSystem2(cabinet) = system.machine() else {
            panic!("wrong board");
        };
        cabinet.counts()
    };
    let mut whole = boot();
    let mut split = boot();
    assert!(whole.arcade_set_wheel(0, [0x80, 0]).is_err());
    assert_eq!(counts(&whole), [0, 0, 0xff, 0xff]);
    // Direction of the host control, then both counters after six fields.
    let route = [
        // To the right: the two edges beside the top.
        ([0xff, 0x80], [2, 36]),
        // To the bottom and to the left.
        ([0x80, 0xff], [2, 72]),
        ([0x00, 0x80], [2, 108]),
        // Over the top: a whole turn makes four edges.
        ([0x80, 0x00], [4, 144]),
        ([0xff, 0x01], [6, 162]),
        // Back by the shorter way.
        ([0x00, 0x80], [2, 108]),
        // Near the centre the stick stays.
        ([0x90, 0x90], [2, 108]),
    ];
    let mut at = 0;
    for (axes, [top, turn]) in route {
        for system in [&mut whole, &mut split] {
            system.arcade_set_yoke(axes).unwrap();
        }
        run(&mut whole, at + FIELD * 6);
        for cut in [1, FIELD / 4, FIELD / 4 + 1, FIELD - 1, FIELD * 6] {
            run(&mut split, at + cut);
        }
        at += FIELD * 6;
        assert_eq!(counts(&whole), [top, turn, 0xff, 0xff], "{axes:?}");
        assert_eq!(counts(&split), counts(&whole));
    }

    // A file keeps the place of the stick in the middle of a swing.
    whole.arcade_set_yoke([0x80, 0xff]).unwrap();
    run(&mut whole, at + FIELD);
    assert_eq!(counts(&whole)[1], 96);
    let mut scratch = whole.state_scratch();
    let (size, count) = whole.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = whole
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut other = boot();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    for system in [&mut whole, &mut other] {
        run(system, at + FIELD * 8);
        assert_eq!(counts(system), [2, 72, 0xff, 0xff]);
    }
}

pub(crate) fn atari_regions() -> crate::LoadedRegions {
    use crate::atarisy2;
    let [boot, main, sound, vectors] = atarisy2::diagnostic_programs();
    assemble_regions(
        &REGISTRY.resolve(atarisy2::DIAGNOSTIC.set).unwrap(),
        &[
            ("boot", boot.as_slice()),
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vectors", vectors.as_slice()),
        ][..],
    )
    .unwrap()
}

#[test]
fn atari_system_2_file_and_rewind_resume_with_the_handlebar() {
    use crate::{ArcadeMachine, atarisy2};
    use top_arcade_atarisy2::{FIELD, color};
    let regions = atari_regions();
    let boot = |dips: &[u8], kept: Option<&[u8]>| {
        Arcade::from_game(&atarisy2::DIAGNOSTIC, &regions, dips, kept, NonZeroU64::MIN)
    };
    assert!(boot(&[0], None).is_err());
    assert!(boot(&[0, 0xc0], Some(&[0; 511])).is_err());
    let kept = boot(&[0, 0xc0], Some(&[0x5a; 512])).unwrap();
    assert_eq!(kept.machine().nvram(), &[0x5a; 512]);
    let mut system = boot(&[0, 0xc0], None).unwrap();
    assert_eq!(system.machine().nvram(), &[0xff; 512]);
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = 0x10;
    input.switches.bits = Switch::COIN2 | Switch::TEST;
    system.arcade_set_inputs(input).unwrap();
    system.arcade_set_yoke([0x40, 0xc0]).unwrap();
    // In the middle of a line of the second field.
    run(&mut system, FIELD + 20_123_456);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut directory = Directory::new(count);
    let expected = run(&mut system, FIELD * 3);
    assert_eq!(expected.frames.len(), 2);
    assert_eq!(expected.frames[1].0, FIELD * 3 - 1);
    let [red, green, blue] = color(0xc04f);
    let backdrop = u32::from_be_bytes([255, red, green, blue]);
    let picture = &expected.frames[1].1;
    assert_eq!(picture.len(), 512 * 384);
    assert!(picture.iter().all(|&pixel| pixel == backdrop));
    assert!(expected.samples.iter().any(|(_, s)| s[0] != 0));
    system.arcade_reset().unwrap();
    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(run(&mut system, FIELD * 3), expected);
    let mut other = boot(&[0, 0xc0], None).unwrap();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(other.machine().inputs(), input);
    let ArcadeMachine::AtariSystem2(cabinet) = other.machine() else {
        panic!("wrong board");
    };
    assert_eq!(cabinet.yoke(), [0x40, 0xc0]);
    assert_eq!(run(&mut other, FIELD * 3), expected);
    let mut wrong = boot(&[1, 0xc0], None).unwrap();
    assert!(
        wrong
            .arcade_load_file(&file[..len], &mut scratch, &mut directory)
            .is_err()
    );
    assert!(wrong.arcade_decode(&rewind, &mut scratch).is_err());
    assert_eq!(wrong.cut(), Time::arcade(0));
}

#[test]
fn cps2_boot_signatures_kick_harness_and_stereo_scanout() {
    use crate::{ArcadeMachine, NvramKind, romset::cps2};
    use top_arcade_cps2::FRAME_TICKS;
    let game = REGISTRY.game("cps2_test").unwrap();
    assert_eq!(game.driver.board_id, BoardId::Cps2);
    assert_eq!(game.driver.nvram[0].kind, NvramKind::Eeprom93c46);
    let regions = cps2::diagnostic_regions(&REGISTRY).unwrap();
    let mut system = Arcade::from_game(game, &regions, &[], None, NonZeroU64::MIN).unwrap();
    assert_eq!(system.machine().nvram(), &[0xff; 128]);
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::LEFT | Player::START | 0x80;
    held.players[1].bits = Player::UP | 0x200;
    held.switches.bits = Switch::COIN2 | Switch::SERVICE1 | Switch::TEST;
    system.arcade_set_inputs(held).unwrap();
    assert_eq!(system.machine().inputs(), held);
    let prefix = run(&mut system, 5000);
    assert_eq!(prefix.samples, [(0, [0; 2])]);
    assert!(prefix.frames.is_empty());
    let tail = run(&mut system, FRAME_TICKS * 2);
    assert_eq!(tail.samples.len(), 1609);
    for (i, event) in tail.samples.iter().enumerate() {
        assert_eq!(*event, ((i as u64 + 1) * 5000, [0x1234, -292]));
    }
    assert_eq!(tail.frames.len(), 2);
    let pixels = [0xff11_2233, 0xff44_5566].repeat(384 * 224 / 2);
    for (i, (at, frame)) in tail.frames.iter().enumerate() {
        assert_eq!(*at, (i as u64 + 1) * FRAME_TICKS - 1);
        assert_eq!(frame, &pixels);
    }
    let ArcadeMachine::Cps2(c) = system.machine() else {
        panic!("wrong driver")
    };
    assert!(!c.board.dsp_stopped());
    assert_eq!(c.board.peek_word(0xff_0000), 0x600d);
    assert_eq!(c.board.peek_word(0xff_0002), 2);
    assert_eq!(
        [0, 2, 4, 6, 8].map(|i| c.board.peek_word(0x61_8000 + i)),
        [0xff41, 0xff42, 0xff11, 0xff77, 0xff08]
    );
    assert_eq!(!c.board.peek_word(0x80_4000), 0x0802);
    assert_eq!(!c.board.peek_word(0x80_4010), 1);
    assert_eq!(!c.board.peek_word(0x80_4020) & 0xfffe, 0x6106);
}

#[test]
fn cps2_file_and_rewind_resume_serial_and_visible_line_cuts() {
    use crate::romset::cps2;
    use top_arcade_cps2::{FRAME_TICKS, LINE_TICKS};
    let game = REGISTRY.game("cps2_test").unwrap();
    let regions = cps2::diagnostic_regions(&REGISTRY).unwrap();
    let retained = [0x37; 128];
    let start = |bytes: Option<&[u8]>| {
        Arcade::from_game(game, &regions, &[], bytes, NonZeroU64::MIN).unwrap()
    };
    let mut live = start(Some(&retained));
    let mut restored = start(None);
    assert_eq!(live.arcade_fingerprint(), restored.arcade_fingerprint());
    let mut scratch = live.state_scratch();
    let mut rewind = vec![0; live.arcade_positional_len()];
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let mut directory = Directory::new(count);
    for (cut, target) in [
        (511, 20_001),
        (120 * LINE_TICKS + 3053, 240 * LINE_TICKS - 1),
        (240 * LINE_TICKS, FRAME_TICKS + 1),
    ] {
        run(&mut live, cut);
        live.arcade_encode(&mut rewind, &mut scratch).unwrap();
        let used = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();
        let expected = run(&mut live, target);
        restored
            .arcade_load_file(&file[..used], &mut scratch, &mut directory)
            .unwrap();
        assert_eq!(restored.cut(), Time::arcade(cut));
        assert_eq!(restored.machine().nvram(), &retained);
        assert_eq!(run(&mut restored, target), expected);
        let mut final_state = vec![0; rewind.len()];
        restored
            .arcade_encode(&mut final_state, &mut scratch)
            .unwrap();
        live.arcade_decode(&rewind, &mut scratch).unwrap();
        let mut split = run(&mut live, cut + 1);
        let tail = run(&mut live, target);
        split.samples.extend(tail.samples);
        split.frames.extend(tail.frames);
        assert_eq!(split, expected);
        live.arcade_encode(&mut rewind, &mut scratch).unwrap();
        assert_eq!(rewind, final_state);
    }
    live.arcade_reset().unwrap();
    assert_eq!(live.machine().nvram(), &retained);
    let mut foreign = boot(0, None).unwrap();
    let mut other_scratch = foreign.state_scratch();
    assert!(foreign.arcade_decode(&rewind, &mut other_scratch).is_err());
    assert_eq!(foreign.cut(), Time::arcade(0));
}

#[test]
fn cps2_refuses_wrong_board_media_dips_and_battery_before_execution() {
    use crate::{GameDef, drivers::cps2::GAME, romset::cps2};
    static MISMATCH: GameDef = GameDef {
        driver: test_board::GAME.driver,
        ..GAME
    };
    static FOREIGN: GameDef = GameDef {
        set: test_board::GAME.set,
        ..GAME
    };
    let mut regions = cps2::diagnostic_regions(&REGISTRY).unwrap();
    let id = NonZeroU64::MIN;
    assert!(Arcade::power_on(BoardId::Cps2, &regions, 0, None, id).is_err());
    assert!(Arcade::from_game(&MISMATCH, &regions, &[0], None, id).is_err());
    assert!(Arcade::from_game(&FOREIGN, &regions, &[], None, id).is_err());
    assert!(Arcade::from_game(&GAME, &regions, &[0], None, id).is_err());
    assert!(Arcade::from_game(&GAME, &regions, &[], Some(&[0; 127]), id).is_err());
    regions.digest[0] ^= 1;
    assert!(Arcade::from_game(&GAME, &regions, &[], None, id).is_err());
    for name in ["ssf2tbd", "ssf2tb", "mvscjsing", "gigaman2", "qsound"] {
        assert!(REGISTRY.game(name).is_none());
    }
}

mod atomiswave;
mod cps2;
mod cps3_disc;
mod naomi;
mod psikyo_sh2;
mod system32;

fn cps3_boot() -> System<Arcade> {
    let game = REGISTRY.game("cps3_test").unwrap();
    let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), &[][..]).unwrap();
    Arcade::from_game(game, &regions, &[], None, NonZeroU64::MIN).unwrap()
}

#[test]
fn cps3_a_crystal_edge_at_the_cut_belongs_to_the_next_interval() {
    let driver = crate::drivers::cps3::TEST.driver;
    let boundary = 175_000_000_u64 * 2730 * 264;
    assert_eq!(driver.frames_at(boundary), 42_954_544);
    assert_eq!(driver.next_frame(boundary - 1), Some(boundary + 1));
    assert_eq!(driver.next_frame(boundary), Some(boundary + 1));
    assert_eq!(driver.frames_at(boundary + 1), 42_954_545);
    assert!(driver.next_frame(boundary + 1).unwrap() > boundary + 1);
}

#[test]
fn cps3_exact_split_at_reset_mid_scan_and_blank_preserves_stereo_and_pixels() {
    let mut split = cps3_boot();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::UP | Player::START;
    held.players[1].bits = Player::BUTTONS;
    held.switches.bits = Switch::COIN1 | Switch::SERVICE1;
    split.arcade_set_inputs(held).unwrap();
    assert_eq!(split.machine().inputs(), held);
    let first = split.machine().game().driver.next_frame(0).unwrap();
    let blank = 245 * 2730 * 175_000_000_u64 / 42_954_545;
    let mut trace = Output::default();
    for tick in [8, 314_219, blank, blank + 1, first] {
        let piece = run(&mut split, tick);
        trace.frames.extend(piece.frames);
        trace.samples.extend(piece.samples);
    }
    assert_eq!(trace.frames.len(), 1);
    let (at, pixels) = &trace.frames[0];
    assert_eq!(*at, blank);
    assert_eq!(pixels.len(), 384 * 224);
    // The program leaves the text scroll at zero. The first dot shows
    // column 111 - 10 = 101, so the cell of column 104 begins at dot 3.
    assert_eq!(pixels[3], 0xfff8_0000);
    assert_ne!(pixels[4], pixels[3]);
    assert!(trace.samples.iter().any(|(_, s)| *s == [4096, 2048]));
    assert!(trace.samples.iter().any(|(_, s)| *s == [-4096, -2048]));
    assert_eq!(
        trace.samples.len() as u64,
        (first * 48_000 - 1) / 175_000_000
    );
    let mut whole = cps3_boot();
    whole.arcade_set_inputs(held).unwrap();
    assert_eq!(run(&mut whole, first), trace);
    let mut recovery = whole.slot();
    assert_eq!(
        whole.run_until(&mut Play, Time::arcade(u64::MAX), &mut recovery),
        RunOutcome::InvalidTarget
    );
    assert_eq!(whole.cut(), Time::arcade(first));
}

#[test]
fn cps3_refuses_a_pre_revision_identity_at_an_instruction_boundary() {
    use crate::{ArcadeMachine, drivers::cps3};
    use top_state::{Synced, file};

    // Recreate the diagnostic's former envelope, which omitted the CPU.
    // File checks its fingerprint, positional checks the schema first.
    let game = REGISTRY.game("cps3_test").unwrap();
    let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), &[][..]).unwrap();
    let cabinet = cps3::Cabinet::new(game, &regions, cps3::Saves::default(), None).unwrap();
    let params = cabinet.params;
    let mut legacy = params.identity();
    assert_eq!(
        legacy.continuations,
        &[top_arcade_cps3::Config::cpu_revisions()]
    );
    legacy.continuations = &[];
    legacy.fingerprint = 0xf7b3_906a_3317_90a9_0c48_0b48_ba23_c45f_u128.to_be_bytes();
    let mut synced = Synced::new(
        ArcadeMachine::Cps3(cabinet),
        NonZeroU64::new(2).unwrap(),
        &legacy,
    )
    .unwrap();
    synced.set_cut(Time::arcade(0));
    let mut old = System::<Arcade>::from_synced(synced);
    // After 88 instructions the diagnostic reaches an idle boundary.
    // The SH-2 chunk carries zero continuation keys at this cut.
    run(&mut old, 4_600);
    let ArcadeMachine::Cps3(board) = old.machine() else {
        unreachable!()
    };
    let cpu = board.board.cpu();
    assert_eq!(cpu.retired(), 88);
    assert!(cpu.state().pending_transfers().iter().all(Option::is_none));

    let mut scratch = old.state_scratch();
    let (size, count) = old.arcade_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = old.arcade_save_file(&mut bytes, &mut scratch, &[]).unwrap();
    let mut rewind = vec![0; old.arcade_positional_len()];
    old.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let mut live = cps3_boot();
    assert_eq!(
        live.arcade_load_file(&bytes[..len], &mut scratch, &mut Directory::new(count)),
        Err(file::Error::Identity("fingerprint"))
    );
    assert_eq!(
        live.arcade_decode(&rewind, &mut scratch),
        Err(StateError::Layout)
    );
    assert_eq!(live.cut(), Time::arcade(0));
}

#[test]
fn cps3_restore_pending_reset_and_partial_raster_in_file_and_positional_state() {
    let mut system = cps3_boot();
    run(&mut system, 8);
    system.arcade_reset().unwrap();
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let first = run(&mut system, 300_003);
    let mut image = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut image, &mut scratch).unwrap();
    let tail = run(&mut system, 3_000_000);
    let mut other = cps3_boot();
    other
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(other.cut(), Time::arcade(8));
    assert_eq!(run(&mut other, 300_003), first);
    assert_eq!(run(&mut other, 3_000_000), tail);
    system.arcade_decode(&image, &mut scratch).unwrap();
    assert_eq!(run(&mut system, 3_000_000), tail);
    assert_eq!(system.machine().frame_rgb(), other.machine().frame_rgb());
    assert_eq!(system.machine().nvram(), other.machine().nvram());
}

#[test]
fn model1_diagnostics_are_isolated_and_the_two_panels_are_distinct() {
    use crate::{ArcadeMachine, GameDef, RomSetDef, drivers::model1};
    static UNKNOWN: GameDef = GameDef {
        title: "Unknown panel",
        driver: &model1::DRIVER,
        set: &RomSetDef::empty("unknown"),
    };
    for set in [
        "vr",
        "vf",
        model1::RACING.set.set_name,
        model1::FIGHTING.set.set_name,
    ] {
        assert!(REGISTRY.set(set).is_none());
    }
    let layout = REGISTRY.resolve(model1::FIGHTING.set).unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    let start = |game| Arcade::from_game(game, &regions, &[255; 3], None, NonZeroU64::MIN);
    assert!(matches!(start(&model1::RACING), Err(StateError::Identity)));
    assert!(matches!(start(&UNKNOWN), Err(StateError::Identity)));
    let mut system = start(&model1::FIGHTING).unwrap();
    assert_eq!(
        system.arcade_set_driving_inputs(model1::REST),
        Err(StateError::InvalidScalar)
    );
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::START | Player::UP | Player::LEFT | 0x50;
    held.players[1].bits = Player::START | Player::DOWN | Player::RIGHT | 0x20;
    held.switches.bits = Switch::COIN2 | Switch::TEST | Switch::SERVICE1;
    system.arcade_set_inputs(held).unwrap();
    let ArcadeMachine::Model1(cabinet) = system.machine() else {
        panic!("wrong driver")
    };
    assert_eq!(cabinet.board.inputs().pressed, [0x3e, 0xa5, 0x52]);
    assert_eq!(system.machine().inputs(), held);
    assert_eq!(system.machine().eeprom().unwrap(), &[255; 128]);
    let (_, cache) = system.hash_tools();
    assert!(
        !cache
            .tree()
            .scalars
            .iter()
            .any(|(_, tag, _)| tag == b"AM1L")
    );
}

// Single-source pin assignments. The generated programs are independent of
// the catalogue. Test the region adapter with distinguishable TGP sockets.
fn model1_programs() -> crate::LoadedRegions {
    use crate::{LoadOp, RegionId, RomEntry, RomFlags, RomSetDef, Signature, drivers::model1};
    use alloc::boxed::Box;

    // Branch across the reset wrap, write the battery and set pen zero red.
    let main = [
        9, 0x80, 0xf4, 0x57, 0xf3, 0, 0, 0x40, 0, 0x1b, 0x80, 0xf4, 0x1f, 0x80, 0xf3, 0, 0, 0x90,
        0, 0,
    ];
    let programs: [(&str, RegionId, usize, &[u8]); 5] = [
        ("start", RegionId::MainCpu, 0xff_fff0, &[0x6a, 0x10]),
        ("main", RegionId::MainCpu, 0, &main),
        (
            "copro",
            RegionId::Other(1),
            0,
            &[1, 0, 0, 0x50, 1, 0, 0x60, 0xbd],
        ),
        (
            "first",
            RegionId::Other(3),
            0,
            &[2, 0, 0, 0x50, 1, 0, 0x60, 0xbd],
        ),
        (
            "second",
            RegionId::Other(4),
            0,
            &[3, 0, 0, 0x50, 1, 0, 0x60, 0xbd],
        ),
    ];
    let entries = programs.map(|(name, region, offset, bytes)| {
        let sig = Signature::of(bytes);
        RomEntry {
            name,
            region,
            offset,
            length: sig.length,
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        }
    });
    let set = Box::leak(Box::new(RomSetDef {
        entries: Box::leak(Box::new(entries)),
        ..*model1::RACING.set
    }));
    let members = programs.map(|(name, _, _, bytes)| (name, bytes));
    assemble_regions(&REGISTRY.resolve(set).unwrap(), &members[..]).unwrap()
}

#[test]
fn model1_five_programs_panel_frame_and_stereo_replay_across_slices() {
    use crate::{ArcadeMachine, drivers::model1};
    use top_arcade_model1::FRAME_TICKS;

    let regions = model1_programs();
    let mut system =
        Arcade::from_game(&model1::RACING, &regions, &[255; 3], None, NonZeroU64::MIN).unwrap();
    assert_eq!(system.machine().eeprom().unwrap(), &[0; 128]);
    let axes = [0x1f, 0x92, 0x4c];
    run(&mut system, 13);
    system.arcade_set_driving_inputs(axes).unwrap();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::BUTTONS | Player::START;
    held.switches.bits = Switch::COIN1;
    system.arcade_set_inputs(held).unwrap();
    run(&mut system, 1666);
    let ArcadeMachine::Model1(cabinet) = system.machine() else {
        panic!("wrong driver")
    };
    assert_eq!(cabinet.driving_inputs(), Some(axes));
    assert_eq!(cabinet.board.inputs().pressed, [0xf1, 0x31, 0]);
    assert_eq!(system.machine().inputs(), held);
    assert_eq!(system.machine().nvram()[0], 0x57);
    for (i, expected) in [1, 2, 2, 3, 3].into_iter().enumerate() {
        assert_eq!(cabinet.board.dsp(i).unwrap().registers().a, expected);
    }
    let mut scratch = system.state_scratch();
    let mut saved = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut saved, &mut scratch).unwrap();
    let whole = run(&mut system, FRAME_TICKS);
    assert_eq!(whole.samples[0].0, 1666);
    assert_eq!(whole.samples.len(), 834);
    assert_eq!(whole.frames.len(), 1);
    assert_eq!(whole.frames[0].0, FRAME_TICKS - 1);
    assert_eq!(whole.frames[0].1.len(), 496 * 384);
    assert_eq!(whole.frames[0].1.last(), Some(&0xffff_0000));
    system.arcade_decode(&saved, &mut scratch).unwrap();
    let mut split = run(&mut system, FRAME_TICKS - 1);
    assert!(split.frames.is_empty());
    let tail = run(&mut system, FRAME_TICKS);
    split.frames.extend(tail.frames);
    split.samples.extend(tail.samples);
    assert_eq!(whole, split);
}

// Re-sign the declared physical sockets with unique synthetic patterns.
// Keep the original continuation, reload and overlap wiring intact.
fn conversion_regions(name: &str) -> crate::LoadedRegions {
    use crate::{LoadOp, RomSetDef, Signature};
    use alloc::boxed::Box;
    let set = REGISTRY.game(name).unwrap().set;
    assert_eq!(set.archive_parent, Some("sf2ce"));
    let layout = REGISTRY.resolve(set).unwrap();
    let mut entries = set.entries.to_vec();
    let mut chips = Vec::new();
    let heads = entries
        .iter_mut()
        .filter(|e| !matches!(e.op, LoadOp::Continue | LoadOp::Reload));
    for (i, (head, load)) in heads.zip(layout.loads()).enumerate() {
        let n = u8::try_from(i + 1).unwrap();
        let size = load.signature.unwrap().length;
        let mut bytes = vec![n; size];
        bytes[1] = n + 32;
        bytes[size / 2..].fill(n + 64);
        let sig = Signature::of(&bytes);
        head.crc32 = sig.crc32;
        head.sha1 = sig.sha1;
        chips.push((head.name, bytes));
    }
    let fixture = Box::leak(Box::new(RomSetDef {
        entries: Box::leak(entries.into_boxed_slice()),
        ..*set
    }));
    let files = chips
        .iter()
        .map(|(name, data)| (*name, data.as_slice()))
        .collect::<Vec<_>>();
    assemble_regions(&REGISTRY.resolve(fixture).unwrap(), files.as_slice()).unwrap()
}

#[test]
fn cps1_sf2m7_and_sibling_socket_lanes_mirrors_and_overlays() {
    use crate::RegionId;
    for name in [
        "sf2m7", "sf2m4", "sf2m5", "sf2m6", "sf2yyc", "sf2koryu", "sf2hf", "sf2rb",
    ] {
        let regions = conversion_regions(name);
        let program = regions.get(RegionId::MainCpu).unwrap();
        match name {
            "sf2hf" => assert_eq!(&program[..2], &[33, 1]),
            "sf2rb" => assert_eq!(&program[..2], &[1, 33]),
            _ => assert_eq!(&program[..4], &[1, 2, 33, 34]),
        }
        let tail = &program[0x10_0000..];
        match name {
            "sf2m7" => {
                assert_eq!(&program[0x8_0000..0x8_0004], &[3, 4, 35, 36]);
                assert_eq!(&tail[..2], &[37, 5]);
            }
            "sf2yyc" => {
                assert_eq!(&tail[..2], &[3, 4]);
                assert_eq!(tail[..0x4_0000], tail[0x4_0000..]);
            }
            "sf2koryu" | "sf2m6" => {
                assert_eq!(&tail[..2], &[3, 4]);
                assert!(tail[0x4_0000..].iter().all(|&b| b == 0xff));
            }
            _ => assert_eq!(&tail[..2], &[35, 3]),
        }
        if name == "sf2m6" {
            let gfx = regions.get(RegionId::Graphics).unwrap();
            assert_eq!(&gfx[..8], &[8, 40, 9, 41, 72, 72, 73, 73]);
            assert_eq!(
                &gfx[0x40_0000..0x40_0008],
                &[78, 79, 80, 81, 14, 15, 16, 17]
            );
            assert_eq!(gfx[0x48_0000], 12);
            assert_eq!(regions.get(RegionId::Other(133)).unwrap()[0], 7);
        }
        let game = REGISTRY.game(name).unwrap();
        Arcade::from_game(game, &regions, &[255; 3], None, NonZeroU64::MIN).unwrap();
    }
}

mod midway;
