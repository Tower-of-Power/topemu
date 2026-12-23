// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{Inspect, Play, RuleMatch};
use alloc::{boxed::Box, vec, vec::Vec};
use top_bus::{Apply, CycleKind, Flow, Observer, Reservation, Transaction};

#[path = "baseline_tests.rs"]
mod baseline_tests;

#[path = "boot_tests.rs"]
mod boot_tests;

#[path = "dma_tests.rs"]
mod dma_tests;

#[path = "cd_tests.rs"]
mod cd_tests;

#[path = "opt_tests.rs"]
mod opt_tests;

const PROFILE: Profile = Profile {
    board: Board::EarlyTop,
    region: Region::Japan,
};
const WATCHDOG: u64 = 3_244_030 * Grid::MASTER;

fn boot(code: &[u16]) -> System<Ngcd> {
    boot_with_policy(code, false)
}

fn firmware(code: &[u16]) -> Firmware {
    let mut rom = vec![0; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    for vector in [0x15, 0x16, 0x19, 0x1a] {
        let address = 4 * vector;
        rom[address..address + 4].copy_from_slice(&0x00c0_01c0u32.to_be_bytes());
    }
    rom[0x1c0..0x1c4].copy_from_slice(&[0x4e, 0x73, 0x4e, 0x71]); // RTE; NOP
    for (word, value) in rom[0x100..].chunks_exact_mut(2).zip(code) {
        word.copy_from_slice(&value.to_be_bytes());
    }
    let mut zoom = vec![0; ZOOM_ROM_LEN];
    for (row, value) in zoom[0xff00..0x10000].iter_mut().enumerate() {
        *value = u8::try_from(row).unwrap();
    }
    Firmware::from_normalized(rom.into_boxed_slice(), zoom.into_boxed_slice()).unwrap()
}

fn boot_with_policy(code: &[u16], strict: bool) -> System<Ngcd> {
    let boot = if strict {
        System::ngcd_boot_strict
    } else {
        System::ngcd_boot
    };
    boot(PROFILE, firmware(code), None, NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Trace {
    effects: Vec<Apply>,
    grants: Vec<Reservation>,
    events: Vec<(u8, Event)>,
    stop_pc: Option<u32>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, master: u8, event: &Event) {
        self.events.push((master, *event));
    }
    fn apply(&mut self, _: u16, event: &Apply) {
        self.effects.push(*event);
    }
    fn reserve(&mut self, _: u16, grant: &Reservation) {
        self.grants.push(*grant);
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn {
            master: MAIN, pc, ..
        } = *event
            && self.stop_pc == Some(pc)
            && !resumed
        {
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }]);
        }
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = (usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.effects.len(), self.grants.len(), self.events.len())
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.effects.truncate(mark.0);
        self.grants.truncate(mark.1);
        self.events.truncate(mark.2);
    }
}

fn run<X: Exec>(sys: &mut System<Ngcd>, exec: &mut X, at: u64, slot: &mut Slot<NgcdMachine>)
where
    X::Obs: Rewind,
{
    assert!(
        matches!(sys.run_until(exec, Time::ngcd(at), slot), RunOutcome::Reached(cut) if cut == Time::ngcd(at))
    );
}

fn drive_service_at(m: &mut NgcdMachine, deadline: u64) {
    let c = &mut m.controls;
    let board = m.config.profile.board;
    c.drive.last_service = deadline.checked_sub(c.drive.period(board)).unwrap();
    c.next_comm = deadline;
    if c.drive.is_data_playing() {
        let dp = m.config.options.speed.data_period(board);
        c.drive.last_data = deadline.checked_sub(dp).unwrap();
        c.next_data = deadline;
    } else {
        c.drive.last_data = c.drive.last_service;
        c.next_data = u64::MAX;
    }
}

fn delay_main(m: &mut NgcdMachine, delay: u64) {
    assert_eq!(delay % u64::from(Grid::M68000.get()), 0);
    m.main = M68000::power_on(MAIN_CPU, crate::cpu_identity::initial_main(), delay);
}

fn hash(sys: &mut System<Ngcd>) -> crate::StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn cpu_access(
    m: &mut NgcdMachine,
    addr: u32,
    kind: CycleKind,
    size: Size,
    data: u32,
    at: u64,
) -> u32 {
    let req = CycleReq {
        addr,
        size,
        kind,
        data,
        ..CycleReq::default()
    };
    let value = m
        .memory
        .main_bus(
            &mut m.controls,
            m.config.profile,
            &req,
            at,
            m.audio.mixer.cdda(),
        )
        .0;
    let mut play = Play;
    let mut exec =
        Execution::new_reference(&mut play, Time::ngcd(at), Ngcd::table(TableKind::Fast));
    m.drive_strobe(&mut exec, req, at).unwrap();
    value
}

/// Edit the machine behind its bus. The cut and the debug epoch stay put.
pub(super) fn tamper<T>(system: &mut System<Ngcd>, op: impl FnOnce(&mut NgcdMachine) -> T) -> T {
    system.access(&owner::KEY).with_auxiliary(op)
}

/// Publish a cut the test reached by stepping the devices itself.
fn set_cut(system: &mut System<Ngcd>, cut: Time) {
    let mut access = system.access(&owner::KEY);
    let pass = access.begin_pass();
    pass.commit(cut);
}

fn read(m: &mut NgcdMachine, addr: u32, size: Size) -> u32 {
    cpu_access(m, addr, CycleKind::Read, size, 0, 0)
}

fn write(m: &mut NgcdMachine, addr: u32, size: Size, data: u32) {
    cpu_access(m, addr, CycleKind::Write, size, data, 0);
}

#[test]
fn reset_reads_rom_vectors_and_guest_writes_underlay() {
    // MOVE.W #$7634,$000000.l; MOVE.B #0,$3A0013.l; BRA.S *
    let mut sys = boot(&[0x33fc, 0x7634, 0, 0, 0x13fc, 0, 0x003a, 0x0013, 0x60fe]);
    assert_eq!(sys.cut(), Time::ngcd(0));
    tamper(&mut sys, |m| {
        assert!(
            m.memory.ram[board::PROGRAM]
                .write(0, &[0xab, 0xcd, 0x12, 0x34, 0x44, 0x55, 0x66, 0x77])
        );
        assert_eq!(read(m, 0xc8_0000, Size::Word), 0x10);
    });
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    let vectors: Vec<_> = trace
        .obs
        .effects
        .iter()
        .take(4)
        .map(|a| (a.addr, a.sampled))
        .collect();
    assert_eq!(vectors, [(0, 0x10), (2, 0xd000), (4, 0xc0), (6, 0x100)]);
    assert!(
        trace
            .obs
            .grants
            .iter()
            .all(|r| r.master == MAIN && Grid.is_live(r.grant))
    );
    assert_eq!(tamper(&mut sys, |m| read(m, 0, Size::Word)), 0x7634);
    assert_eq!(sys.machine().main.registers().ssp, 0x0010_d000);
}

