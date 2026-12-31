// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::convert::Infallible;
use core::num::NonZeroU32;

use top_bus::{
    Apply, CycleKind, Event, Flow, InputKind, Observer, ProbeEvent, RecordPhase, Reservation,
};
use top_io::buttons;

use super::{
    CPU, Registers, ShutterEye, Sms, SmsBoard, SmsExt, SmsInput, SmsMachine, SmsPort, SmsPortInput,
    SmsStateExt, System, TableKind, Time, Z,
    bus::{Target, VDP_IRQ_RESOURCE},
    owner::KEY,
    video::{DOT_TICKS, DOTS_PER_LINE, LINES_PER_FIELD},
};
use crate::{Inspect, Play, Rewind, RunOutcome};

const SMS: SmsBoard = SmsBoard::Sms2ExportNtsc;
const GG: SmsBoard = SmsBoard::GameGear3155378Ntsc;
const LINE_TICKS: u64 = DOTS_PER_LINE as u64 * DOT_TICKS;

fn irq_edges(trace: &Trace) -> Vec<(u64, u32)> {
    trace
        .0
        .iter()
        .filter_map(|entry| match entry {
            Entry::Apply(VDP_IRQ_RESOURCE, apply) => Some((apply.at.edge, apply.written)),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Entry {
    Event(Event),
    Apply(u16, Apply),
    Probe(ProbeEvent),
    Grant(Reservation),
}

#[derive(Default)]
pub(super) struct Trace(pub(super) Vec<Entry>);

impl Observer for Trace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        assert_eq!(master, CPU);
        self.0.push(Entry::Event(*event));
    }
    fn apply(&mut self, resource: u16, event: &Apply) {
        self.0.push(Entry::Apply(resource, *event));
    }
    fn reserve(&mut self, _: u16, grant: &Reservation) {
        self.0.push(Entry::Grant(*grant));
    }
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Infallible> {
        self.0.push(Entry::Probe(*event));
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.len()
    }
    fn rewind(&mut self, to: &usize) {
        self.0.truncate(*to);
    }
}

impl Trace {
    fn cycles(&self, kind: CycleKind) -> impl Iterator<Item = &Event> {
        self.0.iter().filter_map(move |entry| match entry {
            Entry::Event(event @ Event::Cycle { kind: seen, .. }) if *seen == kind => Some(event),
            _ => None,
        })
    }

    fn accepts(&self) -> Vec<u64> {
        self.0
            .iter()
            .filter_map(|entry| match entry {
                Entry::Probe(ProbeEvent::Accept {
                    kind: InputKind::Interrupt,
                    at,
                    ..
                }) => Some(*at),
                _ => None,
            })
            .collect()
    }
}

fn boot(board: SmsBoard, program: &[u8]) -> System<Sms> {
    System::sms_direct_boot(board, program.into(), 1.try_into().unwrap()).unwrap()
}

pub(super) fn run<X: crate::Exec>(
    m: &mut System<Sms>,
    exec: &mut X,
    at: u64,
    recovery: &mut top_state::Slot<SmsMachine>,
) where
    X::Obs: Rewind,
{
    assert!(
        matches!(m.run_until(exec, Time::md(at), recovery), RunOutcome::Reached(t) if t == Time::md(at))
    );
}

pub(super) fn hash(m: &mut System<Sms>) -> top_state::StateHash {
    let (mut scratch, mut cache) = m.hash_tools();
    m.state_hash(&mut scratch, &mut cache).unwrap()
}

// Test program helpers emit ordinary Z80 instructions as bytes.
pub(super) fn read_mem(rom: &mut Vec<u8>, addr: u16, result: u8) {
    let [lo, hi] = addr.to_le_bytes();
    rom.extend([0x3a, lo, hi, 0x32, result, 0xc1]); // LD A,(nn); LD ($C1xx),A
}

pub(super) fn write_mem(rom: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    rom.extend([0x3e, value, 0x32, lo, hi]); // LD A,n; LD (nn),A
}

fn in_port(rom: &mut Vec<u8>, port: u8, result: u8) {
    rom.extend([0x3e, 0x5a, 0xdb, port, 0x32, result, 0xc1]); // LD A,$5A; IN A,(n); LD ($C1xx),A
}

fn out_port(rom: &mut Vec<u8>, port: u8, value: u8) {
    rom.extend([0x3e, value, 0xd3, port]); // LD A,n; OUT (n),A
}

#[test]
#[allow(clippy::too_many_lines)] // The two complete §3.2 power-on rows.
fn direct_boot_rows_and_exclusive_first_fetch() {
    for (board, memory, vdp_registers, cram_bytes) in [
        (
            SMS,
            0xab,
            [0x36, 0xa0, 0xff, 0xff, 0xff, 0xff, 0xfb, 0, 0, 0, 0xff],
            32,
        ),
        (GG, 0xa8, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], 64),
    ] {
        let mut m = boot(board, &[0x00]);
        assert_eq!(m.cut(), Time::md(0));
        assert_eq!(m.sms_board(), board);
        assert_eq!(m.sms_memory_control(), memory);
        assert_eq!(m.sms_wram()[0], 0xab);
        assert_eq!(m.sms_wram().len(), 8192);
        assert!(m.sms_wram()[1..].iter().all(|byte| *byte == 0xf0));
        let machine = m.machine();
        assert!(machine.bus.host.iter().all(Option::is_none));
        assert_eq!(machine.bus.transaction.phase(), RecordPhase::Idle);
        assert_eq!(machine.bus.irq.level, 0);
        assert_eq!(machine.bus.io.control, 0xff);
        assert_eq!(machine.bus.io.pause, top_bus::Received::default());
        assert_eq!(machine.bus.io.read_pad(board, false, 0), 0xff);
        assert_eq!(machine.bus.io.read_pad(board, true, 0), 0xff);

        assert_eq!(
            m.sms_cpu().regs,
            Registers {
                a: 0xff,
                f: 0xff,
                sp: 0xdff0,
                pc: 0,
                bc: 0,
                de: 0,
                hl: 0,
                ix: 0,
                iy: 0,
                wz: 0,
                af_alt: 0,
                bc_alt: 0,
                de_alt: 0,
                hl_alt: 0,
                i: 0,
                r: 0,
                iff1: false,
                iff2: false,
                im: 0,
                ei: false,
                p: false,
                q: 0,
            }
        );
        assert!(!machine.cpu.halted() && !machine.cpu.busack() && !machine.cpu.held_in_reset());
        assert_eq!(
            m.sms_cpu().sampled_inputs(),
            ([top_bus::Received::default(); 3], 0)
        );
        assert!(!core::hint::black_box(board.cpu_config().private_ram_halt));

        let video = board.video_boot();
        assert_eq!(video.registers, vdp_registers);
        assert_eq!(video.line_counter, vdp_registers[10]);
        assert_eq!(video.vram, &[0; 0x4000]);
        assert_eq!(video.cram.len(), cram_bytes);
        assert!(video.cram.iter().all(|byte| *byte == 0));
        assert_eq!(
            (
                video.address,
                video.code,
                video.read_buffer,
                video.pending_colour_byte
            ),
            (0, 0, 0, 0)
        );
        assert_eq!((video.line, video.dot), (0, 0));
        let vdp = machine.vdp.sega().unwrap();
        assert_eq!(vdp.registers(), &vdp_registers);
        assert_eq!(vdp.vram(), video.vram);
        assert_eq!(vdp.cram(), video.cram);
        assert_eq!(vdp.next_deadline(), 0);
        assert_eq!(vdp.read_h_counter(), 0);
        assert_eq!(vdp.peek_status(), if board == GG { 0x10 } else { 0x1f });
        assert!(!vdp.second_command_byte());

        let psg = board.psg_boot();
        assert_eq!(psg.tone_periods, [0; 3]);
        assert_eq!(psg.counters, [0; 4]);
        assert_eq!(psg.outputs, [false; 4]);
        assert_eq!(
            (psg.noise_control, psg.divider_phase, psg.latched_register),
            (0, 0, 0)
        );
        assert_eq!(psg.noise_shift, 0x8000);
        assert_eq!(psg.attenuations, [15; 4]);
        if board == GG {
            let io = &machine.bus.io;
            assert_eq!(
                core::array::from_fn::<_, 7, _>(|port| io.read_gg(u8::try_from(port).unwrap())),
                [0xc0, 0x7f, 0xff, 0, 0xff, 0, 0xff]
            );
            assert_eq!(io.gg.stereo, 0xff);
        }

        let mut recovery = m.slot();
        let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut m, &mut exec, 0, &mut recovery);
        assert!(exec.obs.0.is_empty());
        run(&mut m, &mut exec, 1, &mut recovery);
        assert_eq!(m.sms_cpu().regs.r, 0);
        assert_eq!(
            *m.machine().bus.transaction.req(),
            top_bus::CycleReq {
                master: CPU,
                seq: 0,
                kind: CycleKind::Fetch,
                addr: 0,
                size: top_bus::Size::Byte,
                data: 0,
                request: Time::md(0),
                fc: 0,
                refresh: Some(0),
                extra_clocks: 0,
            }
        );
        run(&mut m, &mut exec, 2 * Z, &mut recovery);
        assert!(exec.obs.cycles(CycleKind::Fetch).next().is_none());
        run(&mut m, &mut exec, 2 * Z + 1, &mut recovery);
        assert!(
            matches!(exec.obs.cycles(CycleKind::Fetch).next(), Some(Event::Cycle {
            seq: 0, addr: 0, data: 0, grant: 0, target, ..
        }) if *target == Target::Cartridge as u16)
        );
        assert_eq!(m.sms_cpu().regs.r, 0);
        run(&mut m, &mut exec, 3 * Z + 1, &mut recovery);
        assert_eq!((m.sms_cpu().regs.pc, m.sms_cpu().regs.r), (1, 1));
    }
}

