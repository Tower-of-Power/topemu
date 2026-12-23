// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};

use top_bus::av::{PcmBatch, PixelCode, SourceId, Span};
use top_maria::{Cutoff, FetchKind};
use top_time::Time;

use super::super::{
    A7800, A7800Ext, A7800StateExt, A7800TimingProfile, RunError, System,
    tests::{fixture, tamper},
};
use super::*;

const LINE: u64 = Clock::MARIA_LINE;
const DOT: u64 = Clock::MARIA_DOT;
const REQUEST: u64 = 16 * LINE + 28 * DOT;

fn idle() -> System<A7800> {
    fixture(
        A7800TimingProfile::Ntsc,
        &[
            0xa9, 2, 0x85, 8, 0x85, 8, // Enable MARIA and open the two-write HALT gate.
            0x4c, 6, 0xf0,
        ],
    )
}

fn with_list(flags: u8, next_flags: u8) -> System<A7800> {
    let mut system = idle();
    tamper(&mut system, |m| {
        m.maria.write_register(0x2c, 0x18);
        m.maria.write_register(0x30, 0);
        m.maria.write_register(0x3c, 0x40);
        assert!(m.bus.ram.write(0, &[flags, 0x19, 0, next_flags, 0x19, 0]));
        assert!(m.bus.ram.write(0x100, &[0, 0]));
    });
    system
}

fn advance(system: &mut System<A7800>, end: u64) {
    system.a7800_run_until(Time::a7800(end)).unwrap();
}

fn collect(system: &mut System<A7800>, end: u64) -> Vec<BoardEvent> {
    let mut events = vec![];
    system
        .a7800_run_observed(Time::a7800(end), None, &mut |event| {
            events.push(event);
            ControlFlow::Continue(())
        })
        .unwrap();
    events
}

// Prepare an actual Sally microcycle. Only its grant phase is injected;
// the board still performs the transfer, sampling and arbitration.
fn proposal(prefix: &[u8], a: u8) -> Cpu<Sally> {
    let mut cpu = Cpu::new(Registers {
        pc: 0xf100,
        s: 0xff,
        a,
        ..Registers::ZERO
    });
    for (cycle, &byte) in prefix.iter().enumerate() {
        let id = cpu.proposal().unwrap().id;
        let g = cycle as u64 * 88;
        cpu.grant(id, g, Timing::timed(g + 77, g + 77, g + 88))
            .unwrap();
        cpu.effect(id, g + 77, |_| byte).unwrap();
        cpu.sample(id, g + 77, Lines::default()).unwrap();
        cpu.complete(id, g + 88).unwrap();
    }
    cpu
}

fn inject(system: &mut System<A7800>, g: u64, prefix: &[u8], a: u8) {
    advance(system, g);
    tamper(system, |m| {
        m.cpu = proposal(prefix, a);
        m.board.slot = None;
        m.arbitrate::<true>(
            g,
            false,
            &mut Trace {
                guest: false,
                target: g,
                callback: None,
            },
        );
    });
}

fn first_dma(events: &[BoardEvent]) -> (u64, DmaAccess, u8) {
    events
        .iter()
        .find_map(|&event| match event {
            BoardEvent::DmaRead {
                at, access, data, ..
            } => Some((at, access, data)),
            _ => None,
        })
        .unwrap()
}

fn pass(events: &[BoardEvent]) -> DmaPass {
    events
        .iter()
        .find_map(|&event| match event {
            BoardEvent::DmaComplete { pass, .. } => Some(pass),
            _ => None,
        })
        .unwrap()
}

#[test]
fn halt_after_fast_read_or_slow_write_and_before_the_next_grant() {
    for (prefix, period, addr, direction) in [
        (&[0xad, 0x40, 0x18][..], 88, 0x1840, Direction::Read),
        (&[0x8d, 0x80, 2][..], 132, 0x0280, Direction::Write(0x47)),
    ] {
        for end in REQUEST - 1..=REQUEST + 1 {
            let mut system = with_list(1, 0);
            inject(&mut system, end - period, prefix, 0x47);
            let events = collect(&mut system, REQUEST + 200);
            let grant = if end < REQUEST { end + 88 } else { end };
            assert_eq!(first_dma(&events).0, grant);
            assert!(events.iter().any(|e| matches!(e, BoardEvent::CpuStrobe { at, proposal, .. }
                if *at == end - 11 && proposal.pin_address == addr && proposal.direction == direction)));
            assert!(events.iter().any(
                |e| matches!(e, BoardEvent::CpuHold { at, end, wait: CpuWait::Halt, .. }
                if *at == grant && *end == grant + 88)
            ));
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, BoardEvent::CpuStrobe { at, .. } if *at >= grant))
            );
        }
    }
}

#[test]
fn rmw_write_loses_grant_but_retries_after_halt() {
    for end in REQUEST - 1..=REQUEST + 1 {
        let mut system = with_list(0, 0);
        // INC $1840 has an old-value dummy write followed by the new value.
        inject(&mut system, end - 88, &[0xee, 0x40, 0x18, 0x42], 0);
        let events = collect(&mut system, REQUEST + 132);
        assert_eq!(
            system.a7800_peek(BusMaster::Sally, 0x1840),
            if end < REQUEST { 0x43 } else { 0x42 }
        );
        if end >= REQUEST {
            assert!(events.iter().any(
                |e| matches!(e, BoardEvent::CpuHold { proposal, wait: CpuWait::Halt, .. }
                if proposal.direction == Direction::Write(0x43))
            ));
        }
        advance(&mut system, REQUEST + 1200);
        assert_eq!(system.a7800_peek(BusMaster::Sally, 0x1840), 0x43);
    }
}

