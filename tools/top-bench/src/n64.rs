// SPDX-License-Identifier: MPL-2.0
//! Synthetic ADR-0071 §5.5 samples for both RDRAM sizes.
//!
//! `cargo run --release -p top-bench -- n64-rewind --warmup 4 --fields 1200`
//! runs each console in turn. Only capture runs inside the timer. Pack and
//! accept each job synchronously afterwards, including the joined records.
//! Retained time is a lower bound when the entire run fits in 512 MiB.
//! These synthetic rows cannot qualify the family default.

use std::{num::NonZeroU64, time::Instant};

use serde::Serialize;
use top_core::{
    n64::{Boot, Cic, CivilTime, Launch, SaveKind, Standard},
    work::Serial,
};
use top_host_api::{
    CoreSession as _, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
};
use top_session::{
    RewindCapture,
    n64::{Fitting, N64Boot, N64Session},
};

use super::{Options, Sink};

const BUDGET: usize = top_runtime::PlaybackConfig::REWIND_BYTES;
const COMMANDS: u32 = 0x3000;

/// Boot code in signal processor memory. All processor stores bypass the cache.
#[derive(Default)]
struct Program(Vec<u32>);

impl Program {
    fn load(&mut self, reg: u32, value: u32) {
        self.0.extend([
            0x3c00_0000 | reg << 16 | value >> 16,                // LUI
            0x3400_0000 | reg << 21 | reg << 16 | value & 0xffff, // ORI
        ]);
    }

    fn store(&mut self, address: u32, value: u32) {
        self.load(8, value);
        self.load(9, 0xa000_0000 | address);
        self.0.push(0xad28_0000); // SW t0, 0(t1)
    }

    fn memory(&mut self, modules: u32) {
        self.store(0x1fc0_07fc, 8); // end PIF boot
        self.store(0x0470_0008, 0);
        self.store(0x0470_000c, 0x14);
        self.store(0x0430_0000, 0x10f); // repeated delay write
        self.store(0x03f8_0008, 0x1808_2838);
        self.store(0x03f8_0004, 0x8000_0000);
        for index in 0..modules {
            self.store(0x03f0_8004, index << 27);
            self.store(0x03f0_000c + (index << 11), 0xc600_0000);
        }
    }

    /// The display processor fills a 320 × 240 × 32 buffer in the last
    /// module. Changing both halfwords also changes the packed ninth bits.
    fn display(&mut self, buffer: u32) {
        let list = [
            0x2d00_0000,
            320 << 14 | 240 << 2, // scissor
            0x3f18_013f,
            buffer, // colour image
            0x2f30_0000,
            0, // fill mode
            0x3700_0000,
            0, // colour supplied by the interrupt handler
            0x3600_0000 | 319 << 14 | 239 << 2,
            0,
            0x2900_0000,
            0, // full sync
        ];
        for (address, word) in (COMMANDS..).step_by(4).zip(list) {
            self.store(address, word);
        }
        for (register, value) in [
            (1, buffer),
            (2, 320),
            (3, 32),
            (5, 0x03e5_2239),
            (6, 525),
            (7, 3093),
            (8, 0x0c15_0c15),
            (9, 0x006c_02ec),
            (10, 0x0025_01ff),
            (12, 0x200),
            (13, 0x400),
            (0, 0x303),
        ] {
            self.store(0x0440_0000 + 4 * register, value);
        }
    }