#[test]
fn play_matches_exact_inside_memory_cycles_after_an_unaligned_reset() {
    let mut rom = vec![];
    write_mem(&mut rom, 0xc123, 0x55);
    rom.extend([0xdd, 0x21, 0x23, 0xc1]); // LD IX,$C123
    rom.extend([0xdd, 0xcb, 0, 0x06]); // RLC (IX+0)
    read_mem(&mut rom, 0xc123, 0);
    rom.push(0x76);

    let board = SmsBoard::Sms1ExportNtsc;
    let (mut play, mut exact) = (boot(board, &rom), boot(board, &rom));
    let (mut fast_slot, mut slow_slot) = (play.slot(), exact.slot());
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
    let reset = 5 * Z + 1;
    run(&mut play, &mut Play, reset, &mut fast_slot);
    run(&mut exact, &mut inspect, reset, &mut slow_slot);
    for system in [&mut play, &mut exact] {
        system
            .submit_input(Time::md(reset), SmsInput::WarmReset)
            .unwrap();
    }

    // Start Play from the pending reset each time, so that an earlier
    // cut cannot prevent the cycle under test from running inline.
    let mut saved = play.slot();
    play.save(&mut saved).unwrap();
    for clock in 1..=90 {
        let cut = reset + clock * Z + 1;
        play.load(&mut saved).unwrap();
        run(&mut play, &mut Play, cut, &mut fast_slot);
        run(&mut exact, &mut inspect, cut, &mut slow_slot);
        assert_eq!(hash(&mut play), hash(&mut exact), "clock {clock}");
    }
    assert_eq!(play.sms_wram()[0x100], 0xaa);
}

#[test]
fn memory_window_edges_mirrors_and_wram_gate() {
    for board in [SMS, GG] {
        let mut rom = vec![];
        for (result, addr) in [
            0x3fff, 0x4000, 0x7fff, 0x8000, 0xbfff, 0xc000, 0xe000, 0xdfff, 0xffff,
        ]
        .into_iter()
        .enumerate()
        {
            read_mem(&mut rom, addr, u8::try_from(result).unwrap());
        }
        write_mem(&mut rom, 0xc123, 0x89);
        read_mem(&mut rom, 0xe123, 9);
        write_mem(&mut rom, 0xe123, 0x45);
        read_mem(&mut rom, 0xc123, 10);
        write_mem(&mut rom, 0xfffc, 0x9b);
        read_mem(&mut rom, 0xdffc, 11);
        write_mem(&mut rom, 0xbfff, 0);
        out_port(&mut rom, 0x3e, 0xbb);
        read_mem(&mut rom, 0xc000, 12);
        out_port(&mut rom, 0x3e, 0xab);
        read_mem(&mut rom, 0xc10c, 13);
        read_mem(&mut rom, 0xc000, 14);
        rom.push(0x76);
        rom.resize(0xc000, 0);
        for (addr, value) in [
            (0x3fff, 1),
            (0x4000, 2),
            (0x7fff, 3),
            (0x8000, 4),
            (0xbfff, 5),
        ] {
            rom[addr] = value;
        }
        let mut m = boot(board, &rom);
        let mut recovery = m.slot();
        run(&mut m, &mut Play, 600 * Z, &mut recovery);
        assert_eq!(
            &m.sms_wram()[0x100..0x10f],
            &[
                1, 2, 3, 4, 5, 0xab, 0xab, 0xf0, 0xf0, 0x89, 0x45, 0x9b, 0xf0, 0xf0, 0xab
            ]
        );
        assert_eq!(m.sms_memory_control(), 0xab);

        let mut short = vec![];
        read_mem(&mut short, 0x3fff, 0);
        read_mem(&mut short, 0x4000, 1);
        read_mem(&mut short, 0xbfff, 2);
        short.push(0x76);
        short.resize(0x4000, 0);
        short[0x3fff] = 0x23;
        let mut m = boot(board, &short);
        let mut recovery = m.slot();
        run(&mut m, &mut Play, 100 * Z, &mut recovery);
        assert_eq!(&m.sms_wram()[0x100..0x103], &[0x23, 0xff, 0xff]);
    }
}

#[test]
fn sms_pad_pin_directions_fm_probe_and_low_port_aliases() {
    let mut rom = vec![];
    for (result, port) in [0xdc, 0xc0, 0xff, 0xf2].into_iter().enumerate() {
        in_port(&mut rom, port, u8::try_from(result).unwrap());
    }
    for (port, value) in [(0xf0, 0x11), (0xf1, 0x77), (0xf2, 1), (0xf2, 0)] {
        out_port(&mut rom, port, value);
    }
    in_port(&mut rom, 0xf2, 4);
    out_port(&mut rom, 0x00, 0xaf); // SMS mirror of $3E, disables controller I/O.
    in_port(&mut rom, 0xf2, 5);
    in_port(&mut rom, 0xdd, 6);
    out_port(&mut rom, 0x3e, 0xab);
    out_port(&mut rom, 0x01, 0x55); // SMS mirror of $3F, drive TH low.
    in_port(&mut rom, 0xdd, 7);
    out_port(&mut rom, 0x3f, 0xf5); // Drive TH high.
    in_port(&mut rom, 0xc1, 8);
    out_port(&mut rom, 0x3f, 0xfe); // Force A-TR high while button 2 is held.
    in_port(&mut rom, 0xdc, 9);
    rom.push(0x76);

    let mut m = boot(SMS, &rom);
    m.submit_input(Time::md(0), SmsInput::PadA(buttons::UP | buttons::C))
        .unwrap();
    m.submit_input(
        Time::md(0),
        SmsInput::PadB(buttons::DOWN | buttons::LEFT | buttons::B),
    )
    .unwrap();
    let mut recovery = m.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut m, &mut exec, 650 * Z, &mut recovery);
    assert_eq!(
        &m.sms_wram()[0x100..0x10a],
        &[0x5e, 0x5e, 0xfa, 0x5e, 0x5e, 0xff, 0xff, 0x3a, 0xfa, 0x7e]
    );
    assert!(
        matches!(exec.obs.cycles(CycleKind::IoRead).next(), Some(Event::Cycle {
        addr: 0x5adc, target, ..
    }) if *target == Target::PadEven as u16)
    );
    assert!(
        exec.obs
            .cycles(CycleKind::IoWrite)
            .any(|event| matches!(event, Event::Cycle {
        addr: 0xaf00, target, ..
    } if *target == Target::MemoryControl as u16))
    );
}

