// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::{
    audio::Audio,
    uart::{IRQ_BIT, Uart},
};

const TAPS: [u16; 7] = [1, 17, 56, 120, 120, 376, 897];
const SELECTOR: u8 = 7;
const COUNT: u8 = 8;
const RELOAD: u8 = 16;
const RESET_DONE: u8 = 64;
const IRQ: u8 = 128;
const DONE: u8 = 8;
const LAST: u8 = 4;
const IN: u8 = 2;
const OUT: u8 = 1;

pub const CHUNK: [u8; 4] = *b"MIKY";
pub const VERSION: u16 = 1;

#[derive(Clone, Copy, Pod)]
struct Timer {
    #[id(1)]
    backup: u8,
    #[id(2)]
    control: u8,
    #[id(3)]
    count: u8,
    #[id(4)]
    status: u8,
    #[id(5)]
    linked: u32,
}

impl Timer {
    const COLD: Self = Self {
        backup: 0,
        control: 0,
        count: 0,
        status: 0,
        linked: 0,
    };

    const fn clear_done(&mut self) {
        if self.control & RESET_DONE != 0 {
            self.status &= !DONE;
        }
    }

    fn clock(&mut self, software: bool) -> bool {
        self.clear_done();
        if (!software && self.control & COUNT == 0)
            || (self.control & RELOAD == 0 && self.status & DONE != 0)
        {
            return false;
        }
        let terminal = self.count == 0;
        self.status |= IN;
        if self.control & SELECTOR != SELECTOR {
            self.status = (self.status & !LAST) | (u8::from(terminal) * LAST);
        }
        if terminal {
            self.status |= DONE | OUT;
            if self.control & RELOAD != 0 {
                self.count = self.backup;
            }
        } else {
            self.count -= 1;
        }
        terminal
    }
}

/// Timer and display timing events for one master tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub field: bool,
    pub timer4: bool,
    pub audio0: bool,
}

/// Cartridge pins driven by Mikey after the current register access.
#[derive(Clone, Copy)]
pub struct CartPins {
    pub strobe: bool,
    pub serial_data: bool,
    pub audin: Option<bool>,
}

#[derive(Clone, Copy, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent LCD timing latches.
struct Display {
    #[id(1)]
    control: u8,
    #[id(2)]
    pbkup: u8,
    #[id(3)]
    base: u16,
    #[id(4)]
    latched: u16,
    #[id(5)]
    address: u16,
    #[id(6)]
    elapsed: u32,
    #[id(7)]
    refresh: u8,
    #[id(8)]
    visible: bool,
    #[id(9)]
    rest: bool,
    #[id(10)]
    released_rest: bool,
    #[id(11)]
    blanked: bool,
    #[id(12)]
    initial: bool,
    #[id(13)]
    group: u8,
    #[id(14)]
    half: u8,
    #[id(15)]
    pens: [u8; 32],
    #[id(16)]
    raster: u8,
}

impl Display {
    const COLD: Self = Self {
        control: 0,
        pbkup: 0,
        base: 0,
        latched: 0,
        address: 0,
        elapsed: 0,
        refresh: 0,
        visible: false,
        rest: false,
        released_rest: false,
        blanked: false,
        initial: false,
        group: 0,
        half: 0,
        pens: [0; 32],
        raster: 0,
    };

    fn line(&mut self, vertical: Timer, forced_rest: bool, lynx_ii: bool) -> bool {
        self.elapsed = 0;
        self.refresh = 0;
        self.group = 0;
        let first = vertical.backup.saturating_sub(2).min(102);
        self.visible = (1..=first).contains(&vertical.count);
        self.initial = self.visible && vertical.count == first;
        self.raster = first.saturating_sub(vertical.count);
        if self.initial {
            self.address = self.latched | if self.control & 2 != 0 { 3 } else { 0 };
            self.half = 0;
        }
        if vertical.count == 0 {
            self.rest = true;
            self.blanked = !lynx_ii && !self.released_rest && forced_rest;
            self.released_rest = !forced_rest;
            true
        } else {
            if vertical.count == vertical.backup {
                self.rest = false;
            } else if vertical.backup.checked_sub(1) == Some(vertical.count) {
                self.latched = self.base & !3;
            } else if self.visible && vertical.count == first - 1 {
                self.rest = true;
            }
            false
        }
    }

