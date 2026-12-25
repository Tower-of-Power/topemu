// SPDX-License-Identifier: MPL-2.0
//! Clock generator, watchdog, real-time clock, bus controller and port. The
//! expected values come from chapters 9 to 11, 13 and 18 of the SH7750 hardware
//! manual (crate reference 2).
use top_sh7750::bsc::Bsc;
use top_sh7750::cpg::{Block, Cpg, Overflow, Ratios, Reset, SleepMode};
use top_sh7750::intc::Intc;
use top_sh7750::peripherals::bsc::{
    BCR1, BCR2, GPIOIC, MCR, PCR, PCTRA, PCTRB, PDTRA, PDTRB, RFCR, RTCNT, RTCOR, RTCSR, SDMR2,
    SDMR3, WCR1, WCR2, WCR3,
};
use top_sh7750::peripherals::cpg::{FRQCR, STBCR, STBCR2, WTCNT, WTCSR};
use top_sh7750::peripherals::intc::{IPRA, IPRB, IPRC};
use top_sh7750::peripherals::rtc::{
    R64CNT, RCR1, RCR2, RDAYAR, RDAYCNT, RHRAR, RHRCNT, RMINAR, RMINCNT, RMONCNT, RSECAR, RSECCNT,
    RWKCNT, RYRCNT,
};
use top_sh7750::port::Port;
use top_sh7750::rtc::{CRYSTAL_HZ, Rtc};

/// An interrupt controller that lets every source through.
fn intc() -> Intc {
    let mut intc = Intc::new();
    for register in [IPRA, IPRB, IPRC] {
        intc.write(register, 0xFFFF);
    }
    intc
}

fn code(intc: &Intc) -> Option<u32> {
    intc.request().map(|request| request.code)
}

// Clock generator and watchdog.

#[test]
fn clock_modes_and_ratios() {
    // Table 10.3 (1), with the clocks as multiples of the input over four.
    for (mode, frqcr, pll, [cpu, bus, peripheral]) in [
        (0, 0x0E1A, 24, [24, 6, 6]),
        (1, 0x0E23, 24, [24, 4, 4]),
        (2, 0x0E13, 12, [12, 4, 2]),
        (3, 0x0E13, 24, [24, 8, 4]),
        (4, 0x0E0A, 12, [12, 6, 3]),
        (5, 0x0E0A, 24, [24, 12, 6]),
    ] {
        let cpg = Cpg::new(mode);
        assert_eq!(cpg.read(FRQCR), Some(frqcr));
        let ratios = Ratios {
            cpu: pll / cpu,
            bus: pll / bus,
            peripheral: pll / peripheral,
        };
        assert_eq!(cpg.ratios(), Some(ratios), "mode {mode}");
    }
    // Rows of table 10.4, as dividers.
    for (frqcr, cpu, bus, peripheral) in [
        (0x008, 1, 2, 2),
        (0x00C, 1, 2, 8),
        (0x011, 1, 3, 3),
        (0x023, 1, 6, 6),
        (0x05A, 2, 4, 4),
        (0x0A3, 3, 6, 6),
        (0x0EC, 4, 8, 8),
    ] {
        let mut cpg = Cpg::new(5);
        cpg.write(FRQCR, 0x0E00 | frqcr);
        let ratios = Ratios {
            cpu,
            bus,
            peripheral,
        };
        assert_eq!(cpg.ratios(), Some(ratios), "FRQCR {frqcr:03X}");
    }
    let mut cpg = Cpg::new(5);
    for prohibited in [0x0E0D, 0x0E0F, 0x0E32, 0x0F8A] {
        cpg.write(FRQCR, prohibited);
        assert_eq!(cpg.ratios(), None);
    }
}

