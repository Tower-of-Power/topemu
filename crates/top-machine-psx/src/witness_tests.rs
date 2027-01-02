// SPDX-License-Identifier: MPL-2.0
//! Pinned behaviour of the retail console, one small program for each thing
//! that code shared with other boards can change.
//!
//! Each program runs three times: observed with a stop at a named moment,
//! without an observer or a stop, and from the state file of that moment. All
//! three must agree, and the first must give the pinned [`Golden`] values.
//!
//! A change that only moves code keeps every value. When the console changes
//! on purpose, the failed test prints the new row: replace it, and say in the
//! pull request what changed. A new layout of a saved state or a new
//! behaviour epoch moves `state_at_cut` and `state_at_end` alone.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Apply, Event, Observer, ProbeEvent,
    av::{FrameSink, PcmBatch, PixelCode, Span},
};
use top_core::{Flow, Inspect, Play, Rewind, RunOutcome, System, TableKind};
use top_disc::DiscSet;
use top_psx::{
    Board as Model, ConsoleProfile, ConsoleRegion, Device, DigitalPad, card::FRAME_LEN,
    dma::LIST_END, irq::Source, pad::button,
};
use top_r3000::{
    Load,
    cop0::{SR_IEC, SR_ISC},
};
use top_state::{StateError, file::Directory, xxh64};
use top_time::Time;

use crate::{
    Machine, Psx, PsxExt,
    debug::{CdEvent, Space},
    run::owner,
    tests::{Program, card_of, data_disc, idle, screen_list},
};

// Registers of the processor.
const ZERO: u32 = 0;
const V0: u32 = 2;
const V1: u32 = 3;
const A0: u32 = 4;
const A1: u32 = 5;
const A2: u32 = 6;
const A3: u32 = 7;
const T0: u32 = 8;
const T1: u32 = 9;
const T2: u32 = 10;
const T3: u32 = 11;
const T4: u32 = 12;
const T5: u32 = 13;
const T6: u32 = 14;
const T7: u32 = 15;
const S0: u32 = 16;
const S1: u32 = 17;
const S2: u32 = 18;
const S3: u32 = 19;
const S4: u32 = 20;
const S5: u32 = 21;
/// The interrupt requests that the handler has seen.
const SEEN: u32 = 22;
/// How often the handler ran.
const COUNT: u32 = 23;
const T9: u32 = 25;
const K0: u32 = 26;
const K1: u32 = 27;
const GP: u32 = 28;
const RA: u32 = 31;

// Instructions.
const NOP: u32 = 0;
const SYSCALL: u32 = 0x0000_000c;
const BREAK: u32 = 0x0000_000d;
const RFE: u32 = 0x4200_0010;

/// An instruction with a 16-bit operand. Negative ones lose their upper half.
const fn immediate(op: u32, rt: u32, operand: i32, rs: u32) -> u32 {
    op << 26 | rs << 21 | rt << 16 | operand.cast_unsigned() & 0xffff
}

const fn register(function: u32, rd: u32, rs: u32, rt: u32) -> u32 {
    rs << 21 | rt << 16 | rd << 11 | function
}

const fn addiu(rt: u32, rs: u32, operand: i32) -> u32 {
    immediate(0x09, rt, operand, rs)
}

const fn andi(rt: u32, rs: u32, operand: i32) -> u32 {
    immediate(0x0c, rt, operand, rs)
}

/// A branch `distance` instructions after its delay slot, if `rs` is `rt`.
const fn beq(rs: u32, rt: u32, distance: i32) -> u32 {
    immediate(0x04, rt, distance, rs)
}

const fn bne(rs: u32, rt: u32, distance: i32) -> u32 {
    immediate(0x05, rt, distance, rs)
}

const fn lw(rt: u32, offset: i32, base: u32) -> u32 {
    immediate(0x23, rt, offset, base)
}

const fn sw(rt: u32, offset: i32, base: u32) -> u32 {
    immediate(0x2b, rt, offset, base)
}

const fn addu(rd: u32, rs: u32, rt: u32) -> u32 {
    register(0x21, rd, rs, rt)
}

const fn jr(rs: u32) -> u32 {
    register(0x08, 0, rs, 0)
}

/// `MFC0 rt, index`.
const fn mfc0(rt: u32, index: u32) -> u32 {
    0x4000_0000 | rt << 16 | index << 11
}

/// `LUI S0` with the page of the device registers.
const DEVICES: u32 = immediate(0x0f, S0, 0x1f80, ZERO);

/// Where a program puts its routine.
const ROUTINE: u32 = 0x8000_1000;
/// What a program finds or leaves for its routine.
const DATA: u32 = 0x8000_4000;
/// The exception vector with the vectors in RAM.
const HANDLER: u32 = 0x8000_0080;
/// The instruction of [`ACKNOWLEDGE`] after the request has been cleared.
const HANDLED: u32 = HANDLER + 7 * 4;

/// A handler that notes and clears every interrupt request.
const ACKNOWLEDGE: [u32; 11] = [
    immediate(0x0f, K0, 0x1f80, ZERO),
    lw(K1, 0x1070, K0),
    addiu(COUNT, COUNT, 1),
    register(0x25, SEEN, SEEN, K1),
    register(0x27, K1, K1, ZERO),
    sw(K1, 0x1070, K0),
    mfc0(K0, 14),
    NOP,
    NOP,
    jr(K0),
    RFE,
];

/// Interrupts on, with the vectors in RAM.
const INTERRUPTS: u32 = SR_IEC | 1 << 10;

/// More of what a program can do.
impl Program {
    /// Stores words from an address on.
    fn install(&mut self, address: u32, words: &[u32]) {
        for (address, word) in (address..).step_by(4).zip(words) {
            self.store(address, *word);
        }
    }

    /// Calls a routine.
    fn call(&mut self, address: u32) {
        self.set(T9, address);
        self.0.extend([register(0x09, RA, T9, 0), NOP]);
    }

    /// Goes on at the next instruction through another segment.
    fn through(&mut self, segment: u32) {
        let next = u32::try_from(self.0.len()).unwrap() + 4;
        self.set(T9, segment | 0x1fc0_0000 | (next * 4));
        self.0.extend([jr(T9), NOP]);
    }