    fn burst(&mut self, mut read: impl FnMut(u16) -> u8) -> u8 {
        let start = usize::from(self.half) * 16;
        self.half ^= 1;
        if self.control & 1 == 0 {
            self.pens[start..start + 16].fill(0);
            return 0;
        }
        let flip = self.control & 2 != 0;
        for pair in self.pens[start..start + 16].chunks_exact_mut(2) {
            let byte = read(self.address);
            if flip {
                self.address = self.address.wrapping_sub(1);
                pair.copy_from_slice(&[byte & 15, byte >> 4]);
            } else {
                self.address = self.address.wrapping_add(1);
                pair.copy_from_slice(&[byte >> 4, byte & 15]);
            }
        }
        28
    }

    fn bus(&mut self, offset: u32, read: impl FnMut(u16) -> u8) -> u8 {
        let refresh_due = self.elapsed != 0 && self.refresh == 0;
        let initial = core::mem::take(&mut self.initial);
        let regular = self.visible
            && self.group < 10
            && self.elapsed >= offset + 12 + 192 * u32::from(self.group);
        self.group += u8::from(regular);
        self.elapsed = self.elapsed.wrapping_add(1);
        self.refresh = self.refresh.wrapping_add(1);
        if initial || regular {
            let delay = self.burst(read);
            if delay != 0 {
                return delay;
            }
        }
        if refresh_due && (!self.visible || self.control & 1 == 0) {
            4
        } else {
            0
        }
    }
}

/// Mikey's timer, display, I/O and interrupt continuation (MIKY v1).
#[derive(Clone, Copy, Pod)]
pub struct MikeyState {
    #[id(1)]
    timers: [Timer; 8],
    #[id(2)]
    phase: u16,
    #[id(3)]
    irq_pending: u8,
    #[id(4)]
    irq_mask: u8,
    #[id(5)]
    iodir: u8,
    #[id(6)]
    iodat: u8,
    #[id(7)]
    sysctl: u8,
    #[id(8)]
    sleeping: bool,
    #[id(9)]
    done: bool,
    #[id(10)]
    display: Display,
    #[id(11)]
    green: [u8; 16],
    #[id(12)]
    bluered: [u8; 16],
    #[id(13)]
    lynx_ii: bool,
}

/// Mikey with its ComLynx UART attached.
#[derive(Clone, Copy)]
pub struct Mikey {
    state: MikeyState,
    uart: Uart,
}

impl Mikey {
    #[must_use]
    pub fn power_on(lynx_ii: bool, seed: u8) -> Self {
        Self {
            uart: Uart::COLD,
            state: MikeyState {
                timers: [Timer::COLD; 8],
                phase: u16::from(seed % 7 + 1),
                irq_pending: 0,
                irq_mask: 0,
                iodir: 0,
                iodat: 0,
                sysctl: 2,
                sleeping: false,
                done: true,
                display: Display::COLD,
                green: [15; 16],
                bluered: [255; 16],
                lynx_ii,
            },
        }
    }

    /// Independent MIKY and LXUA continuations.
    #[must_use]
    pub const fn scalars(&self) -> (MikeyState, Uart) {
        (self.state, self.uart)
    }

    /// Reassemble the chip from separately decoded continuations.
    #[must_use]
    pub const fn from_scalars(state: MikeyState, uart: Uart) -> Self {
        Self { state, uart }
    }

    /// External ComLynx drive intent for a Phase-0 wire snapshot (true releases it).
    #[must_use]
    pub const fn tx_pin_drive(&self) -> bool {
        self.uart.pin_drive()
    }

    /// Phase 4. Sample the Phase-0 wire before staging the next transmit level.
    pub fn tick_uart(&mut self, resolved_wire_high: bool, timer4_borrow: bool) {
        self.uart.tick(
            resolved_wire_high,
            timer4_borrow,
            self.state.phase & 15 == TAPS[0],
        );
        self.latch_uart_irq();
    }

    /// Apply a Timer 4 terminal borrow caused by a Phase-7 software timer write.
    pub fn software_uart_borrow(&mut self, resolved_wire_high: bool) {
        self.uart.timer4_borrow(resolved_wire_high);
        self.latch_uart_irq();
    }

    const fn latch_uart_irq(&mut self) {
        if self.uart.irq_level() {
            self.state.irq_pending |= IRQ_BIT;
        }
    }

    /// Arbitration wait using the phase already advanced for the grant tick.
    #[must_use]
    pub fn wait(&self, reg: u8) -> u64 {
        let slot = match reg {
            0..=0x1f => reg >> 2,
            0x20..=0x3f => 8 + ((reg - 0x20) >> 3),
            _ => return 0,
        };
        u64::from(slot.wrapping_sub(self.state.phase.to_le_bytes()[0]) & 15)
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        let mask = self.state.irq_mask | if self.uart.irq_enabled() { IRQ_BIT } else { 0 };
        self.state.irq_pending & mask != 0
    }