// Mirror extents and the SMS2 counter phases are provisional (§1.4, U-0401).
#[test]
fn counter_vdp_and_psg_quadrants_decode_by_parity() {
    use Target::{PinControl, Psg, VdpControl, VdpData};

    let mut rom = vec![];
    out_port(&mut rom, 0x3f, 0x55);
    out_port(&mut rom, 0x3f, 0xf5);
    in_port(&mut rom, 0x41, 0);
    rom.extend([0; 64]); // NOPs: cross the first V increment.
    in_port(&mut rom, 0x40, 1);
    in_port(&mut rom, 0x7f, 2);
    out_port(&mut rom, 0x40, 0x9f);
    out_port(&mut rom, 0x7f, 0xbf);
    out_port(&mut rom, 0x81, 0x12);
    in_port(&mut rom, 0x80, 3);
    out_port(&mut rom, 0xbf, 0x34);
    out_port(&mut rom, 0xbe, 0x56);
    out_port(&mut rom, 0x81, 0x00);
    in_port(&mut rom, 0x81, 4);
    rom.push(0x76);

    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut m, &mut exec, 600 * Z, &mut recovery);
    // The second OUT ends at 36 T = 1620 ticks, dot 54 (H = 27).
    // The zero-filled boot SAT matched nine sprites despite forced blank.
    assert_eq!(&m.sms_wram()[0x100..0x105], &[27, 1, 27, 0, 0x48]);
    let writes: Vec<_> = exec
        .obs
        .cycles(CycleKind::IoWrite)
        .filter_map(|event| match event {
            Event::Cycle { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(
        writes,
        [
            PinControl, PinControl, Psg, Psg, VdpControl, VdpControl, VdpData, VdpControl
        ]
        .map(|t| t as u16)
    );
}

#[test]
fn vdp_control_phase_toggles_and_resets_on_port_access() {
    let mut rom = vec![];
    out_port(&mut rom, 0x81, 0x12);
    out_port(&mut rom, 0xbf, 0x34);
    out_port(&mut rom, 0x81, 0x12);
    in_port(&mut rom, 0x80, 0);
    out_port(&mut rom, 0x81, 0x12);
    out_port(&mut rom, 0xbe, 0x56);
    out_port(&mut rom, 0x81, 0x12);
    in_port(&mut rom, 0xbf, 1);
    rom.push(0x76);

    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    // Each OUT sequence takes 18 T. Each IN sequence takes 31 T including the store.
    for (end, pending, access) in [
        (18, true, "first control byte"),
        (36, false, "second control byte"),
        (54, true, "control byte before data read"),
        (85, false, "data read"),
        (103, true, "control byte before data write"),
        (121, false, "data write"),
        (139, true, "control byte before status read"),
        (170, false, "status read"),
    ] {
        run(&mut m, &mut Play, end * Z + 1, &mut recovery);
        assert_eq!(
            m.machine().vdp.sega().unwrap().second_command_byte(),
            pending,
            "{access}"
        );
    }
}

// prior discussion item 1. Counter reads and even a TH rise preserve the byte pair.
#[test]
fn vdp_control_pair_survives_counter_reads_and_pin_control_write() {
    let mut rom = vec![];
    out_port(&mut rom, 0x3f, 0);
    out_port(&mut rom, 0xbf, 0x75);
    in_port(&mut rom, 0x7e, 0);
    out_port(&mut rom, 0x3f, 0x20);
    in_port(&mut rom, 0x7f, 1);
    out_port(&mut rom, 0xbf, 0x88);
    rom.push(0x76);

    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    for (end, pending) in [
        (36, true),
        (67, true),
        (85, true),
        (116, true),
        (134, false),
    ] {
        run(&mut m, &mut Play, end * Z + 1, &mut recovery);
        assert_eq!(
            m.machine().vdp.sega().unwrap().second_command_byte(),
            pending
        );
    }
    assert_eq!(m.machine().vdp.sega().unwrap().registers()[8], 0x75);
    assert_eq!(m.sms_wram()[0x100], 0);
    assert_ne!(m.sms_wram()[0x101], 0);
}

#[test]
fn sms_h_latch_captures_independent_th_rises_across_counter_jump() {
    let mut rom = vec![];
    for (result, control) in [
        0x55, // Both TH outputs fall.
        0x75, // Only A rises while driven.
        0x75, // Both stay put.
        0x55, // A falls again.
        0x5d, // Only B rises when released to its pulled-up input.
    ]
    .into_iter()
    .enumerate()
    {
        out_port(&mut rom, 0x3f, control);
        in_port(&mut rom, 0x7f, u8::try_from(result).unwrap());
    }
    rom.push(0x76);

    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    run(&mut m, &mut Play, 260 * Z, &mut recovery);
    // Demo timing: A rises at 67 T (dot 100), B at 214 T (dot 321, past the $E9 jump).
    assert_eq!(&m.sms_wram()[0x100..0x105], &[0, 0x32, 0x32, 0x32, 0xf5]);
}

#[test]
fn sms_live_v_counter_advances_at_dot_318() {
    let mut rom = vec![0; 43]; // NOPs (172 T).
    rom.extend([0x3e, 0x55, 0x06, 0x55]); // LD A,n; LD B,n (14 T).
    rom.extend([0xdb, 0x7e, 0x47, 0xdb, 0x7e, 0x76]); // IN; LD B,A; IN; HALT.

    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    run(&mut m, &mut Play, 220 * Z, &mut recovery);
    let regs = m.sms_cpu().regs;
    // The IN strobes are at 197 and 212 T, dots 295 and 318 of the first line.
    assert_eq!((regs.bc.to_be_bytes()[0], regs.a), (0, 1));
}

#[test]
fn gg_start_is_polled_and_ext_latches_use_exact_decode() {
    let mut rom = vec![];
    for i in 0..3 {
        in_port(&mut rom, 0x00, i);
    }
    out_port(&mut rom, 0x00, 0x00);
    out_port(&mut rom, 0x3f, 0x00);
    out_port(&mut rom, 0x3f, 0xff); // Would release both TH pins on SMS2.
    out_port(&mut rom, 0x3e, 0xac); // Set bit 2 before probing the held pad button.
    out_port(&mut rom, 0x08, 0x00);
    in_port(&mut rom, 0x01, 3);
    out_port(&mut rom, 0x01, 0x20);
    out_port(&mut rom, 0x02, 0x00);
    for (i, port) in [0x01, 0xdc, 0xc0, 0xdd, 0xc1, 0xde, 0x7f]
        .into_iter()
        .enumerate()
    {
        in_port(&mut rom, port, 4 + u8::try_from(i).unwrap());
    }
    out_port(&mut rom, 0x03, 0x69);
    out_port(&mut rom, 0x04, 0x42);
    out_port(&mut rom, 0x05, 0xff);
    out_port(&mut rom, 0x06, 0x00);
    out_port(&mut rom, 0xf2, 1);
    for (i, port) in [3, 4, 5, 6, 0xf2].into_iter().enumerate() {
        in_port(&mut rom, port, 11 + u8::try_from(i).unwrap());
    }
    in_port(&mut rom, 0x01, 0x10); // Idle TX overrides the output programmed low.
    in_port(&mut rom, 0xdd, 0x11); // The same idle serial pins appear on the pad mirror.
    out_port(&mut rom, 0x05, 0x00);
    in_port(&mut rom, 0x01, 0x12);
    rom.push(0x76);

    let mut m = boot(GG, &rom);
    m.submit_input(Time::md(31 * Z), SmsInput::Start(true))
        .unwrap();
    m.submit_input(Time::md(62 * Z), SmsInput::Start(false))
        .unwrap();
    m.submit_input(Time::md(0), SmsInput::PadA(buttons::UP))
        .unwrap();
    assert_eq!(
        m.submit_input(Time::md(0), SmsInput::Pause(true)),
        Err(crate::SubmitError::Invalid)
    );
    let mut recovery = m.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut m, &mut exec, 900 * Z, &mut recovery);
    assert_eq!(
        &m.sms_wram()[0x100..0x110],
        &[
            0xc0, 0x40, 0xc0, 0x7f, 0x20, 0x3e, 0x3e, 0x78, 0x78, 0xff, 0, 0x69, 0xff, 0xf8, 0xff,
            0xff
        ]
    );
    assert_eq!(&m.sms_wram()[0x110..0x113], &[0x30, 0x7c, 0x20]);
    assert_eq!(m.machine().bus.io.gg.stereo, 0);
    assert_eq!(m.sms_memory_control(), 0xac);
    assert!(exec.obs.accepts().is_empty());
    assert_eq!(m.sms_cpu().sampled_inputs().1, 0);
}

// U-0409: port echo and VRAM traffic are independent of the saved GG latch.
#[test]
fn gg_cram_even_and_odd_ports_commit_across_slot_and_positional_restore() {
    use top_state::{Form, decode, encode, size_bound};

    let mut rom = vec![];
    for (port, byte) in [
        (0xbf, 0x08),
        (0xbf, 0xc0),
        (0xbe, 0x12),
        (0xbe, 0x03),
        (0xbf, 0x02),
        (0xbf, 0xc0),
        (0xbe, 0xa3),
        (0xbf, 0x10),
        (0xbf, 0x40),
        (0xbe, 0x56),
        (0xbf, 0x49),
        (0xbf, 0xc0),
        (0xbe, 0xf7),
    ] {
        out_port(&mut rom, port, byte);
    }
    in_port(&mut rom, 0xbe, 0);
    rom.push(0x76);

    let mut m = boot(GG, &rom);
    assert_eq!(
        m.sms_lcd_aperture(),
        Some(super::video::VideoAperture {
            x: 48,
            y: 24,
            width: 160,
            height: 144
        })
    );
    let mut recovery = m.slot();
    // Seven 18-T writes issued the even byte. Give it one full blanked slot.
    run(&mut m, &mut Play, 7 * 18 * Z + 100, &mut recovery);
    assert_eq!(&m.machine().vdp.sega().unwrap().cram()[2..4], &[0, 0]);
    assert_eq!(
        &m.machine().vdp.sega().unwrap().cram()[8..10],
        &[0x12, 0x03]
    );
    let mut slot = m.slot();
    m.save(&mut slot).unwrap();
    let mut bytes = vec![0; size_bound(m.state())];
    encode(
        m.state(),
        Form::Positional,
        &mut bytes,
        &mut m.state_scratch(),
    )
    .unwrap();

    let end = 300 * Z;
    let verify = |m: &mut System<Sms>| {
        let mut recovery = m.slot();
        run(m, &mut Play, end, &mut recovery);
        let vdp = m.machine().vdp.sega().unwrap();
        assert_eq!(&vdp.cram()[2..4], &[0, 0]);
        assert_eq!(&vdp.cram()[8..10], &[0xa3, 0x07]);
        assert_eq!(vdp.vram()[0x10], 0x56);
        assert_eq!(m.sms_wram()[0x100], 0xf7);
        hash(m)
    };
    let expected = verify(&mut m);
    m.load(&mut slot).unwrap();
    assert_eq!(verify(&mut m), expected);

    let mut fresh =
        System::sms_direct_boot(GG, rom.into_boxed_slice(), 2.try_into().unwrap()).unwrap();
    let mut scratch = fresh.state_scratch();
    fresh
        .access(&KEY)
        .replace_state(|machine| decode(machine, Form::Positional, &bytes, &mut scratch))
        .unwrap();
    assert_eq!(verify(&mut fresh), expected);
}

#[test]
fn pause_same_sample_and_one_tick_later_hold_release_and_rearm() {
    let mut rom = vec![0x00, 0x76]; // NOP; HALT
    rom.resize(0x66, 0);
    rom.extend([
        0xf5, 0x3a, 0x00, 0xc1, 0x3c, 0x32, 0x00, 0xc1, 0xf1, 0xed, 0x45,
    ]); // PUSH AF; INC ($C100) via A; POP AF; RETN
    let sample = 3 * Z;
    for (press, first_accept) in [(sample, sample), (sample + 1, 7 * Z)] {
        let make = || {
            let mut m = boot(SMS, &rom);
            for (at, pressed) in [
                (press, true),
                (press, true),
                (press, false),
                (5000, true),
                (5100, true),
                (11_000, false),
            ] {
                m.submit_input(Time::md(at), SmsInput::Pause(pressed))
                    .unwrap();
            }
            m
        };
        let mut whole = make();
        let mut split = make();
        let mut play = make();
        let mut play_slot = play.slot();
        let (mut whole_slot, mut split_slot) = (whole.slot(), split.slot());
        let mut expected = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
        actual.steps = NonZeroU32::MIN;
        run(&mut whole, &mut expected, 15_000, &mut whole_slot);
        run(&mut play, &mut Play, 15_000, &mut play_slot);
        assert_eq!(hash(&mut play), hash(&mut whole));
        for at in [
            sample - 1,
            sample,
            sample + 1,
            sample + 2,
            4999,
            5000,
            5001,
            15_000,
        ] {
            run(&mut split, &mut actual, at, &mut split_slot);
            if at == sample {
                assert_eq!(split.machine().bus.io.pause.edge_id, 0);
            }
            if at == sample + 1 {
                let expected_id = u64::from(press == sample);
                assert_eq!(split.machine().bus.io.pause.edge_id, expected_id);
                assert_eq!(split.sms_cpu().sampled_inputs().0[2].edge_id, expected_id);
            }
        }
        assert_eq!(actual.obs.0, expected.obs.0);
        let accepted = actual.obs.accepts();
        assert_eq!(accepted.len(), 2);
        assert_eq!(accepted[0], first_accept);
        assert!((5000..5000 + 4 * Z).contains(&accepted[1]));
        assert_eq!(split.sms_cpu().sampled_inputs().1, 2);
        assert_eq!(split.sms_wram()[0x100], 0xf2);
        assert_eq!(split.sms_cpu().regs.sp, 0xdff0);
        assert_eq!(hash(&mut split), hash(&mut whole));
        assert!(
            actual
                .obs
                .cycles(CycleKind::Fetch)
                .any(|event| matches!(event, Event::Cycle {
            addr: 2, target, ..
        } if *target == Target::Cartridge as u16))
        );
    }
}

pub(super) fn write_vdp_register(rom: &mut Vec<u8>, register: u8, value: u8) {
    out_port(rom, 0xbf, value);
    out_port(rom, 0xbf, 0x80 | register);
}

fn wait_tstates(rom: &mut Vec<u8>, mut clocks: usize) {
    while clocks % 4 != 0 {
        rom.extend([0x06, 0]); // LD B,0 (7 T).
        clocks -= 7;
    }
    rom.resize(rom.len() + clocks / 4, 0); // NOP (4 T).
}

fn irq_program_prefix() -> Vec<u8> {
    let mut rom = vec![0xc3, 0x00, 0x01]; // JP $0100 (10 T).
    rom.resize(0x38, 0);
    rom.extend([0xdb, 0xbf, 0x32, 0x00, 0xc1, 0x76]); // Read status; save at $C100; HALT.
    rom.resize(0x100, 0);
    rom
}

// The provisional 240-line V wrap falls on a Z80 sample edge. A new
// assertion there first reaches the next eligible instruction sample.
#[test]
fn irq_sample_is_strict_and_acknowledge_leaves_status_pending() {
    let mut rom = irq_program_prefix();
    write_vdp_register(&mut rom, 0, 0x06);
    write_vdp_register(&mut rom, 1, 0xa8);
    rom.extend([0xed, 0x56, 0xfb, 0x00]); // IM 1; EI; NOP (16 T).
    let wrap_tstates = 261 * 228 + 212;
    wait_tstates(&mut rom, wrap_tstates + 1 - 10 - 72 - 16);
    rom.extend([0, 0, 0x76]); // NOP; NOP; HALT.
    let assert_at = u64::try_from(wrap_tstates).unwrap() * Z;

    let mut m = boot(SMS, &rom);
    let mut slot = m.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut m, &mut trace, assert_at, &mut slot);
    assert_eq!(m.machine().vdp.sega().unwrap().peek_status(), 0x1f);
    assert!(irq_edges(&trace.obs).is_empty());

    run(&mut m, &mut trace, assert_at + 1, &mut slot);
    assert_eq!(irq_edges(&trace.obs), [(assert_at, 1)]);
    assert!(trace.obs.accepts().is_empty());
    let accepted = assert_at + 4 * Z; // Last T of the next NOP.
    run(&mut m, &mut trace, accepted + 10 * Z, &mut slot);
    assert_eq!(trace.obs.accepts(), [accepted]);
    let acks: Vec<_> = trace.obs.cycles(CycleKind::Iack).collect();
    assert!(matches!(
        acks.as_slice(),
        [Event::Cycle {
            data: 0xff,
            status: top_bus::CycleStatus::OpenBus,
            ..
        }]
    ));
    assert_eq!(m.machine().vdp.sega().unwrap().peek_status(), 0x9f);
    assert_eq!(m.machine().bus.irq.level, 1);

    run(&mut m, &mut trace, accepted + 50 * Z, &mut slot);
    assert_eq!(m.sms_wram()[0x100], 0x9f);
    assert_eq!(m.machine().vdp.sega().unwrap().peek_status(), 0x1f);
    assert_eq!(m.machine().bus.irq.level, 0);
}

