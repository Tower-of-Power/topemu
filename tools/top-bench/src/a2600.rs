// SPDX-License-Identifier: MPL-2.0
#![allow(clippy::cast_precision_loss, reason = "report arithmetic")]
//! Atari 2600 reference kernel (ADR-0020, Performance and acceptance).
//!
//! The kernel is project-authored and synthetic: a hand-assembled 6502
//! program in a 4 KiB cartridge image, built here, so no ROM bytes exist
//! in the tree. Every field it draws has the same shape as a retail
//! two-sprite kernel: a three-line VSYNC, 37 timer-paced VBLANK lines, 192
//! visible lines that each strobe WSYNC and HMOVE and write both player
//! graphics, the background and playfield colours, PF1, PF2, HMP0, the
//! ball enable and RESBL, then 30 overscan lines. VBLANK and overscan wait
//! on INTIM and the overscan also writes AUDC0, AUDF0 and AUDV0.
//!
//! The tool captures every field into the retained video arenas, as the
//! Play path does, and reports host instructions, not wall time, as the
//! comparison metric: they repeat to five digits under any host load.
//! Wall time and the real-time multiple are quoted only from a quiet run.
//!
//! The TIA audio channels are not modelled yet (U-1409 area); the `AUDx`
//! writes decode and are dropped, so sound adds no cost until that lands.
//!
//! `--session` drives the same kernel through `A2600Session::run_frame` with
//! the host's video, audio and presentation work (palette, window, phosphor
//! off), so the report is the cost a frontend pays per field.
//!
//! `a2600-bench [--session] [--fields N] [--warmup N]` prints one report. `a2600-bench
//! hold kernel SECONDS` follows the READY/DONE protocol of `md-bench hold`,
//! so `tools/md-profile.py` can count and sample it from outside.
use std::{
    hint::black_box,
    io::{BufRead, Write},
    num::NonZeroU64,
    time::Instant,
};
use top_core::{
    Play, RunOutcome, System, Time,
    a2600::{A2600, A2600Ext, A2600StateExt, Config, FrameWorkspace, MAX_FIELD_TICKS},
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_runtime::performance::{self, Stage};

const USAGE: &str =
    "a2600-bench [--session] [--fields N] [--warmup N] | a2600-bench hold kernel SECONDS";

// TIA write registers and RIOT addresses used by the kernel.
const VSYNC: u8 = 0x00;
const VBLANK: u8 = 0x01;
const WSYNC: u8 = 0x02;
const NUSIZ0: u8 = 0x04;
const NUSIZ1: u8 = 0x05;
const COLUP0: u8 = 0x06;
const COLUP1: u8 = 0x07;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const CTRLPF: u8 = 0x0a;
const PF1: u8 = 0x0e;
const PF2: u8 = 0x0f;
const RESP0: u8 = 0x10;
const RESP1: u8 = 0x11;
const RESM0: u8 = 0x12;
const RESBL: u8 = 0x14;
const AUDC0: u8 = 0x15;
const AUDF0: u8 = 0x17;
const AUDV0: u8 = 0x19;
const GRP0: u8 = 0x1b;
const GRP1: u8 = 0x1c;
const ENAM0: u8 = 0x1d;
const ENABL: u8 = 0x1f;
const HMP0: u8 = 0x20;
const HMP1: u8 = 0x21;
const HMOVE: u8 = 0x2a;
const CXCLR: u8 = 0x2c;
const CXP0FB: u8 = 0x02;
const INTIM: u16 = 0x0284;
const TIM64T: u16 = 0x0296;
const FRAME: u8 = 0x80;

const ORIGIN: u16 = 0xf000;
// Data tables, one page apart so that the indexed reads never cross a page.
const TABLES: [u16; 5] = [0xf200, 0xf300, 0xf400, 0xf500, 0xf600];

/// A tiny two-pass assembler: raw bytes, labels and branch fix-ups.
#[derive(Default)]
struct Asm {
    code: Vec<u8>,
    labels: Vec<(&'static str, u16)>,
    fixups: Vec<(usize, &'static str, bool)>,
}

impl Asm {
    fn here(&self) -> u16 {
        ORIGIN + u16::try_from(self.code.len()).unwrap()
    }
    fn label(&mut self, name: &'static str) {
        let at = self.here();
        self.labels.push((name, at));
    }
    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.code.extend_from_slice(bytes);
        self
    }
    fn zp(&mut self, op: u8, address: u8) -> &mut Self {
        self.raw(&[op, address])
    }
    fn abs(&mut self, op: u8, address: u16) -> &mut Self {
        let [lo, hi] = address.to_le_bytes();
        self.raw(&[op, lo, hi])
    }
    fn imm(&mut self, op: u8, value: u8) -> &mut Self {
        self.raw(&[op, value])
    }
    fn branch(&mut self, op: u8, label: &'static str) -> &mut Self {
        self.fixups.push((self.code.len() + 1, label, true));
        self.raw(&[op, 0])
    }
    fn jmp(&mut self, label: &'static str) -> &mut Self {
        self.fixups.push((self.code.len() + 1, label, false));
        self.raw(&[0x4c, 0, 0])
    }
    fn lda(&mut self, value: u8) -> &mut Self {
        self.imm(0xa9, value)
    }
    fn sta(&mut self, register: u8) -> &mut Self {
        self.zp(0x85, register)
    }
    fn finish(mut self) -> Vec<u8> {
        for (at, name, relative) in std::mem::take(&mut self.fixups) {
            let target = self
                .labels
                .iter()
                .find(|(label, _)| *label == name)
                .unwrap_or_else(|| panic!("label {name}"))
                .1;
            if relative {
                let from = ORIGIN + u16::try_from(at + 1).unwrap();
                let offset = i32::from(target) - i32::from(from);
                self.code[at] = i8::try_from(offset)
                    .unwrap_or_else(|_| panic!("branch {name}"))
                    .to_le_bytes()[0];
            } else {
                self.code[at..at + 2].copy_from_slice(&target.to_le_bytes());
            }
        }
        self.code
    }
}

/// The reference cartridge image. Tables come from a fixed LFSR.
fn kernel() -> Vec<u8> {
    let mut a = Asm::default();
    // Power-on: interrupts off, clear $00..$FF through the stack mirror.
    a.raw(&[0x78, 0xd8, 0xa2, 0x00, 0x8a]);
    a.label("clear");
    a.raw(&[0xca, 0x9a, 0x48]).branch(0xd0, "clear");
    a.lda(0x1e)
        .sta(COLUP0)
        .lda(0x86)
        .sta(COLUP1)
        .lda(0x44)
        .sta(COLUPF);
    a.lda(0x23)
        .sta(NUSIZ0)
        .lda(0x17)
        .sta(NUSIZ1)
        .lda(0x21)
        .sta(CTRLPF);
    a.lda(0x82).sta(HMP0).lda(0x50).sta(HMP1);
    a.sta(WSYNC).sta(RESP0).sta(RESP1).sta(RESM0).sta(HMOVE);

    a.label("frame");
    a.lda(2)
        .sta(VBLANK)
        .sta(VSYNC)
        .sta(WSYNC)
        .sta(WSYNC)
        .sta(WSYNC);
    a.lda(0).sta(VSYNC);
    a.lda(43).abs(0x8d, TIM64T);
    a.zp(0xe6, FRAME).sta(CXCLR);
    a.label("vblank");
    a.abs(0xad, INTIM).branch(0xd0, "vblank");
    a.sta(WSYNC).sta(VBLANK);

    // The visible kernel. Y counts 192..1 and indexes five page-aligned tables.
    a.imm(0xa0, 192);
    a.label("line");
    a.sta(WSYNC).sta(HMOVE);
    a.abs(0xb9, TABLES[0]).sta(GRP0);
    a.abs(0xb9, TABLES[1]).sta(GRP1);
    a.abs(0xb9, TABLES[2]).zp(0x45, FRAME).sta(COLUBK);
    a.abs(0xb9, TABLES[3]).sta(PF1);
    a.abs(0xb9, TABLES[4]).sta(HMP0);
    a.raw(&[0x98]).imm(0x29, 7).sta(ENABL).sta(ENAM0).sta(RESBL);
    a.abs(0xb9, TABLES[2]).sta(PF2);
    a.zp(0xa5, CXP0FB);
    a.raw(&[0x88]).branch(0xd0, "line");

    a.lda(2).sta(WSYNC).sta(VBLANK);
    a.lda(36).abs(0x8d, TIM64T);
    a.zp(0xa5, FRAME)
        .sta(AUDF0)
        .lda(4)
        .sta(AUDC0)
        .lda(8)
        .sta(AUDV0);
    a.label("overscan");
    a.abs(0xad, INTIM).branch(0xd0, "overscan");
    a.sta(WSYNC).jmp("frame");

    let code = a.finish();
    let mut image = vec![0xea; 4096];
    image[..code.len()].copy_from_slice(&code);
    let mut state = 0xace1_u16;
    for (index, table) in TABLES.iter().enumerate() {
        let base = usize::from(table - ORIGIN);
        for entry in 0..193 {
            let bit = (state ^ (state >> 2) ^ (state >> 3) ^ (state >> 5)) & 1;
            state = (state >> 1) | (bit << 15);
            // Sparse graphics keep some lines empty: that is also typical.
            image[base + entry] = match (index, state & 7) {
                (0 | 1, 0..=2) => 0,
                (4, _) => u8::try_from(state >> 8).unwrap() & 0xf0,
                _ => u8::try_from(state >> 8).unwrap(),
            };
        }
    }
    image[0xffc..0xffe].copy_from_slice(&ORIGIN.to_le_bytes());
    image
}

struct Arenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Arenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 676],
            spans: vec![SourceSpan::default(); 676],
            codes: vec![PixelCode(0); 675 * 228],
        }
    }
}