    #[must_use]
    pub const fn powered(&self) -> bool {
        self.state.sysctl & 2 != 0
    }

    #[must_use]
    pub const fn sleeping(&self) -> bool {
        self.state.sleeping
    }

    #[must_use]
    pub const fn done_pending(&self) -> bool {
        self.state.done
    }

    pub const fn suzy_done(&mut self) {
        self.state.done = true;
        self.state.sleeping = false;
    }

    /// Returns true on an IRQ wake that suspends Suzy for the rest of the tick.
    pub const fn wake_irq(&mut self) -> bool {
        if self.state.sleeping && self.irq() {
            self.state.sleeping = false;
            return true;
        }
        false
    }

    #[must_use]
    pub const fn cart_pins(&self) -> CartPins {
        CartPins {
            strobe: self.state.sysctl & 1 != 0,
            serial_data: self.state.iodat & 2 != 0,
            audin: if self.state.iodir & 16 != 0 {
                Some(self.state.iodat & 16 != 0)
            } else {
                None
            },
        }
    }

    const fn forced_rest(&self) -> bool {
        self.state.iodir & 8 != 0 && self.state.iodat & 8 == 0
    }

    /// Field prediction uses the same clocks and link service as live execution.
    /// The returned offset is measured from the next unexecuted tick.
    #[must_use]
    pub fn predict_field(self, limit: u64) -> Option<u64> {
        if !self.powered()
            || self.state.timers[0].control & COUNT == 0
            || self.state.timers[0].control & SELECTOR == SELECTOR
            || self.state.timers[2].control & COUNT == 0
        {
            return None;
        }
        let mut state = self;
        (0..limit).find(|_| state.tick_timers().field)
    }

    /// Queue the odd ring's return edge for slot 1 (the audio chip cut).
    pub fn audio3_borrow(&mut self) {
        self.link(1);
    }

    fn link(&mut self, slot: usize) {
        let timer = &mut self.state.timers[slot];
        timer.linked = timer.linked.saturating_add(1);
        timer.status |= IN;
    }

    fn clock(&mut self, slot: usize, software: bool, edges: &mut Edges) {
        if !self.state.timers[slot].clock(software) {
            return;
        }
        if slot != 4 {
            self.state.irq_pending |= 1 << slot;
        }
        match slot {
            0 => {
                let forced_rest = self.forced_rest();
                edges.field =
                    self.state
                        .display
                        .line(self.state.timers[2], forced_rest, self.state.lynx_ii);
                self.link(2);
            }
            1 | 2 | 3 | 5 => self.link(slot + 2),
            4 => edges.timer4 = true,
            7 => edges.audio0 = true,
            _ => {}
        }
    }

    /// Effective borrow period of Timer 7 in master ticks, walking the odd
    /// timer chain `T1 -> T3 -> T5 -> T7` for audio ultrasonic cutoff checks.
    #[must_use]
    pub fn timer7_period(&self) -> Option<u32> {
        let mut prev: Option<u32> = None;
        for slot in [1, 3, 5, 7] {
            let timer = self.state.timers[slot];
            prev = if timer.control & COUNT == 0 {
                None
            } else {
                let src = timer.control & SELECTOR;
                let base = if src < SELECTOR {
                    Some(16u32 << src)
                } else {
                    prev
                };
                base.map(|p| p.saturating_mul(u32::from(timer.backup) + 1))
            };
        }
        prev
    }

    /// Phase 3 of the board's tick with the four audio channels attached.
    pub fn tick_timers_with_audio(&mut self, audio: &mut Audio) -> Edges {
        let mut edges = Edges::default();
        self.state.phase = (self.state.phase + 1) & 1023;
        for (selector, tap) in (0u8..).zip(TAPS) {
            if self.state.phase & ((16 << selector) - 1) == tap {
                for slot in 0..8 {
                    if self.state.timers[slot].control & SELECTOR == selector {
                        let mut step = Edges::default();
                        self.clock(slot, false, &mut step);
                        edges.field |= step.field;
                        edges.timer4 |= step.timer4;
                        edges.audio0 |= step.audio0;
                        if step.audio0 {
                            audio.link_channel(0);
                        }
                    }
                }
                if audio.clock_prescaler(selector) {
                    self.audio3_borrow();
                }
            }
        }
        let slot = usize::from(self.state.phase & 15);
        if let Some(timer) = self.state.timers.get_mut(slot) {
            timer.status &= !(IN | OUT);
            timer.clear_done();
            if timer.linked != 0 {
                timer.linked -= 1;
                if timer.control & SELECTOR == SELECTOR {
                    let mut step = Edges::default();
                    self.clock(slot, false, &mut step);
                    edges.field |= step.field;
                    edges.timer4 |= step.timer4;
                    edges.audio0 |= step.audio0;
                    if step.audio0 {
                        audio.link_channel(0);
                    }
                }
            }
        } else if slot < 12 && audio.service_slot(slot - 8) {
            self.audio3_borrow();
        }
        edges
    }