// The pre-GG VDP used SMS v5 / SVDP v2 and behaviour epoch 5.
#[test]
fn sms_positional_refuses_pre_gg_behaviour_epoch_atomically() {
    let rom = [0x76];
    let mut source = boot(SMS, &rom);
    let mut recovery = source.slot();
    run(&mut source, &mut Play, 1000, &mut recovery);
    let mut state = vec![0; source.sms_positional_len()];
    let mut scratch = source.state_scratch();
    source.sms_encode(&mut state, &mut scratch).unwrap();

    let mut target = boot(SMS, &rom);
    let before = hash(&mut target);
    // Keep the current schema to isolate the epoch check. Positional puts
    // the epoch after the four-byte magic, two-byte wire version and length.
    state[10..14].copy_from_slice(&5_u32.to_be_bytes());
    assert_eq!(
        target.sms_decode(&state, &mut scratch),
        Err(top_state::StateError::Layout)
    );
    assert_eq!(hash(&mut target), before);
}

fn raster_irq_program(board: SmsBoard, line_irq: bool) -> Vec<u8> {
    let mut rom = irq_program_prefix();
    out_port(&mut rom, 0xbf, 0x00);
    out_port(&mut rom, 0xbf, 0x7f);
    out_port(&mut rom, 0xbe, 0xd0); // Terminate the SAT before evaluation starts.
    if board.is_gg() {
        write_vdp_register(&mut rom, 5, 0x7e); // Point the GG SAT at the terminator.
        write_vdp_register(&mut rom, 10, 0xbd); // Reloaded at line 1, underflows at line 191.
        wait_tstates(&mut rom, 2 * 228 - 10 - 54 - 72);
        rom.extend([0xdb, 0xbf]); // Clear the line-1 request before enabling IRQs.
        write_vdp_register(&mut rom, 0, 0x16);
        write_vdp_register(&mut rom, 1, 0xa0);
    } else if line_irq {
        write_vdp_register(&mut rom, 1, 0x80); // Frame pending stays hidden from INT.
        write_vdp_register(&mut rom, 10, 0); // Reloads during blanking.
        // Clear any pending frame in blanking before enabling Z80 interrupts.
        wait_tstates(&mut rom, 193 * 228 - 10 - 72 - 54);
        rom.extend([0xdb, 0xbf]);
    } else {
        write_vdp_register(&mut rom, 0, 0x26); // Line IRQ disabled.
    }
    rom.extend([0xed, 0x56, 0xfb, 0x76]); // IM 1; EI; HALT.
    rom
}