    fn cartridge(mut self) -> Box<[u8]> {
        // One VI interrupt per field. Start the display list again, then
        // change a word in each of 64 work pages while the rectangle draws.
        let handler = [
            0xad60_0010, // SW zero, 16(t3) acknowledges the VI
            0x010a_4021, // ADDU t0, t0, t2
            0xad88_001c, // SW t0, 28(t4)
            0xadae_0000, // SW t6, 0(t5)
            0xadaf_0004, // SW t7, 4(t5)
            0x3c1a_a010, // LUI k0, 0xa010
            0x3c1b_a014, // LUI k1, 0xa014
            0xaf48_0000, // SW t0, 0(k0)
            0x275a_1000, // ADDIU k0, k0, 4096
            0x175b_fffd, // BNE k0, k1, to the store
            0,           // NOP
            0x4200_0018, // ERET
        ];
        for (address, word) in (0x180..).step_by(4).zip(handler) {
            self.store(address, word);
        }
        self.store(0x1000, 0x1000_ffff); // wait in a cached branch to itself
        self.store(0x1004, 0);
        self.store(0x0430_000c, 0x80); // unmask VI
        self.load(8, 0);
        self.load(9, 0x8000_1000);
        self.load(10, 0x0101_0101);
        self.load(11, 0xa440_0000);
        self.load(12, 0xa000_0000 | COMMANDS);
        self.load(13, 0xa410_0000);
        self.load(14, COMMANDS);
        self.load(15, COMMANDS + 48);
        self.load(24, 0x401);
        self.0.extend([0x4098_6000, 0x0120_0008, 0]); // MTC0 t8, Status; JR t1; NOP
        let mut image = vec![0; 0x2000];
        image[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        assert!(self.0.len() <= 0x3f0);
        for (bytes, word) in image[0x40..].chunks_exact_mut(4).zip(self.0) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        image.into_boxed_slice()
    }
}

fn boot(expansion_pak: bool) -> Result<N64Session, String> {
    let mut program = Program::default();
    program.memory(if expansion_pak { 4 } else { 2 });
    program.display(if expansion_pak { 0x70_0000 } else { 0x30_0000 });
    let launch = Launch {
        standard: Standard::Ntsc,
        expansion_pak,
        boot: Boot::Direct,
        cartridge: program.cartridge(),
        chip: Some(Cic::Nus6102),
        save: SaveKind::None,
        clock: false,
        clock_start: CivilTime::Y2000,
        clock_away: None,
    };
    let boot = N64Boot {
        launch,
        save: None,
        cards: [const { None }; 4],
        fitting: Fitting {
            expansion_pak,
            ..Fitting::default()
        },
    };
    N64Session::boot(boot, NonZeroU64::MIN, &Serial).map_err(|error| error.to_string())
}

fn field(session: &mut N64Session) -> Result<(), String> {
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    if session.run_frame(control, &mut out) != RunOutcome::FrameDone {
        return Err("N64 field did not finish".into());
    }
    if let Some(stop) = session.system().machine().stop() {
        return Err(format!("N64 processor stopped: {stop:?}"));
    }
    Ok(())
}

#[derive(Serialize)]
struct Distribution<T> {
    median: T,
    p99: T,
}

/// Nearest rank, including for the short synthetic regression test.
fn distribution<T: Ord + Copy>(mut samples: Vec<T>) -> Distribution<T> {
    samples.sort_unstable();
    let rank = |percent: usize| samples[(samples.len() * percent).div_ceil(100) - 1];
    Distribution {
        median: rank(50),
        p99: rank(99),
    }
}

#[derive(Serialize)]
struct Row {
    rdram_mib: u32,
    stamped_pages: Distribution<usize>,
    changed_pages: Distribution<usize>,
    packed_record_bytes: Distribution<usize>,
    capture_ns: Distribution<u128>,
    field_ns: u128,
    p99_field_ppm: u128,
    history_bytes: usize,
    retained_fields: usize,
    retained_ms: u128,
    limited: bool,
    state_hash: String,
}

fn capture(session: &mut N64Session) -> Result<RewindCapture, String> {
    session
        .capture_rewind()
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "missing N64 capture".into())
}