    /// Phase 3 of the board's tick.
    pub fn tick_timers(&mut self) -> Edges {
        let mut edges = Edges::default();
        self.state.phase = (self.state.phase + 1) & 1023;
        for (selector, tap) in (0u8..).zip(TAPS) {
            if self.state.phase & ((16 << selector) - 1) == tap {
                for slot in 0..8 {
                    if self.state.timers[slot].control & SELECTOR == selector {
                        self.clock(slot, false, &mut edges);
                    }
                }
            }
        }
        let slot = usize::from(self.state.phase & 15);
        if let Some(timer) = self.state.timers.get_mut(slot) {
            timer.status &= !(IN | OUT);
            timer.clear_done();
            if timer.linked != 0 {
                timer.linked -= 1;
                if timer.control & SELECTOR == SELECTOR {
                    self.clock(slot, false, &mut edges);
                }
            }
        }
        edges
    }

    fn line_ticks(&self) -> u32 {
        let horizontal = self.state.timers[0];
        (16 << (horizontal.control & SELECTOR)) * (u32::from(horizontal.backup) + 1)
    }

    /// The visible line fragment at this exclusive cut.
    #[must_use]
    pub fn visible_cut(&self) -> Option<(u8, u32, u32)> {
        let ticks = self.line_ticks();
        (self.state.display.visible && self.state.display.elapsed < ticks).then_some((
            self.state.display.raster,
            self.state.display.elapsed,
            ticks,
        ))
    }

    /// Horizontal sync position on the 60-tick P4/H grid.
    #[must_use]
    pub fn p4h_tick(&self) -> u32 {
        8 + (u32::from(self.state.display.pbkup) + 1) * 60
    }

    /// Phase 5, returning DRAM occupation in master ticks.
    pub fn tick_bus(&mut self, read: impl FnMut(u16) -> u8) -> u8 {
        self.state
            .display
            .bus(self.line_ticks().saturating_sub(1920), read)
    }

    #[must_use]
    pub fn read(&self, reg: u8, noexp: bool, audin: bool) -> u8 {
        match reg {
            0..=0x1f => {
                let timer = self.state.timers[usize::from(reg >> 2)];
                [timer.backup, timer.control, timer.count, timer.status][usize::from(reg & 3)]
            }
            0x20..=0x3f => 0,
            0x40..=0x50 if !self.state.lynx_ii => 0xfd,
            0x40..=0x44 | 0x50 | 0x84..=0x85 => 0,
            0x80 | 0x81 => self.state.irq_pending,
            0x86 | 0x87 => 0x80,
            0x88 => {
                if self.state.lynx_ii {
                    2
                } else {
                    1
                }
            }
            0x8b => {
                let inputs = 1 | (u8::from(noexp) << 2) | (u8::from(audin) << 4);
                let outputs = self.state.iodat & if self.state.display.rest { 31 } else { 23 };
                (inputs & !self.state.iodir) | (outputs & self.state.iodir)
            }
            0x8c => self.uart.status(),
            0x8d => self.uart.peek_data(),
            0x98 => 0xfd,
            0xa0..=0xaf => self.state.green[usize::from(reg & 15)],
            0xb0..=0xbf => self.state.bluered[usize::from(reg & 15)],
            _ => 0xff,
        }
    }

    /// Bus read. SERDAT advances the receive queue, unlike a debugger peek.
    pub fn read_bus(&mut self, reg: u8, noexp: bool, audin: bool) -> u8 {
        if reg == 0x8d {
            self.uart.read_data()
        } else {
            self.read(reg, noexp, audin)
        }
    }