struct Bench {
    machine: System<A2600>,
    recovery: top_core::Slot<top_core::a2600::Machine>,
    equality: top_core::Slot<top_core::a2600::Machine>,
    arenas: Arenas,
}

impl Bench {
    fn new() -> Self {
        let machine =
            System::a2600_power_on(Config::default(), kernel().into(), NonZeroU64::MIN).unwrap();
        Self {
            recovery: machine.slot(),
            equality: machine.slot(),
            machine,
            arenas: Arenas::new(),
        }
    }

    /// Run one captured field. Returns the field digest when asked.
    fn field(&mut self, digest: bool) -> Option<u64> {
        let start = self.machine.a2600_video_start();
        let begin = self.machine.cut().edge;
        let mut writer = FieldWriter::new(
            &mut self.arenas.lines,
            &mut self.arenas.spans,
            &mut self.arenas.codes,
        );
        let mut workspace = FrameWorkspace {
            recovery: &mut self.recovery,
            equality: &mut self.equality,
        };
        let run = self.machine.run_frame_video(
            &mut Play,
            Time::md(begin + MAX_FIELD_TICKS),
            &mut workspace,
            &mut writer,
        );
        assert!(
            matches!(run.outcome, RunOutcome::Reached(_)) && run.end.is_some(),
            "the kernel must end every field at a detected edge"
        );
        let field = start.finish(&self.machine, writer);
        black_box(field.codes.len());
        digest.then(|| field.digest().unwrap_or(0))
    }