#[test]
fn power_down_registers() {
    let mut cpg = Cpg::new(5);
    assert_eq!(cpg.sleep_mode(), SleepMode::Sleep);
    cpg.write(STBCR2, 0xFF);
    assert_eq!(cpg.read(STBCR2), Some(0xC0));
    assert_eq!(cpg.sleep_mode(), SleepMode::DeepSleep);
    cpg.write(STBCR, 0x80);
    assert_eq!(cpg.sleep_mode(), SleepMode::Standby);
    let blocks = [Block::Sci, Block::Rtc, Block::Tmu, Block::Scif, Block::Dmac];
    for (bit, block) in blocks.into_iter().enumerate() {
        cpg.write(STBCR, 1 << bit);
        for other in blocks {
            assert_eq!(cpg.clocked(other), other != block);
        }
    }
    cpg.reset(Reset::Manual);
    assert_eq!(cpg.read(STBCR), Some(0x10));
    cpg.reset(Reset::WatchdogPowerOn);
    assert_eq!((cpg.read(STBCR), cpg.read(STBCR2)), (Some(0), Some(0)));
    assert_eq!(cpg.read(WTCSR + 0x100), None);
    assert!(!cpg.write(WTCSR + 0x100, 0));
}

#[test]
fn watchdog_periods() {
    // Table of WTCSR: microseconds at 200 MHz, rounded by the manual.
    for (cks, micros) in [41, 82, 164, 328, 656, 1310, 2620, 5250]
        .into_iter()
        .enumerate()
    {
        let mut cpg = Cpg::new(5);
        assert_eq!(cpg.clocks_to_event(), None);
        cpg.write(WTCSR, 0xA580 | u16::try_from(cks).unwrap());
        let clocks = cpg.clocks_to_event().unwrap();
        assert!((clocks / 200).abs_diff(micros) * 200 <= micros.max(200));
        assert_eq!(cpg.advance(clocks - 1), None);
        assert_eq!(cpg.read(WTCNT), Some(0xFF));
        assert_eq!(cpg.clocks_to_event(), Some(1));
        assert_eq!(cpg.advance(1), Some(Overflow::Interval));
        assert_eq!(cpg.read(WTCNT), Some(0));
    }
}

#[test]
fn watchdog_keys_and_modes() {
    let mut cpg = Cpg::new(5);
    for bad in [0x0012, 0xA512] {
        assert!(cpg.write(WTCNT, bad));
        assert_eq!(cpg.read(WTCNT), Some(0));
    }
    assert!(cpg.write(WTCSR, 0x5A87));
    assert_eq!(cpg.read(WTCSR), Some(0));

    // Interval timer: a flag and an interrupt that stay until cleared.
    let mut intc = intc();
    cpg.write(WTCNT, 0x5AFF);
    cpg.write(WTCSR, 0xA580);
    assert_eq!(cpg.advance(32), Some(Overflow::Interval));
    assert_eq!(cpg.read(WTCSR), Some(0x88));
    cpg.drive(&mut intc);
    assert_eq!(code(&intc), Some(0x560));
    cpg.write(WTCSR, 0xA580);
    cpg.drive(&mut intc);
    assert_eq!(code(&intc), None);
    // The count goes on.
    cpg.advance(64);
    assert_eq!(cpg.read(WTCNT), Some(2));

    // Watchdog: a reset of the chosen kind; the registers survive it.
    for (wtcsr, reset) in [(0xA5C0, Reset::WatchdogPowerOn), (0xA5E0, Reset::Manual)] {
        cpg.write(STBCR, 3);
        cpg.write(WTCSR, wtcsr);
        cpg.write(WTCNT, 0x5AFF);
        assert_eq!(cpg.advance(32), Some(Overflow::Reset(reset)));
        cpg.reset(reset);
        assert_eq!(cpg.read(WTCSR), Some(wtcsr & 0xFF | 0x10));
        cpg.drive(&mut intc);
        assert_eq!(code(&intc), None);
    }
    cpg.reset(Reset::PowerOn);
    assert_eq!(cpg, Cpg::new(5));
}

