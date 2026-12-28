// SPDX-License-Identifier: MPL-2.0
//! Interrupt controller and timer unit. The expected values come from the
//! tables and descriptions of the ST40 system manual (crate reference 5) and,
//! for the order of equal levels, from table 19.5 of the SH7750 manual (2).
use top_sh7750::cpu::Cpu;
use top_sh7750::exception::Interrupt;
use top_sh7750::intc::{Intc, Request};
use top_sh7750::peripherals::intc::{
    ICR, ICR_IRLM, ICR_MAI, ICR_NMIB, ICR_NMIE, ICR_NMIL, IPRA, IPRB, IPRC,
};
use top_sh7750::peripherals::tmu::{
    TCNT0, TCOR0, TCPR2, TCR_ICPF, TCR_UNF, TCR_UNIE, TCR0, TOCR, TSTR,
};
use top_sh7750::regs::sr;
use top_sh7750::tmu::Tmu;

const STRIDE: u32 = 0x0C;
const UNF: u32 = TCR_UNF as u32;
const UNIE: u32 = TCR_UNIE as u32;
const ICPF: u32 = TCR_ICPF as u32;

fn open_cpu() -> Cpu {
    let mut cpu = Cpu::power_on();
    cpu.regs.set_sr(sr::MD);
    cpu
}

fn request(code: u32, level: u32) -> Request {
    Request { code, level }
}

#[test]
fn intc_registers() {
    let mut intc = Intc::new();
    assert_eq!(intc.read(ICR), Some(0x8000));
    assert!(intc.write(ICR, 0xFFFF));
    assert_eq!(
        intc.read(ICR),
        Some(ICR_NMIL | ICR_MAI | ICR_NMIB | ICR_NMIE | ICR_IRLM)
    );
    for (register, kept) in [(IPRA, 0xFFFF), (IPRB, 0xFFF0), (IPRC, 0xFFFF)] {
        assert_eq!(intc.read(register), Some(0));
        assert!(intc.write(register, 0xFFFF));
        assert_eq!(intc.read(register), Some(kept));
    }
    assert_eq!(intc.read(IPRC + 4), None);
    assert!(!intc.write(IPRC + 4, 0));
    intc.set_nmi_pin(false);
    intc.reset();
    assert_eq!((intc.read(ICR), intc.read(IPRA)), (Some(0), Some(0)));
}

#[test]
fn every_source_has_its_field_and_code() {
    use Interrupt as I;
    let table: [(I, u32, u32, u32); 25] = [
        (I::Tuni0, 0x400, IPRA, 12),
        (I::Tuni1, 0x420, IPRA, 8),
        (I::Tuni2, 0x440, IPRA, 4),
        (I::Ticpi2, 0x460, IPRA, 4),
        (I::RtcAti, 0x480, IPRA, 0),
        (I::RtcPri, 0x4A0, IPRA, 0),
        (I::RtcCui, 0x4C0, IPRA, 0),
        (I::SciEri, 0x4E0, IPRB, 4),
        (I::SciRxi, 0x500, IPRB, 4),
        (I::SciTxi, 0x520, IPRB, 4),
        (I::SciTei, 0x540, IPRB, 4),
        (I::WdtIti, 0x560, IPRB, 12),
        (I::RefRcmi, 0x580, IPRB, 8),
        (I::RefRovi, 0x5A0, IPRB, 8),
        (I::Hudi, 0x600, IPRC, 0),
        (I::Gpio, 0x620, IPRC, 12),
        (I::Dmte0, 0x640, IPRC, 8),
        (I::Dmte1, 0x660, IPRC, 8),
        (I::Dmte2, 0x680, IPRC, 8),
        (I::Dmte3, 0x6A0, IPRC, 8),
        (I::Dmae, 0x6C0, IPRC, 8),
        (I::ScifEri, 0x700, IPRC, 4),
        (I::ScifRxi, 0x720, IPRC, 4),
        (I::ScifBri, 0x740, IPRC, 4),
        (I::ScifTxi, 0x760, IPRC, 4),
    ];
    for (source, code, register, shift) in table {
        let mut intc = Intc::new();
        intc.set_source(source, true);
        assert_eq!(intc.request(), None, "{source:?} at level 0");
        // Every other field at 15 must not matter.
        for other in [IPRA, IPRB, IPRC] {
            let mask = if other == register { 0xF << shift } else { 0 };
            assert!(intc.write(other, !mask));
        }
        assert_eq!(intc.request(), None, "{source:?} uses another field");
        assert!(intc.write(register, 6 << shift));
        assert_eq!(intc.request(), Some(request(code, 6)), "{source:?}");
        intc.set_source(source, false);
        assert_eq!(intc.request(), None);
    }
}

