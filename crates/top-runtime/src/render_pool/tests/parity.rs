// SPDX-License-Identifier: MPL-2.0
//! A machine that draws on late threads is the machine that draws on one
//! (ADR-0068 §3.5).
//!
//! A program of our own turns a cube on a Dreamcast: a new render in every
//! vertical blank, 32 tiles each. The same fields run in place, on the pool of
//! the process, and on pools whose jobs come late. After every field the
//! picture, its digests and the state hash have to agree.

use std::{
    array,
    num::NonZeroU64,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use top_core::{
    dc::{Cable, ConsoleProfile, DiscSet},
    work::{Job, Serial, Workers},
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    RunOutcome, StateContext, VideoOut,
};
use top_session::{DcSession, FrameDigests};
use top_time::civil::CivilTime;

use super::super::{Pool, render_pool};

const FIELDS: usize = 8;
/// The first fields set the video mode and wait for the first render.
const SETTLED: usize = 4;

// The scene. Each image has a region array, two lists and its parameters.
const IMAGES: usize = 8;
/// Bytes of an image in texture memory.
const STRIDE: usize = 0x800;
const LISTS: usize = 0x300;
const PARAMETERS: usize = 0x340;
/// The background follows the images.
const BACKGROUND: usize = IMAGES * STRIDE;
/// The picture is 8 tiles wide and 4 high.
const COLUMNS: usize = 8;
const TILES: usize = 32;

/// Bit 31 marks the last region and an empty list.
const LAST: u32 = 1 << 31;
const EMPTY: u32 = 1 << 31;
const LIST_END: u32 = 0xF000_0000;
/// One triangle or one rectangle, with a colour in each vertex.
const TRIANGLE: u32 = 0x8020_0000;
const RECTANGLE: u32 = 0xA020_0000;
const GREATER: u32 = 4 << 29;
const GOURAUD: u32 = 1 << 23;
const NO_FOG: u32 = 2 << 22;
/// Source times one, destination times nothing.
const REPLACE: u32 = 1 << 29 | NO_FOG;
/// Source times one, destination times one.
const ADD: u32 = 1 << 29 | 1 << 26 | NO_FOG;

/// Place on the screen, nearness and colour.
type Vertex = ([f32; 3], u32);

/// Bits 0, 1 and 2 of the number of a corner are its x, y and z.
const FACES: [[usize; 4]; 6] = [
    [0, 1, 3, 2],
    [4, 5, 7, 6],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 2, 6, 4],
    [1, 3, 7, 5],
];
const COLOURS: [u32; 8] = [
    0x00F8_2020,
    0x0020_F820,
    0x0020_20F8,
    0x00F8_F820,
    0x00F8_20F8,
    0x0020_F8F8,
    0x00F8_F8F8,
    0x0040_4040,
];
/// It stands still and cuts through the cube.
const BLADE: [Vertex; 3] = [
    ([20.0, 10.0, 0.4], 0x00F8_8000),
    ([236.0, 40.0, 0.6], 0x0000_80F8),
    ([60.0, 120.0, 0.7], 0x0080_F800),
];
/// It adds its colour to everything behind it.
const GLASS: [Vertex; 4] = [
    ([60.0, 20.0, 1.0], 0x0000_3030),
    ([196.0, 20.0, 1.0], 0x0000_3030),
    ([196.0, 108.0, 1.0], 0x0000_3030),
    ([60.0, 108.0, 1.0], 0x0000_3030),
];
const SKY: [Vertex; 3] = [
    ([0.0, 0.0, 0.25], 0x0000_0040),
    ([512.0, 0.0, 0.25], 0x0040_0040),
    ([0.0, 256.0, 0.25], 0x0000_4040),
];

fn word(value: usize) -> u32 {
    u32::try_from(value).unwrap()
}

/// The corners of the cube after some turns of about 16 degrees.
fn corners(turns: usize) -> [Vertex; 8] {
    let (mut cos, mut sin) = (1.0_f32, 0.0_f32);
    for _ in 0..turns {
        (cos, sin) = (cos * 0.96 - sin * 0.28, sin * 0.96 + cos * 0.28);
    }
    array::from_fn(|corner| {
        let [side, up, front] = [1, 2, 4].map(|bit| if corner & bit == 0 { -1.0_f32 } else { 1.0 });
        let across = side * cos - front * sin;
        let depth = side * sin + front * cos;
        // The camera looks down on it, from four units away.
        let down = up * 0.8 - depth * 0.6;
        let distance = up * 0.6 + depth * 0.8 + 4.0;
        let place = [
            128.0 + 80.0 * across / distance,
            64.0 + 80.0 * down / distance,
            2.0 / distance,
        ];
        (place, COLOURS[corner])
    })
}