#[test]
fn clock_changes_wait_on_the_watchdog() {
    // CPU and peripheral ratios change at once (§10.5.5).
    let mut cpg = Cpg::new(5);
    cpg.write(WTCNT, 0x5AF0);
    cpg.write(FRQCR, 0x0E4B);
    assert!(!cpg.settling());
    // The bus ratio with PLL circuit 2 on waits for one overflow (§10.5.3).
    cpg.write(FRQCR, 0x0E53);
    assert!(cpg.settling());
    assert_eq!(cpg.clocks_to_event(), Some(16 * 32));
    assert_eq!(cpg.advance(16 * 32), Some(Overflow::Settled));
    assert!(!cpg.settling());
    assert_eq!((cpg.read(WTCNT), cpg.read(WTCSR)), (Some(0), Some(0)));
    assert_eq!(cpg.clocks_to_event(), None);
    // With PLL circuit 2 off it is immediate (§10.5.4).
    cpg.write(FRQCR, 0x0C53);
    cpg.write(FRQCR, 0x0C4B);
    assert!(!cpg.settling());
    // PLL circuit 1 waits once with circuit 2 off and twice with it on, from
    // the same start value (§10.5.1, §10.5.2).
    for (off, on, waits) in [(0x080A, 0x0C0A, 1), (0x0A0A, 0x0E0A, 2)] {
        let mut cpg = Cpg::new(5);
        cpg.write(FRQCR, off);
        cpg.write(WTCNT, 0x5AFE);
        cpg.write(FRQCR, on);
        for left in (0..waits).rev() {
            assert!(cpg.settling());
            assert_eq!(cpg.clocks_to_event(), Some(64));
            let event = cpg.advance(64);
            assert_eq!(event, (left == 0).then_some(Overflow::Settled));
        }
        assert!(!cpg.settling());
    }
    // Leaving standby (§10.9.1).
    cpg.write(WTCNT, 0x5AFF);
    cpg.wake();
    assert_eq!(cpg.advance(32), Some(Overflow::Settled));
    assert_eq!(cpg.read(WTCSR), Some(0));
}

// Real-time clock.

fn set_time(rtc: &mut Rtc, date: [u16; 3], weekday: u16, time: [u16; 3]) {
    // §11.3.1 (a): stop and reset the divider, set, start.
    rtc.write(RCR2, 0x0A);
    for (register, value) in [RYRCNT, RMONCNT, RDAYCNT].into_iter().zip(date) {
        rtc.write(register, value);
    }
    rtc.write(RWKCNT, weekday);
    for (register, value) in [RHRCNT, RMINCNT, RSECCNT].into_iter().zip(time) {
        rtc.write(register, value);
    }
    rtc.write(RCR2, 0x09);
}

fn time(rtc: &Rtc) -> ([u16; 3], u16, [u16; 3]) {
    let read = |register| rtc.read(register).unwrap();
    (
        [RYRCNT, RMONCNT, RDAYCNT].map(read),
        read(RWKCNT),
        [RHRCNT, RMINCNT, RSECCNT].map(read),
    )
}

#[test]
fn rtc_masks_and_resets() {
    let mut rtc = Rtc::new();
    assert_eq!((rtc.read(RCR1), rtc.read(RCR2)), (Some(0), Some(9)));
    rtc.write(RCR2, 0x08);
    for (register, mask) in [
        (RSECCNT, 0x7F),
        (RMINCNT, 0x7F),
        (RHRCNT, 0x3F),
        (RWKCNT, 0x07),
        (RDAYCNT, 0x3F),
        (RMONCNT, 0x1F),
        (RYRCNT, 0xFFFF),
        (RSECAR, 0xFF),
        (RHRAR, 0xBF),
        (RDAYAR, 0xBF),
    ] {
        assert!(rtc.write(register, 0xFFFF));
        assert_eq!(rtc.read(register), Some(mask), "{register:08X}");
    }
    assert!(rtc.write(R64CNT, 0xFF));
    assert_eq!(rtc.read(R64CNT), Some(0));
    assert_eq!(rtc.read(RCR2 + 4), None);
    assert!(!rtc.write(RCR2 + 4, 0));

    rtc.write(RCR1, 0x18);
    rtc.write(RCR2, 0x70);
    rtc.manual_reset();
    // RTCEN and START survive a manual reset; the enables do not.
    assert_eq!(rtc.read(RCR1).unwrap() & 0x18, 0);
    assert_eq!(rtc.read(RCR2).unwrap() & 0x7F, 0);
    assert_eq!(rtc.read(RSECAR), Some(0xFF));
    rtc.reset();
    assert_eq!(rtc.read(RCR2).unwrap() & 0x7F, 9);
    assert_eq!(rtc.read(RSECAR), Some(0x7F));
    assert_eq!(rtc.read(RHRCNT), Some(0x3F));
}