#[test]
fn board_decode_and_empty_toc() {
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| {
        assert_eq!(read(m, 0x1234, Size::Word), 0);
        assert_eq!(read(m, 0x20_0000, Size::Word), 0xffff);
        assert_eq!(read(m, 0x32_0000, Size::Word), 0xffff);
        assert_eq!(read(m, 0x32_0001, Size::Byte), 7);
        write(m, 0x80_0000, Size::Word, 0xab34);
        write(m, 0x84_0000, Size::Byte, 0x12);
        assert_eq!(read(m, 0xbf_c000, Size::Word), 0xff12);
        assert_eq!(read(m, 0x80_0000, Size::Byte), 0xff);
        write(m, 0xd0_0000, Size::Word, 0x789a);
        assert_eq!(read(m, 0xd1_0000, Size::Word), 0);
        write(m, 0x3a_001d, Size::Byte, 0);
        write(m, 0xd0_0000, Size::Word, 0x789a);
        assert_eq!(read(m, 0xd1_0000, Size::Word), 0x789a);
        write(m, 0xff_0004, Size::Word, 0xa301);
        assert_eq!(read(m, 0xf0_0204, Size::Word), 0xa301);
        assert_eq!(read(m, 0xff_011c, Size::Word), 0xdf00);
        m.controls.open = true;
        assert_eq!(read(m, 0xff_011c, Size::Word), 0xcf00);
        m.config.profile.board = Board::Cdz;
        assert_eq!(read(m, 0xff_011c, Size::Word), 0xdf00);
        assert_eq!(read(m, 0xff_0161, Size::Byte), 0x1a);
        assert_eq!(read(m, 0xff_0188, Size::Word), 0);
        assert_eq!(read(m, 0xff_018a, Size::Word), 0);
        let mut packet = [2, 0, 0, 4, 0, 0, 0, 0, 0, 4];
        for expected in [
            [0, 4, 0, 1, 0, 0, 0, 0, 0, 5],
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0xa],
        ] {
            for nibble in packet {
                write(m, 0xff_0163, Size::Byte, nibble);
                write(m, 0xff_0165, Size::Byte, 1);
            }
            write(m, 0xff_0180, Size::Word, 1);
            for nibble in expected {
                write(m, 0xff_0165, Size::Byte, 2);
                assert_eq!(read(m, 0xff_0161, Size::Byte), nibble);
                write(m, 0xff_0165, Size::Byte, 3);
                assert_eq!(read(m, 0xff_0161, Size::Byte), 0x10 | nibble);
            }
            packet[9] = 0xb; // malformed checksum resets reply payload, not transport
        }
    });
}

#[test]
fn sound_upload_mailbox_nmi_and_holds() {
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| {
        write(m, 0xff_0105, Size::Byte, 4);
        write(m, 0xe0_0001, Size::Byte, 0xff);
        assert_eq!(read(m, 0xe0_0000, Size::Word), 0xffff);
        write(m, 0xff_0127, Size::Byte, 0);
        assert_eq!(read(m, 0xe0_0000, Size::Word), 0xff00);
        // IN A,($00); OUT ($0C),A; EI; HALT. NMI handler: LD A,$C5; OUT ($0C),A; RETN.
        for (i, code) in [0xdb, 0, 0xd3, 0x0c, 0xfb, 0x76, 0x18, 0xfd]
            .into_iter()
            .enumerate()
        {
            write(
                m,
                0xe2_0000 + 2 * u32::try_from(i).unwrap(),
                Size::Word,
                code,
            );
        }
        for (i, code) in [0x3e, 0xc5, 0xd3, 0x0c, 0xed, 0x45].into_iter().enumerate() {
            write(
                m,
                0xe0_00cd + 2 * u32::try_from(i).unwrap(),
                Size::Byte,
                code,
            );
        }
        write(m, 0x32_0000, Size::Word, 0x9a00);
        assert_eq!(m.controls.sound.nmi(1).edge_id, 0);
        write(m, 0xff_0183, Size::Byte, 1);
    });
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut sys, &mut trace, 1_000, &mut slot);
    assert!(trace.obs.grants.iter().all(|r| r.master == MAIN));
    tamper(&mut sys, |m| {
        write(m, 0xff_0147, Size::Byte, 0);
        m.sound
            .resume_suspended(Grid.align_up(&SOUND_CLOCK, Time::ngcd(1_000)));
    });
    run(&mut sys, &mut trace, 100_000, &mut slot);
    assert_eq!(tamper(&mut sys, |m| read(m, 0x32_0000, Size::Byte)), 0x9a);
    assert!(trace.obs.grants.iter().any(|r| r.master == SOUND));
}

#[test]
fn watchdog_beats_kick_and_preserves_memory_and_enable() {
    // MOVE.W #0,$300000.l; BRA.S *.
    let mut sys = boot(&[0x33fc, 0, 0x0030, 0, 0x60fe]);
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    let kick = trace
        .obs
        .effects
        .iter()
        .find(|a| a.addr == 0x30_0000)
        .unwrap()
        .at
        .edge;
    for expiry in [kick - 1, kick, kick + 1] {
        let mut sys = boot(&[0x33fc, 0, 0x0030, 0, 0x60fe]);
        // Place the expiry near the real legal strobe, without waiting a whole
        // watchdog period for each ordering witness.
        tamper(&mut sys, |m| m.controls.watchdog = Some(expiry));
        tamper(&mut sys, |m| write(m, 0x80_0001, Size::Byte, 0x6a));
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut sys, &mut trace, kick, &mut slot);
        sys.save(&mut slot).unwrap();
        run(&mut sys, &mut trace, kick + 2, &mut slot);
        let retained = hash(&mut sys);
        sys.load(&mut slot).unwrap();
        run(&mut sys, &mut Play, kick + 2, &mut slot);
        assert_eq!(hash(&mut sys), retained);
        assert_eq!(sys.ngcd_card()[0], 0x6a);
        assert_eq!(
            sys.machine().controls.watchdog,
            Some(WATCHDOG + expiry.min(kick))
        );
        let kicks = trace
            .obs
            .effects
            .iter()
            .filter(|a| a.addr == 0x30_0000)
            .count();
        assert_eq!(kicks, usize::from(expiry > kick));
    }

    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| write(m, 0xff_016f, Size::Byte, 0));
    let mut slot = sys.slot();
    run(&mut sys, &mut Play, WATCHDOG, &mut slot);
    assert_eq!(sys.machine().controls.watchdog, Some(WATCHDOG));
    run(&mut sys, &mut Play, WATCHDOG + 1, &mut slot);
    assert_eq!(sys.machine().controls.watchdog, Some(2 * WATCHDOG));
}

fn transaction(
    master: u8,
    kind: CycleKind,
    addr: u32,
    size: Size,
    data: u32,
    at: u64,
) -> Transaction {
    let mut req = CycleReq {
        master,
        kind,
        addr,
        size,
        data,
        request: Time::ngcd(0),
        ..CycleReq::default()
    };
    let (timing, _) = bus::cycle_timing(&req);
    req.request.edge = at - timing.effect.unwrap();
    let (timing, clocks) = bus::cycle_timing(&req);
    let mut record = Transaction::posted(req);
    assert!(record.grant(u16::from(master), timing, clocks));
    record
}

#[test]
fn simultaneous_cd_assertions_select_decoder_first() {
    // Fixture stand-ins hold both CPU continuations after their authored
    // bus grants. The effects still use the real board scheduler.
    let t =
        Grid.align_up(&MAIN_CLOCK, Time::ngcd(Grid::IDLE_COMM)) + 30 * u64::from(Grid::Z80.get());
    for dt in [t - 1, t, t + 1] {
        let mut sys = boot(&[0x60fe]);
        tamper(&mut sys, |m| {
            m.main = M68000::power_on(MAIN_CPU, crate::cpu_identity::initial_main(), t + 2);
            m.sound = Z80::new(SOUND_CPU, top_z80::Registers::power_on(), t + 2);
            m.controls.irq.cd_mask = 0x550;
            m.controls.irq.comm_enabled = true;
            m.controls.irq.communication();
            drive_service_at(m, dt);
            m.controls.records[0] = transaction(MAIN, CycleKind::Iack, 0xff_fff5, Size::Byte, 0, t);
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            let mut exec = Execution::new_reference(&mut trace, Time::ngcd(t + 2), &TABLE);
            for at in t - 1..=t + 1 {
                m.step_with(&mut exec, at, |c, _| {
                    if at == dt {
                        c.irq.decoder();
                    }
                });
            }
            let expected = if dt <= t { 0x15 } else { 0x16 };
            assert_eq!(trace.obs.effects[0].sampled, expected);
            assert_eq!(m.controls.irq.status, 0x30);
            assert_eq!(
                m.controls.irq.acknowledge(2),
                Some(if dt <= t { 0x16 } else { 0x15 })
            );
            if dt > t {
                // The later communication service requests a fresh interrupt.
                assert_eq!(m.controls.irq.acknowledge(2), Some(0x16));
            }
            assert_eq!(m.controls.irq.level(), 0);
        });
    }
}

