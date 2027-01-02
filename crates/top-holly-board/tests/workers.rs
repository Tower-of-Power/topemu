// SPDX-License-Identifier: MPL-2.0
//! The executor of a render (ADR-0068 §3.5) changes no byte of the video memory
//! and no state of the board.

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::thread;

use top_bus::work::{Job, Serial, Shuffled, Workers};
use top_holly::core_regs as reg;
use top_holly::render::Duration;
use top_holly_board::{BoardProfile, HollyBoard, SyntheticEndpoints, graphics};

/// The CORE registers and the 32-bit path to the video memory.
const CORE: u32 = 0xA05F_8000;
const VIDEO: u32 = 0xA500_0000;
/// The object lists, the region array and the picture, as offsets from the
/// start of the parameters.
const LISTS: u32 = 0x2000;
const REGIONS: u32 = 0x3000;
const PICTURE: u32 = 0x10_0000;

const END: u32 = 1 << 31;
/// Depth: greater passes.
const GREATER: u32 = 4 << 29;
const NO_FOG: u32 = 2 << 22;
/// Source times one, destination times nothing.
const REPLACE: u32 = 1 << 29 | NO_FOG;
/// Source times one, destination times one.
const ADD: u32 = 1 << 29 | 1 << 26 | NO_FOG;

/// Tiles in each direction.
const SIDE: u32 = 6;
/// The place in the region array of a second picture for the first tile. It is
/// in another job than the first one when a batch has several jobs.
const AGAIN: usize = 5;
/// Blue, which a translucent rectangle adds to everything.
const GLASS: u32 = 0x33;

/// The opaque colour of entry `n` of the region array.
const fn colour(n: u32) -> u32 {
    (n + 1) << 18
}

/// A display list under construction at `base` of the video memory.
struct Scene<'a> {
    board: &'a mut HollyBoard,
    endpoints: &'a mut SyntheticEndpoints,
    base: u32,
    parameters: u32,
    lists: u32,
}

impl Scene<'_> {
    fn store(&mut self, offset: u32, words: &[u32]) {
        for (at, &word) in (self.base + offset..).step_by(4).zip(words) {
            self.board.write32(VIDEO + at, word, self.endpoints);
        }
    }

    /// Stores a rectangle and an object list with nothing else. Returns the
    /// offset of the list.
    fn rectangle(&mut self, tsp: u32, [x, y, size]: [u32; 3], z: f32, colour: u32) -> u32 {
        let mut words = vec![GREATER, tsp, 0];
        for [x, y] in [[x, y], [x + size, y], [x + size, y + size], [x, y + size]] {
            let [x, y] = [x, y].map(|at| f32::from(u16::try_from(at).unwrap()));
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        let (parameters, list) = (self.parameters, self.lists);
        self.store(parameters, &words);
        self.store(list, &[0xA020_0000 | (parameters / 4), 0xF000_0000]);
        self.parameters += 4 * u32::try_from(words.len()).unwrap();
        self.lists += 8;
        list
    }
}

/// A board that is ready to draw tiles with a colour of their own under a common
/// glass, from a display list at `base`.
fn board(profile: BoardProfile, base: u32) -> (HollyBoard, SyntheticEndpoints) {
    let mut endpoints = SyntheticEndpoints::default();
    let mut board = HollyBoard::power_on(profile);
    let mut scene = Scene {
        board: &mut board,
        endpoints: &mut endpoints,
        base,
        parameters: 0,
        lists: LISTS,
    };
    // The background is the first block, at the address 0 of the parameters.
    let all = [0, 0, 32 * SIDE];
    scene.rectangle(REPLACE, all, 0.25, 0);
    let glass = scene.rectangle(ADD, all, 1.0, GLASS);
    let mut tiles: Vec<_> = (0..SIDE * SIDE).map(|n| [n % SIDE, n / SIDE]).collect();
    tiles.insert(AGAIN, [0, 0]);
    for (n, [x, y]) in (0..).zip(tiles) {
        let opaque = scene.rectangle(REPLACE, [32 * x, 32 * y, 32], 0.5, colour(n));
        let last = if n == SIDE * SIDE { END } else { 0 };
        let entry = [
            last | y << 8 | x << 2,
            base + opaque,
            END,
            base + glass,
            END,
            END,
        ];
        scene.store(REGIONS + 24 * n, &entry);
    }
    assert!(scene.parameters <= LISTS && scene.lists <= REGIONS);
    for (offset, value) in [
        (reg::SOFTRESET, 0),
        (reg::PARAM_BASE, base),
        (reg::REGION_BASE, base + REGIONS),
        (reg::FB_W_CTRL, 5),
        (reg::FB_W_LINESTRIDE, 160),
        (reg::FB_W_SOF1, base + PICTURE),
        (reg::FB_X_CLIP, 0x07FF_0000),
        (reg::FB_Y_CLIP, 0x03FF_0000),
        (reg::FPU_PARAM_CFG, 1 << 21),
        (reg::ISP_BACKGND_D, 0.25f32.to_bits()),
        (reg::ISP_BACKGND_T, 1 << 24),
    ] {
        board.write32(CORE + offset, value, &mut endpoints);
    }
    (board, endpoints)
}

