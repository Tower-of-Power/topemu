// SPDX-License-Identifier: MPL-2.0
//! Balanced with a renderer of the host against Accurate, which draws in
//! software. The renderers here are fakes, so this runs on every system.

use alloc::rc::Rc;
use core::cell::Cell;

use top_core::dc::{
    Declined, Drawn, RunJobs,
    graphics::{Canvas, Registers, Series, Snapshot, SubPixel},
};
use top_host_api::{
    DC_SH4, DcCommand, EnhancementClass, ExecutionReport, FamilyCommand, Rule, RuleSelector,
    WorkspaceCommand,
};

use super::blocks::{boot, looping, same};
use super::*;

const VRAM: u32 = 0xA500_0000;
const REGIONS: u32 = 0x2400;
const EMPTY: u32 = 1 << 31;
const LAST: u32 = 1 << 31;
/// Where the frame goes and where the display takes it from.
const FRAME: u32 = 0x10_0000;
/// Word of the background with its colour: the last corner of a flat polygon.
const COLOUR: u32 = 14;
/// Turns of the loop that waits between two renders.
const WAIT: u32 = 20_000;

/// Draws a background of two tiles again and again, with another colour each
/// time. A frame that is drawn wrongly, twice or not at all shows.
fn painting() -> Box<[u8]> {
    painting_every(WAIT)
}

/// One frame that stays on the screen.
fn still() -> Box<[u8]> {
    painting_every(100_000_000)
}

/// [`painting`], with this many turns between two renders.
fn painting_every(wait: u32) -> Box<[u8]> {
    let side = 64.0_f32.to_bits();
    let depth = 0.25_f32.to_bits();
    let background = [
        4 << 29,           // depth compare: greater
        1 << 29 | 2 << 22, // source times one, no fog
        0,
        0,
        0,
        depth,
        0,
        side,
        0,
        depth,
        0,
        side,
        side,
        depth,
        0,
    ];
    let regions = [0, LAST | 1 << 2]
        .into_iter()
        .flat_map(|tile| [tile, EMPTY, EMPTY, EMPTY, EMPTY, EMPTY]);
    let mut stores: Vec<_> = (VRAM..).step_by(4).zip(background).collect();
    stores.extend((VRAM + REGIONS..).step_by(4).zip(regions));
    stores.extend([
        (REGS + 0x008, 0),           // SOFTRESET
        (REGS + 0x020, 0),           // PARAM_BASE
        (REGS + 0x02C, REGIONS),     // REGION_BASE
        (REGS + 0x048, 1),           // FB_W_CTRL: RGB 565
        (REGS + 0x04C, 160),         // FB_W_LINESTRIDE
        (REGS + 0x050, FRAME),       // FB_R_SOF1
        (REGS + 0x060, FRAME),       // FB_W_SOF1
        (REGS + 0x068, 0x07FF_0000), // FB_X_CLIP
        (REGS + 0x06C, 0x03FF_0000), // FB_Y_CLIP
        (REGS + 0x07C, 1 << 21),     // FPU_PARAM_CFG
        (REGS + 0x088, depth),       // ISP_BACKGND_D
        (REGS + 0x08C, 1 << 24),     // ISP_BACKGND_T
    ]);
    let words = [
        0x339C, 0x2432, // loop: add r9, r3; mov.l r3, @r4
        0x2532, 0x4610, // mov.l r3, @r5; wait: dt r6
        0x8BFD, 0x66A3, // bf wait; mov r10, r6
        0xAFF8, 0x0009, // bra loop; nop
    ];
    let registers = [
        (3, 0),
        (4, VRAM + 4 * COLOUR),
        (5, REGS + 0x014), // STARTRENDER
        (6, wait),
        (9, 0x0009_1423),
        (10, wait),
    ];
    looping(&stores, &words, &registers)
}

/// What a fake does with the frame of this number, from zero.
type Answer = fn(usize) -> Result<(), Declined>;

/// Calls `store` like the software.
fn model(snapshot: &Snapshot<'_>, store: &mut dyn FnMut(usize, &[u8])) -> usize {
    let mut series = Series::for_snapshot(snapshot);
    let mut canvas = vec![Canvas::default()];
    let mut tiles = 0;
    while !series.deal(snapshot, &mut canvas).is_empty() {
        tiles += 1;
        canvas[0].draw(snapshot);
        series.collect_with(snapshot, &mut canvas, &mut |at, bytes| store(at, bytes));
    }
    tiles
}

/// Draws like the software when `answer` lets it. The parts of a pixel get
/// their numbers from 1 as colours.
struct Fake {
    answer: Answer,
    asked: Rc<Cell<usize>>,
}

