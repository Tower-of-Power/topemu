// SPDX-License-Identifier: MPL-2.0
//! Synthetic ADR-0019 fixtures. Console divider, INT0 readback and TO3
//! wiring are single-source (ares) baseline checks, not silicon results.
use super::*;
use alloc::{vec, vec::Vec};
use top_state::{Put, Xxh64};
use top_tlcs900::{Data, Descriptor, Dma, Grant, Kind, Registers, Request, Scalars};

#[derive(Default)]
struct Wire(Vec<u8>);
impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}
fn restore<T: Pod>(src: &T, mut fresh: T) -> T {
    let mut wire = Wire::default();
    src.put(&mut wire);
    let mut bytes = wire.0.as_slice();
    fresh.get(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    fresh
}
fn reload(m: &mut Mcu) {
    let image = restore(m, Mcu::default());
    Mcu::validate(&image, &()).unwrap();
    *m = Mcu::default();
    m.load_scalars(&image);
}
fn rise(m: &mut Mcu) {
    m.timer_input(0, false);
    m.timer_input(0, true);
}
fn write(m: &mut Mcu, entries: &[(u8, u8)]) {
    for &(addr, v) in entries {
        m.write(addr, v);
    }
}
#[test]
fn priority_occurrences_and_external_sensitivity() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[(0x70, 0x66), (0x71, 0x67), (0x7b, 5), (0x38, 0x30)],
    );
    m.pin(Source::Int4, false);
    m.pin(Source::Int5, true);
    m.request(Source::Ad);
    assert_eq!(m.read(0x71), 0x88);
    let older = m.sample();
    assert_eq!((older.level, older.vector), (6, 0x30));
    m.pin(Source::Int5, true);
    assert_eq!(older, m.sample());
    m.write(0x71, 0x6f);
    m.pin(Source::Int5, false);
    m.pin(Source::Int5, true);
    assert_ne!(older.id, m.sample().id);
    assert_eq!(m.acknowledge(older), 0x28);
    assert!(m.pending(Source::Int5));
    m.write(0x7c, 0x1c);
    assert!(m.sample().dma);
    m.request(Source::Watchdog);
    m.pin(Source::Nmi, false);
    for v in [0x20, 0x24, 0x70, 0x30] {
        let o = m.sample();
        assert_eq!(o.vector, v);
        assert_eq!(m.acknowledge(o), v);
    }
    assert_eq!(m.sample(), Offer::NONE);
    m.pin(Source::Nmi, true);
    assert!(m.pending(Source::Nmi));
    m.write(0x48, 0x30);
    m.pin(Source::Int6, true);
    assert!(!m.pending(Source::Int6));
    m.pin(Source::Int6, false);
    m.pin(Source::Int7, true);
    assert_eq!(m.read(0x72), 0x88);
}
#[test]
fn held_alarm_and_software_clear() {
    let mut m = Mcu::default();
    m.write(0x7b, 6);
    m.write(0x70, 4);
    m.pin(Source::Int0, true);
    let o = m.sample();
    m.acknowledge(o);
    assert_eq!(m.sample(), o);
    m.write(0x70, 4);
    m.pin(Source::Int0, true);
    assert!(!m.int0_wake());
    m.pin(Source::Int0, false);
    m.pin(Source::Int0, true);
    assert!(m.int0_wake());
    m.pin(Source::Int0, false);
    assert!(!m.int0_wake());
}
#[test]
fn prescaler_taps_chains_and_zero_wrap() {
    for (mode, reg, source, t) in [
        (1, 0x22, Source::T0, 256),
        (2, 0x22, Source::T0, 1024),
        (3, 0x22, Source::T0, 4096),
        (12, 0x23, Source::T1, 65536),
    ] {
        let mut m = Mcu::default();
        write(&mut m, &[(reg, 1), (0x24, mode), (0x20, 0x83)]);
        m.advance_to(t - 1);
        assert!(!m.pending(source));
        m.write(0x80, 7);
        reload(&mut m);
        m.advance_to(t);
        assert!(m.pending(source));
    }
    let mut m = Mcu::default();
    write(&mut m, &[(0x22, 0), (0x23, 2), (0x20, 3)]);
    for n in 1..=512 {
        rise(&mut m);
        assert_eq!(m.pending(Source::T0), n % 256 == 0);
        assert_eq!(m.pending(Source::T1), n == 512);
        m.clear(Source::T0);
    }
    m.clear(Source::T1);
    write(&mut m, &[(0x20, 0), (0x24, 0x4c), (0x22, 2), (0x20, 3)]);
    rise(&mut m);
    rise(&mut m);
    assert!(!m.pending(Source::T1));
    m.write(0x23, 1);
    for _ in 0..256 {
        rise(&mut m);
    }
    assert_eq!(m.read(0x73), 0x80);
}
#[test]
fn ppg_pwm_buffers_and_ff1_capture() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[
            (0x24, 0x80),
            (0x22, 2),
            (0x23, 4),
            (0x29, 1),
            (0x22, 1),
            (0x25, 0xce),
            (0x38, 0x39),
            (0x20, 0x93),
        ],
    );
    for (i, expected) in [false, true, true, false, true].into_iter().enumerate() {
        m.advance_to(256 * (i as u64 + 1));
        rise(&mut m);
        assert_eq!(m.output(1), expected);
    }
    assert_eq!((m.read(0x34), m.read(0x36)), (5, 4));
    assert_eq!(m.read(0x73), 0x88);
    for (code, period) in [(1, 63), (2, 127), (3, 255)] {
        let mut m = Mcu::default();
        write(
            &mut m,
            &[(0x24, 0xc0 | code << 4), (0x22, 3), (0x25, 0xce), (0x20, 1)],
        );
        for n in 1..=period {
            rise(&mut m);
            assert_eq!(m.output(1), (3..period).contains(&n));
            assert_eq!(m.pending(Source::T0), n == period);
        }
    }
}
#[test]
fn wide_compare_buffer_and_paired_captures() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[
            (0x30, 1),
            (0x31, 0),
            (0x32, 3),
            (0x33, 0),
            (0x3a, 1),
            (0x30, 2),
            (0x31, 0),
            (0x38, 0x6d),
            (0x39, 0xcf),
            (0x48, 0x31),
            (0x49, 0x33),
            (0x20, 0xb0),
        ],
    );
    m.advance_to(256);
    assert!(m.output(4));
    m.timer_input(4, true);
    m.timer_input(6, true);
    assert!(m.output(6));
    m.advance_to(512);
    m.timer_input(5, true);
    m.timer_input(6, false);
    assert!(!m.output(6));
    for a in [0x34, 0x44] {
        assert_eq!((m.read(a), m.read(a + 2)), (1, 2));
    }
    m.advance_to(768);
    assert!(!m.output(4) && m.output(5));
    assert_eq!(m.read(0x75), 0x88);
    m.advance_to(1024);
    assert!(!m.output(4));
    m.advance_to(1280);
    assert!(m.output(4));
    m.write(0x48, 0);
    for _ in 0..256 {
        m.timer_input(6, true);
        m.timer_input(6, false);
    }
    m.write(0x48, 0);
    assert_eq!((m.read(0x44), m.read(0x45)), (5, 1));
}
#[test]
fn watchdog_periods_disable_and_expiry_beats_service() {
    for code in 0..4 {
        let t = 131_072 << (2 * code);
        for kick in [t - 1, t, t + 1] {
            let mut m = Mcu::default();
            m.write(0x6e, 0x82 | code << 5);
            m.advance_to(kick);
            m.write(0x6f, 0x4e);
            reload(&mut m);
            m.advance_to(t + 1);
            assert_eq!(m.take_reset(), kick >= t);
            assert!(!m.take_reset());
            assert_eq!(m.pending(Source::Watchdog), kick >= t);
        }
    }
    let mut m = Mcu::default();
    m.write(0x6f, 0xb1);
    m.write(0x6e, 0);
    assert_eq!(m.next_deadline(), Some(131_072));
    m.write(0x6f, 0xb1);
    assert_eq!(m.next_deadline(), None);
    m.advance_to(500_000);
    m.write(0x6e, 128);
    assert_eq!(m.next_deadline(), Some(631_072));
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Event {
    Grant(Request),
    Effect(Request, u64),
    Poll(u64, Offer),
    Ack(u64, Offer),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Default)]
