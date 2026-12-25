// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of small programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{FieldWriter, FrameSet, SourceLine, SourceSpan};
use top_cart::vb::Pak;
use top_core::{Play, RunOutcome};
use top_state::{StateHash, file::Directory};
use top_vip::{LEFT_END, RIGHT_END, RIGHT_START, display};

use super::*;
use crate::{VirtualBoyExt, bus::PAK_RAM, machine::Machine};

const FRAME: u64 = FRAME_CLOCKS as u64;
const DOTS: usize = WIDTH as usize * HEIGHT as usize;

/// `MOVEA value, r0, r5` and a store of `r5` at `disp[base]`.
fn poke(program: &mut Vec<u16>, base: u16, store: u16, disp: u16, value: u16) {
    program.extend([0xa0a0, value, store | base, disp]);
}

const HALF: u16 = 0xd4a0; // ST.H r5
const BYTE: u16 = 0xd0a0; // ST.B r5
const VIDEO: u16 = 4;
const SOUND: u16 = 10;

/// A pak image with this program at its start, and the reset vector.
fn rom(program: &[u16]) -> Box<[u8]> {
    let reset: &[u16] = &[0xbfe0, 0x0700, 0x181f]; // MOVHI 0x0700, r0, r31; JMP [r31]
    let mut rom = vec![0; 0x400].into_boxed_slice();
    for (at, code) in [(0, program), (0x3f0, reset)] {
        assert!(at + 2 * code.len() <= 0x3f0 || at == 0x3f0);
        for (pair, word) in rom[at..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_le_bytes());
        }
    }
    rom
}

/// Display on from frame 1. Then the program writes a counter to the left
/// frame buffer and its complement in half of the bits to the right one, over
/// and over in columns 0 to 255. The noise channel sounds.
fn moving_picture() -> Box<[u8]> {
    let mut program = vec![0xbc80, 0x0006, 0xbd40, 0x0100]; // MOVHI: r4 video, r10 sound
    for (disp, value) in [(0xf824, 0x20), (0xf826, 0x30), (0xf828, 0x18)] {
        poke(&mut program, VIDEO, HALF, disp, value); // BRTA, BRTB, BRTC
    }
    poke(
        &mut program,
        VIDEO,
        HALF,
        0xf822,
        display::DISP | display::SYNCE,
    );
    let noise = [
        (0x544, 0xf8),
        (0x548, 0xf0),
        (0x54c, 7),
        (0x550, 0xf0),
        (0x540, 0x80),
    ];
    for (disp, value) in noise {
        poke(&mut program, SOUND, BYTE, disp, value);
    }
    program.extend([
        // Loop, 22 bytes.
        0xb428, 0x3ffe, // ANDI 0x3ffe, r8, r1
        0xbc41, 0x0001, // MOVHI 1, r1, r2
        0xd501, 0x0000, // ST.H r8, 0[r1]
        0xb8e8, 0x5555, // XORI 0x5555, r8, r7
        0xd4e2, 0x0000, // ST.H r7, 0[r2]
        0x4502, // ADD 2, r8
        0x8bea, // BR loop
    ]);
    rom(&program)
}

/// Channel 1 plays a wave table: `high` steps at the top and the rest at
/// zero. The left side is louder than the right one.
fn tone(high: u16, frequency: u16) -> Box<[u8]> {
    let mut program = vec![0xbd40, 0x0100]; // MOVHI 0x0100, r0, r10
    for step in 0..high {
        poke(&mut program, SOUND, BYTE, 4 * step, 0x3f);
    }
    let [low, top] = frequency.to_le_bytes().map(u16::from);
    let channel = [
        (0x404, 0xf8),
        (0x408, low),
        (0x40c, top),
        (0x410, 0xf0),
        (0x400, 0x80),
    ];
    for (disp, value) in channel {
        poke(&mut program, SOUND, BYTE, disp, value);
    }
    program.push(0x6800); // HALT
    rom(&program)
}

fn power_on(rom: Box<[u8]>) -> System<VirtualBoy> {
    VirtualBoy::power_on(rom, None, NonZeroU64::MIN).unwrap()
}

