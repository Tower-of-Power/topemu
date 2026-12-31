// SPDX-License-Identifier: MPL-2.0
//! A Dreamcast whose SH-4 blocks run as host code is the Dreamcast of the
//! reference loop (ADR-0095 §7).
//!
//! A program of our own does everything that can catch a stale or a wrong
//! block: loads, stores, FPU arithmetic, an interrupt in every vertical blank,
//! a store over its own code, and a DMA of the SH-4 over a routine that it
//! calls all the time. What it works out goes to the screen, to the sound
//! memory and to the registers, so the picture, the sound and the state show
//! every difference.
//!
//! The Dreamcast has no input recordings yet, so the part of ADR-0076 §7.4
//! about them is not tested here.

use top_host_api::{
    AudioSink, CoreSession, DC_SH4, DcNativeState, DcNativeView, Effect, EffectSink,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, PcmBatch, Probe, ResetKind, Rule,
    RuleSelector, RunControl, RunOutcome, StateContext, Time, VideoOut,
};
use top_session::FrameDigests;

use super::*;

/// Offsets from `REGISTERS` and values.
const SETUP: [(u32, u32); 13] = [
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
];
const REGISTERS: u32 = 0xA05F_8000;
/// What the screen shows first.
const PICTURE: u32 = 0xA510_0000;
/// A voice that repeats the first four samples of the sound memory.
const VOICE: [(u32, u32); 10] = [
    (0xA070_2800, 0x000F),
    (0xA070_0008, 0),
    (0xA070_000C, 4),
    (0xA070_0010, 31),
    (0xA070_0014, (0x0F << 10) | (0x1F << 5) | 0x1F),
    (0xA070_0018, 0x0E << 11),
    (0xA070_0024, 0x0F00),
    (0xA070_0028, 0x0020),
    (WAVE + 4, 0xC000_C000),
    (0xA070_0000, (1 << 15) | (1 << 14) | (1 << 9)),
];
const WAVE: u32 = 0xA080_0000;

/// Normal interrupts: their state, and the mask of level 6.
const INTERRUPTS: u32 = 0xA05F_6900;
const MASK: u32 = 0xA05F_6930;
const VBLANK_IN: u32 = 1 << 3;

const SAR0: u32 = 0xFFA0_0000;
const DAR0: u32 = 0xFFA0_0004;
const DMATCR0: u32 = 0xFFA0_0008;
const CHCR0: u32 = 0xFFA0_000C;
const DMAOR: u32 = 0xFFA0_0040;
/// Longwords by auto request, both addresses going up, enabled.
const COPY: u32 = (1 << 14) | (1 << 12) | (4 << 8) | (3 << 4) | 1;

/// Main memory without a cache.
const RAM: u32 = 0xAC00_0000;
/// Offsets in main memory. The code page of the routine is what the DMA fills,
/// with one of its two versions.
const LOOP: u32 = 0x1000;
const ROUTINE: u32 = 0x2000;
const VERSIONS: u32 = 0x3000;
const PAGE: u32 = 0x400;
/// The counter of the loop, and the address of the version copied last.
const COUNTER: u32 = 0x4000;
const SOURCE: u32 = 0x4004;
/// Turns of the loop between two stores over its own code. There are some in
/// each field.
const TURNS: u32 = 5_000;

/// Offsets in the boot ROM.
const HANDLER: usize = 0x200;
const CONSTANTS: usize = 0x300;
const IMAGE: usize = 0x1_0000;

const NOP: u16 = 0x0009;
/// The instruction that changes: `add #1,r2` and `add #5,r2`.
const ONE: u16 = 0x7201;
const FIVE: u16 = 0x7205;
/// Its place in the loop, and the place of the store over it.
const CHANGED: usize = 11;
const CHANGE: usize = 21;

/// Displacement of a branch at `at` to the start of the loop.
fn back(at: usize) -> u16 {
    u16::try_from(at + 2).unwrap().wrapping_neg()
}

