// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::{
    audio::Audio,
    lcd::{BusClaim, Lcd, LcdPixel},
    uart::{IRQ_BIT, Uart, UartDebugView},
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

/// Accepted timer clocks and terminal borrows, with one bit per timer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimerClocks {
    pub clocked: u8,
    pub borrowed: u8,
}

/// Cartridge pins driven by Mikey after the current register access.
#[derive(Clone, Copy)]
pub struct CartPins {
    pub strobe: bool,
    pub serial_data: bool,
    pub audin: Option<bool>,
}

/// Mikey timer, IRQ, GPIO, system-control, and refresh state persisted under chunk `MIKY` v1.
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
    refresh: u8,
    #[id(11)]
    lynx_ii: bool,
}

impl MikeyState {
    #[must_use]
    pub fn valid(&self, lynx_ii: bool) -> bool {
        self.lynx_ii == lynx_ii
            && self.phase < 1024
            && self.irq_mask & IRQ_BIT == 0
            && self.iodir <= 31
            && self.iodat <= 31
            && self.sysctl <= 3
            && self.timers.iter().enumerate().all(|(slot, timer)| {
                timer.status < 16
                    && (slot == 4
                        || (self.irq_mask & (1 << slot) != 0) == (timer.control & IRQ != 0))
            })
    }
}

/// Mikey's register file and timing continuation at an exclusive master tick,
/// with its LCD scanout (`LXLC`) and `ComLynx` UART (`LXUA`) attached.
#[derive(Clone, Copy)]
pub struct Mikey {
    state: MikeyState,
    lcd: Lcd,
    uart: Uart,
}

/// Side-effect-free snapshot of one Mikey hardware timer (`0..=7`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MikeyTimerView {
    pub backup: u8,
    pub control: u8,
    pub count: u8,
    pub status: u8,
    pub linked: u32,
}

/// Side-effect-free snapshot of Mikey's timers, prescaler, IRQs, GPIO, LCD, and UART.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent Mikey status latches.
pub struct MikeyDebugView {
    pub timers: [MikeyTimerView; 8],
    pub prescaler_phase: u16,
    pub irq_pending: u8,
    pub irq_mask: u8,
    pub irq_asserted: bool,
    pub iodir: u8,
    pub iodat: u8,
    pub sysctl: u8,
    pub sleeping: bool,
    pub suzy_done_pending: bool,
    pub refresh: u8,
    pub lynx_ii: bool,
    pub lcd: Lcd,
    pub uart: UartDebugView,
}

impl Mikey {
    /// Current 10-bit shared prescaler phase (`0..1024`), without side effects.
    #[must_use]
    pub const fn prescaler_phase(&self) -> u16 {
        self.state.phase
    }

    /// Side-effect-free debug snapshot of `ComLynx` UART state.
    #[must_use]
    pub fn uart_debug_view(&self) -> UartDebugView {
        self.uart.debug_view()
    }

    /// Side-effect-free debug snapshot of Mikey's complete internal state.
    #[must_use]
    pub fn debug_view(&self) -> MikeyDebugView {
        MikeyDebugView {
            timers: core::array::from_fn(|slot| {
                let timer = self.state.timers[slot];
                MikeyTimerView {
                    backup: timer.backup,
                    control: timer.control,
                    count: timer.count,
                    status: timer.status,
                    linked: timer.linked,
                }
            }),
            prescaler_phase: self.state.phase,
            irq_pending: self.state.irq_pending,
            irq_mask: self.state.irq_mask,
            irq_asserted: self.irq(),
            iodir: self.state.iodir,
            iodat: self.state.iodat,
            sysctl: self.state.sysctl,
            sleeping: self.state.sleeping,
            suzy_done_pending: self.state.done,
            refresh: self.state.refresh,
            lynx_ii: self.state.lynx_ii,
            lcd: self.lcd,
            uart: self.uart.debug_view(),
        }
    }