struct Board {
    #[id(1)]
    m: Mcu,
    #[id(2)]
    ram: [u8; 32],
    #[id(3)]
    scroll: u8,
    #[id(4)]
    wait: bool,
    #[id(5)]
    retry: u8,
    #[id(6)]
    wait_release: u64,
    /// Unspecified-byte mask the board returns for reads at `$4000`.
    #[id(7)]
    unspecified: u8,
}
#[derive(Clone, Default)]
struct Port {
    b: Board,
    log: Vec<Event>,
    /// A source request stamped with its own tick. A poll at edge t sees
    /// it only when stamped strictly before t, as the board's pre-change
    /// sample does. A stamp at t lands right after that poll.
    inject: Option<(u64, Source)>,
}
impl Port {
    fn release(&mut self, due: impl Fn(u64) -> bool) {
        if let Some((_, source)) = self.inject.filter(|&(at, _)| due(at)) {
            self.inject = None;
            self.b.m.request(source);
        }
    }
}
impl MainBus for Port {
    fn mcu(&mut self) -> &mut Mcu {
        &mut self.b.m
    }
}
impl Bus for Port {
    fn descriptor(&self, a: u32) -> Descriptor {
        if self.b.wait && (a == 0x80 || a == 0x4000) {
            Descriptor::external(false, 2)
        } else {
            Descriptor::external(a > 255, 3)
        }
    }
    fn start(&mut self, r: Request, limit: u64) -> Grant {
        assert!(r.start < limit);
        if r.descriptor.external {
            match self.b.retry {
                0 => {
                    self.b.retry = 1;
                    return Grant::Posted;
                }
                1 => {
                    self.b.retry = 2;
                    return Grant::Open;
                }
                _ => {}
            }
        }
        self.log.push(Event::Grant(r));
        Grant::Granted {
            end: r.end()
                + if r.descriptor.external {
                    // Fixture samples WAIT one state before the provisional
                    // end. A release coincident with that sample is too late.
                    match self.b.wait_release {
                        0 => 76,
                        t if t >= r.end() - 4 => 4,
                        _ => 0,
                    }
                } else {
                    0
                },
        }
    }
    fn finish(&mut self, r: Request, end: u64, limit: u64) -> Option<Data> {
        assert!(end < limit);
        if self.b.retry == 2 {
            self.b.retry = 3;
            return None;
        }
        self.b.retry = 0;
        self.log.push(Event::Effect(r, end));
        let mut bytes = [0; 2];
        for i in 0..r.bytes {
            let a = r.address + u32::from(i);
            let v = r.value.to_le_bytes()[usize::from(i)];
            let slot = &mut bytes[usize::from(i)];
            match a {
                0x4000..=0x401f => {
                    let ram = &mut self.b.ram[(a & 31) as usize];
                    if r.write {
                        *ram = v;
                    } else {
                        *slot = *ram;
                    }
                }
                0x8034 if r.write => self.b.scroll = v,
                0..=255 if r.kind == Kind::Data => {
                    let addr = a.to_le_bytes()[0];
                    if r.write {
                        self.b.m.write(addr, v);
                    } else {
                        *slot = self.b.m.read(addr);
                    }
                }
                _ => {}
            }
        }
        Some(Data {
            value: u16::from_le_bytes(bytes),
            unspecified: if !r.write && r.address == 0x4000 {
                self.b.unspecified
            } else {
                0
            },
        })
    }
    fn sample(&mut self, t: u64) -> Offer {
        self.release(|at| at < t);
        let o = self.b.m.sample();
        self.log.push(Event::Poll(t, o));
        self.release(|at| at == t);
        o
    }
    fn int0_wake(&self, _: u64) -> bool {
        self.b.m.int0_wake()
    }
    fn gated_halt(&self) -> bool {
        self.b.m.gated_halt()
    }
    fn acknowledge(&mut self, o: Offer, t: u64) -> u8 {
        self.log.push(Event::Ack(t, o));
        self.b.m.acknowledge(o)
    }
}
#[derive(Clone)]
struct Rig {
    cpu: Cpu,
    port: Port,
}
fn channel(mode: u8, count: u16) -> Dma {
    Dma {
        source: 0x4000,
        destination: 0x8034,
        mode,
        count,
    }
}
impl Rig {
    fn new(code: &[u8], iff: u16, dma: Dma) -> Self {
        let regs = Registers {
            sr: 0x8800 | iff << 12,
            dma: [dma; 4],
            ..Registers::COLD
        };
        let mut cpu = Cpu::queued(regs, code).unwrap();
        cpu.set_gear(0);
        let mut port = Port::default();
        port.b.m.write(0x80, 0);
        port.b.ram[..4].copy_from_slice(&[4, 0x55, 0xaa, 0xfe]);
        Self { cpu, port }
    }
    fn m(&mut self) -> &mut Mcu {
        self.port.mcu()
    }
    fn reload(&mut self) {
        let key = self.cpu.continuation();
        let mut s = Scalars::COLD;
        self.cpu.save_scalars(&mut s);
        self.cpu = Cpu::default();
        self.cpu.restore(restore(&s, Scalars::COLD), key).unwrap();
        self.port.b = restore(&self.port.b, Board::default());
        self.port.b.m.validate_cpu(&self.cpu).unwrap();
    }
    fn digest(&self) -> u64 {
        let mut hash = Xxh64::new(0);
        let mut s = Scalars::COLD;
        self.cpu.save_scalars(&mut s);
        s.put(&mut hash);
        self.port.b.put(&mut hash);
        hash.finish()
    }
    fn next(&mut self, limit: u64) -> Stop {
        for _ in 0..256 {
            let s = advance(&mut self.cpu, &mut self.port, limit).unwrap();
            if s != Stop::Progress {
                return s;
            }
        }
        panic!("no progress")
    }
    fn at(&mut self, limit: u64, expected: Stop) {
        assert_eq!(self.next(limit), expected);
    }
    fn finish_unit(&mut self) {
        for _ in 0..128 {
            if !self.m().dma_active() {
                return;
            }
            let stop = advance(&mut self.cpu, &mut self.port, 1_000_000).unwrap();
            assert!(matches!(stop, Stop::Progress | Stop::Pending));
        }
        panic!("DMA timeout")
    }
    fn trigger(&mut self) {
        self.m().write(0x7c, 0x10);
        self.m().request(Source::T0);
        self.at(100, Stop::Retired);
        assert!(self.m().dma_active());
        assert!(!self.m().pending(Source::T0));
    }
}