/// The code in main memory, from [`LOOP`] on.
fn image() -> Vec<u8> {
    let turn = [
        0x6082,
        0x7001,
        0x2802, // mov.l @r8,r0; add #1,r0; mov.l r0,@r8
        0x405A,
        0xF02D, // lds r0,FPUL; float FPUL,fr0
        0xF100,
        0xF91A, // fadd fr0,fr1; fmov.s fr1,@r9
        0x6103,
        0x4108,
        0x321C, // mov r0,r1; shll2 r1; add r1,r2
        0x220A,
        ONE, // xor r0,r2; add #1,r2
        0x6329,
        0x323C,
        0x2A22, // swap.w r2,r3; add r3,r2; mov.l r2,@r10
        0x4B0B,
        NOP, // jsr @r11; nop
        0x4C10,
        0x8B00 | (back(18) & 0xFF), // dt r12; bf to the start
        0x6023,
        0xC200, // mov r2,r0; mov.l r0,@(0,GBR)
        0x2ED1,
        0x2DFA, // mov.w r13,@r14; xor r15,r13
        0x6C73, // mov r7,r12
        0xA000 | (back(24) & 0xFFF),
        NOP, // bra to the start; nop
    ];
    assert_eq!((turn[CHANGED], turn[CHANGE]), (ONE, 0x2ED1));
    let versions = [
        // add #3,r4; xor r4,r5; add r5,r4; swap.w r4,r5; rts; add #1,r6
        [0x7403, 0x254A, 0x345C, 0x6549, 0x000B, 0x7601],
        // add #7,r4; xor r4,r5; add r5,r4; swap.w r4,r6; rts; add #2,r6
        [0x7407, 0x254A, 0x345C, 0x6649, 0x000B, 0x7602],
    ];
    let mut words = vec![NOP; ((VERSIONS + 2 * PAGE - LOOP) / 2) as usize];
    let mut put = |offset: u32, code: &[u16]| {
        let at = ((offset - LOOP) / 2) as usize;
        words[at..at + code.len()].copy_from_slice(code);
    };
    put(LOOP, &turn);
    put(ROUTINE, &versions[0]);
    put(VERSIONS, &versions[0]);
    put(VERSIONS + PAGE, &versions[1]);
    words.into_iter().flat_map(u16::to_le_bytes).collect()
}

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

fn boot_rom() -> Box<[u8]> {
    let image = image();
    let mut program = Program {
        rom: vec![0; 0x20_0000],
        at: 0,
        constants: CONSTANTS,
    };
    program.rom[IMAGE..][..image.len()].copy_from_slice(&image);
    program
        .set(2, 0xA000_0000 + u32::try_from(IMAGE).unwrap())
        .set(3, RAM + LOOP)
        .set(4, u32::try_from(image.len() / 4).unwrap())
        // mov.l @r2+,r0; mov.l r0,@r3; add #4,r3; dt r4; bf to the start
        .code(&[0x6026, 0x2302, 0x7304, 0x4410, 0x8BFA]);
    for (offset, value) in SETUP {
        program.store(REGISTERS + offset, value);
    }
    for (address, value) in VOICE {
        program.store(address, value);
    }
    program
        .store(RAM + SOURCE, VERSIONS)
        .store(MASK, VBLANK_IN)
        // ldc r0,GBR
        .set(0, WAVE)
        .code(&[0x401E])
        // ldc r0,VBR: an interrupt goes to VBR + 600.
        .set(0, 0xA000_0000 + u32::try_from(HANDLER).unwrap() - 0x600)
        .code(&[0x402E])
        // ldc r0,SR: privileged, bank 0, every interrupt level.
        .set(0, 0x4000_0000)
        .code(&[0x400E]);
    for (register, value) in [
        (7, TURNS),
        (8, RAM + COUNTER),
        (9, PICTURE + 4),
        (10, PICTURE),
        (11, RAM + ROUTINE),
        (12, TURNS),
        (13, FIVE.into()),
        (14, RAM + LOOP + 2 * u32::try_from(CHANGED).unwrap()),
        (15, u32::from(ONE ^ FIVE)),
        (0, RAM + LOOP),
    ] {
        program.set(register, value);
    }
    program.code(&[0x402B, NOP]); // jmp @r0; nop
    assert!(program.at <= HANDLER);

    // The handler has its own r0 to r7. It copies the other version.
    program.at = HANDLER;
    program
        .set(1, RAM + SOURCE)
        .set(2, PAGE)
        // mov.l @r1,r0; xor r2,r0; mov.l r0,@r1; mov r0,r3
        .code(&[0x6012, 0x202A, 0x2102, 0x6303])
        // The end flag goes away with a zero after it was read.
        .set(1, CHCR0)
        .code(&[0x6012]) // mov.l @r1,r0
        .store(CHCR0, 0)
        .set(2, 0x0C00_0000)
        .set(1, SAR0)
        .code(&[0x332C, 0x2132]) // add r2,r3; mov.l r3,@r1
        .store(DAR0, 0x0C00_0000 + ROUTINE)
        .store(DMATCR0, PAGE / 4)
        .store(DMAOR, 1)
        .store(CHCR0, COPY)
        .store(INTERRUPTS, VBLANK_IN)
        // mov.l @r1,r2; rte; nop
        .code(&[0x6212, 0x002B, NOP]);
    assert!(program.at <= CONSTANTS && program.constants <= IMAGE);
    program.rom.into()
}

