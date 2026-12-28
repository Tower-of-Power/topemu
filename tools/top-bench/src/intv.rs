// SPDX-License-Identifier: MPL-2.0
//! Mattel Intellivision (NTSC, PAL and NTSC + ECS) Exact session census (I5).
//!
//! # Synthetic firmware, GROM and cartridge
//!
//! 1. All three workloads boot through a project-authored 4,096-word Executive
//!    stub (`$1000..=$1FFF`) that jumps on reset (`$1000`) to `$5000` and on
//!    vertical-blank interrupt (`$1004`) to `$5003` inside a 16-bit synthetic
//!    cartridge (`$5000..=$53FF`), paired with a project-authored 2,048-byte
//!    GROM (`$3000..=$37FF`, four geometric 8×8 tile patterns repeated across
//!    slots `1..=255`). On `intv-ecs-ntsc`, three zeroed 4,096-word ECS ROM
//!    pages satisfy the board's firmware check while never executing. No retail
//!    firmware, GROM, ECS ROM or cartridge bytes are bundled.
//! 2. During the initial power-on STIC access window, setup configures Colour
//!    Stack mode (`$0021` read, `$0020` display enable), border colour blue
//!    (`$002C = 1`), colour stack (`$0028..=$002B = [2, 3, 5, 6]`), vertical
//!    delay (`$0031 = 1`), all eight moving objects (`$0000..=$0017`, mixing
//!    GROM/GRAM cards, double width/height, X/Y mirrors, behind-background
//!    priority and collision interaction), and four custom GRAM cards
//!    (`$3800..=$381F`).
//! 3. Setup then populates all 240 BACKTAB cells (`$0200..=$02EF`) with
//!    alternating GROM and GRAM cards advancing the colour stack, starts all
//!    three tone channels on the main AY-3-8914 (`$01F0..=$01FD`) and the
//!    optional ECS AY-3-8917 (`$00F0..=$00FD`), enables interrupts (`EIS`),
//!    and enters a main loop polling both hand-controller ports (`$01FE`,
//!    `$01FF`) and counting iterations in System RAM (`$0300`).
//! 4. Each vertical-blank ISR strobes display enable (`$0020`), increments the
//!    field counter in Scratch RAM (`$0100`) and ECS RAM (`$4040`, avoiding
//!    STIC write aliases at `$4000..=$403F`), reads and clears all eight MOB
//!    collision registers (`$0018..=$001F`, saving MOB 0's flags at `$0303`),
//!    animates all eight MOB X positions (`$0000..=$0007`), updates horizontal
//!    delay (`$0030`), mutates BACKTAB cell 0 (`$0200`) and sweeps tone A on
//!    both PSGs.
//!
//! Warm-up absorbs the initial short power-on field (24 lines before the first
//! boundary, `digests().is_none()`). Every measured field spans exactly
//! `2,688,120` ticks on NTSC (`161,079,525` Hz) or `319,488` ticks on PAL
//! (`16,000,000` Hz).
//!
//! # References
//!
//! - `crates/top-session/src/intv/mod.rs:14-64,173-345`.
//! - `crates/top-machine-intv/src/lib.rs:53-89`,
//!   `crates/top-machine-intv/src/board.rs:344-590`,
//!   `crates/top-machine-intv/src/output.rs:23-70`.
//! - `crates/top-intv/src/profile.rs:52-135`,
//!   `crates/top-intv/src/ecs.rs:12-30`.
//! - `crates/top-stic/src/timing.rs:43-77`,
//!   `crates/top-stic/src/object.rs:41-61`,
//!   `crates/top-stic/src/background.rs:48-70`.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::{
    cartridge::intv::{Features, RomSegment, Width},
    intv::{
        BoardProfile, Cartridge, ECS_ROM_WORDS, FIELD_LINES, Firmware, IntellivisionExt,
        LINE_CODES, MapDescription, Model, Units, VideoStandard,
    },
};
use top_host_api::{AudioSink, CoreSession, ExecutionReport, PcmBatch};
use top_runtime::performance::{self, Stage};
use top_session::intv::{IntvBoot, IntvSession};

use super::{Options, Report, Row, frame_with_audio, save_and_compare};

const WIDTH: usize = LINE_CODES;
const HEIGHT: usize = FIELD_LINES as usize;