// Vary the exclusive bound independently of the input script. Split
// restores every transition, including the unconsumed CPU boundaries.
fn replay(mut rig: Rig, mode: u8, end: u64) -> Rig {
    let mut limit = if mode == 0 {
        end
    } else {
        rig.cpu.resume_at().unwrap_or(0).saturating_sub(2)
    };
    let mut seed = 0x1234_5678u32;
    for _ in 0..4096 {
        let stop = advance(&mut rig.cpu, &mut rig.port, limit).unwrap();
        if mode != 0 {
            rig.reload();
        }
        if stop == Stop::Bound {
            if limit == end {
                return rig;
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            limit = (limit
                + if mode == 1 {
                    1
                } else {
                    1 + u64::from(seed >> 27)
                })
            .min(end);
        } else {
            assert!(matches!(
                stop,
                Stop::Progress
                    | Stop::Pending
                    | Stop::Boundary
                    | Stop::Entry
                    | Stop::Retired
                    | Stop::Standby
            ));
        }
    }
    panic!("script timeout");
}
fn compare(rig: &Rig, end: u64) -> Rig {
    let straight = replay(rig.clone(), 0, end);
    for mode in [1, 2] {
        let split = replay(rig.clone(), mode, end);
        assert_eq!(split.port.log, straight.port.log);
        assert_eq!(split.digest(), straight.digest());
    }
    straight
}
#[test]
fn dma_wait_and_restore_between_read_and_write() {
    let mut r = Rig::new(&[0; 4], 6, channel(8, 1));
    r.port.b.wait = true;
    r.m().write(0x79, 6);
    r.trigger();
    let straight = compare(&r, 200);
    for limit in [111, 112, 113, 119, 120, 121] {
        let mut split = r.clone();
        while split.next(limit) == Stop::Pending {}
        split.reload();
        let resumed = replay(split, 0, 200);
        assert_eq!(resumed.digest(), straight.digest());
        assert_eq!(resumed.port.log, straight.port.log);
    }
    let effects: Vec<_> = straight
        .port
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Effect(r, t) if r.kind == Kind::Data => Some((r.address, r.write, *t)),
            _ => None,
        })
        .collect();
    assert_eq!(effects, vec![(0x4000, false, 112), (0x8034, true, 120)]);
    assert_eq!(straight.port.b.scroll, 4);
    assert_eq!(straight.cpu.registers().dma[0].source, 0x4001);
    assert!(
        straight
            .port
            .log
            .iter()
            .any(|e| matches!(e,Event::Poll(124,o) if o.vector==0x74))
    );
    assert!(
        straight
            .port
            .log
            .iter()
            .any(|e| matches!(e,Event::Ack(_,o) if o.vector==0x74))
    );
}
#[test]
fn dma_address_modes_widths_and_counter_wrap() {
    for mode in [0, 4, 8, 12, 16, 20] {
        for size in 0..=if mode == 20 { 0 } else { 2 } {
            let mut d = channel(mode + size, 0);
            d.destination = 0x4010;
            let mut r = Rig::new(&[0; 4], 6, d);
            r.trigger();
            r.finish_unit();
            let after = r.cpu.registers().dma[0];
            assert_eq!(after.count, u16::MAX);
            assert!(!r.m().pending(Source::Tc0));
            let n = 1 << size;
            assert_eq!(
                after.source,
                match mode {
                    8 | 20 => 0x4000 + n,
                    12 => 0x4000 - n,
                    _ => 0x4000,
                }
            );
            assert_eq!(
                after.destination,
                match mode {
                    0 => 0x4010 + n,
                    4 => 0x4010 - n,
                    _ => 0x4010,
                }
            );
            assert_eq!(
                r.cpu.time(),
                8 + if mode == 20 {
                    20
                } else if size == 2 {
                    48
                } else {
                    32
                }
            );
            if mode == 20 {
                assert!(!r.port.log.iter().any(|e| matches!(e, Event::Grant(_))));
            } else {
                assert_eq!(r.port.b.ram[16], 4);
            }
        }
    }
}
#[test]
fn dma_odd_long_and_staged_gear() {
    let mut d = channel(2, 1);
    d.source += 1;
    d.destination = 0x80;
    let mut r = Rig::new(&[0; 4], 6, d);
    r.trigger();
    let r = compare(&r, 81);
    let beats: Vec<_> = r
        .port
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Effect(q, _) => Some((q.bytes, q.lanes, q.gear)),
            _ => None,
        })
        .collect();
    assert_eq!(
        beats,
        [
            (1, 2, 0),
            (2, 3, 0),
            (1, 1, 0),
            (1, 1, 0),
            (1, 1, 0),
            (1, 1, 0),
            (1, 1, 0)
        ]
    );
    assert_eq!(
        (r.cpu.gear(), r.cpu.anchor(), r.cpu.resume_at()),
        (5, 80, Some(208))
    );
}