// Exercise cuts around assertion and acknowledgment for separate SMS IRQ
// edges and the coincident GG frame and line edge.
#[test]
fn sms_raster_line_and_frame_irq_edges_replay_at_exclusive_cuts() {
    for (board, line_irq, assert_at, status, status_at_assertion) in [
        (SMS, false, 192 * LINE_TICKS + 316 * DOT_TICKS, 0x9f, 0x1f),
        (GG, true, 191 * LINE_TICKS + 318 * DOT_TICKS, 0x90, 0x90),
        (
            SMS,
            true,
            u64::from(LINES_PER_FIELD) * LINE_TICKS + 317 * DOT_TICKS,
            0x1f,
            0x1f,
        ),
    ] {
        let rom = raster_irq_program(board, line_irq);
        let end = assert_at + 60 * Z;
        let mut whole = boot(board, &rom);
        let mut recovery = whole.slot();
        let mut expected = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut whole, &mut expected, end, &mut recovery);
        assert_eq!(whole.sms_wram()[0x100], status);
        let edges = irq_edges(&expected.obs);
        let [(raised, 1), (cleared, 0)] = edges.as_slice() else {
            panic!("expected an assertion and acknowledgment, got {edges:?}");
        };
        assert_eq!(*raised, assert_at);
        let cleared = *cleared;
        assert!(expected.obs.cycles(CycleKind::IoRead).any(|event| matches!(
            event, Event::Cycle { addr, effect, .. } if addr & 0xff == 0xbf && *effect == cleared
        )));

        let mut split = boot(board, &rom);
        let mut recovery = split.slot();
        let mut play = boot(board, &rom);
        let mut play_slot = play.slot();
        let mut saved_assertion = split.slot();
        let mut saved_clear = split.slot();
        let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut assertion_mark = 0;
        let rise = [assert_at - 1, assert_at, assert_at + 1];
        for at in rise.into_iter().chain([cleared - 1, cleared]) {
            run(&mut split, &mut actual, at, &mut recovery);
            run(&mut play, &mut Play, at, &mut play_slot);
            assert_eq!(hash(&mut play), hash(&mut split), "{board:?} at {at}");
            assert_eq!(split.machine().bus.irq.level, u8::from(at > assert_at));
            if at == assert_at + 1 {
                assert_eq!(
                    split.machine().vdp.sega().unwrap().peek_status(),
                    status_at_assertion
                );
                split.save(&mut saved_assertion).unwrap();
                assertion_mark = actual.obs.mark();
                if board.is_gg() {
                    split.access(&KEY).drive(|machine| {
                        let vdp = machine.vdp.sega_mut();
                        // With frame IRQ disabled at the cut, the line request still drives INT.
                        vdp.write_control(0x80);
                        vdp.write_control(0x81);
                        assert!(vdp.irq_asserted());
                    });
                    split.load(&mut saved_assertion).unwrap();
                }
            }
        }
        split.save(&mut saved_clear).unwrap();
        let clear_mark = actual.obs.mark();
        run(&mut split, &mut actual, cleared + 1, &mut recovery);
        run(&mut play, &mut Play, cleared + 1, &mut play_slot);
        assert_eq!(hash(&mut play), hash(&mut split));
        assert_eq!(split.machine().bus.irq.level, 0);
        run(&mut split, &mut actual, end, &mut recovery);
        assert_eq!(actual.obs.0, expected.obs.0);
        assert_eq!(hash(&mut split), hash(&mut whole));

        for (saved, mark) in [
            (&mut saved_clear, clear_mark),
            (&mut saved_assertion, assertion_mark),
        ] {
            split.load(saved).unwrap();
            actual.obs.rewind(&mark);
            assert_eq!(split.machine().bus.irq.level, 1);
            run(&mut split, &mut actual, end, &mut recovery);
            assert_eq!(actual.obs.0, expected.obs.0);
            assert_eq!(hash(&mut split), hash(&mut whole));
        }
    }
}

// U-0402 makes the 240-line fallback's V-wrap and D7 coincide with a Z80
// strobe. The status sample must see the flag and settle /INT just once.
#[test]
fn coincident_status_read_samples_then_clears_and_restores_in_flight() {
    let mut rom = vec![];
    write_vdp_register(&mut rom, 0, 0x06);
    write_vdp_register(&mut rom, 1, 0xa8);
    let wrap_tstates = 261 * 228 + 212;
    wait_tstates(&mut rom, wrap_tstates - 72 - 11);
    rom.extend([0xdb, 0xbf, 0x32, 0x00, 0xc1, 0x76]);
    let effect = u64::try_from(wrap_tstates).unwrap() * Z;

    let mut whole = boot(SMS, &rom);
    let mut whole_slot = whole.slot();
    let mut expected = Inspect::trace(Trace::default(), TableKind::Fast);
    let end = effect + 20 * Z;
    run(&mut whole, &mut expected, end, &mut whole_slot);
    assert_eq!(whole.sms_wram()[0x100], 0x9f);

    let mut play = boot(SMS, &rom);
    let mut play_slot = play.slot();
    run(&mut play, &mut Play, end, &mut play_slot);
    assert_eq!(hash(&mut play), hash(&mut whole));

    let mut split = boot(SMS, &rom);
    let mut slot = split.slot();
    let mut save = split.slot();
    let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
    let grant = effect - 4 * Z;
    for at in [grant - 1, grant, grant + 1, effect - 1, effect] {
        run(&mut split, &mut actual, at, &mut slot);
        if at == grant {
            // The port grant ties the preceding operand read's effect.
            let record = &split.machine().bus.transaction;
            assert_eq!(record.req().kind, CycleKind::Read);
            assert_eq!(record.pending_effect(), Some(grant));
            assert!(!actual.obs.0.iter().any(|entry| matches!(entry,
                Entry::Grant(r) if r.grant == Time::md(grant))));
        }
        if at == grant + 1 {
            let record = &split.machine().bus.transaction;
            assert_eq!(record.req().kind, CycleKind::IoRead);
            assert_eq!(record.phase(), RecordPhase::Granted);
            assert_eq!(record.timing().grant, grant);
        }
    }
    split.save(&mut save).unwrap();
    let trace_cut = actual.obs.mark();
    assert_eq!(split.machine().vdp.sega().unwrap().peek_status(), 0x1f);
    assert!(actual.obs.cycles(CycleKind::IoRead).next().is_none());

    run(&mut split, &mut actual, effect + 1, &mut slot);
    assert_eq!(split.machine().vdp.sega().unwrap().peek_status(), 0x1f);
    assert_eq!(split.machine().bus.irq.level, 0);
    assert_eq!(split.machine().bus.irq.edge_id, 0); // No transient asserted INT.
    let apply_at_effect: Vec<_> = actual
        .obs
        .0
        .iter()
        .filter_map(|entry| match entry {
            Entry::Apply(_, apply) if apply.at.edge == effect => Some(apply.source),
            _ => None,
        })
        .collect();
    assert!(matches!(
        apply_at_effect.as_slice(),
        [top_bus::SourceId::Device(_), top_bus::SourceId::Master(CPU)]
    ));
    assert_eq!(actual.obs.cycles(CycleKind::IoRead).count(), 1);
    run(&mut split, &mut actual, end, &mut slot);
    assert_eq!(actual.obs.0, expected.obs.0);
    assert_eq!(hash(&mut split), hash(&mut whole));

    split.load(&mut save).unwrap();
    actual.obs.rewind(&trace_cut);
    run(&mut split, &mut actual, end, &mut slot);
    assert_eq!(actual.obs.0, expected.obs.0);
    assert_eq!(hash(&mut split), hash(&mut whole));
}