fn run(system: &mut System<VirtualBoy>, clock: u64, sink: &mut impl FrameSink) {
    let mut recovery = system.slot();
    let target = Time::pcfx(clock * CLOCK);
    let outcome = system.run_vb_with_output(&mut Play, target, &mut recovery, sink);
    assert!(matches!(outcome, RunOutcome::Reached(at) if at == target));
}

fn hash(system: &mut System<VirtualBoy>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Room for exactly one frame.
struct Capture([(Vec<SourceLine>, Vec<SourceSpan>, Vec<PixelCode>); 2]);

impl Capture {
    fn new() -> Self {
        let rows = usize::from(HEIGHT);
        Self(core::array::from_fn(|_| {
            (
                vec![SourceLine::default(); rows],
                vec![SourceSpan::default(); rows],
                vec![PixelCode(0); DOTS],
            )
        }))
    }

    fn writer(&mut self) -> ViewWriter<'_, 2> {
        ViewWriter::new(
            self.0
                .each_mut()
                .map(|(lines, spans, codes)| FieldWriter::new(lines, spans, codes)),
        )
    }
}

struct Both<'a, 'b> {
    video: &'a mut ViewWriter<'b, 2>,
    pcm: &'a mut Vec<[i16; 2]>,
}

impl FrameSink for Both<'_, '_> {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("a picture without an eye");
    }

    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        self.video.view_span(view, origin, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        Pcm(self.pcm).pcm(batch);
    }
}

/// Sound only.
struct Pcm<'a>(&'a mut Vec<[i16; 2]>);

impl FrameSink for Pcm<'_> {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("a picture nobody asked for");
    }

    fn view_span(&mut self, _: ViewId, _: u64, _: Span, _: &[PixelCode]) {
        panic!("a picture nobody asked for");
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.0.len() as u64, "a gap in the sound");
        self.0.extend(batch.frames);
    }
}

/// What the video chip shows, column by column, without the machine's own
/// path to the kernel.
struct Shown {
    dots: [Vec<u32>; 2],
}

impl Shown {
    fn new() -> Self {
        let dark = SourceId::VbVip.pixel_tag();
        Self {
            dots: [vec![dark; DOTS], vec![dark; DOTS]],
        }
    }
}

impl Output for Shown {
    fn column(&mut self, column: &Column) {
        let dots = &mut self.dots[usize::from(column.right)];
        let rows = dots.chunks_exact_mut(usize::from(WIDTH));
        for (row, light) in rows.zip(column.light()) {
            row[usize::from(column.x)] = SourceId::VbVip.pixel_tag() | u32::from(light);
        }
    }
}

#[test]
fn each_eye_has_its_own_picture_and_every_frame_is_whole() {
    let mut system = power_on(moving_picture());
    let mut plain = Machine::new(Pak::new(moving_picture(), None, PAK_RAM).unwrap());
    let dark = SourceId::VbVip.pixel_tag();
    for index in 0..3 {
        let frame = system.vb_frame_target().unwrap();
        assert_eq!(frame.target.edge, (index + 1) * FRAME * CLOCK);
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        run(&mut system, (index + 1) * FRAME, &mut writer);
        let views = system.vb_finish_frame(frame, writer).unwrap();
        let mut shown = Shown::new();
        while plain.clock() < (index + 1) * FRAME {
            plain.step(&mut shown);
        }
        // Frame 0 starts before the program turns the display on. It has two
        // dark views.
        let lit = [0, 1].map(|eye| shown.dots[eye].iter().any(|dot| *dot != dark));
        assert_eq!(lit, [index != 0; 2]);
        assert_ne!(shown.dots[0] == shown.dots[1], index != 0);
        for ((view, dots), end) in views.iter().zip(&shown.dots).zip([LEFT_END, RIGHT_END]) {
            assert_eq!(view.source, SourceId::VbVip);
            assert_eq!(view.info.index, index);
            assert!(view.info.complete && view.info.aligned);
            assert_eq!(view.info.start, index * FRAME * CLOCK);
            assert_eq!(view.info.end, (index + 1) * FRAME * CLOCK);
            assert_eq!(view.lines.len(), usize::from(HEIGHT));
            let origin = (index * FRAME + u64::from(end)) * CLOCK;
            assert!(view.lines.iter().all(|line| line.origin == origin));
            assert!(
                view.codes
                    .iter()
                    .map(|code| code.0)
                    .eq(dots.iter().copied())
            );
        }
        assert!(FrameSet::new(&views).unwrap().digest().is_some());
    }
}