    /// Lets these sources interrupt the processor.
    fn interrupts(&mut self, sources: &[Source], coprocessors: u32) {
        self.install(HANDLER, &ACKNOWLEDGE);
        self.set(SEEN, 0);
        self.set(COUNT, 0);
        let mask = sources
            .iter()
            .fold(0, |mask, source| mask | u32::from(source.bit()));
        self.store(0x1f80_1074, mask);
        self.status(INTERRUPTS | coprocessors);
    }

    /// Waits for a bit of a device register.
    fn until(&mut self, address: u32, mask: i32) {
        self.set(T0, address);
        self.0.extend([
            lw(T1, 0, T0),
            NOP,
            andi(T1, T1, mask),
            beq(T1, ZERO, -4),
            NOP,
        ]);
    }

    fn copy_byte(&mut self, from: u32, to: u32) {
        self.set(T0, from);
        self.set(T1, to);
        self.0
            .extend([immediate(0x24, T2, 0, T0), NOP, immediate(0x28, T2, 0, T1)]);
    }

    fn disc_command(&mut self, number: u32, parameters: &[u32]) {
        for &parameter in parameters {
            self.store_byte(0x1f80_1802, parameter);
        }
        self.store_byte(0x1f80_1801, number);
    }

    /// Waits for a response of the CD controller and ends it. The type and
    /// `length` bytes go to RAM.
    fn disc_answer(&mut self, to: u32, length: u32) {
        self.until(0x1f80_1070, 4);
        self.store_byte(0x1f80_1800, 1);
        self.copy_byte(0x1f80_1803, to);
        for byte in 1..=length {
            self.copy_byte(0x1f80_1801, to + byte);
        }
        self.store_byte(0x1f80_1803, 0x1f);
        self.store_byte(0x1f80_1800, 0);
        self.store(0x1f80_1070, !4);
    }

    /// Takes the sector that the CD controller offers.
    fn disc_sector(&mut self, to: u32) {
        self.store_byte(0x1f80_1803, 0x80);
        self.store(0x1f80_10b0, to);
        self.store(0x1f80_10b4, 0x0001_0200);
        self.store(0x1f80_10b8, 0x1100_0000);
        self.store_byte(0x1f80_1803, 0);
    }
}

/// A console, what runs on it and the moment to stop at.
struct Scene {
    profile: ConsoleProfile,
    program: Program,
    /// System clocks that pass before the program starts.
    wait: u32,
    disc: bool,
    /// A pad in connector 0 and a card in slot 0.
    front: bool,
    /// System clocks after the program has come to its closing loop.
    tail: u64,
    /// The moment of the save, looked for after each part of a step.
    cut: fn(&Machine) -> bool,
}

/// Parts of the time before a program, each short enough for a saved state.
const WAIT: u32 = 2_000_000;
/// No program takes longer after its wait.
const LIMIT: u64 = 20_000_000;

impl Scene {
    fn new(program: Program, tail: u64, cut: fn(&Machine) -> bool) -> Self {
        Self {
            profile: ConsoleProfile::new(Model::Pu18, ConsoleRegion::NorthAmerica),
            program,
            wait: 0,
            disc: false,
            front: false,
            tail,
            cut,
        }
    }

    fn discs(&self) -> DiscSet {
        if self.disc {
            DiscSet::new(Box::new([data_disc()])).unwrap()
        } else {
            DiscSet::default()
        }
    }

    fn machine(&self) -> Machine {
        let image = self.program.clone().image();
        let mut machine = Machine::new(self.profile, image, self.discs()).unwrap();
        if self.front {
            machine.set_pad(0, Some(DigitalPad::new()));
            machine.set_buttons(0, button::START | button::CROSS);
            machine.set_card(0, Some(&card_of(0x11)));
        }
        machine
    }

    fn power_on(&self) -> System<Psx> {
        let image = self.program.clone().image();
        let mut system = Psx::power_on(self.profile, image, self.discs(), NonZeroU64::MIN).unwrap();
        if self.front {
            system.psx_set_pad(0, true).unwrap();
            system
                .psx_set_buttons(0, button::START | button::CROSS)
                .unwrap();
            system.psx_set_card(0, Some(&card_of(0x11))).unwrap();
        }
        system
    }

    /// The ticks of the cut and of the end, from a run of the plain loop.
    fn moments(&self) -> (u64, u64) {
        let mut machine = self.machine();
        for _ in 0..self.wait / WAIT {
            idle(&mut machine, WAIT).unwrap();
        }
        let closing = 0xbfc0_0000 + 4 * u32::try_from(self.program.0.len()).unwrap();
        let limit = machine.board().clock() + LIMIT;
        let (mut cut, mut closed) = (None, None);
        while closed.is_none_or(|closed| machine.board().clock() < closed + self.tail) {
            machine.advance().unwrap();
            let clock = machine.board().clock();
            assert!(clock < limit, "the program does not end");
            if cut.is_none() && (self.cut)(&machine) {
                cut = Some(machine.now().edge);
            }
            if closed.is_none() && machine.cpu().pc() == closing {
                closed = Some(clock);
            }
        }
        let end = machine.now().edge;
        let cut = cut.expect("the moment to stop at");
        assert!(cut < end);
        (cut, end)
    }
}

/// The events of a run as numbers.
#[derive(Default)]
struct Journal(Vec<u64>);

impl Journal {
    fn disc(&mut self, event: &CdEvent) {
        let (kind, at, number, bytes) = match event {
            CdEvent::Command(at, request) => (4, at, request.number, request.parameters()),
            CdEvent::Interrupt(at, snapshot) => {
                let (kind, bytes) = snapshot.response();
                (5, at, kind, bytes)
            }
        };
        self.0.extend([kind, at.edge, number.into()]);
        self.0.extend(bytes.iter().copied().map(u64::from));
    }
}