#[test]
fn vdp_buffered_reads_resume_across_command_and_transfer_cuts() {
    use top_state::{Form, decode, encode, size_bound};

    let mut rom = vec![];
    out_port(&mut rom, 0xbf, 3);
    out_port(&mut rom, 0xbf, 0xc0);
    out_port(&mut rom, 0xbe, 0xe7);
    wait_tstates(&mut rom, 16);
    let prefix = 70 * Z;

    out_port(&mut rom, 0xbf, 0xff);
    out_port(&mut rom, 0xbf, 0x7f); // Code 01 at $3FFF.
    out_port(&mut rom, 0xbe, 0x46);
    wait_tstates(&mut rom, 16);
    out_port(&mut rom, 0xbe, 0x52); // Wrapped to $0000.
    wait_tstates(&mut rom, 16);
    out_port(&mut rom, 0xbf, 0xff);
    out_port(&mut rom, 0xbf, 0x7f); // Code 01 leaves the echo in the buffer.
    in_port(&mut rom, 0xbe, 0);
    out_port(&mut rom, 0xbf, 0xff);
    out_port(&mut rom, 0xbf, 0x3f); // Code 00 prefetches $3FFF.
    wait_tstates(&mut rom, 16);
    in_port(&mut rom, 0xbe, 1);
    in_port(&mut rom, 0xbe, 2);
    rom.push(0x76);
    let end = prefix + 300 * Z;

    let mut whole = boot(SMS, &rom);
    let mut slot = whole.slot();
    run(&mut whole, &mut Play, end, &mut slot);
    assert_eq!(&whole.sms_wram()[0x100..0x103], &[0x52, 0x46, 0x52]);
    let end_hash = hash(&mut whole);

    // Display stays disabled: the write strobes at dot 186 and the code-00
    // command at line 1 dot 73.5. Both commit at the next odd dot.
    let service = 187 * DOT_TICKS;
    let prefetch = LINE_TICKS + 75 * DOT_TICKS;
    for cut in [
        prefix + 18 * Z + 1,
        prefix + 54 * Z + 1,
        service - 1,
        service,
        service + 1,
        prefetch - 1,
        prefetch,
        prefetch + 1,
    ] {
        let mut split = boot(SMS, &rom);
        let mut recovery = split.slot();
        let mut slot = split.slot();
        run(&mut split, &mut Play, cut, &mut recovery);
        let vdp = split.machine().vdp.sega().unwrap();
        assert_eq!(vdp.second_command_byte(), cut == prefix + 18 * Z + 1);
        let expected_vram = if cut > service { 0x46 } else { 0 };
        assert_eq!(vdp.vram()[0x3fff], expected_vram);
        assert_eq!(vdp.cram()[3], 0x27);
        split.save(&mut slot).unwrap();

        let mut bytes = vec![0; size_bound(split.state())];
        encode(
            split.state(),
            Form::Positional,
            &mut bytes,
            &mut split.state_scratch(),
        )
        .unwrap();
        let mut fresh =
            System::sms_direct_boot(SMS, rom.as_slice().into(), 2.try_into().unwrap()).unwrap();
        let mut scratch = fresh.state_scratch();
        fresh
            .access(&KEY)
            .replace_state(|machine| decode(machine, Form::Positional, &bytes, &mut scratch))
            .unwrap();
        let mut fresh_slot = fresh.slot();
        run(&mut fresh, &mut Play, end, &mut fresh_slot);
        assert_eq!(hash(&mut fresh), end_hash);

        run(&mut split, &mut Play, end, &mut recovery);
        assert_eq!(hash(&mut split), end_hash);
        split.load(&mut slot).unwrap();
        assert_eq!(
            split.machine().vdp.sega().unwrap().vram()[0x3fff],
            expected_vram
        );
        run(&mut split, &mut Play, end, &mut recovery);
        assert_eq!(hash(&mut split), end_hash);
    }
}

#[test]
fn firmware_hands_off_to_cartridge_on_the_next_fetch_and_keys_states() {
    // LD A,$AB; OUT ($3E),A. The next opcode must come from the cart.
    let bios = [0x3e, 0xab, 0xd3, 0x3e, 0x76];
    let mut cart = [0x76, 0, 0, 0].to_vec();
    write_mem(&mut cart, 0xc123, 0x5a);
    cart.push(0x76);
    let load = |board, firmware: &[u8]| {
        let firmware = super::SmsBios::new(board, firmware.into()).unwrap();
        System::sms_boot_with_firmware(
            board,
            cart.clone().into(),
            None,
            None,
            Some(firmware),
            1.try_into().unwrap(),
        )
        .unwrap()
    };
    for board in [SMS, SmsBoard::Sms1ExportNtsc, SmsBoard::SmsJapanNtsc, GG] {
        let mut m = load(board, &bios);
        assert_eq!(m.sms_wram()[0], 0);
        let mut slot = m.slot();
        run(&mut m, &mut Play, 100 * Z, &mut slot);
        assert_eq!(m.sms_wram()[0x123], 0x5a);
        assert_eq!(m.sms_memory_control(), 0xab);

        let mut tools = m.sms_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = m.sms_save_file(&mut file, &mut tools).unwrap();
        let mut positional = vec![0; m.sms_positional_len()];
        m.sms_encode(&mut positional, &mut m.state_scratch())
            .unwrap();
        let mut same = load(board, &bios);
        same.sms_load_file(&file[..length], &mut tools).unwrap();
        assert_eq!(hash(&mut same), hash(&mut m));

        let mut changed = bios;
        changed[4] = 0;
        let other_profile = if board == SMS { GG } else { SMS };
        for mut different in [
            load(board, &changed),
            load(other_profile, &bios),
            boot(board, &cart),
        ] {
            let before = hash(&mut different);
            let mut tools = different.sms_file_tools().unwrap();
            assert!(
                different
                    .sms_load_file(&file[..length], &mut tools)
                    .is_err()
            );
            assert!(
                different
                    .sms_decode(&positional, &mut different.state_scratch())
                    .is_err()
            );
            assert_eq!(hash(&mut different), before);
        }
    }
}

#[test]
fn sms_profiles_decode_ports_and_only_export_sms1_polls_reset() {
    for board in SmsBoard::SMS_PROFILES {
        let mut program = Vec::new();
        // $01 is an export pin control mirror. $F2 is a pad mirror only
        // on export SMS and bare Mark III, and FM control on Japanese SMS.
        program.extend([0x3e, 0x55, 0xd3, 0x01, 0xdb, 0xdd, 0x32, 0, 0xc1]);
        program.extend([0x3e, 0xf5, 0xd3, 0x3f, 0xdb, 0xdd, 0x32, 1, 0xc1]);
        program.extend([0x3e, 1, 0xd3, 0xf2, 0xdb, 0xf2, 0x32, 2, 0xc1]);
        program.extend([0xdb, 0xe0, 0x32, 3, 0xc1]);
        program.extend([0x3e, 0xaf, 0xd3, 0x3e, 0xdb, 0xf2, 0x32, 4, 0xc1, 0x76]);
        let mut m = boot(board, &program);
        assert_eq!(
            m.submit_input(Time::md(0), SmsInput::Reset(true)).is_ok(),
            board.has_reset_button()
        );
        let mut slot = m.slot();
        run(&mut m, &mut Play, 200 * Z, &mut slot);
        let expected = match board {
            SmsBoard::Sms1ExportNtsc | SmsBoard::Sms1ExportPal => [0x2f, 0xef, 0xff, 0xff, 0xf2],
            SmsBoard::Sms2ExportNtsc | SmsBoard::Sms2ExportPal => [0x3f, 0xff, 0xff, 0xff, 0xff],
            SmsBoard::SmsJapanNtsc => [0xff, 0x3f, 0x01, 0xff, 0x01],
            SmsBoard::Mark3Ntsc => [0xff, 0xff, 0xff, 0xff, 0xff],
            _ => unreachable!("SMS profile loop"),
        };
        assert_eq!(&m.sms_wram()[0x100..0x105], &expected, "{board:?}");
    }
}

#[test]
fn sms_region_defaults_can_be_overridden_by_profile() {
    let mut rom = vec![0; 0x2000];
    rom[0x1ff0..0x1ff8].copy_from_slice(b"TMR SEGA");
    rom[0x1fff] = 0x3a;
    assert_eq!(
        SmsBoard::for_sms_cartridge(&rom, None),
        SmsBoard::SmsJapanNtsc
    );
    assert_eq!(
        SmsBoard::for_sms_cartridge(&rom, Some(SmsBoard::Mark3Ntsc.key())),
        SmsBoard::Mark3Ntsc
    );
    rom[0x1fff] = 0x4a;
    assert_eq!(SmsBoard::for_sms_cartridge(&rom, None), SMS);
    assert_eq!(SmsBoard::for_sms_cartridge(&[], None), SMS);
    assert_eq!(
        SmsBoard::for_sms_cartridge_with_tv(&rom, None, true),
        SmsBoard::Sms2ExportPal
    );
    for board in [SmsBoard::Sms1ExportPal, SmsBoard::Sms2ExportPal, SMS] {
        let resolved =
            SmsBoard::for_sms_cartridge_with_tv(&rom, Some(board.key()), !board.is_pal());
        assert_eq!(resolved, board);
        assert_eq!(boot(resolved, &rom).sms_board(), board);
    }
}

