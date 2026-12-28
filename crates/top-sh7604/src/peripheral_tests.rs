// SPDX-License-Identifier: MPL-2.0
use crate::{
    ProcessorRequest, ProcessorTime, dma::Dma, peripherals::PeripheralState, serial::Sci, ubc::Ubc,
};
use top_bus::{Access, Bus, Cycle, CycleKind, CycleStatus, Finish, Limit, SampleAt, Size};

// Default width when seeding whole registers in device fixtures.
pub(crate) const fn fixture_size(offset: u32, write: bool) -> Size {
    match offset {
        0x100.. => Size::Long,
        0x60..=0x69 | 0xe0..=0xe5 => Size::Word,
        0x80 | 0x82 if write => Size::Word,
        _ => Size::Byte,
    }
}

fn io(p: &mut PeripheralState, addr: u32, w: bool, v: u32) -> u32 {
    p.access(
        0xffff_fe00 + addr,
        fixture_size(addr, w),
        w,
        v,
        false,
        [0x8000_0001, 0xabcd],
    )
    .unwrap()
}

#[test]
fn bsc_width_and_wait_views_follow_keyed_writes_and_reset() {
    let mut p = PeripheralState::POWER;
    assert_eq!((p.bcr2(), p.wcr()), (0x00fc, 0xaaff));
    io(&mut p, 0x1e4, true, 0x0054);
    io(&mut p, 0x1e8, true, 0x1234);
    assert_eq!((p.bcr2(), p.wcr()), (0x00fc, 0xaaff));
    io(&mut p, 0x1e4, true, 0xa55a_0054);
    io(&mut p, 0x1e8, true, 0xa55a_1234);
    p.reset(true);
    assert_eq!((p.bcr2(), p.wcr()), (0x0054, 0x1234));
    p.reset(false);
    assert_eq!((p.bcr2(), p.wcr()), (0x00fc, 0xaaff));
}

#[test]
fn manual_divu_busy_and_overflow_deadlines() {
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x100, true, 3);
    io(&mut p, 0x104, true, 16);
    assert_eq!(p.next_edge(), 39 * 7);
    p.advance(38 * 7, false);
    assert_eq!(p.stalled(0xffff_ff04), 1);
    p.advance(39 * 7, false);
    assert_eq!(
        (io(&mut p, 0x110, false, 0), io(&mut p, 0x114, false, 0)),
        (1, 5)
    );
    io(&mut p, 0x100, true, 0);
    io(&mut p, 0x108, true, 2);
    io(&mut p, 0x10c, true, 0x75);
    io(&mut p, 0xe2, true, 0x8000);
    io(&mut p, 0x104, true, 1);
    assert_eq!(p.next_edge(), 45 * 7);
    p.advance(45 * 7, false);
    assert_eq!(p.irq(8), (8, 68));
    assert_eq!(p.irq(6), (8, 0x75));
    assert_eq!(io(&mut p, 0x108, false, 0), 3);
}
#[test]
fn hypothesis_divu_negative_remainders_and_partial() {
    for floor in [false, true] {
        let mut p = PeripheralState::POWER;
        p.access(0xffff_ff00, Size::Long, true, 3, floor, [0; 2]);
        p.access(0xffff_ff04, Size::Long, true, 0xffff_fff8, floor, [0; 2]);
        p.advance(39 * 7, false);
        let expected = if floor {
            (0xffff_fffd, 1)
        } else {
            (0xffff_fffe, 0xffff_fffe)
        };
        assert_eq!(
            (io(&mut p, 0x114, false, 0), io(&mut p, 0x110, false, 0)),
            expected
        );
        io(&mut p, 0x108, true, 2);
        io(&mut p, 0x100, true, 0);
        io(&mut p, 0x104, true, 1);
        p.advance(45 * 7, false);
        assert_eq!(io(&mut p, 0x110, false, 0), 0x8000_0001);
        assert_eq!(io(&mut p, 0x104, false, 0), 0xabcd);
    }
}

