// SPDX-License-Identifier: MPL-2.0
//! Read-only Mikey panel projection and telemetry staged by the Lynx observer.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::{
    Apply, System,
    lynx::{FIELD_MAX, Lynx, LynxDebugExt, MikeyDebugView, UartDebugView},
};
use top_host_api::{
    LYNX_EVEN_TIMER_CHAIN, LYNX_ODD_TIMER_RING, LynxMikeyColor, LynxMikeyGpio, LynxMikeyHistory,
    LynxMikeyInterrupts, LynxMikeyLcd, LynxMikeyPin, LynxMikeyPinState, LynxMikeyUart,
    LynxMikeyView, LynxPaletteChange, LynxTimerClock, LynxTimerNode, LynxTimerRow, LynxTimerTick,
};

const TIMER_CAPACITY: usize = 4096;
const PALETTE_CAPACITY: usize = 1024;
// An armed pass can emit two timer samples per master tick, plus the tie probe.
#[allow(clippy::cast_possible_truncation)] // FIELD_MAX (400_000) fits in usize on all supported targets.
const MAX_PENDING: usize = 2 * (FIELD_MAX as usize + 1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HistoryMark {
    len: usize,
    dropped: u64,
}

struct History<T> {
    retained: VecDeque<T>,
    pending: Vec<T>,
    pending_dropped: u64,
    dropped: u64,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            retained: VecDeque::new(),
            pending: Vec::new(),
            pending_dropped: 0,
            dropped: 0,
        }
    }
}

impl<T> History<T> {
    fn stage(&mut self, entry: T) {
        if self.pending.len() < MAX_PENDING {
            self.pending.push(entry);
        } else {
            self.pending_dropped = self.pending_dropped.saturating_add(1);
        }
    }

    fn mark(&self) -> HistoryMark {
        HistoryMark {
            len: self.pending.len(),
            dropped: self.pending_dropped,
        }
    }

    fn rewind(&mut self, mark: HistoryMark) {
        self.pending.truncate(mark.len);
        self.pending_dropped = mark.dropped;
    }

    fn commit(&mut self, capacity: usize) {
        let evicted = (self.retained.len() + self.pending.len()).saturating_sub(capacity);
        self.dropped = self
            .dropped
            .saturating_add(evicted as u64)
            .saturating_add(self.pending_dropped);
        let old = evicted.min(self.retained.len());
        drop(self.retained.drain(..old));
        self.retained.extend(self.pending.drain(evicted - old..));
        self.discard();
    }

    fn discard(&mut self) {
        self.pending.clear();
        self.pending_dropped = 0;
    }
}

#[derive(Default)]
pub(crate) struct MikeyCollector {
    timers: History<LynxTimerTick>,
    palette: History<LynxPaletteChange>,
}

impl MikeyCollector {
    pub(crate) fn stage_timer(&mut self, event: &Apply) {
        let [clocked, borrowed, ..] = event.written.to_le_bytes();
        self.timers.stage(LynxTimerTick {
            tick: event.at.edge,
            prescaler_phase: u16::try_from(event.sampled).expect("Mikey prescaler phase"),
            clocked,
            borrowed,
            software: event.order != 0,
        });
    }

    pub(crate) fn stage_palette(&mut self, event: &Apply) {
        let [pixel, line, ..] = event.addr.to_le_bytes();
        self.palette.stage(LynxPaletteChange {
            tick: event.at.edge,
            line,
            pixel,
            index: event.order,
            old_gbr: u16::try_from(event.sampled).expect("old 12-bit palette color"),
            new_gbr: u16::try_from(event.written).expect("new 12-bit palette color"),
        });
    }

    pub(crate) fn mark(&self) -> [HistoryMark; 2] {
        [self.timers.mark(), self.palette.mark()]
    }

    pub(crate) fn rewind(&mut self, [timers, palette]: [HistoryMark; 2]) {
        self.timers.rewind(timers);
        self.palette.rewind(palette);
    }

    pub(crate) fn commit(&mut self) {
        self.timers.commit(TIMER_CAPACITY);
        self.palette.commit(PALETTE_CAPACITY);
    }

