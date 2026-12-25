// SPDX-License-Identifier: MPL-2.0
//! The PAL picture of a real XEGS field, and its isolation from the machine.

use core::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, System,
    a8::{A8, A8Ext, BoardProfile, Config, Model, RomImages, VideoStandard},
    av::{Field, FieldWriter, FrameSink, PixelCode, SourceId, SourceLine, SourceSpan},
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

fn system(instance: u64) -> System<A8> {
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, VideoStandard::Pal, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    A8::power_on(config, program(), NonZeroU64::new(instance).unwrap()).unwrap()
}

/// Caller-owned storage for one captured field.
struct Arenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Arenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 320],
            spans: vec![SourceSpan::default(); 1024],
            codes: vec![PixelCode(0); 320 * 228],
        }
    }

    /// Run `machine` to its next field cut and capture that field.
    fn capture(&mut self, machine: &mut System<A8>) -> Field<'_> {
        let target = machine.a8_field_target().unwrap();
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        run(machine, target.target, &mut writer);
        machine.a8_finish_field(target, writer).unwrap()
    }
}

/// The colour code the program leaves in COLBK for a visible raster line: the
/// VCOUNT of the previous line, shifted left.
fn background(raster: u16) -> u8 {
    ((raster - 1) & 0xfe).to_le_bytes()[0]
}

/// Check a visible line's native words, then its rendered pixels at colour
/// clock 100, against the colour code the program wrote.
fn check_lines(field: &Field<'_>, picture: &A8PalPicture, left: usize, top: u16) {
    let frame = picture.frame().unwrap();
    let pixel = |column: usize, raster: u16| {
        let at = usize::from(raster - top) * frame.pitch as usize + (column - left) * 4;
        u32::from_ne_bytes(frame.pixels[at..at + 4].try_into().unwrap())
    };
    let mut checked = 0;
    let mut mixed = 0;
    for line in field.lines {
        let raster = line.raster;
        if !(8..248).contains(&raster) {
            continue;
        }
        let code = background(raster);
        // The native stream holds the written code itself on both halves. The
        // next write lands after colour clock 200.
        let luma = u32::from(code & 15);
        let word = SourceId::A8Gtia.pixel_tag() | u32::from(code >> 4) << 8 | luma << 4 | luma;
        let first = field.spans[line.first_span as usize].first as usize;
        assert!(
            field.codes[first + 34..first + 200]
                .iter()
                .all(|native| native.0 == word),
            "raster {raster}"
        );
        // Only a hue step from the line above changes the presented colour.
        // Above raster 8 the picture is blank.
        let steps = raster > 8 && background(raster - 1) >> 4 != code >> 4;
        for column in [200, 201] {
            assert_eq!(
                pixel(column, raster) != a8_pal_colour(code),
                steps,
                "raster {raster}"
            );
        }
        checked += 1;
        mixed += u32::from(steps);
    }
    assert_eq!((checked, mixed), (240, 15));
    // Code $10 under $0E, then $20 under $1E, worked out from GTIA note 30.
    assert_eq!(a8_pal_colour(0x10), 0x00_0a_00);
    assert_eq!(pixel(200, 17), 0x00_00_00);
    assert_eq!(a8_pal_colour(0x20), 0x10_00_00);
    assert_eq!(pixel(200, 33), 0x03_02_00);
}

#[test]
fn presenting_a_pal_field_changes_no_machine_digest() {
    let mut presented = system(1);
    let mut control = system(2);
    for machine in [&mut presented, &mut control] {
        let first = machine.a8_field_target().unwrap().target;
        run(machine, first, &mut ());
    }

    let (mut arenas, mut control_arenas) = (Arenas::new(), Arenas::new());
    let field = arenas.capture(&mut presented);
    let twin = control_arenas.capture(&mut control);
    assert!(field.digest().is_some());
    assert_eq!(field.digest(), twin.digest());

    // Only one machine's field is presented.
    let mut picture = A8PalPicture::default();
    assert!(picture.render(&field, A8Crop::FullRaster));
    check_lines(&field, &picture, 0, 0);
    assert!(picture.render(&field, A8Crop::Active));
    check_lines(&field, &picture, 88, 8);
    assert!(picture.render(&field, A8Crop::Overscan));
    check_lines(&field, &picture, 68, 8);

    let (mut arenas, mut control_arenas) = (Arenas::new(), Arenas::new());
    let field = arenas.capture(&mut presented);
    let twin = control_arenas.capture(&mut control);
    assert!(field.digest().is_some());
    assert_eq!(field.digest(), twin.digest());
    assert_eq!(hash(&mut presented), hash(&mut control));
}