/// Parameters of one object.
fn object(isp: u32, tsp: u32, vertices: &[Vertex]) -> Vec<u32> {
    let mut words = vec![isp, tsp, 0];
    for &(place, colour) in vertices {
        words.extend(place.map(f32::to_bits));
        words.push(colour);
    }
    words
}

/// The display list of one picture, for its place in texture memory.
fn image(number: usize) -> Vec<u32> {
    let base = number * STRIDE;
    let cube = corners(number);
    let mut triangles = vec![BLADE];
    for [first, second, third, fourth] in FACES {
        triangles.push([cube[first], cube[second], cube[third]]);
        triangles.push([cube[first], cube[third], cube[fourth]]);
    }

    let mut parameters = Vec::new();
    let mut lists = Vec::new();
    for triangle in &triangles {
        lists.push(TRIANGLE | word((base + PARAMETERS) / 4 + parameters.len()));
        parameters.extend(object(GREATER | GOURAUD, REPLACE, triangle));
    }
    lists.push(LIST_END);
    let translucent = word(base + LISTS + 4 * lists.len());
    lists.push(RECTANGLE | word((base + PARAMETERS) / 4 + parameters.len()));
    lists.push(LIST_END);
    parameters.extend(object(GREATER, ADD, &GLASS));

    let mut regions = Vec::new();
    for tile in 0..TILES {
        let last = if tile + 1 == TILES { LAST } else { 0 };
        let place = word(tile / COLUMNS) << 8 | word(tile % COLUMNS) << 2;
        let opaque = word(base + LISTS);
        regions.extend([last | place, opaque, EMPTY, translucent, EMPTY, EMPTY]);
    }

    assert!(4 * regions.len() <= LISTS);
    assert!(4 * lists.len() <= PARAMETERS - LISTS);
    assert!(4 * parameters.len() <= STRIDE - PARAMETERS);
    let mut words = vec![0; STRIDE / 4];
    for (start, part) in [(0, regions), (LISTS, lists), (PARAMETERS, parameters)] {
        words[start / 4..][..part.len()].copy_from_slice(&part);
    }
    words
}

/// Offsets from `REGISTERS` and values.
const SETUP: [(u32, u32); 22] = [
    (0x008, 0), // SOFTRESET
    // 640 by 480 at 60 Hz for a VGA cable, 16 bits for a pixel.
    (0x0D8, 0x020C_0359), // SPG_LOAD
    (0x0D0, 0x100),       // SPG_CONTROL
    (0x0D4, 0x007E_0345), // SPG_HBLANK
    (0x0DC, 0x0024_0204), // SPG_VBLANK
    (0x0CC, 0x0015_0208), // SPG_VBLANK_INT: in at line 520 of 525
    (0x0EC, 0xAC),        // VO_STARTX
    (0x0F0, 0x0028_0028), // VO_STARTY
    (0x0E8, 0x0016_0000), // VO_CONTROL
    (0x05C, 0x0017_7D3F), // FB_R_SIZE
    (0x050, 0x0010_0000), // FB_R_SOF1
    (0x054, 0x0010_0000), // FB_R_SOF2
    (0x044, 0x0080_0005), // FB_R_CTRL
    // Renders go to the memory that the screen shows.
    (0x020, 0),           // PARAM_BASE
    (0x048, 1),           // FB_W_CTRL
    (0x04C, 0xA0),        // FB_W_LINESTRIDE
    (0x060, 0x0010_0000), // FB_W_SOF1
    (0x068, 0x07FF_0000), // FB_X_CLIP
    (0x06C, 0x03FF_0000), // FB_Y_CLIP
    (0x07C, 1 << 21),     // FPU_PARAM_CFG
    (0x088, 0x3E80_0000), // ISP_BACKGND_D: 0.25
    (0x08C, 0x0100_8000), // ISP_BACKGND_T: at `BACKGROUND`
];
const REGISTERS: u32 = 0xA05F_8000;
const REGION_BASE: u32 = REGISTERS + 0x02C;
const STARTRENDER: u32 = REGISTERS + 0x014;
/// Normal interrupts: their state, and the mask of level 6.
const INTERRUPTS: u32 = 0xA05F_6900;
const MASK: u32 = 0xA05F_6930;
const VBLANK_IN: u32 = 1 << 3;

/// Offsets in the boot ROM.
const HANDLER: usize = 0x200;
const CONSTANTS: usize = 0x300;
const SCENE: usize = 0x1_0000;

/// Puts SH-4 instructions and their constants in a boot ROM.
struct Program {
    rom: Vec<u8>,
    at: usize,
    constants: usize,
}