    pub fn write(&mut self, reg: u8, data: u8, suzy_eligible: bool) -> Edges {
        let mut edges = Edges::default();
        match reg {
            0..=0x1f => self.write_timer(reg, data, &mut edges),
            0x80 => self.state.irq_pending &= !data,
            0x81 => self.state.irq_pending |= data,
            0x87 => self.state.sysctl = data & 3,
            0x8a => self.state.iodir = data & 31,
            0x8b => self.state.iodat = data & 31,
            0x8c => self.uart.write_control(data),
            0x8d => self.uart.write_data(data),
            0x90 => self.state.done = false,
            0x91 if data == 0 => {
                self.state.sleeping = suzy_eligible && !self.state.done && !self.irq()
            }
            0x92 => self.state.display.control = data & 15,
            0x93 => self.state.display.pbkup = data,
            0x94 => self.state.display.base = (self.state.display.base & 0xff00) | u16::from(data),
            0x95 => {
                self.state.display.base =
                    (self.state.display.base & 0x00ff) | (u16::from(data) << 8)
            }
            0x9c => self.uart.write_test(data),
            0xa0..=0xaf => self.state.green[usize::from(reg & 15)] = data & 15,
            0xb0..=0xbf => self.state.bluered[usize::from(reg & 15)] = data,
            _ => {}
        }
        self.latch_uart_irq();
        self.state.display.released_rest |= !self.forced_rest();
        edges
    }

    fn write_timer(&mut self, reg: u8, data: u8, edges: &mut Edges) {
        let slot = usize::from(reg >> 2);
        let timer = &mut self.state.timers[slot];
        match reg & 3 {
            0 => timer.backup = data,
            1 => {
                if (timer.control ^ data) & SELECTOR != 0 || (!timer.control & data) & COUNT != 0 {
                    timer.linked = 0;
                }
                timer.control = data;
                timer.clear_done();
                if slot != 4 {
                    let bit = 1 << slot;
                    self.state.irq_mask =
                        (self.state.irq_mask & !bit) | (u8::from(data & IRQ != 0) << slot);
                }
            }
            2 => timer.count = data,
            _ => {
                if data & !timer.status & IN != 0 {
                    self.clock(slot, true, edges);
                }
                self.state.timers[slot].status = data & DONE;
            }
        }
    }

    #[must_use]
    pub fn valid(&self, lynx_ii: bool) -> bool {
        self.state.lynx_ii == lynx_ii
            && self.state.phase < 1024
            && self.state.irq_mask & IRQ_BIT == 0
            && self.uart.valid()
            && (!self.uart.irq_level() || self.state.irq_pending & IRQ_BIT != 0)
            && self.state.iodir <= 31
            && self.state.iodat <= 31
            && self.state.sysctl <= 3
            && self.state.display.control <= 15
            && self.state.display.latched & 3 == 0
            && self.state.display.refresh == self.state.display.elapsed.to_le_bytes()[0]
            && self.state.display.raster <= 102
            && self.state.display.group <= 10
            && self.state.display.half <= 1
            && self
                .state
                .display
                .pens
                .iter()
                .chain(&self.state.green)
                .all(|&pen| pen < 16)
            && self.state.timers.iter().enumerate().all(|(slot, timer)| {
                timer.status < 16
                    && (slot == 4
                        || (self.state.irq_mask & (1 << slot) != 0) == (timer.control & IRQ != 0))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_and_level_reset_done() {
        let mut m = Mikey::power_on(true, 0);
        m.write(1, IRQ | COUNT, false);
        assert!(m.predict_field(1).is_none());
        for _ in 0..16 {
            m.tick_timers();
        }
        assert!(m.irq());
        assert_eq!(m.read(3, true, true) & DONE, DONE);
        m.write(0x80, 1, false);
        for _ in 0..16 {
            m.tick_timers();
        }
        assert!(!m.irq());
        m.write(1, IRQ | COUNT | RESET_DONE, false);
        for _ in 0..16 {
            m.tick_timers();
        }
        assert!(m.irq());
        m.write(0x80, 1, false);
        for _ in 0..16 {
            m.tick_timers();
        }
        assert!(m.irq());
    }

    #[test]
    fn lcd_initial_fetch_and_regular_bursts_leave_refresh_coalesced() {
        let mut m = Mikey::power_on(true, 0);
        m.write(0, 158, false);
        m.write(8, 104, false);
        m.write(10, 102, false);
        m.write(0x92, 0x0d, false);
        m.write(0x93, 41, false);
        m.write(3, IN, false);
        let mut bursts = [0; 11];
        let mut count = 0;
        for tick in 0..2544 {
            match m.tick_bus(|_| 0x12) {
                28 => {
                    bursts[count] = tick;
                    count += 1;
                }
                0 => {}
                delay => panic!("unexpected bus delay {delay}"),
            }
        }
        assert_eq!(
            bursts,
            [0, 636, 828, 1020, 1212, 1404, 1596, 1788, 1980, 2172, 2364]
        );
        assert_eq!(m.state.display.address, 88);
        assert_eq!(m.p4h_tick(), 2528);
    }
}