#[test]
fn equal_levels_and_higher_levels() {
    let mut intc = Intc::new();
    for register in [IPRA, IPRB, IPRC] {
        intc.write(register, 0x5555);
    }
    // The documented order, last one first: each new source takes over.
    for source in [
        Interrupt::RefRovi,
        Interrupt::RefRcmi,
        Interrupt::WdtIti,
        Interrupt::ScifTxi,
        Interrupt::ScifEri,
        Interrupt::SciEri,
        Interrupt::RtcCui,
        Interrupt::RtcAti,
        Interrupt::Ticpi2,
        Interrupt::Tuni2,
        Interrupt::Tuni1,
        Interrupt::Tuni0,
        Interrupt::Dmae,
        Interrupt::Dmte3,
        Interrupt::Dmte0,
        Interrupt::Gpio,
        Interrupt::Hudi,
    ] {
        intc.set_source(source, true);
        assert_eq!(
            intc.request(),
            Some(request(source.code(), 5)),
            "{source:?}"
        );
    }
    intc.set_irl(10);
    assert_eq!(intc.request(), Some(request(0x340, 5)));
    // A higher level wins over the order.
    intc.write(IPRB, 0x6000);
    assert_eq!(intc.request(), Some(request(0x560, 6)));
}

#[test]
fn irl_pins() {
    let mut intc = Intc::new();
    for pins in 0..15 {
        intc.set_irl(pins);
        assert_eq!(
            intc.request(),
            Some(request(0x200 + 0x20 * pins, 15 - pins))
        );
    }
    intc.set_irl(15);
    assert_eq!(intc.request(), None);

    intc.write(ICR, ICR_IRLM);
    assert_eq!(intc.request(), None);
    for (pins, code, level) in [
        (0b0111, 0x360, 4),
        (0b0011, 0x300, 7),
        (0b0001, 0x2A0, 10),
        (0b0000, 0x240, 13),
    ] {
        intc.set_irl(pins);
        assert_eq!(intc.request(), Some(request(code, level)));
    }
}

#[test]
fn withdrawing_the_last_module_request_leaves_the_pins() {
    for mode in [0, ICR_IRLM] {
        let mut intc = Intc::new();
        intc.write(ICR, mode);
        for pins in 0..16 {
            intc.set_irl(pins);
            // A pending source at priority zero makes the controller
            // arbitrate all groups but cannot change the winner.
            intc.write(IPRA, 0);
            intc.set_source(Interrupt::Tuni0, true);
            let expected = intc.request();
            intc.write(IPRA, 0xF000);
            intc.set_source(Interrupt::Tuni0, false);
            assert_eq!(intc.request(), expected, "mode {mode}, pins {pins}");
        }
    }
}

#[test]
fn acceptance_follows_the_mask() {
    let (mut cpu, mut intc) = (open_cpu(), Intc::new());
    intc.write(IPRA, 0x7000);
    intc.set_source(Interrupt::Tuni0, true);
    cpu.regs.set_sr(sr::MD | (7 << sr::IMASK_SHIFT));
    assert_eq!(intc.offer(&mut cpu), None);
    cpu.regs.set_sr(sr::MD | (6 << sr::IMASK_SHIFT));
    assert_eq!(intc.offer(&mut cpu), Some(0x400));
    assert_eq!(cpu.intevt, 0x400);
    // The request is a level; BL holds it now and it comes back later.
    assert_eq!(intc.offer(&mut cpu), None);
    cpu.regs.set_sr(sr::MD);
    assert_eq!(intc.offer(&mut cpu), Some(0x400));
}