#[test]
fn calendar_carries() {
    let midnight = [0x23, 0x59, 0x59];
    for (date, weekday, next, next_weekday) in [
        ([0x1999, 0x12, 0x31], 5, [0x2000, 0x01, 0x01], 6),
        ([0x2000, 0x02, 0x28], 1, [0x2000, 0x02, 0x29], 2),
        ([0x1900, 0x02, 0x28], 3, [0x1900, 0x03, 0x01], 4),
        ([0x2100, 0x02, 0x28], 0, [0x2100, 0x03, 0x01], 1),
        ([0x1996, 0x02, 0x28], 3, [0x1996, 0x02, 0x29], 4),
        ([0x1998, 0x02, 0x28], 6, [0x1998, 0x03, 0x01], 0),
        ([0x1998, 0x04, 0x30], 4, [0x1998, 0x05, 0x01], 5),
        ([0x1998, 0x09, 0x30], 3, [0x1998, 0x10, 0x01], 4),
        ([0x1998, 0x07, 0x30], 4, [0x1998, 0x07, 0x31], 5),
        ([0x9999, 0x12, 0x31], 5, [0x0000, 0x01, 0x01], 6),
    ] {
        let mut rtc = Rtc::new();
        set_time(&mut rtc, date, weekday, midnight);
        rtc.advance(CRYSTAL_HZ);
        assert_eq!(time(&rtc), (next, next_weekday, [0; 3]), "{date:04X?}");
    }
    // Digits carry inside a field.
    let mut rtc = Rtc::new();
    let date = [0x1998, 0x11, 0x27];
    set_time(&mut rtc, date, 5, [0x09, 0x59, 0x59]);
    rtc.advance(CRYSTAL_HZ);
    assert_eq!(time(&rtc), (date, 5, [0x10, 0, 0]));
    rtc.advance(20 * CRYSTAL_HZ);
    assert_eq!(time(&rtc), (date, 5, [0x10, 0, 0x20]));
}

#[test]
fn divider_and_carry_flag() {
    let mut rtc = Rtc::new();
    set_time(&mut rtc, [0x1998, 0x11, 0x27], 5, [0; 3]);
    // Bit 0 is the 64 Hz stage, so it changes 128 times a second.
    rtc.advance(CRYSTAL_HZ / 128 - 1);
    assert_eq!(rtc.read(R64CNT), Some(0));
    rtc.advance(1);
    assert_eq!(rtc.read(R64CNT), Some(1));
    // The second counts on the rise of the 1 Hz bit.
    rtc.advance(CRYSTAL_HZ / 2 - CRYSTAL_HZ / 128 - 1);
    assert_eq!((rtc.read(R64CNT), rtc.read(RSECCNT)), (Some(0x3F), Some(0)));
    assert_eq!(rtc.read(RCR1), Some(0));
    rtc.advance(1);
    assert_eq!((rtc.read(R64CNT), rtc.read(RSECCNT)), (Some(0x40), Some(1)));
    assert_eq!(rtc.read(RCR1), Some(0x80));
    // Zero clears CF and one sets it; one does not set AF.
    rtc.write(RCR1, 0x00);
    assert_eq!(rtc.read(RCR1), Some(0));
    rtc.write(RCR1, 0x81);
    assert_eq!(rtc.read(RCR1), Some(0x80));

    // START stops the calendar and not the divider; RTCEN stops both.
    rtc.write(RCR2, 0x08);
    rtc.advance(CRYSTAL_HZ + CRYSTAL_HZ / 128);
    assert_eq!((rtc.read(R64CNT), rtc.read(RSECCNT)), (Some(0x41), Some(1)));
    rtc.write(RCR2, 0x01);
    assert_eq!(rtc.advance(CRYSTAL_HZ), 0);
    assert_eq!((rtc.read(R64CNT), rtc.read(RSECCNT)), (Some(0x41), Some(1)));
    // The output clock is 16.384 kHz, whatever the steps are.
    rtc.write(RCR2, 0x0B);
    assert_eq!(rtc.read(RCR2), Some(0x09));
    assert_eq!(rtc.read(R64CNT), Some(0));
    let cycles: u32 = (0..CRYSTAL_HZ / 8)
        .map(|_| rtc.advance(8 - 1) + rtc.advance(1))
        .sum();
    assert_eq!(cycles, 16_384);
}