#[test]
fn sms_legacy_cell_resumes_from_file_and_positional_at_a_mid_cell_cut() {
    use super::video::VideoSignal;

    let mut rom = Vec::new();
    for (register, value) in [
        (0, 0),
        (1, 0x40),
        (2, 0x0f),
        (3, 0x20),
        (4, 0),
        (5, 0x7d),
        (6, 3),
        (7, 6),
    ] {
        write_vdp_register(&mut rom, register, value);
    }
    for (address, bytes) in [
        (0_u16, &[0xf0][..]),
        (0x0800, &[0x26]),
        (0x1800, &[0x80]),
        (0x3e80, &[15, 2, 0, 5, 0xd0]),
    ] {
        let [lo, hi] = address.to_le_bytes();
        out_port(&mut rom, 0xbf, lo);
        out_port(&mut rom, 0xbf, hi | 0x40);
        for &value in bytes {
            out_port(&mut rom, 0xbe, value);
        }
    }
    rom.push(0x76); // HALT

    let cut = 16 * LINE_TICKS + 18 * DOT_TICKS; // Before X=2, with the cell fetched.
    let mut source = boot(SMS, &rom);
    let mut slot = source.slot();
    run(&mut source, &mut Play, cut, &mut slot);
    let mut tools = source.sms_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = source.sms_save_file(&mut file, &mut tools).unwrap();
    let mut positional = vec![0; source.sms_positional_len()];
    let mut scratch = source.state_scratch();
    source.sms_encode(&mut positional, &mut scratch).unwrap();

    let mut file_target = boot(SMS, &rom);
    file_target.sms_load_file(&file[..len], &mut tools).unwrap();
    let mut positional_target = boot(SMS, &rom);
    positional_target
        .sms_decode(&positional, &mut scratch)
        .unwrap();
    let suffix = |machine: &mut System<Sms>| {
        let mut pixels = Vec::new();
        machine.access(&KEY).drive(|machine| {
            let vdp = machine.vdp.sega_mut();
            for _ in 2..8 {
                vdp.advance_dot_with_video(|sample| pixels.push(sample.signal));
            }
        });
        pixels
    };
    let expected = suffix(&mut source);
    assert_eq!(
        expected,
        [
            VideoSignal::Active(0x30), // First set sprite dot at X=2.
            VideoSignal::Active(0x08),
            VideoSignal::Active(0x01),
            VideoSignal::Active(0x01),
            VideoSignal::Active(0x01),
            VideoSignal::Active(0x01)
        ]
    );
    assert_eq!(suffix(&mut file_target), expected);
    assert_eq!(suffix(&mut positional_target), expected);
}

// U-0450 project sensor policy. Off-screen aim leaves TH high. With
// on-screen aim, the falling sensor edge captures H at the lit pixel.
#[test]
fn phaser_program_reads_trigger_th_and_latched_h_on_both_ports() {
    for (port, th, tl_port, tl) in [
        (SmsPort::One, 0x40, 0xdc, 0x10),
        (SmsPort::Two, 0x80, 0xdd, 0x04),
    ] {
        let mut rom = vec![];
        write_vdp_register(&mut rom, 0, 4);
        write_vdp_register(&mut rom, 1, 0);
        out_port(&mut rom, 0xbf, 0x10);
        out_port(&mut rom, 0xbf, 0xc0);
        out_port(&mut rom, 0xbe, 0x3f);
        in_port(&mut rom, tl_port, 0);
        rom.extend([0xdb, 0xdd, 0xe6, th, 0x20, 0xfa]); // Poll TH until low.
        in_port(&mut rom, 0xdd, 1);
        in_port(&mut rom, 0x7f, 2);
        in_port(&mut rom, 0x7e, 3);
        wait_tstates(&mut rom, 120);
        in_port(&mut rom, 0xdd, 4);
        in_port(&mut rom, 0x7f, 5);
        rom.push(0x76);

        let mut m = boot(SMS, &rom);
        let mut recovery = m.slot();
        let input = |aim| SmsInput::Peripheral {
            port,
            input: SmsPortInput::LightPhaser { aim, trigger: true },
        };
        m.submit_input(Time::md(0), input(None)).unwrap();
        let aim_tick = LINE_TICKS * 3 + DOT_TICKS * (16 + 64);
        run(&mut m, &mut Play, aim_tick + 1, &mut recovery);
        assert_eq!(m.sms_wram()[0x100] & tl, 0);
        assert_eq!(m.sms_wram()[0x102], 0xf0);
        let second_aim = aim_tick + super::FIELD_TICKS;
        m.submit_input(Time::md(second_aim), input(Some((64, 3))))
            .unwrap();
        run(&mut m, &mut Play, second_aim + 1, &mut recovery);
        let mut scratch = m.state_scratch();
        let mut saved = vec![0; m.sms_positional_len()];
        m.sms_encode(&mut saved, &mut scratch).unwrap();
        for restore in [false, true] {
            if restore {
                m.sms_decode(&saved, &mut scratch).unwrap();
            }
            run(
                &mut m,
                &mut Play,
                second_aim + LINE_TICKS * 2,
                &mut recovery,
            );
            let reads = &m.sms_wram()[0x100..0x106];
            assert_eq!(reads[1] & th, 0);
            assert_eq!(reads[2], 0x28); // d=80, H=d/2.
            assert_eq!(reads[3], 3);
            assert_eq!(reads[4] & th, th);
            assert_eq!(reads[5], 0x28);
        }
    }
}

// U-0451: compare the clocked Japanese protocol and the provisional
// export TH-level handshake with the same knob and held fire button.
#[test]
fn paddle_program_reads_japanese_and_export_nibbles() {
    for board in [SmsBoard::SmsJapanNtsc, SMS] {
        let mut rom = vec![];
        out_port(&mut rom, 0x3f, 0xdd); // TH1 low, TR1 input.
        in_port(&mut rom, 0xdc, 0);
        if board == SMS {
            out_port(&mut rom, 0x3f, 0xfd); // TH1 high.
        } else {
            wait_tstates(&mut rom, 180);
        }
        in_port(&mut rom, 0xdc, 1);
        rom.push(0x76);
        let mut m = boot(board, &rom);
        m.submit_input(
            Time::md(0),
            SmsInput::Peripheral {
                port: SmsPort::One,
                input: SmsPortInput::Paddle {
                    position: 0xb7,
                    fire: true,
                },
            },
        )
        .unwrap();
        let mut recovery = m.slot();
        run(&mut m, &mut Play, LINE_TICKS * 2, &mut recovery);
        assert_eq!(m.sms_wram()[0x100..0x102], [0xc7, 0xeb]);
    }
}

// SMS system §7 official polling cadence, with the provisional U-0452
// export report and timeout.
#[test]
fn sports_pad_program_reads_signed_motion_and_restarts_after_idle() {
    let mut rom = vec![];
    out_port(&mut rom, 0x3f, 0xfd); // TH1 high, TR1 input.
    for (index, (strobe, wait)) in [(0xdd, 288), (0xfd, 144), (0xdd, 144), (0xfd, 144)]
        .into_iter()
        .enumerate()
    {
        out_port(&mut rom, 0x3f, strobe);
        wait_tstates(&mut rom, wait);
        in_port(&mut rom, 0xdc, u8::try_from(index).unwrap());
    }
    // Interrupt a second report after its second phase, then wait long
    // enough to restart. The two queued deltas distinguish the reports.
    out_port(&mut rom, 0x3f, 0xdd);
    wait_tstates(&mut rom, 288);
    in_port(&mut rom, 0xdc, 4);
    out_port(&mut rom, 0x3f, 0xfd);
    wait_tstates(&mut rom, 512);
    out_port(&mut rom, 0x3f, 0xdd);
    wait_tstates(&mut rom, 288);
    in_port(&mut rom, 0xdc, 5);
    rom.push(0x76);
    let mut machine = boot(SMS, &rom);
    machine
        .submit_input(
            Time::md(0),
            SmsInput::Peripheral {
                port: SmsPort::One,
                input: SmsPortInput::SportsPad {
                    delta: [0x36, -21],
                    buttons: 1,
                },
            },
        )
        .unwrap();
    for (clocks, x) in [(400, 0x19), (1490, 0x42)] {
        machine
            .submit_input(
                Time::md(clocks * Z),
                SmsInput::Peripheral {
                    port: SmsPort::One,
                    input: SmsPortInput::SportsPad {
                        delta: [x, 0],
                        buttons: 1,
                    },
                },
            )
            .unwrap();
    }
    let mut recovery = machine.slot();
    run(&mut machine, &mut Play, LINE_TICKS * 2, &mut recovery);
    let mut tools = machine.sms_file_tools().unwrap();
    let mut state = vec![0; tools.size_bound()];
    let used = machine.sms_save_file(&mut state, &mut tools).unwrap();
    let mut restored = boot(SMS, &rom);
    restored.sms_load_file(&state[..used], &mut tools).unwrap();

    let end = LINE_TICKS * 12;
    run(&mut machine, &mut Play, end, &mut recovery);
    assert_eq!(
        &machine.sms_wram()[0x100..0x106],
        &[0xe3, 0xe6, 0xee, 0xeb, 0xe1, 0xe4]
    );
    let mut recovery = restored.slot();
    run(&mut restored, &mut Play, end, &mut recovery);
    assert_eq!(hash(&mut restored), hash(&mut machine));
}

