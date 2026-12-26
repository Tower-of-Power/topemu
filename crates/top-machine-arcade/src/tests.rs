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