#[test]
fn thirty_second_adjustment() {
    for (second, minute) in [(0x29, 0x58), (0x30, 0x59)] {
        let mut rtc = Rtc::new();
        set_time(&mut rtc, [0x1998, 0x11, 0x27], 5, [0x10, 0x58, second]);
        rtc.advance(1000);
        rtc.write(RCR2, 0x0D);
        assert_eq!(rtc.read(RCR2), Some(0x09));
        assert_eq!(rtc.read(R64CNT), Some(0));
        assert_eq!(time(&rtc).2, [0x10, minute, 0]);
    }
}

#[test]
fn rtc_interrupts() {
    let mut intc = intc();
    let mut rtc = Rtc::new();
    set_time(&mut rtc, [0x1998, 0x11, 0x27], 5, [0x07, 0x29, 0x58]);
    // Without an enabled field there is no alarm.
    rtc.write(RCR1, 0x08);
    assert_eq!(rtc.read(RCR1), Some(0x08));
    // Half past seven, on any day.
    rtc.write(RMINAR, 0xB0);
    rtc.write(RHRAR, 0x87);
    rtc.write(RSECAR, 0x15);
    assert_eq!(rtc.clocks_to_event(), Some(CRYSTAL_HZ / 2));
    rtc.advance(CRYSTAL_HZ / 2);
    rtc.drive(&mut intc);
    assert_eq!(code(&intc), None);
    rtc.advance(CRYSTAL_HZ);
    rtc.drive(&mut intc);
    assert_eq!(code(&intc), Some(0x480));
    // The flag comes back while the time matches.
    rtc.write(RCR1, 0x08);
    assert_eq!(rtc.read(RCR1), Some(0x09));
    rtc.advance(60 * CRYSTAL_HZ);
    rtc.write(RCR1, 0x08);
    assert_eq!(rtc.read(RCR1), Some(0x08));

    // Carry.
    rtc.write(RCR1, 0x10);
    assert_eq!(rtc.clocks_to_event(), Some(CRYSTAL_HZ));
    rtc.advance(CRYSTAL_HZ);
    rtc.drive(&mut intc);
    assert_eq!(code(&intc), Some(0x4C0));
    assert_eq!(rtc.clocks_to_event(), None);
    rtc.write(RCR1, 0);

    // Periods in 1/256 s.
    for (pes, period) in [
        (1, 1),
        (2, 4),
        (3, 16),
        (4, 64),
        (5, 128),
        (6, 256),
        (7, 512),
    ] {
        rtc.write(RCR2, pes << 4 | 0x0B);
        let clocks = period * CRYSTAL_HZ / 256;
        assert_eq!(rtc.clocks_to_event(), Some(clocks));
        rtc.advance(clocks - 1);
        rtc.drive(&mut intc);
        assert_eq!(code(&intc), None);
        rtc.advance(1);
        rtc.drive(&mut intc);
        assert_eq!(code(&intc), Some(0x4A0));
    }
}

#[test]
fn rtc_split_advances_agree() {
    let mut whole = Rtc::new();
    set_time(&mut whole, [0x1999, 0x12, 0x31], 5, [0x23, 0x59, 0x30]);
    whole.write(RCR2, 0x79);
    let mut parts = whole;
    let mut cycles = whole.advance(97 * 12_345);
    for _ in 0..97 {
        cycles -= parts.advance(12_345);
    }
    assert_eq!((whole, cycles), (parts, 0));
}