#[test]
fn three_tick_pin_clear_output_and_ack_ties() {
    for event in 9..=11 {
        for cut in [0, 9, 10, 11] {
            let mut m = Mcu::default();
            write(&mut m, &[(0x22, 1), (0x38, 0x30), (0x71, 0x60)]);
            m.pin(Source::Int5, true);
            m.pin(Source::Int5, false);
            let old = m.sample();
            let mut seen = false;
            for t in 9..=11 {
                if cut == t {
                    reload(&mut m);
                }
                if t == 10 {
                    seen = m.z80_irq();
                }
                if t == event {
                    rise(&mut m);
                    m.request(Source::T2);
                    m.request(Source::Ad);
                    m.pin(Source::Int4, false);
                    m.write(0x25, 0x4c); // TO3 rises
                    m.write(0x25, 0x8c); // Fall cannot release the IRQ
                }
                if t == 10 {
                    m.write(0x20, 1);
                    m.write(0x74, 0);
                    m.write(0x70, 0);
                    m.write(0x71, 0xe0);
                    assert_eq!(m.acknowledge(old), 0x30);
                    m.clear_z80_irq();
                }
                if t == event {
                    m.pin(Source::Int5, true);
                }
            }
            assert_eq!(seen, event < 10);
            assert_eq!(m.z80_irq(), event > 10);
            for s in [Source::T0, Source::T2, Source::Ad, Source::Int4] {
                assert_eq!(m.pending(s), event > 10, "{s:?}");
            }
            assert_eq!(m.pending(Source::Int5), event >= 10);
            if event >= 10 {
                assert_ne!(m.sample().id, old.id);
            }
        }
    }
}
#[test]
fn retirement_and_dma_poll_see_pre_change_sources() {
    for source in [
        Source::T0,
        Source::Int4,
        Source::Int5,
        Source::Int0,
        Source::Nmi,
    ] {
        for t in 3..=5 {
            for dma in [false, true] {
                if dma && source != Source::T0 {
                    continue;
                }
                let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
                write(
                    r.m(),
                    &[
                        (0x7b, 4),
                        (0x70, 6),
                        (0x71, 0x66),
                        (0x73, 6),
                        (0x38, 0x30),
                        (0x22, 1),
                        (0x20, 1),
                    ],
                );
                if dma {
                    r.m().write(0x7c, 0x10);
                }
                r.at(t + 1, Stop::Bound); // sample at 4 precedes changes at 4
                match source {
                    Source::T0 => rise(r.m()),
                    Source::Nmi | Source::Int4 => r.m().pin(source, false),
                    _ => r.m().pin(source, true),
                }
                r.reload();
                r.at(9, Stop::Retired);
                assert_eq!(r.cpu.accepted().level != 0, t < 4);
                assert_eq!(r.m().dma_active(), dma && t < 4);
                if t >= 4 {
                    assert!(r.m().pending(source));
                }
            }
        }
    }
    let mut r = Rig::new(&[0; 4], 7, channel(0, 1));
    write(r.m(), &[(0x73, 6), (0x7c, 0x10)]);
    r.m().request(Source::T0);
    r.at(9, Stop::Retired);
    assert_eq!(r.cpu.accepted(), Offer::NONE);
    assert!(r.m().pending(Source::T0));
}
#[test]
fn dma_channel_order_shadow_and_fresh_request() {
    for duplicate in [false, true] {
        let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
        write(
            r.m(),
            &[
                (0x7c, 0x13),
                (0x7d, if duplicate { 0x13 } else { 0x10 }),
                (0x79, 0x66),
            ],
        );
        r.m().request(Source::T3);
        if !duplicate {
            r.m().request(Source::T0);
        }
        r.at(9, Stop::Retired);
        let id = r.cpu.accepted().id;
        assert_eq!(r.cpu.accepted().vector, 0x4c);
        if duplicate {
            r.m().request(Source::T3);
        }
        r.finish_unit();
        assert_eq!(r.cpu.registers().dma[0].count, 0);
        assert!(r.m().pending(Source::Tc0));
        assert_eq!(r.cpu.registers().dma[1].count, 1);
        r.reload(); // AfterDma, before consumption
        r.at(45, Stop::Boundary);
        assert!(r.cpu.accepted().dma);
        assert_ne!(r.cpu.accepted().id, id);
        r.finish_unit();
        assert_eq!(r.m().read(0x79), 0x88);
        r.at(81, Stop::Boundary);
        assert_eq!(r.cpu.accepted().vector, 0x74);
    }
}
#[test]
fn gear_strobe_and_halt_run_dma_at_off_grid_rise() {
    for t in [611, 612, 613] {
        let mut r = Rig::new(&[8, 0x80, 4, 5], 6, channel(0, 1));
        r.port.b.wait = true;
        r.m().write(0x7c, 0x10);
        let mut r = compare(&r, 485);
        assert_eq!((r.cpu.anchor(), r.cpu.time(), r.cpu.gear()), (100, 484, 4));
        assert!(r.cpu.halted());
        // The request carries its own tick, so each case differs from its
        // neighbour: t-1 precedes the poll at 612, t coincides with it and
        // t+1 follows it.
        r.port.inject = Some((t, Source::T0));
        let r = compare(&r, 741);
        assert_eq!(r.port.inject, None);
        let polls: Vec<_> = r
            .port
            .log
            .iter()
            .filter_map(|e| match e {
                Event::Poll(at, o) if (612..=740).contains(at) => Some((*at, o.dma)),
                _ => None,
            })
            .collect();
        // Only the t-1 request is seen by the first rising CLK. The other
        // two wait for the next one, and a started unit ends the polling.
        let expected: &[(u64, bool)] = if t == 611 {
            &[(612, true)]
        } else {
            &[(612, false), (740, true)]
        };
        assert_eq!(polls, expected);
        assert!(r.port.b.m.dma_active() && r.cpu.halted());
        // The unit starts at the poll that accepts it, then the CPU waits
        // out the setup states with no further poll.
        assert_eq!(r.cpu.time(), if t == 611 { 612 } else { 740 });
    }
}
#[test]
fn terminal_count_before_equal_after_cut_and_halt_wake() {
    for halted in [false, true] {
        for level in [5, 6] {
            let mut r = Rig::new(&[if halted { 5 } else { 0 }, 0, 0, 0], 6, channel(0, 1));
            r.m().write(0x79, level);
            if halted {
                r.at(25, Stop::Retired);
                r.m().write(0x7c, 0x10);
                r.m().request(Source::T0);
                r.at(33, Stop::Standby);
            } else {
                r.trigger();
            }
            let end = if halted { 64 } else { 40 };
            let poll = if halted { 72 } else { 44 };
            for cut in [end - 1, end, end + 1] {
                let mut split = r.clone();
                split.at(cut, Stop::Bound);
                assert_eq!(split.m().pending(Source::Tc0), cut > end);
                split.reload();
                split.at(poll, Stop::Bound);
                assert!(split.m().pending(Source::Tc0));
                assert_eq!(split.cpu.halted(), halted);
                split.reload();
                split.at(poll + 1, Stop::Boundary);
                assert_eq!(split.cpu.halted(), halted && level == 5);
                assert_eq!(
                    split.cpu.accepted().vector,
                    if level == 6 { 0x74 } else { 0 }
                );
            }
            compare(&r, poll + 1);
        }
    }
}
#[test]
fn idle_and_stop_restart_on_strictly_later_edge() {
    for (mode, warm) in [(8, 0), (4, 32768), (0x14, 131_072)] {
        for edge in [39, 40, 41] {
            for src in [Source::Int0, Source::Nmi] {
                for iff in [6, 7] {
                    let mut r = Rig::new(&[5, 0, 0, 0], iff, channel(0, 1));
                    write(
                        r.m(),
                        &[
                            (0x6e, 0x80 | mode),
                            (0x7b, 4),
                            (0x70, 6),
                            (0x20, 0x81),
                            (0x24, 1),
                            (0x22, 1),
                        ],
                    );
                    r.at(25, Stop::Retired);
                    r.reload(); // Gated
                    r.at(50, Stop::Pending);
                    r.m().advance_to(edge);
                    r.m().pin(src, src == Source::Int0);
                    r.port.b.m.settle_wake(&mut r.cpu, edge).unwrap();
                    let restart = warm + if edge == 39 { 40 } else { 44 };
                    assert_eq!(r.cpu.resume_at(), Some(restart));
                    compare(&r, restart + 1);
                    r.reload(); // Restart
                    r.at(restart, Stop::Bound);
                    assert!(r.cpu.halted());
                    r.m().advance_to(restart);
                    r.at(restart + 1, Stop::Boundary);
                    assert!(!r.cpu.halted());
                    assert_eq!(r.cpu.registers().pc, 1);
                    let vector = if iff == 7 && src == Source::Int0 {
                        0
                    } else {
                        src.vector()
                    };
                    assert_eq!(r.cpu.accepted().vector, vector);
                    assert_eq!(r.m().next_deadline(), Some(restart + 232));
                }
            }
        }
    }
}
#[test]
fn gated_dma_and_completion_cannot_wake() {
    for mode in [4, 8] {
        let mut r = Rig::new(&[5, 0, 0, 0], 6, channel(0, 1));
        write(
            r.m(),
            &[(0x6e, 0x80 | mode), (0x7c, 0x10), (0x79, 6), (0x7b, 4)],
        );
        r.m().request(Source::T0);
        r.m().request(Source::Tc0);
        r.at(25, Stop::Retired);
        r.port.b.m.settle_wake(&mut r.cpu, 30).unwrap();
        assert_eq!(r.cpu.resume_at(), None);
        assert!(!r.m().dma_active());
        r.at(99_999, Stop::Pending);
        r.m().pin(Source::Int0, true);
        r.port.b.m.settle_wake(&mut r.cpu, 40).unwrap();
        let restart = r.cpu.resume_at().unwrap();
        r.at(restart, Stop::Bound);
        assert!(r.m().pending(Source::T0));
        r.m().advance_to(restart);
        r.at(restart + 1, Stop::Boundary);
        assert!(r.m().dma_active());
    }
}