#[test]
fn palette_background_and_ctrl_take_effect_at_the_starting_dot() {
    let t = 17 * LINE + 136 * DOT;
    for (register, value, cell, old, new) in [
        (0x21, 0x45, 1, 0x94, 0x45),
        (0x20, 0x45, 0, 0x94, 0x45),
        (0x3c, 0x80, 1, 0x94, 0x04),
    ] {
        for effect in t - 1..=t + 1 {
            let mut system = idle();
            inject(&mut system, effect - 77, &[0x85, register], value);
            tamper(&mut system, |m| {
                m.maria.write_register(0x21, 0x94);
                m.maria.write_register(0x20, 0x94);
                assert!(m.line_ram.write(0, &[cell; 2 * LINE_CELLS]));
            });
            let dots = collect(&mut system, t + DOT + 1);
            let dac = |tick| {
                dots.iter()
                    .find_map(|event| match event {
                        BoardEvent::MariaDot { at, sample, .. } if *at == tick => {
                            Some(sample.code.dac)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            assert_eq!(dac(t - DOT), old);
            assert_eq!(dac(t), if effect <= t { new } else { old });
            assert_eq!(dac(t + DOT), new);
        }
    }
}

#[test]
fn ctrl_write_straddles_dot_28_while_the_cpu_owns_the_bus() {
    for effect in REQUEST - 1..=REQUEST + 1 {
        let mut system = with_list(0, 0);
        inject(&mut system, effect - 77, &[0x85, 0x3c], 0x60);
        let events = collect(&mut system, REQUEST + 24);
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, BoardEvent::DmaRead { .. })),
            effect > REQUEST
        );
    }
}

#[test]
fn mapper_hotspot_strobe_under_bios_is_visible_to_the_first_dma_read() {
    let mut payload = vec![0; 0x20000];
    payload[0] = 0x80;
    payload[3 * 0x4000] = 0x83;
    let mut bios = [0xea; 4096];
    bios[..9].copy_from_slice(&[0xa9, 2, 0x85, 8, 0x85, 8, 0x4c, 6, 0xf0]);
    bios[0x102] = 0xff;
    bios[0xffc..0xffe].copy_from_slice(&[0, 0xf0]);
    let config = super::super::Config {
        cartridge: super::super::BoardConfig {
            mapper: top_cart::a7800::Mapper::Activision,
            ..super::super::BoardConfig::default()
        },
        ..super::super::Config::default()
    };
    for end in REQUEST - 1..=REQUEST + 1 {
        let mut system = A7800::power_on_with_bios(
            config,
            &payload,
            super::super::Bios::synthetic(&bios),
            core::num::NonZeroU64::MIN,
            None,
        )
        .unwrap();
        tamper(&mut system, |m| {
            m.maria.write_register(0x2c, 0xa0);
            m.maria.write_register(0x3c, 0x40);
        });
        // Keep the high operand fetch in flight in the late case, so
        // HALT denies the hotspot write that follows it.
        let prefix: &[u8] = if end > REQUEST {
            &[0x8d, 0x83]
        } else {
            &[0x8d, 0x83, 0xff]
        };
        inject(&mut system, end - 88, prefix, 0x47);
        assert_eq!(system.a7800_peek(BusMaster::Sally, 0xff83), 0xea);
        let events = collect(&mut system, REQUEST + 175);
        let (grant, access, data) = first_dma(&events);
        assert!(grant >= REQUEST);
        assert_eq!(
            (access.address, access.ordinal, data),
            (0xa000, 0, if end > REQUEST { 0x80 } else { 0x83 })
        );
        assert_eq!(system.a7800_peek(BusMaster::Sally, 0xa000), data);
        assert_eq!(system.a7800_cartridge().selected_bank(), Some(data & 7));
        assert_eq!(system.a7800_peek(BusMaster::Sally, 0xff83), 0xea);
    }
}

#[test]
fn wsync_rearms_on_dot_zero_and_tia_wsync_does_not_hold_sally() {
    let t = 17 * LINE;
    for effect in t - 1..=t + 1 {
        let mut system = idle();
        inject(&mut system, effect - 77, &[0x85, 0x24], 0);
        tamper(&mut system, |m| m.maria.write_register(0x24, 0));
        let events = collect(&mut system, t + 200);
        assert_eq!(system.a7800_maria().wsync_wait(), effect >= t);
        assert_eq!(
            events.iter().any(|e| matches!(
                e,
                BoardEvent::CpuHold {
                    wait: CpuWait::Rdy,
                    ..
                }
            )),
            effect >= t
        );
    }
    let mut system = idle();
    inject(&mut system, t - 77, &[0x06, 0x24, 0], 0);
    let consecutive = collect(&mut system, t + 200);
    assert_eq!(
        consecutive
            .iter()
            .filter(|e| matches!(e, BoardEvent::CpuStrobe { proposal, .. }
        if proposal.pin_address == 0x24 && matches!(proposal.direction, Direction::Write(_))))
            .count(),
        2
    );

    let mut system = idle();
    inject(&mut system, t - 121, &[0x85, 0x02], 3);
    let tia = collect(&mut system, t + 200);
    assert!(!tia.iter().any(|e| matches!(e, BoardEvent::CpuHold { .. })));
}

#[test]
fn dli_crosses_a_held_slot_at_its_charged_deadline() {
    // First-entry DLI is independent of the lookahead bit. An empty
    // offset-zero lead-in costs 16+8 dots and releases at dot 52.
    let release = REQUEST + 24 * DOT;
    for boundary in release - 1..=release + 1 {
        let mut system = with_list(0x80, 0);
        let grant = boundary - 6 * 88;
        inject(&mut system, grant - 88, &[], 0);
        let trace = collect(&mut system, release + 2000);
        let first = first_dma(&trace).0;
        assert!((REQUEST..REQUEST + 88).contains(&first));
        assert_eq!(pass(&trace).release_dot * DOT, release);
        assert_eq!(
            trace
                .iter()
                .filter(|e| **e == BoardEvent::Dli { at: release })
                .count(),
            1
        );
        let resumed = if boundary < release {
            boundary + 88
        } else {
            boundary
        };
        assert!(
            trace
                .iter()
                .any(|e| matches!(e, BoardEvent::CpuStrobe { at, .. } if *at == resumed + 77))
        );
    }
}

#[test]
fn incoming_dli_is_read_on_the_outgoing_zone_last_pass_even_with_rdy() {
    let mut system = with_list(0, 0x80);
    let outgoing = REQUEST + LINE;
    advance(&mut system, outgoing - 1);
    tamper(&mut system, |m| m.maria.write_register(0x24, 0));
    let events = collect(&mut system, outgoing + LINE - 28 * DOT);
    let pass = pass(&events);
    assert!(pass.dli);
    assert_eq!(pass.charged_dots, 16 + 8 + 17);
    assert!(events.iter().any(
        |e| matches!(e, BoardEvent::DmaRead { access, data: 0x80, .. }
        if access.kind == FetchKind::Dll && access.address == 0x1803)
    ));
    assert!(events.contains(&BoardEvent::Dli {
        at: pass.release_dot * DOT
    }));
    assert!(events.iter().any(
        |e| matches!(e, BoardEvent::CpuHold { wait: CpuWait::Rdy, at, .. }
        if *at >= pass.release_dot * DOT)
    ));
}

#[test]
fn dli_held_on_brk_status_push_uses_the_sally_cycle_five_rule() {
    let mut system = with_list(0x80, 0);
    // BRK fetch, padding, PCH and PCL have committed, selecting IRQ/BRK.
    // Grant finishes the stolen pre-status slot at dot 28.
    let t = REQUEST;
    advance(&mut system, t - 1);
    tamper(&mut system, |m| {
        m.cpu = proposal(&[0x00, 0, 0, 0], 0);
        m.board.slot = Some(CpuSlot {
            grant: t - 88,
            end: t,
            control: m.bus.control,
            decode: Decode::new(m.bus.control, 0x01fd, BusMaster::Sally, false),
            wait: Some(CpuWait::Halt),
            captured: None,
        });
    });
    let events = collect(&mut system, t + 1600);
    assert!(events.iter().any(|e| matches!(e, BoardEvent::Dli { .. })));
    let vectors: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            BoardEvent::CpuStrobe { proposal, .. } if proposal.kind == AccessKind::Vector => {
                Some(proposal.pin_address)
            }
            _ => None,
        })
        .collect();
    assert_eq!(vectors, [0xfffe, 0xffff]);
}