#[derive(Clone, Copy, Debug)]
enum Way {
    /// The reference loop.
    Exact,
    /// Cached blocks in the interpreter.
    Blocks,
    /// Cached blocks as host code.
    Native,
}

fn select(session: &mut DcSession, way: Way) {
    session.set_play(!matches!(way, Way::Exact));
    if matches!(way, Way::Native) {
        session.set_native_blocks(native_blocks());
        assert_eq!(native(session).state, DcNativeState::Active);
    }
}

/// On the heap: several consoles do not fit on the stack of a test thread.
fn boot(way: Way) -> Box<DcSession> {
    let session = DcSession::boot_console(
        ConsoleProfile {
            cable: Cable::Vga,
            ..ConsoleProfile::default()
        },
        boot_rom(),
        DiscSet::default(),
        CivilTime::Y2000,
        NonZeroU64::MIN,
        render_pool(),
    )
    .unwrap();
    let mut session = Box::new(session);
    select(&mut session, way);
    session
}

fn native(session: &DcSession) -> DcNativeView {
    session.native_blocks().expect("a backend was set")
}

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// Index of the first sample, and the samples.
#[derive(Default)]
struct Sound(Option<u64>, Vec<[i16; 2]>);

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.get_or_insert(batch.first);
        self.1.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

/// Runs one field, or to the stop of a rule. Gives the pixels too.
fn advance(session: &mut DcSession, control: RunControl) -> (RunOutcome, Vec<u8>, Sound) {
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(control, &mut out);
    let pixels = if let VideoOut::Software(frame) = out.video {
        frame.pixels.to_vec()
    } else {
        Vec::new()
    };
    (outcome, pixels, sound)
}

/// What a field leaves behind.
struct Field {
    pixels: Vec<u8>,
    sound: Sound,
    digests: Option<FrameDigests>,
    cut: Time,
    state: u64,
    file: Vec<u8>,
}

fn field(session: &mut DcSession) -> Field {
    let (outcome, pixels, sound) = advance(session, RETAIN);
    assert_eq!(outcome, RunOutcome::FrameDone);
    Field {
        pixels,
        sound,
        digests: session.digests(),
        cut: session.cut(),
        state: session.state_hash().unwrap(),
        file: session.save_bytes(StateContext::File).unwrap(),
    }
}

#[track_caller]
fn assert_same(field: &Field, wanted: &Field, what: &str) {
    assert_eq!(field.cut, wanted.cut, "cut {what}");
    assert_eq!(field.state, wanted.state, "state {what}");
    assert!(field.file == wanted.file, "state file {what}");
    assert!(field.pixels == wanted.pixels, "picture {what}");
    assert_eq!(field.sound.0, wanted.sound.0, "place of the sound {what}");
    assert!(field.sound.1 == wanted.sound.1, "sound {what}");
    assert_eq!(field.digests, wanted.digests, "digests {what}");
}

/// First byte of the routine that the DMA replaces.
fn version(session: &DcSession) -> u8 {
    session.system().machine().main_memory()[ROUTINE as usize]
}

#[test]
fn host_code_gives_every_field_of_the_reference_loop() {
    const FIELDS: usize = 5;
    let mut exact = boot(Way::Exact);
    let mut others = [Way::Blocks, Way::Native].map(|way| (way, boot(way)));
    let mut wanted = Vec::new();
    let mut versions = Vec::new();
    for number in 0..FIELDS {
        let reference = field(&mut exact);
        for (way, session) in &mut others {
            let what = format!("of field {number} with {way:?}");
            assert_same(&field(session), &reference, &what);
        }
        wanted.push(reference);
        versions.push(version(&exact));
    }

    // The program did what this test needs.
    let last = &wanted[FIELDS - 2..];
    assert!(last[0].pixels != last[1].pixels, "the picture stands still");
    assert!(last[0].sound.1 != last[1].sound.1, "the sound stands still");
    assert!(last.iter().all(|field| field.digests.is_some()));
    assert_ne!(versions[FIELDS - 2], versions[FIELDS - 1], "no DMA");
    assert!(others[0].1.native_blocks().is_none());
    let view = native(&others[1].1);
    assert_eq!(view.state, DcNativeState::Active);
    assert!(view.compiled > 0 && view.runs > 10_000, "{view:?}");
    assert!(view.released > 10, "the code never changed: {view:?}");
    assert!(
        view.native_instructions * 4 > view.block_instructions
            && view.native_instructions < view.block_instructions,
        "{view:?}"
    );
}