#[test]
fn reset_raster_two_channel_hblank_scroll() {
    let mut r = Rig::new(&[5, 0, 0, 0], 6, channel(0x10, 152));
    write(
        r.m(),
        &[
            (0x22, 1),
            (0x23, 2),
            (0x20, 3),
            (0x7c, 0x10),
            (0x7d, 0x11),
            (0x38, 0x30),
            (0x6e, 0),
            (0x6f, 0xb1),
        ],
    );
    r.at(25, Stop::Retired);
    let mut changes = 0;
    for line in 0..199 {
        let y = (152 + line) % 199;
        if y == 152 {
            r.m().pin(Source::Int4, false);
        }
        if y == 0 {
            r.m().pin(Source::Int4, true);
        }
        let start = 1030 * line;
        let end = start + 1030;
        if y < 151 || y == 198 {
            let fall = if y == 198 { start } else { start + 960 };
            r.m().advance_to(fall);
            r.m().timer_input(0, false);
        }
        while r.next(end + 1) == Stop::Standby {}
        r.m().advance_to(end);
        r.m().timer_input(0, true);
        if r.m().pending(Source::T0) {
            changes += 1;
            let old = r.port.b.scroll;
            let new = if changes % 2 == 1 { 3 } else { 7 };
            r.port.b.ram[0] = new;
            // Current line saw the old offset. Both transfers finish
            // before the following latch.
            assert_ne!(old, new);
            for _ in 0..2 {
                let stop = r.next(end + 100);
                assert!(matches!(stop, Stop::Standby | Stop::Boundary));
                if r.m().dma_active() {
                    r.finish_unit();
                }
            }
            assert_eq!(r.port.b.scroll, new);
        }
    }
    assert_eq!(changes, 152);
    assert_eq!(r.cpu.registers().dma[1].count, 76);
    assert!(r.m().pending(Source::Tc0));
    assert!(r.m().pending(Source::Int4));
    assert!(r.cpu.halted());
    assert_eq!(
        r.port
            .log
            .iter()
            .filter(|e| matches!(e,Event::Effect(q,_) if q.address==0x8034))
            .count(),
        228
    );
}