#[test]
fn a_frame_entered_in_the_middle_is_not_complete() {
    let mut system = power_on(moving_picture());
    run(&mut system, 200_000, &mut ());
    let frame = system.vb_frame_target().unwrap();
    let mut capture = Capture::new();
    let mut writer = capture.writer();
    run(&mut system, FRAME, &mut writer);
    let views = system.vb_finish_frame(frame, writer).unwrap();
    for view in &views {
        assert!(!view.info.complete && !view.info.aligned);
        assert_eq!(view.info.start, 200_000 * CLOCK);
    }
    assert!(views[0].lines.is_empty());
    assert_eq!(views[1].lines.len(), usize::from(HEIGHT));
    // The target of a frame that is over gives nothing.
    run(&mut system, FRAME + 1, &mut ());
    let mut capture = Capture::new();
    assert!(system.vb_finish_frame(frame, capture.writer()).is_none());
}

#[test]
fn columns_after_a_brightness_change_are_dark() {
    struct Rows(Vec<(bool, Vec<u16>)>);
    impl Output for Rows {
        fn eye(&mut self, eye: &Eye<'_>) {
            eye.rows(|y, row| {
                if y == 100 {
                    self.0.push((eye.right, row.to_vec()));
                }
            });
        }
    }
    let mut machine = Machine::new(Pak::new(rom(&[0x6800]), None, PAK_RAM).unwrap());
    let parts = machine.parts_mut();
    for at in (0..0x6000).step_by(2) {
        parts.write_half(at, 0xffff);
        parts.write_half(0x1_0000 + at, 0xffff);
    }
    parts.write_half(0x5_f824, 0x20); // BRTA
    parts.write_half(0x5_f822, display::DISP | display::SYNCE);
    let mut rows = Rows(Vec::new());
    let middle = FRAME + 310_000;
    while machine.clock() < middle {
        machine.step(&mut rows);
    }
    machine.parts_mut().write_half(0x5_f824, 0);
    while machine.clock() < 2 * FRAME {
        machine.step(&mut rows);
    }
    let [_, _, left, right] = &rows.0[..] else {
        panic!("{} eyes in two frames", rows.0.len());
    };
    assert!(!left.0 && left.1.iter().all(|light| *light == 0x20));
    assert!(right.0);
    for (x, light) in (0..).zip(&right.1) {
        let at = FRAME + u64::from(RIGHT_START + top_vip::column_clock(x));
        assert_eq!(*light, if at <= middle { 0x20 } else { 0 }, "column {x}");
    }
}

#[test]
fn output_does_not_depend_on_the_cuts() {
    let play = |cuts: &[u64]| {
        let mut system = power_on(moving_picture());
        let mut pcm = Vec::new();
        run(&mut system, FRAME, &mut Pcm(&mut pcm));
        let frame = system.vb_frame_target().unwrap();
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        for &cut in cuts.iter().chain([&(2 * FRAME)]) {
            let mut both = Both {
                video: &mut writer,
                pcm: &mut pcm,
            };
            run(&mut system, cut, &mut both);
            assert_eq!(system.vb_audio_position(), pcm.len() as u64);
        }
        let views = system.vb_finish_frame(frame, writer).unwrap();
        let digest = FrameSet::new(&views).unwrap().digest().unwrap();
        (digest, pcm, hash(&mut system))
    };
    let whole = play(&[]);
    // 48,000 frames a second and 50 display frames a second.
    assert_eq!(whole.1.len(), 2 * 960);
    assert!(whole.1.iter().any(|[left, right]| left != right));
    // Every clock around the start and the end of the left window, then a
    // step that shares no factor with anything.
    let mut cuts: Vec<u64> = (459_900..460_500).chain(559_900..560_100).collect();
    cuts.extend((0..23).map(|step| 560_100 + step * 9_973));
    assert_eq!(play(&cuts), whole);

    // Neither a sink without pixels nor a run without a sink changes the
    // machine.
    let mut system = power_on(moving_picture());
    run(&mut system, 500_000, &mut Pcm(&mut Vec::new()));
    let mut recovery = system.slot();
    let target = Time::pcfx(2 * FRAME * CLOCK);
    system.run_until(&mut Play, target, &mut recovery);
    assert_eq!(hash(&mut system), whole.2);
}

