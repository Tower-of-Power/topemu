// SPDX-License-Identifier: MPL-2.0
//! Balanced with a renderer of the host against Accurate, which draws in
//! software. The renderers here are fakes, so this runs on every system.

use alloc::rc::Rc;
use core::cell::Cell;

use top_core::dc::{
    Declined, Drawn,
    graphics::{Canvas, Series, Snapshot},
};
use top_host_api::{
    DC_SH4, DcCommand, ExecutionReport, FamilyCommand, Rule, RuleSelector, WorkspaceCommand,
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
        (6, WAIT),
        (9, 0x0009_1423),
        (10, WAIT),
    ];
    looping(&stores, &words, &registers)
}

/// What a fake does with the frame of this number, from zero.
type Answer = fn(usize) -> Result<(), Declined>;

/// Draws like the software when `answer` lets it.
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
        let mut series = Series::for_snapshot(snapshot);
        let mut canvas = [Canvas::default()];
        let mut tiles = 0;
        while !series.deal(snapshot, &mut canvas).is_empty() {
            tiles += 1;
            canvas[0].draw(snapshot);
            series.collect_with(snapshot, &mut canvas, &mut |at, bytes| store(at, bytes));
        }
        Ok(Drawn {
            tiles,
            software_tiles: 1,
        })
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

const fn draws(_: usize) -> Result<(), Declined> {
    Ok(())
}

/// Accurate, and Balanced with a renderer that draws.
fn both() -> (DcSession, DcSession, Rc<Cell<usize>>) {
    let exact = boot(painting(), false);
    let mut play = boot(painting(), true);
    let asked = lend(&mut play, draws);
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
        if frame == 5 {
            Err(Declined::Lost("unplugged".into()))
        } else {
            Ok(())
        }
    });
    let device = DrawnBy::Device("fake".into());
    assert_eq!(play.take_renderer_news(), Some(device));
    assert_eq!(play.take_renderer_news(), None);
    same(&mut exact, &mut play, 10);
    assert_eq!(asked.get(), 6);
    let software = DrawnBy::Software("unplugged".into());
    assert_eq!(play.renderer(), Some(software.clone()));
    assert_eq!(play.take_renderer_news(), Some(software));
    same(&mut exact, &mut play, 1);
    assert_eq!(play.take_renderer_news(), None);
    assert_eq!(play.renderer_counts().unwrap().frames, 5);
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
            answer: draws,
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