/// Goes on to the `times`th store of the loop over its own code. That is a cut
/// in the middle of a field, with an instruction in the cache that is about to
/// change.
fn stop_in_a_field(session: &mut DcSession, times: usize) {
    let rule = Rule {
        source: DC_SH4,
        selector: RuleSelector::Instruction {
            pc: RAM + LOOP + 2 * u32::try_from(CHANGE).unwrap(),
        },
    };
    let id = session.set_rule(rule).unwrap();
    let mut stops = 0;
    for _ in 0..times + 3 {
        if matches!(advance(session, RETAIN).0, RunOutcome::Stopped(_)) {
            stops += 1;
        }
        if stops == times {
            break;
        }
    }
    assert_eq!(stops, times);
    session.clear_rule(id).unwrap();
}

/// A state from the middle of a field goes on in the other way of running, and
/// is the machine that never stopped.
#[test]
fn a_state_changes_between_host_code_and_the_reference_loop() {
    let mut whole = boot(Way::Exact);
    let mut exact = boot(Way::Exact);
    let mut host = boot(Way::Native);
    for (turn, times) in [2, 3].into_iter().enumerate() {
        let ran = native(&host).native_instructions;
        let all = [&mut whole, &mut exact, &mut host].map(|session| {
            field(session);
            stop_in_a_field(session, times);
            (
                session.cut(),
                session.save_bytes(StateContext::File).unwrap(),
            )
        });
        assert!(all[0] == all[1] && all[0] == all[2], "turn {turn}");
        assert!(native(&host).native_instructions > ran, "turn {turn}");

        // Each goes on from the state of the other, and as the other.
        exact.load_bytes(StateContext::File, &all[2].1).unwrap();
        host.load_bytes(StateContext::File, &all[1].1).unwrap();
        core::mem::swap(&mut exact, &mut host);
        select(&mut exact, Way::Exact);
        select(&mut host, Way::Native);
        // The field that was cut has no whole picture after a load.
        let ends = [&mut whole, &mut exact, &mut host].map(|session| {
            let outcome = advance(session, RETAIN).0;
            assert_eq!(outcome, RunOutcome::FrameDone);
            (session.cut(), session.state_hash().unwrap())
        });
        assert_eq!(ends, [ends[0]; 3], "turn {turn}");
        let wanted = field(&mut whole);
        for (name, session) in [("exact", &mut exact), ("host", &mut host)] {
            let what = format!("with {name} code, turn {turn}");
            assert_same(&field(session), &wanted, &what);
        }
    }
}

#[test]
fn no_host_code_outlives_a_jump() {
    let mut exact = boot(Way::Exact);
    let mut host = boot(Way::Native);
    let mut both = |what: &str, jump: &mut dyn FnMut(&mut DcSession)| {
        let before = native(&host);
        jump(&mut exact);
        jump(&mut host);
        let after = native(&host);
        assert_eq!(after.state, DcNativeState::Active, "{what}");
        assert!(after.clears > before.clears, "{what}");
        assert_same(&field(&mut host), &field(&mut exact), what);
        let ran = native(&host).native_instructions;
        assert!(ran > after.native_instructions, "{what}");
    };

    let context = StateContext::SameInstance;
    let mut earlier = Vec::new();
    both("after a power cycle", &mut |session| {
        field(session);
        let kind = HostEventKind::Reset(ResetKind::PowerOn);
        session.push_event(HostEvent { at: None, kind }).unwrap();
        field(session);
        // The later console writes what the first one wrote.
        earlier = session.save_bytes(context).unwrap();
    });
    both("after a run ahead", &mut |session| {
        let start = session.save_bytes(context).unwrap();
        let control = RunControl {
            phase: ExecutionPhase::Speculative,
            ..RETAIN
        };
        assert_eq!(advance(session, control).0, RunOutcome::FrameDone);
        session.load_bytes(context, &start).unwrap();
    });
    both("after a rewind", &mut |session| {
        session.load_bytes(context, &earlier).unwrap();
    });
    both("with the lid open", &mut |session| {
        let kind = HostEventKind::DiscEjected(true);
        session.push_event(HostEvent { at: None, kind }).unwrap();
    });
}

#[test]
fn a_launch_asks_for_host_code_only_in_balanced() {
    let mut start = tests::start();
    for (execution, native, wanted) in [
        (ExecutionProfile::Play, true, Some(DcNativeState::Active)),
        (ExecutionProfile::Play, false, None),
        (ExecutionProfile::Exact, true, None),
    ] {
        (start.execution, start.native) = (execution, native);
        let view = start.open().unwrap().native_blocks();
        assert_eq!(view.map(|view| view.state), wanted, "{execution:?}");
    }
}