fn measure(expanded: bool, warmup: u32, fields: u32) -> Result<Row, String> {
    let mut session = boot(expanded)?;
    for _ in 0..warmup {
        field(&mut session)?;
    }
    if !session.configure_rewind(BUDGET, fields as usize) {
        return Err("no room for N64 rewind".into());
    }
    // Exclude the opening full copy from the per-field distribution.
    drop(capture(&mut session)?);
    let mut times = Vec::new();
    let mut stamped = Vec::new();
    let mut changed = Vec::new();
    let mut packed = Vec::new();
    let rate = session.av_info().fps;
    let ticks = rate.denominator.get();
    for _ in 0..fields {
        let before = session.cut();
        field(&mut session)?;
        if session.cut().edge - before.edge != ticks {
            return Err("unexpected N64 field duration".into());
        }
        let start = Instant::now();
        let job = capture(&mut session)?;
        times.push(start.elapsed().as_nanos());
        if let Some(result) = job.compress()
            && !session.accept_rewind(result)
        {
            return Err("N64 discarded the packing result".into());
        }
        let sample = session.rewind_sample().ok_or("missing N64 undo step")?;
        // 75 pages of pixels and 64 of work data, plus the hidden bits.
        if sample.changed < 75 + 64 || sample.changed > sample.stamped {
            return Err(format!(
                "inactive N64 workload: {} of {} pages changed",
                sample.changed, sample.stamped
            ));
        }
        stamped.push(sample.stamped);
        changed.push(sample.changed);
        packed.push(sample.record_bytes);
    }
    let (_, history_bytes, limited) = session.rewind_storage();
    let retained_fields = session.rewind_available();
    let field_ns = 1_000_000_000 * u128::from(ticks) / u128::from(rate.numerator);
    let capture_ns = distribution(times);
    let p99_field_ppm = (capture_ns.p99 * 1_000_000).div_ceil(field_ns);
    let hash = session.state_hash().map_err(|e| format!("{e:?}"))?;
    Ok(Row {
        rdram_mib: if expanded { 8 } else { 4 },
        stamped_pages: distribution(stamped),
        changed_pages: distribution(changed),
        packed_record_bytes: distribution(packed),
        capture_ns,
        field_ns,
        p99_field_ppm,
        history_bytes,
        retained_fields,
        retained_ms: retained_fields as u128 * u128::from(ticks) * 1000
            / u128::from(rate.numerator),
        limited,
        state_hash: format!("{hash:016x}"),
    })
}

pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rows = [
        measure(false, opts.warmup, opts.fields)?,
        measure(true, opts.warmup, opts.fields)?,
    ];
    let report = serde_json::json!({
        "workload": "synthetic n64-rewind",
        "target": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "cpu": cpu, "warmup": opts.warmup, "fields": opts.fields, "budget": BUDGET,
        "rows": rows,
    });
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    println!("{text}");
    if let Some(path) = &opts.json {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::StateContext;

    #[test]
    fn n64_rewind_samples_both_memory_sizes_and_packed_history() {
        for expanded in [false, true] {
            let row = measure(expanded, 3, 4).unwrap();
            assert_eq!(row.retained_fields, 4);
            assert!(row.history_bytes <= BUDGET && !row.limited);
            assert!(row.changed_pages.median >= 75 + 64);
            assert!(row.packed_record_bytes.p99 < row.changed_pages.median * 4096);
        }
    }

    #[test]
    fn n64_rewind_replays_expanded_rdram_and_ninth_bits_after_a_join() {
        let mut session = boot(true).unwrap();
        for _ in 0..3 {
            field(&mut session).unwrap();
        }
        let original = session.save_bytes(StateContext::File).unwrap();
        let hash = session.state_hash().unwrap();
        let ninth = session.system().machine().board().ram.ninth().to_vec();
        assert!(session.configure_rewind(BUDGET, 4));
        drop(capture(&mut session).unwrap());
        assert!(session.rewind_sample().is_none());
        let mut steps = 0;
        for _ in 0..4 {
            field(&mut session).unwrap();
            assert!(session.rewind_sample().is_none());
            let result = capture(&mut session).unwrap().compress().unwrap();
            assert!(session.accept_rewind(result));
            let sample = session.rewind_sample().unwrap();
            steps += sample.step_bytes;
            assert_eq!(session.rewind_storage().1, sample.mirror_bytes + steps);
        }
        let end = session.state_hash().unwrap();
        assert_ne!(end, hash);
        session.rewind(4).unwrap();
        assert_eq!(session.state_hash().unwrap(), hash);
        let restored = session.save_bytes(StateContext::File).unwrap();
        assert!(restored.iter().eq(&original), "restored file differs");
        field(&mut session).unwrap();
        let next = session.system().machine().board().ram.ninth();
        assert!(next.iter().ne(&ninth), "ninth bits did not change");
        for _ in 1..4 {
            field(&mut session).unwrap();
        }
        assert_eq!(session.state_hash().unwrap(), end);
    }
}