#[test]
fn divu_result_aliases_share_operands_single_source_ares_u0536() {
    // Completed-result equality is consensus. Direct operand aliases follow
    // ares; the mirrored window follows the retained U-0536 contract.
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x120, true, 7);
    io(&mut p, 0x124, true, 100);
    for offset in 0..64 {
        assert_eq!(p.stalled(0xffff_ff00 + offset), 39);
    }
    assert_eq!(p.stalled(0xffff_ff40), 0);
    p.advance(39 * 7, false);
    for (offset, value) in [
        (0x104, 14),
        (0x110, 2),
        (0x114, 14),
        (0x118, 2),
        (0x11c, 14),
    ] {
        assert_eq!(io(&mut p, offset, false, 0), value);
        assert_eq!(io(&mut p, offset + 0x20, false, 0), value);
    }
    io(&mut p, 0x130, true, 1);
    assert_eq!(io(&mut p, 0x138, false, 0), 1, "high operand aliases");
    io(&mut p, 0x138, true, 0);
    assert_eq!(io(&mut p, 0x110, false, 0), 0);
    assert_eq!(p.stalled(0xffff_ff14), 0, "high write does not start");
    io(&mut p, 0x13c, true, 16);
    assert_eq!(p.stalled(0xffff_ff14), 39, "low alias starts 64/32");
    p.advance(78 * 7, false);
    assert_eq!(io(&mut p, 0x110, false, 0), 2);
    assert_eq!(io(&mut p, 0x13c, false, 0), 2);
    io(&mut p, 0x120, true, 0x1_0000);
    io(&mut p, 0x118, true, 1);
    io(&mut p, 0x134, true, 0);
    assert_eq!(p.stalled(0xffff_ff3c), 39);
    p.advance(117 * 7, false);
    assert_eq!(io(&mut p, 0x138, false, 0), 0);
    assert_eq!(io(&mut p, 0x11c, false, 0), 0x1_0000);
}

#[test]
fn divu_overflow_results_are_aliased_single_source_ares_u0536() {
    for enable in [0, 2] {
        let mut p = PeripheralState::POWER;
        io(&mut p, 0x108, true, enable);
        io(&mut p, 0x11c, true, 1); // Zero divisor, existing U-0046 partial policy.
        assert_eq!(p.stalled(0xffff_ff38), 6);
        p.advance(6 * 7, false);
        let results = [io(&mut p, 0x110, false, 0), io(&mut p, 0x114, false, 0)];
        assert_eq!(io(&mut p, 0x118, false, 0), results[0]);
        assert_eq!(io(&mut p, 0x13c, false, 0), results[1]);
        assert_eq!(io(&mut p, 0x128, false, 0), 1 | enable);
    }
}
#[test]
fn manual_timer_compare_temp_capture_and_flag_handshake() {
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x14, true, 0);
    io(&mut p, 0x15, true, 2);
    io(&mut p, 0x11, true, 1);
    io(&mut p, 0x10, true, 9);
    io(&mut p, 0x60, true, 0x700);
    io(&mut p, 0x66, true, 33);
    assert_eq!(p.next_edge(), 168);
    p.advance(168, false);
    assert_eq!(p.irq(0).0, 0);
    p.advance(182, false);
    assert_eq!(p.irq(0), (7, 33));
    io(&mut p, 0x11, true, 1);
    assert_eq!(io(&mut p, 0x11, false, 0), 9);
    io(&mut p, 0x11, true, 1);
    assert_eq!(p.irq(0).0, 0);
    io(&mut p, 0x16, true, 3);
    p.frt.external_rising();
    p.frt.capture_edge(false);
    assert_eq!(io(&mut p, 0x18, false, 0), 0);
    assert_eq!(io(&mut p, 0x19, false, 0), 1);
}
#[test]
fn interval_irq_acknowledgement_without_a_wtcsr_read() {
    for ack in [0xa518, 0xa538] {
        let mut p = PeripheralState::POWER;
        io(&mut p, 0xe2, true, 0x70);
        io(&mut p, 0xe4, true, 0x4300);
        io(&mut p, 0x80, true, 0xa538);
        io(&mut p, 0x80, true, 0x5aff);
        p.advance(14, false);
        assert_eq!(p.irq(0), (7, 0x43));
        io(&mut p, 0x80, true, 0xa438); // wrong control key
        assert_eq!(p.irq(0), (7, 0x43));
        io(&mut p, 0x80, true, 0xa5b8); // writing OVF=1 preserves it
        assert_eq!(p.irq(0), (7, 0x43));

        io(&mut p, 0x80, true, ack);
        assert_eq!(p.irq(0).0, 0);
        assert_eq!(io(&mut p, 0x80, false, 0), ack & 0xff);
        io(&mut p, 0x80, true, ack | 0x80);
        assert_eq!(p.irq(0).0, 0);
        io(&mut p, 0x80, true, 0xa538);
        io(&mut p, 0x80, true, 0x5aff);
        p.advance(28, false);
        assert_eq!(p.irq(0), (7, 0x43));
    }
}