    pub(crate) fn discard(&mut self) {
        self.timers.discard();
        self.palette.discard();
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn history(&self) -> LynxMikeyHistory {
        LynxMikeyHistory {
            timer_ticks: self.timers.retained.iter().copied().collect(),
            palette_changes: self.palette.retained.iter().copied().collect(),
            dropped_timer_ticks: self.timers.dropped,
            dropped_palette_changes: self.palette.dropped,
        }
    }
}

fn link_source(timer: u8) -> Option<LynxTimerNode> {
    let node = LynxTimerNode::Timer(timer);
    LYNX_EVEN_TIMER_CHAIN
        .windows(2)
        .find_map(|edge| (edge[1] == node).then_some(edge[0]))
        .or_else(|| {
            LYNX_ODD_TIMER_RING
                .iter()
                .position(|&n| n == node)
                .map(|i| {
                    LYNX_ODD_TIMER_RING
                        [(i + LYNX_ODD_TIMER_RING.len() - 1) % LYNX_ODD_TIMER_RING.len()]
                })
        })
}

fn timers(view: &MikeyDebugView) -> [LynxTimerRow; 8] {
    core::array::from_fn(|i| {
        let timer = view.timers[i];
        let selector = timer.control & 7;
        let clock = if selector < 7 {
            LynxTimerClock::Prescaler {
                period_ticks: 16 << selector,
            }
        } else {
            LynxTimerClock::Linked {
                source: link_source(u8::try_from(i).expect("timer index")),
            }
        };
        let irq_bit = (1 << i) & !0x10;
        LynxTimerRow {
            clock,
            bkup: timer.backup,
            cnt: timer.count,
            ctla: timer.control,
            ctlb: timer.status,
            queued_links: timer.linked,
            borrow_in: timer.status & 2 != 0,
            borrow_out: timer.status & 1 != 0,
            done: timer.status & 8 != 0,
            last_clock: timer.status & 4 != 0,
            irq_enabled: view.irq_mask & irq_bit != 0,
            irq_pending: view.irq_pending & irq_bit != 0,
        }
    })
}

fn uart(view: UartDebugView) -> LynxMikeyUart {
    LynxMikeyUart {
        serctl: view.status,
        control: view.control,
        serdat: view.rx_head_data,
        turbo: view.turbo,
        divider: view.divider,
        tx_busy: view.tx_busy,
        tx_hold: view.tx_hold,
        tx_ready_delay: view.tx_ready_delay,
        staged_tx_high: view.staged_tx_high,
        rx_next: view.rx_next,
        rx_len: view.rx_len,
        rx_head_flags: view.rx_head_flags,
        rx_head_echo_hold: view.rx_head_echo_hold,
        rx_hold_data: view.rx_hold_data,
        rx_hold_flags: view.rx_hold_flags,
        overrun: view.overrun,
        parity_error: view.status & 0x10 != 0,
        framing_error: view.status & 0x04 != 0,
        irq_level: view.irq_level,
    }
}

pub(crate) fn snapshot(system: &System<Lynx>, history: Option<LynxMikeyHistory>) -> LynxMikeyView {
    let view = system.lynx_mikey_debug();
    let lcd = &view.lcd;
    let resolved_iodat = system.lynx_peek_mikey(0x8b);
    let pin_names = [
        LynxMikeyPin::ExternalPower,
        LynxMikeyPin::CartAddressData,
        LynxMikeyPin::NoExp,
        LynxMikeyPin::Rest,
        LynxMikeyPin::Audin,
    ];
    LynxMikeyView {
        cut: system.cut(),
        timers: timers(&view),
        prescaler_phase: view.prescaler_phase,
        interrupts: LynxMikeyInterrupts {
            intrst: view.irq_pending,
            intset: view.irq_pending,
            timer_mask: view.irq_mask,
            effective_mask: view.irq_mask | (u8::from(view.uart.control & 0xc0 != 0) << 4),
            irq_asserted: view.irq_asserted,
        },
        uart: uart(view.uart),
        gpio: LynxMikeyGpio {
            iodir: view.iodir,
            iodat: view.iodat,
            resolved_iodat,
            pins: core::array::from_fn(|i| LynxMikeyPinState {
                pin: pin_names[i],
                output: view.iodir & (1 << i) != 0,
                high: resolved_iodat & (1 << i) != 0,
            }),
        },
        lcd: LynxMikeyLcd {
            dispctl: lcd.control(),
            pbkup: lcd.pbkup(),
            dispadr: lcd.dispadr(),
            latched_dispadr: lcd.latched_dispadr(),
            dma_address: lcd.dma_address(),
            line: lcd.raster(),
            pixel: lcd.pixel(),
            burst_group: lcd.burst_group(),
            line_ticks_elapsed: lcd.elapsed(),
            visible: lcd.visible(),
            visible_lines: lcd.visible_lines(),
            rest: lcd.rest(),
            blanked: lcd.blanked(),
        },
        palette: core::array::from_fn(|i| {
            let gbr = lcd.palette_gbr(u8::try_from(i).expect("palette index"));
            let [blue_red, green] = gbr.to_le_bytes();
            LynxMikeyColor {
                gbr,
                rgb888: [blue_red & 15, green, blue_red >> 4].map(|nibble| nibble * 17),
            }
        }),
        history,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_evicts_old_entries_only_after_the_retained_pass() {
        let mut history = History::default();
        for entry in 0..3 {
            history.stage(entry);
        }
        history.commit(3);
        let entry_mark = history.mark();
        history.stage(3);
        let tie_mark = history.mark();
        history.stage(4);
        history.stage(5);
        assert_eq!(history.retained, [0, 1, 2]);
        history.rewind(tie_mark);
        history.commit(3);
        assert_eq!(history.retained, [1, 2, 3]);
        assert_eq!(history.dropped, 1);

        history.stage(4);
        history.rewind(entry_mark);
        history.commit(3);
        assert_eq!(history.retained, [1, 2, 3]);
        assert_eq!(history.dropped, 1);
    }
}