fn effect_edge(trace: &Trace, master: u8, address: u32) -> u64 {
    trace
        .effects
        .iter()
        .find(|effect| effect.source == top_bus::SourceId::Master(master) && effect.addr == address)
        .expect("fixture bus effect")
        .at
        .edge
}

fn replay_tie(
    sys: &mut System<Ngcd>,
    tie: u64,
    end: u64,
    assert_result: impl Fn(&mut NgcdMachine, &Trace),
) {
    let mut origin = sys.slot();
    let mut before_tie = sys.slot();
    sys.save(&mut origin).unwrap();
    let mut whole = Inspect::trace(Trace::default(), TableKind::Fast);
    let initial_pcm = sys.cut().edge.div_ceil(Grid::OUTPUT_PAIR);
    let mut pcm = Pcm(initial_pcm);
    run_audio(sys, &mut whole, end, &mut origin, &mut pcm);
    let expected_pcm = pcm.0;
    let expected_video = sys.ngcd_video().digest();
    tamper(sys, |m| assert_result(m, &whole.obs));
    let expected = hash(sys);

    sys.load(&mut origin).unwrap();
    let mut split = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut pcm = Pcm(initial_pcm);
    run_audio(sys, &mut split, tie - 1, &mut before_tie, &mut pcm);
    let pcm_before_tie = pcm.0;
    sys.save(&mut before_tie).unwrap();
    let mark = split.obs.mark();
    for restore in [false, true] {
        if restore {
            sys.load(&mut before_tie).unwrap();
            split.obs.rewind(&mark);
            pcm.0 = pcm_before_tie;
        }
        for cut in [tie, tie + 1, end] {
            run_audio(sys, &mut split, cut, &mut before_tie, &mut pcm);
        }
        assert_eq!(pcm.0, expected_pcm);
        assert_eq!(sys.ngcd_video().digest(), expected_video);
        tamper(sys, |m| assert_result(m, &split.obs));
        assert_eq!(split.obs.effects, whole.obs.effects);
        assert_eq!(split.obs.grants, whole.obs.grants);
        assert_eq!(hash(sys), expected);
    }
}

#[test]
fn sound_strobes_across_coincident_command_request_and_reset() {
    let period = u64::from(Grid::Z80.get());
    let t = period * 40;
    for (main, port, op) in [
        (0x32_0000, 0, 0xdb), // Command meets IN A,($00).
        (0x32_0000, 8, 0xd3), // Command meets OUT ($08),A.
        (0xff_0127, 0, 0xdb), // BUSREQ meets an already granted read.
        (0xff_0183, 0, 0xdb), // Reset cancels an equal or later read.
    ] {
        let mut code = Vec::new();
        immediate_move(
            &mut code,
            0x13fc,
            if main == 0x32_0000 { 0xa4 } else { 0 },
            main,
        );
        code.push(0x60fe);
        let mut reference = boot(&code);
        let mut slot = reference.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut reference, &mut trace, t, &mut slot);
        let main_effect = effect_edge(&trace.obs, MAIN, main);
        // Trace the unshifted sound program to locate its I/O strobe.
        let mut reference = boot(&[0x60fe]);
        tamper(&mut reference, |m| {
            assert!(m.memory.ram[board::SOUND_RAM].write(0, &[op, port, 0x76]));
            write(m, 0xff_0183, Size::Byte, 1);
        });
        let mut slot = reference.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut reference, &mut trace, t, &mut slot);
        let sound_effect = trace
            .obs
            .events
            .iter()
            .find_map(|(master, event)| match *event {
                Event::Cycle {
                    kind: CycleKind::IoRead | CycleKind::IoWrite,
                    effect,
                    ..
                } if *master == SOUND => Some(effect),
                _ => None,
            })
            .expect("sound port effect");

        // A CPU strobe cannot move by one NGCD tick. Sweep the neighbouring
        // legal Z80 edges and split/restore at t−1/t/t+1 for each schedule.
        for sound_at in [t - period, t, t + period] {
            let mut sys = boot(&code);
            tamper(&mut sys, |m| {
                assert!(m.memory.ram[board::SOUND_RAM].write(0, &[op, port, 0x76]));
                write(m, 0xff_0183, Size::Byte, 1);
                m.main = M68000::power_on(
                    MAIN_CPU,
                    crate::cpu_identity::initial_main(),
                    t - main_effect,
                );
                m.sound = Z80::new(
                    SOUND_CPU,
                    top_z80::Registers::power_on(),
                    sound_at - sound_effect,
                );
            });
            replay_tie(&mut sys, t, t + 6 * period, |m, trace| {
                let io = trace
                    .events
                    .iter()
                    .find_map(|(master, event)| match *event {
                        Event::Cycle {
                            kind: CycleKind::IoRead | CycleKind::IoWrite,
                            data,
                            effect,
                            ..
                        } if *master == SOUND => Some((effect, data)),
                        _ => None,
                    });
                let completes = main != 0xff_0183 || sound_at < t;
                let data = match (main, op, sound_at >= t) {
                    (0x32_0000, 0xdb, true) => 0xa4,
                    (_, 0xd3, _) => u32::from(top_z80::Registers::power_on().a),
                    _ => 0,
                };
                assert_eq!(io, completes.then_some((sound_at, data)));
                assert_eq!(
                    m.controls.sound.nmi(t + 6 * period).edge_id,
                    u64::from(main == 0x32_0000 && port == 8 && sound_at < t)
                );
                if main == 0xff_0127 {
                    assert!(
                        trace
                            .grants
                            .iter()
                            .all(|grant| grant.master != SOUND || grant.grant.edge < t)
                    );
                }
            });
        }
    }
}

#[test]
fn timer_expiry_and_software_acknowledge_across_the_strobe() {
    // The guest supplies a real aligned $3C000C acknowledge strobe.
    let code = [0x33fc, 2, 0x003c, 0x000c, 0x60fe];
    let mut reference = boot(&code);
    let mut slot = reference.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut reference, &mut trace, 100_000, &mut slot);
    let t = effect_edge(&trace.obs, MAIN, 0x3c_000c);
    assert_eq!(t % Grid::DOT, 0);
    for expiry in [t - Grid::DOT, t, t + Grid::DOT] {
        let mut sys = boot(&code);
        tamper(&mut sys, |m| {
            let video = &mut m.memory.video;
            video.port_write(6, 0x30, expiry - 2 * Grid::DOT);
            video.port_write(10, 2, expiry - 2 * Grid::DOT);
        });
        replay_tie(&mut sys, t, t + Grid::DOT + 1, |m, _| {
            assert_eq!(
                m.memory.video.timer_deadline(),
                expiry + (1 << 32) * Grid::DOT
            );
            assert_eq!(m.controls.irq.level(), if expiry > t { 3 } else { 0 });
        });
    }
}

#[test]
fn vblank_replays_on_enable_and_ipl_samples_the_old_level() {
    let mut sys = boot(&[0x60fe]);
    tamper(&mut sys, |m| {
        let t = 100 * Grid::DOT;
        m.controls.irq.vblank();
        assert_eq!(m.controls.irq.level(), 0);
        m.controls.irq.set_vblank_mask(0xff30);
        assert_eq!(m.controls.irq.level(), 1);
        m.controls.ipl.drive(&Grid, &IPL, 1, Time::ngcd(t));
        assert_eq!(m.controls.ipl.sample(&Grid, &IPL, t).level, 0);
        assert_eq!(m.controls.ipl.sample(&Grid, &IPL, t + 1).level, 1);
        assert_eq!(m.controls.irq.acknowledge(1), Some(0x1a));
        m.controls.irq.set_vblank_mask(0xff30);
        assert_eq!(m.controls.irq.level(), 0);
        let wrap = 15 * Grid::LINE + 1_424 * Grid::MASTER;
        assert_eq!(m.memory.video.port_read(6, wrap - 1) >> 7, 0x1ff);
        assert_eq!(m.memory.video.port_read(6, wrap) >> 7, 0xf8);
        assert_eq!(m.memory.video.port_read(6, wrap + 1) >> 7, 0xf8);
    });
}