#[test]
fn a_file_saved_inside_a_window_continues_with_the_same_output() {
    // Runs to the end of frame 1, by way of a file at `cut`.
    let play = |cut: Option<u64>| {
        let mut system = power_on(moving_picture());
        let mut pcm = Vec::new();
        run(&mut system, FRAME, &mut Pcm(&mut pcm));
        let frame = system.vb_frame_target().unwrap();
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        if let Some(cut) = cut {
            let mut both = Both {
                video: &mut writer,
                pcm: &mut pcm,
            };
            run(&mut system, cut, &mut both);
            let mut scratch = system.state_scratch();
            let (bytes, entries) = system.vb_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; bytes];
            let length = system.vb_save_file(&mut file, &mut scratch).unwrap();
            system = power_on(moving_picture());
            system
                .vb_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
                .unwrap();
        }
        let mut both = Both {
            video: &mut writer,
            pcm: &mut pcm,
        };
        run(&mut system, 2 * FRAME, &mut both);
        let views = system.vb_finish_frame(frame, writer).unwrap();
        let digest = FrameSet::new(&views).unwrap().digest().unwrap();
        (digest, pcm, hash(&mut system))
    };
    let whole = play(None);
    for cut in [460_001, 512_345, 559_999, 560_000, 700_001] {
        assert_eq!(play(Some(cut)), whole, "saved at {cut}");
    }
}

/// The largest converter level of a program, left and right.
fn converter_peak(rom: Box<[u8]>, clocks: u64) -> [u16; 2] {
    struct Peak([u16; 2]);
    impl Output for Peak {
        fn sample(&mut self, sides: [u16; 2]) {
            for (peak, side) in self.0.iter_mut().zip(sides) {
                *peak = side.max(*peak);
            }
        }
    }
    let mut machine = Machine::new(Pak::new(rom, None, PAK_RAM).unwrap());
    let mut peak = Peak([0; 2]);
    while machine.clock() < clocks {
        machine.step(&mut peak);
    }
    peak.0
}

#[test]
fn a_steady_level_fades_with_the_time_constant_of_the_capacitor() {
    let clocks = 1_200_000;
    let mut system = power_on(tone(32, 0));
    let mut pcm = Vec::new();
    run(&mut system, clocks, &mut Pcm(&mut pcm));
    let level = converter_peak(tone(32, 0), clocks);
    assert!(level[0] > level[1] && level[1] > 0);
    for (side, level) in level.into_iter().enumerate() {
        let out: Vec<f64> = pcm.iter().map(|frame| f64::from(frame[side])).collect();
        let first = (0..out.len())
            .max_by(|a, b| out[*a].total_cmp(&out[*b]))
            .unwrap();
        // The first whole frame at the level. The capacitor took at most the
        // part of a frame before it.
        let full = 32.0 * f64::from(level);
        assert!((0.998 * full..=full + 1.0).contains(&out[first]));
        // 0.022 s are 1,056 frames.
        let ratio = out[first + 1_056] / out[first];
        assert!((ratio - (-1.0_f64).exp()).abs() < 0.001, "{ratio}");
    }
}

#[test]
fn a_square_wave_has_its_period_and_loses_its_mean() {
    // 248 chip clocks a step and 32 steps: 31,744 processor clocks.
    let clocks = 4_000_000;
    let mut system = power_on(tone(16, 1_800));
    let mut pcm = Vec::new();
    run(&mut system, clocks, &mut Pcm(&mut pcm));
    let rises = pcm
        .windows(2)
        .filter(|pair| pair[0][0] <= 0 && pair[1][0] > 0)
        .count() as u64;
    assert!(rises.abs_diff(clocks / 31_744) <= 1, "{rises}");
    // The last quarter is almost seven time constants after the start.
    let settled = &pcm[pcm.len() / 4 * 3..];
    let peak = |sign: i16| settled.iter().map(|frame| frame[0] * sign).max().unwrap();
    let (high, low) = (peak(1), peak(-1));
    assert!(high > 1_000 && high.abs_diff(low) < 100, "{high} {low}");
}