#[test]
fn watchdog_mode_keeps_the_read_requirement_for_a_pending_interval_flag() {
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x80, true, 0xa538);
    io(&mut p, 0x80, true, 0x5aff);
    p.advance(14, false);
    io(&mut p, 0x80, true, 0xa598); // stop with OVF preserved
    io(&mut p, 0x80, true, 0xa5d8); // switch modes while stopped
    io(&mut p, 0x80, true, 0xa558);
    assert_eq!(io(&mut p, 0x80, false, 0), 0xd8);
    io(&mut p, 0x80, true, 0xa558);
    assert_eq!(io(&mut p, 0x80, false, 0), 0x58);
}

#[test]
fn watchdog_overflow_acknowledgement_requires_a_rstcsr_read() {
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x80, true, 0xa578);
    io(&mut p, 0x80, true, 0x5aff);
    p.advance(14, false);
    assert_eq!(io(&mut p, 0x80, false, 0), 0x18);
    io(&mut p, 0x82, true, 0xa500);
    assert_eq!(io(&mut p, 0x83, false, 0), 0x9f);
    io(&mut p, 0x82, true, 0xa500);
    assert_eq!(io(&mut p, 0x83, false, 0), 0x1f);
}

#[test]
fn manual_keyed_watchdog_and_bus_control() {
    let mut p = PeripheralState::POWER;
    assert_eq!(io(&mut p, 0x80, false, 0), 0x18);
    io(&mut p, 0x80, true, 0x5aff);
    io(&mut p, 0x80, true, 0xa520);
    p.advance(14, false);
    assert_eq!(io(&mut p, 0x80, false, 0), 0xb8);
    assert_eq!(io(&mut p, 0x81, false, 0), 0);
    io(&mut p, 0x80, true, 0xa520);
    assert_eq!(io(&mut p, 0x80, false, 0), 0x38);
    io(&mut p, 0x1e4, true, 0x1234);
    assert_eq!(io(&mut p, 0x1e6, false, 0), 0xfc);
    io(&mut p, 0x1e4, true, 0xa55a_1234);
    p.reset(true);
    assert_eq!(io(&mut p, 0x1e6, false, 0), 0x1234);
    p.reset(false);
    assert_eq!(io(&mut p, 0x1e6, false, 0), 0xfc);
}
#[test]
fn manual_serial_link_lsb_first_and_receive_overrun() {
    let mut tx = Sci::POWER;
    let mut rx = Sci::POWER;
    tx.access(0, true, 128);
    rx.access(0, true, 128);
    rx.access(2, true, 18);
    tx.access(2, true, 34);
    for word in [0x83, 0x42] {
        tx.access(3, true, word);
        let status = tx.access(4, false, 0);
        tx.access(4, true, status & !128);
        for _ in 0..8 {
            rx.external_clock(tx.txd());
            tx.external_clock(false);
        }
        assert_eq!(tx.access(4, false, 0) & 0x84, 0x84);
    }
    assert_eq!(rx.access(5, false, 0), 0x83);
    assert_eq!(rx.access(4, false, 0) & 0x60, 0x60);
}
#[test]
fn manual_break_conditions_and_sequential_comparators() {
    let mut u = Ubc::POWER;
    u.access(0x40, Size::Long, true, 0x100);
    u.access(0x48, Size::Long, true, 0x56);
    u.access(0x60, Size::Long, true, 0x200);
    u.access(0x68, Size::Long, true, 0x6b);
    u.access(0x70, Size::Long, true, 0x1234);
    u.access(0x78, Size::Long, true, 0x18);
    assert!(!u.compare(
        0x200,
        CycleKind::Write,
        Size::Long,
        crate::ubc::Sample::Transfer(0x1234),
        false,
        false
    ));
    assert!(!u.compare(
        0x100,
        CycleKind::Fetch,
        Size::Word,
        crate::ubc::Sample::Transfer(0),
        false,
        false
    ));
    assert!(!u.compare(
        0x200,
        CycleKind::Read,
        Size::Long,
        crate::ubc::Sample::Transfer(0x1234),
        false,
        false
    ));
    assert!(u.compare(
        0x200,
        CycleKind::Write,
        Size::Long,
        crate::ubc::Sample::Transfer(0x1234),
        false,
        false
    ));
}
struct DmaBus {
    abandoned: Option<(u8, u64)>,
    defer: bool,
    requests: [Option<ProcessorRequest>; 8],
    len: usize,
}
impl Bus<ProcessorTime> for DmaBus {
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, n: u16) -> u32 {
        u32::from(n)
    }
    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.abandoned = Some((master, at));
        at
    }
    fn finish(&mut self, _: u8, _: u32) -> Finish {
        Finish::Pending
    }
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.requests[self.len] = Some(*r);
        self.len += 1;
        if self.defer {
            return Access::Granted(top_bus::Timing {
                grant: r.request.edge,
                effect: Some(r.request.edge + 7),
                end: Some(r.request.edge + 14),
                sample: SampleAt::None,
            });
        }
        Access::Done(Cycle {
            grant: r.request.edge,
            effect: r.request.edge,
            end: r.request.edge + 7,
            sample: SampleAt::None,
            data: r.addr,
            status: CycleStatus::Ok,
        })
    }
}
#[test]
fn manual_short_final_dma_block_four_reads_two_writes() {
    let mut d = Dma::POWER;
    for (addr, val) in [
        (0x80, 0x100),
        (0x84, 0x200),
        (0x88, 2),
        (0x8c, 0x4ce5),
        (0xb0, 1),
    ] {
        d.access(0xffff_ff00 + addr, true, val);
    }
    let mut bus = DmaBus {
        abandoned: None,
        defer: false,
        requests: [None; 8],
        len: 0,
    };
    let limit = Limit {
        steps: 32,
        until: 1000,
    };
    let mut ubc = Ubc::POWER;
    ubc.access(0x60, Size::Long, true, 0x204);
    ubc.access(0x68, Size::Long, true, 0xab); // peripheral, data write, long
    ubc.access(0x70, Size::Long, true, 0x104);
    ubc.access(0x78, Size::Long, true, 8);
    d.sample_dreq(0, true, 0);
    d.run(
        &mut bus,
        2,
        [false; 2],
        Limit {
            until: 21,
            steps: 32,
        },
        &mut ubc,
        0,
    );
    assert_eq!(bus.len, 0);
    d.now = 21;
    d.run(&mut bus, 2, [false; 2], limit, &mut ubc, 0);
    assert!(!d.take_break(20));
    assert!(d.take_break(d.now));
    assert!(!d.take_break(d.now));
    assert_eq!(bus.len, 6);
    for (i, addr) in [256, 260, 264, 268, 512, 516].into_iter().enumerate() {
        let r = bus.requests[i].unwrap();
        assert_eq!(r.addr, addr);
        assert_eq!(r.kind.is_write(), i >= 4);
        if i >= 4 {
            assert_eq!(r.data, addr - 256);
        }
    }
    assert_eq!(d.access(0xffff_ff80, false, 0), Some(272));
    assert_eq!(d.access(0xffff_ff88, false, 0), Some(0));
    assert_eq!(d.irq(), Some(0));
}