#[test]
fn nmi_edges_and_blocks() {
    let (mut cpu, mut intc) = (open_cpu(), Intc::new());
    intc.set_irl(0);
    // Falling edge; it wins over level 15.
    intc.set_nmi_pin(false);
    assert!(intc.nmi_pending());
    assert_eq!(intc.offer(&mut cpu), Some(0x1C0));
    assert!(!intc.nmi_pending());
    intc.set_nmi_pin(true);
    assert!(!intc.nmi_pending());

    // Rising edge, held by BL until NMIB lets it through; NMIB clears.
    intc.write(ICR, ICR_NMIE);
    intc.set_nmi_pin(false);
    assert!(!intc.nmi_pending());
    intc.set_nmi_pin(true);
    assert_eq!(intc.offer(&mut cpu), None);
    assert!(intc.nmi_pending());
    intc.write(ICR, ICR_NMIE | ICR_NMIB);
    assert_eq!(intc.offer(&mut cpu), Some(0x1C0));
    assert_eq!(intc.read(ICR), Some(ICR_NMIL | ICR_NMIE));

    // MAI masks everything else while the pin is low.
    intc.write(ICR, ICR_MAI | ICR_NMIE);
    assert!(intc.request().is_some());
    intc.set_nmi_pin(false);
    assert_eq!(intc.request(), None);
}

#[test]
fn timer_registers() {
    let mut tmu = Tmu::new();
    assert_eq!((tmu.read(TOCR), tmu.read(TSTR)), (Some(0), Some(0)));
    for n in 0..3 {
        let base = n * STRIDE;
        assert_eq!(tmu.read(TCOR0 + base), Some(0xFFFF_FFFF));
        assert_eq!(tmu.read(TCNT0 + base), Some(0xFFFF_FFFF));
        assert_eq!(tmu.read(TCR0 + base), Some(0));
        // Writing ones sets no flag.
        assert!(tmu.write(TCR0 + base, 0xFFFF));
        let kept = if n == 2 { 0xFF } else { 0x3F };
        assert_eq!(tmu.read(TCR0 + base), Some(kept));
    }
    assert!(tmu.write(TOCR, 0xFF) && tmu.write(TSTR, 0xFF) && tmu.write(TCPR2, 5));
    assert_eq!((tmu.read(TOCR), tmu.read(TSTR)), (Some(1), Some(7)));
    assert_eq!(tmu.read(TCPR2), Some(0));
    assert_eq!(tmu.read(TCPR2 + 4), None);
    tmu.reset();
    assert_eq!((tmu.read(TSTR), tmu.read(TCR0)), (Some(0), Some(0)));
}

#[test]
fn underflow_reload_and_interrupt() {
    let (mut tmu, mut intc) = (Tmu::new(), Intc::new());
    intc.write(IPRA, 0x1230);
    let base = STRIDE;
    tmu.write(TCOR0 + base, 9);
    tmu.write(TCNT0 + base, 2);
    tmu.write(TCR0 + base, UNIE); // Divide by 4.
    assert_eq!(tmu.clocks_to_event(), None);
    tmu.write(TSTR, 1 << 1);
    assert_eq!(tmu.clocks_to_event(), Some(12));
    tmu.advance(11);
    tmu.drive(&mut intc);
    assert_eq!((tmu.read(TCNT0 + base), intc.request()), (Some(0), None));
    tmu.advance(1);
    tmu.drive(&mut intc);
    assert_eq!(tmu.read(TCNT0 + base), Some(9));
    assert_eq!(intc.request(), Some(request(0x420, 2)));
    // The flag is set already: nothing new to wait for until it clears.
    assert_eq!(tmu.clocks_to_event(), None);
    tmu.write(TCR0 + base, UNIE | UNF);
    assert_eq!(tmu.read(TCR0 + base), Some(UNIE | UNF));
    tmu.write(TCR0 + base, UNIE);
    tmu.drive(&mut intc);
    assert_eq!(intc.request(), None);
    // The period is TCOR + 1 counts.
    assert_eq!(tmu.clocks_to_event(), Some(40));
    tmu.advance(40 * 7 + 4);
    assert_eq!(tmu.read(TCNT0 + base), Some(8));
    // The other channels stood still.
    assert_eq!(tmu.read(TCNT0), Some(0xFFFF_FFFF));
}

