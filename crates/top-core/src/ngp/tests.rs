// SPDX-License-Identifier: MPL-2.0
use super::*;

#[test]
fn layout() {
    for (tag, version, digest) in [
        (*b"NGP ", 5, top_state::file::layout::<Board>()),
        (
            *b"NFLA",
            1,
            top_state::file::layout::<top_cart::ngp::Flash>(),
        ),
        (
            *b"NRTC",
            2,
            top_state::file::layout::<top_ngp::rtc::RtcV2>(),
        ),
        (*b"NRTC", 3, top_state::file::layout::<Rtc>()),
        (*b"NSDN", 1, top_state::file::layout::<OffState>()),
        (*b"NHLE", 1, top_state::file::layout::<HleState>()),
        (
            *b"T6W8",
            1,
            top_state::file::layout::<top_psg::t6w28::T6w28State>(),
        ),
        (
            *b"NPAM",
            1,
            top_state::file::layout::<top_audio::ngp::NgpMixer>(),
        ),
    ] {
        top_state::file::assert_locked_layout(tag, version, digest);
    }
}

extern crate std;
mod audio_wiring;
mod edits;
mod flash;
mod hle;
mod mutation;
mod pair;
mod persistence;
mod rtc_profile;
mod serial_link;
mod stock_save;
use crate::{Inspect, Play, Rewind, RunOutcome};
use alloc::{vec, vec::Vec};
use top_bus::{Apply, Class, Event, Flow, Observer, ProbeEvent, Reservation};
use top_state::file::Directory;
use top_tlcs900::Descriptor;

#[derive(Default)]
struct Trace(Vec<Apply>, Vec<Reservation>);
impl Observer for Trace {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    fn apply(&mut self, _: u16, event: &Apply) {
        self.0.push(*event);
    }
    fn reserve(&mut self, _: u16, event: &Reservation) {
        self.1.push(*event);
    }
    fn event(&mut self, _: u8, _: &Event) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}
impl Rewind for Trace {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.0.len(), self.1.len())
    }
    fn rewind(&mut self, m: &Self::Mark) {
        self.0.truncate(m.0);
        self.1.truncate(m.1);
    }
}

// Project-authored bytes checked against the complete AS images by
// testroms/ngp/verify.py. The checked-in File fixture uses these exact media.
fn hello(model: Model) -> System<Ngp> {
    guest(model, &[0xf1, 0, 0x40, 0, 0xa5, 0x68, 0xfe])
}

/// The private firmware directory, or a printed skip line. ADR-0019 wants
/// checks that need media reported as not run, never as passed.
fn bios_dir(test: &str) -> Option<std::ffi::OsString> {
    let dir = std::env::var_os("NGP_BIOS_DIR");
    if dir.is_none() {
        std::println!(
            "SKIPPED {test}: NGP_BIOS_DIR is not set, private firmware checks were not run"
        );
    }
    dir
}

/// The assembled reset stub with `program` placed at the cartridge entry.
fn guest(model: Model, program: &[u8]) -> System<Ngp> {
    let (bios, cart) = guest_media(program);
    System::ngp_testboot(model, bios.into(), cart.into(), NonZeroU64::MIN).unwrap()
}