#[test]
fn dma_reset_revokes_the_master_and_preserves_retry_identity() {
    let mut p = PeripheralState::POWER;
    let mut bus = DmaBus {
        requests: [None; 8],
        len: 0,
        defer: true,
        abandoned: None,
    };
    for pass in 0..3 {
        for (off, value) in [
            (0x80, 256),
            (0x84, 512),
            (0x88, 1),
            (0x8c, 0x201),
            (0xb0, 1),
        ] {
            p.dma.access(0xffff_ff00 + off, true, value);
        }
        let limit = Limit {
            steps: 1,
            until: 1000,
        };
        p.dma.run(&mut bus, 7, [false; 2], limit, &mut p.ubc, 0);
        let req = bus.requests[pass].unwrap();
        assert_eq!(req.seq, u32::try_from(pass).unwrap() + 1);
        p.dma.abandon(&mut bus, 42);
        assert_eq!(bus.abandoned.take(), Some((7, 42)));
        if pass == 0 {
            p.reset(false);
        } else {
            io(&mut p, 0x91, true, 0x80);
            p.enter_sleep();
        }
    }
}

#[test]
fn manual_frt_write_contention() {
    // H figs. 11.14–16. OCRA=0 after reset software programs its low byte.
    let mut p = PeripheralState::POWER;
    io(&mut p, 0x15, true, 0);
    io(&mut p, 0x11, true, 1);
    assert!(!p.finish_frt_write(8 * 7, 0xffff_fe13));
    assert_eq!(io(&mut p, 0x11, false, 0), 9);
    assert_eq!(io(&mut p, 0x12, false, 0), 0);
    assert_eq!(io(&mut p, 0x13, false, 0), 0);
    io(&mut p, 0x11, true, 1);
    assert!(p.finish_frt_write(16 * 7, 0xffff_fe15));
    io(&mut p, 0x15, true, 1);
    assert_eq!(io(&mut p, 0x11, false, 0), 1);
    io(&mut p, 0x12, false, 0);
    assert_eq!(io(&mut p, 0x13, false, 0), 1);
    p.advance(24 * 7, false);
    assert_eq!(io(&mut p, 0x11, false, 0), 9);
}