#[test]
fn inptctrl_effect_commits_mux_and_gates_same_edge_ownership() {
    let t = REQUEST;
    for effect in t - 1..=t + 1 {
        let mut system = with_list(0x80, 0);
        // Keep the board unlocked so the third write can close the gate.
        inject(&mut system, effect - 121, &[0x85, 8], 8);
        let trace = collect(&mut system, t + 24);
        assert!(
            trace
                .iter()
                .any(|e| matches!(e, BoardEvent::MariaDot { at, selected, .. }
            if *at == t && *selected == (effect > t)))
        );
        assert!(
            !trace
                .iter()
                .any(|e| matches!(e, BoardEvent::DmaRead { .. }))
        );
        assert_eq!(system.a7800_inptctrl(), 8);
        assert_eq!(system.a7800_maria().dma_bus(), DmaBus::Idle);
    }
}

#[test]
fn slow_phase_carries_through_a_charged_spill_and_wsync_release() {
    // 123 direct bytes in five short headers charge 425 dots.
    let list = [
        0, 0x21, 0x1a, 0, 0, 0x21, 0x1a, 0, 0, 0x21, 0x1a, 0, 0, 0x23, 0x1a, 0, 0, 0x3f, 0x1a, 0,
        0, 0,
    ];
    let t = REQUEST + LINE;
    for end in t - 1..=t + 1 {
        let mut system = with_list(2, 0);
        assert!(tamper(&mut system, |m| m.bus.ram.write(0x100, &list)));
        inject(&mut system, end - 132, &[0x8d, 0x80, 2], 0x47);
        tamper(&mut system, |m| m.maria.write_register(0x24, 0));
        let next_line = 18 * LINE;
        // The latest release waits out one held slot before its strobe.
        let events = collect(&mut system, next_line + 2 * DOT + 88 + 78);
        let (g, p) = events
            .iter()
            .find_map(|e| match e {
                BoardEvent::DmaComplete { at, pass } => Some((*at, *pass)),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (p.charged_dots, p.cutoff, p.release_dot * DOT),
            (425, Cutoff::None, next_line + 2 * DOT)
        );
        let grant = g + (next_line + 2 * DOT - g).div_ceil(88) * 88;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, BoardEvent::CpuStrobe { at, .. } if *at == grant + 77))
        );
        assert!(!system.a7800_maria().wsync_wait());
    }
}

fn pokey_before_timer() -> top_pokey::Pokey {
    let mut chip = top_pokey::Pokey::new();
    chip.write(15, 3);
    chip.write(8, 0x40); // Channel 1 at the input clock.
    chip.write(0, 0);
    chip.write(9, 0);
    chip.write(14, 1);
    for _ in 0..512 {
        let mut next = chip.clone();
        next.clock_half(|_| (false, false));
        if next.irq_asserted() {
            return chip;
        }
        chip = next;
    }
    panic!("channel 1 did not underflow");
}