// Bus state controller.

#[test]
fn bus_registers() {
    // Table 13.2 and the bit tables. The mode pins: MD5 little endian, MD6 and
    // MD7 inverted, MD4 and MD3 the width of area 0.
    let mut bsc = Bsc::new(0b1100_0000);
    for (register, reset, kept) in [
        (BCR1, 0, 0x033E_FFFD),
        (BCR2, 0x3FFC, 0x3FFD),
        (WCR1, 0x7777_7777, 0x7777_7777),
        (WCR2, 0xFFFE_EFFF, 0xFFFE_EFFF),
        (WCR3, 0x0777_7777, 0x0777_7777),
        (MCR, 0, 0xF8BB_FFFF),
        (PCR, 0, 0xFFFF),
        (RTCSR, 0, 0),
        (RTCNT, 0, 0),
        (RTCOR, 0, 0),
        (RFCR, 0, 0),
    ] {
        assert_eq!(bsc.read(register), Some(reset), "{register:08X}");
        // All ones is no key, so the refresh registers do not change.
        assert!(bsc.write(register, 0xFFFF_FFFF));
        assert_eq!(bsc.read(register), Some(kept), "{register:08X}");
    }
    bsc.reset();
    assert_eq!(bsc, Bsc::new(0b1100_0000));
    let bsc = Bsc::new(0b0011_1000);
    assert_eq!(bsc.read(BCR1), Some(0xE000_0000));
    assert_eq!(bsc.read(BCR2), Some(0xFFFC));
    assert_eq!(bsc.read(SDMR2), None);
    assert_eq!(bsc.read(RFCR + 4), None);
}

#[test]
fn sdram_mode_from_the_address() {
    // The table of §13.2.10: burst length and CAS latency by bus width.
    let mut bsc = Bsc::new(0);
    assert!(bsc.write(SDMR2 + 0x190, 0));
    assert!(bsc.write(SDMR3 + 0x110, 0));
    // Burst of 4 is 010, the latency sits in bits 6 to 4.
    assert_eq!((bsc.sdram_mode(2), bsc.sdram_mode(3)), (0x32, 0x22));
    bsc.write(MCR, 0x180);
    bsc.write(SDMR3 + 0x8C, 0);
    assert_eq!(bsc.sdram_mode(3), 0x23);
    // The example in the text.
    bsc.write(SDMR2 + 0x8C0, 0);
    assert_eq!(bsc.sdram_mode(2), 0x230);
    assert!(!bsc.write(SDMR3 + 0x1_0000, 0));
}

#[test]
fn refresh_timer() {
    let mut intc = intc();
    let mut bsc = Bsc::new(0);
    bsc.write(RTCOR, 0xA505);
    bsc.write(RTCSR, 0x5A48);
    assert_eq!(bsc.read(RTCSR), Some(0));
    for (cks, divider) in [
        (1, 4),
        (2, 16),
        (3, 64),
        (4, 256),
        (5, 1024),
        (6, 2048),
        (7, 4096),
    ] {
        bsc.reset();
        bsc.write(RTCOR, 0xA505);
        assert_eq!(bsc.clocks_to_event(), None);
        bsc.write(RTCSR, 0xA540 | cks << 3);
        assert_eq!(bsc.clocks_to_event(), Some(5 * divider));
        bsc.advance(5 * divider - 1);
        assert_eq!((bsc.read(RTCNT), bsc.read(RFCR)), (Some(4), Some(0)));
        bsc.advance(1);
        assert_eq!((bsc.read(RTCNT), bsc.read(RFCR)), (Some(0), Some(1)));
        assert_eq!(bsc.read(RTCSR), Some(0xC0 | cks << 3));
        bsc.drive(&mut intc);
        assert_eq!(code(&intc), Some(0x580));
        // A one keeps the flag, a zero clears it.
        bsc.write(RTCSR, 0xA5C0);
        assert_eq!(bsc.read(RTCSR), Some(0xC0));
        bsc.write(RTCSR, 0xA540);
        bsc.write(RTCSR, 0xA5C0);
        assert_eq!(bsc.read(RTCSR), Some(0x40));
        bsc.drive(&mut intc);
        assert_eq!(code(&intc), None);
    }
    // With the clock off nothing counts.
    let still = bsc.read(RTCNT);
    bsc.advance(100_000);
    assert_eq!(bsc.read(RTCNT), still);
}