#[test]
fn dma_scroll_effect_against_latch() {
    let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
    r.trigger();
    let straight = compare(&r, 42);
    for latch in [39, 40, 41] {
        let mut split = r.clone();
        split.at(latch, Stop::Bound);
        assert_eq!(split.port.b.scroll, if latch > 40 { 4 } else { 0 });
        split.reload();
        split.at(42, Stop::Bound);
        assert_eq!(split.digest(), straight.digest());
        assert_eq!(split.port.log, straight.port.log);
    }
}
#[test]
fn timer_to3_and_out_ff_handshake() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[(0x26, 1), (0x27, 2), (0x28, 1), (0x20, 0x8c), (0x25, 0xfc)],
    );
    m.advance_to(511);
    assert!(!m.z80_irq());
    m.advance_to(512);
    assert!(m.z80_irq() && m.output(3));
    m.advance_to(1024);
    assert!(m.z80_irq() && !m.output(3));
    m.pin(Source::Int5, true);
    m.clear(Source::Int5);
    m.pin(Source::Int5, true);
    assert!(!m.pending(Source::Int5));
    m.clear_z80_irq();
    m.pin(Source::Int5, false);
    m.pin(Source::Int5, true);
    assert!(m.pending(Source::Int5) && !m.z80_irq());
}
#[test]
fn reserved_modes_and_corrupt_state_are_rejected() {
    let mut r = Rig::new(&[5, 0, 0, 0], 6, channel(0, 1));
    r.m().write(0x6e, 0x8c);
    assert_eq!(
        loop {
            let s = advance(&mut r.cpu, &mut r.port, 25);
            if s != Ok(Stop::Progress) {
                break s;
            }
        },
        Err(Fault::ReservedStandby)
    );
    let mut r = Rig::new(&[0; 4], 6, channel(3, 1));
    r.m().write(0x7c, 0x10);
    r.m().request(Source::T0);
    assert_eq!(
        loop {
            let s = advance(&mut r.cpu, &mut r.port, 9);
            if s != Ok(Stop::Progress) {
                break s;
            }
        },
        Err(Fault::ReservedDma(3))
    );
    // The fault is terminal: the CPU holds the accepted offer while the
    // MCU has no unit, a pair that cannot be restored as a healthy state.
    assert!(r.cpu.accepted().dma && !r.m().dma_active());
    assert_eq!(
        r.port.b.m.validate_cpu(&r.cpu),
        Err(StateError::InvalidScalar)
    );
    let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
    r.trigger();
    assert_eq!(
        r.m().validate_cpu(&Cpu::default()),
        Err(StateError::InvalidScalar)
    );
    r.m().irq.sampled_channel = 4;
    assert_eq!(Mcu::validate(r.m(), &()), Err(StateError::InvalidScalar));
}