/// Exact nominal field durations in milliseconds (`ticks_per_frame * 1000 / ticks_per_second`).
const FIELD_MS_NTSC: f64 = 2_688_120.0 * 1000.0 / 161_079_525.0;
const FIELD_MS_PAL: f64 = 319_488.0 * 1000.0 / 16_000_000.0;

const CART_BASE: u16 = 0x5000;
const CART_WORDS: usize = 0x0400;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Workload {
    Ntsc,
    Pal,
    EcsNtsc,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "intv-ntsc" => Some(Self::Ntsc),
            "intv-pal" => Some(Self::Pal),
            "intv-ecs-ntsc" => Some(Self::EcsNtsc),
            _ => None,
        }
    }

    const fn profile(self) -> BoardProfile {
        match self {
            Self::Ntsc => BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs: false,
            },
            Self::Pal => BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Pal,
                voice: false,
                ecs: false,
            },
            Self::EcsNtsc => BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs: true,
            },
        }
    }

    const fn field_ms(self) -> f64 {
        match self {
            Self::Ntsc | Self::EcsNtsc => FIELD_MS_NTSC,
            Self::Pal => FIELD_MS_PAL,
        }
    }
}

/// Tiny CP1610 word emitter for the synthetic `$5000..=$53FF` cartridge.
struct Asm {
    base: u16,
    words: Vec<u16>,
}

impl Asm {
    fn new(base: u16) -> Self {
        Self {
            base,
            words: Vec::new(),
        }
    }

    fn pc(&self) -> u16 {
        self.base + u16::try_from(self.words.len()).expect("synthetic cartridge fits in 1K words")
    }

    fn pad_to(&mut self, addr: u16) {
        let now = self.pc();
        assert!(addr >= now, "code at {now:#06x} overran {addr:#06x}");
        self.words
            .resize(self.words.len() + usize::from(addr - now), 0);
    }

    fn j(&mut self, addr: u16) {
        self.words
            .extend([0x0004, 0x0300 | ((addr >> 8) & 0x00fc), addr & 0x03ff]);
    }

    fn eis(&mut self) {
        self.words.push(0x0002);
    }

    fn incr(&mut self, reg: u8) {
        assert!(reg < 8);
        self.words.push(0x0008 | u16::from(reg));
    }

    fn decr(&mut self, reg: u8) {
        assert!(reg < 8);
        self.words.push(0x0010 | u16::from(reg));
    }

    fn movr(&mut self, src: u8, dst: u8) {
        assert!(src < 8 && dst < 8);
        self.words
            .push(0x0080 | (u16::from(src) << 3) | u16::from(dst));
    }

    fn xorr(&mut self, src: u8, dst: u8) {
        assert!(src < 8 && dst < 8);
        self.words
            .push(0x01c0 | (u16::from(src) << 3) | u16::from(dst));
    }

    fn mvii(&mut self, imm: u16, reg: u8) {
        assert!(reg < 8);
        self.words.extend([0x02b8 | u16::from(reg), imm]);
    }

    fn mvi_direct(&mut self, addr: u16, reg: u8) {
        assert!(reg < 8);
        self.words.extend([0x0280 | u16::from(reg), addr]);
    }

    fn mvo_direct(&mut self, reg: u8, addr: u16) {
        assert!(reg < 8);
        self.words.extend([0x0240 | u16::from(reg), addr]);
    }

    fn mvo_at(&mut self, reg: u8, ptr: u8) {
        assert!(reg < 8 && (1..=6).contains(&ptr));
        self.words
            .push(0x0240 | (u16::from(ptr) << 3) | u16::from(reg));
    }

    fn mvi_at(&mut self, ptr: u8, reg: u8) {
        assert!(reg < 8 && (1..=6).contains(&ptr));
        self.words
            .push(0x0280 | (u16::from(ptr) << 3) | u16::from(reg));
    }

    fn pshr(&mut self, reg: u8) {
        self.mvo_at(reg, 6);
    }

    fn pulr(&mut self, reg: u8) {
        self.mvi_at(6, reg);
    }

    fn addi(&mut self, imm: u16, reg: u8) {
        assert!(reg < 8);
        self.words.extend([0x02f8 | u16::from(reg), imm]);
    }

    fn andi(&mut self, imm: u16, reg: u8) {
        assert!(reg < 8);
        self.words.extend([0x03b8 | u16::from(reg), imm]);
    }