#[test]
fn a_level_and_a_charge_out_of_range_are_refused() {
    let sound = |held: u16, area: u32, charge: i64| Sound {
        held: [0, held],
        area: [area, 0],
        charge: [0, charge],
    };
    let full = i64::from(LEVEL_MAX) * UNIT;
    // Clock 1 is three parts into a frame of sound.
    assert!(sound(LEVEL_MAX, 3 * u32::from(LEVEL_MAX), full).valid(1));
    for refused in [
        sound(LEVEL_MAX + 1, 0, 0),
        sound(0, 3 * u32::from(LEVEL_MAX) + 1, 0),
        sound(0, 0, full + 1),
        sound(0, 0, -1),
    ] {
        assert!(!refused.valid(1), "{refused:?}");
    }
    // No area is open at the edge of a frame of sound.
    assert!(!sound(0, 1, 0).valid(1_250));
}

/// Counts what a tap is told and keeps the levels of each eye.
#[derive(Default)]
struct Told {
    passes: usize,
    blocks: usize,
    eyes: Vec<(bool, u8, Vec<u16>)>,
}

impl Tap for Told {
    const ORIGINS: bool = true;

    fn pass(&mut self, pair: u8, vip: &Vip) {
        assert_ne!(pair, vip.state().shown);
        self.passes += 1;
    }

    fn origins(&mut self, _: u8, _: bool, _: u8, _: &OriginBlock) {
        self.blocks += 1;
    }

    fn eye(&mut self, eye: &Eye<'_>) {
        let columns: Vec<_> = eye.columns().collect();
        let mut dots = Vec::new();
        for y in 0..HEIGHT {
            dots.extend(columns.iter().map(|c| c.light[usize::from(c.level(y))]));
        }
        self.eyes.push((eye.right, eye.pair, dots));
    }
}

#[test]
fn a_tap_changes_nothing() {
    let mut program = vec![0xbc80, 0x0006]; // MOVHI 6, r0, r4
    for (disp, value) in [(0xf824, 0x20), (0xf870, 1), (0xf842, 2)] {
        poke(&mut program, VIDEO, HALF, disp, value); // BRTA, BKCOL, XPEN
    }
    let on = display::DISP | display::SYNCE;
    poke(&mut program, VIDEO, HALF, 0xf822, on);
    program.push(0x6800); // HALT
    let program = rom(&program);
    let [mut plain, mut tapped] = [power_on(program.clone()), power_on(program)];
    let mut told = Told::default();
    let mut recovery = tapped.slot();
    let mut last = Vec::new();
    for index in 1..=4 {
        let frame = plain.vb_frame_target().unwrap();
        let [mut first, mut second] = [Capture::new(), Capture::new()];
        let mut writer = first.writer();
        run(&mut plain, index * FRAME, &mut writer);
        let views = plain.vb_finish_frame(frame, writer).unwrap();
        let mut writer = second.writer();
        let target = frame.target;
        let outcome =
            tapped.run_vb_tapped(&mut Play, target, &mut recovery, &mut writer, &mut told);
        assert!(matches!(outcome, RunOutcome::Reached(at) if at == target));
        let same = tapped.vb_finish_frame(frame, writer).unwrap();
        let digest = |views| FrameSet::new(views).unwrap().digest();
        assert_eq!(digest(&views), digest(&same));
        assert_eq!(hash(&mut plain), hash(&mut tapped));
        last = views[1].codes.iter().map(|code| code.0).collect();
    }
    // The last run ends on a frame edge, where a pass draws its first block.
    assert_eq!(told.passes, 4);
    assert_eq!(told.blocks, 2 * (28 * 3 + 1));
    assert_eq!(told.eyes.len(), 8);
    let (right, _, dots) = &told.eyes[7];
    assert!(*right && dots.iter().any(|&light| light != 0));
    let tag = SourceId::VbVip.pixel_tag();
    assert!(dots.iter().map(|&light| tag | u32::from(light)).eq(last));
}