#[derive(Default)]
struct Pcm(u64);
impl top_bus::av::AudioSink for Pcm {
    fn push(&mut self, batch: top_bus::av::PcmBatch<'_>) {
        assert_eq!(self.0, batch.first);
        assert_eq!(batch.rate, 48_000);
        assert!(batch.frames.iter().all(|frame| *frame == [0; 2]));
        self.0 += batch.frames.len() as u64;
    }
}

#[test]
fn cuts_round_trip_with_in_flight_cycles_and_pending_tray() {
    let mut sys = boot(&[0x60fe]);
    let mut slot = sys.slot();
    let mut scratch = sys.state_scratch();
    assert!(matches!(
        sys.run_until(&mut Play, Time::md(0), &mut slot),
        RunOutcome::InvalidTarget
    ));
    for foreign in [Time::drive(0), Time::jag(0)] {
        assert_eq!(
            sys.submit_ngcd(foreign, Input::Reset),
            Err(SubmitError::Invalid)
        );
    }
    sys.submit_ngcd(Time::ngcd(Grid::FIELD), Input::TrayOpen(true))
        .unwrap();
    let first = 4000; // Between the first vector grant and its effect.
    let mut pcm = Pcm::default();
    let audio_run = |sys: &mut System<Ngcd>, slot: &mut Slot<NgcdMachine>, pcm: &mut Pcm, at| {
        assert!(
            matches!(sys.run_ngcd_with_audio(&mut Play, Time::ngcd(at), slot, pcm),
            RunOutcome::Reached(cut) if cut == Time::ngcd(at))
        );
    };
    audio_run(&mut sys, &mut slot, &mut pcm, first);
    let mut image = vec![0; sys.ngcd_positional_size()];
    sys.positional_checkpoint(&mut image, &mut scratch).unwrap();
    for tag in [0, 1, 2, 4, DomainId::Jag as u8, 255] {
        image[38] = tag;
        assert_eq!(
            sys.load_ngcd_positional(&image, &mut scratch),
            Err(StateError::InvalidScalar)
        );
    }
    image[38] = 3;
    let saved = hash(&mut sys);
    audio_run(&mut sys, &mut slot, &mut pcm, Grid::FIELD);
    assert!(!sys.machine().controls.open);
    audio_run(&mut sys, &mut slot, &mut pcm, Grid::FIELD);
    audio_run(&mut sys, &mut slot, &mut pcm, Grid::FIELD + 1);
    assert!(sys.machine().controls.open);
    assert_eq!(pcm.0, (Grid::FIELD + 1).div_ceil(Grid::OUTPUT_PAIR));
    let uninterrupted = hash(&mut sys);
    sys.load_ngcd_positional(&image, &mut scratch).unwrap();
    assert_eq!(sys.cut(), Time::ngcd(first));
    assert_eq!(hash(&mut sys), saved);
    run(&mut sys, &mut Play, Grid::FIELD - 1, &mut slot);
    run(&mut sys, &mut Play, Grid::FIELD, &mut slot);
    run(&mut sys, &mut Play, Grid::FIELD + 1, &mut slot);
    assert_eq!(hash(&mut sys), uninterrupted);
}