    fn xori(&mut self, imm: u16, reg: u8) {
        assert!(reg < 8);
        self.words.extend([0x03f8 | u16::from(reg), imm]);
    }

    fn branch(&mut self, cond: u16, target: u16) {
        let next = self.pc() + 2;
        if target >= next {
            self.words.extend([0x0200 | cond, target - next]);
        } else {
            self.words.extend([0x0220 | cond, next - target - 1]);
        }
    }

    fn b(&mut self, target: u16) {
        self.branch(0, target);
    }

    fn bneq(&mut self, target: u16) {
        self.branch(0x0c, target);
    }

    fn write_imm(&mut self, addr: u16, value: u16) {
        self.mvii(value, 0);
        self.mvo_direct(0, addr);
    }
}

/// 10-bit Executive stub: `$1000` jumps to `$5000`, `$1004` jumps to `$5003`.
fn executive_stub() -> Vec<u16> {
    let mut rom = vec![0; 4096];
    let jump = |addr: u16| [0x0004, 0x0300 | ((addr >> 8) & 0x00fc), addr & 0x03ff];
    rom[0..3].copy_from_slice(&jump(CART_BASE));
    rom[4..7].copy_from_slice(&jump(CART_BASE + 3));
    rom
}

/// Project-authored 2 KiB GROM: slot 0 blank, slots 1..=255 cycle four 8×8 shapes.
fn grom_stub() -> Vec<u8> {
    const PATTERNS: [[u8; 8]; 4] = [
        [0x7e, 0x81, 0xa5, 0x81, 0x99, 0x81, 0x7e, 0x00],
        [0xcc, 0x66, 0x33, 0x99, 0xcc, 0x66, 0x33, 0x00],
        [0x18, 0x3c, 0x7e, 0xff, 0x7e, 0x3c, 0x18, 0x00],
        [0xff, 0x42, 0x24, 0x18, 0x24, 0x42, 0xff, 0x00],
    ];
    let mut rom = vec![0; 2048];
    for card in 1..256 {
        let pattern = PATTERNS[(card - 1) % PATTERNS.len()];
        rom[card * 8..card * 8 + 8].copy_from_slice(&pattern);
    }
    rom
}

fn emit_psg_setup(asm: &mut Asm, base: u16, periods: [u16; 3], levels: [u16; 3]) {
    for (ch, period) in periods.into_iter().enumerate() {
        let ch = u16::try_from(ch).expect("3 PSG channels");
        asm.write_imm(base + ch, period & 0xff);
        asm.write_imm(base + 4 + ch, (period >> 8) & 0x0f);
    }
    asm.write_imm(base + 8, 0x38); // Enable tones A, B, C; disable noise; ports input.
    for (ch, level) in levels.into_iter().enumerate() {
        let ch = u16::try_from(ch).expect("3 PSG channels");
        asm.write_imm(base + 11 + ch, level);
    }
}

fn emit_isr(asm: &mut Asm) {
    for reg in [0, 1, 2, 3, 4] {
        asm.pshr(reg);
    }
    // Strobe display enable inside the VBlank register window.
    asm.mvo_direct(0, 0x0020);

    // Increment field counter in Scratch RAM ($0100) and mirror to ECS RAM ($4040).
    asm.mvi_direct(0x0100, 1);
    asm.incr(1);
    asm.mvo_direct(1, 0x0100);
    asm.mvo_direct(1, 0x4040);

    // Save MOB 0 collision flags in System RAM ($0303, full 16-bit word), then clear all 8 ($0018..=$001F).
    asm.mvi_direct(0x0018, 0);
    asm.mvo_direct(0, 0x0303);
    asm.mvii(0x0018, 4);
    asm.mvii(8, 2);
    asm.mvii(0, 0);
    let clear_coll = asm.pc();
    asm.mvo_at(0, 4);
    asm.decr(2);
    asm.bneq(clear_coll);

    // Animate all 8 MOB X positions ($0000..=$0007): paired positions guarantee
    // both MOB-to-MOB and MOB-to-background collisions every field.
    asm.movr(1, 3);
    asm.andi(0x003f, 3);
    asm.addi(16, 3); // Base X in 16..=79 (always visible).
    asm.mvii(0x0000, 4);
    asm.mvii(4, 2); // 4 pairs = 8 MOBs.
    let mob_loop = asm.pc();
    // Even MOB: VISB | INTR | XSIZE (0x0700) | X.
    asm.movr(3, 0);
    asm.addi(0x0700, 0);
    asm.mvo_at(0, 4);
    // Odd MOB: VISB | INTR (0x0300) | (X + 4).
    asm.movr(3, 0);
    asm.addi(0x0304, 0);
    asm.mvo_at(0, 4);
    asm.addi(16, 3);
    asm.decr(2);
    asm.bneq(mob_loop);

    // Update horizontal delay ($0030 = field & 7).
    asm.movr(1, 0);
    asm.andi(0x0007, 0);
    asm.mvo_direct(0, 0x0030);

    // Mutate BACKTAB cell 0 ($0200) foreground colour every field.
    asm.addi(0x2008, 0);
    asm.mvo_direct(0, 0x0200);

    // Sweep tone A period low byte on main PSG ($01F0) and ECS PSG ($00F0).
    asm.movr(1, 0);
    asm.andi(0x003f, 0);
    asm.addi(0x0080, 0);
    asm.mvo_direct(0, 0x01f0);
    asm.addi(0x0020, 0);
    asm.mvo_direct(0, 0x00f0);

    for reg in [4, 3, 2, 1, 0] {
        asm.pulr(reg);
    }
    asm.pulr(7); // Return from interrupt.
}

