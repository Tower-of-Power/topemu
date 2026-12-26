// SPDX-License-Identifier: MPL-2.0
//! Single-thread Atari XEGS blank, spin and wide-DMA workloads.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::a8::{RomImages, VideoStandard};
use top_host_api::{ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Stage};
use top_session::a8::{A8Boot, A8FirmwareOrigin, A8Session};

use super::{Options, Report, Row, Sink, save_and_compare};

#[derive(Clone, Copy)]
pub(super) enum Workload {
    Blank,
    Spin,
    Wide,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "a8-blank" => Some(Self::Blank),
            "a8-spin" => Some(Self::Spin),
            "a8-wide" => Some(Self::Wide),
            _ => None,
        }
    }

    fn os(self) -> Vec<u8> {
        const OS: u16 = 0xc000;
        const ENTRY: u16 = 0xd800;
        const LIST: u16 = 0xe000;
        const BITMAP: u16 = 0xe400;
        const VECTORS: u16 = 0xfffa;
        let offset = |address| usize::from(address - OS);
        let mut code = vec![0x78, 0xd8]; // SEI, CLD.
        let [list_lo, list_hi] = LIST.to_le_bytes();
        for (address, value) in [
            (0xd20f, 3),    // SKCTL exits INIT.
            (0xd208, 0x40), // AUDCTL clocks channel 1 at 1.79 MHz.
            (0xd200, 127),
            (0xd201, 0xaf),
            (0xd209, 0), // STIMER.
            (0xd402, list_lo),
            (0xd403, list_hi),
            (0xd016, 0x36),
            (0xd017, 0x5a),
            (0xd018, 0xbc),
            (0xd400, if matches!(self, Self::Wide) { 0x23 } else { 0 }),
        ] {
            write(&mut code, address, value);
        }
        let loop_entry = code.len();
        if !matches!(self, Self::Spin) {
            code.extend_from_slice(&[0xad, 0x0b, 0xd4, 0xc9, 124]); // VCOUNT = 248 / 2.
            branch(&mut code, 0xd0, loop_entry); // BNE
            // Reload during blanking so even the last active line uses mode E.
            write(&mut code, 0xd402, list_lo);
            write(&mut code, 0xd403, list_hi);
            let wait_exit = code.len();
            code.extend_from_slice(&[0xad, 0x0b, 0xd4, 0xc9, 124]);
            branch(&mut code, 0xf0, wait_exit); // BEQ
        }
        let [lo, hi] = (ENTRY + u16::try_from(loop_entry).expect("fixture fits OS")).to_le_bytes();
        code.extend_from_slice(&[0x4c, lo, hi]);

        let mut os = vec![0xea; 0x4000];
        os[offset(ENTRY)..][..code.len()].copy_from_slice(&code);
        for address in (VECTORS..=0xfffe).step_by(2) {
            os[offset(address)..][..2].copy_from_slice(&ENTRY.to_le_bytes());
        }
        if matches!(self, Self::Wide) {
            let [lo, hi] = BITMAP.to_le_bytes();
            // Mode E is one scanline tall. Fetch all 48 bytes on every line
            // of the active raster, from the same patterned 48-byte row.
            for line in 0..240 {
                let start = offset(LIST) + line * 3;
                os[start..][..3].copy_from_slice(&[0x4e, lo, hi]);
            }
            os[offset(BITMAP)..][..48].fill(0b_01_10_11_00);
        }
        os
    }
}

fn write(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]); // LDA #value; STA address.
}

fn branch(code: &mut Vec<u8>, opcode: u8, target: usize) {
    let distance = i8::try_from(code.len() + 2 - target).expect("short backward branch");
    code.extend_from_slice(&[opcode, (-distance).to_le_bytes()[0]]);
}

fn boot(os: Vec<u8>) -> Result<A8Session, String> {
    A8Session::boot(
        A8Boot::default(),
        RomImages {
            os: Some(os.into()),
            ..RomImages::default()
        },
        A8FirmwareOrigin::Test,
        None,
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("Atari XEGS benchmark launch: {error:?}"))
}