#[test]
fn timer_and_irqen_order_at_cpu_sample_even_with_a_disconnected_pin() {
    let t = 6000;
    for write in t - 1..=t + 1 {
        for connected in [false, true] {
            let mut system = idle();
            let prefix: &[u8] = if write == t { &[0x8d, 0x4e, 4] } else { &[] };
            inject(&mut system, t - 77, prefix, 0);
            advance(&mut system, t - 1);
            tamper(&mut system, |m| {
                m.test_pokey = Some((pokey_before_timer(), connected));
                if write < t {
                    let d = Decode::new(m.bus.control, 0x044e, BusMaster::Sally, false);
                    m.transfer(d, 0x044e, Direction::Write(0), write);
                }
            });
            // Timer clock, optional addressed IRQEN effect, then Sally sample.
            let events = collect(&mut system, t + 1);
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, BoardEvent::CpuSample { at, lines }
                if *at == t && lines.irq_low == (write > t && connected)))
            );
            tamper(&mut system, |m| {
                let (chip, _) = m.test_pokey.as_ref().unwrap();
                assert_eq!(chip.read(14) & 1 == 0, write > t);
                if write > t {
                    let d = Decode::new(m.bus.control, 0x044e, BusMaster::Sally, false);
                    m.transfer(d, 0x044e, Direction::Write(0), write);
                    assert!(!m.connector_irq());
                }
            });
        }
    }
}

#[test]
fn fallback_on_last_tick_publishes_the_hand_off_once() {
    let mut system = idle();
    let t = system.a7800_timebase().maria_field();
    inject(&mut system, t - 1 - 121, &[0x85, 8], 0xfd);
    assert_eq!(
        system.a7800_run_until(Time::a7800(t + 100)),
        Ok(Time::a7800(t + 100))
    );
    let receipt = system.a7800_boundary().unwrap();
    assert_eq!(receipt.sequence, 1);
    assert_eq!(receipt.end, t);
    assert_eq!(receipt.reason, FrameEnd::Atari2600HandOff);
    assert!(!receipt.field_info(A7800TimingProfile::Ntsc).aligned);
    assert!(system.a7800_next_frame_cut().is_some());
}

#[test]
fn holey_direct_bytes_and_indirect_characters_keep_distinct_bus_costs() {
    let mut system = with_list(0x40, 0);
    tamper(&mut system, |m| {
        m.maria.write_register(0x34, 0x90);
        // Direct: $8fff is driven while $9000/$9001 are holes. Indirect:
        // each map byte drives the bus and both resulting patterns are holes.
        assert!(
            m.bus
                .ram
                .write(0x100, &[0xff, 0x3d, 0x8f, 0, 0, 0x60, 0x1a, 0x3e, 8, 0, 0])
        );
        assert!(m.bus.ram.write(0x200, &[0x01, 0x02]));
    });
    let trace = collect(&mut system, REQUEST + 177);
    let units: Vec<_> = trace
        .iter()
        .filter_map(|event| match event {
            BoardEvent::DmaRead { access, .. }
                if matches!(access.kind, FetchKind::Map | FetchKind::Graphics) =>
            {
                Some((access.kind, access.address))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        units,
        [
            (FetchKind::Graphics, 0x8fff),
            (FetchKind::Map, 0x1a00),
            (FetchKind::Map, 0x1a01)
        ]
    );
    assert_eq!(pass(&trace).charged_dots, 16 + 8 + 3 + 3 + 10 + 3 + 8);
}

#[test]
fn long_list_keeps_final_admitted_byte_and_cuts_off_the_rest() {
    let mut system = with_list(1, 0);
    tamper(&mut system, |m| {
        // 16 + 4*(8+31*3) = 420. The fifth short header and first
        // graphics byte finish for 431 dots. No second graphics byte.
        let mut list = [0; 22];
        for (i, header) in list[..20].chunks_exact_mut(4).enumerate() {
            header.copy_from_slice(&[0, 0x21, 0x1a, u8::try_from(i).unwrap()]);
        }
        assert!(m.bus.ram.write(0x100, &list));
    });
    let trace = collect(&mut system, REQUEST + 176);
    let p = pass(&trace);
    assert_eq!((p.charged_dots, p.cutoff), (431, Cutoff::Graphics));
    assert_eq!(p.release_dot * DOT, 17 * LINE);
    assert_eq!(
        trace
            .iter()
            .filter(|e| matches!(e, BoardEvent::DmaRead { access, .. }
        if access.kind == FetchKind::Graphics))
            .count(),
        125
    );
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Capture {
    // Normalize publication chunks to the joined timestamped stream.
    pixels: Vec<(u16, u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.pixels.extend(
            codes
                .iter()
                .enumerate()
                .map(|(i, &code)| (span.raster, span.start + i as u64 * span.period, code)),
        );
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &frame)| (batch.first + i as u64, frame)),
        );
    }
}