    fn state(&self) -> String {
        use sha1::{Digest, Sha1};
        let mut out = vec![0; self.machine.a2600_positional_len()];
        self.machine
            .a2600_encode(&mut out, &mut self.machine.state_scratch())
            .unwrap();
        format!("{:x}", Sha1::digest(&out))
    }
}

fn parse(args: &[String], key: &str, default: u32) -> Result<u32, String> {
    args.windows(2)
        .find(|pair| pair[0] == key)
        .map_or(Ok(default), |pair| {
            pair[1].parse().map_err(|_| USAGE.into())
        })
}

fn hold(seconds: u64) {
    let mut bench = Bench::new();
    let hz = bench.machine.a2600_config().ticks_per_second();
    let until = |bench: &mut Bench, edge: u64| {
        while bench.machine.cut().edge < edge {
            bench.field(false);
        }
    };
    until(&mut bench, hz);
    println!("READY {}", std::process::id());
    std::io::stdout().flush().unwrap();
    let wait = || {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).unwrap();
    };
    wait();
    until(&mut bench, hz * (1 + seconds));
    println!("DONE");
    std::io::stdout().flush().unwrap();
    wait();
}

/// The session scenario: the kernel through `run_frame` with video and PCM.
struct SessionBench {
    session: top_session::A2600Session,
}

impl SessionBench {
    fn new() -> Self {
        let session = top_session::A2600Session::new(
            top_session::A2600Settings::new(Config::default()),
            kernel().into(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        Self { session }
    }

    fn field(&mut self) -> Option<top_session::FrameDigests> {
        use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, VideoOut};
        struct Sink(u64);
        impl top_host_api::AudioSink for Sink {
            fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
                self.0 += batch.frames.len() as u64;
            }
        }
        impl top_host_api::EffectSink for Sink {
            fn stage(&mut self, _: top_host_api::Effect) {}
        }
        let (mut audio, mut effects) = (Sink(0), Sink(0));
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        let outcome = self.session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        );
        if let VideoOut::Software(frame) = &out.video {
            black_box(frame.pixels.len());
        }
        assert_eq!(outcome, top_host_api::RunOutcome::FrameDone);
        black_box(audio.0);
        self.session.digests()
    }
}