fn fields(session: &mut A8Session, count: u32) -> Result<(), String> {
    let control = RunControl {
        video: false,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if session.run_unpaced_frame(control, &mut out) != Ok(RunOutcome::FrameDone) {
            return Err("Atari XEGS benchmark stopped early.".into());
        }
        black_box(
            session
                .digests()
                .ok_or("Atari XEGS benchmark did not capture native A/V")?,
        );
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark timing.
pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let os = workload.os();
    let sha1 = format!("{:x}", Sha1::digest(&os));
    let mut session = boot(os)?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let (result, meter) = performance::measure(!opts.wall_only, Stage::Scheduler, |_| {
        fields(&mut session, opts.fields)
    });
    result?;
    let ticks = session.cut().edge - start;
    let hz = VideoStandard::Ntsc.ticks_per_second();
    let seconds = meter.wall[Stage::Scheduler as usize].as_secs_f64();
    let instructions = meter.instructions.map(|n| n[Stage::Scheduler as usize]);
    let simulated_seconds = ticks as f64 / hz as f64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ips = instructions.map(|n| (n as f64 / simulated_seconds).round() as u64);
    let per_field = 1000.0 * seconds / f64::from(opts.fields);
    let multiple = simulated_seconds / seconds;
    println!(
        "{} Atari XEGS: {multiple:.2}x real time on one thread (target 10x), host instructions {instructions:?}",
        opts.workload
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: sha1.clone(),
        firmware_sha1: Some(sha1),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: 456,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: ips,
        plain_ms_per_field: per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(
            "Play".into(),
            Row {
                instructions_per_second: ips,
                host_instructions: instructions,
                work: ticks,
                milliseconds_per_field: per_field,
                budget: None,
            },
        )]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xegs_bench_reports_only_the_measured_ntsc_fields() {
        let dir = tempfile::tempdir().unwrap();
        let video = VideoStandard::Ntsc;
        for name in ["a8-blank", "a8-spin", "a8-wide"] {
            let path = dir.path().join(name);
            let options = Options {
                workload: name.into(),
                warmup: 1,
                fields: 2,
                json: Some(path.clone()),
                baseline: None,
                threshold: 0.0,
                wall_only: true,
                exhaustive: false,
                snes_export: None,
                snes_hold: false,
                early_starts: false,
                family: None,
                firmware: None,
            };
            let workload = Workload::parse(name).unwrap();
            run(workload, &options, None).unwrap();
            let report: Report = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            assert_eq!(report.hz, video.ticks_per_second());
            assert_eq!(
                report.ticks,
                u64::from(options.fields) * video.field_ticks()
            );
            assert_eq!(report.stages["Play"].work, report.ticks);

            // Timing varies on a shared runner. Compare the final state with
            // one continuous run through both warmup and measured fields.
            let mut reference = boot(workload.os()).unwrap();
            fields(&mut reference, options.warmup + options.fields).unwrap();
            assert_eq!(report.state, reference.state_hash().unwrap(), "{name}");
        }
    }

    #[test]
    fn wide_fixture_fetches_bitmap_and_blank_fixture_does_not() {
        let mut blank = boot(Workload::Blank.os()).unwrap();
        let mut wide = boot(Workload::Wide.os()).unwrap();
        fields(&mut blank, 2).unwrap();
        fields(&mut wide, 2).unwrap();
        assert_ne!(blank.digests().unwrap().vid2, wide.digests().unwrap().vid2);
        // The last nominal fetch is virtual at cycle 106. The preceding
        // 47 slots read the bitmap rather than the CPU's data bus.
        assert_eq!(
            wide.machine().machine().line_buffer()[..47],
            [0b_01_10_11_00; 47]
        );
        assert!(
            !blank
                .machine()
                .machine()
                .line_buffer()
                .contains(&0b_01_10_11_00)
        );
    }

    #[test]
    fn fast_pokey_fixture_produces_different_pcm_from_the_divided_clock() {
        let os = Workload::Wide.os();
        let write = os
            .windows(5)
            .position(|bytes| bytes == [0xa9, 0x40, 0x8d, 0x08, 0xd2])
            .expect("fixture selects POKEY's fast channel 1 clock");
        let mut divided_os = os.clone();
        divided_os[write + 1] = 0;
        let mut fast = boot(os).unwrap();
        let mut divided = boot(divided_os).unwrap();
        fields(&mut fast, 2).unwrap();
        fields(&mut divided, 2).unwrap();
        assert_ne!(
            fast.digests().unwrap().aud1,
            divided.digests().unwrap().aud1
        );
    }
}
