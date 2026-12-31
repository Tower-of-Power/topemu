// SPDX-License-Identifier: MPL-2.0
//! Who draws a render: neither the executor of a run (ADR-0068 §3.5) nor
//! another renderer (ADR-0096) changes anything that the program or a saved
//! state can see.
mod common;

use core::cell::Cell;
use core::num::NonZeroU64;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use common::{CORE, CORE_REGS, Program};
use top_bus::work::{Job, Shuffled, Workers};
use top_core::{Exec, Play, RunOutcome, System, WithWorkers};
use top_dc::ConsoleProfile;
use top_machine_dc::run::{RunSinks, TrafficLog};
use top_machine_dc::{Dc, DcBlockRunner, DcExt, Declined, Drawn, FrameRenderer};
use top_pvr2::scene::Snapshot;
use top_pvr2::series::{Canvas, Series};
use top_state::Scratch;
use top_time::Time;

/// The display list in the boot ROM, and its parts in texture memory.
const IMAGE: usize = 0x1_0000;
const LISTS: usize = 0x2000;
const REGIONS: usize = 0x2400;
const IMAGE_LEN: usize = 0x2C00;
/// After the render has started.
const END: u64 = 400_000 * CORE;

const EMPTY: u32 = 1 << 31;
const LAST: u32 = 1 << 31;
const NO_FOG: u32 = 2 << 22;
const GREATER: u32 = 4 << 29;
/// Source times one, destination times nothing.
const REPLACE: u32 = 1 << 29 | NO_FOG;
/// Source times one, destination times one.
const ADD: u32 = 1 << 29 | 1 << 26 | NO_FOG;

/// Tiles in each direction.
const SIDE: u32 = 8;
/// The place in the region array of a second picture for the first tile. It is
/// in another job than the first one when a batch has several jobs.
const AGAIN: usize = 5;

/// Blue, which a translucent rectangle adds to everything.
const GLASS: u32 = 0x33;

/// The opaque colour of entry `n` of the region array.
const fn colour(n: u32) -> u32 {
    (n + 1) << 16
}

/// A display list under construction.
struct Image {
    words: Vec<u32>,
    parameters: usize,
    lists: usize,
}

impl Image {
    /// Stores a rectangle.
    fn block(&mut self, tsp: u32, [x0, y0, x1, y1]: [u32; 4], z: f32, colour: u32) -> u32 {
        let start = self.parameters;
        let mut words = vec![GREATER, tsp, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            let [x, y] = [x, y].map(|at| f32::from(u16::try_from(at).unwrap()));
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        self.parameters += words.len();
        self.words[start..self.parameters].copy_from_slice(&words);
        u32::try_from(start).unwrap()
    }

    /// Stores a list of one rectangle and returns its address.
    fn list(&mut self, block: u32) -> u32 {
        let start = self.lists;
        self.words[start..start + 2].copy_from_slice(&[0xA020_0000 | block, 0xF000_0000]);
        self.lists += 2;
        u32::try_from(4 * start).unwrap()
    }
}

/// A picture of 64 tiles, each with its own colour under a common glass.
fn image() -> Vec<u32> {
    let mut image = Image {
        words: vec![0; IMAGE_LEN / 4],
        parameters: 0,
        lists: LISTS / 4,
    };
    let whole = [0, 0, 32 * SIDE, 32 * SIDE];
    image.block(REPLACE, whole, 0.25, 0);
    let glass = image.block(ADD, whole, 1.0, GLASS);
    let glass = image.list(glass);
    let mut tiles: Vec<_> = (0..SIDE * SIDE).map(|n| [n % SIDE, n / SIDE]).collect();
    tiles.insert(AGAIN, [0, 0]);
    let mut at = REGIONS / 4;
    for (n, [x, y]) in (0..).zip(&tiles) {
        let area = [32 * x, 32 * y, 32 * x + 32, 32 * y + 32];
        let block = image.block(REPLACE, area, 0.5, colour(n));
        let opaque = image.list(block);
        let last = if n == SIDE * SIDE { LAST } else { 0 };
        let entry = [last | y << 8 | x << 2, opaque, EMPTY, glass, EMPTY, EMPTY];
        image.words[at..at + 6].copy_from_slice(&entry);
        at += 6;
    }
    assert!(4 * image.parameters <= LISTS && 4 * image.lists <= REGIONS);
    image.words
}

/// Copies the display list to texture memory and starts a render.
fn drawing() -> Program {
    let mut program = Program::new();
    program.data(IMAGE, &image());
    let words = u32::try_from(IMAGE_LEN / 4).unwrap();
    program
        .set(2, 0xA001_0000)
        .set(3, 0xA500_0000)
        .set(4, words);
    // mov.l @r2+,r0; mov.l r0,@r3; add #4,r3; dt r4; bf to the start
    program.code(&[0x6026, 0x2302, 0x7304, 0x4410, 0x8BFA]);
    program.store(&[
        (CORE_REGS + 0x008, 0),                 // SOFTRESET
        (CORE_REGS + 0x020, 0),                 // PARAM_BASE
        (CORE_REGS + 0x02C, 0x2400),            // REGION_BASE
        (CORE_REGS + 0x048, 5),                 // FB_W_CTRL
        (CORE_REGS + 0x04C, 160),               // FB_W_LINESTRIDE
        (CORE_REGS + 0x060, 0x10_0000),         // FB_W_SOF1
        (CORE_REGS + 0x068, 0x07FF_0000),       // FB_X_CLIP
        (CORE_REGS + 0x06C, 0x03FF_0000),       // FB_Y_CLIP
        (CORE_REGS + 0x07C, 1 << 21),           // FPU_PARAM_CFG
        (CORE_REGS + 0x088, 0.25f32.to_bits()), // ISP_BACKGND_D
        (CORE_REGS + 0x08C, 1 << 24),           // ISP_BACKGND_T
        (CORE_REGS + 0x014, 1),                 // STARTRENDER
    ]);
    program.halt();
    program
}

/// The state file and the texture memory after a run.
fn drawn(exec: &mut impl Exec<Obs = top_core::Silent>) -> (Vec<u8>, Vec<u32>) {
    let setup = drawing().setup(ConsoleProfile::default());
    let mut system = Dc::power_on(setup, NonZeroU64::MIN).unwrap();
    let mut recovery = system.slot();
    let target = Time::dc(END);
    let outcome = system.run_dc_with_output(exec, target, &mut recovery, &mut ());
    assert_eq!(outcome, RunOutcome::Reached(target));
    seen(&system)
}

/// The state file and the texture memory at the cut.
fn seen(system: &System<Dc>) -> (Vec<u8>, Vec<u32>) {
    let mut scratch = Scratch::new(system.machine().scalars());
    let (size, _) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    let texture = system.machine().texture_memory().chunks_exact(4);
    let texture = texture.map(|word| u32::from_le_bytes(word.try_into().unwrap()));
    (file, texture.collect())
}

/// Counts the batches and the most jobs in one.
struct Counted {
    inner: Shuffled,
    batches: AtomicUsize,
    most: AtomicUsize,
}

impl Workers for Counted {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches.fetch_add(1, Relaxed);
        self.most.fetch_max(jobs.len(), Relaxed);
        self.inner.run(jobs);
    }
}

