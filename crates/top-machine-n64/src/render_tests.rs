// SPDX-License-Identifier: MPL-2.0
//! Render jobs and settle points on the Nintendo 64 machine (ADR-0068 §3.5,
//! acceptance tests 4 and 5).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use top_bus::DevicePath;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_bus::work::{Job, Shuffled, Workers};
use top_core::{Exec, Play, RunOutcome, System, WithWorkers};
use top_state::file::Directory;
use top_time::Time;

use crate::testing::{COMMANDS, COPY, FRAME_BUFFER, ORANGE, Program, busy, video};
use crate::{N64, N64Ext, button};

const PORT: DevicePath = DevicePath::port(0);
const MILLISECOND: u64 = 267_750_000;
const RUN: u64 = MILLISECOND * 20;

#[derive(Debug, Default, Eq, PartialEq)]
struct Log {
    frames: Vec<(u64, [i16; 2])>,
    spans: Vec<(u16, u64, u64, u64, Vec<PixelCode>)>,
}

impl FrameSink for Log {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every span has a line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        let Span {
            raster,
            start,
            period,
        } = span;
        self.spans
            .push((raster, origin, start, period, codes.to_vec()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.frames
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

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

fn system(program: &Program) -> System<N64> {
    let mut system = N64::start(program.machine(), NonZeroU64::MIN).unwrap();
    system.n64_set_controller(PORT, true).unwrap();
    system
        .n64_set_controls(PORT, button::A, [0x20, -0x10])
        .unwrap();
    system
}

fn save_bytes(system: &System<N64>) -> Vec<u8> {
    let mut scratch = system.state_scratch();
    let (bound, _) = system.n64_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; bound];
    let len = system.n64_save_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    bytes
}

fn load_bytes(system: &mut System<N64>, bytes: &[u8]) {
    let mut scratch = system.state_scratch();
    let (_, chunks) = system.n64_file_requirements(&mut scratch).unwrap();
    let mut directory = Directory::try_new(chunks).unwrap();
    system
        .n64_load_file(bytes, &mut scratch, &mut directory)
        .unwrap();
}

fn run_program(
    program: &Program,
    target_tick: u64,
    exec: &mut impl Exec<Obs = top_core::Silent>,
) -> (Vec<u8>, Log) {
    let mut sys = system(program);
    let mut recovery = sys.slot();
    let mut log = Log::default();
    let target = Time::n64(target_tick);
    assert_eq!(
        sys.run_n64_with_output(exec, target, &mut recovery, &mut log),
        RunOutcome::Reached(target)
    );
    (save_bytes(&sys), log)
}

/// Appends a busy-wait loop in the processor (`count` iterations).
fn delay(program: &mut Program, count: u32) {
    // ORI r10, r0, count; ADDIU r10, r10, -1; BNE r10, r0, -2; NOP
    program.raw(&[0x340a_0000 | (count & 0xffff), 0x254a_ffff, 0x1540_fffe, 0]);
}

/// Programs an RDP 32-bit fill into `FRAME_BUFFER` (320×240) without `SyncFull`.
fn start_fill_no_sync(program: &mut Program) {
    let list = [
        0x2d00_0000,
        320 << 14 | 240 << 2,
        0x3f18_0000 | 0x13f,
        FRAME_BUFFER,
        0x2f30_0000,
        0,
        0x3700_0000,
        ORANGE,
        0x3600_0000 | 319 << 14 | 239 << 2,
        0,
    ];
    for (offset, word) in (0..).step_by(4).zip(list) {
        program.store(COMMANDS + offset, word);
    }
    program.store(0x0410_0000, COMMANDS);
    program.store(
        0x0410_0004,
        COMMANDS + u32::try_from(4 * list.len()).unwrap(),
    );
}

#[test]
fn any_number_of_jobs_in_any_order_gives_the_same_state() {
    let program = busy();
    let expected = run_program(&program, RUN, &mut Play);
    for width in [2, 4, 16] {
        let workers = Counted {
            inner: Shuffled { seed: 5, width },
            batches: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        };
        let mut exec = WithWorkers {
            exec: Play,
            workers: &workers,
        };
        let actual = run_program(&program, RUN, &mut exec);
        assert!(actual.0 == expected.0, "width {width} saved state differed");
        assert!(actual.1 == expected.1, "width {width} av output differed");
        assert!(workers.batches.into_inner() >= 1, "width {width}");
        assert_eq!(workers.most.into_inner(), width, "width {width}");
    }
}

#[test]
fn save_and_load_mid_primitive_matches_across_executors() {
    let program = busy();
    let expected = run_program(&program, RUN, &mut Play);

    // Cut early enough to fall inside the RDP rectangle's lines.
    let cut = MILLISECOND / 2;
    let workers = Shuffled { seed: 11, width: 8 };

    // Shuffled before the cut, Serial after.
    let mut a = system(&program);
    let mut recovery = a.slot();
    let mut log_a = Log::default();
    let mut shuffled_exec = WithWorkers {
        exec: Play,
        workers: &workers,
    };
    assert_eq!(
        a.run_n64_with_output(
            &mut shuffled_exec,
            Time::n64(cut),
            &mut recovery,
            &mut log_a
        ),
        RunOutcome::Reached(Time::n64(cut))
    );
    let mid = save_bytes(&a);

    let mut b = system(&program);
    load_bytes(&mut b, &mid);
    let mut rec_b = b.slot();
    assert_eq!(
        b.run_n64_with_output(&mut Play, Time::n64(RUN), &mut rec_b, &mut log_a),
        RunOutcome::Reached(Time::n64(RUN))
    );
    assert_eq!(save_bytes(&b), expected.0);
    assert_eq!(log_a, expected.1);

    // Serial before the cut, Shuffled after.
    let mut c = system(&program);
    let mut rec_c = c.slot();
    let mut log_c = Log::default();
    assert_eq!(
        c.run_n64_with_output(&mut Play, Time::n64(cut), &mut rec_c, &mut log_c),
        RunOutcome::Reached(Time::n64(cut))
    );
    let mid_serial = save_bytes(&c);
    assert!(mid == mid_serial, "mid-primitive saved states must match");

    let mut d = system(&program);
    load_bytes(&mut d, &mid_serial);
    let mut rec_d = d.slot();
    assert_eq!(
        d.run_n64_with_output(&mut shuffled_exec, Time::n64(RUN), &mut rec_d, &mut log_c),
        RunOutcome::Reached(Time::n64(RUN))
    );
    assert_eq!(save_bytes(&d), expected.0);
    assert_eq!(log_c, expected.1);
}

#[test]
fn settle_on_cpu_read_of_queued_framebuffer() {
    let mut program = Program::default();
    start_fill_no_sync(&mut program);
    delay(&mut program, 8000);
    // Read pixel (0, 0) of FRAME_BUFFER into t0 and store it at COPY.
    program.read(FRAME_BUFFER);
    // LUI t1, 0xa000; ORI t1, t1, COPY; SW t0, 0(t1)
    program.raw(&[0x3c09_a000, 0x3529_0000 | COPY, 0xad28_0000]);
    program.idle();

    let expected = run_program(&program, MILLISECOND * 2, &mut Play);
    let workers = Shuffled { seed: 3, width: 4 };
    let mut exec = WithWorkers {
        exec: Play,
        workers: &workers,
    };
    let mut sys = system(&program);
    let mut recovery = sys.slot();
    assert_eq!(
        sys.run_n64_with_output(
            &mut exec,
            Time::n64(MILLISECOND * 2),
            &mut recovery,
            &mut ()
        ),
        RunOutcome::Reached(Time::n64(MILLISECOND * 2))
    );
    let copied = u32::from_be_bytes(
        sys.machine().board().ram.bytes()[COPY as usize..COPY as usize + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(copied, ORANGE, "CPU read must see settled RDP pixel");
    assert_eq!(save_bytes(&sys), expected.0);
}

#[test]
fn settle_on_cpu_write_to_queued_framebuffer() {
    let mut program = Program::default();
    start_fill_no_sync(&mut program);
    delay(&mut program, 8000);
    // Overwrite pixel (0, 0) while later lines are still queued.
    program.store(FRAME_BUFFER, 0x1122_3344);
    program.idle();

    let expected = run_program(&program, MILLISECOND * 2, &mut Play);
    let workers = Shuffled { seed: 7, width: 4 };
    let mut exec = WithWorkers {
        exec: Play,
        workers: &workers,
    };
    let actual = run_program(&program, MILLISECOND * 2, &mut exec);
    assert_eq!(actual.0, expected.0);
}

#[test]
fn settle_on_vi_scanout_of_queued_lines() {
    let mut program = Program::default();
    video(&mut program);
    start_fill_no_sync(&mut program);
    program.idle();

    let expected = run_program(&program, RUN, &mut Play);
    let workers = Shuffled { seed: 13, width: 4 };
    let mut exec = WithWorkers {
        exec: Play,
        workers: &workers,
    };
    let actual = run_program(&program, RUN, &mut exec);
    assert_eq!(actual.0, expected.0);
    assert_eq!(actual.1, expected.1);
}

#[test]
fn settle_on_tmem_load_from_queued_framebuffer() {
    let mut program = Program::default();
    let list = [
        0x2d00_0000,
        320 << 14 | 240 << 2,
        0x3f18_0000 | 0x13f,
        FRAME_BUFFER,
        0x2f30_0000,
        0,
        0x3700_0000,
        ORANGE,
        0x3600_0000 | 319 << 14 | 239 << 2,
        0,
        // SetTextureImage pointing at FRAME_BUFFER, then LoadTile without SyncFull!
        0x3d18_0000 | 0x13f,
        FRAME_BUFFER,
        0x3518_0000 | (4 << 9),
        0,
        0x3400_0000,
        (15 << 14) | (15 << 2),
    ];
    for (offset, word) in (0..).step_by(4).zip(list) {
        program.store(COMMANDS + offset, word);
    }
    program.store(0x0410_0000, COMMANDS);
    program.store(
        0x0410_0004,
        COMMANDS + u32::try_from(4 * list.len()).unwrap(),
    );
    program.idle();

    let expected = run_program(&program, MILLISECOND * 5, &mut Play);
    let workers = Shuffled { seed: 19, width: 4 };
    let mut exec = WithWorkers {
        exec: Play,
        workers: &workers,
    };
    let actual = run_program(&program, MILLISECOND * 5, &mut exec);
    assert_eq!(actual.0, expected.0);
}