impl Observer for Journal {
    type Reason = ();
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        match *event {
            ProbeEvent::Insn { pc, at, .. } => self.0.extend([1, pc.into(), at]),
            ProbeEvent::InsnEnd { at, .. } => self.0.extend([2, at]),
            ProbeEvent::After {
                addr,
                size,
                pc,
                data,
                kind,
                at,
                ..
            } => self.0.extend([
                3,
                addr.into(),
                size as u64,
                pc.map_or(u64::MAX, u64::from),
                data.into(),
                kind as u64,
                at,
            ]),
            _ => panic!("another kind of event"),
        }
        Flow::Continue
    }
}

impl Rewind for Journal {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

/// The picture and the sound of a run as numbers.
#[derive(Default, Eq, PartialEq)]
struct Output {
    picture: Vec<u64>,
    sound: Vec<u64>,
}

impl FrameSink for Output {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every span has a line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.picture.extend([
            origin,
            span.raster.into(),
            span.start,
            span.period,
            codes.len() as u64,
        ]);
        self.picture
            .extend(codes.iter().map(|code| u64::from(code.0)));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        for (index, [left, right]) in (batch.first..).zip(batch.frames) {
            let (left, right) = (left.cast_unsigned(), right.cast_unsigned());
            self.sound
                .extend([index, u64::from(left) << 16 | u64::from(right)]);
        }
    }
}

/// A console on the kernel with everything it has given so far.
struct Console {
    system: System<Psx>,
    inspect: Inspect<Journal>,
    output: Output,
}

impl Console {
    fn new(system: System<Psx>) -> Self {
        Self {
            system,
            inspect: Inspect::trace(Journal::default(), TableKind::Exact),
            output: Output::default(),
        }
    }

    /// Runs to a tick, with the observer or without.
    fn run_to(&mut self, tick: u64, observed: bool) {
        let at = Time::psx(tick);
        let (system, output) = (&mut self.system, &mut self.output);
        let mut recovery = system.slot();
        if observed {
            let outcome = system.run_psx_with_output_observed(
                &mut self.inspect,
                at,
                &mut recovery,
                output,
                Some(Journal::disc),
            );
            assert_eq!(outcome, RunOutcome::Reached(at));
        } else {
            let outcome = system.run_psx_with_output(&mut Play, at, &mut recovery, output);
            assert_eq!(outcome, RunOutcome::Reached(at));
        }
    }

    /// Lets the time before the program pass.
    fn wait(&mut self, clocks: u32, observed: bool) {
        let tick = self.system.machine().board().timebase().system_clock();
        for part in 1..=clocks / WAIT {
            self.system
                .access(&owner::KEY)
                .admit(|machine| {
                    machine.board.stopped = WAIT;
                    Ok::<_, StateError>(())
                })
                .unwrap();
            self.run_to(u64::from(part * WAIT) * tick, observed);
        }
    }

    fn file(&self) -> (Vec<u8>, usize) {
        let mut scratch = self.system.state_scratch();
        let (bytes, entries) = self.system.psx_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = self.system.psx_save_file(&mut file, &mut scratch).unwrap();
        file.truncate(length);
        (file, entries)
    }

    fn memory(&self, space: Space) -> u64 {
        xxh64(0, self.system.machine().board().memory(space))
    }
}

fn digest(numbers: &[u64]) -> u64 {
    let bytes: Vec<_> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    xxh64(0, &bytes)
}

/// The ticks of a run and the XXH64 of everything it gives.
#[derive(Debug, Default, Eq, PartialEq)]
struct Golden {
    cut: u64,
    end: u64,
    events: u64,
    picture: u64,
    sound: u64,
    ram: u64,
    scratchpad: u64,
    video_memory: u64,
    sound_memory: u64,
    state_at_cut: u64,
    state_at_end: u64,
}