#[test]
fn dividers_and_split_advances() {
    for (tpsc, divider) in [(0, 4), (1, 16), (2, 64), (3, 256), (4, 1024)] {
        let mut whole = Tmu::new();
        whole.write(TCOR0, 4);
        whole.write(TCNT0, 4);
        whole.write(TCR0, tpsc);
        whole.write(TSTR, 1);
        let mut split = whole;
        whole.advance(divider * 13);
        assert_eq!(whole.read(TCNT0), Some(1), "divider {divider}");
        // The same time in uneven pieces gives the same state.
        let mut left = divider * 13;
        while left > 0 {
            let part = left.min(37);
            split.advance(part);
            left -= part;
        }
        assert_eq!(split, whole);
    }
    // The reserved and the other clocks do not follow the peripheral clock.
    for tpsc in [5, 6, 7] {
        let mut tmu = Tmu::new();
        tmu.write(TCR0, tpsc);
        tmu.write(TSTR, 1);
        tmu.advance(1 << 20);
        assert_eq!(tmu.read(TCNT0), Some(0xFFFF_FFFF));
    }
}

#[test]
fn longest_and_shortest_reload() {
    let mut tmu = Tmu::new();
    tmu.write(TSTR, 1);
    tmu.write(TCNT0, 0);
    tmu.advance(4);
    assert_eq!(tmu.read(TCNT0), Some(0xFFFF_FFFF));
    tmu.write(TCOR0, 0);
    tmu.write(TCNT0, 0);
    tmu.advance(4000);
    assert_eq!(tmu.read(TCNT0), Some(0));
    assert_eq!(tmu.read(TCR0), Some(UNF));
}

#[test]
fn rtc_clock_pin_and_capture() {
    let (mut tmu, mut intc) = (Tmu::new(), Intc::new());
    let two = 2 * STRIDE;
    tmu.write(TCR0, 6);
    tmu.write(TCR0 + STRIDE, 7 | (1 << 3)); // TCLK, falling edges.
    tmu.write(TCR0 + two, 0b1101_0000); // Capture with interrupt, both edges.
    tmu.write(TSTR, 7);
    tmu.rtc_clock();
    assert_eq!(tmu.read(TCNT0), Some(0xFFFF_FFFE));
    tmu.advance(4);
    tmu.set_tclk(false);
    assert_eq!(tmu.read(TCNT0 + STRIDE), Some(0xFFFF_FFFE));
    assert_eq!(tmu.read(TCPR2), Some(0xFFFF_FFFE));
    intc.write(IPRA, 0x0010);
    tmu.drive(&mut intc);
    assert_eq!(intc.request(), Some(request(0x460, 1)));
    // The flag blocks a second capture; a rising edge does not count.
    tmu.advance(4);
    tmu.set_tclk(true);
    assert_eq!(tmu.read(TCPR2), Some(0xFFFF_FFFE));
    assert_eq!(tmu.read(TCNT0 + STRIDE), Some(0xFFFF_FFFE));
    assert_eq!(tmu.read(TCR0 + two), Some(0b1101_0000 | ICPF));
    // As an output the pin has no effect.
    tmu.write(TCR0 + two, 0b1101_0000);
    tmu.write(TOCR, 1);
    tmu.set_tclk(false);
    assert_eq!(tmu.read(TCPR2), Some(0xFFFF_FFFE));
}