#[test]
fn debugger_stop_uses_ngcd_time_and_retains_exclusive_state() {
    let mut sys = boot(&[0x7002, 0x60fe]); // MOVEQ #2,D0; BRA *
    let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
    let mut inspect = Inspect::trace(
        Trace {
            stop_pc: Some(0xc0_0100),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let RunOutcome::Stopped { cut, stops } = sys.run_ngcd_stoppable(
        &mut inspect,
        Time::ngcd(90_000),
        &mut recovery,
        &mut endpoint,
    ) else {
        panic!("expected first instruction stop")
    };
    assert!(Grid.is_live(cut));
    assert_eq!(stops[0].at, Time::ngcd(cut.edge - 1));
    assert_eq!(sys.machine().main.registers().d[0], 0);
    let mut uninterrupted = boot(&[0x7002, 0x60fe]);
    let mut slot = uninterrupted.slot();
    run(&mut uninterrupted, &mut Play, cut.edge, &mut slot);
    assert_eq!(hash(&mut sys), hash(&mut uninterrupted));
    inspect.resume.replace(&stops);
    assert_eq!(
        sys.run_ngcd_stoppable(
            &mut inspect,
            Time::ngcd(90_000),
            &mut recovery,
            &mut endpoint
        ),
        RunOutcome::Reached(Time::ngcd(90_000))
    );
    assert_eq!(sys.machine().main.registers().d[0], 2);
}

fn immediate_move(code: &mut Vec<u16>, opcode: u16, data: u16, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    code.extend_from_slice(&[
        opcode,
        data,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

#[test]
fn command_edge_survives_busreq_and_restore_until_z80_accepts() {
    let mut code = Vec::new();
    immediate_move(&mut code, 0x13fc, 1, 0xff_0183);
    code.extend([0x4e71; 25]);
    immediate_move(&mut code, 0x13fc, 0, 0xff_0127);
    immediate_move(&mut code, 0x13fc, 0x5a, 0x32_0000);
    immediate_move(&mut code, 0x13fc, 0, 0xff_0147);
    code.push(0x60fe);
    let z80 = [0x3e, 0, 0xd3, 8, 0x76, 0x18, 0xfd]; // Enable NMI, then HALT.
    let handler = [0xdb, 0, 0xd3, 0x0c, 0xed, 0x45]; // Forward command to result.
    let machine = || {
        let mut sys = boot(&code);
        tamper(&mut sys, |m| {
            let ram = &mut m.memory.ram[board::SOUND_RAM];
            assert!(ram.write(0, &z80));
            assert!(ram.write(0x66, &handler));
        });
        sys
    };
    let end = 300_000;
    let mut uninterrupted = machine();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut slot = uninterrupted.slot();
    run(&mut uninterrupted, &mut trace, end, &mut slot);
    let expected = hash(&mut uninterrupted);
    let find_write = |address| {
        trace
            .obs
            .effects
            .iter()
            .find(|e| e.addr == address)
            .unwrap()
            .at
            .edge
    };
    let (hold, command, release) = (
        find_write(0xff_0127),
        find_write(0x32_0000),
        find_write(0xff_0147),
    );
    assert!(
        trace
            .obs
            .grants
            .iter()
            .all(|r| r.master == MAIN || r.grant.edge < hold || r.grant.edge >= release)
    );
    assert_eq!(
        trace
            .obs
            .effects
            .iter()
            .filter(|a| a.source == top_bus::SourceId::Master(SOUND) && a.addr == 0x66)
            .count(),
        1
    );
    assert_eq!(
        tamper(&mut uninterrupted, |m| read(m, 0x32_0000, Size::Byte)),
        0x5a
    );

    let mut sys = machine();
    let mut slot = sys.slot();
    let mut trace_split = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace_split, command - 1, &mut slot);
    run(&mut sys, &mut trace_split, command, &mut slot);
    assert_eq!(sys.machine().controls.sound.nmi(command).edge_id, 0);
    run(&mut sys, &mut trace_split, command + 1, &mut slot);
    assert_eq!(sys.machine().controls.sound.nmi(command + 1).edge_id, 1);
    sys.save(&mut slot).unwrap();
    let mark = trace_split.obs.mark();
    run(&mut sys, &mut trace_split, end, &mut slot);
    assert_eq!(hash(&mut sys), expected);
    assert_eq!(trace_split.obs.effects, trace.obs.effects);
    assert_eq!(trace_split.obs.grants, trace.obs.grants);
    sys.load(&mut slot).unwrap();
    trace_split.obs.rewind(&mark);
    run(&mut sys, &mut trace_split, end, &mut slot);
    assert_eq!(hash(&mut sys), expected);
    assert_eq!(trace_split.obs.effects, trace.obs.effects);
    assert_eq!(trace_split.obs.grants, trace.obs.grants);
}

#[test]
fn word_palette_strobe_is_after_the_timed_raster_fetch() {
    let mut code = Vec::new();
    immediate_move(&mut code, 0x33fc, 0x5678, 0x40_0000);
    code.push(0x60fe);
    let mut sys = boot(&code);
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 100_000, &mut slot);
    let t = trace
        .obs
        .effects
        .iter()
        .find(|a| a.addr == 0x40_0000)
        .unwrap()
        .at
        .edge;

    for at in [t - 1, t, t + 1] {
        let mut sys = boot(&code);
        tamper(&mut sys, |m| write(m, 0x40_0000, Size::Word, 0x1234));
        let mut slot = sys.slot();
        run(&mut sys, &mut Play, at, &mut slot);
        sys.save(&mut slot).unwrap();
        let witness = |sys: &mut System<Ngcd>| {
            let mut play = Play;
            let mut exec = Execution::new_reference(&mut play, Time::ngcd(at + 1), &TABLE);
            let mut sampled = None;
            tamper(sys, |machine| {
                machine.step_with(&mut exec, at, |_, m| {
                    sampled = m.video.palette_bytes().first_chunk::<2>().copied();
                });
            });
            tamper(sys, |m| m.audio.mixer.advance(at + 1));
            set_cut(sys, Time::ngcd(at + 1));
            u16::from_be_bytes(sampled.unwrap())
        };
        let expected = if at <= t { 0x1234 } else { 0x5678 };
        assert_eq!(witness(&mut sys), expected);
        run(&mut sys, &mut Play, t + 2, &mut slot);
        let uninterrupted = hash(&mut sys);
        sys.load(&mut slot).unwrap();
        assert_eq!(witness(&mut sys), expected);
        run(&mut sys, &mut Play, t + 2, &mut slot);
        assert_eq!(hash(&mut sys), uninterrupted);
        assert_eq!(tamper(&mut sys, |m| read(m, 0x40_0000, Size::Word)), 0x5678);
    }
}

#[test]
fn live_iack_uses_the_decoder_edge_and_restores_its_granted_receipt() {
    let machine = || {
        // MOVE #$2000,SR; NOP; BRA *. The vector entries point to RTE.
        let mut sys = cd_tests::mounted_mode1(&[0x46fc, 0x2000, 0x4e71, 0x60fe]);
        tamper(&mut sys, |m| {
            delay_main(m, Grid.align_up(&MAIN_CLOCK, Time::ngcd(Grid::IDLE_COMM)));
            let c = &mut m.controls;
            c.irq.cd_mask = 0x550;
            c.irq.comm_enabled = true;
        });
        sys
    };
    let end = Grid::IDLE_COMM + 140_000;
    let mut baseline = machine();
    let mut slot = baseline.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut baseline, &mut trace, end, &mut slot);
    let at = trace
        .obs
        .events
        .iter()
        .find_map(|(_, event)| match *event {
            Event::Cycle {
                kind: CycleKind::Iack,
                effect,
                data: 0x16,
                ..
            } => Some(effect),
            _ => None,
        })
        .expect("communication interrupt must reach the CPU");

    for publication in [at - 1, at, at + 1] {
        let mut sys = machine();
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let playing_at = Grid::IDLE_COMM + 1;
        run(&mut sys, &mut trace, playing_at, &mut slot);
        tamper(&mut sys, |m| {
            cd_tests::start_mode1(m, playing_at);
            drive_service_at(m, publication);
        });
        run(&mut sys, &mut trace, at - 1, &mut slot);
        let mut saved = sys.slot();
        sys.save(&mut saved).unwrap();
        let mark = trace.obs.mark();
        let deliver =
            |sys: &mut System<Ngcd>, trace: &mut Inspect<Trace>, slot: &mut Slot<NgcdMachine>| {
                for tick in [at, at + 1, end] {
                    run(sys, trace, tick, slot);
                }
            };
        deliver(&mut sys, &mut trace, &mut slot);
        let expected: &[u32] = if publication <= at {
            &[0x15, 0x16]
        } else {
            // The first IACK has already cleared communication, so the
            // transport delivers a fresh request alongside the decoder.
            &[0x16, 0x15, 0x16]
        };
        let observed: Vec<_> = trace
            .obs
            .events
            .iter()
            .filter_map(|(_, event)| match *event {
                Event::Cycle {
                    kind: CycleKind::Iack,
                    data,
                    ..
                } => Some(data),
                _ => None,
            })
            .collect();
        assert_eq!(observed, expected);
        assert_eq!(sys.machine().controls.irq.status, 0x30);
        let hash_after = hash(&mut sys);
        let effects = trace.obs.effects.clone();
        let grants = trace.obs.grants.clone();
        sys.load(&mut saved).unwrap();
        trace.obs.rewind(&mark);
        deliver(&mut sys, &mut trace, &mut slot);
        assert_eq!(hash(&mut sys), hash_after);
        assert_eq!(trace.obs.effects, effects);
        assert_eq!(trace.obs.grants, grants);
    }
}

#[test]
fn opening_tray_precedes_the_stand_in_publication_and_keeps_idle_service() {
    let before_sample = Grid::IDLE_COMM.div_ceil(Grid::OUTPUT_PAIR);
    let t = before_sample * Grid::OUTPUT_PAIR;
    for opened in [t - 1, t, t + 1] {
        let mut sys = boot(&[0x60fe]);
        tamper(&mut sys, |m| {
            m.controls.irq.cd_mask = 0x50;
            m.controls.irq.comm_enabled = true;
            drive_service_at(m, t);
        });
        sys.submit_ngcd(Time::ngcd(opened), Input::TrayOpen(true))
            .unwrap();
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut output = Pcm::default();
        for (cut, count) in [(t - 1, before_sample), (t, before_sample)] {
            assert!(
                matches!(sys.run_ngcd_with_audio(&mut trace, Time::ngcd(cut), &mut slot, &mut output),
                RunOutcome::Reached(reached) if reached == Time::ngcd(cut))
            );
            assert_eq!(output.0, count);
        }
        assert_eq!(sys.machine().controls.open, opened < t);
        sys.save(&mut slot).unwrap();
        let mark = trace.obs.mark();
        let mut retained = None;
        for restore in [false, true] {
            if restore {
                sys.load(&mut slot).unwrap();
                trace.obs.rewind(&mark);
            }
            let mut exec = Execution::new_reference(&mut trace, Time::ngcd(t + 1), &TABLE);
            let mut publication_allowed = None;
            let mut status_before_comm = None;
            tamper(&mut sys, |machine| {
                machine.step_with(&mut exec, t, |c, _| {
                    publication_allowed = Some(!c.open);
                    status_before_comm = Some(c.irq.status);
                });
            });
            assert_eq!(publication_allowed, Some(opened > t));
            assert_eq!(status_before_comm, Some(0));
            assert_eq!(sys.machine().controls.irq.status, 0x10);
            assert_eq!(sys.machine().controls.next_comm, t + Grid::IDLE_COMM);
            assert_eq!(tamper(&mut sys, |m| read(m, 0xff_0188, Size::Word)), 0);
            tamper(&mut sys, |m| m.audio.mixer.advance(t + 1));
            set_cut(&mut sys, Time::ngcd(t + 1));
            run(&mut sys, &mut trace, t + 2, &mut slot);
            assert!(sys.machine().controls.open);
            let observed = (
                hash(&mut sys),
                trace.obs.effects.clone(),
                trace.obs.grants.clone(),
            );
            assert_eq!(retained.get_or_insert(observed.clone()), &observed);
        }
        sys.load(&mut slot).unwrap();
        assert!(
            matches!(sys.run_ngcd_with_audio(&mut trace, Time::ngcd(t + 1), &mut slot, &mut output),
            RunOutcome::Reached(reached) if reached == Time::ngcd(t + 1))
        );
        assert_eq!(output.0, before_sample + 1);
    }
}

#[test]
fn reset_at_raster_slot_still_serves_vblank_and_animation() {
    const LATCH: u64 = 58 * Grid::MASTER;
    // The first guest write after reset enables the masked VBlank source.
    let code = [0x33fc, 0x0030, 0x00ff, 0x0004, 0x60fe];
    for watchdog in [false, true] {
        for (t, vblank) in [(Grid::LINE + LATCH, true), (24 * Grid::LINE + LATCH, false)] {
            for reset_at in [t - 1, t, t + 1] {
                let mut sys = boot(&code);
                if watchdog {
                    tamper(&mut sys, |m| m.controls.watchdog = Some(reset_at));
                } else {
                    sys.submit_ngcd(Time::ngcd(reset_at), Input::Reset).unwrap();
                }
                replay_tie(&mut sys, t, t + 90_000, |m, trace| {
                    let survives = reset_at <= t;
                    assert_eq!(read(m, 0xff_0004, Size::Word), 0x30);
                    if vblank {
                        assert_eq!(m.controls.irq.level(), u8::from(survives));
                        assert_eq!(m.controls.ipl.level, u8::from(survives));
                        let enable = trace
                            .effects
                            .iter()
                            .rev()
                            .find(|a| a.addr == 0xff_0004)
                            .unwrap()
                            .at
                            .edge;
                        assert!(enable > t && enable > reset_at);
                        assert_eq!(m.controls.ipl.sample(&Grid, &IPL, enable).level, 0);
                        assert_eq!(
                            m.controls.ipl.sample(&Grid, &IPL, enable + 1).level,
                            u8::from(survives)
                        );
                    } else {
                        assert_eq!(
                            m.memory.video.port_read(6, t + 90_000) & 7,
                            u16::from(survives)
                        );
                    }
                });
            }
        }
    }
}

#[test]
fn reset_at_idle_communication_tick_restarts_the_period() {
    let t = Grid::IDLE_COMM;
    for watchdog in [false, true] {
        for reset_at in [t - 1, t, t + 1] {
            let mut sys = boot(&[0x60fe]);
            tamper(&mut sys, |m| m.controls.irq.cd_mask = 0x50);
            if watchdog {
                tamper(&mut sys, |m| m.controls.watchdog = Some(reset_at));
            } else {
                sys.submit_ngcd(Time::ngcd(reset_at), Input::Reset).unwrap();
            }
            let mut slot = sys.slot();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            run(&mut sys, &mut trace, t, &mut slot);
            sys.save(&mut slot).unwrap();
            let mark = trace.obs.mark();
            let mut retained = None;
            for restore in [false, true] {
                if restore {
                    sys.load(&mut slot).unwrap();
                    trace.obs.rewind(&mark);
                }
                let mut exec = Execution::new_reference(&mut trace, Time::ngcd(t + 1), &TABLE);
                tamper(&mut sys, |machine| {
                    machine.step_with(&mut exec, t, |c, _| {
                        assert_eq!(c.irq.cd_mask, if reset_at > t { 0x50 } else { 0 });
                        assert_eq!(c.irq.status, 0);
                        // Enable the masked request here to make the service observable.
                        c.irq.cd_mask = 0x50;
                        c.irq.comm_enabled = true;
                    });
                });
                assert_eq!(
                    sys.machine().controls.irq.status,
                    if reset_at <= t { 0 } else { 0x10 }
                );
                tamper(&mut sys, |m| m.audio.mixer.advance(t + 1));
                set_cut(&mut sys, Time::ngcd(t + 1));
                run(&mut sys, &mut trace, t + 2, &mut slot);
                assert_eq!(sys.machine().controls.irq.status, 0);
                let observed = (
                    hash(&mut sys),
                    trace.obs.effects.clone(),
                    trace.obs.grants.clone(),
                );
                assert_eq!(retained.get_or_insert(observed.clone()), &observed);
            }
        }
    }
}

#[test]
fn sega_positional_images_refuse_foreign_cut_tags() {
    // Preserve each image's actual profile, identity and continuation.
    const CUT_DOMAIN: usize = 38;
    let mut rom = vec![0; 0x200];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0x80, 0x00, 0x00, 0, 0x01, 0x00]);
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    let board = crate::Board::EARLY_NTSC;
    let mut md = System::<crate::Md>::power_on(
        board,
        rom.clone().into_boxed_slice(),
        Box::new([]),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut cd = System::<crate::MdCd>::power_on_cd(
        board,
        rom.clone().into_boxed_slice(),
        0,
        false,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut mars = System::<crate::S32x>::power_on_serial(
        board,
        rom.into_boxed_slice(),
        Box::new([]),
        NonZeroU64::MIN,
    )
    .unwrap();
    let (mut md_scratch, mut cd_scratch, mut mars_scratch) =
        (md.state_scratch(), cd.state_scratch(), mars.state_scratch());
    let mut md_image = vec![0; md.positional_len()];
    let mut cd_image = vec![0; cd.cd_positional_len()];
    let mut mars_image = vec![0; mars.positional_len()];
    md.encode(&mut md_image, &mut md_scratch).unwrap();
    cd.encode_cd(&mut cd_image, &mut cd_scratch).unwrap();
    mars.encode(&mut mars_image, &mut mars_scratch).unwrap();
    for image in [&mut md_image, &mut cd_image, &mut mars_image] {
        assert_eq!(image[CUT_DOMAIN], DomainId::Md as u8);
    }
    for tag in [DomainId::Ngcd as u8, DomainId::Jag as u8, u8::MAX] {
        for image in [&mut md_image, &mut cd_image, &mut mars_image] {
            image[CUT_DOMAIN] = tag;
        }
        assert_eq!(
            md.decode(&md_image, &mut md_scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(
            cd.decode_cd(&cd_image, &mut cd_scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(
            mars.decode(&mars_image, &mut mars_scratch),
            Err(StateError::InvalidScalar)
        );
    }
    assert_eq!([md.cut(), cd.cut(), mars.cut()], [Time::md(0); 3]);
}

#[test]
fn video_file_roundtrip_preserves_published_pixels_and_prepared_bank() {
    let mut system = boot(&[0x60fe]);
    visible_sprite(&mut system);
    let at = 40 * Grid::LINE + top_lspc::LINE_SAMPLE;
    let mut slot = system.slot();
    run(&mut system, &mut Play, at + 1, &mut slot);
    let pixel = system.ngcd_video().pixel(20, 0).unwrap();
    assert_eq!((pixel.bank, pixel.word), (false, 0x4f00));
    tamper(&mut system, |m| {
        write(m, 0x3a_000f, Size::Byte, 0);
        write(m, 0x40_0462, Size::Word, 0x20f0);
    });
    let (mut scratch, _) = system.hash_tools();
    let mut bytes = vec![0; system.ngcd_positional_size()];
    let size = system.save_ngcd_file(&mut bytes, &mut scratch).unwrap();
    let before = hash(&mut system);
    run(&mut system, &mut Play, Grid::FIELD, &mut slot);
    let after = hash(&mut system);
    let surface = system.ngcd_video();
    let prepared = surface.pixel(20, 2).unwrap();
    let new = surface.pixel(20, 3).unwrap();
    assert_eq!((prepared.bank, prepared.word), (false, 0x4f00));
    assert_eq!((new.bank, new.word), (true, 0x20f0));
    let report = system
        .load_ngcd_file(
            &bytes[..size],
            &mut scratch,
            &mut top_state::file::Directory::new(32),
        )
        .unwrap();
    assert_eq!(report.compatibility, top_state::file::Compatibility::Exact);
    assert_eq!(hash(&mut system), before);
    run(&mut system, &mut Play, Grid::FIELD, &mut slot);
    assert_eq!(hash(&mut system), after);
}

fn run_audio<X: Exec<Obs = Trace>>(
    sys: &mut System<Ngcd>,
    exec: &mut X,
    at: u64,
    slot: &mut Slot<NgcdMachine>,
    pcm: &mut Pcm,
) {
    assert!(matches!(
        sys.run_ngcd_with_audio(exec, Time::ngcd(at), slot, pcm),
        RunOutcome::Reached(cut) if cut.edge == at
    ));
}

fn shifted_main(system: &mut System<Ngcd>, code: &[u16], address: u32, at: u64) {
    let mut origin = boot(code);
    let mut slot = origin.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut origin, &mut trace, 100_000, &mut slot);
    let shift = at - effect_edge(&trace.obs, MAIN, address);
    assert_eq!(shift % u64::from(Grid::M68000.get()), 0);
    tamper(system, |m| {
        m.main = M68000::power_on(MAIN_CPU, crate::cpu_identity::initial_main(), shift);
    });
}

fn visible_sprite(system: &mut System<Ngcd>) {
    tamper(system, |m| {
        write(m, 0xff_0119, Size::Byte, 1);
        write(m, 0xff_0121, Size::Byte, 0xff);
        // Plane 0 is the second byte. Upload while the renderer still owns its
        // independent fetch path, then leave the request held.
        for offset in (1..128).step_by(4) {
            write(m, 0xe0_0080 + offset, Size::Byte, 0xff);
        }
        for (addr, word) in [
            (0x8001, 0x0fff),
            (0x8201, 0xf801),
            (0x8401, 20 << 7),
            (64, 1),
            (65, 0x2300),
        ] {
            write(m, 0x3c_0000, Size::Word, addr);
            write(m, 0x3c_0002, Size::Word, word);
        }
        write(m, 0x40_0462, Size::Word, 0x4f00);
        write(m, 0x40_1ffe, Size::Word, 0x8000);
    });
}

#[test]
fn raster_slot_samples_before_guest_palette_scb_and_dma_strobes() {
    // LSPC §§2.4, 4 and 5, U-0732/U-0734/U-0735, ADR-0016 tie order.
    let at = 40 * Grid::LINE + top_lspc::LINE_SAMPLE;
    for (address, value, opcode) in [
        (0x40_0462, 0x20f0, 0x33fc),
        (0x3c_0002, 40 << 7, 0x33fc),
        (0xff_0061, 0x40, 0x13fc),
    ] {
        let mut code = Vec::new();
        immediate_move(&mut code, opcode, value, address);
        code.push(0x60fe);
        let mut sys = boot(&code);
        visible_sprite(&mut sys);
        shifted_main(&mut sys, &code, address, at);
        tamper(&mut sys, |m| {
            if address == 0x3c_0002 {
                write(m, 0x3c_0000, Size::Word, 0x8401);
            } else if address == 0xff_0061 {
                for (addr, word) in [
                    (0xff_0064, 0x0040),
                    (0xff_0066, 0x0462),
                    (0xff_006c, 0x20f0),
                    (0xff_0072, 1),
                    (0xff_007e, 0xffcd),
                ] {
                    write(m, addr, Size::Word, word);
                }
            }
        });
        replay_tie(&mut sys, at, at + 3 * Grid::LINE + 1, |m, trace| {
            assert_eq!(effect_edge(trace, MAIN, address), at);
            assert_eq!(
                trace.effects.iter().filter(|e| e.addr == address).count(),
                1
            );
            let surface = m.memory.video.surface();
            assert_eq!(surface.pixel(20, 0).unwrap().word, 0x4f00);
            if address == 0x3c_0002 {
                assert_eq!(surface.pixel(20, 2).unwrap().word, 0x4f00);
                assert_eq!(surface.pixel(20, 3).unwrap().word, 0x8000);
                assert_eq!(surface.pixel(40, 3).unwrap().word, 0x4f00);
            } else {
                assert_eq!(surface.pixel(20, 1).unwrap().word, 0x20f0);
            }
        });
    }
}

#[test]
fn v_advance_is_visible_to_a_same_tick_mode_read() {
    let code = [0x3039, 0x003c, 0x0006, 0x60fe]; // MOVE.W $3C0006.l,D0
    let at = 15 * Grid::LINE + top_lspc::V_ADVANCE;
    let mut sys = boot(&code);
    shifted_main(&mut sys, &code, 0x3c_0006, at);
    replay_tie(&mut sys, at, at + 10_000, |_, trace| {
        let sample = trace.effects.iter().find(|e| e.addr == 0x3c_0006).unwrap();
        assert_eq!(sample.at, Time::ngcd(at));
        assert_eq!(sample.sampled >> 7, 0xf8);
    });
}

#[test]
fn vblank_ties_mask_enable_and_software_acknowledge() {
    let at = Grid::LINE + 58 * Grid::MASTER;
    for (address, data, level) in [(0xff_0004, 0x30, 1), (0x3c_000c, 4, 0)] {
        let mut code = Vec::new();
        immediate_move(&mut code, 0x33fc, data, address);
        code.push(0x60fe);
        let mut sys = boot(&code);
        shifted_main(&mut sys, &code, address, at);
        if level == 0 {
            tamper(&mut sys, |m| m.controls.irq.set_vblank_mask(0x30));
        }
        replay_tie(&mut sys, at, at + 10_000, |m, trace| {
            assert_eq!(effect_edge(trace, MAIN, address), at);
            assert_eq!(m.controls.irq.level(), level);
            assert_eq!(m.controls.ipl.sample(&Grid, &IPL, at).level, 0);
            assert_eq!(m.controls.ipl.sample(&Grid, &IPL, at + 1).level, level);
            if level == 0 {
                m.controls.irq.set_vblank_mask(0x30);
                assert_eq!(m.controls.irq.level(), 0);
            }
        });
    }
}

#[test]
fn palette_byte_writes_fill_both_halves_of_the_word() {
    const FILL: [u32; 4] = [0x1234, 0x5678, 0x9abc, 0xdef0];
    let mut fixture = boot(&[0x60fe]);
    tamper(&mut fixture, |m| {
        let words = |m: &mut NgcdMachine| {
            [0x40_0000, 0x40_0002, 0x40_0004, 0x40_0006].map(|addr| read(m, addr, Size::Word))
        };
        // Bytes 2 to 5 cover both parities of the address and of the word index.
        // $422000 is a mirror of $400000.
        for base in [0x40_0000, 0x42_2000] {
            for (offset, expected) in [
                (2, [0x1234, 0xabab, 0x9abc, 0xdef0]),
                (3, [0x1234, 0xabab, 0x9abc, 0xdef0]),
                (4, [0x1234, 0x5678, 0xabab, 0xdef0]),
                (5, [0x1234, 0x5678, 0xabab, 0xdef0]),
            ] {
                for (addr, word) in (0x40_0000..).step_by(2).zip(FILL) {
                    write(m, addr, Size::Word, word);
                }
                write(m, base + offset, Size::Byte, 0xab);
                assert_eq!(words(m), expected, "byte write at {:#x}", base + offset);
                assert_eq!(read(m, 0x40_0000 + (offset & !1), Size::Byte), 0xab);
                assert_eq!(read(m, 0x40_0000 + (offset | 1), Size::Byte), 0xab);
            }
        }
        assert_eq!(read(m, 0x40_0000, Size::Byte), 0x12);
        assert_eq!(read(m, 0x40_0001, Size::Byte), 0x34);

        // The second bank replicates too and leaves the first one alone.
        let first = words(m);
        write(m, 0x3a_000f, Size::Byte, 0);
        write(m, 0x40_0000, Size::Word, 0x1234);
        write(m, 0x40_0002, Size::Word, 0x5678);
        write(m, 0x40_0001, Size::Byte, 0xcd);
        assert_eq!(read(m, 0x40_0000, Size::Word), 0xcdcd);
        assert_eq!(read(m, 0x40_0002, Size::Word), 0x5678);
        write(m, 0x3a_001f, Size::Byte, 0);
        assert_eq!(words(m), first);
    });
}

#[test]
fn palette_byte_writes_need_no_hypothesis() {
    // MOVE.B #$23,$400001.l; BRA.S *
    let code = [0x13fc, 0x23, 0x0040, 0x0001, 0x60fe];
    for strict in [true, false] {
        let mut sys = boot_with_policy(&code, strict);
        assert!(
            !sys.ngcd_configured_hacks()
                .used(top_bus::HackId::NgcdPaletteByteLane)
        );
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 100_000, &mut slot);
        assert_eq!(
            trace
                .obs
                .effects
                .iter()
                .filter(|effect| effect.addr == 0x40_0001)
                .count(),
            1
        );
        assert!(
            !trace
                .obs
                .events
                .iter()
                .any(|(_, event)| matches!(event, Event::HardwareHypothesis { .. }))
        );
        assert_eq!(sys.ngcd_fired_hacks(), crate::VideoHacks::STRICT);
        assert_eq!(
            tamper(&mut sys, |m| read(m, 0x40_0000, Size::Word)),
            0x2323,
            "strict {strict}"
        );
    }
}

/// States of behaviour epoch 11 can carry fired bit 1 of the retired HACK-0025.
/// They still load, and the ID is not reported.
#[test]
fn a_saved_retired_palette_bit_restores_without_a_report() {
    for (fired, vram) in [(2, false), (3, true)] {
        let mut source = boot(&[0x60fe]);
        tamper(&mut source, |m| m.controls.video_hacks_fired = fired);
        let mut scratch = source.state_scratch();
        let mut file = vec![0; source.ngcd_file_requirements(&mut scratch).unwrap().0];
        let len = source.save_ngcd_file(&mut file, &mut scratch).unwrap();
        file.truncate(len);
        // Rewrite the epoch of the envelope and of the leading identity chunk.
        let epoch = (BEHAVIOUR_EPOCH - 1).to_be_bytes();
        file[6..10].copy_from_slice(&epoch);
        assert_eq!(&file[22..26], b"IDEN");
        let end = 45 + u32::from_be_bytes(file[41..45].try_into().unwrap()) as usize;
        file[45..49].copy_from_slice(&epoch);
        let checksum = top_state::xxh64(0, &file[22..end]);
        file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());

        let mut restored = boot(&[0x60fe]);
        let report = restored
            .load_ngcd_file(
                &file,
                &mut scratch,
                &mut top_state::file::Directory::new(32),
            )
            .unwrap();
        assert_eq!(
            report.compatibility,
            top_state::file::Compatibility::Migrated
        );
        assert_eq!(restored.machine().controls.video_hacks_fired, fired);
        assert_eq!(
            restored.ngcd_fired_hacks(),
            crate::VideoHacks::STRICT.with(VRAM_HYPOTHESIS, vram)
        );
    }
}

#[test]
fn vram_byte_ports_and_early_access_stop() {
    let mut fixture = boot(&[0x60fe]);
    tamper(&mut fixture, |m| {
        // VRAM byte ports replicate even writes, discard odd writes, and read FF.
        write(m, 0x3c_0000, Size::Byte, 0x12);
        write(m, 0x3c_0002, Size::Byte, 0x53);
        write(m, 0x3c_0003, Size::Byte, 0xae);
        assert_eq!(read(m, 0x3c_0008, Size::Word), 0x5353);
        assert_eq!(read(m, 0x3c_0002, Size::Byte), 0xff);
        assert_eq!(read(m, 0x3c_0010, Size::Word), 0xffff);
    });

    // MOVE.W D0,(A0); MOVE.W (A0),D1 has a short address-to-read interval.
    let code = [0x207c, 0x003c, 0, 0x3080, 0x3210, 0x60fe];
    let id = VRAM_HYPOTHESIS;
    let mut strict = boot_with_policy(&code, true);
    let mut slot = strict.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let outcome = strict.run_until(&mut trace, Time::ngcd(100_000), &mut slot);
    let RunOutcome::DeviceStopped { cut, errors, .. } = outcome else {
        panic!("expected {id:?}: {outcome:?}");
    };
    assert_eq!(
        errors,
        [(
            HYPOTHESIS_SOURCE,
            crate::RenderError::DisabledHacks(crate::VideoHacks::STRICT.with(id, true),)
        )]
    );
    assert!(
        trace
            .obs
            .effects
            .iter()
            .all(|effect| effect.at.edge < cut.edge)
    );
    assert!(!strict.ngcd_fired_hacks().used(id));

    let mut normal = boot(&code);
    let mut slot = normal.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut normal, &mut trace, 100_000, &mut slot);
    assert!(normal.ngcd_fired_hacks().used(id));
    assert_eq!(
        trace
            .obs
            .effects
            .iter()
            .filter(|effect| effect.addr == 0x3c_0000 && effect.at == cut)
            .count(),
        1
    );
    assert_eq!(trace.obs.events.iter().filter(|(_, event)| {
        matches!(event, Event::HardwareHypothesis { id: fired, at } if *fired == id && *at == cut.edge)
    }).count(), 1);
}

#[test]
fn timer_low_write_on_expiry_replaces_the_repeat_count_after_irq() {
    let code = [0x33fc, 7, 0x003c, 0x000a, 0x60fe];
    let at = 300 * Grid::DOT;
    let mut sys = boot(&code);
    shifted_main(&mut sys, &code, 0x3c_000a, at);
    tamper(&mut sys, |m| {
        let video = &mut m.memory.video;
        video.port_write(6, 0xb0, at - Grid::DOT);
        video.port_write(10, 1, at - Grid::DOT);
    });
    replay_tie(&mut sys, at, at + 2, |m, trace| {
        assert_eq!(effect_edge(trace, MAIN, 0x3c_000a), at);
        assert_eq!(m.controls.irq.level(), 3);
        assert_eq!(m.controls.ipl.sample(&Grid, &IPL, at).level, 0);
        assert_eq!(m.controls.ipl.sample(&Grid, &IPL, at + 1).level, 3);
        assert_eq!(m.memory.video.timer_deadline(), at + 7 * Grid::DOT);
    });
}

#[test]
fn irq_reset_clears_all_latches_on_all_four_profiles() {
    for board in [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz] {
        let mut sys = System::ngcd_boot(
            Profile {
                board,
                region: Region::Japan,
            },
            firmware(&[0x60fe]),
            None,
            NonZeroU64::MIN,
        )
        .unwrap();

        let irq = &sys.machine().controls.irq;
        assert_eq!(irq.level(), 0);
        assert_eq!(irq.pending(), 0);
        assert_eq!(irq.status, 0);
        assert_eq!(irq.cd_mask, 0);
        assert_eq!(irq.vblank_mask(), 0);
        assert!(!irq.comm_enabled);
        assert!(irq.valid());

        tamper(&mut sys, |m| {
            let irq = &mut m.controls.irq;
            irq.vblank();
            irq.cd_mask = 0x0550;
            irq.comm_enabled = true;
            irq.decoder();
            irq.communication();
            irq.timer();
            assert_eq!(irq.level(), 3);
            assert_eq!(irq.status, 0x30);
            assert!(irq.valid());
        });

        tamper(&mut sys, |m| m.controls.reset(Grid::FIELD, board));

        tamper(&mut sys, |m| {
            let irq = &mut m.controls.irq;
            assert_eq!(irq.level(), 0);
            assert_eq!(irq.pending(), 0);
            assert_eq!(irq.status, 0);
            assert_eq!(irq.cd_mask, 0);
            assert_eq!(irq.vblank_mask(), 0);
            assert!(!irq.comm_enabled);
            assert!(irq.valid());

            irq.set_vblank_mask(0x0030);
            assert_eq!(irq.level(), 0);
            assert_eq!(irq.pending(), 0);
            assert!(irq.valid());
        });
    }
}

#[test]
fn is_blank_card_checks_exact_length_and_zero_bytes() {
    assert!(!is_blank_card(&[]));
    assert!(!is_blank_card(&[0; CARD_LEN - 1]));
    assert!(!is_blank_card(&[0; CARD_LEN + 1]));
    let mut card = [0u8; CARD_LEN];
    assert!(is_blank_card(&card));
    card[2] = 0x02;
    assert!(!is_blank_card(&card));
}

#[test]
fn prepare_universe_cdz_card_rejects_non_cdz_boards() {
    for board in [Board::Front, Board::EarlyTop, Board::LateTop] {
        let profile = Profile {
            board,
            region: Region::Japan,
        };
        assert_eq!(
            prepare_universe_cdz_card(profile, firmware(&[0x60fe])),
            Err(UniverseCardPrepError::NotCdzBoard)
        );
    }
}

#[path = "audio_tests.rs"]
mod audio_tests;