#[test]
fn any_number_of_jobs_in_any_order_gives_the_same_state() {
    let expected = drawn(&mut Play);
    // Every tile has its own colour, and the first one the later of its two.
    let pixels = |n| {
        let wanted = colour(n) | GLASS;
        expected.1.iter().filter(|&&word| word == wanted).count()
    };
    for n in 0..=SIDE * SIDE {
        assert_eq!(pixels(n), if n == 0 { 0 } else { 32 * 32 }, "entry {n}");
    }
    for (width, batches) in [(1, 17), (2, 9), (16, 2)] {
        let workers = Counted {
            inner: Shuffled { seed: 5, width },
            batches: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        };
        let mut exec = WithWorkers {
            exec: Play,
            workers: &workers,
        };
        assert!(drawn(&mut exec) == expected, "width {width}");
        assert_eq!(workers.most.into_inner(), width);
        assert_eq!(workers.batches.into_inner(), batches, "width {width}");
    }
}

/// A renderer that draws like the machine, or declines every frame.
struct Fake {
    answer: Option<Declined>,
    frames: Cell<usize>,
    stores: Cell<usize>,
}

impl Fake {
    fn new(answer: Option<Declined>) -> Self {
        Self {
            answer,
            frames: Cell::new(0),
            stores: Cell::new(0),
        }
    }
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
        self.frames.set(self.frames.get() + 1);
        if let Some(declined) = &self.answer {
            return Err(declined.clone());
        }
        let mut series = Series::for_snapshot(snapshot);
        let mut canvas = vec![Canvas::default()];
        let mut tiles = 0;
        while !series.deal(snapshot, &mut canvas).is_empty() {
            tiles += 1;
            canvas[0].draw(snapshot);
            series.collect_with(snapshot, &mut canvas, &mut |at, bytes| {
                self.stores.set(self.stores.get() + 1);
                store(at, bytes);
            });
        }
        Ok(Drawn {
            tiles,
            software_tiles: 0,
        })
    }
}

/// Like [`drawn`], with the block engine and a renderer.
fn drawn_by(renderer: &dyn FrameRenderer, traffic: bool) -> (Vec<u8>, Vec<u32>) {
    let setup = drawing().setup(ConsoleProfile::default());
    let mut system = Dc::power_on(setup, NonZeroU64::MIN).unwrap();
    let mut recovery = system.slot();
    let target = Time::dc(END);
    let mut log = TrafficLog::default();
    log.history.gdrom.reset(1);
    let sinks = RunSinks {
        frame: &mut (),
        aux: None::<&mut ()>,
        traffic: traffic.then_some(&mut log),
    };
    let mut blocks = DcBlockRunner::default();
    let outcome = system.run_dc_blocks(
        &mut Play,
        target,
        &mut recovery,
        sinks,
        &mut blocks,
        Some(renderer),
    );
    assert_eq!(outcome, RunOutcome::Reached(target));
    seen(&system)
}

/// Crate note 20.
#[test]
fn another_renderer_gets_each_frame_and_gives_the_same_state() {
    let expected = drawn(&mut Play);
    let equal = Fake::new(None);
    assert!(drawn_by(&equal, false) == expected, "another picture");
    assert_eq!(equal.frames.get(), 1);
    assert!(equal.stores.get() > 0);

    for answer in [Declined::Frame, Declined::Lost("gone".into())] {
        let fake = Fake::new(Some(answer));
        assert!(drawn_by(&fake, false) == expected, "{:?}", fake.answer);
        assert_eq!(fake.frames.get(), 1);
    }
}

/// The reference loop of a run with a journal draws in software.
#[test]
fn a_run_with_a_journal_does_not_ask_the_renderer() {
    let fake = Fake::new(None);
    assert!(drawn_by(&fake, true) == drawn(&mut Play), "another picture");
    assert_eq!(fake.frames.get(), 0);
}
