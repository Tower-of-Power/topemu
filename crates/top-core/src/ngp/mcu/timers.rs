// SPDX-License-Identifier: MPL-2.0
//! MCU §§7–9. One phase for all taps. External edges bypass the divider.
#![allow(clippy::verbose_bit_mask)] // Keep the register masks visible.
use super::{Pod, Source, interrupt::Interrupts};

const BYTE_IRQ: [Source; 4] = [Source::T0, Source::T1, Source::T2, Source::T3];
const WORD_IRQ: [Source; 4] = [Source::Tr4, Source::Tr5, Source::Tr6, Source::Tr7];

fn command(old: bool, code: u8) -> bool {
    match code & 3 {
        0 => !old,
        1 => true,
        2 => false,
        _ => old,
    }
}
fn tap(phase: u16, select: u8, upper: bool) -> bool {
    match select & 3 {
        0 => false,
        1 => phase % 256 == 0,
        2 if !upper => phase % 1024 == 0,
        3 if upper => phase == 0,
        _ => phase % 4096 == 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Pair {
    #[id(1)]
    mode: u8,
    #[id(2)]
    count: [u8; 2],
    #[id(3)]
    compare: [u8; 2],
    #[id(4)]
    buffer: u8,
    #[id(5)]
    suspended: bool,
    #[id(6)]
    ff: bool,
}
impl Pair {
    /// `TxxMOD` resets to zero and a stopped counter holds zero (note 7). The
    /// TREG pair is indeterminate at reset and the FF level is not stated
    /// (U-3695).
    const RESET: Self = Self {
        mode: 0,
        count: [0; 2],
        compare: [0; 2],
        buffer: 0,
        suspended: false,
        ff: false,
    };

    fn write(&mut self, high: bool, value: u8, buffered: bool) {
        if high {
            self.compare[1] = value;
            self.suspended = false;
        } else {
            self.buffer = value;
            self.suspended = self.mode >> 6 == 1;
            if !buffered {
                self.compare[0] = value;
            }
        }
    }

    // Bits 0/1 report the requests, independently of the FF and INTE.
    fn clock(&mut self, low: bool, upper: bool, enabled: u8, control: u8) -> u8 {
        let low = low && enabled & 1 != 0;
        let high = enabled & 2 != 0;
        let invert = control & 2 != 0;
        let mut hits = 0;
        let mode = self.mode >> 6;
        if low {
            self.count[0] = self.count[0].wrapping_add(1);
            let value = self.count[0];
            match mode {
                0 if value == self.compare[0] => {
                    hits = 1;
                    self.count[0] = 0;
                }
                1 => {
                    if value == 0 && high {
                        self.count[1] = self.count[1].wrapping_add(1);
                    }
                    if high && !self.suspended && self.count == self.compare {
                        self.count = [0; 2];
                        hits = 2;
                    }
                }
                2 => {
                    if value == self.compare[0] {
                        hits = 1;
                    }
                    if value == self.compare[1] {
                        hits |= 2;
                        self.count[0] = 0;
                        self.compare[0] = self.buffer;
                    }
                }
                3 => {
                    let period = [0, 63, 127, 255][usize::from(self.mode >> 4 & 3)];
                    if period != 0 {
                        if value == period {
                            self.count[0] = 0;
                            self.compare[0] = self.buffer;
                            self.ff ^= invert;
                            hits = 1;
                        } else if value == self.compare[0] && value < period {
                            self.ff ^= invert;
                        }
                    }
                }
                _ => {}
            }
        }
        if high && matches!(mode, 0 | 3) && (upper || self.mode & 0x0c == 0 && hits & 1 != 0) {
            self.count[1] = self.count[1].wrapping_add(1);
            if self.count[1] == self.compare[1] {
                self.count[1] = 0;
                hits |= 2;
            }
        }
        if invert {
            self.ff ^= match mode {
                0 => hits & (1 << (control & 1)) != 0,
                1 => hits == 2,
                2 => matches!(hits, 1 | 2),
                _ => false,
            };
        }
        hits
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Wide {
    #[id(1)]
    mode: u8,
    #[id(2)]
    control: u8,
    #[id(3)]
    count: u16,
    #[id(4)]
    compare: [u16; 2],
    #[id(5)]
    buffer: u16,
    #[id(6)]
    low: [u8; 2],
    #[id(7)]
    capture: [u16; 2],
    #[id(8)]
    output: bool,
    #[id(9)]
    ff5: bool,
}
impl Wide {
    /// The register map resets T4MOD and T5MOD to $20. The TREG and CAP
    /// registers are indeterminate at reset and the FF levels are not stated
    /// (U-3695).
    const RESET: Self = Self {
        mode: 0x20,
        control: 0,
        count: 0,
        compare: [0; 2],
        buffer: 0,
        low: [0; 2],
        capture: [0; 2],
        output: false,
        ff5: false,
    };

    fn event(&mut self, n: usize) {
        self.output ^= self.control & (4 << n) != 0;
        if n == 1 || n == 3 {
            self.ff5 ^= self.mode & (if n == 1 { 64 } else { 128 }) != 0;
        }
    }
    fn capture(&mut self, n: usize) {
        self.capture[n] = self.count;
        self.event(n + 2);
    }
    fn clock(&mut self, irq: &mut Interrupts, index: usize, buffered: bool) {
        self.count = self.count.wrapping_add(1);
        for n in 0..2 {
            if self.count == self.compare[n] {
                irq.request(WORD_IRQ[index * 2 + n]);
                self.event(n);
                if n == 1 {
                    if self.mode & 4 != 0 {
                        self.count = 0;
                    }
                    if buffered {
                        self.compare[0] = self.buffer;
                    }
                }
            }
        }
    }
    fn write(&mut self, reg: u8, v: u8, buffered: bool, first: bool) {
        match reg {
            0..=3 => {
                let n = usize::from(reg >> 1);
                if reg & 1 == 0 {
                    self.low[n] = v;
                } else {
                    let word = u16::from_le_bytes([self.low[n], v]);
                    if n == 0 {
                        self.buffer = word;
                    }
                    if n == 1 || !buffered {
                        self.compare[n] = word;
                    }
                }
            }
            8 => {
                self.mode = (v | 0x20) & if first { 0xff } else { 0x3f };
                if v & 0x20 == 0 {
                    self.capture(0);
                }
            }
            9 => {
                self.control = v & 0x3c;
                self.output = command(self.output, v);
                if first {
                    self.ff5 = command(self.ff5, v >> 6);
                }
            }
            _ => {}
        }
    }
    fn capture_mode(&self) -> u8 {
        self.mode >> 3 & 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Timers {
    #[id(1)]
    run: u8,
    #[id(2)]
    pub phase: u16,
    #[id(3)]
    pair: [Pair; 2],
    #[id(4)]
    wide: [Wide; 2],
    #[id(5)]
    control: u8,
    #[id(6)]
    trdc: u8,
    #[id(7)]
    t45cr: u8,
    #[id(8)]
    pub inputs: u8,
    #[id(9)]
    pub z80_irq: bool,
}
impl Timers {
    /// The register map resets TRUN, TRDC and T45CR to zero, so every counter
    /// and the prescaler are stopped at zero (note 7). The MCU sets the idle
    /// input levels itself.
    pub const RESET: Self = Self {
        run: 0,
        phase: 0,
        pair: [Pair::RESET; 2],
        wide: [Wide::RESET; 2],
        control: 0,
        trdc: 0,
        t45cr: 0,
        inputs: 0,
        // FF3 has not requested a Z80 interrupt.
        z80_irq: false,
    };

    pub fn next(&self) -> u64 {
        if self.run & 128 != 0 {
            256 - u64::from(self.phase % 256)
        } else {
            u64::MAX
        }
    }
    pub fn output(&self, n: u8) -> bool {
        match n {
            1 => self.pair[0].ff,
            3 => self.pair[1].ff,
            4 => self.wide[0].output,
            5 => self.wide[0].ff5,
            6 => self.wide[1].output,
            _ => false,
        }
    }
    pub fn falling(&self, src: Source) -> bool {
        self.wide[usize::from(src == Source::Int6)].capture_mode() == 2
    }
    fn changed(&mut self, i: usize, old: bool) {
        let new = self.pair[i].ff;
        if old == new {
            return;
        }
        if i == 1 {
            self.z80_irq |= new;
        } else {
            for w in &mut self.wide {
                if w.capture_mode() == 3 {
                    w.capture(usize::from(!new));
                }
            }
        }
    }
    fn pair_clock(&mut self, irq: &mut Interrupts, i: usize, low: bool, high: bool) -> u8 {
        let old = self.pair[i].ff;
        let hits = self.pair[i].clock(low, high, self.run >> (2 * i), self.control >> (4 * i));
        for n in 0..2 {
            if hits & (1 << n) != 0 {
                irq.request(BYTE_IRQ[2 * i + n]);
            }
        }
        self.changed(i, old);
        hits
    }
    pub fn prescaler(&self) -> bool {
        self.run & 128 != 0
    }
    /// Can the low counter supply SIO with T2 matches? In 16-bit
    /// mode only T3 matches. PWM with no selected period never matches.
    pub(super) fn t2_clocked(&self) -> bool {
        let mode = self.pair[1].mode;
        self.run & 0x84 == 0x84
            && mode & 3 != 0
            && mode >> 6 != 1
            && (mode >> 6 != 3 || mode & 0x30 != 0)
    }
    #[allow(clippy::cast_possible_truncation)] // With TRUN.7 set, delta ends at or before the next 256-tick tap.
    pub fn elapse(&mut self, irq: &mut Interrupts, delta: u64) -> bool {
        if self.run & 128 == 0 {
            return false;
        }
        self.phase = self.phase.wrapping_add(delta as u16);
        if self.phase % 256 != 0 {
            return false;
        }
        let mut t2 = false;
        for i in 0..2 {
            let mode = self.pair[i].mode;
            let hits = self.pair_clock(
                irq,
                i,
                tap(self.phase, mode, false),
                tap(self.phase, mode >> 2, true),
            );
            t2 |= i == 1 && hits & 1 != 0;
        }
        for (i, w) in self.wide.iter_mut().enumerate() {
            if self.run & (16 << i) != 0 && tap(self.phase, w.mode, false) {
                w.clock(irq, i, self.t45cr & (1 << i) != 0);
            }
        }
        t2
    }
    pub fn input(&mut self, irq: &mut Interrupts, pin: u8, high: bool, gated: bool) {
        if !matches!(pin, 0 | 4..=7) || (self.inputs & (1 << pin) != 0) == high {
            return;
        }
        self.inputs ^= 1 << pin;
        if gated {
            return;
        }
        if pin == 0 {
            if high && self.pair[0].mode & 3 == 0 {
                self.pair_clock(irq, 0, true, false);
            }
            return;
        }
        let i = usize::from((pin - 4) / 2);
        let w = &mut self.wide[i];
        match w.capture_mode() {
            1 if high => w.capture(usize::from(pin & 1)),
            2 if pin & 1 == 0 => w.capture(usize::from(!high)),
            _ => {}
        }
        if high && pin & 1 == 0 && w.mode & 3 == 0 && self.run & (16 << i) != 0 {
            w.clock(irq, i, self.t45cr & (1 << i) != 0);
        }
    }
    pub fn read(&self, a: u8) -> u8 {
        let i = usize::from(a >= 0x40);
        let w = &self.wide[i];
        match a {
            0x20 => self.run,
            0x24 => self.pair[0].mode,
            0x25 => self.control | 0xcc,
            0x28 => self.pair[1].mode,
            0x29 => self.trdc,
            0x3a => self.t45cr,
            0x34..=0x37 | 0x44..=0x47 => {
                w.capture[usize::from(a >> 1 & 1)].to_le_bytes()[usize::from(a & 1)]
            }
            0x38 | 0x48 => w.mode,
            0x39 => w.control | 0xc3,
            0x49 => w.control | 3,
            _ => 0,
        }
    }
    pub fn write(&mut self, a: u8, v: u8) {
        match a {
            0x20 => {
                self.run = v & 0xbf;
                if v & 128 == 0 {
                    self.phase = 0;
                }
                for i in 0..4 {
                    if v & (1 << i) == 0 {
                        self.pair[i / 2].count[i % 2] = 0;
                    }
                }
                for i in 0..2 {
                    if v & (16 << i) == 0 {
                        self.wide[i].count = 0;
                    }
                }
            }
            0x22..=0x24 | 0x26..=0x28 => {
                let i = usize::from(a >= 0x26);
                if a & 3 == 0 {
                    self.pair[i].mode = v;
                } else {
                    self.pair[i].write(a & 1 != 0, v, self.trdc & (1 << i) != 0);
                }
            }
            0x25 => {
                self.control = v & 0x33;
                for i in 0..2 {
                    let old = self.pair[i].ff;
                    self.pair[i].ff = command(old, v >> (4 * i + 2));
                    self.changed(i, old);
                }
            }
            0x29 => self.trdc = v & 3,
            0x3a => self.t45cr = v & 15,
            0x30..=0x39 | 0x40..=0x49 => {
                let i = usize::from(a >= 0x40);
                self.wide[i].write(a & 15, v, self.t45cr & (1 << i) != 0, i == 0);
            }
            _ => {}
        }
    }
}

impl Timers {
    /// A read-only copy for the debugger's viewers.
    pub(super) fn view(&self) -> super::view::TimersView {
        let pair = |p: &Pair| super::view::PairView {
            mode: p.mode,
            count: p.count,
            compare: p.compare,
            buffer: p.buffer,
            suspended: p.suspended,
            ff: p.ff,
        };
        let wide = |w: &Wide| super::view::WideView {
            mode: w.mode,
            control: w.control,
            count: w.count,
            compare: w.compare,
            buffer: w.buffer,
            capture: w.capture,
            output: w.output,
            ff5: w.ff5,
        };
        super::view::TimersView {
            run: self.run,
            phase: self.phase,
            pairs: [pair(&self.pair[0]), pair(&self.pair[1])],
            wide: [wide(&self.wide[0]), wide(&self.wide[1])],
            control: self.control,
            trdc: self.trdc,
            t45cr: self.t45cr,
            inputs: self.inputs,
            z80_irq: self.z80_irq,
        }
    }
}