fn cartridge_words() -> Vec<u16> {
    const MOB_X: [u16; 8] = [
        0x0710, 0x0314, 0x0720, 0x0324, 0x0730, 0x0334, 0x0740, 0x0344,
    ];
    const MOB_Y: [u16; 8] = [
        0x0010, 0x0110, 0x0420, 0x0920, 0x0030, 0x0130, 0x0440, 0x0940,
    ];
    const MOB_ATTR: [u16; 8] = [
        0x0807, // GRAM 0, white
        0x1809, // GRAM 1, light blue
        0x100a, // GROM 1, orange
        0x1814, // GRAM 2, pink
        0x1016, // GROM 2, yellow-green
        0x281f, // GRAM 3, white, behind background
        0x1019, // GROM 3, light blue
        0x1802, // GRAM 0, orange
    ];

    let mut asm = Asm::new(CART_BASE);
    let setup_addr = CART_BASE + 0x0080;
    let isr_addr = CART_BASE + 0x0006;

    // $5000: jump to setup; $5003: jump to VBlank ISR.
    asm.j(setup_addr);
    asm.j(isr_addr);
    emit_isr(&mut asm);
    asm.pad_to(setup_addr);

    // Set stack pointer R6 = $02F1 (above BACKTAB, below $0300 work variables).
    asm.mvii(0x02f1, 6);

    // --- Phase 1: STIC registers (runs well inside initial Register window) ---
    asm.write_imm(0x002c, 1); // Border colour: blue.
    for (idx, colour) in [2_u16, 3, 5, 6].into_iter().enumerate() {
        asm.write_imm(0x0028 + u16::try_from(idx).unwrap(), colour);
    }
    asm.write_imm(0x0030, 0); // Horizontal delay 0.
    asm.write_imm(0x0031, 1); // Vertical delay 1.
    asm.write_imm(0x0032, 0); // Border extension off.

    // 8 MOBs: Y positions (paired rows, mixed double height & X/Y flips) and attributes.
    for i in 0..8_u16 {
        let idx = usize::from(i);
        asm.write_imm(i, MOB_X[idx]);
        asm.write_imm(0x0008 + i, MOB_Y[idx]);
        asm.write_imm(0x0010 + i, MOB_ATTR[idx]);
    }
    asm.mvi_direct(0x0021, 0); // Read $0021: select Colour Stack mode.
    asm.mvo_direct(0, 0x0020); // Write $0020: display enable strobe.

    // --- Phase 2: GRAM (4 custom 8x8 cards at $3800..=$381F, inside Graphics window) ---
    asm.mvii(0x3800, 4);
    asm.mvii(32, 2);
    asm.mvii(0x00aa, 0);
    let gram_loop = asm.pc();
    asm.mvo_at(0, 4);
    asm.xori(0x00ff, 0);
    asm.decr(2);
    asm.bneq(gram_loop);

    // --- Phase 3: BACKTAB ($0200..=$02EF, 240 cells = 120 alternating pairs) ---
    asm.mvii(0x0200, 4);
    asm.mvii(120, 2);
    asm.mvii(0x200f, 0); // GROM card 1, white fg, advance colour stack.
    asm.mvii(0x0800, 1); // GRAM card 0, black fg, keep colour stack.
    let bt_loop = asm.pc();
    asm.mvo_at(0, 4);
    asm.mvo_at(1, 4);
    asm.decr(2);
    asm.bneq(bt_loop);

    // --- Phase 4: Main AY-3-8914 & optional ECS AY-3-8917 ---
    emit_psg_setup(&mut asm, 0x01f0, [128, 192, 256], [15, 12, 10]);
    emit_psg_setup(&mut asm, 0x00f0, [160, 224, 320], [15, 13, 11]);

    // Clear counters and enable vertical-blank interrupts.
    asm.write_imm(0x0100, 0);
    asm.write_imm(0x0300, 0);
    asm.write_imm(0x0303, 0);
    asm.write_imm(0x4040, 0);
    asm.mvii(0, 2);
    asm.eis();

    // Main loop: poll both controller ports ($01FF left, $01FE right) and count.
    let main_loop = asm.pc();
    asm.mvi_direct(0x01ff, 0);
    asm.mvo_direct(0, 0x0301);
    asm.mvi_direct(0x01fe, 1);
    asm.xorr(0, 1);
    asm.mvo_direct(1, 0x0302);
    asm.incr(2);
    asm.mvo_direct(2, 0x0300);
    asm.b(main_loop);

    assert!(
        asm.words.len() <= CART_WORDS,
        "cartridge program exceeded 1K words"
    );
    asm.words.resize(CART_WORDS, 0);
    asm.words
}