#[test]
fn unspecified_dma_read_stops_once_and_never_repeats_the_read() {
    for mask in [1, 2, 3] {
        let mut r = Rig::new(&[0; 4], 6, channel(1, 1));
        r.port.b.unspecified = mask;
        r.port.b.scroll = 0xff;
        r.port.b.ram[..2].copy_from_slice(&[0x34, 0x12]);
        r.trigger();
        let stop = loop {
            match advance(&mut r.cpu, &mut r.port, 1_000_000) {
                Ok(Stop::Progress | Stop::Pending) => {}
                other => break other,
            }
        };
        assert_eq!(stop, Ok(Stop::Unspecified));
        let reads = |r: &Rig| {
            r.port
                .log
                .iter()
                .filter(|e| matches!(e, Event::Effect(q, _) if !q.write && q.address == 0x4000))
                .count()
        };
        assert_eq!(reads(&r), 1);
        // Even if a board resumed, the unit is consistent, does not run
        // the finished beat again, and keeps only the specified bytes.
        assert!(r.m().dma_active());
        assert!(r.m().unit.valid());
        r.reload();
        r.finish_unit();
        assert_eq!(reads(&r), 1);
        let kept = u16::from_le_bytes([
            if mask & 1 == 0 { 0x34 } else { 0 },
            if mask & 2 == 0 { 0x12 } else { 0 },
        ]);
        assert_eq!(r.port.b.scroll, kept.to_le_bytes()[0]);
    }
}
#[test]
fn masked_int0_has_a_wake_path_even_with_dma() {
    let mut r = Rig::new(&[5, 0, 0, 0], 6, channel(0, 1));
    write(r.m(), &[(0x70, 1), (0x7b, 4), (0x7c, 0x10)]);
    r.at(25, Stop::Retired);
    r.m().pin(Source::Int0, true);
    r.m().request(Source::T0);
    r.at(33, Stop::Standby);
    assert!(r.m().dma_active());
    assert!(!r.cpu.halted());
    assert!(r.m().pending(Source::Int0));
    r.finish_unit();
    assert_eq!(r.cpu.resume_at(), Some(68));
}
#[test]
fn sampled_route_and_reassertion_survive_a_late_clear() {
    let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
    r.m().write(0x7d, 0x10);
    r.m().request(Source::T0);
    r.at(5, Stop::Bound);
    let id = r.cpu.poll().1.id;
    r.m().write(0x73, 0);
    r.m().write(0x7c, 0x10);
    r.m().request(Source::T0);
    r.reload();
    r.at(9, Stop::Retired);
    assert_ne!(r.m().irq.id(Source::T0), id);
    assert!(r.m().pending(Source::T0));
    r.finish_unit();
    assert_eq!(r.cpu.registers().dma[1].count, 0);
    r.at(45, Stop::Boundary);
    assert!(r.m().dma_active());
    assert_ne!(r.cpu.accepted().id, id);
    assert!(!r.m().pending(Source::T0));
}
#[test]
fn wait_release_against_hold_sample_and_gear_before_start() {
    for release in [31, 32, 33] {
        let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
        r.port.b.wait = true;
        r.port.b.wait_release = release;
        r.trigger();
        let end = if release == 31 { 44 } else { 48 };
        let r = compare(&r, end + 1);
        assert_eq!(r.cpu.time(), end);
        assert_eq!(r.port.b.scroll, 4);
    }
    // The strobe lands before, on and after the edge that ends the span
    // already charged at the old rate (retires at tick 8).
    for strobe in [7, 8, 9] {
        let mut r = Rig::new(&[0; 4], 6, channel(0, 1));
        match strobe {
            // Still inside the span: the CPU has not retired yet.
            7 => {
                r.at(8, Stop::Bound);
                assert!(r.cpu.time() < 8);
                r.m().write(0x80, 4);
                r.at(9, Stop::Retired);
            }
            // On the retiring edge: the span just ended, no new one began.
            8 => {
                r.at(9, Stop::Retired);
                r.m().write(0x80, 4);
            }
            // After the next span started at the old rate.
            _ => {
                r.at(9, Stop::Retired);
                r.at(10, Stop::Bound);
                r.m().write(0x80, 4);
            }
        }
        let end = if strobe > 8 { 16 } else { 136 };
        r.at(end + 1, Stop::Retired);
        assert_eq!(r.cpu.time(), end);
        assert_eq!(r.cpu.anchor(), if strobe > 8 { 16 } else { 8 });
    }
}
#[test]
fn alarm_disarm_and_power_gate_ties() {
    // Timing substitutes for the later RTC and Power owners.
    for event in 9..=11 {
        let mut m = Mcu::default();
        m.write(0x7b, 4);
        let mut armed = true;
        let mut gate = false;
        for t in 9..=11 {
            if t == 10 {
                if gate {
                    m.pin(Source::Nmi, false);
                }
                if armed {
                    m.pin(Source::Int0, true);
                }
            }
            if t == event {
                armed = false;
                gate = true;
                m.pin(Source::Int0, false);
            }
            reload(&mut m);
        }
        assert_eq!(m.pending(Source::Nmi), event < 10);
        assert_eq!(m.pending(Source::Int0), event >= 10);
    }
}