/// Run `program` twice, with a warm reset between the runs. `inputs` arrive
/// at power on, and `later` just before the reset. No input follows it. The
/// first run is a console that had the device from the start, and the second
/// must read the same bytes.
fn rereads_after_a_warm_reset(
    board: SmsBoard,
    program: &[u8],
    inputs: &[SmsInput],
    later: &[SmsInput],
    expected: &[u8],
) {
    let mut m = boot(board, program);
    let mut recovery = m.slot();
    for &input in inputs {
        m.submit_input(Time::md(0), input).unwrap();
    }
    // An odd tick inside a line, so that the console restarts off its grids.
    let reset = super::FIELD_TICKS * 2 + LINE_TICKS * 40 + 1;
    run(&mut m, &mut Play, reset - 1, &mut recovery);
    let results = 0x100..0x100 + expected.len();
    assert_eq!(&m.sms_wram()[results.clone()], expected, "{board:?}");
    for &input in later {
        m.submit_input(Time::md(reset - 1), input).unwrap();
    }
    run(&mut m, &mut Play, reset, &mut recovery);
    m.submit_input(Time::md(reset), SmsInput::WarmReset)
        .unwrap();
    run(&mut m, &mut Play, reset + 1, &mut recovery);
    assert!(
        m.sms_wram()[results.clone()]
            .iter()
            .all(|&byte| byte == 0xf0)
    );
    let end = reset + super::FIELD_TICKS * 2;
    run(&mut m, &mut Play, end, &mut recovery);
    assert_eq!(&m.sms_wram()[results], expected, "{board:?} after reset");
}

#[test]
fn a_light_phaser_stays_plugged_in_across_a_warm_reset() {
    for (port, th, tl_port, trigger) in [
        (SmsPort::One, 0x40, 0xdc, 0xef),
        (SmsPort::Two, 0x80, 0xdd, 0xfb),
    ] {
        let mut rom = vec![];
        write_vdp_register(&mut rom, 0, 4);
        write_vdp_register(&mut rom, 1, 0);
        out_port(&mut rom, 0xbf, 0x10);
        out_port(&mut rom, 0xbf, 0xc0);
        out_port(&mut rom, 0xbe, 0x3f);
        in_port(&mut rom, tl_port, 0);
        rom.extend([0xdb, 0xdd, 0xe6, th, 0x20, 0xfa]); // Poll TH until low.
        in_port(&mut rom, 0x7f, 1);
        in_port(&mut rom, 0x7e, 2);
        rom.push(0x76);
        let held = SmsInput::Peripheral {
            port,
            input: SmsPortInput::LightPhaser {
                aim: Some((64, 3)),
                trigger: true,
            },
        };
        // The held trigger, then H and V of the aimed pixel.
        rereads_after_a_warm_reset(SMS, &rom, &[held], &[], &[trigger, 0x28, 3]);
    }
}

#[test]
fn a_paddle_stays_plugged_in_across_a_warm_reset() {
    let mut rom = vec![];
    // The export paddle follows TH and the Japanese one its own clock, so
    // wait for each TR level and keep the byte that showed it.
    for (index, control, branch) in [(0, 0xdd, 0x20), (1, 0xfd, 0x28)] {
        out_port(&mut rom, 0x3f, control);
        // IN A,($DC); LD B,A; AND $20; JR NZ/Z,-7; LD A,B; LD ($C1xx),A
        rom.extend([0xdb, 0xdc, 0x47, 0xe6, 0x20, branch, 0xf9]);
        rom.extend([0x78, 0x32, index, 0xc1]);
    }
    rom.push(0x76);
    let held = SmsInput::Peripheral {
        port: SmsPort::One,
        input: SmsPortInput::Paddle {
            position: 0xb7,
            fire: true,
        },
    };
    for board in [SmsBoard::SmsJapanNtsc, SMS] {
        rereads_after_a_warm_reset(board, &rom, &[held], &[], &[0xc7, 0xeb]);
    }
}

#[test]
fn a_sports_pad_stays_plugged_in_across_a_warm_reset() {
    let mut rom = vec![];
    for (index, strobe) in [(0, 0xdd), (1, 0xfd), (2, 0xdd), (3, 0xfd)] {
        out_port(&mut rom, 0x3f, strobe);
        wait_tstates(&mut rom, 144);
        in_port(&mut rom, 0xdc, index);
    }
    rom.push(0x76);
    let moved = SmsInput::Peripheral {
        port: SmsPort::One,
        input: SmsPortInput::SportsPad {
            delta: [0x36, -21],
            buttons: 1,
        },
    };
    // The first report takes the motion, so move again before the reset.
    let expected = [0xe3, 0xe6, 0xee, 0xeb];
    rereads_after_a_warm_reset(SMS, &rom, &[moved], &[moved], &expected);
}

// The restarted console releases TH, and the Sports Pad takes that rise as
// its next strobe. Its report is not restarted.
#[test]
fn a_warm_reset_releases_th_inside_a_sports_pad_report() {
    let mut rom = vec![];
    in_port(&mut rom, 0xdc, 0);
    out_port(&mut rom, 0x3f, 0xdd);
    rom.push(0x76);
    let mut m = boot(SMS, &rom);
    let mut recovery = m.slot();
    m.submit_input(
        Time::md(0),
        SmsInput::Peripheral {
            port: SmsPort::One,
            input: SmsPortInput::SportsPad {
                delta: [0x36, -21],
                buttons: 1,
            },
        },
    )
    .unwrap();
    // The strobe comes about 50 T-states in, and the report idles after 512.
    let reset = LINE_TICKS;
    run(&mut m, &mut Play, reset, &mut recovery);
    m.submit_input(Time::md(reset), SmsInput::WarmReset)
        .unwrap();
    run(&mut m, &mut Play, reset * 2, &mut recovery);
    assert_eq!(m.sms_wram()[0x100], 0xe6); // X low, the second nibble.
}

#[test]
fn a_warm_reset_keeps_held_pads_and_releases_the_port_control() {
    let mut rom = vec![];
    in_port(&mut rom, 0xdc, 0);
    in_port(&mut rom, 0xdd, 1);
    out_port(&mut rom, 0x3f, 0); // Drive TR and TH of both ports low.
    in_port(&mut rom, 0xdc, 2);
    in_port(&mut rom, 0xdd, 3);
    rom.push(0x76);
    // Port 1 holds up and button 1, port 2 holds down and button 1.
    let held = [SmsInput::PadA(0x11), SmsInput::PadB(0x12)];
    let expected = [0x6e, 0xfb, 0x4e, 0x33];
    rereads_after_a_warm_reset(SMS, &rom, &held, &[], &expected);
}

// U-0453: the four strobes share one latch, separate from the WRAM
// responder and its mirrored addresses. GG has no shutter latch.
#[test]
fn segascope_program_writes_shutter_and_wram() {
    let mut rom = vec![];
    for (address, value) in [
        (0xfff8, 1),
        (0xfff9, 2),
        (0xfffa, 3),
        (0xfffb, 4),
        (0xdffb, 5),
    ] {
        write_mem(&mut rom, address, value);
    }
    rom.push(0x76);
    for board in [SMS, GG] {
        let mut m = boot(board, &rom);
        let mut recovery = m.slot();
        for (index, eye) in [
            ShutterEye::Left,
            ShutterEye::Right,
            ShutterEye::Left,
            ShutterEye::Right,
            ShutterEye::Right,
        ]
        .into_iter()
        .enumerate()
        {
            run(
                &mut m,
                &mut Play,
                (index as u64 + 1) * 20 * Z + 1,
                &mut recovery,
            );
            assert_eq!(m.sms_shutter_eye(), (!board.is_gg()).then_some(eye));
            // The first pixel preceded even the first write.
            assert_eq!(m.sms_picture_eye(), None);
        }
        assert_eq!(&m.sms_wram()[0x1ff8..0x1ffc], &[1, 2, 3, 5]);
        let mut tools = m.sms_file_tools().unwrap();
        let mut image = vec![0; tools.size_bound()];
        let length = m.sms_save_file(&mut image, &mut tools).unwrap();
        let mut restored = boot(board, &rom);
        restored
            .sms_load_file(&image[..length], &mut tools)
            .unwrap();
        assert_eq!(restored.sms_shutter_eye(), m.sms_shutter_eye());
    }
}

#[test]
fn ti_signal_adapter_keeps_indices_and_output_part_tags() {
    use super::pixel_code;
    use top_bus::av::PixelCode;
    use top_vdp::sms::VideoSignal;
    use top_vdp::ti::TiOutput;

    for signal in [
        VideoSignal::Active(63),
        VideoSignal::BorderRgb444(0xfff),
        VideoSignal::ActiveTi(TiOutput::Composite, 15),
        VideoSignal::BorderTi(TiOutput::Component, 15),
        VideoSignal::Blank,
        VideoSignal::Sync,
    ] {
        assert_eq!(pixel_code(signal).0 & 0xf000_0000, 0);
    }
    assert_eq!(
        pixel_code(VideoSignal::ActiveTi(TiOutput::Composite, 12)),
        PixelCode(PixelCode::TI_COMPOSITE | 0xc),
    );
    assert_eq!(
        pixel_code(VideoSignal::BorderTi(TiOutput::Component, 7)),
        PixelCode(PixelCode::TI_COMPONENT | (1 << 19) | 0x7),
    );
}