    #[must_use]
    pub fn power_on(lynx_ii: bool, seed: u8) -> Self {
        Self {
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
                refresh: 0,
                lynx_ii,
            },
            lcd: Lcd::power_on(),
            uart: Uart::COLD,
        }
    }

    /// Independent `MIKY`, `LXLC`, and `LXUA` continuations.
    #[must_use]
    pub const fn scalars(&self) -> (MikeyState, Lcd, Uart) {
        (self.state, self.lcd, self.uart)
    }

    /// Reassemble the chip from separately decoded continuations.
    #[must_use]
    pub const fn from_scalars(state: MikeyState, lcd: Lcd, uart: Uart) -> Self {
        Self { state, lcd, uart }
    }

    /// External `ComLynx` drive intent for a Phase-0 wire snapshot (true releases it).
    #[must_use]
    pub const fn tx_pin_drive(&self) -> bool {
        self.uart.pin_drive()
    }

    /// Local TX level, including TTL mode.
    #[must_use]
    pub const fn local_tx_high(&self) -> bool {
        self.uart.local_tx_high()
    }

    /// Earliest possible hardware UART bit edge, measured in ticks from the
    /// next unexecuted tick. CPU writes and power inputs require a new prediction.
    #[must_use]
    pub fn uart_deadline(&self) -> Option<u64> {
        if !self.powered() {
            return None;
        }
        let phase = self.state.phase + 1;
        if self.uart.turbo() {
            return Some(u64::from(TAPS[0].wrapping_sub(phase) & 15));
        }
        let timer = self.state.timers[4];
        if timer.control & COUNT == 0
            || (timer.control & (RELOAD | RESET_DONE) == 0 && timer.status & DONE != 0)
        {
            return None;
        }
        let selector = timer.control & SELECTOR;
        if selector == SELECTOR {
            // T2 can enqueue new borrows. Slot 4 is the earliest one
            // can be consumed, regardless of T0/T2's current settings.
            return Some(u64::from(4u16.wrapping_sub(phase) & 15));
        }
        let period = 16u16 << selector;
        let tap = TAPS[usize::from(selector)];
        let extra = self.uart.borrows_until_bit() - 1;
        if extra != 0 && timer.control & (RELOAD | RESET_DONE) == 0 {
            return None;
        }
        let reload = if timer.control & RELOAD == 0 {
            0
        } else {
            timer.backup
        };
        let clocks = u64::from(timer.count) + u64::from(extra) * (u64::from(reload) + 1);
        Some(u64::from(tap.wrapping_sub(phase) & (period - 1)) + u64::from(period) * clocks)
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

    /// Apply a software borrow using both linked Phase-0 pin levels, even if a
    /// hardware borrow earlier on the tick advanced TX.
    pub fn software_link_uart_borrow(&mut self, wire_high: bool, local_high: bool) {
        self.uart.timer4_borrow_with_local(wire_high, local_high);
        self.latch_uart_irq();
    }

    const fn latch_uart_irq(&mut self) {
        if self.uart.irq_level() {
            self.state.irq_pending |= IRQ_BIT;
        }
    }

    #[must_use]
    pub const fn state(&self) -> MikeyState {
        self.state
    }

    #[must_use]
    pub const fn lcd(&self) -> Lcd {
        self.lcd
    }

    #[must_use]
    pub const fn lcd_ref(&self) -> &Lcd {
        &self.lcd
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
        self.state.irq_pending & self.enabled_irq_mask() != 0
    }

    /// Timer and UART sources that can assert the board IRQ line.
    #[must_use]
    pub const fn enabled_irq_mask(&self) -> u8 {
        self.state.irq_mask | if self.uart.irq_enabled() { IRQ_BIT } else { 0 }
    }

    /// The receive overrun latch, sampled without reading or draining SERDAT.
    #[must_use]
    pub const fn uart_overrun(&self) -> bool {
        self.uart.overrun()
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

    /// Whether UART transmit state or tail flags can drive `tx_pin_drive()`.
    #[must_use]
    pub const fn uart_tx_active(&self) -> bool {
        self.uart.tx_active()
    }

    /// Earliest UART bit edge that can change `tx_pin_drive()` or wake a sleeping seat.
    #[must_use]
    pub fn uart_link_deadline(&self) -> Option<u64> {
        if !self.uart.tx_active() && !self.sleeping() {
            None
        } else {
            self.uart_deadline()
        }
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
        let t0 = state.state.timers[0];
        let t2 = state.state.timers[2];
        if t0.control & RELOAD != 0 && t2.control & SELECTOR == SELECTOR && t2.control & RELOAD != 0
        {
            let mut elapsed = 0u64;
            let drain = limit.min(48);
            while elapsed < drain && state.state.timers[2].linked != 0 {
                if state.tick_timers().field {
                    return Some(elapsed);
                }
                elapsed += 1;
            }
            if elapsed >= limit {
                return None;
            }
            if state.state.timers[2].linked == 0 {
                let horiz = state.state.timers[0];
                let vert = state.state.timers[2];
                let horiz_sel = horiz.control & SELECTOR;
                let period = 16u64 << horiz_sel;
                let mask = period - 1;
                let tap = u64::from(TAPS[usize::from(horiz_sel)]);
                let next_phase = u64::from((state.state.phase + 1) & 1023);
                let first_clock = tap.wrapping_sub(next_phase) & mask;
                let first_borrow = first_clock + u64::from(horiz.count) * period;
                let line_ticks = (u64::from(horiz.backup) + 1) * period;
                let total = elapsed
                    .saturating_add(first_borrow)
                    .saturating_add(u64::from(vert.count).saturating_mul(line_ticks));
                return (total < limit).then_some(total);
            }
            return (elapsed..limit).find(|_| state.tick_timers().field);
        }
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

    fn clock(&mut self, slot: usize, software: bool, edges: &mut Edges) -> bool {
        if !self.state.timers[slot].clock(software) {
            return false;
        }
        if slot != 4 {
            self.state.irq_pending |= 1 << slot;
        }
        match slot {
            0 => {
                let forced_rest = self.forced_rest();
                self.state.refresh = 0;
                edges.field = self.lcd.on_line_start(
                    self.state.timers[2].backup,
                    self.state.timers[2].count,
                    forced_rest,
                    self.state.lynx_ii,
                );
                self.link(2);
            }
            1 | 2 | 3 | 5 => self.link(slot + 2),
            4 => edges.timer4 = true,
            7 => edges.audio0 = true,
            _ => {}
        }
        true
    }

    fn clock_observable<const CAPTURE: bool>(
        &mut self,
        slot: usize,
        software: bool,
        edges: &mut Edges,
        clocks: &mut TimerClocks,
    ) {
        let before = if CAPTURE {
            self.state.timers[slot].count
        } else {
            0
        };
        let borrowed = self.clock(slot, software, edges);
        if CAPTURE {
            clocks.clocked |= u8::from(borrowed || self.state.timers[slot].count != before) << slot;
            clocks.borrowed |= u8::from(borrowed) << slot;
        }
    }

    /// Phase 2 of the board's tick: emit one timed pixel on the 12-tick grid.
    pub fn tick_pixel(&mut self) -> Option<LcdPixel> {
        let line_ticks = self.line_ticks();
        self.lcd.tick_pixel(line_ticks)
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
    #[inline]
    pub fn tick_timers_with_audio(&mut self, audio: &mut Audio) -> Edges {
        self.tick_timers_observable::<false>(audio, &mut TimerClocks::default())
            .0
    }

    /// Play-mode Phase 3 returning `(edges, audio_borrowed)`.
    #[inline]
    pub fn tick_timers_with_audio_play(&mut self, audio: &mut Audio) -> (Edges, bool) {
        self.tick_timers_observable::<false>(audio, &mut TimerClocks::default())
    }

    /// Tick phase 3 and return its accepted timer clocks for debugger telemetry.
    pub fn tick_timers_with_audio_observed(&mut self, audio: &mut Audio) -> (Edges, TimerClocks) {
        let mut clocks = TimerClocks::default();
        let (edges, _) = self.tick_timers_observable::<true>(audio, &mut clocks);
        (edges, clocks)
    }

    #[inline]
    fn clock_tap<const CAPTURE: bool>(
        &mut self,
        selector: u8,
        audio: &mut Audio,
        edges: &mut Edges,
        clocks: &mut TimerClocks,
    ) -> bool {
        for slot in 0..8 {
            if self.state.timers[slot].control & SELECTOR == selector {
                let mut step = Edges::default();
                self.clock_observable::<CAPTURE>(slot, false, &mut step, clocks);
                edges.field |= step.field;
                edges.timer4 |= step.timer4;
                edges.audio0 |= step.audio0;
                if step.audio0 {
                    audio.link_channel(0);
                }
            }
        }
        let (audio3_borrow, any_borrow) = audio.clock_prescaler_tracked(selector);
        if audio3_borrow {
            self.audio3_borrow();
        }
        any_borrow
    }

    #[inline]
    fn tick_timers_observable<const CAPTURE: bool>(
        &mut self,
        audio: &mut Audio,
        clocks: &mut TimerClocks,
    ) -> (Edges, bool) {
        let mut edges = Edges::default();
        let mut audio_borrowed = false;
        self.state.phase = (self.state.phase + 1) & 1023;
        let phase = self.state.phase;
        match phase & 15 {
            1 => {
                audio_borrowed |= self.clock_tap::<CAPTURE>(0, audio, &mut edges, clocks);
                if phase & 31 == 17 {
                    audio_borrowed |= self.clock_tap::<CAPTURE>(1, audio, &mut edges, clocks);
                }
                if phase == 897 {
                    audio_borrowed |= self.clock_tap::<CAPTURE>(6, audio, &mut edges, clocks);
                }
            }
            8 => {
                if phase & 63 == 56 {
                    audio_borrowed |= self.clock_tap::<CAPTURE>(2, audio, &mut edges, clocks);
                }
                if phase & 127 == 120 {
                    audio_borrowed |= self.clock_tap::<CAPTURE>(3, audio, &mut edges, clocks);
                    if phase & 255 == 120 {
                        audio_borrowed |= self.clock_tap::<CAPTURE>(4, audio, &mut edges, clocks);
                    }
                }
                if phase & 511 == 376 {
                    audio_borrowed |= self.clock_tap::<CAPTURE>(5, audio, &mut edges, clocks);
                }
            }
            _ => {}
        }
        let slot = usize::from(phase & 15);
        if let Some(timer) = self.state.timers.get_mut(slot) {
            timer.status &= !(IN | OUT);
            timer.clear_done();
            if timer.linked != 0 {
                timer.linked -= 1;
                if timer.control & SELECTOR == SELECTOR {
                    let mut step = Edges::default();
                    self.clock_observable::<CAPTURE>(slot, false, &mut step, clocks);
                    edges.field |= step.field;
                    edges.timer4 |= step.timer4;
                    edges.audio0 |= step.audio0;
                    if step.audio0 {
                        audio.link_channel(0);
                    }
                }
            }
        } else if slot < 12 {
            let (audio3_borrow, any_borrow) = audio.service_slot_tracked(slot - 8);
            audio_borrowed |= any_borrow;
            if audio3_borrow {
                self.audio3_borrow();
            }
        }
        (edges, audio_borrowed)
    }

    #[inline]
    fn clock_tap_no_audio(&mut self, selector: u8, edges: &mut Edges) {
        for slot in 0..8 {
            if self.state.timers[slot].control & SELECTOR == selector {
                self.clock(slot, false, edges);
            }
        }
    }

    /// Phase 3 of the board's tick.
    pub fn tick_timers(&mut self) -> Edges {
        let mut edges = Edges::default();
        self.state.phase = (self.state.phase + 1) & 1023;
        let phase = self.state.phase;
        match phase & 15 {
            1 => {
                self.clock_tap_no_audio(0, &mut edges);
                if phase & 31 == 17 {
                    self.clock_tap_no_audio(1, &mut edges);
                }
                if phase == 897 {
                    self.clock_tap_no_audio(6, &mut edges);
                }
            }
            8 => {
                if phase & 63 == 56 {
                    self.clock_tap_no_audio(2, &mut edges);
                }
                if phase & 127 == 120 {
                    self.clock_tap_no_audio(3, &mut edges);
                    if phase & 255 == 120 {
                        self.clock_tap_no_audio(4, &mut edges);
                    }
                }
                if phase & 511 == 376 {
                    self.clock_tap_no_audio(5, &mut edges);
                }
            }
            _ => {}
        }
        let slot = usize::from(phase & 15);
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

    /// Number of consecutive ticks with no Mikey LCD, refresh, timer, UART,
    /// audio, or wake event (assuming no CPU writes or power inputs).
    #[must_use]
    pub fn idle_ticks(&self, audio: &Audio) -> u64 {
        if (self.sleeping() && self.irq())
            || self.uart.has_tick_tail()
            || (self.uart.irq_level() && self.state.irq_pending & IRQ_BIT == 0)
        {
            return 0;
        }
        let line_ticks = self.line_ticks();
        let mut limit = self.lcd.next_event_ticks(line_ticks);
        if !self.lcd.coalesces_refresh() {
            let refresh_dt = if self.state.refresh == 0 {
                if self.lcd.elapsed() != 0 { 0 } else { 256 }
            } else {
                u64::from(256u16 - u16::from(self.state.refresh))
            };
            limit = limit.min(refresh_dt);
        }
        if limit == 0 {
            return 0;
        }
        let mut mask = if self.uart.turbo() { 1u16 << 1 } else { 0 };
        for (slot, timer) in self.state.timers.iter().enumerate() {
            let needs_done = timer.control & RESET_DONE != 0 && timer.status & DONE != 0;
            let sel = timer.control & SELECTOR;
            if (timer.control & COUNT != 0 || needs_done) && sel < SELECTOR {
                mask |= if matches!(sel, 0 | 1 | 6) {
                    1 << 1
                } else {
                    1 << 8
                };
            }
            if timer.linked != 0 || timer.status & (IN | OUT) != 0 || needs_done {
                mask |= 1u16 << slot;
            }
        }
        mask |= audio.active_slot_mask();
        if mask != 0 {
            let next_low = u32::from((self.state.phase + 1) & 15);
            limit = limit.min(u64::from(mask.rotate_right(next_low).trailing_zeros()));
        }
        limit
    }

    /// Advance phase, refresh counter, LCD elapsed tick, and UART echo holds
    /// across `ticks` idle ticks previously bounded by [`Self::idle_ticks`].
    ///
    /// # Panics
    /// Panics if `ticks` exceeds `u32::MAX`.
    pub fn fast_forward(&mut self, ticks: u64) {
        let phase = (u64::from(self.state.phase) + ticks) & 1023;
        self.state.phase = u16::try_from(phase).expect("10-bit phase");
        self.state.refresh = self.state.refresh.wrapping_add(ticks.to_le_bytes()[0]);
        self.lcd
            .fast_forward(u32::try_from(ticks).expect("bounded fast-forward"));
        self.uart.fast_forward(ticks);
    }

    fn line_ticks(&self) -> u32 {
        let horizontal = self.state.timers[0];
        (16 << (horizontal.control & SELECTOR)) * (u32::from(horizontal.backup) + 1)
    }

    /// The visible line fragment at this exclusive cut.
    #[must_use]
    pub fn visible_cut(&self) -> Option<(u8, u32, u32)> {
        self.lcd.visible_cut(self.line_ticks())
    }

    /// Horizontal sync position on the 60-tick `P4/H` grid.
    #[must_use]
    pub fn p4h_tick(&self) -> u32 {
        self.lcd.p4h_tick()
    }

    /// Phase 5, returning DRAM occupation in master ticks and whether it was an
    /// enabled 28-tick LCD DMA burst.
    pub fn tick_bus(&mut self, read: impl FnMut(u16) -> u8) -> BusClaim {
        let refresh_due = self.lcd.elapsed() != 0 && self.state.refresh == 0;
        self.state.refresh = self.state.refresh.wrapping_add(1);
        let claim = self.lcd.tick_dma(self.line_ticks(), read);
        if claim.ticks != 0 {
            return claim;
        }
        if refresh_due && !self.lcd.coalesces_refresh() {
            BusClaim::REFRESH
        } else {
            BusClaim::NONE
        }
    }

    #[must_use]
    pub fn read(&self, reg: u8, noexp: bool, audin: bool) -> u8 {
        match reg {
            0..=0x1f => {
                let timer = self.state.timers[usize::from(reg >> 2)];
                [timer.backup, timer.control, timer.count, timer.status][usize::from(reg & 3)]
            }
            0x20..=0x3f | 0x40..=0x44 | 0x50 | 0x84..=0x85 => 0,
            0x40..=0x50 if !self.state.lynx_ii => 0xfd,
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
                let outputs = self.state.iodat & if self.lcd.rest() { 31 } else { 23 };
                (inputs & !self.state.iodir) | (outputs & self.state.iodir)
            }
            0x8c => self.uart.status(),
            0x8d => self.uart.peek_data(),
            0x98 => 0xfd,
            0xa0..=0xaf => self.lcd.read_green(reg & 15),
            0xb0..=0xbf => self.lcd.read_bluered(reg & 15),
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
        self.write_observable::<false>(reg, data, suzy_eligible, &mut TimerClocks::default())
    }

    /// Write a register and return any software timer clock accepted by CTLB.
    pub fn write_observed(
        &mut self,
        reg: u8,
        data: u8,
        suzy_eligible: bool,
    ) -> (Edges, TimerClocks) {
        let mut clocks = TimerClocks::default();
        let edges = self.write_observable::<true>(reg, data, suzy_eligible, &mut clocks);
        (edges, clocks)
    }

    fn write_observable<const CAPTURE: bool>(
        &mut self,
        reg: u8,
        data: u8,
        suzy_eligible: bool,
        clocks: &mut TimerClocks,
    ) -> Edges {
        let mut edges = Edges::default();
        match reg {
            0..=0x1f => self.write_timer::<CAPTURE>(reg, data, &mut edges, clocks),
            0x80 => self.state.irq_pending &= !data,
            0x81 => self.state.irq_pending |= data,
            0x87 => self.state.sysctl = data & 3,
            0x8a => self.state.iodir = data & 31,
            0x8b => self.state.iodat = data & 31,
            0x8c => self.uart.write_control(data),
            0x8d => self.uart.write_data(data),
            0x90 => self.state.done = false,
            0x91 if data == 0 => {
                self.state.sleeping = suzy_eligible && !self.state.done && !self.irq();
            }
            0x92 => self.lcd.write_control(data),
            0x93 => self.lcd.write_pbkup(data),
            0x94 => self.lcd.write_dispadr_lo(data),
            0x95 => self.lcd.write_dispadr_hi(data),
            0x9c => self.uart.write_test(data),
            0xa0..=0xaf => self.lcd.write_green(reg & 15, data),
            0xb0..=0xbf => self.lcd.write_bluered(reg & 15, data),
            _ => {}
        }
        self.latch_uart_irq();
        self.lcd.note_rest_released(!self.forced_rest());
        edges
    }

    fn write_timer<const CAPTURE: bool>(
        &mut self,
        reg: u8,
        data: u8,
        edges: &mut Edges,
        clocks: &mut TimerClocks,
    ) {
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
                    self.clock_observable::<CAPTURE>(slot, true, edges, clocks);
                }
                self.state.timers[slot].status = data & DONE;
            }
        }
    }

    #[must_use]
    pub fn valid(&self, lynx_ii: bool) -> bool {
        self.state.valid(lynx_ii)
            && self.lcd.valid(lynx_ii)
            && self.uart.valid()
            && (!self.uart.irq_level() || self.state.irq_pending & IRQ_BIT != 0)
            && self.state.refresh == self.lcd.elapsed().to_le_bytes()[0]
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
            let claim = m.tick_bus(|_| 0x12);
            if claim == BusClaim::LCD_DMA {
                bursts[count] = tick;
                count += 1;
            } else {
                assert_eq!(claim, BusClaim::NONE);
            }
        }
        assert_eq!(
            bursts,
            [0, 636, 828, 1020, 1212, 1404, 1596, 1788, 1980, 2172, 2364]
        );
        assert_eq!(m.lcd_ref().dma_address(), 88);
        assert_eq!(m.p4h_tick(), 2528);
    }

    #[test]
    fn predict_field_matches_tick_simulation() {
        for sel in 0u8..=6 {
            for &phase in &[
                0u16, 1, 2, 16, 17, 55, 56, 119, 120, 375, 376, 896, 897, 1023,
            ] {
                for &linked in &[0u32, 1, 2] {
                    for &(t0_count, t0_backup, t2_count, t2_backup) in
                        &[(0, 0, 0, 0), (1, 3, 0, 2), (2, 5, 3, 4), (0, 2, 2, 3)]
                    {
                        let mut m = Mikey::power_on(true, 0);
                        m.state.phase = phase;
                        m.state.timers[0] = Timer {
                            backup: t0_backup,
                            control: RELOAD | COUNT | sel,
                            count: t0_count,
                            status: 0,
                            linked: 0,
                        };
                        m.state.timers[2] = Timer {
                            backup: t2_backup,
                            control: RELOAD | COUNT | SELECTOR,
                            count: t2_count,
                            status: 0,
                            linked,
                        };
                        for &limit in &[0u64, 1, 2, 16, 100, 400_000] {
                            let mut oracle = m;
                            let expected = (0..limit).find(|_| oracle.tick_timers().field);
                            assert_eq!(
                                m.predict_field(limit),
                                expected,
                                "sel={sel} phase={phase} linked={linked} t0=({t0_count},{t0_backup}) t2=({t2_count},{t2_backup}) limit={limit}"
                            );
                        }
                    }
                }
            }
        }
        // Fallback: non-reloading timer 0 and unlinked timer 2.
        let mut m = Mikey::power_on(true, 0);
        m.write(0, 10, false);
        m.write(2, 2, false);
        m.write(1, COUNT | 2, false);
        m.write(8, 3, false);
        m.write(10, 1, false);
        m.write(9, COUNT | SELECTOR, false);
        let mut oracle = m;
        assert_eq!(
            m.predict_field(50_000),
            (0..50_000).find(|_| oracle.tick_timers().field)
        );
    }

    #[test]
    fn idle_ticks_and_fast_forward_match_single_tick() {
        let setup = || {
            let mut m = Mikey::power_on(true, 0);
            m.write(0, 158, false);
            m.write(2, 158, false);
            m.write(1, RELOAD | COUNT, false);
            m.write(8, 104, false);
            m.write(10, 104, false);
            m.write(9, RELOAD | COUNT | SELECTOR, false);
            m.write(0x92, 0x0d, false);
            m.write(0x93, 41, false);
            let mut audio = Audio::power_on(true);
            audio.write(0x20, 32, m.timer7_period());
            audio.write(0x23, 1, m.timer7_period());
            audio.write(0x24, 31, m.timer7_period());
            audio.write(0x25, 0x18, m.timer7_period());
            (m, audio)
        };
        let (mut m_single, mut a_single) = setup();
        let (mut m_fast, mut a_fast) = setup();
        let horizon = 270_000u64;
        let mut t = 0u64;
        while t < horizon {
            let skip = m_fast.idle_ticks(&a_fast).min(horizon - t);
            if skip > 0 {
                for _ in 0..skip {
                    assert!(m_single.tick_pixel().is_none());
                    let _ = m_single.tick_timers_with_audio(&mut a_single);
                    m_single.tick_uart(true, false);
                    assert_eq!(m_single.tick_bus(|_| 0x12), BusClaim::NONE);
                }
                m_fast.fast_forward(skip);
                t += skip;
                continue;
            }
            let p_single = m_single.tick_pixel();
            let p_fast = m_fast.tick_pixel();
            assert_eq!(p_fast, p_single, "pixel mismatch at {t}");
            let e_single = m_single.tick_timers_with_audio(&mut a_single);
            let (e_fast, _) = m_fast.tick_timers_with_audio_play(&mut a_fast);
            assert_eq!(e_fast, e_single, "edges mismatch at {t}");
            m_single.tick_uart(true, e_single.timer4);
            m_fast.tick_uart(true, e_fast.timer4);
            let c_single = m_single.tick_bus(|_| 0x12);
            let c_fast = m_fast.tick_bus(|_| 0x12);
            assert_eq!(c_fast, c_single, "bus claim mismatch at {t}");
            assert_eq!(
                top_state::scalar_hash([0; 4], CHUNK, &m_fast.state()),
                top_state::scalar_hash([0; 4], CHUNK, &m_single.state()),
                "state mismatch at {t}"
            );
            assert_eq!(
                top_state::scalar_hash([0; 4], *b"LXLC", &m_fast.lcd()),
                top_state::scalar_hash([0; 4], *b"LXLC", &m_single.lcd()),
                "lcd mismatch at {t}"
            );
            assert_eq!(a_fast, a_single, "audio mismatch at {t}");
            t += 1;
        }
    }
}