#[test]
fn intc_words_and_independent_big_endian_bytes_share_the_same_register() {
    let mut p = PeripheralState::POWER;
    for (offset, initial, changed) in [
        (0x60, 0xab00, 0x3400),
        (0x62, 0x1234, 0x5678),
        (0x64, 0x2345, 0x6756),
        (0x66, 0x3456, 0x7654),
        (0x68, 0x5600, 0x2300),
        (0xe0, 0x0100, 0x0001),
        (0xe2, 0xabc0, 0xdef0),
        (0xe4, 0x1234, 0x5678),
    ] {
        io(&mut p, offset, true, initial);
        assert_eq!(io(&mut p, offset, false, 0), initial);
        let addr = 0xffff_fe00 + offset;
        let mut byte = |lane, write, value| {
            p.access(addr + lane, Size::Byte, write, value, false, [0; 2])
                .unwrap()
        };
        assert_eq!(byte(0, false, 0), initial >> 8);
        assert_eq!(byte(1, false, 0), initial & 255);
        byte(1, true, changed & 255);
        assert_eq!(byte(0, false, 0), initial >> 8);
        byte(0, true, changed >> 8);
        assert_eq!(io(&mut p, offset, false, 0), changed);
    }
    assert!(p.external_vectors());
    assert!(!p.nmi_rising());
}

#[test]
fn divu_control_words_and_ubc_halves_preserve_the_other_lane() {
    let mut p = PeripheralState::POWER;
    for (offset, bits) in [(0x108, 2), (0x10c, 0x62), (0x128, 2), (0x12c, 0x47)] {
        let base = 0xffff_fe00 + offset;
        io(&mut p, offset, true, bits);
        assert_eq!(p.access(base, Size::Word, false, 0, false, [0; 2]), Some(0));
        p.access(base, Size::Word, true, 0, false, [0; 2]);
        assert_eq!(
            p.access(base + 2, Size::Word, false, 0, false, [0; 2]),
            Some(bits)
        );
        p.access(base + 2, Size::Word, true, 0, false, [0; 2]);
        assert_eq!(io(&mut p, offset, false, 0), 0);
    }
    for offset in [0x140, 0x144, 0x160, 0x164, 0x170, 0x174] {
        let base = 0xffff_fe00 + offset;
        io(&mut p, offset, true, 0x1234_5678);
        assert_eq!(
            p.access(base, Size::Word, false, 0, false, [0; 2]),
            Some(0x1234)
        );
        assert_eq!(
            p.access(base + 2, Size::Word, false, 0, false, [0; 2]),
            Some(0x5678)
        );
        p.access(base, Size::Word, true, 0xabcd, false, [0; 2]);
        assert_eq!(io(&mut p, offset, false, 0), 0xabcd_5678);
        p.access(base + 2, Size::Word, true, 0x9abc, false, [0; 2]);
        assert_eq!(io(&mut p, offset, false, 0), 0xabcd_9abc);
    }
}