fn observed(
    system: &mut System<A7800>,
    end: u64,
    capture: &mut Capture,
    trace: &mut Vec<BoardEvent>,
    stop_after_read: bool,
) -> Result<Time, RunError> {
    system.a7800_run_observed(Time::a7800(end), Some(capture), &mut |event| {
        trace.push(event);
        if stop_after_read && matches!(event, BoardEvent::DmaRead { .. }) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
}

fn positional(system: &System<A7800>) -> Vec<u8> {
    let mut state = vec![0; system.a7800_positional_len()];
    system
        .a7800_encode(&mut state, &mut system.state_scratch())
        .unwrap();
    state
}

#[derive(Default, Debug, PartialEq, Eq)]
struct BatchCapture {
    pixels: [Vec<CapturedPixel>; 2],
    pcm: Vec<(u64, [i16; 2])>,
    mux: Vec<(u64, SourceId)>,
    stop_on_frame: bool,
}

type CapturedPixel = (u64, u16, u64, PixelCode, bool);

impl FrameSink for BatchCapture {
    fn relaxed_stream_order(&self) -> bool {
        true
    }

    fn a7800_stop_after_frame(&self) -> bool {
        self.stop_on_frame
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("Atari 7800 raster spans carry source and origin");
    }

    fn a7800_raster(&mut self, origin: u64, span: Span, codes: &[PixelCode], selected: bool) {
        let source = usize::from(span.period == Clock::TIA_COLOUR);
        self.pixels[source].extend(codes.iter().enumerate().map(|(i, &code)| {
            (
                origin,
                span.raster,
                span.start + i as u64 * span.period,
                code,
                selected,
            )
        }));
    }

    fn a7800_select(&mut self, at: u64, source: SourceId) {
        if self.mux.last().is_none_or(|&(_, prior)| source != prior) {
            self.mux.push((at, source));
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &frame)| (batch.first + i as u64, frame)),
        );
    }
}

fn batch_fixture(region: A7800TimingProfile) -> System<A7800> {
    let base: u16 = if region == A7800TimingProfile::Ntsc {
        0xf000
    } else {
        0xc000
    };
    let mut program = vec![
        0xa2, 0xff, 0x9a, // Stack in SRAM for DLI.
        0xa9, 0x0a, 0x85, 8, // Open the MARIA gate and show TIA.
        0xa9, 3, 0x85, 8, // Switch back to MARIA and lock. The TIA is now reachable.
        0xa9, 0x82, 0x85, 1, // VBLANK, including delayed video blank.
        0xa9, 0, 0x85, 1, // Release VBLANK.
        0xa9, 0x0f, 0x85, 0x19, // TIA volume.
        0xa9, 4, 0x85, 0x15, // AUDC0.
        0xa9, 2, 0x85, 0x17, // AUDF0.
        0xa9, 0xff, 0x8d, 0x96, 0x02, // RIOT TIM64T spans the first DMA holds.
        0xa9, 0x18, 0x85, 0x2c, // DLL at $1800.
        0xa9, 0x40, 0x85, 0x3c, // DMA.
    ];
    let loop_pc = base + u16::try_from(program.len()).unwrap();
    program.extend_from_slice(&[
        0xe6, 0x40, // Retired RAM write, also the next palette value.
        0xa5, 0x40, 0x85, 0x21, // Update palette.
        0xa5, 0x28, // Read MSTAT.
        0xa2, 24, 0xca, 0xd0, 0xfd, // Delay into the active picture.
        0x85, 0x20, // Mid-line background write.
        0x85, 0x24, // WSYNC.
        0x4c,
    ]);
    program.extend_from_slice(&loop_pc.to_le_bytes());
    let nmi_pc = base + u16::try_from(program.len()).unwrap();
    program.push(0x40);

    let mut system = fixture(region, &program);
    tamper(&mut system, |m| {
        let mut bios = m.bus.bios.bytes().to_vec();
        let vector = bios.len() - 6;
        bios[vector..vector + 2].copy_from_slice(&nmi_pc.to_le_bytes());
        m.bus.bios = super::super::Bios::synthetic(&bios);
        for zone in 0..20 {
            assert!(m.bus.ram.write(3 * zone, &[0x8f, 0x19, 0]));
        }
        assert!(
            m.bus
                .ram
                .write(0x100, &[0, 0x21, 0x1a, 8, 0, 0x21, 0x1a, 80, 0, 0])
        );
        assert!(m.bus.ram.write(0x200, &[0x55; 512]));
    });
    system
}

#[test]
fn batched_calendar_matches_reference_at_random_exclusive_cuts() {
    for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
        for capture in [false, true] {
            let mut fast = batch_fixture(region);
            let mut exact = batch_fixture(region);
            let field = fast.a7800_timebase().maria_field();
            let end = 2 * field + 111;
            for system in [&mut fast, &mut exact] {
                for (at, pressed) in [(0, true), (REQUEST, false), (field, true)] {
                    system
                        .a7800_submit_input(Time::a7800(at), super::super::Input::Pause { pressed })
                        .unwrap();
                }
            }
            let mut a = BatchCapture::default();
            let mut b = BatchCapture::default();
            let (mut fast_state, mut fast_cache) = fast.hash_tools();
            let (mut exact_state, mut exact_cache) = exact.hash_tools();
            let mut events = vec![];
            let mut edge = 0;
            let mut seed = 0x1903_7800_u32;
            while edge < end {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                edge = (edge + 1 + u64::from(seed % 37_991)).min(end);
                let target = Time::a7800(edge);
                if capture {
                    assert_eq!(fast.a7800_run_until_av(target, &mut a), Ok(target));
                } else {
                    assert_eq!(fast.a7800_run_until(target), Ok(target));
                }
                assert_eq!(
                    exact.a7800_run_observed(
                        target,
                        capture.then_some(&mut b as &mut dyn FrameSink),
                        &mut |event| {
                            if !matches!(event, BoardEvent::MariaDot { .. }) {
                                events.push(event);
                            }
                            ControlFlow::Continue(())
                        },
                    ),
                    Ok(target)
                );
                assert_eq!(
                    fast.state_hash(&mut fast_state, &mut fast_cache).unwrap(),
                    exact
                        .state_hash(&mut exact_state, &mut exact_cache)
                        .unwrap(),
                    "{region:?}, capture={capture}, cut={edge}"
                );
            }
            assert_eq!(a, b);
            assert_eq!(positional(&fast), positional(&exact));
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, BoardEvent::DmaRead { .. }))
            );
            assert!(events.iter().any(|e| matches!(e, BoardEvent::Dli { .. })));
            assert!(events.iter().any(|e| matches!(
                e,
                BoardEvent::CpuHold {
                    wait: CpuWait::Rdy,
                    ..
                }
            )));
            if capture {
                assert!(a.mux.iter().any(|&(_, source)| source == SourceId::Tia));
                assert!(a.pcm.iter().any(|&(_, sample)| sample != [0; 2]));
            }
        }
    }
}