impl Program {
    fn code(&mut self, words: &[u16]) -> &mut Self {
        for half in words {
            self.rom[self.at..][..2].copy_from_slice(&half.to_le_bytes());
            self.at += 2;
        }
        self
    }

    /// `register` = `value`: mov.l @(distance,PC),register.
    fn set(&mut self, register: u16, value: u32) -> &mut Self {
        self.rom[self.constants..][..4].copy_from_slice(&value.to_le_bytes());
        let distance = (self.constants - ((self.at & !3) + 4)) / 4;
        self.constants += 4;
        let distance = u16::from(u8::try_from(distance).unwrap());
        self.code(&[0xD000 | register << 8 | distance])
    }

    /// Stores a longword, with r0 and r1.
    fn store(&mut self, address: u32, value: u32) -> &mut Self {
        self.set(0, value).set(1, address).code(&[0x2102])
    }
}

/// Copies the scene to texture memory, then starts a render of the next image
/// in every vertical blank.
fn boot_rom() -> Box<[u8]> {
    let mut scene: Vec<u32> = (0..IMAGES).flat_map(image).collect();
    assert_eq!(4 * scene.len(), BACKGROUND);
    scene.extend(object(GREATER | GOURAUD, REPLACE, &SKY));

    let mut program = Program {
        rom: vec![0; 0x20_0000],
        at: 0,
        constants: CONSTANTS,
    };
    for (place, value) in program.rom[SCENE..].chunks_exact_mut(4).zip(&scene) {
        place.copy_from_slice(&value.to_le_bytes());
    }
    program
        .set(2, 0xA000_0000 + word(SCENE))
        .set(3, 0xA500_0000)
        .set(4, word(scene.len()))
        // mov.l @r2+,r0; mov.l r0,@r3; add #4,r3; dt r4; bf to the start
        .code(&[0x6026, 0x2302, 0x7304, 0x4410, 0x8BFA]);
    for (offset, value) in SETUP {
        program.store(REGISTERS + offset, value);
    }
    program
        .store(MASK, VBLANK_IN)
        .set(8, 0)
        // ldc r0,VBR: an interrupt goes to VBR + 600.
        .set(0, 0xA000_0000 + word(HANDLER) - 0x600)
        .code(&[0x402E])
        // ldc r0,SR: privileged, bank 0, every interrupt level.
        .set(0, 0x4000_0000)
        .code(&[0x400E])
        // sleep; bra to it; nop
        .code(&[0x001B, 0xAFFD, 0x0009]);
    assert!(program.at <= HANDLER);

    // The handler has its own r0 to r7. r8 is the address of the next image.
    program.at = HANDLER;
    program
        .set(1, REGION_BASE)
        .code(&[0x2182]) // mov.l r8,@r1
        .store(STARTRENDER, 1)
        .set(2, word(STRIDE))
        .code(&[0x382C]) // add r2,r8
        .set(2, word((IMAGES - 1) * STRIDE))
        .code(&[0x2829]) // and r2,r8
        .store(INTERRUPTS, VBLANK_IN)
        // mov.l @r1,r2; rte; nop
        .code(&[0x6212, 0x002B, 0x0009]);
    assert!(program.at <= CONSTANTS && program.constants <= SCENE);
    program.rom.into()
}

struct NoSound;

impl AudioSink for NoSound {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

/// What a field leaves behind.
struct Field {
    size: (u32, u32),
    pixels: Vec<u8>,
    digests: Option<FrameDigests>,
    state: u64,
}

/// Every field of a new console, and its state file after the last one.
fn play(boot: &[u8], workers: &'static dyn Workers) -> (Vec<Field>, Vec<u8>) {
    let mut session = DcSession::boot_console(
        ConsoleProfile {
            cable: Cable::Vga,
            ..ConsoleProfile::default()
        },
        boot.into(),
        DiscSet::default(),
        CivilTime::Y2000,
        NonZeroU64::MIN,
        workers,
    )
    .unwrap();
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut fields = Vec::new();
    for number in 0..FIELDS {
        let (size, pixels) = {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut NoSound,
                effects: &mut NoEffects,
            };
            let outcome = session.run_frame(control, &mut out);
            assert!(matches!(outcome, RunOutcome::FrameDone), "{outcome:?}");
            let VideoOut::Software(frame) = out.video else {
                panic!("field {number} has no picture");
            };
            ((frame.width, frame.height), frame.pixels.to_vec())
        };
        fields.push(Field {
            size,
            pixels,
            digests: session.digests(),
            state: session.state_hash().unwrap(),
        });
    }
    let file = session.save_bytes(StateContext::File).unwrap();
    (fields, file)
}

