// SPDX-License-Identifier: MPL-2.0
use crate::{
    Arcade, ArcadeExt, BoardId, CabinetInput, CabinetSwitches as Switch, PlayerInput as Player,
    REGISTRY, Sink, assemble_regions, test_board,
};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{Play, RunOutcome, System};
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
struct Output {
    frames: Vec<(u64, Vec<u32>)>,
    samples: Vec<(u64, [i16; 2])>,
}
impl Sink for Output {
    fn frame(&mut self, tick: u64, pixels: &[u32]) {
        self.frames.push((tick, pixels.to_vec()));
    }
    fn audio(&mut self, tick: u64, sample: [i16; 2]) {
        self.samples.push((tick, sample));
    }
}

fn run(system: &mut System<Arcade>, until: u64) -> Output {
    let mut output = Output::default();
    let target = Time::arcade(until);
    let mut slot = system.slot();
    assert_eq!(
        system.run_arcade_with_output(&mut Play, target, &mut slot, &mut output),
        RunOutcome::Reached(target)
    );
    assert_eq!(system.machine().now(), target);
    output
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