fn fused_cycle_fixture() -> System<A7800> {
    let program = [
        0xa2, 0xff, 0x9a, // Set up the SRAM stack for NMI.
        0xa9, 2, 0x85, 8, 0xa9, 7, 0x85, 8, // Enable MARIA and switch BIOS to cartridge.
        0xa9, 3, 0x8d, 0x94, 2, // TIM1T.
        0xad, 0x84, 2, // INTIM on the fourth strobe, at the wrap.
        0x8d, 0x40, 0x18, // Store that sample in console SRAM.
        0xad, 0x84, 2, // INTIM after wrap protection expires.
        0x8d, 0x41, 0x18, 0x4c, 0x10, 0xf0,
    ];
    let mut bios = vec![0xea; 0x1000];
    bios[..program.len()].copy_from_slice(&program);
    bios[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    let mut cart = vec![0xea; 0x8000];
    cart[0x7000..0x7000 + program.len()].copy_from_slice(&program);
    cart[0x7080] = 0x40; // RTI.
    cart[0x7ffa..0x7ffc].copy_from_slice(&0xf080_u16.to_le_bytes());
    cart[0x7ffe..].copy_from_slice(&0xf080_u16.to_le_bytes());
    A7800::power_on_with_bios(
        super::super::Config::default(),
        &cart,
        super::super::Bios::synthetic(&bios),
        core::num::NonZeroU64::MIN,
        None,
    )
    .unwrap()
}

#[test]
fn fused_cycles_match_at_every_tick_across_riot_wrap_and_pending_nmi() {
    let setup = collect(&mut fused_cycle_fixture(), LINE);
    let start = setup
        .iter()
        .find_map(|&event| match event {
            BoardEvent::CpuStrobe { at, proposal, .. }
                if proposal.pin_address == 0x0294 && proposal.direction == Direction::Write(3) =>
            {
                Some(at + Clock::MASTER_PERIOD)
            }
            _ => None,
        })
        .unwrap();
    assert!(setup.iter().any(|event| matches!(event,
        BoardEvent::CpuStrobe { proposal, data: 0xff, .. }
            if proposal.pin_address == 0x0284 && proposal.direction == Direction::Read
    )));

    for nmi in [false, true] {
        let mut fast = fused_cycle_fixture();
        let mut exact = fused_cycle_fixture();
        collect(&mut exact, start);
        tamper(&mut exact, |m| m.board.nmi_edge = nmi);
        let checkpoint = positional(&exact);
        let mut scratch = fast.state_scratch();
        let mut took_nmi = false;
        for at in start + 1..=start + 13 * Clock::CPU_FAST {
            fast.a7800_decode(&checkpoint, &mut scratch).unwrap();
            advance(&mut fast, at);
            took_nmi |= collect(&mut exact, at)
                .iter()
                .any(|event| matches!(event, BoardEvent::CpuInterrupt { nmi: true, .. }));
            assert_eq!(positional(&fast), positional(&exact), "NMI={nmi}, cut={at}");
        }
        assert_eq!(took_nmi, nmi);
        if !nmi {
            assert_eq!(fast.a7800_peek(BusMaster::Sally, 0x1840), 0xff);
        }
    }
}

#[test]
fn batched_maria_strobe_splits_the_two_halves_of_a_cell() {
    let at = 17 * LINE + 135 * DOT;
    let mut fast = idle();
    let mut exact = idle();
    for machine in [&mut fast, &mut exact] {
        inject(
            machine,
            at + Clock::MASTER_PERIOD - Clock::CPU_FAST,
            &[0x8d, 0x20, 0],
            0x36,
        );
    }
    let mut a = BatchCapture::default();
    let mut b = BatchCapture::default();
    for tick in [at, at + 1, at + 2 * DOT] {
        let cut = Time::a7800(tick);
        fast.a7800_run_until_av(cut, &mut a).unwrap();
        exact
            .a7800_run_observed(cut, Some(&mut b), &mut |_| ControlFlow::Continue(()))
            .unwrap();
    }
    assert_eq!(a, b);
    let dac = |tick| {
        a.pixels[0]
            .iter()
            .find(|pixel| pixel.2 == tick)
            .unwrap()
            .3
            .0
            & 255
    };
    assert_eq!(dac(at - DOT), 0);
    assert_eq!(dac(at), 0x36);
}

#[test]
fn batched_input_and_tia_write_share_the_audio_closure_edge() {
    let at = 37 * Clock::TIA_COLOUR;
    for pending in [[1, 0x82], [0x19, 15]] {
        let mut fast = idle();
        let mut exact = idle();
        for machine in [&mut fast, &mut exact] {
            advance(machine, at);
            tamper(machine, |m| m.bus.tia.pending = Some(pending));
            machine
                .a7800_submit_input(
                    Time::a7800(at),
                    super::super::Input::Pause { pressed: true },
                )
                .unwrap();
        }
        let mut a = BatchCapture::default();
        let mut b = BatchCapture::default();
        for tick in [at + 1, at + Clock::TIA_COLOUR, at + LINE] {
            let cut = Time::a7800(tick);
            fast.a7800_run_until_av(cut, &mut a).unwrap();
            exact
                .a7800_run_observed(cut, Some(&mut b), &mut |_| ControlFlow::Continue(()))
                .unwrap();
            assert_eq!(positional(&fast), positional(&exact));
        }
        assert_eq!(a, b);
    }
}

#[test]
fn batched_dma_release_and_dli_keep_the_next_cpu_events() {
    let mut fast = with_list(0x80, 0);
    let mut exact = with_list(0x80, 0);
    for machine in [&mut fast, &mut exact] {
        machine
            .a7800_submit_input(
                Time::a7800(0),
                super::super::Input::Attach {
                    port: 0,
                    controller: top_cart::a7800::Controller::ProLine,
                },
            )
            .unwrap();
        machine
            .a7800_submit_input(
                Time::a7800(REQUEST + 5 * Clock::CPU_FAST),
                super::super::Input::Pad {
                    port: 0,
                    buttons: 0x80,
                },
            )
            .unwrap();
    }
    let release = REQUEST + 24 * DOT;
    for cut in [REQUEST, REQUEST + 1, release - 1, release] {
        advance(&mut fast, cut);
        collect(&mut exact, cut);
        assert_eq!(positional(&fast), positional(&exact));
    }
    let a = collect(&mut fast, release + 2000);
    let b = collect(&mut exact, release + 2000);
    assert_eq!(a, b);
    assert!(a.contains(&BoardEvent::Dli { at: release }));
    assert_eq!(positional(&fast), positional(&exact));
}

#[test]
fn batched_calendar_hands_off_at_the_first_compatibility_cut() {
    let program = [0xa9, 9, 0x85, 8, 0x85, 8, 0x4c, 6, 0xf0];
    let mut fast = fixture(A7800TimingProfile::Ntsc, &program);
    let mut exact = fixture(A7800TimingProfile::Ntsc, &program);
    let mut a = BatchCapture {
        stop_on_frame: true,
        ..BatchCapture::default()
    };
    let mut b = BatchCapture {
        stop_on_frame: true,
        ..BatchCapture::default()
    };
    let target = Time::a7800(3 * LINE);
    let cut = fast.a7800_run_until_av(target, &mut a).unwrap();
    assert_eq!(
        exact.a7800_run_observed(target, Some(&mut b), &mut |_| ControlFlow::Continue(())),
        Ok(cut)
    );
    assert!(cut.edge < target.edge);
    assert_eq!(
        fast.a7800_boundary().unwrap().reason,
        super::FrameEnd::Atari2600HandOff
    );
    assert_eq!(positional(&fast), positional(&exact));
    a.stop_on_frame = false;
    b.stop_on_frame = false;
    fast.a7800_run_until_av(target, &mut a).unwrap();
    exact
        .a7800_run_observed(target, Some(&mut b), &mut |_| ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(positional(&fast), positional(&exact));
}

fn replay_fixture() -> System<A7800> {
    let mut system = fixture(
        A7800TimingProfile::Ntsc,
        &[
            0xa2, 0xff, 0x9a, // Set a stack in board SRAM before DLI.
            0xa9, 2, 0x85, 8, 0xa9, 3, 0x85, 8, // Enable twice and lock.
            0xa9, 0x0f, 0x85, 0x19, // TIA volume gives nonzero PCM.
            0xee, 0x40, 0x18, 0x4c, 0x0f, 0xf0, // Retired effects in SRAM.
            0x40, // RTI.
        ],
    );
    tamper(&mut system, |m| {
        let mut bios = m.bus.bios.bytes().to_vec();
        bios[0xffa..0xffc].copy_from_slice(&0xf015u16.to_le_bytes());
        m.bus.bios = super::super::Bios::synthetic(&bios);
        m.maria.write_register(0x2c, 0x18);
        assert!(m.bus.ram.write(0, &[0x81, 0x19, 0, 0x80, 0x19, 0]));
        m.maria.write_register(0x21, 0xd8);
        m.maria.write_register(0x34, 0x1c);
        m.maria.write_register(0x3c, 0x50); // A wide indirect character.
        assert!(m.bus.ram.write(0x100, &[0, 0x20, 0x1a, 0x3f, 0, 0, 0]));
        assert!(m.bus.ram.write(0x200, &[0x22]));
        assert!(m.bus.ram.write(0x522, &[0x55, 0xff]));
    });
    system
}

fn restore(system: &mut System<A7800>, form: u8) {
    match form {
        0 => {
            let mut slot = system.slot();
            system.save(&mut slot).unwrap();
            system.load(&mut slot).unwrap();
        }
        1 => {
            let state = positional(system);
            system
                .a7800_decode(&state, &mut system.state_scratch())
                .unwrap();
        }
        _ => {
            let mut tools = system.a7800_file_tools().unwrap();
            let mut state = vec![0; tools.bound];
            let used = system.a7800_save_file(&mut state, &mut tools).unwrap();
            system.a7800_load_file(&state[..used], &mut tools).unwrap();
        }
    }
}

#[test]
fn split_and_restored_dma_and_pixel_cuts_match_play() {
    let end = 19 * LINE;
    let mut batched = replay_fixture();
    let mut expected = Capture::default();
    let mut events = vec![];
    observed(&mut batched, end, &mut expected, &mut events, false).unwrap();
    let state = positional(&batched);

    let mut play = replay_fixture();
    let mut output = Capture::default();
    play.a7800_run_until_av(Time::a7800(end), &mut output)
        .unwrap();
    assert_eq!(output, expected);
    assert_eq!(positional(&play), state);

    let (grant, _, _) = first_dma(&events);
    let first_pixel = 17 * LINE + 134 * DOT;
    let release = pass(&events).release_dot * DOT;
    for form in 0..3 {
        let mut split = replay_fixture();
        let mut joined = Capture::default();
        let mut stepped = vec![];
        for cut in [
            REQUEST - 1,
            REQUEST,
            grant.max(REQUEST),
            grant + 1,
            release - 1,
            release,
            release + 1,
            first_pixel - 1,
            first_pixel,
            first_pixel + 1,
            end,
        ] {
            loop {
                match observed(&mut split, cut, &mut joined, &mut stepped, true) {
                    Ok(_) => break,
                    Err(RunError::Stopped {
                        cut: partial,
                        reason: Stop::MariaDmaRead,
                    }) => {
                        assert!(partial.edge < cut);
                        restore(&mut split, form);
                    }
                    Err(other) => panic!("unexpected board stop: {other:?}"),
                }
            }
            restore(&mut split, form);
        }
        assert_eq!(stepped, events);
        assert_eq!(joined, expected);
        assert_eq!(split.a7800_boundary(), batched.a7800_boundary());
        assert_eq!(positional(&split), state);
    }
}

#[test]
#[ignore = "needs the cartridge built by testroms/a7800"]
fn maria_timing_oracle_golden() {
    extern crate std;
    let path =
        std::env::var_os("TOP_A7800_MARIA_TIMING_ROM").expect("path to the authored Maria fixture");
    let payload = std::fs::read(path).unwrap();
    // Use the fixture's own reset vector in a synthetic locked 7800 board.
    let mut system = A7800::power_on_with_bios(
        super::super::Config::default(),
        &payload,
        super::super::Bios::synthetic(&[0; 4096]),
        core::num::NonZeroU64::MIN,
        None,
    )
    .unwrap();
    tamper(&mut system, |m| {
        m.bus.control = Control { bits: 7, writes: 2 };
        m.maria.set_board_enabled(true);
    });
    let mut capture = Capture::default();
    let field = system.a7800_timebase().maria_field();
    system
        .a7800_run_until_av(Time::a7800(field * 2), &mut capture)
        .unwrap();
    assert_ne!(system.a7800_peek(BusMaster::Sally, 0x0040), 0);
    let cropped: Vec<_> = capture
        .pixels
        .iter()
        .filter(|(line, at, _)| (16..259).contains(line) && at % LINE >= 134 * DOT && *at >= field)
        .map(|(_, _, code)| code.0.to_le_bytes()[0])
        .collect();
    // A7800 v5.2 draws rows 1 to 239 of this picture with the same cells: two
    // zones whose last pass shows a hole, then the overrunning list in black.
    // Row 0 is background here and the previous field's last pass there (U-1816).
    let notched = |row| row == 9 || row == 17;
    let expected: Vec<u8> = (0..243usize)
        .flat_map(|row| {
            (0..320usize).map(move |x| {
                if row >= 18 || notched(row) && x < 8 {
                    0
                } else {
                    6
                }
            })
        })
        .collect();
    assert_eq!(cropped, expected);
}

#[test]
fn second_latch_write_enables_halt_at_dot_28_even_if_it_sets_lock() {
    for effect in REQUEST - 1..=REQUEST + 1 {
        let mut system = fixture(A7800TimingProfile::Ntsc, &[0xa9, 2, 0x85, 8, 0x4c, 4, 0xf0]);
        tamper(&mut system, |m| {
            m.maria.write_register(0x2c, 0x18);
            m.maria.write_register(0x3c, 0x40);
            assert!(m.bus.ram.write(0, &[0, 0x19, 0, 0]));
            assert!(m.bus.ram.write(0x100, &[0, 0]));
        });
        inject(&mut system, effect - 121, &[0x85, 8], 3);
        let trace = collect(&mut system, REQUEST + 24);
        assert_eq!(
            trace
                .iter()
                .any(|e| matches!(e, BoardEvent::DmaRead { .. })),
            effect <= REQUEST
        );
        assert_eq!(system.a7800_inptctrl(), 3);
        tamper(&mut system, |m| {
            let locked = Decode::new(m.bus.control, 8, BusMaster::Sally, false);
            assert!(!locked.inptctrl);
            m.transfer(locked, 8, Direction::Write(8), REQUEST + 24);
            assert_eq!(m.bus.control.bits, 3);
        });
    }
}

#[test]
fn inptctrl_effect_suppresses_undelivered_dli_at_release() {
    let release = REQUEST + 24 * DOT;
    for effect in release - 1..=release + 1 {
        let mut system = with_list(0x80, 0);
        // Inject an already-issued receipt into the HALT window to exercise
        // a strobe/edge tie that ordinary arbitration cannot schedule.
        let grant = effect - 121;
        advance(&mut system, grant);
        tamper(&mut system, |m| {
            m.cpu = proposal(&[0x85, 8], 0);
            let proposal = m.cpu.proposal().unwrap();
            let slot = CpuSlot {
                grant,
                end: effect + 11,
                control: m.bus.control,
                decode: Decode::new(m.bus.control, 8, BusMaster::Sally, false),
                captured: None,
                wait: None,
            };
            m.cpu.grant(proposal.id, grant, slot.timing()).unwrap();
            m.board.slot = Some(slot);
        });
        let trace = collect(&mut system, release + 13);
        assert_eq!(
            trace.contains(&BoardEvent::Dli { at: release }),
            effect > release
        );
        assert!(
            !trace
                .iter()
                .any(|e| matches!(e, BoardEvent::CpuSample { lines, .. } if lines.nmi_low))
        );
    }
}