fn check(scene: &Scene, golden: &Golden) {
    let (cut, end) = scene.moments();

    let mut first = Console::new(scene.power_on());
    first.wait(scene.wait, true);
    first.run_to(cut, true);
    let (saved, entries) = first.file();
    let events = first.inspect.obs.0.len();
    let (picture, sound) = (first.output.picture.len(), first.output.sound.len());
    first.run_to(end, true);
    let (last, _) = first.file();

    let mut whole = Console::new(scene.power_on());
    whole.wait(scene.wait, false);
    whole.run_to(end, false);
    assert!(whole.file().0 == last, "the observer or the cut shows");
    assert!(whole.output == first.output, "another picture or sound");

    let mut restored = Console::new(scene.power_on());
    let mut scratch = restored.system.state_scratch();
    restored
        .system
        .psx_load_file(&saved, &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(restored.system.cut(), Time::psx(cut));
    assert!(restored.file().0 == saved, "the state changes as it loads");
    restored.run_to(end, true);
    assert!(
        restored.inspect.obs.0 == first.inspect.obs.0[events..],
        "other events after a load"
    );
    assert!(
        restored.output.picture == first.output.picture[picture..],
        "another picture after a load"
    );
    assert!(
        restored.output.sound == first.output.sound[sound..],
        "another sound after a load"
    );
    assert!(restored.file().0 == last, "another end after a load");

    let found = Golden {
        cut,
        end,
        events: digest(&first.inspect.obs.0),
        picture: digest(&first.output.picture),
        sound: digest(&first.output.sound),
        ram: first.memory(Space::Ram),
        scratchpad: first.memory(Space::Scratchpad),
        video_memory: first.memory(Space::Video),
        sound_memory: first.memory(Space::Sound),
        state_at_cut: xxh64(0, &saved),
        state_at_end: xxh64(0, &last),
    };
    assert!(found == *golden, "{found:#x?}");
}

fn ram_word(machine: &Machine, address: u32) -> u32 {
    let at = (address & 0x1f_ffff) as usize;
    let bytes = machine.board().ram()[at..at + 4].try_into().unwrap();
    u32::from_le_bytes(bytes)
}

fn busy(machine: &Machine, device: Device) -> bool {
    machine.board().dma.channel(device).busy()
}

/// Reset, the first fetch from the cache, a line entered in its middle, the
/// uncached mirror, the scratchpad and the firmware's way to empty the cache.
#[test]
fn reset_and_cached_fetches() {
    const CACHE: u32 = 0xfffe_0130;
    const ENTRY: u32 = ROUTINE + 8;
    let mut program = Program::start();
    program.store(CACHE, 0x0001_e988);
    program.install(
        ENTRY,
        &[
            addiu(T3, T3, -1),
            addu(T4, T4, T3),
            sw(T4, 0, S1),
            lw(T5, 0, S1),
            addiu(S1, S1, 4),
            bne(T3, ZERO, -6),
            register(0x26, T4, T4, T5),
            jr(RA),
            NOP,
        ],
    );
    program.store(0x1f80_0010, 0x1357_9bdf);
    program.copy(0x1f80_0010, DATA - 4);
    program.through(0x8000_0000);
    program.set(S1, DATA);
    program.set(T3, 9);
    program.set(T4, 0x0123_4567);
    program.call(ENTRY);
    program.through(0xa000_0000);
    // Clears the tags of the lines that hold the routine.
    program.store(CACHE, 0x0000_0804);
    program.status(SR_ISC);
    for line in 0..4 {
        program.store(ROUTINE + line * 16, 0);
    }
    program.status(0);
    program.store(CACHE, 0x0001_e988);
    for address in [ENTRY, ENTRY | 0x2000_0000] {
        program.set(T3, 7);
        program.call(address);
    }
    let first_hit = |machine: &Machine| {
        let pc = machine.cpu().pc();
        pc >> 21 == ROUTINE >> 21 && machine.cpu().cached_word(pc).is_some()
    };
    check(&Scene::new(program, 1_000, first_hit), &RESET);
}

/// Loads that the next instruction does not see, in a branch delay slot too,
/// unaligned words, the multiplier and every synchronous exception.
#[test]
fn delays_and_exceptions() {
    const WORD: u32 = 0x8182_8384;
    let mut program = Program::start();
    program.status(0);
    // Returns behind the instruction after the one that failed.
    program.install(
        HANDLER,
        &[
            mfc0(K0, 14),
            mfc0(K1, 13),
            addiu(K0, K0, 8),
            sw(K1, 0, SEEN),
            sw(K0, 4, SEEN),
            addiu(SEEN, SEEN, 8),
            jr(K0),
            RFE,
        ],
    );
    program.install(DATA, &[WORD, 0x1112_1314, 0x7fff_ffff]);
    program.install(
        ROUTINE,
        &[
            lw(T1, 0, T0),
            addu(T2, T1, ZERO),
            addu(T3, T1, ZERO),
            lw(T1, 4, T0),
            lw(T1, 8, T0),
            addu(T4, T1, ZERO),
            beq(ZERO, ZERO, 2),
            lw(T5, 0, T0),
            addiu(S0, S0, 1),
            addu(T6, T5, ZERO),
            addu(T7, T5, ZERO),
            immediate(0x22, S1, 5, T0),
            immediate(0x26, S1, 2, T0),
            immediate(0x20, S2, 3, T0),
            immediate(0x25, S3, 2, T0),
            immediate(0x2a, T1, 0x21, T0),
            immediate(0x2e, T1, 0x26, T0),
            register(0x18, 0, T1, T3),
            register(0x12, S4, 0, 0),
            register(0x10, S5, 0, 0),
            register(0x1b, 0, T1, T3),
            register(0x12, V0, 0, 0),
            register(0x10, V1, 0, 0),
            // A system call in a delay slot.
            beq(ZERO, ZERO, 1),
            SYSCALL,
            lw(A1, 8, T0),
            NOP,
            // An overflow.
            register(0x20, A0, A1, A1),
            NOP,
            lw(A2, 1, T0),
            NOP,
            BREAK,
            NOP,
            // Past the window of the RAM.
            lw(A3, 0, GP),
            NOP,
            SYSCALL,
            NOP,
            jr(RA),
            NOP,
        ],
    );
    program.set(S0, 0);
    program.set(S1, 0xaaaa_5555);
    program.set(T1, 0x0bad_cafe);
    program.set(T5, 0x0bad_f00d);
    program.set(SEEN, DATA + 0x200);
    program.set(GP, 0x8080_0000);
    program.set(T0, DATA);
    program.call(ROUTINE);
    program
        .0
        .extend((V0..=SEEN).map(|register| sw(register, 0x100 + register.cast_signed() * 4, T0)));
    let in_flight =
        |machine: &Machine| machine.cpu().load_in_flight() == Some(Load::new(T5 as u8, WORD));
    check(&Scene::new(program, 1_000, in_flight), &DELAYS);
}

/// The geometry engine with results used at once, under an interrupt that
/// also arrives on its commands.
#[test]
fn geometry_under_interrupts() {
    const COMMAND: u32 = 0x25;
    const ENABLED: u32 = 1 << 30;
    let mut program = Program::start();
    program.status(ENABLED);
    for (index, value) in [
        (0, 0x0200_0f00),
        (1, 0x0100_ff00),
        (2, 0x0180_0e00),
        (3, 0xfe00_0080),
        (4, 0x0d00),
        (5, 0x40),
        (6, 0xffff_ffe0),
        (7, 0x0800),
        (8, 0x0400_0800),
        (9, 0x0300_0200),
        (10, 0x0600_0100),
        (11, 0x0200_0500),
        (12, 0x0700),
        (13, 0x0200),
        (14, 0x0180),
        (15, 0x0100),
        (16, 0x0300_0900),
        (17, 0x0200_0100),
        (18, 0x0700_0080),
        (19, 0x0100_0040),
        (20, 0x0800),
        (24, 160 << 16),
        (25, 120 << 16),
        (26, 0x0200),
        (27, 0xffff_ff00),
        (28, 0x0140_0000),
        (29, 0x0155),
        (30, 0x0100),
    ] {
        program.set(T1, value);
        program.0.push(0x48c0_0000 | T1 << 16 | index << 11);
    }
    for (index, value) in [
        (0, 0x0010_0020),
        (1, 0x0040),
        (2, 0xfff0_0100),
        (3, 0x0080),
        (4, 0x0080_ff80),
        (5, 0x0010),
        (6, 0x2040_80c0),
    ] {
        program.set(T1, value);
        program.0.push(0x4880_0000 | T1 << 16 | index << 11);
    }
    let read = |rt: u32, index: u32| 0x4800_0000 | rt << 16 | index << 11;
    program.install(
        ROUTINE,
        &[
            addiu(T4, T4, 0x123),
            0x4880_0000 | T4 << 16,
            0x4a18_0001,
            read(T2, 14),
            NOP,
            sw(T2, 0, S1),
            0x4b40_0006,
            read(T2, 24),
            0x4a28_0030,
            sw(T2, 4, S1),
            0x4b58_002d,
            immediate(0x3a, 7, 8, S1),
            0x4ae8_0413,
            // The flags of the last command.
            0x4840_0000 | T2 << 16 | 31 << 11,
            immediate(0x3a, 22, 12, S1),
            sw(T2, 16, S1),
            immediate(0x32, 1, 12, S1),
            addiu(T3, T3, -1),
            bne(T3, ZERO, -19),
            addiu(S1, S1, 20),
            jr(RA),
            NOP,
        ],
    );
    program.set(T3, 64);
    program.set(T4, 0x0010_0020);
    program.set(S1, DATA);
    program.store(0x1f80_1128, 211);
    program.store(0x1f80_1124, 0x58);
    program.interrupts(&[Source::Timer2], ENABLED);
    program.call(ROUTINE);
    program.status(0);
    let on_a_command = |machine: &Machine| {
        let cpu = machine.cpu();
        cpu.pc() == HANDLER && ram_word(machine, cpu.cop0(14).unwrap()) >> 25 == COMMAND
    };
    check(&Scene::new(program, 1_000, on_a_command), &GEOMETRY);
}

/// The three timers on their slower clocks, each with its interrupt, and a
/// program that reads their counts.
#[test]
fn timers_and_their_interrupts() {
    const ALL: u32 = 0x70;
    let mut program = Program::start();
    program.install(
        ROUTINE,
        &[
            lw(T1, 0x1100, S0),
            lw(T2, 0x1110, S0),
            sw(T1, 0, S1),
            lw(T1, 0x1120, S0),
            sw(T2, 4, S1),
            sw(T1, 8, S1),
            addiu(T3, T3, -1),
            bne(T3, ZERO, -8),
            addiu(S1, S1, 12),
            jr(RA),
            NOP,
        ],
    );
    program.0.push(DEVICES);
    program.set(S1, DATA);
    program.set(T3, 1_200);
    for (offset, target, mode) in [
        (0x00, 0x0400, 0x0158),
        (0x10, 0x0005, 0x0158),
        (0x20, 0x0090, 0x0258),
    ] {
        program.store(0x1f80_1108 + offset, target);
        program.store(0x1f80_1104 + offset, mode);
    }
    program.interrupts(&[Source::Timer0, Source::Timer1, Source::Timer2], 0);
    program.call(ROUTINE);
    let in_the_handler = |machine: &Machine| {
        let cpu = machine.cpu();
        cpu.pc() == HANDLED && cpu.registers()[SEEN as usize] & ALL == ALL
    };
    check(&Scene::new(program, 20_000, in_the_handler), &TIMERS);
}

/// The drawing list of issue #4301: its second node is written while the
/// first still draws. The save falls while the channel waits between them.
#[test]
fn a_drawing_list_with_a_rewritten_link() {
    let mut program = screen_list(&[], 0x3000);
    program.store(0x8000_3004, 0x6800_ff00);
    program.store(0x8000_3008, 0);
    program.store(0x8000_3000, 0x0200_0000 | LIST_END);
    program.store(0x1f80_1814, 0x0300_0000);
    program.store(0x1f80_10f4, 0x0084_0000);
    program.interrupts(&[Source::Dma], 0);
    let between_nodes = |machine: &Machine| {
        let board = machine.board();
        board.gpu_dma().madr() == 0x3000 && board.stopped == 0 && board.gpu().wait().is_some()
    };
    check(&Scene::new(program, 200_000, between_nodes), &LIST);
}

/// Stores of the processor that find the queue of the graphics chip full.
#[test]
fn a_store_that_waits_for_the_graphics_chip() {
    let mut program = screen_list(&[], LIST_END);
    for x in 0..20 {
        program.store(0x1f80_1810, 0x6800_ff00);
        program.store(0x1f80_1810, x);
    }
    let waiting = |machine: &Machine| {
        let board = machine.board();
        board.gpu_store.is_some() && board.stopped > 0
    };
    check(&Scene::new(program, 5_000, waiting), &STORE);
}

/// A picture to the graphics chip and back in blocks. The save falls between
/// two words of the first block.
#[test]
fn picture_copies_in_blocks() {
    const PLACE: [u32; 2] = [0x0007_0005, 0x0004_0008];
    let mut program = Program::start();
    let words: [u32; 16] = core::array::from_fn(|n| 0x1234_0421 + n as u32 * 0x0421_0842);
    program.install(DATA, &words);
    program.store(0x1f80_10f0, 0x0000_0800);
    program.store(0x1f80_1814, 0x0400_0002);
    for word in [0xa000_0000, PLACE[0], PLACE[1]] {
        program.store(0x1f80_1810, word);
    }
    program.store(0x1f80_10a0, DATA & 0x00ff_ffff);
    program.store(0x1f80_10a4, 0x0002_0008);
    program.store(0x1f80_10a8, 0x0100_0201);
    program.0.extend([NOP; 40]);
    for word in [0xc000_0000, PLACE[0], PLACE[1]] {
        program.store(0x1f80_1810, word);
    }
    program.store(0x1f80_1814, 0x0400_0003);
    program.store(0x1f80_10a0, (DATA + 0x1000) & 0x00ff_ffff);
    program.store(0x1f80_10a4, 0x0002_0008);
    program.store(0x1f80_10a8, 0x0100_0200);
    program.copy(0x1f80_1814, DATA + 0x2000);
    let between_words = |machine: &Machine| {
        let board = machine.board();
        board.gpu_transfer.is_some() && board.stopped > 0
    };
    check(&Scene::new(program, 2_000, between_words), &COPIES);
}

/// Two sectors from the disc, each through its interrupt and a transfer. The
/// save falls while the first transfer stops the processor.
#[test]
fn sectors_from_the_disc() {
    let mut program = Program::start();
    program.store(0x1f80_1018, 0x0002_0843);
    program.store(0x1f80_10f0, 0x0000_8000);
    program.store_byte(0x1f80_1800, 1);
    program.store_byte(0x1f80_1802, 0x1f);
    program.store_byte(0x1f80_1800, 0);
    // Double speed, then a place, then the read.
    for (number, parameters) in [(0x0e, &[0x80][..]), (0x02, &[0, 2, 4]), (0x06, &[])] {
        program.disc_command(number, parameters);
        program.disc_answer(DATA + number * 4, 1);
    }
    program.disc_answer(DATA + 0x40, 1);
    program.disc_sector(0x8000_2000);
    program.disc_answer(DATA + 0x44, 1);
    program.disc_sector(0x8000_2800);
    program.disc_command(0x09, &[]);
    program.disc_answer(DATA + 0x48, 1);
    program.disc_answer(DATA + 0x4c, 1);
    let in_the_transfer = |machine: &Machine| {
        let board = machine.board();
        board.stopped > 0 && board.ram()[0x2000] != 0
    };
    let mut scene = Scene::new(program, 20_000, in_the_transfer);
    scene.profile = ConsoleProfile::new(Model::Pu18, ConsoleRegion::Europe);
    scene.wait = 34_000_000;
    scene.disc = true;
    check(&scene, &DISC);
}

/// The pad read, then a frame written to the card, byte by byte as the
/// firmware does. The save falls inside a byte.
#[test]
fn the_pad_and_a_frame_of_the_card() {
    const ANSWERS: u32 = DATA + 0x1000;
    let mut program = Program::start();
    // `T4` bytes from `T3` go to the port, and the answers to `T5`.
    program.install(
        ROUTINE,
        &[
            DEVICES,
            immediate(0x24, T1, 0, T3),
            addiu(T2, ZERO, 0x1013),
            immediate(0x29, T2, 0x104a, S0),
            addiu(T2, ZERO, !0x80),
            sw(T2, 0x1070, S0),
            immediate(0x28, T1, 0x1040, S0),
            immediate(0x25, T2, 0x1044, S0),
            NOP,
            andi(T2, T2, 2),
            beq(T2, ZERO, -4),
            NOP,
            immediate(0x24, T2, 0x1040, S0),
            addiu(T4, T4, -1),
            immediate(0x28, T2, 0, T5),
            beq(T4, ZERO, 13),
            addiu(T5, T5, 1),
            // Every byte but the last is acknowledged.
            lw(T2, 0x1070, S0),
            NOP,
            andi(T2, T2, 0x80),
            beq(T2, ZERO, -4),
            NOP,
            // While the line is low, the next clear would set the request
            // again without an edge.
            immediate(0x25, T2, 0x1044, S0),
            NOP,
            andi(T2, T2, 0x80),
            bne(T2, ZERO, -4),
            NOP,
            beq(ZERO, ZERO, -27),
            addiu(T3, T3, 1),
            jr(RA),
            immediate(0x29, ZERO, 0x104a, S0),
        ],
    );
    let frame: [u8; FRAME_LEN] = core::array::from_fn(|index| index as u8 ^ 0x5a);
    let checksum = frame.iter().fold(2, |sum, byte| sum ^ byte);
    let mut write = vec![0x81, 0x57, 0, 0, 0, 2];
    write.extend(frame);
    write.extend([checksum, 0, 0, 0]);
    program.store_half(0x1f80_1048, 0x000d);
    program.store_half(0x1f80_104e, 0x0088);
    let (mut sent, mut answers) = (DATA, ANSWERS);
    for bytes in [&[0x01, 0x42, 0, 0, 0][..], &write] {
        let length = u32::try_from(bytes.len()).unwrap();
        let words: Vec<_> = bytes
            .chunks(4)
            .map(|part| {
                let mut word = [0; 4];
                word[..part.len()].copy_from_slice(part);
                u32::from_le_bytes(word)
            })
            .collect();
        program.install(sent, &words);
        program.set(T3, sent);
        program.set(T4, length);
        program.set(T5, answers);
        program.call(ROUTINE);
        sent += 0x400;
        answers += 0x400;
    }
    let inside_a_byte = |machine: &Machine| {
        let board = machine.board();
        ram_word(machine, ANSWERS + 0x400 + 60) != 0 && board.controller.wait().is_some()
    };
    let mut scene = Scene::new(program, 5_000, inside_a_byte);
    scene.front = true;
    check(&scene, &PORTS);
}

/// Three fields of an interlaced picture with a fill and a shaded triangle,
/// and the status of the graphics chip while they are shown.
#[test]
fn an_interlaced_picture() {
    let point = |x: u32, y: u32| y << 16 | x;
    let mut program = Program::start();
    program.store(0x1f80_1814, 0x0800_0024);
    for word in [
        // The drawing area ends at 639, 479.
        0xe407_7e7f,
        0x0240_2010,
        0,
        point(640, 480),
        0x3000_00ff,
        point(20, 20),
        0x0000_ff00,
        point(600, 60),
        0x00ff_0000,
        point(300, 400),
    ] {
        program.store(0x1f80_1810, word);
    }
    program.store(0x1f80_1814, 0x0300_0000);
    program.0.push(DEVICES);
    program.set(S1, DATA);
    program.set(T3, 1_000);
    program.0.extend([
        lw(T1, 0x1814, S0),
        addiu(T3, T3, -1),
        sw(T1, 0, S1),
        bne(T3, ZERO, -4),
        addiu(S1, S1, 4),
    ]);
    let in_the_odd_field = |machine: &Machine| {
        let beam = machine.board().beam();
        beam.odd_field() && beam.line() == 100
    };
    check(
        &Scene::new(program, 1_650_000, in_the_odd_field),
        &INTERLACE,
    );
}

/// Samples through the sound chip's DMA channel and back, then three voices:
/// one of samples, one of noise and one that the first modulates, with the
/// reverb unit and the interrupt of the watched address.
#[test]
fn voices_reverb_and_the_sound_interrupt() {
    const SPU: u32 = 0x1f80_1c00;
    let mut program = Program::start();
    program.store(0x1f80_1014, 0x2009_31e1);
    program.store(0x1f80_10f0, 0x0008_0000);
    let samples: [u32; 16] = core::array::from_fn(|n| {
        let head = [0x4321_0402, 0x8899_0013, 0x5a5a_0024, 0x5566_0324];
        if n.is_multiple_of(4) {
            head[n / 4]
        } else {
            0x7654_cba9 ^ (n as u32 * 0x0103_0507)
        }
    });
    program.install(DATA, &samples);
    for (offset, value) in [(0x1aa, 0xc0a0), (0x1ac, 4), (0x1a4, 0x202), (0x1a6, 0x200)] {
        program.store_half(SPU + offset, value);
    }
    let transfer = |program: &mut Program, to: u32, direction: u32| {
        program.store(0x1f80_10c0, to & 0x00ff_ffff);
        program.store(0x1f80_10c4, 0x0004_0004);
        program.store(0x1f80_10c8, 0x0100_0200 | direction);
        program.0.extend([NOP; 40]);
    };
    transfer(&mut program, DATA, 1);
    program.store_half(SPU + 0x1aa, 0xc0b0);
    program.store_half(SPU + 0x1a6, 0x200);
    transfer(&mut program, DATA + 0x1000, 0);
    for voice in 0..3 {
        for (offset, value) in [
            (0x0, 0x3000),
            (0x2, 0x2800 - voice * 0x800),
            (0x4, 0x0d00 + voice * 0x180),
            (0x6, 0x200),
            (0x8, 0x000f),
            (0xa, 0x1fc0),
        ] {
            program.store_half(SPU + voice * 16 + offset, value);
        }
    }
    for index in 0..32 {
        program.store_half(SPU + 0x1c0 + index * 2, 0x0120 + index * 0x0135);
    }
    for (offset, value) in [
        (0x180, 0x3fff),
        (0x182, 0x3fff),
        (0x184, 0x2000),
        (0x186, 0x1800),
        (0x1a2, 0xf000),
        (0x190, 0b100),
        (0x194, 0b010),
        (0x198, 0b101),
    ] {
        program.store_half(SPU + offset, value);
    }
    program.interrupts(&[Source::Spu], 0);
    program.store_half(SPU + 0x1aa, 0xc8c0);
    program.store_half(SPU + 0x188, 0b111);
    let requested = |machine: &Machine| machine.board().spu().interrupt();
    check(&Scene::new(program, 300_000, requested), &SOUND);
}

/// Two macroblocks through the picture decoder, in by one channel and out by
/// another. The save falls after the first words have come out.
#[test]
fn decoded_macroblocks() {
    const PORT: u32 = 0x1f80_1820;
    const OUT: u32 = DATA + 0x1000;
    /// Cosines of multiples of a sixteenth of half a turn, 14 fraction bits
    /// and a factor of two.
    const COSINE: [u16; 8] = [
        0x5a82, 0x7d8a, 0x7641, 0x6a6d, 0x5a82, 0x471c, 0x30fb, 0x18f8,
    ];
    let mut program = Program::start();
    program.store(0x1f80_10f0, 0x0000_0088);
    program.store(PORT + 4, 0x8000_0000);
    program.store(PORT + 4, 0x6000_0000);
    program.store(PORT, 0x4000_0001);
    for n in 0..32 {
        program.store(PORT, 0x0202_0202 + n % 16 * 0x0101_0101);
    }
    let scale = |index: u32| {
        let angle = (2 * (index % 8) + 1) * (index / 8) % 32;
        let angle = angle.min(32 - angle);
        if angle > 8 {
            COSINE[16 - angle as usize].wrapping_neg()
        } else {
            COSINE[angle as usize]
        }
    };
    program.store(PORT, 0x6000_0000);
    for n in 0..32 {
        let [low, high] = [n * 2, n * 2 + 1].map(|index| u32::from(scale(index)));
        program.store(PORT, high << 16 | low);
    }
    let mut stream = Vec::new();
    for block in 0..12 {
        let (flat, slope) = (1 << 10 | (block * 37 + 5) & 0x1ff, 0x20 + block);
        stream.extend([slope << 16 | flat, 0xfe00_0000 | 1 << 10 | 0x3f0]);
        if block % 6 == 5 {
            stream.extend([0xfe00_fe00; 4]);
        }
    }
    program.install(DATA, &stream);
    program.store(PORT, 0x3800_0020);
    for (channel, place, blocks, control) in [
        (0x1f80_1090, OUT, 0x0008_0020, 0x0100_0200),
        (0x1f80_1080, DATA, 0x0002_0010, 0x0100_0201),
    ] {
        program.store(channel, place & 0x00ff_ffff);
        program.store(channel + 4, blocks);
        program.store(channel + 8, control);
    }
    program.copy(PORT + 4, DATA + 0x2000);
    let first_words = |machine: &Machine| {
        let out = (OUT & 0x1f_ffff) as usize;
        busy(machine, Device::MdecOut)
            && machine.board().ram()[out..out + 0x80]
                .iter()
                .any(|byte| *byte != 0)
    };
    check(&Scene::new(program, 60_000, first_words), &MACROBLOCKS);
}

/// The first board, with every device busy at once. The save falls in the
/// processor's window of a chopped transfer.
#[test]
fn a_busy_first_board() {
    let chopped = |machine: &Machine| machine.board().open != 0 && machine.board().window > 0;
    let mut scene = Scene::new(crate::run_tests::busy(), 100_000, chopped);
    scene.profile = ConsoleProfile::new(Model::Pu7, ConsoleRegion::Japan);
    scene.front = true;
    check(&scene, &FIRST_BOARD);
}

const RESET: Golden = Golden {
    cut: 0x057a_9dd3,
    end: 0x0a54_4ceb,
    events: 0xf439_71a2_cd15_4b8d,
    picture: 0x00d0_96d0_8d7d_c323,
    sound: 0x22f0_43fc_54f1_9c0f,
    ram: 0x493a_00f8_267a_6fa6,
    scratchpad: 0xdbb3_0945_91e7_29cc,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x089a_22ec_4c8b_062b,
    state_at_end: 0x4a24_413d_7902_f28a,
};
const DELAYS: Golden = Golden {
    cut: 0x120c_8d54,
    end: 0x14cd_8e49,
    events: 0x9834_4958_3648_a0b8,
    picture: 0xe5d0_c4a3_f58c_26aa,
    sound: 0xe15b_5c54_1095_df19,
    ram: 0x8d41_d9e4_8c2f_1b94,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xbf3c_25e1_b5b2_83c5,
    state_at_end: 0x82c0_7b9f_adbc_03a1,
};
const GEOMETRY: Golden = Golden {
    cut: 0x1557_d6ad,
    end: 0x2561_e223,
    events: 0x9e65_d612_fbff_63b1,
    picture: 0xd051_d482_ff2c_5048,
    sound: 0x9c0f_50f7_6867_457c,
    ram: 0xfeda_1f26_de4b_13e4,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xb5bc_b144_fea2_a103,
    state_at_end: 0x4988_2a56_f3c7_9297,
};
const TIMERS: Golden = Golden {
    cut: 0x0df5_6aec,
    end: 0x5e80_9257,
    events: 0xdbd5_7cf4_55ef_a9ca,
    picture: 0x8a15_aed5_30c2_5c7a,
    sound: 0x3cf2_e409_5406_f6ab,
    ram: 0x827e_2532_d7c7_5f5e,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x34f5_a5f6_be9f_c41f,
    state_at_end: 0x7c80_ac0a_2017_6efe,
};
const LIST: Golden = Golden {
    cut: 0x03ee_5d65,
    end: 0xc441_3b5f,
    events: 0xaac6_38e5_b882_030d,
    picture: 0xd7ac_659e_01ad_481d,
    sound: 0x57eb_6b1c_c61d_5472,
    ram: 0x41d0_dbda_879a_ee86,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x28a2_5858_f3b0_f30a,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x79d8_8a76_0735_cb8e,
    state_at_end: 0x2c9b_3333_0d2b_3e0e,
};
const STORE: Golden = Golden {
    cut: 0x0978_f493,
    end: 0x9f3b_dae0,
    events: 0x8ed6_3666_80a6_7e4e,
    picture: 0x5743_f16a_5924_022b,
    sound: 0xf491_29d1_50d3_76ff,
    ram: 0x03f3_2377_20de_fecd,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x196c_7555_55b1_db52,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xc812_f8b4_b538_e9d2,
    state_at_end: 0x3943_b75c_f34c_fe82,
};
const COPIES: Golden = Golden {
    cut: 0x0826_299e,
    end: 0x0f6b_f927,
    events: 0x1167_cbd3_3319_2c80,
    picture: 0x34c8_88d0_de7c_9cbc,
    sound: 0x3cf0_661c_63c3_bcc0,
    ram: 0x0d0a_1fd0_5cac_ff68,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0xbbbe_5b29_f838_fcc4,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xc63b_6676_0ac0_7884,
    state_at_end: 0x3f9d_8ea1_888c_c4c5,
};
const DISC: Golden = Golden {
    cut: 0x00eb_b08b_7dc8,
    end: 0x00f4_e39b_dbf0,
    events: 0x7f13_fcc8_2d91_ef18,
    picture: 0xb873_05d5_92d4_9dab,
    sound: 0x98c5_f29d_049c_74d6,
    ram: 0x6bcb_a492_fad0_9ae4,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x931b_9b3b_f274_01ef,
    state_at_end: 0x6d39_a104_62cc_31a3,
};
const PORTS: Golden = Golden {
    cut: 0x7ea2_7d4d,
    end: 0xfa8a_2c8f,
    events: 0xbd8f_72c5_2986_1fbe,
    picture: 0xd417_20aa_5dd4_cb4a,
    sound: 0xb7eb_7a61_8f40_f1d3,
    ram: 0x7d4f_fec5_5b50_7767,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xe87d_eb6c_cfee_76e6,
    state_at_end: 0x97e7_9d58_818f_55a9,
};
const INTERLACE: Golden = Golden {
    cut: 0x0002_d7bc_4718,
    end: 0x0007_4e0a_33a4,
    events: 0xa820_0f7d_cf46_d220,
    picture: 0xc1be_11cc_eb5a_dc05,
    sound: 0x0e12_c0eb_bb9f_69b9,
    ram: 0x091e_e14a_52c6_f554,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x18b3_4aee_d2f0_115b,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x67a2_a67b_62ff_ad0f,
    state_at_end: 0xdbe8_63f6_8403_b9c4,
};
const SOUND: Golden = Golden {
    cut: 0x3884_ab7e,
    end: 0x0001_3ec6_dd6c,
    events: 0xe42b_4c2b_5460_72b7,
    picture: 0x9d94_6815_fc19_5762,
    sound: 0x4d27_28e9_2735_7792,
    ram: 0xbf61_c05f_b79e_222d,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x801a_981c_1f17_2b17,
    state_at_cut: 0x6ee0_9a44_4692_7a5d,
    state_at_end: 0x8040_df31_8473_4aa5,
};
const MACROBLOCKS: Golden = Golden {
    cut: 0x24fb_9a0e,
    end: 0x5bf2_d3f1,
    events: 0x50c1_70eb_7afe_e1e7,
    picture: 0x85e0_10df_a08b_6b49,
    sound: 0x96d4_5407_bd1e_12aa,
    ram: 0xbd1d_673a_20e0_07df,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0x87d2_a1b6_e116_3ef1,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0xbf7a_391e_984c_3605,
    state_at_end: 0x1348_eeb4_416c_e567,
};
const FIRST_BOARD: Golden = Golden {
    cut: 0x0635_8963,
    end: 0x68e9_233f,
    events: 0x7da4_d525_728c_9847,
    picture: 0x4a73_ae8a_4434_f6a2,
    sound: 0x61e3_053e_178d_c5ef,
    ram: 0xb4df_4913_911c_42c6,
    scratchpad: 0x2774_2888_f085_accd,
    video_memory: 0xe93e_9c78_cfc2_16ec,
    sound_memory: 0x091a_b0b4_b605_c552,
    state_at_cut: 0x824e_ae43_fb25_0e42,
    state_at_end: 0xa6a0_6df5_b33b_6bde,
};