fn words_sha1(words: &[u16]) -> String {
    let mut hash = Sha1::new();
    for word in words {
        hash.update(word.to_be_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn boot(workload: Workload, cart_words: Vec<u16>, exec: Vec<u16>) -> Result<IntvSession, String> {
    let profile = workload.profile();
    let map = MapDescription {
        rom: vec![RomSegment {
            image_offset: 0,
            start: CART_BASE,
            end: CART_BASE + u16::try_from(cart_words.len() - 1).expect("cartridge length"),
            width: Width::Sixteen,
            page: None,
        }],
        ram: Vec::new(),
        features: Features::default(),
    };
    let cartridge = Cartridge::new(map, cart_words.into_boxed_slice())
        .map_err(|error| format!("Intellivision benchmark cartridge: {error:?}"))?;
    let firmware = Firmware {
        executive: exec.into_boxed_slice(),
        grom: grom_stub().into_boxed_slice(),
        extension: None,
        ecs_rom: profile
            .ecs
            .then(|| vec![0; ECS_ROM_WORDS].into_boxed_slice()),
    };
    IntvSession::boot(
        IntvBoot {
            profile,
            firmware,
            units: Units {
                cartridge: Some(cartridge),
                speech_rom: None,
            },
        },
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("Intellivision benchmark launch: {error:?}"))
}

#[derive(Default)]
struct Audio {
    next: u64,
    invalid: bool,
}

impl AudioSink for Audio {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.invalid |= pcm.first != self.next
            || pcm.rate.numerator != 48_000
            || pcm.rate.denominator != NonZeroU64::MIN;
        self.next += black_box(pcm.frames).len() as u64;
    }
}

fn fields(
    session: &mut IntvSession,
    audio: &mut Audio,
    count: u32,
    require_complete: bool,
) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        let picture = frame_with_audio(session, audio)?;
        if (picture.width as usize, picture.height as usize) != (WIDTH, HEIGHT)
            || picture.pixels.len() != WIDTH * HEIGHT * 4
        {
            return Err("incomplete Intellivision picture".into());
        }
        width = picture.width;
        if audio.invalid || audio.next != session.system().intv_audio_position() {
            return Err("incomplete Intellivision audio".into());
        }
        if require_complete && session.digests().is_none() {
            return Err("incomplete Intellivision field digests".into());
        }
    }
    Ok(width)
}

pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let cart = cartridge_words();
    let exec = executive_stub();
    let sha1 = words_sha1(&cart);
    let firmware_sha1 = Some(words_sha1(&exec));
    let mut session = boot(workload, cart, exec)?;
    if session.execution() != Some(ExecutionReport::EXACT) {
        return Err("Intellivision benchmark requires Exact".into());
    }
    let video = workload.profile().video;
    let mut audio = Audio::default();
    fields(&mut session, &mut audio, opts.warmup, false)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(&mut session, &mut audio, opts.fields, true)
    });
    let width = width?;
    let ticks = session.cut().edge - start;
    let expected = u64::from(opts.fields) * video.ticks_per_frame();
    if ticks != expected {
        return Err("unexpected Intellivision field duration".into());
    }
    let hz = session.ticks_per_second().get();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field · {:.2}x real time",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string()),
        workload.field_ms() / milliseconds_per_field
    );
    let row = Row {
        instructions_per_second,
        host_instructions,
        work: ticks,
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1,
        firmware_sha1,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: instructions_per_second,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(name, row)]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::PixelFormat;

    #[derive(Default)]
    struct Samples(Vec<[i16; 2]>);

    impl AudioSink for Samples {
        fn push(&mut self, pcm: PcmBatch<'_>) {
            self.0.extend_from_slice(pcm.frames);
        }
    }

    fn pixels(frame: &top_host_api::FrameRef<'_>) -> Vec<u32> {
        frame
            .pixels
            .chunks_exact(4)
            .map(|p| u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff)
            .collect()
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn intv_workloads_render_backtab_mobs_collisions_and_sound() {
        let mut ntsc_pictures = Vec::new();
        let mut ntsc_audio = Vec::new();
        for (workload, pcm_range) in [
            (Workload::Ntsc, 800..=803),
            (Workload::Pal, 957..=960),
            (Workload::EcsNtsc, 800..=803),
        ] {
            let mut session = boot(workload, cartridge_words(), executive_stub()).unwrap();
            assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
            let video = workload.profile().video;
            let expected_ms =
                video.ticks_per_frame() as f64 * 1000.0 / video.ticks_per_second() as f64;
            assert!((workload.field_ms() - expected_ms).abs() < 1e-9);

            // Warm up 2 fields: field 0 is the short power-on field; field 1 completes
            // setup and runs the first VBlank ISR.
            fields(&mut session, &mut Audio::default(), 2, false).unwrap();

            let mut digests = Vec::new();
            for step in 0_u16..2 {
                let mut sound = Samples::default();
                let frame = frame_with_audio(&mut session, &mut sound).unwrap();
                assert_eq!(frame.format, PixelFormat::Xrgb8888);
                assert_eq!((frame.width, frame.height, frame.pitch), (189, 240, 756));
                let rgb = pixels(&frame);
                assert_eq!(rgb.len(), 189 * 240);

                // Active colours: border blue, colour stack (red, tan, green, yellow),
                // and MOB foregrounds (white, light blue, orange, pink, yellow-green).
                for colour in [
                    0x0000_2dff, // blue border
                    0x00ff_3d10, // red colour stack 0
                    0x00c9_cfab, // tan colour stack 1
                    0x0000_a756, // green colour stack 2
                    0x00fa_ea50, // yellow colour stack 3
                    0x00ff_fcff, // white MOB/card fg
                    0x0024_b8ff, // light blue MOB
                    0x00ff_b41f, // orange MOB
                    0x00ff_4e57, // pink MOB
                    0x0075_cc80, // yellow-green MOB
                ] {
                    assert!(rgb.contains(&colour), "{workload:?} missing {colour:#08x}");
                }

                // Active 48 kHz stereo PCM with non-constant waveform.
                assert!(pcm_range.contains(&sound.0.len()), "{:?}", sound.0.len());
                assert!(sound.0.iter().all(|pair| pair[0] == pair[1]));
                let min = sound.0.iter().map(|pair| pair[0]).min().unwrap();
                let max = sound.0.iter().map(|pair| pair[0]).max().unwrap();
                assert!(max > min, "{workload:?} silent PCM");

                let board = session.system().machine().board();
                // VBlank ISR ran each field ($0100), MOB 0 recorded MOB+background
                // collisions ($0303), and main loop counted iterations ($0300) while
                // polling controllers ($0301 = $FF).
                let field_count = board.ram().read_scratch(0);
                let collisions = board.ram().read_system(0x0103);
                let work = board.ram().read_system(0x0100);
                let left_port = board.ram().read_system(0x0101);
                // PAL's 6,400-cycle VBlank interrupt hold outlasts the cold-boot
                // setup (~6,170 cycles) so field 0's interrupt fires on EIS;
                // NTSC's 2,907-cycle hold ends before EIS so the first ISR runs
                // on field 1.
                let expected_fields = match workload {
                    Workload::Ntsc | Workload::EcsNtsc => 2 + step,
                    Workload::Pal => 3 + step,
                };
                assert_eq!(
                    field_count, expected_fields,
                    "{workload:?} field_count={field_count}"
                );
                assert_ne!(
                    collisions & 0x0002,
                    0,
                    "{workload:?} expected MOB 0-1 collision"
                );
                assert_ne!(
                    collisions & 0x0100,
                    0,
                    "{workload:?} expected MOB 0-BG collision"
                );
                assert!(work > 0, "{workload:?} main loop did not run");
                assert_eq!(left_port, 0x00ff);
                if workload == Workload::EcsNtsc {
                    assert_eq!(
                        board.ecs_ram().unwrap()[0x40],
                        u8::try_from(field_count).unwrap()
                    );
                }

                let digest = session.digests().expect("complete field digests");
                digests.push(digest);
                if workload == Workload::Ntsc {
                    ntsc_pictures.push(digest.vid2);
                    ntsc_audio.push(digest.aud1);
                } else if workload == Workload::EcsNtsc {
                    // ECS adds a second PSG without changing video output.
                    assert_eq!(digest.vid2, ntsc_pictures[usize::from(step)]);
                    assert_ne!(digest.aud1, ntsc_audio[usize::from(step)]);
                }
            }
            // Animation changes picture and audio across consecutive fields.
            assert_ne!(digests[0].vid2, digests[1].vid2);
            assert_ne!(digests[0].aud1, digests[1].aud1);
        }
    }

    #[test]
    fn intv_census_excludes_warmup_and_compares_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let mut reports = Vec::new();
        for (name, workload, hz, ticks) in [
            ("intv-ntsc", Workload::Ntsc, 161_079_525_u64, 2_688_120_u64),
            ("intv-pal", Workload::Pal, 16_000_000, 319_488),
            ("intv-ecs-ntsc", Workload::EcsNtsc, 161_079_525, 2_688_120),
        ] {
            let opts = Options {
                workload: name.into(),
                warmup: 2,
                fields: 2,
                json: Some(path.clone()),
                baseline: None,
                threshold: 3.0,
                wall_only: true,
                exhaustive: false,
                snes_export: None,
                snes_hold: false,
                early_starts: false,
                family: None,
                firmware: None,
            };
            run(workload, &opts, None).unwrap();
            let mut report: Report =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(report.sha1, words_sha1(&cartridge_words()));
            assert_eq!(report.firmware_sha1, Some(words_sha1(&executive_stub())));
            assert_eq!((report.warmup, report.fields, report.width), (2, 2, 189));
            assert_eq!((report.hz, report.ticks), (hz, 2 * ticks));
            let row_key = format!("Exact ({name})");
            let row = &report.stages[&row_key];
            assert_eq!(row.work, report.ticks);
            assert_eq!(row.host_instructions, None);
            assert_eq!(row.instructions_per_second, None);
            assert_eq!(report.plain_instructions_per_second, None);

            // Final state hash matches an independent boot run for warmup + fields.
            let mut reference = boot(workload, cartridge_words(), executive_stub()).unwrap();
            fields(&mut reference, &mut Audio::default(), 4, false).unwrap();
            assert_eq!(report.state, reference.state_hash().unwrap(), "{name}");

            // Simulate PMU counts to verify --compare parity and regression gating.
            report.plain_instructions_per_second = Some(1_000_000);
            report
                .stages
                .get_mut(&row_key)
                .unwrap()
                .instructions_per_second = Some(1_000_000);
            let mut within =
                serde_json::from_slice::<Report>(&serde_json::to_vec(&report).unwrap()).unwrap();
            within.plain_instructions_per_second = Some(1_020_000);
            within
                .stages
                .get_mut(&row_key)
                .unwrap()
                .instructions_per_second = Some(1_020_000);
            assert!(crate::compare(&report, &within, 3.0).is_ok());

            within
                .stages
                .get_mut(&row_key)
                .unwrap()
                .instructions_per_second = Some(1_040_000);
            let err = crate::compare(&report, &within, 3.0).unwrap_err();
            assert!(err.contains(&row_key), "{err}");

            // Different workloads are never compatible baselines.
            for previous in &reports {
                let err = crate::compare(previous, &report, 3.0).unwrap_err();
                assert!(err.contains("incompatible baseline"), "{err}");
            }
            reports.push(report);
        }
    }
}