/// Draws twice, because the canvases of the board keep the first picture, and
/// returns the video memory and the hash of the state.
fn drawn(profile: BoardProfile, base: u32, workers: &dyn Workers) -> (Vec<u8>, u64) {
    let (mut board, mut endpoints) = board(profile, base);
    for at in [PICTURE, 2 * PICTURE] {
        board.write32(CORE + reg::FB_W_SOF1, base + at, &mut endpoints);
        let duration = Duration {
            isp: 1,
            tsp: 2,
            video: 3,
        };
        assert!(board.execute_render(duration, &endpoints, workers));
        board.advance_render(3, &endpoints);
    }
    (board.vram().bytes().to_vec(), board.state_hash())
}

/// Counts the batches and the most jobs in one.
struct Counted<W> {
    inner: W,
    batches: AtomicUsize,
    most: AtomicUsize,
}

impl<W: Workers> Workers for Counted<W> {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches.fetch_add(1, Relaxed);
        self.most.fetch_max(jobs.len(), Relaxed);
        self.inner.run(jobs);
    }
}

/// Runs each job in a thread of its own.
struct Threads(usize);

impl Workers for Threads {
    fn width(&self) -> usize {
        self.0
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        thread::scope(|scope| {
            for job in jobs {
                scope.spawn(job);
            }
        });
    }
}

/// Draws with one executor and compares the result with the one of `Serial`.
fn compare(
    profile: BoardProfile,
    base: u32,
    expected: &(Vec<u8>, u64),
    inner: impl Workers,
    batches: usize,
) {
    let width = inner.width();
    let workers = Counted {
        inner,
        batches: AtomicUsize::new(0),
        most: AtomicUsize::new(0),
    };
    // The memory is too large to print.
    assert!(
        drawn(profile, base, &workers) == *expected,
        "width {width} at {base:#X}"
    );
    assert_eq!(workers.most.into_inner(), width);
    assert_eq!(workers.batches.into_inner(), 2 * batches, "width {width}");
}

#[test]
fn any_number_of_workers_gives_the_same_memory_and_state() {
    // NAOMI draws in the upper half, which the other board does not have.
    for (profile, base) in [
        (BoardProfile::ATOMISWAVE, 0),
        (BoardProfile::NAOMI, 0x0080_0000),
    ] {
        let expected = drawn(profile, base, &Serial);

        // The walk without jobs gives the same pictures.
        let (mut board, mut endpoints) = board(profile, base);
        let source = board.vram().bytes().to_vec();
        let mut plain = source.clone();
        for at in [PICTURE, 2 * PICTURE] {
            board.write32(CORE + reg::FB_W_SOF1, base + at, &mut endpoints);
            graphics::render(board.core(), &source, &mut plain, profile.vram);
        }
        assert!(plain == expected.0, "the walk without jobs at {base:#X}");

        // Every tile has its own colour, and the first one the later of its two.
        for n in 0..=SIDE * SIDE {
            let wanted = (colour(n) | GLASS).to_le_bytes();
            let pixels = expected.0.chunks_exact(4).filter(|&word| word == wanted);
            let tiles = if n == 0 { 0 } else { 2 };
            assert_eq!(pixels.count(), tiles * 32 * 32, "entry {n}");
        }

        // A job draws 4 tiles, and there are 37 entries.
        for (width, batches) in [(1, 10), (2, 5), (4, 3)] {
            let shuffled = Shuffled { seed: 5, width };
            compare(profile, base, &expected, shuffled, batches);
            compare(profile, base, &expected, Threads(width), batches);
        }
    }
}