#[test]
fn refresh_count_and_overflow() {
    let mut intc = intc();
    for (lmts, limit) in [(0, 1024), (1, 512)] {
        let mut bsc = Bsc::new(0);
        bsc.write(RTCOR, 0xA510);
        bsc.write(RTCSR, 0xA50A | lmts);
        let clocks = limit * 16 * 4;
        assert_eq!(bsc.clocks_to_event(), Some(clocks));
        let mut steps = bsc;
        bsc.advance(clocks - 1);
        assert_eq!(bsc.read(RFCR), Some(limit - 1));
        bsc.drive(&mut intc);
        assert_eq!(code(&intc), None);
        bsc.advance(1);
        assert_eq!(bsc.read(RFCR), Some(0));
        assert_eq!(bsc.read(RTCSR), Some(0x8E | lmts));
        bsc.drive(&mut intc);
        assert_eq!(code(&intc), Some(0x5A0));
        for _ in 0..clocks / 32 {
            steps.advance(5);
            steps.advance(27);
        }
        assert_eq!(steps, bsc);
    }
    // RFCR has a key of its own: 101001 in the upper six bits.
    let mut bsc = Bsc::new(0);
    bsc.write(RFCR, 0xA3FF);
    assert_eq!(bsc.read(RFCR), Some(0));
    bsc.write(RFCR, 0xA7FF);
    assert_eq!(bsc.read(RFCR), Some(0x3FF));
    // RTCOR of zero is a full round of the counter.
    bsc.write(RTCSR, 0xA508);
    bsc.advance(4 * 255);
    assert_eq!(bsc.read(RFCR), Some(0x3FF));
    bsc.advance(4);
    assert_eq!((bsc.read(RFCR), bsc.read(RTCNT)), (Some(0), Some(0)));
}

// General port.

#[test]
fn port_directions_and_interrupt() {
    let mut intc = intc();
    let mut port = Port::new();
    port.set_pins(0xA_1234);
    assert_eq!(
        (port.read(PDTRA), port.read(PDTRB)),
        (Some(0x1234), Some(0xA))
    );
    // Pins 0, 9 and 17 are outputs: bits 2n of the control registers.
    port.write(PDTRA, 0xFFFF);
    port.write(PDTRB, 0x0);
    port.write(PCTRA, 1 << 18 | 1);
    port.write(PCTRB, 0xFFFF_FF04);
    assert_eq!(port.read(PCTRB), Some(4));
    assert_eq!(port.outputs(), 1 << 17 | 1 << 9 | 1);
    assert_eq!(
        (port.read(PDTRA), port.read(PDTRB)),
        (Some(0x1235), Some(0x8))
    );
    // The latches hold what was written before the pins became outputs.
    port.write(PCTRA, 0x5555_5555);
    assert_eq!(port.read(PDTRA), Some(0xFFFF));
    port.write(PCTRA, 0);

    // Active low, by level.
    port.set_pins(0xF_FFFF);
    port.write(GPIOIC, 0x8001);
    port.drive(&mut intc);
    assert_eq!(code(&intc), None);
    port.set_pins(0xF_7FFF);
    port.drive(&mut intc);
    assert_eq!(code(&intc), Some(0x620));
    port.set_pins(0x0_8001);
    port.drive(&mut intc);
    assert_eq!(code(&intc), None);

    port.write(PCTRA, 0x5555_5555);
    port.reset();
    assert_eq!((port.read(PCTRA), port.read(GPIOIC)), (Some(0), Some(0)));
    port.write(PCTRA, 0x5555_5555);
    assert_eq!(port.read(PDTRA), Some(0xFFFF));
    assert_eq!(port.read(PCTRA + 0x40), None);
    assert!(!port.write(PCTRA + 0x40, 0));
}
