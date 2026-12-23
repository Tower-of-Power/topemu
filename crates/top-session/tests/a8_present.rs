// SPDX-License-Identifier: MPL-2.0
//! The PAL picture of a real XEGS field, and its isolation from the machine.

use core::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, System,
    a8::{A8, A8Ext, BoardProfile, Config, Model, RomImages, VideoStandard},
    av::{FieldWriter, FrameSink, PixelCode, SourceLine, SourceSpan},
};
use top_session::{A8Crop, A8PalPicture, a8_pal_colour};
use top_time::Time;

/// Give every scan line a background colour derived from VCOUNT, so that
/// neighbouring lines differ in hue at every sixteenth line.
fn program() -> RomImages {
    let code = [
        0x78, // SEI
        0xad, 0x0b, 0xd4, // $D801: LDA VCOUNT
        0x0a, // ASL
        0x8d, 0x0a, 0xd4, // STA WSYNC
        0x8d, 0x1a, 0xd0, // STA COLBK
        0x4c, 0x01, 0xd8, // JMP $D801
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

fn run(machine: &mut System<A8>, target: Time, output: &mut impl FrameSink) {
    let mut recovery = machine.slot();
    assert!(
        matches!(machine.run_a8_with_output(&mut Play, target, &mut recovery, output), RunOutcome::Reached(cut) if cut == target)
    );
}

fn hash(machine: &mut System<A8>) -> top_state::StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn presenting_a_pal_field_changes_no_machine_digest() {
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, VideoStandard::Pal, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    let mut machine = A8::power_on(config, program(), NonZeroU64::MIN).unwrap();
    let first = machine.a8_field_target().unwrap().target;
    run(&mut machine, first, &mut ());
    let target = machine.a8_field_target().unwrap();
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 1024];
    let mut codes = vec![PixelCode(0); 320 * 228];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    run(&mut machine, target.target, &mut writer);
    let field = machine.a8_finish_field(target, writer).unwrap();

    let video = field.digest().unwrap();
    let state = hash(&mut machine);
    let mut picture = A8PalPicture::default();
    assert!(picture.render(&field, A8Crop::FullRaster));
    let full = picture.frame().unwrap().pixels.to_vec();
    assert!(picture.render(&field, A8Crop::Active));
    let active = picture.frame().unwrap().pixels.to_vec();
    assert!(picture.render(&field, A8Crop::FullRaster));
    assert_eq!(picture.frame().unwrap().pixels, full);
    assert_eq!(field.digest(), Some(video));
    assert_eq!(hash(&mut machine), state);

    // Line mixing reached this picture: at colour clock 100, some line differs
    // from the unmixed colour of its own word. Column 200 of the raster is
    // column 132 of the active crop.
    let mixed = field
        .lines
        .iter()
        .filter(|line| (8..248).contains(&line.raster))
        .any(|line| {
            let span = field.spans[line.first_span as usize];
            let word = field.codes[span.first as usize + 100].0;
            let code = (((word >> 4) & 0xf0) | (word & 0x0f)).to_le_bytes()[0];
            let at = (usize::from(line.raster - 8) * 376 + 132) * 4;
            u32::from_ne_bytes(active[at..at + 4].try_into().unwrap()) != a8_pal_colour(code)
        });
    assert!(mixed);
}
