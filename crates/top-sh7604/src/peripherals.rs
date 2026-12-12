// SPDX-License-Identifier: MPL-2.0
//! On-chip register file. Time is counted on the nominal SH7604 clock.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
use top_state::pod_struct;

#[derive(Clone, Copy, Debug)]
pub struct Frt {
    tier: u8,
    status: u8,
    count: u16,
    compare: [u16; 2],
    control: u8,
    output: u8,
    capture: u16,
    temp: u8,
    seen: u8,
    phase: u8,
}
pod_struct!(Frt {
    1 => tier: u8,
    2 => status: u8,
    3 => count: u16,
    4 => compare: [u16; 2],
    5 => control: u8,
    6 => output: u8,
    7 => capture: u16,
    8 => temp: u8,
    9 => seen: u8,
    10 => phase: u8,
});
impl Frt {
    const POWER: Self = Self {
        tier: 1,
        status: 0,
        count: 0,
        compare: [0xffff; 2],
        control: 0,
        output: 0xe0,
        capture: 0,
        temp: 0,
        seen: 0,
        phase: 0,
    };
    pub fn capture_edge(&mut self, rising: bool) {
        if rising == (self.control & 0x80 != 0) {
            self.capture = self.count;
            self.status |= 0x80;
        }
    }
    pub fn external_rising(&mut self) {
        if self.control & 3 == 3 {
            self.increment(1);
        }
    }
    fn clocks_to(&self, value: u16) -> u64 {
        let div = [8, 32, 128, 0][usize::from(self.control & 3)];
        if div == 0 {
            return u64::MAX;
        }
        (self.matches_after(value) * div).saturating_sub(u64::from(self.phase))
    }
    fn matches_after(&self, v: u16) -> u64 {
        u64::from(v.wrapping_sub(self.count)) + 1
    }
    fn advance(&mut self, clocks: u64) {
        // The prescaler taps are powers of two (H table 11.3).
        let shift = match self.control & 3 {
            0 => 3,
            1 => 5,
            2 => 7,
            _ => return,
        };
        let total = clocks + u64::from(self.phase);
        self.phase = (total & ((1 << shift) - 1)) as u8;
        // Most instructions end inside one prescaler period: no count edge.
        if total >> shift != 0 {
            self.increment(total >> shift);
        }
    }
    fn increment(&mut self, ticks: u64) {
        // Both compares and overflow occur at the same increment at
        // these compare values. Clearing on A is also an ordinary wrap.
        if self.compare == [u16::MAX; 2] {
            if ticks >= 0x1_0000 - u64::from(self.count) {
                self.status |= 0x0e;
            }
            self.count = self.count.wrapping_add(ticks as u16);
            return;
        }
        let first = self.matches_after(self.compare[0]);
        let clear = self.status & 1 != 0 && ticks >= first;
        let linear = if clear { first } else { ticks };
        if linear >= self.matches_after(self.compare[1]) {
            self.status |= 4;
        }
        if linear >= self.matches_after(u16::MAX) {
            self.status |= 2;
        }
        if ticks >= first {
            self.status |= 8;
        }
        if clear {
            let period = u64::from(self.compare[0]) + 1;
            let rest = ticks - first;
            let b = u64::from(self.compare[1]) + 1;
            if b <= period && rest >= b {
                self.status |= 4;
            }
            self.count = (rest % period) as u16;
        } else {
            self.count = self.count.wrapping_add(ticks as u16);
        }
    }
    fn access(&mut self, offset: u32, write: bool, value: u8) -> u8 {
        let sel = usize::from((self.output >> 4) & 1);
        if write {
            match offset {
                0 => self.tier = (value & 0x8e) | 1,
                1 => {
                    self.status = (self.status & !(self.seen & !value) & 0x8e) | (value & 1);
                    self.seen &= self.status;
                }
                2 | 4 => self.temp = value,
                3 => self.count = u16::from_be_bytes([self.temp, value]),
                5 => self.compare[sel] = u16::from_be_bytes([self.temp, value]),
                6 => self.control = value & 0x83,
                7 => self.output = (value & 0x13) | 0xe0,
                _ => {}
            }
            return 0;
        }
        match offset {
            0 => self.tier,
            1 => {
                self.seen = self.status;
                self.status
            }
            2 | 8 => {
                let [hi, lo] = if offset == 2 {
                    self.count
                } else {
                    self.capture
                }
                .to_be_bytes();
                self.temp = lo;
                hi
            }
            3 | 9 => self.temp,
            4 => self.compare[sel].to_be_bytes()[0],
            5 => self.compare[sel].to_be_bytes()[1],
            6 => self.control,
            7 => self.output,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Wdt {
    pulse: u16,
    reset_clocks: u16,
    reset_pending: bool,
    control: u8,
    count: u8,
    reset: u8,
    phase: u16,
    seen: u8,
}
pod_struct!(Wdt {
    1 => control: u8,
    2 => count: u8,
    3 => reset: u8,
    4 => phase: u16,
    5 => seen: u8,
    6 => pulse: u16,
    7 => reset_clocks: u16,
    8 => reset_pending: bool,
});
/// U-0330 profile: retrigger at overflow, reset the timer on that clock,
/// and end an active pulse when the external RES pin is accepted.
pub const WATCHDOG_PROFILE: &str = "U-0330/1";

impl Wdt {
    // Separate read latches for WTCSR.OVF and RSTCSR.WOVF in the saved byte.
    const READ_OVF: u8 = 0x80;
    const READ_WOVF: u8 = 0x01;

    const POWER: Self = Self {
        control: 0x18,
        pulse: 0,
        reset_clocks: 0,
        reset_pending: false,
        count: 0,
        reset: 0x1f,
        phase: 0,
        seen: 0,
    };
    const DIVISORS: [u64; 8] = [2, 64, 128, 256, 512, 1024, 4096, 8192];

    fn divisor(self) -> u64 {
        Self::DIVISORS[usize::from(self.control & 7)]
    }

    fn clocks_to_wrap(self) -> u64 {
        ((256 - u64::from(self.count)) * self.divisor())
            .saturating_sub(u64::from(self.phase))
            .max(1)
    }

    fn clocks_to_output_change(self) -> Option<u64> {
        let pulse = u64::from(self.pulse);
        if self.control & 0x60 != 0x60 {
            return (pulse != 0).then_some(pulse);
        }

        let wrap = self.clocks_to_wrap();
        Some(if pulse == 0 {
            wrap
        } else if pulse < wrap {
            pulse
        } else {
            // U-0330/1. This includes a programmed wrap at release.
            wrap + 128
        })
    }

    fn advance(&mut self, clocks: u64) {
        let elapsed = u16::try_from(clocks).unwrap_or(u16::MAX);
        self.pulse = self.pulse.saturating_sub(elapsed);
        self.reset_clocks = self.reset_clocks.saturating_sub(elapsed);
        if self.control & 0x20 == 0 {
            return;
        }
        let div = self.divisor();
        let time = clocks.saturating_add(u64::from(self.phase));
        let count = u64::from(self.count).saturating_add(time / div);
        if count >= 256 && self.control & 0x40 != 0 {
            // H §12.3, fig. 12.4. The timer stops after the first
            // watchdog-mode wrap. Elapsed time is measured from that wrap.
            let elapsed =
                u16::try_from(clocks.saturating_sub(self.clocks_to_wrap())).unwrap_or(u16::MAX);
            let reset = self.reset | 0x80;
            *self = Self {
                reset,
                pulse: 128_u16.saturating_sub(elapsed),
                reset_pending: reset & 0x40 != 0,
                reset_clocks: if reset & 0x40 == 0 {
                    0
                } else {
                    512_u16.saturating_sub(elapsed)
                },
                ..Self::POWER
            };
        } else {
            self.phase = (time % div) as u16;
            self.count = count as u8;
            if count >= 256 {
                self.control |= 0x80;
            }
        }
    }

    pub(crate) fn retain_during_self_reset(self) -> Self {
        Self {
            reset: self.reset,
            pulse: self.pulse,
            reset_clocks: self.reset_clocks,
            ..Self::POWER
        }
    }
    fn access(&mut self, addr: u32, write: bool, value: u32) -> u32 {
        if write {
            match (addr, value >> 8) {
                (0x80, 0xa5) => {
                    // U-0760: the reference accepts a keyed OVF=0 without a
                    // read when both the old and new mode are interval.
                    let interval = (self.control | value as u8) & 0x40 == 0;
                    let mut flag = self.control & 0x80;
                    if value & 0x80 == 0 && (interval || self.seen & Self::READ_OVF != 0) {
                        flag = 0;
                        self.seen &= !Self::READ_OVF;
                    }
                    self.control = (value as u8 & 0x67) | 0x18 | flag;
                    if self.control & 0x20 == 0 {
                        self.count = 0;
                        self.phase = 0;
                    }
                }
                (0x80, 0x5a) => self.count = value as u8,
                (0x82, 0xa5) if value == 0xa500 && self.seen & Self::READ_WOVF != 0 => {
                    self.reset &= 0x7f;
                    self.seen &= !Self::READ_WOVF;
                }
                (0x82, 0x5a) => self.reset = (self.reset & 0x80) | (value as u8 & 0x60) | 0x1f,
                _ => {}
            }
            return 0;
        }
        u32::from(match addr {
            0x80 => {
                self.seen |= self.control & Self::READ_OVF;
                self.control
            }
            0x81 => self.count,
            0x83 => {
                if self.reset & 0x80 != 0 {
                    self.seen |= Self::READ_WOVF;
                }
                self.reset
            }
            _ => self.reset,
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Divu {
    divisor: u32,
    dividend: u32,
    high: u32,
    low: u32,
    control: u32,
    vector: u32,
    remaining: u8,
    result: [u32; 2],
    overflow: bool,
    short: bool,
}
pod_struct!(Divu {
    1 => divisor: u32,
    2 => dividend: u32,
    3 => high: u32,
    4 => low: u32,
    5 => control: u32,
    6 => vector: u32,
    7 => remaining: u8,
    8 => result: [u32; 2],
    9 => overflow: bool,
    10 => short: bool,
});
impl Divu {
    const POWER: Self = Self {
        divisor: 0,
        dividend: 0,
        high: 0,
        low: 0,
        control: 0,
        vector: 0,
        remaining: 0,
        result: [0; 2],
        overflow: false,
        short: false,
    };
    fn start(&mut self, short: bool, floor: bool, partial: [u32; 2]) {
        let a = i128::from(((u64::from(self.high) << 32) | u64::from(self.low)) as i64);
        let b = i128::from(self.divisor as i32);
        let q = a.checked_div(b).map(|v| {
            if floor && a % b != 0 && (a < 0) != (b < 0) {
                v - 1
            } else {
                v
            }
        });
        self.short = short;
        if let Some(v) = q.and_then(|q| i32::try_from(q).ok()) {
            self.result = [(a - i128::from(v) * b) as u32, v as u32];
            self.remaining = 39;
            self.overflow = false;
        } else {
            self.result = partial;
            if self.control & 2 == 0 {
                self.result[1] = if (a < 0) == (b < 0) {
                    0x7fff_ffff
                } else {
                    0x8000_0000
                };
            }
            self.remaining = 6;
            self.overflow = true;
        }
    }
    fn advance(&mut self, clocks: u64) {
        if self.remaining == 0 {
            return;
        }
        self.remaining = self.remaining.saturating_sub(clocks.min(255) as u8);
        if self.remaining == 0 {
            [self.high, self.low] = self.result;
            if self.short || self.overflow {
                self.dividend = self.low;
            }
            self.control |= u32::from(self.overflow);
        }
    }
    fn access(
        &mut self,
        addr: u32,
        write: bool,
        value: u32,
        floor: bool,
        partial: [u32; 2],
    ) -> u32 {
        // S-SH2 division-unit window: direct H/L aliases (ares, U-0536).
        // A low-alias write follows the ordinary 64/32 start path.
        let addr = match addr & 0x1f {
            24 => 16,
            28 => 20,
            offset => offset,
        };
        if write {
            match addr {
                0 => self.divisor = value,
                4 => {
                    self.dividend = value;
                    self.high = if value >> 31 != 0 { u32::MAX } else { 0 };
                    self.low = value;
                    self.start(true, floor, partial);
                }
                8 => self.control = (self.control & value & 1) | (value & 2),
                12 => self.vector = value & 0x7f,
                16 => self.high = value,
                20 => {
                    self.low = value;
                    self.start(false, floor, partial);
                }
                _ => {}
            }
        }
        match addr {
            0 => self.divisor,
            4 => self.dividend,
            8 => self.control,
            12 => self.vector,
            16 => self.high,
            20 => self.low,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PeripheralState {
    pub serial: crate::serial::Sci,
    pub ubc: crate::ubc::Ubc,
    pub dma: crate::dma::Dma,
    pub frt: Frt,
    pub wdt: Wdt,
    pub divu: Divu,
    standby: u8,
    ipr: [u16; 2],
    icr: u16,
    vectors: [u16; 5],
    bsc: [u16; 7],
    pub clock: u64,
    frt_ready: [u64; 4],
}
pod_struct!(PeripheralState {
    1 => frt: Frt,
    2 => wdt: Wdt,
    3 => divu: Divu,
    4 => standby: u8,
    5 => ipr: [u16; 2],
    6 => icr: u16,
    7 => vectors: [u16; 5],
    8 => bsc: [u16; 7],
    9 => clock: u64,
    10 => dma: crate::dma::Dma,
    11 => serial: crate::serial::Sci,
    12 => ubc: crate::ubc::Ubc,
    13 => frt_ready: [u64; 4],
});
impl PeripheralState {
    pub(crate) const POWER: Self = Self {
        serial: crate::serial::Sci::POWER,
        ubc: crate::ubc::Ubc::POWER,
        dma: crate::dma::Dma::POWER,
        frt: Frt::POWER,
        wdt: Wdt::POWER,
        divu: Divu::POWER,
        standby: 0,
        ipr: [0; 2],
        icr: 0,
        vectors: [0; 5],
        bsc: [0x03f0, 0x00fc, 0xaaff, 0, 0, 0, 0],
        clock: 0,
        frt_ready: [u64::MAX; 4],
    };
    pub(crate) fn advance(&mut self, edge: u64, sleep: bool) {
        let time = edge / 7;
        let clocks = time.saturating_sub(self.clock);
        if clocks == 0 {
            return;
        }
        self.clock = time;
        if sleep && self.standby & 0x80 != 0 {
            return;
        }
        // The WDT clock runs through its own reset hold. The remaining
        // peripherals start from reset at the release edge.
        let hold = if self.watchdog_holding() {
            u64::from(self.wdt.reset_clocks)
        } else {
            0
        };
        self.wdt.advance(clocks);
        let clocks = clocks.saturating_sub(hold);
        if clocks == 0 {
            return;
        }
        if self.standby & 2 == 0 {
            let before = self.frt;
            self.frt.advance(clocks);
            if before.status != self.frt.status {
                for (i, (bit, value)) in [
                    (8, before.compare[0]),
                    (4, before.compare[1]),
                    (2, u16::MAX),
                ]
                .into_iter()
                .enumerate()
                {
                    if before.status & bit == 0 && self.frt_requests() & bit != 0 {
                        // A clear on A can bring a lower B value within range
                        // sooner than a full 16-bit wrap.
                        let mut after = before.clocks_to(value);
                        if bit == 4 && before.status & 1 != 0 && value <= before.compare[0] {
                            let reset = Frt {
                                count: 0,
                                phase: 0,
                                ..before
                            };
                            after = after.min(
                                before
                                    .clocks_to(before.compare[0])
                                    .saturating_add(reset.clocks_to(value)),
                            );
                        }
                        self.frt_ready[i] = (time - clocks).saturating_add(after).saturating_add(2);
                    }
                }
            }
        }
        if self.standby & 4 == 0 {
            self.divu.advance(clocks);
        }
        if self.standby & 1 == 0 {
            self.serial.advance(clocks);
        }
    }

    pub(crate) fn clock_edge(&self, clocks: u64) -> Option<u64> {
        self.clock
            .checked_add(clocks)?
            .checked_mul(u64::from(top_time::SH2_TICKS))
    }

    pub(crate) fn next_watchdog_output_change(&self) -> Option<u64> {
        self.clock_edge(self.wdt.clocks_to_output_change()?)
    }
    // At most the FRT needs a clock update, and it cannot timestamp an
    // interrupt request. These conditions persist until a control change
    // or a peripheral input; the master invalidates its horizon on both.
    pub(crate) fn boundary_frt_only(&self) -> bool {
        !(self.frt_internal_clock() && self.ipr[1] & 0x0f00 != 0 && self.frt.tier & 0x0e != 0
            || self.wdt.control & 32 != 0
            || self.wdt.pulse != 0
            || self.wdt.reset_clocks != 0
            || self.standby & 4 == 0 && self.divu.remaining != 0
            || !self.stop_sci() && self.serial.clocking())
    }

    fn frt_internal_clock(&self) -> bool {
        !self.stop_frt() && self.frt.control & 3 != 3
    }

    pub(crate) fn advance_boundary(&mut self, edge: u64, frt_only: bool) {
        let time = edge / 7;
        let clocks = time.saturating_sub(self.clock);
        if clocks == 0 {
            return;
        }
        if frt_only || self.boundary_frt_only() {
            // The clock is serialized even when no peripheral can change.
            self.clock = time;
            if self.frt_internal_clock() {
                self.frt.advance(clocks);
            }
        } else {
            self.advance(edge, false);
        }
    }
    pub(crate) fn finish_frt_write(&mut self, end: u64, addr: u32) -> bool {
        let clocks = (end / 7).saturating_sub(self.clock);
        let clearing = !self.stop_frt()
            && self.frt.status & 1 != 0
            && self.frt.clocks_to(self.frt.compare[0]) <= clocks;
        let old = self.frt.status;
        let inhibit = if addr == 0xffff_fe15 {
            if self.frt.output & 0x10 == 0 { 8 } else { 4 }
        } else {
            0
        };
        if inhibit == 8 {
            self.frt.status &= !1;
        }
        self.advance(end, false);
        self.frt.status = (self.frt.status & !inhibit) | (old & (inhibit | 1));
        self.sync_frt_requests();
        !(addr == 0xffff_fe13 && clearing)
    }
    pub(crate) fn stop_dma(&self) -> bool {
        self.standby & 16 != 0
    }
    pub(crate) fn stop_multiplier(&self) -> bool {
        self.standby & 8 != 0
    }
    pub(crate) fn stop_frt(&self) -> bool {
        self.standby & 2 != 0
    }
    pub(crate) fn stop_sci(&self) -> bool {
        self.standby & 1 != 0
    }
    pub(crate) fn next_watchdog_reset(&self) -> Option<u64> {
        if self.wdt.reset_pending {
            self.clock_edge(0)
        } else if self.wdt.control & 0x60 == 0x60 && self.wdt.reset & 0x40 != 0 {
            self.clock_edge(self.wdt.clocks_to_wrap())
        } else {
            None
        }
    }

    pub(crate) fn watchdog_holding(&self) -> bool {
        self.wdt.reset_clocks != 0 && !self.wdt.reset_pending
    }

    pub(crate) fn reset_watchdog_pin(&mut self) {
        self.wdt = Wdt::POWER;
    }

    pub(crate) fn watchdog_reset(&self) -> Option<(bool, u16)> {
        self.wdt
            .reset_pending
            .then_some((self.wdt.reset & 32 != 0, self.wdt.reset_clocks))
    }
    #[must_use]
    pub fn watchdog_output(&self) -> bool {
        self.wdt.pulse != 0
    }
    pub(crate) fn wdt_selector(&self) -> usize {
        usize::from(self.wdt.control & 7)
    }
    pub(crate) fn standby(&self) -> bool {
        self.standby & 128 != 0
    }
    pub(crate) fn enter_sleep(&mut self) {
        if self.standby() {
            self.frt = Frt::POWER;
            self.serial = crate::serial::Sci::POWER;
            self.divu = Divu::POWER;
            self.wdt.control &= 0x1f;
            self.wdt.reset = Wdt::POWER.reset;
            self.wdt.reset_pending = false;
            self.wdt.reset_clocks = 0;
            self.wdt.seen = 0;
        }
    }
    /// Earliest nominal clock at which a clocked source needs reconsideration.
    /// An enabled comparator may initially hit an already-set flag, which
    /// produces an earlier, conservative bound.
    #[must_use]
    pub fn next_edge(&self) -> u64 {
        let mut delta = u64::MAX;
        if self.standby & 2 == 0 && self.frt.tier & 0x0e != 0 && self.frt.control & 3 != 3 {
            let div = [8, 32, 128, 1][usize::from(self.frt.control & 3)];
            for (bit, v) in [
                (8, self.frt.compare[0]),
                (4, self.frt.compare[1]),
                (2, u16::MAX),
            ] {
                if self.frt.tier & bit != 0 || bit == 8 && self.frt.status & 1 != 0 {
                    delta = delta.min(
                        (self.frt.matches_after(v) * div)
                            .saturating_sub(u64::from(self.frt.phase))
                            .max(1),
                    );
                }
            }
        }
        for ready in self.frt_ready {
            if ready > self.clock {
                delta = delta.min(ready - self.clock);
            }
        }
        if self.wdt.control & 32 != 0 {
            delta = delta.min(self.wdt.clocks_to_wrap());
        }
        if self.standby & 4 == 0 && self.divu.remaining > 0 {
            delta = delta.min(u64::from(self.divu.remaining));
        }
        if self.standby & 1 == 0 {
            delta = delta.min(self.serial.next_bit());
        }
        self.clock.saturating_add(delta).saturating_mul(7)
    }
    pub(crate) fn reset(&mut self, manual: bool) {
        let old_bsc = self.bsc;
        let old_ubc = self.ubc;
        *self = Self {
            dma: self.dma,
            ..Self::POWER
        };
        if manual {
            self.bsc = old_bsc;
            self.ubc = old_ubc;
        }
    }
    #[must_use]
    pub fn frt_count_capture(&self) -> (u16, u16) {
        (self.frt.count, self.frt.capture)
    }

    #[must_use]
    pub fn serial_register(&self, index: usize) -> u8 {
        self.serial.peek(index)
    }

    pub(crate) fn external_vectors(&self) -> bool {
        self.icr & 1 != 0
    }
    pub(crate) fn nmi_rising(&self) -> bool {
        self.icr & 0x100 != 0
    }
    pub(crate) fn stalled(&self, addr: u32) -> u8 {
        if (0xffff_ff00..=0xffff_ff3f).contains(&addr) {
            self.divu.remaining
        } else {
            0
        }
    }
    fn frt_requests(&self) -> u8 {
        if self.ipr[1] & 0x0f00 == 0 {
            0
        } else {
            self.frt.status & self.frt.tier
        }
    }
    pub(crate) fn sync_frt_requests(&mut self) {
        let flags = self.frt_requests();
        for (i, bit) in [8, 4, 2, 128].into_iter().enumerate() {
            if flags & bit == 0 {
                self.frt_ready[i] = u64::MAX;
            } else if self.frt_ready[i] == u64::MAX {
                self.frt_ready[i] = self.clock.saturating_add(2);
            }
        }
    }
    pub(crate) fn irq(&self, external: u8) -> (u8, u8) {
        self.irq_at(external, self.clock)
    }
    pub(crate) fn irq_at(&self, external: u8, clock: u64) -> (u8, u8) {
        let mut best = (external, 64 + external / 2);
        let mut accept = |level: u16, vector: u16| {
            let level = (level & 15) as u8;
            if level > best.0 {
                best = (level, (vector & 127) as u8);
            }
        };
        if self.divu.control & 3 == 3 {
            accept(self.ipr[0] >> 12, self.divu.vector as u16);
        }
        if let Some(vector) = self.dma.irq() {
            accept(self.ipr[0] >> 8, u16::from(vector));
        }
        if self.wdt.control & 0xc0 == 0x80 {
            accept(self.ipr[0] >> 4, self.vectors[4] >> 8);
        }
        if let Some(i) = self.serial.irq() {
            let vector = self.vectors[i / 2] >> if i % 2 == 0 { 8 } else { 0 };
            accept(self.ipr[1] >> 12, vector);
        }
        let mut flags = self.frt_requests();
        for (i, bit) in [8, 4, 2, 128].into_iter().enumerate() {
            if clock < self.frt_ready[i] {
                flags &= !bit;
            }
        }
        if flags & 0x80 != 0 {
            accept(self.ipr[1] >> 8, self.vectors[2] >> 8);
        }
        if flags & 0x0c != 0 {
            accept(self.ipr[1] >> 8, self.vectors[2]);
        }
        if flags & 2 != 0 {
            accept(self.ipr[1] >> 8, self.vectors[3] >> 8);
        }
        best
    }
    pub(crate) fn access(
        &mut self,
        address: u32,
        write: bool,
        value: u32,
        floor: bool,
        partial: [u32; 2],
    ) -> Option<u32> {
        if (0xffff_ff80..=0xffff_ffb0).contains(&address)
            || (0xffff_fe71..=0xffff_fe72).contains(&address)
        {
            self.dma.synchronize(self.clock.saturating_mul(7));
        }
        if let Some(v) = self.dma.access(address, write, value) {
            return Some(v);
        }
        let offset = address.wrapping_sub(0xffff_fe00);
        let data = match offset {
            0..=5 => u32::from(self.serial.access(offset as usize, write, value as u8)),
            0x140..=0x178 => return self.ubc.access(offset - 0x100, write, value),
            0x10..=0x19 => u32::from(self.frt.access(offset - 0x10, write, value as u8)),
            0x80..=0x83 => self.wdt.access(offset, write, value),
            0x91 => {
                if write {
                    self.standby = value as u8 & 0x9f;
                    if self.standby & 1 != 0 {
                        self.serial = crate::serial::Sci::POWER;
                    }
                    if self.standby & 2 != 0 {
                        self.frt = Frt::POWER;
                    }
                }
                u32::from(self.standby)
            }
            0x100..=0x13c if offset.trailing_zeros() >= 2 => {
                self.divu
                    .access(offset - 0x100, write, value, floor, partial)
            }
            0x60 | 0xe2 | 0xe0 | 0xe4 | 0x62 | 0x64 | 0x66 | 0x68 => {
                let reg = match offset {
                    0xe2 => &mut self.ipr[0],
                    0x60 => &mut self.ipr[1],
                    0xe0 => &mut self.icr,
                    0xe4 => &mut self.vectors[4],
                    _ => &mut self.vectors[((offset - 0x62) / 2) as usize],
                };
                if write {
                    *reg = value as u16;
                }
                u32::from(*reg)
            }
            0x1e0..=0x1fa => {
                let reg = &mut self.bsc[((offset - 0x1e0) / 4) as usize];
                if write && offset.trailing_zeros() >= 2 && value >> 16 == 0xa55a {
                    *reg = value as u16;
                }
                u32::from(*reg)
            }
            _ => return None,
        };
        if write {
            self.sync_frt_requests();
        }
        Some(data)
    }
}

impl PeripheralState {
    #[inline]
    pub(crate) fn play_interrupts_enabled(&self) -> bool {
        self.ipr != [0; 2]
    }

    // The full step is materialized once, on reaching its charged endpoint.
    #[inline]
    pub(crate) fn play_step(&mut self, clocks: u8) {
        self.clock += u64::from(clocks);
        let frt = &mut self.frt;
        let shift = [3, 5, 7, 0][usize::from(frt.control & 3)];
        let elapsed = u16::from(frt.phase) + u16::from(clocks);
        frt.phase = (elapsed & ((1 << shift) - 1)) as u8;
        let ticks = elapsed >> shift;
        if ticks != 0 {
            let old = frt.count;
            frt.count = old.wrapping_add(ticks);
            if frt.count < old {
                frt.status |= 2;
            }
            if frt.compare[1].wrapping_sub(old).wrapping_sub(1) < ticks {
                frt.status |= 4;
            }
            if frt.compare[0].wrapping_sub(old).wrapping_sub(1) < ticks {
                frt.status |= 8;
                if frt.status & 1 != 0 {
                    frt.count = 0;
                }
            }
        }
        if self.wdt.control & 0x60 == 0x20 {
            self.wdt.advance(u64::from(clocks));
        }
    }

    #[inline]
    pub(crate) fn play_irq(&self, mask: u8, start: u8) -> Option<(u8, u8, u8)> {
        let flags = self.frt.status & self.frt.tier & 0x8e;
        let frt = (self.ipr[1] >> 8) as u8 & 15;
        if start == 0 && flags != 0 && frt > mask {
            let vector = if flags & 0x80 != 0 {
                self.vectors[2] >> 8
            } else if flags & 0x0c != 0 {
                self.vectors[2]
            } else {
                self.vectors[3] >> 8
            };
            return Some((frt, vector as u8 & 127, 1));
        }
        let dma = (self.ipr[0] >> 8) as u8 & 15;
        if start <= 1
            && dma > mask
            && let Some(v) = self.dma.irq()
        {
            return Some((dma, v & 127, 2));
        }
        let wdt = (self.ipr[0] >> 4) as u8 & 15;
        if start <= 2 && wdt > mask && self.wdt.control & 0xc0 == 0x80 {
            return Some((wdt, (self.vectors[4] >> 8) as u8 & 127, 3));
        }
        let sci = (self.ipr[1] >> 12) as u8;
        if start <= 3
            && sci > mask
            && let Some(i @ (1 | 2)) = self.serial.irq()
        {
            return Some((
                sci,
                (self.vectors[i / 2] >> if i == 2 { 8 } else { 0 }) as u8 & 127,
                4,
            ));
        }
        None
    }

    pub(crate) fn play_access(&mut self, address: u32, write: bool, value: u32) -> u32 {
        let frt = &mut self.frt;
        let sel = usize::from((frt.output >> 4) & 1);
        let reg = match address {
            0xffff_fe12..=0xffff_fe13 => Some(&mut frt.count),
            0xffff_fe14..=0xffff_fe15 => Some(&mut frt.compare[sel]),
            _ => None,
        };
        if let Some(reg) = reg {
            let shift = if address & 1 == 0 { 8 } else { 0 };
            if write {
                *reg = (*reg & !(255 << shift)) | ((value as u16 & 255) << shift);
            }
            return u32::from(*reg >> shift & 255);
        }
        if address == 0xffff_fe11 && write {
            frt.seen = 0xff;
        }
        let data = self
            .access(address, write, value, false, [0; 2])
            .unwrap_or(0);
        if write && address == 0xffff_fe04 {
            self.serial.finish_unwired();
        }
        if write && self.divu.remaining != 0 {
            self.divu.advance(39);
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::{Frt, PeripheralState};

    #[test]
    fn coincident_compares_and_overflow_set_all_flags_on_the_wrap() {
        for clear_on_a in [0, 1] {
            for (ticks, count, flags) in [
                (0, u16::MAX - 1, 0),
                (1, u16::MAX, 0),
                (2, 0, 0x0e),
                (3, 1, 0x0e),
                (0x1_0003, 1, 0x0e),
            ] {
                let mut timer = Frt {
                    count: u16::MAX - 1,
                    status: 0x80 | clear_on_a,
                    ..Frt::POWER
                };
                timer.increment(ticks);
                assert_eq!(timer.count, count);
                assert_eq!(timer.status, 0x80 | clear_on_a | flags);
            }
        }
    }

    #[test]
    fn separate_compare_edges_keep_their_own_flags_and_clear_point() {
        for (compare, flags, count) in [
            ([0, u16::MAX], 8, 0),
            ([u16::MAX, 0], 4, 1),
            ([0, 1], 8, 0),
            ([1, 0], 4, 1),
        ] {
            let mut timer = Frt {
                compare,
                status: 1,
                ..Frt::POWER
            };
            timer.increment(1);
            assert_eq!(timer.count, count);
            assert_eq!(timer.status, flags | 1);
        }
    }

    #[test]
    fn boundary_clock_checks_each_clocked_source() {
        let power = PeripheralState::POWER;
        assert!(power.boundary_frt_only());
        let mut state = power;
        state.frt.tier |= 8;
        state.ipr[1] = 0x0100;
        assert!(!state.boundary_frt_only());
        state.frt.control = 3;
        assert!(state.boundary_frt_only());
        state.frt.control = 0;
        // Each interrupt enable bit counts on its own, overflow included.
        state.frt.tier = 2;
        assert!(!state.boundary_frt_only());
        state.standby = 2;
        assert!(state.boundary_frt_only());
        state = power;
        state.wdt.control |= 32;
        assert!(!state.boundary_frt_only());
        state = power;
        state.wdt.pulse = 2;
        assert!(!state.boundary_frt_only());
        state = power;
        state.wdt.reset_clocks = 2;
        assert!(!state.boundary_frt_only());
        state = power;
        state.divu.remaining = 2;
        assert!(!state.boundary_frt_only());
        state.divu.remaining = 1;
        assert!(!state.boundary_frt_only());
        state.standby = 4;
        assert!(state.boundary_frt_only());
        state = power;
        state.access(0xffff_fe02, true, 32, false, [0; 2]);
        state.access(0xffff_fe04, false, 0, false, [0; 2]);
        state.access(0xffff_fe04, true, 0, false, [0; 2]);
        assert!(state.serial.clocking());
        assert!(!state.boundary_frt_only());
        state.standby = 1;
        assert!(state.boundary_frt_only());
    }
}