fn run_session(fields: u32, warmup: u32) {
    let mut bench = SessionBench::new();
    let hz = bench.session.ticks_per_second();
    for _ in 0..warmup {
        bench.field();
    }
    let begin = bench.session.cut().edge;
    let wall = Instant::now();
    let ((), sample) = performance::measure(true, Stage::Presentation, |_| {
        for _ in 0..fields {
            bench.field();
        }
    });
    let wall = wall.elapsed();
    let ticks = bench.session.cut().edge - begin;
    let seconds = ticks as f64 / hz as f64;
    println!(
        "session: A2600Session::run_frame with video, PCM and presentation, kernel SHA-1 {}",
        sha1_hex(&kernel())
    );
    println!(
        "{fields} fields after {warmup} warm-up: {ticks} Md ticks = {seconds:.4} emulated s ({} ticks/field)",
        ticks / u64::from(fields)
    );
    if let Some(counts) = sample.instructions {
        let total = counts[Stage::Presentation as usize];
        println!(
            "host instructions: {total} total, {} per field, {:.0} per emulated second",
            total / u64::from(fields),
            total as f64 / seconds
        );
    } else {
        println!("host instructions: unavailable (PMU denied)");
    }
    println!(
        "wall: {:.3} ms/field, {:.2}x real time (quote only from a quiet run)",
        wall.as_secs_f64() * 1000. / f64::from(fields),
        seconds / wall.as_secs_f64()
    );
    let mut check = SessionBench::new();
    let mut folded = 0_u64;
    for _ in 0..warmup + fields {
        let digests = check.field();
        folded = folded.rotate_left(5) ^ digests.map_or(0, |d| d.vid2 ^ d.aud1.rotate_left(1));
    }
    let hash = check.session.state_hash().unwrap();
    println!("field digest fold {folded:016x} · state hash {hash:?}");
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "hold") {
        if args.get(1).map(String::as_str) != Some("kernel") {
            return Err(USAGE.into());
        }
        let seconds = args.get(2).and_then(|s| s.parse().ok()).ok_or(USAGE)?;
        hold(seconds);
        return Ok(());
    }
    let fields = parse(&args, "--fields", 120)?;
    let warmup = parse(&args, "--warmup", 60)?;
    if fields == 0 {
        return Err(USAGE.into());
    }
    if args.iter().any(|arg| arg == "--session") {
        run_session(fields, warmup);
        return Ok(());
    }
    let mut bench = Bench::new();
    let hz = bench.machine.a2600_config().ticks_per_second();
    for _ in 0..warmup {
        bench.field(false);
    }
    let begin = bench.machine.cut().edge;
    let wall = Instant::now();
    let ((), sample) = performance::measure(true, Stage::Presentation, |_| {
        for _ in 0..fields {
            bench.field(false);
        }
    });
    let wall = wall.elapsed();
    let ticks = bench.machine.cut().edge - begin;
    let seconds = ticks as f64 / hz as f64;
    println!(
        "kernel: reference two-sprite kernel, 4 KiB image SHA-1 {}",
        sha1_hex(&kernel())
    );
    println!(
        "{fields} fields after {warmup} warm-up: {ticks} Md ticks = {seconds:.4} emulated s ({} ticks/field)",
        ticks / u64::from(fields)
    );
    if let Some(counts) = sample.instructions {
        let total = counts[Stage::Presentation as usize];
        println!(
            "host instructions: {total} total, {} per field, {:.0} per emulated second",
            total / u64::from(fields),
            total as f64 / seconds
        );
    } else {
        println!("host instructions: unavailable (PMU denied)");
    }
    println!(
        "wall: {:.3} ms/field, {:.2}x real time (quote only from a quiet run)",
        wall.as_secs_f64() * 1000. / f64::from(fields),
        seconds / wall.as_secs_f64()
    );
    // Verification pass from a fresh machine: not part of the counted run.
    let mut check = Bench::new();
    let mut folded = 0_u64;
    for _ in 0..warmup + fields {
        folded = folded.rotate_left(5) ^ check.field(true).unwrap_or(0);
    }
    println!("video digest {folded:016x} · state SHA-1 {}", check.state());
    Ok(())
}

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    format!("{:x}", Sha1::digest(bytes))
}

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