impl FrameRenderer for Fake {
    fn name(&self) -> String {
        "fake".into()
    }

    fn render(
        &self,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<Drawn, Declined> {
        let frame = self.asked.replace(self.asked.get() + 1);
        (self.answer)(frame)?;
        Ok(Drawn {
            tiles: model(snapshot, store),
            software_tiles: 1,
        })
    }

    fn render_parts(
        &self,
        snapshot: &Snapshot<'_>,
        scale: u32,
        memories: &mut [Vec<u8>],
        _: &RunJobs<'_>,
    ) -> Result<(), Declined> {
        for ((number, memory), sub_pixel) in (1..).zip(memories).zip(SubPixel::all(scale)) {
            let snapshot = Snapshot {
                registers: Registers {
                    sub_pixel,
                    ..snapshot.registers
                },
                ..*snapshot
            };
            model(&snapshot, &mut |at, bytes| {
                for pixel in memory[at..at + bytes.len()].chunks_exact_mut(2) {
                    pixel.copy_from_slice(&[number, 0]);
                }
            });
        }
        Ok(())
    }
}

/// Gives the session a fake and returns how often it was asked.
fn lend(session: &mut DcSession, answer: Answer) -> Rc<Cell<usize>> {
    let asked = Rc::default();
    session.set_renderer(Ok(Box::new(Fake {
        answer,
        asked: Rc::clone(&asked),
    })));
    asked
}

const DRAWS: Answer = |_| Ok(());

/// Accurate, and Balanced with a renderer that draws.
fn both() -> (DcSession, DcSession, Rc<Cell<usize>>) {
    let exact = boot(painting(), false);
    let mut play = boot(painting(), true);
    let asked = lend(&mut play, DRAWS);
    (exact, play, asked)
}

fn ahead(session: &mut DcSession) {
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Heard(0, 0),
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(speculative, &mut out);
    assert_eq!(outcome, RunOutcome::FrameDone);
}

#[test]
fn a_renderer_draws_every_frame_of_the_same_machine() {
    let (mut exact, mut play, asked) = both();
    assert_eq!(play.renderer(), Some(DrawnBy::Device("fake".into())));
    assert_eq!(
        play.execution().unwrap().identity,
        ExecutionReport::EXACT.identity
    );
    same(&mut exact, &mut play, 4);
    let first = run(&mut exact).0;
    run(&mut play);
    same(&mut exact, &mut play, 2);
    let last = run(&mut exact).0;
    run(&mut play);
    // The frames are on the screen, and each has its own colour.
    assert_ne!(first.at(0, 0), last.at(0, 0));
    assert_eq!(last.at(64, 0), 0);
    let counts = play.renderer_counts().unwrap();
    assert!(counts.frames > 7, "{counts:?}");
    assert_eq!(
        counts,
        RendererCounts {
            frames: asked.get() as u64,
            declined: 0,
            tiles: 2 * counts.frames,
            software_tiles: counts.frames,
        }
    );
    // Accurate has none.
    play.set_play(false);
    assert_eq!((play.renderer(), play.renderer_counts()), (None, None));
    same(&mut exact, &mut play, 1);
    assert_eq!(asked.get() as u64, counts.frames);
}

#[test]
fn the_software_draws_a_declined_frame_and_the_next_one_is_offered_again() {
    let (mut exact, mut play, _) = both();
    let asked = lend(&mut play, |frame| {
        if frame % 2 == 0 {
            Err(Declined::Frame)
        } else {
            Ok(())
        }
    });
    same(&mut exact, &mut play, 6);
    let counts = play.renderer_counts().unwrap();
    assert_eq!(counts.frames + counts.declined, asked.get() as u64);
    assert!(counts.declined.abs_diff(counts.frames) <= 1, "{counts:?}");
    assert_eq!(play.renderer(), Some(DrawnBy::Device("fake".into())));
}

#[test]
fn a_lost_renderer_is_not_asked_again_and_says_so_once() {
    let (mut exact, mut play, _) = both();
    let asked = lend(&mut play, |frame| {
        if frame == 2 {
            Err(Declined::Lost("unplugged".into()))
        } else {
            Ok(())
        }
    });
    let device = DrawnBy::Device("fake".into());
    assert_eq!(play.take_renderer_news(), Some(device));
    assert_eq!(play.take_renderer_news(), None);
    same(&mut exact, &mut play, 5);
    assert_eq!(asked.get(), 3);
    let software = DrawnBy::Software("unplugged".into());
    assert_eq!(play.renderer(), Some(software.clone()));
    assert_eq!(play.take_renderer_news(), Some(software));
    same(&mut exact, &mut play, 1);
    assert_eq!(play.take_renderer_news(), None);
    assert_eq!(play.renderer_counts().unwrap().frames, 2);
}

#[test]
fn a_host_without_a_device_gives_its_reason() {
    let mut exact = boot(painting(), false);
    let mut play = boot(painting(), true);
    assert_eq!(play.take_renderer_news(), None);
    play.set_renderer(Err("no device".into()));
    let software = DrawnBy::Software("no device".into());
    assert_eq!(play.take_renderer_news(), Some(software));
    same(&mut exact, &mut play, 3);
    assert_eq!(play.renderer_counts().unwrap().frames, 0);
}

#[test]
fn a_state_goes_from_one_renderer_to_the_other() {
    let (mut exact, mut play, asked) = both();
    for context in [StateContext::File, StateContext::SameInstance] {
        same(&mut exact, &mut play, 2);
        let by_software = exact.save_bytes(context).unwrap();
        let by_device = play.save_bytes(context).unwrap();
        assert!(by_software == by_device, "the renderer is in the file");
        same(&mut exact, &mut play, 2);
        let later = exact.state_hash().unwrap();
        // Back to the cut, each with the state of the other.
        exact.load_bytes(context, &by_device).unwrap();
        play.load_bytes(context, &by_software).unwrap();
        same(&mut exact, &mut play, 2);
        assert_eq!(exact.state_hash().unwrap(), later);

        // The renderer changes at a cut.
        play.set_renderer(Err("off".into()));
        let before = asked.get();
        same(&mut exact, &mut play, 2);
        assert_eq!(asked.get(), before);
        play.set_renderer(Ok(Box::new(Fake {
            answer: DRAWS,
            asked: Rc::clone(&asked),
        })));
        same(&mut exact, &mut play, 2);
        assert!(asked.get() > before);
    }
}

#[test]
fn a_speculative_field_with_a_renderer_leaves_nothing_behind() {
    let (mut exact, mut play, asked) = both();
    same(&mut exact, &mut play, 3);
    let start = play.save_bytes(StateContext::SameInstance).unwrap();
    let before = asked.get();
    for _ in 0..3 {
        ahead(&mut play);
    }
    assert!(asked.get() > before);
    play.load_bytes(StateContext::SameInstance, &start).unwrap();
    same(&mut exact, &mut play, 3);

    // The device goes away in a field that is taken back.
    let start = play.save_bytes(StateContext::SameInstance).unwrap();
    lend(&mut play, |_| Err(Declined::Lost("gone".into())));
    ahead(&mut play);
    play.load_bytes(StateContext::SameInstance, &start).unwrap();
    assert_eq!(play.renderer(), Some(DrawnBy::Software("gone".into())));
    same(&mut exact, &mut play, 3);
}

/// A journal and an armed debugger use the reference loop, which draws in
/// software.
#[test]
fn watching_draws_in_software() {
    let journal = |session: &mut DcSession, frames| {
        let command = WorkspaceCommand::Family(FamilyCommand::Dc(DcCommand::MapleLog(frames)));
        command.apply(session.probe().unwrap()).unwrap();
    };
    let (mut exact, mut play, asked) = both();
    same(&mut exact, &mut play, 2);
    let before = asked.get();
    journal(&mut play, Some(8));
    same(&mut exact, &mut play, 2);
    journal(&mut play, None);
    // Nothing runs there.
    let rule = Rule {
        source: DC_SH4,
        selector: RuleSelector::Instruction { pc: 0xAC00_8000 },
    };
    let id = play.set_rule(rule).unwrap();
    same(&mut exact, &mut play, 2);
    assert_eq!(asked.get(), before);
    play.clear_rule(id).unwrap();
    same(&mut exact, &mut play, 2);
    assert!(asked.get() > before);
}

/// Runs both for `fields` fields. The machines are the same, and the pictures
/// may differ. Returns the last pictures.
fn same_machine(left: &mut DcSession, right: &mut DcSession, fields: usize) -> [Shown; 2] {
    let mut shown = None;
    for field in 0..fields {
        let (a, b) = (run(left), run(right));
        assert_eq!((a.1.0, a.1.1), (b.1.0, b.1.1), "sound of field {field}");
        assert_eq!(left.digests(), right.digests(), "field {field}");
        let hashes = [left.state_hash().unwrap(), right.state_hash().unwrap()];
        assert_eq!(hashes[0], hashes[1], "field {field}");
        shown = Some([a.0, b.0]);
    }
    shown.unwrap()
}

/// The tiles that [`painting`] draws.
const PAINTED: [usize; 2] = [64, 32];

/// Asserts that `large` is `native` with `scale` by `scale` pixels for each one,
/// and whether the painted ones show their parts.
#[track_caller]
fn enlarged(native: &Shown, large: &Shown, scale: usize, parts: bool) {
    assert_eq!(large.width, native.width * scale);
    assert_eq!(large.height, native.height * scale);
    for y in 0..large.height {
        for x in 0..large.width {
            let (column, row) = (x / scale, y / scale);
            let expected = if parts && column < PAINTED[0] && row < PAINTED[1] {
                let number = y % scale * scale + x % scale + 1;
                u32::try_from(number).unwrap() << 3
            } else {
                native.at(column, row)
            };
            assert_eq!(large.at(x, y), expected, "{x}, {y}");
        }
    }
}

/// Accurate, and Balanced with a renderer and a scale, both with one frame.
fn scaled(scale: u32) -> (DcSession, DcSession) {
    let exact = boot(still(), false);
    let mut play = boot(still(), true);
    lend(&mut play, DRAWS);
    play.set_internal_resolution(scale);
    (exact, play)
}

#[test]
fn a_scale_shows_the_parts_of_each_pixel_of_the_same_machine() {
    let (mut exact, mut play) = scaled(3);
    assert_eq!(play.internal_resolution(), 3);
    assert_eq!(play.av_info().max_width, 3 * MAX_WIDTH);
    let [native, large] = same_machine(&mut exact, &mut play, 3);
    enlarged(&native, &large, 3, true);
    let info = play.av_info();
    assert_eq!([info.width, info.height], [3 * 640, 3 * 480]);

    // It can change at any cut, and the next frame has parts again.
    play.set_internal_resolution(1);
    let info = play.av_info();
    assert_eq!([info.width, info.max_width], [3 * 640; 2], "still shown");
    let [native, small] = same_machine(&mut exact, &mut play, 1);
    assert_eq!(native, small);
    assert_eq!(play.av_info().max_width, MAX_WIDTH);
    play.set_internal_resolution(2);
    let [native, large] = same_machine(&mut exact, &mut play, 1);
    enlarged(&native, &large, 2, false);

    // Accurate has no renderer, so it has no scale.
    play.set_play(false);
    assert_eq!(play.internal_resolution(), 1);
    let [native, small] = same_machine(&mut exact, &mut play, 1);
    assert_eq!(native, small);
}

#[test]
fn a_scale_changes_no_byte_of_a_machine_that_draws_all_the_time() {
    let (mut exact, mut play, _) = both();
    play.set_internal_resolution(2);
    let [native, large] = same_machine(&mut exact, &mut play, 6);
    assert_eq!(large.width, 2 * native.width);
    let context = StateContext::File;
    let files = [&exact, &play].map(|session| session.save_bytes(context).unwrap());
    assert!(files[0] == files[1], "the scale is in the file");
}

#[test]
fn the_parts_do_not_follow_a_state() {
    for fields_ahead in 0..2 {
        let (mut exact, mut play) = scaled(2);
        let [native, large] = same_machine(&mut exact, &mut play, 3);
        enlarged(&native, &large, 2, true);
        let context = StateContext::SameInstance;
        let start = play.save_bytes(context).unwrap();
        for _ in 0..fields_ahead {
            ahead(&mut play);
        }
        play.load_bytes(context, &start).unwrap();
        let [native, large] = same_machine(&mut exact, &mut play, 2);
        enlarged(&native, &large, 2, false);
    }
}

#[test]
fn a_scale_ends_with_the_renderer() {
    let (mut exact, mut play, _) = both();
    lend(&mut play, |frame| {
        if frame == 2 {
            Err(Declined::Lost("unplugged".into()))
        } else {
            Ok(())
        }
    });
    play.set_internal_resolution(4);
    assert_eq!(play.internal_resolution(), 4);
    let [native, small] = same_machine(&mut exact, &mut play, 5);
    assert_eq!(play.internal_resolution(), 1);
    assert_eq!(native, small);
    assert_eq!(play.integrity(), IntegrityReport::default());
}

#[test]
fn the_report_names_the_scale() {
    let mut play = boot(painting(), true);
    // No renderer to scale.
    play.set_internal_resolution(2);
    assert_eq!(play.internal_resolution(), 1);
    lend(&mut play, DRAWS);
    assert_eq!(play.integrity(), IntegrityReport::default());
    play.set_internal_resolution(2);
    let report = play.integrity();
    assert_eq!(
        report.options,
        [(String::from(INTERNAL_RESOLUTION_KEY), String::from("2x"))]
    );
    assert_eq!(
        report.enhancements,
        [EnhancementClass::InformedPresentation]
    );
    // The memories have a limit whatever the host asks for.
    play.set_internal_resolution(u32::MAX);
    assert_eq!(play.internal_resolution(), top_core::dc::MAX_SCALE);
}
