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