#[derive(Clone, Copy, Debug)]
enum Lateness {
    /// Every job sleeps a time of its own, from a fixed seed.
    Scattered,
    /// A job draws when all later jobs of the batch have ended. So the batch
    /// ends in reverse order, with a thread for every job.
    LastFirst,
}

/// The real pool, with jobs that start late.
struct Late {
    pool: Pool,
    lateness: Lateness,
    batches: AtomicUsize,
    /// Jobs in the smallest batch.
    fewest: AtomicUsize,
}

impl Late {
    /// For the rest of the process, as a session wants it.
    fn leak(width: usize, lateness: Lateness) -> &'static Self {
        Box::leak(Box::new(Self {
            pool: Pool::new(width - 1, top_session::thread_float_mode_holds),
            lateness,
            batches: AtomicUsize::new(0),
            fewest: AtomicUsize::new(usize::MAX),
        }))
    }
}

/// The jobs of a batch that have not ended.
struct Remaining {
    jobs: Mutex<usize>,
    fewer: Condvar,
}

impl Remaining {
    /// Waits until only this job and those before it remain. It gives up after
    /// a time, so a pool with too few threads fails the test and does not hang
    /// it.
    fn wait_for_later_jobs(&self, number: usize) {
        let limit = Duration::from_secs(20);
        let jobs = self.jobs.lock().unwrap();
        let (jobs, _) = self
            .fewer
            .wait_timeout_while(jobs, limit, |jobs| *jobs > number + 1)
            .unwrap();
        let left = *jobs;
        drop(jobs);
        assert_eq!(left, number + 1, "jobs left at the turn of job {number}");
    }

    fn end_one(&self) {
        *self.jobs.lock().unwrap() -= 1;
        self.fewer.notify_all();
    }
}

impl Workers for Late {
    fn width(&self) -> usize {
        self.pool.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        let batch = self.batches.fetch_add(1, Ordering::Relaxed);
        self.fewest.fetch_min(jobs.len(), Ordering::Relaxed);
        let remaining = &Remaining {
            jobs: Mutex::new(jobs.len()),
            fewer: Condvar::new(),
        };
        let mut late: Vec<_> = jobs
            .iter_mut()
            .enumerate()
            .map(|(number, job)| {
                move || match self.lateness {
                    Lateness::Scattered => {
                        let seed = u64::from(word(16 * batch + number + 1));
                        let wait = seed.wrapping_mul(0xD134_2543_DE82_EF95) >> 56;
                        thread::sleep(Duration::from_micros(wait * 8));
                        job();
                    }
                    Lateness::LastFirst => {
                        remaining.wait_for_later_jobs(number);
                        job();
                        remaining.end_one();
                    }
                }
            })
            .collect();
        let mut late: Vec<&mut Job<'_>> = late.iter_mut().map(|job| job as _).collect();
        self.pool.run(&mut late);
    }
}

#[test]
fn late_threads_give_every_field_of_a_run_in_place() {
    let boot = boot_rom();
    let (reference, file) = play(&boot, &Serial);
    // The scene moves, so a render that is late or lost would be seen.
    for (number, pair) in (SETTLED..).zip(reference[SETTLED..].windows(2)) {
        assert_eq!(pair[0].size, (640, 480), "field {number}");
        assert!(pair[0].digests.is_some(), "field {number}");
        assert!(pair[0].pixels != pair[1].pixels, "field {number} stays");
    }

    let agrees = |name: &str, workers: &'static dyn Workers| {
        let (fields, late_file) = play(&boot, workers);
        assert_eq!(fields.len(), reference.len());
        for (number, (field, wanted)) in fields.iter().zip(&reference).enumerate() {
            assert_eq!(field.size, wanted.size, "{name}, field {number}");
            assert!(field.pixels == wanted.pixels, "{name}, field {number}");
            assert_eq!(field.digests, wanted.digests, "{name}, field {number}");
            assert_eq!(field.state, wanted.state, "{name}, field {number}");
        }
        assert!(late_file == file, "{name}, state file");
    };
    agrees("the pool of the process", render_pool());
    // Two batches of 4 jobs for a render, and one of 8.
    for (width, lateness) in [
        (4, Lateness::Scattered),
        (4, Lateness::LastFirst),
        (8, Lateness::LastFirst),
    ] {
        let late = Late::leak(width, lateness);
        agrees(&format!("{lateness:?} with {width} threads"), late);
        // Every batch gave each thread a job, and most fields had a render.
        assert_eq!(late.fewest.load(Ordering::Relaxed), width, "{lateness:?}");
        let batches = late.batches.load(Ordering::Relaxed);
        assert!(batches >= SETTLED * TILES / (4 * width), "{batches}");
    }
}