// MCU §12, U-1315. Console durations are single-source (ares).
#[test]
fn battery_conversion_and_result_read_strobes() {
    for (mode, period) in [(0, 320), (8, 640)] {
        let mut m = Mcu::default();
        write(&mut m, &[(0x70, 0x50), (0x6d, mode | 4)]);
        assert_eq!(m.read(0x6d), mode | 0x40);
        m.advance_to(period - 1);
        m.write(0x80, 0);
        reload(&mut m);
        assert!(!m.pending(Source::Ad));
        m.advance_to(period);
        assert_eq!(m.read(0x6d), mode | 0x80);
        let sample = u16::from_le_bytes([m.read(0x60), m.read(0x61)]);
        assert_eq!((sample >> 6, sample & 63), (1023, 63));
        assert_eq!((m.sample().vector, m.sample().level), (0x70, 5));
        m.commit_read(0x60);
        assert_eq!(m.read(0x6d), mode);
        m.commit_read(0x63);
        assert!(m.pending(Source::Ad));
        m.commit_read(0x61);
        assert!(!m.pending(Source::Ad));
    }
}

#[test]
fn scan_repeats_until_cancelled_and_only_requests_at_sequence_end() {
    let mut m = Mcu::default();
    m.write(0x6d, 0x37);
    for channel in 0..4u8 {
        m.advance_to(320 * (1 + u64::from(channel)));
        assert_eq!(m.read(0x61 + 2 * channel), 255);
        assert_eq!(m.pending(Source::Ad), channel == 3);
    }
    assert_eq!(m.read(0x6d), 0xf3);
    m.commit_read(0x63);
    m.write(0x6d, 0x13);
    m.advance_to(2559);
    assert!(!m.pending(Source::Ad));
    m.advance_to(2560);
    assert_eq!(m.read(0x6d), 0x93);
    assert!(m.pending(Source::Ad));
}

// U-1320. No RX or external clock, CTS0 high. Internal UART timing
// uses the provisional console fc, including across gear changes.
#[test]
fn disconnected_serial_and_local_transmit() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[
            (0x20, 128),
            (0x52, 0x69),
            (0x53, 5),
            (0x50, 0x55),
            (0x55, 1),
            (0x56, 0x20),
            (0x54, 0xaa),
        ],
    );
    m.advance_to(10_000);
    assert_eq!((m.read(0x50), m.read(0x54)), (0, 0));
    assert_eq!((m.read(0x77), m.read(0x78)), (0, 0));
    m.write(0x52, 0x29);
    m.write(0x80, 0);
    m.advance_to(15_759);
    reload(&mut m);
    assert!(!m.pending(Source::Tx0));
    m.advance_to(15_760);
    assert_eq!(m.read(0x77), 128);
    m.request(Source::Rx0);
    m.commit_read(0x54);
    assert_eq!(m.read(0x77), 136);
    m.commit_read(0x50);
    assert_eq!(m.read(0x77), 128);
    assert!(!m.pending(Source::Rx1));
}

#[test]
fn serial_counts_timer_matches_even_with_t2_pending() {
    let mut m = Mcu::default();
    write(
        &mut m,
        &[(0x26, 1), (0x28, 1), (0x20, 0x84), (0x56, 8), (0x54, 0x55)],
    );
    let stop = 256 * 16 * 9;
    m.advance_to(stop - 1);
    assert!(m.pending(Source::T2));
    assert!(!m.pending(Source::Tx1));
    m.advance_to(stop);
    assert!(m.pending(Source::Tx1));
}