/// The paired reset stub and cartridge behind [`guest`].
fn guest_media(program: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    let mut cart = vec![0xff; 0x80000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU HELLO");
    cart[64..64 + program.len()].copy_from_slice(program);
    (bios, cart)
}

fn fixture(model: Model) -> System<Ngp> {
    let Some(path) = std::env::var_os("NGP_FIXTURES") else {
        return hello(model);
    };
    let path = std::path::PathBuf::from(path);
    let bios = std::fs::read(path.join("reset.bin")).unwrap();
    let cart = std::fs::read(path.join("hello.ngc")).unwrap();
    System::ngp_testboot(model, bios.into(), cart.into(), NonZeroU64::MIN).unwrap()
}

fn run(s: &mut System<Ngp>, end: u64) {
    let target = Time::ngp(end);
    assert_eq!(
        s.run_until(&mut Play, target, &mut s.slot()),
        RunOutcome::Reached(target)
    );
}
fn hash(s: &mut System<Ngp>) -> u64 {
    let (mut scratch, mut cache) = s.hash_tools();
    s.state_hash(&mut scratch, &mut cache).unwrap()
}
fn snapshot(s: &System<Ngp>) -> Vec<u8> {
    let mut bytes = vec![0; s.ngp_positional_size()];
    s.save_ngp_positional(&mut bytes, &mut s.state_scratch())
        .unwrap();
    bytes
}
fn restore(s: &System<Ngp>) -> System<Ngp> {
    let mut fresh = fixture(s.machine().config.model);
    fresh
        .load_ngp_positional(&snapshot(s), &mut fresh.state_scratch())
        .unwrap();
    fresh
}

#[test]
fn paired_reset_to_hello_across_grants_and_cuts() {
    // Stop well before even the first watchdog expiry.
    let end = 16_384;
    let mut straight = fixture(Model::Ngpc);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let target = Time::ngp(end);
    assert_eq!(
        straight.run_until(&mut trace, target, &mut straight.slot()),
        RunOutcome::Reached(target)
    );
    let effects = &trace.obs.0;
    assert_eq!(trace.obs.1[0].grant, Time::ngp(RESET_HOLD));
    assert_eq!((effects[0].addr, effects[1].addr), (0xff_ff00, 0xff_ff02));
    assert!(effects.iter().all(|e| Grid.is_live(e.at)));
    let writes: Vec<_> = effects
        .iter()
        .filter(|e| e.addr == 0x4000 && e.class == Class::Change)
        .collect();
    assert_eq!(
        writes.iter().map(|w| w.written).collect::<Vec<_>>(),
        [0, 0xa5]
    );
    assert!(writes[1].at.edge < Grid::FIELD);
    assert_eq!(straight.ngp_peek(0x4000), 0xa5);
    assert_eq!(straight.ngp_registers().index[3], 0x6c00);
    let expected = hash(&mut straight);
    assert_eq!(expected, 0x4431_49c5_bca3_43f2);
    std::println!(
        "pending={} pass={} hash={expected:016x}",
        writes[0].at.edge,
        writes[1].at.edge
    );
    let mut split = fixture(Model::Ngpc);
    let mut restored = fixture(Model::Ngpc);
    for edge in [
        0,
        1,
        RESET_HOLD,
        RESET_HOLD + 1,
        767,
        768,
        769,
        writes[0].at.edge,
        writes[0].at.edge + 1,
        writes[1].at.edge - 1,
        writes[1].at.edge,
        writes[1].at.edge + 1,
        end,
    ] {
        run(&mut split, edge);
        run(&mut restored, edge);
        restored = restore(&restored);
        assert_eq!(
            split.ngp_peek(0x4000),
            if edge > writes[1].at.edge { 0xa5 } else { 0 }
        );
        assert_eq!(hash(&mut split), hash(&mut restored), "cut {edge}");
    }
    assert_eq!(expected, hash(&mut split));
    assert_eq!(expected, hash(&mut restored));
}

#[test]
fn foreign_cuts_events_and_models_fail_atomically() {
    let mut s = fixture(Model::Ngp);
    let before = hash(&mut s);
    for foreign in [Time::md(0), Time::ngcd(0), Time::jag(0)] {
        assert_eq!(
            s.submit_ngp(foreign, Input::Pad(3)),
            Err(SubmitError::Invalid)
        );
        assert_eq!(
            s.run_until(&mut Play, foreign, &mut s.slot()),
            RunOutcome::InvalidTarget
        );
        let mut bytes = snapshot(&s);
        bytes[38] = foreign.domain as u8;
        assert_eq!(
            s.load_ngp_positional(&bytes, &mut s.state_scratch()),
            Err(StateError::InvalidScalar)
        );
    }
    let bytes = snapshot(&fixture(Model::Ngpc));
    assert_eq!(
        s.load_ngp_positional(&bytes, &mut s.state_scratch()),
        Err(StateError::Identity)
    );
    assert_eq!(before, hash(&mut s));
}

#[test]
fn fixed_regions_select_priority_and_official_wait_codes() {
    let mut cs = board::Selects::new();
    assert_eq!(cs.select(0x20_0000), 2);
    for a in [0, 0x80, 0xff] {
        assert_eq!(cs.descriptor(a), Descriptor::NARROW);
    }
    for a in [
        0x4000, 0x6fff, 0x7000, 0x7fff, 0x8000, 0xbfff, 0xff_0000, 0xff_ffff,
    ] {
        let d = cs.descriptor(a);
        assert!(d.wide && d.waits == 0);
    }
    for (a, v) in [
        (0x3c, 0x20),
        (0x3e, 0x80),
        (0x3f, 0x7f),
        (0x68, 0x17),
        (0x69, 0x17),
    ] {
        cs.write(a, v);
    }
    for (a, i) in [
        (0x1f_ffff, 2),
        (0x20_0000, 0),
        (0x3f_ffff, 0),
        (0x40_0000, 2),
        (0x80_0000, 1),
        (0x9f_ffff, 1),
        (0xa0_0000, 2),
    ] {
        assert_eq!(cs.select(a), i);
    }
    cs.write(0x3c, 0x80);
    for code in 0..4 {
        cs.write(0x68, 0x14 | code);
        assert_eq!(cs.select(0x80_0000), 0);
        assert_eq!(cs.descriptor(0x80_0000), Descriptor::external(false, code));
    }
    cs.write(0x68, 0);
    cs.write(0x69, 0);
    cs.write(0x6a, 0);
    cs.write(0x5e, 0x40);
    cs.write(0x5f, 0);
    cs.write(0x6b, 0x11);
    cs.write(0x6c, 0x07);
    assert_eq!(cs.select(0x40_7fff), 3);
    assert_eq!(cs.select(0x40_8000), 4);
    assert_eq!(cs.descriptor(0x40_8000), Descriptor::NARROW);
}

#[test]
fn file_roundtrip_with_both_processors_in_flight() {
    let mut s = fixture(Model::Ngpc);
    s.access(&KEY)
        .with_auxiliary(|m| m.board.gate(&mut m.mcu, &mut m.sound, 0x55, 0));
    run(&mut s, 773);
    let mut scratch = s.state_scratch();
    let (len, chunks) = s.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let actual = s.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    let mut fresh = fixture(Model::Ngpc);
    fresh
        .load_ngp_file(&bytes[..actual], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    run(&mut fresh, 16000);
    run(&mut s, 16000);
    assert_eq!(hash(&mut s), hash(&mut fresh));
}

fn poke(s: &mut System<Ngp>, a: u32, v: u8) {
    let at = s.cut().edge;
    s.access(&KEY).with_auxiliary(|m| {
        let mut play = Play;
        let mut exec = Execution::new_reference(&mut play, Time::ngp(at + 1), &TABLE);
        MainPort {
            tracing: PhantomData::<Untraced>,
            exec: &mut exec,
            board: &mut m.board,
            rtc: &mut m.rtc,
            off: &mut m.off,
            flash: &mut m.flash,
            profile: m.config.profile,
            model: m.config.model,
            instruction_address: m.cpu.instruction_address(),
            prior: m.mcu,
            mcu: &mut m.mcu,
            link: m.link.as_deref_mut(),
            memory: &mut m.memory,
            sound: &mut m.sound,
            audio: &mut m.audio,
            data: top_tlcs900::Data::default(),
        }
        .write(a, v, at);
    });
}

#[test]
fn panel_order_power_gate_and_edge_retention() {
    let mut s = fixture(Model::Ngp);
    for input in [Input::Pad(3), Input::Pad(0x75), Input::Power(true)] {
        s.submit_ngp(Time::ngp(100), input).unwrap();
    }
    run(&mut s, 100);
    assert_eq!((s.ngp_peek(0xb0), s.ngp_peek(0xb1)), (0, 7));
    let mut s = restore(&s);
    run(&mut s, 101);
    assert_eq!((s.ngp_peek(0xb0), s.ngp_peek(0xb1)), (0x75, 6));
    assert!(!s.machine().mcu.pending(Source::Nmi));
    poke(&mut s, 0xb3, 4);
    s.submit_ngp(Time::ngp(102), Input::Power(true)).unwrap();
    run(&mut s, 103);
    assert!(!s.machine().mcu.pending(Source::Nmi));
    for down in [false, true] {
        s.submit_ngp(Time::ngp(104), Input::Power(down)).unwrap();
    }
    run(&mut s, 105);
    assert!(s.machine().mcu.pending(Source::Nmi));
    assert_eq!(
        s.submit_ngp(Time::ngp(104), Input::Reset),
        Err(SubmitError::Past)
    );
}

/// A bus read at the cut: the value and the strobe's side effects.
fn bus_read(s: &mut System<Ngp>, a: u32) -> u8 {
    let value = s.ngp_peek(a);
    let at = s.cut().edge;
    s.access(&KEY).with_auxiliary(|m| {
        let mut play = Play;
        let mut exec = Execution::new_reference(&mut play, Time::ngp(at + 1), &TABLE);
        MainPort {
            tracing: PhantomData::<Untraced>,
            exec: &mut exec,
            board: &mut m.board,
            rtc: &mut m.rtc,
            off: &mut m.off,
            flash: &mut m.flash,
            profile: m.config.profile,
            model: m.config.model,
            instruction_address: m.cpu.instruction_address(),
            prior: m.mcu,
            mcu: &mut m.mcu,
            link: m.link.as_deref_mut(),
            memory: &mut m.memory,
            sound: &mut m.sound,
            audio: &mut m.audio,
            data: top_tlcs900::Data::default(),
        }
        .cart_read(a);
    });
    value
}

#[test]
fn remapped_cartridge_retains_identity_and_absent_select_reads_zero() {
    let mut s = fixture(Model::Ngp);
    assert_eq!(s.ngp_peek(0x20_0001), 0);
    run(&mut s, 16_384);
    assert_eq!(s.ngp_peek(0x20_0001), b'L');
    assert_eq!(s.ngp_peek(0x28_0001), b'L');
    assert_eq!(s.ngp_peek(0x80_0001), 0);
    poke(&mut s, 0x3c, 0x80);
    assert_eq!(s.ngp_peek(0x20_0001), 0);
    assert_eq!(s.ngp_peek(0x80_0001), b'L');
    poke(&mut s, 0x80_0001, 0);
    assert_eq!(s.ngp_peek(0x180_0001), b'L');
    poke(&mut s, 0xff_0000, 0);
    assert_eq!(s.ngp_peek(0xff_0000), 6);
}

// SYS §§3–4, single-source board ordering. Real Z80 instructions read and
// publish the mailbox, write shared RAM, assert INT5, and drive OUT xxFF.
#[test]
fn z80_mailbox_timer_ack_and_nmi() {
    let mut s = fixture(Model::Ngpc);
    let code = [
        0x31, 0, 0x10, // LD SP,$1000
        0x3a, 0, 0x80, // LD A,($8000)
        0x32, 0xff, 0x0f, // LD ($0fff),A
        0x32, 0, 0xc0, // raise INT5
        0x76, // HALT
    ];
    let handler = [0x3e, 0x96, 0x32, 0, 0x80, 0xd3, 0xfe, 0xd3, 0xff, 0x76];
    s.access(&KEY).with_auxiliary(|m| {
        assert!(m.memory.shared.write(0, &code));
        assert!(m.memory.shared.write(0x66, &handler));
    });
    poke(&mut s, 0xbc, 0x45);
    for (a, v) in [(0x26, 1), (0x27, 2), (0x28, 1), (0x20, 0x8c), (0x25, 0xfc)] {
        poke(&mut s, a, v);
    }
    run(&mut s, 64);
    assert_eq!(s.ngp_peek(0x7fff), 0);
    poke(&mut s, 0xba, 0);
    poke(&mut s, 0xb9, 0x55);
    assert_eq!(s.machine().board.nmi, 0);
    run(&mut s, 513);
    assert_eq!(s.ngp_peek(0x7fff), 0x45);
    assert!(s.machine().mcu.z80_irq() && s.machine().mcu.pending(Source::Int5));
    poke(&mut s, 0xba, 0);
    poke(&mut s, 0xba, 1);
    assert_eq!(s.machine().board.nmi, 1);
    let mut other = restore(&s);
    run(&mut s, 950);
    for t in [514, 540, 601, 689, 720, 822, 950] {
        run(&mut other, t);
    }
    assert_eq!(hash(&mut s), hash(&mut other));
    assert_eq!(s.ngp_peek(0xbc), 0x96);
    assert!(!s.machine().mcu.z80_irq());
    assert!(s.machine().mcu.pending(Source::Int5));
    poke(&mut s, 0xb9, 0xaa);
    let now = s.machine().sound.now();
    run(&mut s, 1200);
    assert_eq!(s.machine().sound.now(), now);
    poke(&mut s, 0xb9, 0x55);
    assert_eq!((s.ngp_peek(0xbc), s.ngp_peek(0x7000)), (0x96, 0x31));
}

fn dma_setup() -> System<Ngp> {
    dma_from(0x4000)
}

fn dma_from(source: u32) -> System<Ngp> {
    use top_tlcs900::{Dma, Registers};
    let mut s = fixture(Model::Ngp);
    let mut regs = Registers {
        sr: 0xe800,
        pc: 0x4100,
        ..Registers::COLD
    };
    regs.dma[0] = Dma {
        source,
        destination: 0x7000,
        count: 1,
        mode: 0,
    };
    s.access(&KEY)
        .with_auxiliary(|m| m.cpu = Cpu::queued(regs, &[0; 4]).unwrap());
    poke(&mut s, 0x80, 0);
    poke(&mut s, 0x4000, 0x76);
    poke(&mut s, 0x7c, 0x10);
    s.access(&KEY).with_auxiliary(|m| m.mcu.request(Source::T0));
    s
}

// U-1327, main-first on a free tie. An older M1 holds the shared bus
// through its last T-state even though the opcode arrived two states earlier.
#[test]
fn shared_dma_and_m1_grants_survive_retry_and_restore() {
    let mut s = dma_setup();
    run(&mut s, 10);
    let grant = s.machine().mcu.dma_deadline().unwrap() + 8;
    run(&mut s, grant);
    poke(&mut s, 0xb9, 0x55);
    run(&mut s, grant + 1);
    assert_eq!(s.machine().board.retry, grant + 4);
    let mut resumed = restore(&s);
    run(&mut s, grant + 80);
    run(&mut resumed, grant + 8);
    assert_eq!(resumed.ngp_peek(0x7000), 0);
    assert_eq!(resumed.machine().board.retry, grant + 8);
    run(&mut resumed, grant + 9);
    assert_eq!(resumed.ngp_peek(0x7000), 0x76);
    assert_eq!(resumed.machine().board.sound.timing().grant, grant + 8);
    run(&mut resumed, grant + 80);
    assert_eq!(hash(&mut resumed), hash(&mut s));
    assert_eq!(s.ngp_registers().dma[0].count, 0);

    let mut older = dma_setup();
    run(&mut older, grant - 4);
    poke(&mut older, 0xb9, 0x55);
    run(&mut older, grant + 5);
    assert_eq!(older.machine().board.shared_until, grant + 12);
    assert!(older.machine().board.beat.is_none());
    let mut cancelled = restore(&older);
    cancelled
        .submit_ngp(Time::ngp(grant + 12), Input::Reset)
        .unwrap();
    run(&mut cancelled, grant + 21);
    assert_eq!(cancelled.ngp_peek(0x7000), 0);
    run(&mut older, grant + 9);
    assert!(older.machine().board.shared_m1_tail.is_some());
    let mut restored = restore(&older);
    run(&mut older, grant + 21);
    run(&mut restored, grant + 20);
    assert_eq!(restored.ngp_peek(0x7000), 0);
    run(&mut restored, grant + 21);
    assert_eq!(restored.ngp_peek(0x7000), 0x76);
    assert_eq!(hash(&mut older), hash(&mut restored));
}

#[test]
fn reset_preserves_a_granted_write_through_its_strobe() {
    let mut baseline = fixture(Model::Ngpc);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let target = Time::ngp(16_384);
    assert_eq!(
        baseline.run_until(&mut trace, target, &mut baseline.slot()),
        RunOutcome::Reached(target)
    );
    let pass = trace
        .obs
        .0
        .iter()
        .find(|e| e.addr == 0x4000 && e.class == Class::Change && e.written == 0xa5)
        .unwrap()
        .at
        .edge;
    for tick in [pass - 1, pass] {
        let mut s = fixture(Model::Ngpc);
        s.submit_ngp(Time::ngp(tick), Input::Reset).unwrap();
        run(&mut s, pass);
        assert_eq!(s.ngp_peek(0x4000), 0);
        let mut resumed = restore(&s);
        run(&mut resumed, pass + 1);
        run(&mut s, pass + 1);
        assert_eq!(resumed.ngp_peek(0x4000), 0xa5);
        assert_eq!(hash(&mut resumed), hash(&mut s));
    }
}

#[test]
fn mode_checks_the_issuing_instruction_and_physical_board() {
    // Same store and branch as hello, targeting MODE instead of the mailbox.
    let code = [0xf1, 0xe2, 0x87, 0, 0xff, 0x68, 0xfe];
    for (model, pc, expected) in [
        (Model::Ngpc, 0xff_0000, 128),
        (Model::Ngp, 0xff_0000, 0),
        (Model::Ngpc, 0x4100, 0),
    ] {
        let mut s = fixture(model);
        s.access(&KEY).with_auxiliary(|m| {
            m.config.bios[..code.len()].copy_from_slice(&code);
            assert!(m.memory.work.write(0x100, &code));
            m.cpu = Cpu::new(top_tlcs900::Registers {
                pc,
                ..top_tlcs900::Registers::COLD
            });
        });
        poke(&mut s, 0x87f0, 0xaa);
        run(&mut s, 4096);
        assert_eq!(s.ngp_peek(0x87e2), expected, "{model:?} {pc:x}");
    }
}

#[test]
fn mode_checks_origin_after_wrapping_out_of_bios() {
    // The queued NOP at $FFFFFF retires into LDB (XIX),$FF at $000000.
    let mut s = hello(Model::Ngpc);
    let mut regs = top_tlcs900::Registers {
        pc: 0xff_ffff,
        ..top_tlcs900::Registers::COLD
    };
    regs.index[0] = 0x87e2;
    s.access(&KEY)
        .with_auxiliary(|m| m.cpu = Cpu::queued(regs, &[0x00, 0xb4, 0x00, 0xff]).unwrap());

    while s.cut().edge < 1024 {
        let at = s.machine().next();
        run(&mut s, at + 1);
        if let Some(beat) = s
            .machine()
            .board
            .beat
            .filter(|beat| beat.req.address == 0x87e2)
        {
            assert!(beat.req.write);
            assert!(!beat.mode_write);
            run(&mut s, beat.end + 1);
            assert_eq!(s.ngp_peek(0x87e2), 0);
            return;
        }
    }
    panic!("MODE write did not reach the bus");
}

#[test]
fn terminal_line_wrap_and_vblank_obey_exclusive_cuts() {
    let mut s = fixture(Model::Ngpc);
    poke(&mut s, 0x6e, 0);
    poke(&mut s, 0x6f, 0xb1);
    run(&mut s, 1);
    assert_eq!((s.ngp_peek(0x8009), s.ngp_peek(0x8010)), (152, 64));
    run(&mut s, 47 * Grid::LINE);
    assert_eq!(s.ngp_peek(0x8009), 198);
    run(&mut s, 47 * Grid::LINE + 1);
    assert_eq!((s.ngp_peek(0x8009), s.ngp_peek(0x8010)), (0, 0));
    run(&mut s, Grid::FIELD);
    assert_eq!(s.ngp_peek(0x8009), 151);
    let mut resumed = restore(&s);
    run(&mut resumed, Grid::FIELD + 1);
    assert_eq!(resumed.ngp_peek(0x8009), 152);
    poke(&mut resumed, 0x8006, 1);
    assert_eq!(resumed.ngp_peek(0x8006), 152);
    run(&mut resumed, Grid::FIELD + Grid::LINE + 1);
    assert_eq!(resumed.ngp_peek(0x8009), 0);
}

// SYS §11 World rows, no cart, virgin RAM. Hold Power from field 90
// through 119. A shorter press can return to the initial wait (U-1329).
// NGP_BIOS_DIR selects the two raw images. The default suite needs neither.
#[test]
fn stock_video() {
    let Some(dir) = bios_dir("stock_video") else {
        return;
    };
    for (model, name, sha1, expected) in [
        (
            Model::Ngp,
            "ngp.bin",
            "470781ddb614d4eca11e5a3d8a97be0e04314af6",
            0x30a2_5e88_dcf6_df67,
        ),
        (
            Model::Ngpc,
            "ngpc.bin",
            "edc13192054a59be49c6d55f83b70e2510968e86",
            0x8a15_4729_a1b0_c6dd,
        ),
    ] {
        let bios = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
        assert_eq!(bios.len(), BIOS_LEN);
        assert_eq!(alloc::format!("{:x}", sha1::Sha1::digest(&bios)), sha1);
        let boot = || {
            let mut s =
                System::ngp_bios(model, bios.clone().into(), rtc::FIXED, NonZeroU64::MIN).unwrap();
            let cs = s.machine().board.selects;
            assert_eq!((cs.select(0x20_0000), cs.select(0x80_0000)), (2, 2));
            s.submit_ngp(Time::ngp(90 * Grid::FIELD), Input::Power(true))
                .unwrap();
            s.submit_ngp(Time::ngp(120 * Grid::FIELD), Input::Power(false))
                .unwrap();
            s
        };
        let mut s = boot();
        run(&mut s, 90 * Grid::FIELD);
        let cs = s.machine().board.selects;
        assert_eq!((cs.select(0x20_0000), cs.select(0x80_0000)), (0, 1));
        assert!(s.machine().cpu.halted());
        assert_eq!(s.ngp_peek(0xb3), 4);
        // Restore leg: the field-90 cut resumes in a fresh machine, with the
        // queued Power events inside the snapshot, and meets the straight run.
        let mut restored = boot();
        restored
            .load_ngp_positional(&snapshot(&s), &mut restored.state_scratch())
            .unwrap();
        assert_eq!(hash(&mut restored), hash(&mut s));

        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let target = Time::ngp(121 * Grid::FIELD);
        assert_eq!(
            s.run_until(&mut trace, target, &mut s.slot()),
            RunOutcome::Reached(target)
        );
        // Require an actual post-wake battery read followed by LCD setup.
        let effects = &trace.obs.0;
        let battery = effects
            .iter()
            .position(|e| e.class == Class::Sample && e.addr == 0x61 && e.sampled == 255)
            .expect("AN0 high byte");
        let writes = effects[battery + 1..]
            .iter()
            .filter(|e| e.class == Class::Change);
        // Video §1 specifies the reset key only for K1GE.
        assert!(
            writes
                .clone()
                .any(|e| e.addr == 0x87e0 && (model == Model::Ngpc || e.written == 0x52))
        );

        assert_eq!(s.ngp_peek(0xb6), 5, "BIOS wake marker");
        assert!(
            writes
                .filter(|e| (0x9000..0xc000).contains(&e.addr))
                .count()
                >= 4096,
            "{model:?} VRAM initialization"
        );
        let mut straight = boot();
        run(&mut straight, target.edge);
        assert_eq!(hash(&mut s), hash(&mut straight));
        run(&mut restored, target.edge);
        assert_eq!(hash(&mut restored), hash(&mut straight));
        assert_eq!(hash(&mut s), expected, "{model:?}");
        std::println!("{model:?} {sha1} {expected:016x}");
    }
}

fn frame_hash(s: &System<Ngp>) -> u64 {
    let kind = s.machine().config.model.kind();
    let rgb: Vec<u8> = s
        .ngp_frame()
        .pixels()
        .iter()
        .flat_map(|&p| top_k2ge::rgb8(kind, p))
        .collect();
    top_state::xxh64(0, &rgb)
}

fn write_ppm(s: &System<Ngp>, path: &std::path::Path) {
    let kind = s.machine().config.model.kind();
    let mut out = b"P6\n160 152\n255\n".to_vec();
    for &p in s.ngp_frame().pixels() {
        out.extend(top_k2ge::rgb8(kind, p));
    }
    std::fs::write(path, out).unwrap();
}

// Milestone: the language prompt that the stock setup flow shows from a virgin
// profile. Same Power hold as `stock_video`, then 300 fields. The hash covers
// the 160 x 152 frame as RGB bytes. NGP_FRAME_DIR optionally keeps a PPM.
#[test]
fn stock_setup_screen() {
    let Some(dir) = bios_dir("stock_setup_screen") else {
        return;
    };
    for (model, name, expected) in [
        (Model::Ngp, "ngp.bin", 0x98a3_08f4_c9d2_fb09),
        (Model::Ngpc, "ngpc.bin", 0x96ca_7497_ce6c_46d7),
    ] {
        let bios = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
        let mut s = System::ngp_bios(model, bios.into(), rtc::FIXED, NonZeroU64::MIN).unwrap();
        s.submit_ngp(Time::ngp(90 * Grid::FIELD), Input::Power(true))
            .unwrap();
        s.submit_ngp(Time::ngp(120 * Grid::FIELD), Input::Power(false))
            .unwrap();
        run(&mut s, 300 * Grid::FIELD);
        let mut colors: Vec<u16> = s.ngp_frame().pixels().to_vec();
        colors.sort_unstable();
        colors.dedup();
        assert!(colors.len() >= 5, "{model:?} shows a flat screen");
        if let Some(out) = std::env::var_os("NGP_FRAME_DIR") {
            write_ppm(
                &s,
                &std::path::Path::new(&out).join(alloc::format!("{model:?}.ppm")),
            );
        }
        assert_eq!(frame_hash(&s), expected, "{model:?}");
    }
}

// Synthetic mid-frame raster fixture. Timer 0 counts the HBlank pin and
// micro-DMA channel 0 moves one byte of a work RAM table to plane 1 scroll X
// per event, so every line gets its own offset. The image is a column of
// opaque pixels at the left of every tile.
fn raster_fixture(model: Model) -> System<Ngp> {
    use top_tlcs900::{Dma, Registers};
    let mut s = fixture(model);
    let mut regs = Registers {
        sr: 0xe800,
        pc: 0x4100,
        ..Registers::COLD
    };
    regs.dma[0] = Dma {
        source: 0x4200,
        destination: 0x8032,
        count: 152,
        mode: 0x08,
    };
    // JR T,-2 keeps the CPU on one instruction.
    s.access(&KEY)
        .with_auxiliary(|m| m.cpu = Cpu::queued(regs, &[0x68, 0xfe, 0, 0]).unwrap());
    poke(&mut s, 0x4100, 0x68);
    poke(&mut s, 0x4101, 0xfe);
    poke(&mut s, 0x80, 0);
    // Disable the watchdog, which would take the CPU off its loop.
    poke(&mut s, 0x6e, 0);
    poke(&mut s, 0x6f, 0xb1);
    for i in 0..152_u32 {
        poke(&mut s, 0x4200 + i, scroll_for_event(i));
    }
    for y in 0..8 {
        poke(&mut s, 0xa010 + 2 * y, 0);
        poke(&mut s, 0xa011 + 2 * y, 0xc0);
    }
    for cell in 0..32 * 19 {
        poke(&mut s, 0x9000 + 2 * cell, 1);
    }
    // Plane 1 pixel 3 is opaque against a dark background. K1GE LUT 0 maps
    // it to shade 3. K2GE uses native palette 0.
    if model == Model::Ngp {
        poke(&mut s, 0x810b, 3);
        poke(&mut s, 0x8118, 0x40);
    } else {
        poke(&mut s, 0x8286, 0xff);
        poke(&mut s, 0x8287, 0x0f);
    }
    poke(&mut s, 0x7c, 0x10);
    poke(&mut s, 0x22, 1);
    poke(&mut s, 0x20, 1);
    poke(&mut s, 0x8000, 0x40);
    s
}

// The rising HBlank edge at the start of line N fires DMA event N. The byte
// lands after the line-start sample, so line N + 1 shows it.
fn scroll_for_event(event: u32) -> u8 {
    u8::try_from(3 * event % 256).unwrap()
}

// Line 0 of frame 0 starts after 47 vertical-blank lines.
const fn line_start(frame: u64, line: u64) -> u64 {
    (47 + 199 * frame + line) * Grid::LINE
}

fn first_opaque_column(s: &System<Ngp>, line: usize) -> usize {
    s.ngp_frame().pixels()[line * 160..(line + 1) * 160]
        .iter()
        .position(|&p| p != 0)
        .unwrap()
}

#[test]
fn micro_dma_scroll_reaches_the_following_line() {
    for model in [Model::Ngp, Model::Ngpc] {
        let mut s = raster_fixture(model);
        run(&mut s, line_start(0, 151) + 961);
        for line in 1..=151_u32 {
            let scroll = usize::from(scroll_for_event(line - 1));
            assert_eq!(
                first_opaque_column(&s, line as usize),
                (8 - scroll % 8) % 8,
                "{model:?} line {line}"
            );
        }
        // Every line is a full image: opaque pixels repeat every 8 columns.
        let px = s.ngp_frame().pixels();
        assert!(px[160 * 90..160 * 91].iter().filter(|&&p| p != 0).count() >= 19);
        // Golden: the hash of the frame above, from synthetic data only.
        let expected = if model == Model::Ngp {
            0xab66_a52b_30ed_ccda
        } else {
            0x5fbc_19ae_2191_563d
        };
        assert_eq!(frame_hash(&s), expected, "{model:?}");
    }
}

#[test]
fn restored_raster_run_redraws_the_same_frame() {
    let mut straight = raster_fixture(Model::Ngpc);
    run(&mut straight, line_start(0, 70) + 500);
    let mut resumed = restore(&straight);
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    let end = line_start(1, 151) + 961;
    run(&mut straight, end);
    run(&mut resumed, end);
    assert_eq!(resumed.ngp_frame().pixels(), straight.ngp_frame().pixels());
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    // A cut inside a line changes nothing about the output.
    let mut cut = raster_fixture(Model::Ngpc);
    run(&mut cut, line_start(0, 30) + 1);
    run(&mut cut, line_start(0, 31) + 959);
    run(&mut cut, end);
    assert_eq!(cut.ngp_frame().pixels(), straight.ngp_frame().pixels());
}

#[test]
fn video_registers_read_through_the_bus() {
    let mut s = fixture(Model::Ngpc);
    assert_eq!((s.ngp_peek(0x8006), s.ngp_peek(0x8004)), (0xc6, 0xff));
    assert_eq!(s.ngp_peek(0x87fe), 0x3f);
    assert_eq!(s.ngp_peek(0x8100), 0, "reserved shade slot");
    assert_eq!(s.ngp_peek(0x8101), 7);
    poke(&mut s, 0x8201, 0xff);
    assert_eq!(s.ngp_peek(0x8201), 0x0f);
    poke(&mut s, 0x8c45, 9);
    assert_eq!(s.ngp_peek(0x8c05), 9);
    assert_eq!(s.ngp_peek(0x8c45), 0);
    run(&mut s, line_start(0, 10) + 200);
    assert_eq!(s.ngp_peek(0x8009), 10);
    assert_eq!(s.ngp_peek(0x8008), 128 - 25);
    // A mono board has no colour palette.
    let mut m = fixture(Model::Ngp);
    poke(&mut m, 0x8200, 0xff);
    assert_eq!(m.ngp_peek(0x8200), 0);
}

// A real TLCS read has no effects until the granted beat ends. Exercise a
// split and a fresh restore on that boundary, including a coincident ADC IRQ.
#[test]
fn adc_read_clears_only_at_commit() {
    fn setup() -> System<Ngp> {
        let mut s = fixture(Model::Ngp);
        s.access(&KEY).with_auxiliary(|m| {
            // LD A,($61) then JR to self (srcB.20).
            assert!(m.memory.work.write(0x100, &[0xc0, 0x61, 0x21, 0x68, 0xfe]));
            m.cpu = Cpu::new(top_tlcs900::Registers {
                pc: 0x4100,
                ..top_tlcs900::Registers::COLD
            });
        });
        s
    }
    let mut probe = setup();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let target = Time::ngp(2048);
    assert_eq!(
        probe.run_until(&mut trace, target, &mut probe.slot()),
        RunOutcome::Reached(target)
    );
    let end = trace
        .obs
        .0
        .iter()
        .find(|e| e.addr == 0x61 && e.class == Class::Sample)
        .unwrap()
        .at
        .edge;
    for done in [end - 1, end, end + 1] {
        let mut s = setup();
        run(&mut s, done - 320 + 1);
        poke(&mut s, 0x6d, 4);
        run(&mut s, end);
        let high = s.ngp_peek(0x61);
        assert_eq!(high, if done < end { 255 } else { 0 });
        assert_eq!(s.machine().mcu.pending(Source::Ad), done < end);
        let mut resumed = restore(&s);
        run(&mut s, end + 2);
        run(&mut resumed, end + 1);
        assert!(!resumed.machine().mcu.pending(Source::Ad));
        run(&mut resumed, end + 2);
        assert_eq!(s.machine().mcu.pending(Source::Ad), done > end);
        assert_eq!(s.ngp_peek(0x6d), if done > end { 128 } else { 0 });
        assert_eq!(hash(&mut s), hash(&mut resumed));
    }
}

#[test]
fn power_release_obeys_iimc_and_closed_gate_tracks_level() {
    for both in [false, true] {
        let mut s = fixture(Model::Ngpc);
        poke(&mut s, 0xb3, 4);
        poke(&mut s, 0x7b, u8::from(both));
        for (tick, down) in [
            (1, true),
            (2, true),
            (3, false),
            (4, true),
            (5, false),
            (6, true),
        ] {
            s.submit_ngp(Time::ngp(tick), Input::Power(down)).unwrap();
        }
        run(&mut s, 2);
        let offer = s.access(&KEY).with_auxiliary(|m| m.mcu.sample());
        assert_eq!(offer.vector, 0x20);
        s.access(&KEY).with_auxiliary(|m| m.mcu.clear(Source::Nmi));
        let mut s = restore(&s);
        run(&mut s, 3);
        assert!(!s.machine().mcu.pending(Source::Nmi));
        run(&mut s, 4);
        assert_eq!(s.machine().mcu.pending(Source::Nmi), both);
        run(&mut s, 5);
        s.access(&KEY).with_auxiliary(|m| m.mcu.clear(Source::Nmi));
        poke(&mut s, 0xb3, 0);
        run(&mut s, 6);
        assert!(!s.machine().mcu.pending(Source::Nmi));
        poke(&mut s, 0xb3, 4);
        run(&mut s, 7);
        assert!(s.machine().mcu.pending(Source::Nmi));
    }
}

// Single-source divider gate (U-1321). The MCU sleeps, but the live
// calendar keeps its phase across run-bit changes and a positional restore.
#[test]
fn rtc_live_bcd_through_stop_and_year_carry() {
    let mut s = fixture(Model::Ngp);
    poke(&mut s, 0x6e, 4);
    poke(&mut s, 0x6f, 0xb1);
    s.access(&KEY).with_auxiliary(|m| {
        m.cpu = Cpu::queued(top_tlcs900::Registers::COLD, &[5, 0, 0, 0]).unwrap();
    });
    for (a, v) in (0x90..=0x97).zip([0xe0, 0x99, 0x12, 0x31, 0x23, 0x59, 0x59, 0x36]) {
        poke(&mut s, a, v);
    }
    let second = TICKS_PER_SECOND;
    run(&mut s, second + 375);
    assert!(s.machine().cpu.halted());
    assert_eq!(s.ngp_peek(0x96), 0x59);
    poke(&mut s, 0x90, 0xe1);
    run(&mut s, 2 * second);
    assert_eq!(s.ngp_peek(0x91), 0x99);
    let mut resumed = restore(&s);
    run(&mut s, 2 * second + 1);
    run(&mut resumed, 2 * second + 1);
    assert_eq!(hash(&mut s), hash(&mut resumed));
    assert_eq!(
        (0x90..=0x97).map(|a| s.ngp_peek(a)).collect::<Vec<_>>(),
        [0xe1, 0, 1, 1, 0, 0, 0, 0]
    );
}

#[test]
fn rtc_seed_is_validated_and_binds_state_identity() {
    let boot = |calendar| {
        System::ngp_bios(
            Model::Ngp,
            vec![0; BIOS_LEN].into(),
            calendar,
            NonZeroU64::MIN,
        )
    };
    let leap = [0x12, 2, 0x29, 0x23, 0x59, 0x59, 3];
    for (field, invalid) in [
        (0, 0x1a),
        (1, 0x13),
        (2, 0x30),
        (3, 0x24),
        (4, 0x60),
        (5, 0x5c),
        (6, 0x13),
    ] {
        let mut bad = leap;
        bad[field] = invalid;
        assert!(matches!(boot(bad), Err(BootError::Calendar)));
    }
    let mut s = boot(leap).unwrap();
    let other = boot(rtc::FIXED).unwrap();
    // Another calendar is the same machine: its state loads here (#2279).
    let mut across = boot(leap).unwrap();
    across
        .load_ngp_positional(&snapshot(&other), &mut across.state_scratch())
        .unwrap();
    assert_eq!(snapshot(&across), snapshot(&other));
    s.access(&KEY).with_auxiliary(|m| m.rtc.second());
    assert_eq!(
        (s.ngp_peek(0x92), s.ngp_peek(0x93), s.ngp_peek(0x97)),
        (3, 1, 4)
    );
}

#[test]
fn dma_serial_read_acknowledges_at_the_strobe() {
    let mut s = dma_from(0x50);
    s.access(&KEY)
        .with_auxiliary(|m| m.mcu.request(Source::Rx0));
    run(&mut s, 10);
    let read = s.machine().mcu.dma_deadline().unwrap() + 8;
    run(&mut s, read);
    assert_eq!(s.ngp_peek(0x50), 0);
    assert!(s.machine().mcu.pending(Source::Rx0));
    let mut resumed = restore(&s);
    run(&mut resumed, read + 1);
    assert!(!resumed.machine().mcu.pending(Source::Rx0));
    resumed
        .access(&KEY)
        .with_auxiliary(|m| m.mcu.request(Source::Rx0));
    run(&mut resumed, read + 32);
    assert!(resumed.machine().mcu.pending(Source::Rx0));
}

#[test]
fn rejects_future_shared_hold_without_a_grant() {
    let mut forged = hello(Model::Ngpc);
    run(&mut forged, 16_384);
    forged
        .access(&KEY)
        .with_auxiliary(|m| m.board.shared_until = u64::MAX);

    let mut live = hello(Model::Ngpc);
    let before = hash(&mut live);
    let mut scratch = live.state_scratch();
    assert_eq!(
        live.load_ngp_positional(&snapshot(&forged), &mut scratch),
        Err(StateError::InvalidScalar)
    );
    let (len, chunks) = forged.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let actual = forged.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    assert!(
        live.load_ngp_file(&bytes[..actual], &mut scratch, &mut Directory::new(chunks))
            .is_err()
    );
    assert_eq!(live.cut(), Time::ngp(0));
    assert_eq!(hash(&mut live), before);
}

/// The checked-in File of the epoch-9 `hello` fixture. Its calendar chunk is
/// `NRTC` v2, so loading it also proves that migration to `NRTC` v3.
const EPOCH_9_FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/ngp-hello-epoch-9.topstate");

/// Load `bytes` into a fresh `hello` and prove it continues like a straight run.
fn assert_hello_file_continues(
    bytes: &[u8],
    expected_epoch: u32,
    expected_compatibility: top_state::file::Compatibility,
) -> System<Ngp> {
    assert_eq!(top_state::file::image_epoch(bytes), Ok(expected_epoch));
    let mut resumed = hello(Model::Ngpc);
    let mut scratch = resumed.state_scratch();
    let (_, chunks) = resumed.ngp_file_requirements(&mut scratch).unwrap();
    let report = resumed
        .load_ngp_file(bytes, &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(
        report,
        top_state::file::LoadReport {
            compatibility: expected_compatibility,
            tainted: false,
        }
    );
    assert_eq!(resumed.cut(), Time::ngp(16_384));
    assert_eq!(resumed.ngp_peek(0x4000), 0xa5);
    assert_eq!(resumed.machine().rtc.date_writes(), 0);

    let mut straight = hello(Model::Ngpc);
    run(&mut straight, 16_384);
    assert_eq!(hash(&mut resumed), hash(&mut straight));

    let target = Time::ngp(32_768);
    let mut straight_trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut resumed_trace = Inspect::trace(Trace::default(), TableKind::Exact);
    assert_eq!(
        straight.run_until(&mut straight_trace, target, &mut straight.slot()),
        RunOutcome::Reached(target)
    );
    assert_eq!(
        resumed.run_until(&mut resumed_trace, target, &mut resumed.slot()),
        RunOutcome::Reached(target)
    );
    assert_eq!(resumed_trace.obs.0, straight_trace.obs.0);
    assert_eq!(resumed_trace.obs.1, straight_trace.obs.1);
    assert_eq!(hash(&mut resumed), hash(&mut straight));
    resumed
}

/// The File bytes of the assembled `hello` pair at tick 16,384 (NGPC, fixed RTC).
fn hello_file() -> Vec<u8> {
    let mut s = hello(Model::Ngpc);
    run(&mut s, 16_384);
    let mut scratch = s.state_scratch();
    let (len, _) = s.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let used = s.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(used);
    bytes
}

#[test]
fn hello_file_continues_from_tick_16384() {
    // Saved from this build, so the check holds in every epoch.
    assert_hello_file_continues(&hello_file(), EPOCH, top_state::file::Compatibility::Exact);
}

// The checked-in epoch-9 fixture proves later builds still read this File.
// Do not write it again: a new one would hold `NRTC` v3 and prove less.
// `hello_file_fixture_writer` with `NGP_WRITE_FIXTURE=1` is for the next epoch.
#[test]
fn hello_file_epoch_9_fixture_continues() {
    let mut migrated =
        assert_hello_file_continues(EPOCH_9_FIXTURE, 9, top_state::file::Compatibility::Migrated);
    let mut scratch = migrated.state_scratch();
    let (len, chunks) = migrated.ngp_file_requirements(&mut scratch).unwrap();
    let mut resaved = vec![0; len];
    let used = migrated.save_ngp_file(&mut resaved, &mut scratch).unwrap();
    resaved.truncate(used);
    assert_eq!(top_state::file::image_epoch(&resaved), Ok(EPOCH));

    let mut reloaded = hello(Model::Ngpc);
    let report = reloaded
        .load_ngp_file(&resaved, &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(
        report,
        top_state::file::LoadReport {
            compatibility: top_state::file::Compatibility::Exact,
            tainted: false,
        }
    );
    assert_eq!(hash(&mut reloaded), hash(&mut migrated));
}

#[test]
fn hello_file_fixture_writer() {
    if std::env::var_os("NGP_WRITE_FIXTURE").is_none() {
        std::println!("SKIPPED hello_file_fixture_writer: NGP_WRITE_FIXTURE is not set");
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ngp-hello-epoch-9.topstate");
    std::fs::write(path, hello_file()).unwrap();
}

// Media-gated commercial game boot check for the optional HLE BIOS (#309).
// Set `NGP_HLE_GAME=<path to raw .ngp/.ngc>` and optionally `NGP_HLE_MODEL=ngp|ngpc`
// (default `ngpc`). Prints the ROM SHA-1, HLE layout digest, rendered frame
// diversity, audio activity and savestate round-trip verification.
#[test]
fn hle_boot_games() {
    struct AudioCount(usize, i32);
    impl top_bus::av::AudioSink for AudioCount {
        fn push(&mut self, batch: top_bus::av::PcmBatch<'_>) {
            self.0 += batch.frames.len();
            for &[l, r] in batch.frames {
                self.1 = self.1.max(i32::from(l).abs()).max(i32::from(r).abs());
            }
        }
    }

    let Some(path) = std::env::var_os("NGP_HLE_GAME") else {
        std::println!("SKIPPED hle_boot_games: NGP_HLE_GAME is not set");
        return;
    };
    let model = match std::env::var("NGP_HLE_MODEL").as_deref() {
        Ok("ngp") => Model::Ngp,
        _ => Model::Ngpc,
    };
    let bytes = std::fs::read(&path).expect("read NGP_HLE_GAME");
    let sha1 = sha1::Sha1::digest(&bytes);
    let mut sha1_hex = alloc::string::String::with_capacity(40);
    for b in sha1 {
        let _ = core::fmt::Write::write_fmt(&mut sha1_hex, format_args!("{b:02x}"));
    }
    let cart = Cartridge {
        image: bytes.into_boxed_slice(),
        evidence: Evidence::Auto,
        timing: Timing::MEASURED_16M,
    };
    let mut s = System::ngp_boot_hle(model, cart, &Start::FIXED, NonZeroU64::MIN)
        .expect("HLE BIOS boots game");

    let mut recovery = s.slot();
    let mut audio = AudioCount(0, 0);
    let fields = std::env::var("NGP_HLE_FIELDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(180);
    for f in 0..fields {
        // Press A briefly around field 90 so games advance past title/splash if waiting.
        if f == 90 {
            let cut = s.cut();
            let _ = s.submit_ngp(cut, Input::Pad(0x10));
        } else if f == 96 {
            let cut = s.cut();
            let _ = s.submit_ngp(cut, Input::Pad(0x00));
        }
        let target = s.ngp_field_end();
        assert_eq!(
            s.run_ngp_with_audio(&mut Play, target, &mut recovery, &mut audio),
            RunOutcome::Reached(target)
        );
    }

    let pixels = s.ngp_frame().pixels();
    let first = pixels[0];
    let distinct_from_first = pixels.iter().filter(|&&p| p != first).count();
    let non_zero = pixels.iter().filter(|&&p| p != 0).count();
    let layout_nhle = top_state::file::layout::<HleState>();

    // Verify Positional savestate round-trip and continuation match.
    let snap = snapshot(&s);
    let mut restored = System::ngp_boot_hle(
        model,
        Cartridge {
            image: std::fs::read(&path).expect("re-read").into_boxed_slice(),
            evidence: Evidence::Auto,
            timing: Timing::MEASURED_16M,
        },
        &Start::FIXED,
        NonZeroU64::MIN,
    )
    .expect("HLE re-boot");
    restored
        .load_ngp_positional(&snap, &mut restored.state_scratch())
        .expect("load positional");
    assert_eq!(hash(&mut restored), hash(&mut s));
    let next = s.ngp_field_end();
    assert_eq!(
        s.run_until(&mut Play, next, &mut recovery),
        RunOutcome::Reached(next)
    );
    let mut r_rec = restored.slot();
    assert_eq!(
        restored.run_until(&mut Play, next, &mut r_rec),
        RunOutcome::Reached(next)
    );
    assert_eq!(hash(&mut restored), hash(&mut s));

    std::println!(
        "HLE_BOOT model={model:?} sha1={sha1_hex} fields={fields} pc={:06x} non_zero={non_zero} distinct={distinct_from_first} frame={:016x} audio_frames={} audio_peak={} nhle_layout={layout_nhle:016x}",
        s.ngp_registers().pc,
        frame_hash(&s),
        audio.0,
        audio.1,
    );
    assert!(
        distinct_from_first > 0,
        "expected non-uniform rendered picture for {sha1_hex}"
    );
}

// Boot audio of both stock World BIOSes (U-1356). Same Power hold as
// `stock_video`, two A presses of six fields each at fields 330 and 390 (the
// language prompt and the step after it), then 480 fields in 60-field cuts.
// The digest covers every 48 kHz pair of `[0, 480 fields)` as little-endian
// `i16` left/right.
#[test]
fn stock_boot_sound() {
    let Some(dir) = bios_dir("stock_boot_sound") else {
        return;
    };
    for (model, name, sha1, first, peak, expected) in [
        (
            Model::Ngp,
            "ngp.bin",
            "470781ddb614d4eca11e5a3d8a97be0e04314af6",
            314_785,
            8192,
            0x7a43_1287_9e41_4288,
        ),
        (
            Model::Ngpc,
            "ngpc.bin",
            "edc13192054a59be49c6d55f83b70e2510968e86",
            131_696,
            21_415,
            0xa72c_cfb1_6a84_8243,
        ),
    ] {
        let bios = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
        assert_eq!(bios.len(), BIOS_LEN);
        assert_eq!(alloc::format!("{:x}", sha1::Sha1::digest(&bios)), sha1);
        let mut s = System::ngp_bios(model, bios.into(), rtc::FIXED, NonZeroU64::MIN).unwrap();
        s.submit_ngp(Time::ngp(90 * Grid::FIELD), Input::Power(true))
            .unwrap();
        s.submit_ngp(Time::ngp(120 * Grid::FIELD), Input::Power(false))
            .unwrap();
        for press in [330, 390] {
            s.submit_ngp(Time::ngp(press * Grid::FIELD), Input::Pad(0x10))
                .unwrap();
            s.submit_ngp(Time::ngp((press + 6) * Grid::FIELD), Input::Pad(0))
                .unwrap();
        }
        let mut sink = audio_wiring::Pairs::default();
        for end in (60..=480).step_by(60) {
            let target = Time::ngp(end * Grid::FIELD);
            assert_eq!(
                s.run_ngp_with_audio(&mut Play, target, &mut s.slot(), &mut sink),
                RunOutcome::Reached(target)
            );
        }
        let (start, pairs) = sink.frames();
        assert_eq!(start, 0);
        assert_eq!(
            pairs.len() as u64,
            (480 * Grid::FIELD).div_ceil(top_audio::ngp::PAIR_TICKS)
        );
        let loud = pairs.iter().filter(|p| **p != [0, 0]).count();
        assert!(loud > 0, "{model:?} boot is silent");
        let bytes: Vec<u8> = pairs
            .iter()
            .flat_map(|p| p.iter().flat_map(|v| v.to_le_bytes()))
            .collect();
        let got_first = pairs.iter().position(|p| *p != [0, 0]).unwrap();
        let got_peak = pairs
            .iter()
            .flatten()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap();
        let got = top_state::xxh64(0, &bytes);
        assert_eq!(
            (got_first, got_peak, got),
            (first, peak, expected),
            "{model:?}"
        );
    }
}
