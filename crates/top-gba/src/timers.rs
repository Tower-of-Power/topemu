// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance timer block (AGB `SoC`).
//!
//! **Used in** AGB-001, AGS-001/101 and OXY-001 GBA mode.
//!
//! **Overview.** Four 16-bit upcounters share the 16,777,216 Hz board clock.
//! Channels 1–3 can count predecessor overflows. Channels 0 and 1 can clock
//! Direct Sound. All four can request IRQ. DMA and HALT leave timers ticking.
//!
//! ## Register map
//!
//! ```text
//! Address    Register   Read mask  Write mask  Reset
//! 04000100   TM0CNT_L    FFFF       FFFF        0000
//! 04000102   TM0CNT_H    00C3       00C3        0000
//! 04000104   TM1CNT_L    FFFF       FFFF        0000
//! 04000106   TM1CNT_H    00C7       00C7        0000
//! 04000108   TM2CNT_L    FFFF       FFFF        0000
//! 0400010A   TM2CNT_H    00C7       00C7        0000
//! 0400010C   TM3CNT_L    FFFF       FFFF        0000
//! 0400010E   TM3CNT_H    00C7       00C7        0000
//! ```
//!
//! `CNT_L` reads live counter and writes the independent reload latch (also
//! zero at reset). `CNT_H` bits 0–1 select periods 1/64/256/1024 clocks, bit 2
//! selects cascade, bit 6 enables overflow IRQ and bit 7 enables counting.
//! Unused bits ignore writes and read zero. Timer 0 ignores bit 2.
//!
//! ## Behaviour and quirks
//!
//! 1. **MMIO (single-source, NanoBoyAdvance).** A board read costs one cycle;
//!    sample at the end of that cycle after due counter events. A byte read
//!    samples its selected lane at that access, with no cross-read latch. A
//!    halfword or aligned word obtains both counter bytes from one sample.
//!    If a write completes at t, the new value becomes effective at t+1.
//!    Byte reload writes merge into the pending reload, never the counter.
//!    For an aligned word write, apply its reload before its control at t+1.
//!    Order events at the same cycle as overflow, reload, then control. \[2\]\[3\]
//! 2. **Prescaler phase (single-source, NanoBoyAdvance).** Let e be the
//!    effective control time t+1, P the chosen divider, and r=e mod P relative
//!    to the board clock origin. On off→on, normally copy reload at e,
//!    then first increment at e+P-r+1. For a count C at e, the first
//!    overflow is at e+(65536-C)P-r+1. If old count is FFFF and r=0,
//!    keep FFFF and overflow at e+P instead (including e+1 for /1). After
//!    each overflow anchor the next full period to that overflow, so the
//!    next overflow is (65536-reload)P cycles later. If software rewrites
//!    control while already enabled, sample and keep the old live counter at
//!    e, then for a free-running timer first increment at e+P-r. A stop
//!    freezes the count at e. Changing the divider or entering/leaving
//!    cascade with enable held high preserves the counter. \[2\]
//! 3. **Reload and cascade (consensus).** Reload writes do not change the
//!    live counter. An overflow from FFFF loads the current reload and
//!    clocks the next enabled cascading timer at that same timestamp. A
//!    cascading off→on copies reload at e and then only predecessor overflows
//!    advance it. The prescaler field still reads back but supplies no
//!    clocks in cascade. A wrap can ripple through every enabled successor.
//!    A reload write effective on the wrap cycle applies after that wrap.
//!    Timer 0/1 each report their own overflow to the selected sound FIFOs.
//!    The reference processes each timer's own IRQ and sound before cascading
//!    to its successor. \[1\]\[2\]
//! 4. **IRQ latency (single-source, NanoBoyAdvance).** Each overflow with
//!    bit 6 set requests its IF bit on the wrap cycle, including every
//!    cascading wrap. IF becomes readable at overflow+1. Enabled wake
//!    condition changes at +2 and the CPU IRQ line at +3 (see `irq.rs`).
//!    Instruction-boundary sampling and exception fetches follow separately.
//!    \[2\]\[4\]
//!
//! ## Independent test vectors
//!
//! Times below are absolute board ticks. A read sample refers to its bus
//! completion. Use a fresh timer in each case.
//!
//! 1. Complete TM0CNT word write `00C4FFFE` at t=0 → `CNT_H` reads `00C0`
//!    and `CNT_L` `FFFE` at t=1 and t=2; `CNT_L` `FFFF` at t=3 and `FFFE` at
//!    t=4; IF bit 3 visible at t=5. \[2\]\[4\]
//! 2. Complete reload `FFFE` and /64 enable word `0081FFFE` at t=9 →
//!    e=10, first increment at t=65, wrap at t=129. \[2\]
//! 3. Arm TM1 (cascade/reload FFFF) at t=0 and TM2 (cascade/reload FFFE)
//!    at t=1, with IRQ on for both. Arm TM0 (/1/reload FFFF) at t=2. TM0
//!    first wraps at t=5. TM1 wraps at t=5,6; TM2 reads FFFF at t=5, FFFE
//!    at t=6. IF bits 4 and 5 first become visible at t=6 and t=7,
//!    respectively. \[2\]\[4\]
//! 4. TM0 reload FFFF, /1, word write ends at t=0. Change reload to `1234`
//!    with write ending at t=2 → overflow at t=3 reloads FFFF, second wrap
//!    at t=4 loads `1234`. Readback at t=3 and t=4 distinguishes the order.
//!    \[2\]\[3\]
//! 5. TM0 reload FFFF, /1, enable ends at t=0. Stop write ends at t=1 →
//!    counter freezes FFFF at t=2. Re-enable with reload `1234` at t=5 →
//!    old FFFF still visible at t=6; wrap loads `1234` at t=7. \[2\]
//! 6. Independent guest regression from mGBA's hardware-derived timer IRQ
//!    fixture, TM0 reload FFFF with its IRQ enabled and the fixture's IWRAM
//!    launch/handler sequence → captured result at NOP counts 0–5 is
//!    `0,1,2,3,51h,51h`. The fixture includes the CPU and BIOS path; the
//!    NOP indexes are separate from IRQ pin latency. \[5\]
//!
//! ## Known unknowns
//!
//! - U-2621 — counter readback during aligned enable with old FFFF and
//!   simultaneous neighboring cascade edges.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK, GBA Timers](https://problemkaputt.de/gbatek.htm#gbatimers),
//!    local snapshot `gbatek.htm:2216–2263`.
//! 2. [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance)
//!    `55b5cf0ae3d929582ac5bfd486558173502b8354`,
//!    `src/nba/src/hw/timer/timer.cc:10–11,24–115,118–250`.
//! 3. Same revision, `src/nba/src/bus/bus.cc:111–118,205–215`,
//!    `src/nba/src/bus/io.cc:201–230,584–592,662–666` and
//!    `src/nba/include/nba/scheduler.hh:150–165`.
//! 4. Same revision, `src/nba/src/hw/irq/irq.cc:102–159`.
//! 5. [mGBA suite](https://github.com/mgba-emu/suite)
//!    `e6942030d25ffe3ba76c72b73a86da073ec857cc`, `src/timer-irq.c:14–29,39–103`.

use top_bus::Size;
use top_state::Pod;

use crate::{bus::merge_bytes, ports::TimerId};

const DIVIDER: [u64; 4] = [1, 64, 256, 1024];

#[derive(Clone, Copy, Pod)]
pub struct Timer {
    #[id(1)]
    count: u16,
    #[id(2)]
    pub reload: u16,
    #[id(3)]
    pub control: u8,
    #[id(4)]
    increment: Option<u64>,
    #[id(5)]
    pending: Option<Write>,
}

#[derive(Clone, Copy, Default, Pod)]
struct Write {
    #[id(1)]
    at: u64,
    #[id(2)]
    reload: u16,
    #[id(3)]
    control: Option<u8>,
}

impl Timer {
    /// Counter, reload latch and control reset to zero (register map).
    const RESET: Self = Self {
        count: 0,
        reload: 0,
        control: 0,
        // A disabled timer has no increment due, and no write is in flight.
        increment: None,
        pending: None,
    };

    fn period(self) -> u64 {
        DIVIDER[usize::from(self.control & 3)]
    }

    fn overflow(self) -> Option<u64> {
        self.increment
            .map(|first| first + u64::from(u16::MAX - self.count) * self.period())
    }

    pub fn sample(self, at: u64) -> u16 {
        let ticks = self
            .increment
            .filter(|&first| first <= at)
            .map_or(0, |first| (at - first) / self.period() + 1);
        let [lo, hi, ..] = ticks.to_le_bytes();
        self.count.wrapping_add(u16::from_le_bytes([lo, hi]))
    }

    fn cascade(self) -> bool {
        self.control & 0x84 == 0x84
    }

    fn set_control(&mut self, at: u64, control: u8) {
        let enabled = self.control & 0x80 != 0;
        let old_count = self.sample(at);
        self.count = old_count;
        self.control = control;
        self.increment = None;
        if control & 0x80 == 0 {
            return;
        }
        if self.cascade() {
            if !enabled {
                self.count = self.reload;
            }
            return;
        }
        let period = self.period();
        let phase = at % period;
        let mut first = at + period - phase;
        if !enabled && (old_count != u16::MAX || phase != 0) {
            self.count = self.reload;
            first += 1;
        }
        self.increment = Some(first);
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Timers {
    #[id(1)]
    pub channels: [Timer; 4],
}

impl Timers {
    /// All four timers stopped, as after a console reset.
    pub const RESET: Self = Self {
        channels: [Timer::RESET; 4],
    };

    pub fn step(&mut self, at: u64, mut overflow: impl FnMut(TimerId, u16)) {
        let mut cascade = false;
        for (index, (id, timer)) in [
            TimerId::Timer0,
            TimerId::Timer1,
            TimerId::Timer2,
            TimerId::Timer3,
        ]
        .into_iter()
        .zip(&mut self.channels)
        .enumerate()
        {
            let clocked = cascade && timer.cascade();
            cascade = timer.overflow() == Some(at) || clocked && timer.count == u16::MAX;
            if cascade {
                timer.count = timer.reload;
                if timer.increment.is_some() {
                    timer.increment = Some(at + timer.period());
                }
                overflow(
                    id,
                    if timer.control & 0x40 != 0 {
                        1 << (3 + index)
                    } else {
                        0
                    },
                );
            } else if clocked {
                timer.count += 1;
            }
        }
        for timer in &mut self.channels {
            if let Some(write) = timer.pending.filter(|write| write.at == at) {
                timer.pending = None;
                timer.reload = write.reload;
                if let Some(control) = write.control {
                    timer.set_control(at, control);
                }
            }
        }
    }

    /// The next cycle at which [`Self::step`] changes anything. Cascades
    /// only move together with the overflow that feeds them.
    pub fn next_event(&self) -> u64 {
        self.channels
            .iter()
            .flat_map(|timer| [timer.overflow(), timer.pending.map(|write| write.at)])
            .flatten()
            .min()
            .unwrap_or(u64::MAX)
    }

    pub fn read(&self, at: u64, offset: u16) -> u8 {
        let timer = self.channels[usize::from((offset - 0x100) / 4)];
        let value = u32::from(timer.sample(at)) | (u32::from(timer.control) << 16);
        value.to_le_bytes()[usize::from(offset & 3)]
    }

    pub fn write(&mut self, at: u64, offset: u16, size: Size, value: u32) {
        let index = usize::from((offset - 0x100) / 4);
        let timer = &mut self.channels[index];
        let pending = timer.pending;
        let old = u32::from(pending.map_or(timer.reload, |w| w.reload))
            | (u32::from(pending.and_then(|w| w.control).unwrap_or(timer.control)) << 16);
        let next = merge_bytes(old, offset & 3, size, value);
        timer.pending = Some(Write {
            at: at + 1,
            reload: crate::bus::low_halfword(next),
            control: if offset & 3 < 3 && (offset & 3) + size as u16 > 2 {
                Some(next.to_le_bytes()[2] & if index == 0 { 0xc3 } else { 0xc7 })
            } else {
                pending.and_then(|w| w.control)
            },
        });
    }

    pub fn valid(&self, next: u64) -> bool {
        self.channels.iter().enumerate().all(|(index, timer)| {
            let mask = if index == 0 { 0xc3 } else { 0xc7 };
            timer.control & !mask == 0
                && timer.increment.is_some() == (timer.control & 0x84 == 0x80)
                && timer.increment.is_none_or(|t| t <= next + 1025)
                && timer.overflow().is_none_or(|t| t >= next)
                && timer.pending.is_none_or(|w| {
                    w.at == next && w.control.is_none_or(|control| control & !mask == 0)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Size, TimerId, Timers};

    #[test]
    fn cascade_precedes_reload_and_prescaler_is_board_aligned() {
        let mut timers = Timers::RESET;
        timers.write(0, 0x104, Size::Long, 0x00c4_ffff);
        timers.step(1, |_, _| unreachable!());
        timers.write(1, 0x108, Size::Long, 0x00c4_fffe);
        timers.step(2, |_, _| unreachable!());
        timers.write(2, 0x100, Size::Long, 0x0080_ffff);
        for cycle in 3..=4 {
            timers.step(cycle, |_, _| unreachable!());
        }

        let mut events = alloc::vec::Vec::new();
        timers.step(5, |id, irq| events.push((id, irq)));
        assert_eq!(events, [(TimerId::Timer0, 0), (TimerId::Timer1, 0x10)]);
        assert_eq!(timers.read(5, 0x108), 0xff);
        timers.write(5, 0x108, Size::Word, 0x1234);

        events.clear();
        timers.step(6, |id, irq| events.push((id, irq)));
        assert_eq!(
            events,
            [
                (TimerId::Timer0, 0),
                (TimerId::Timer1, 0x10),
                (TimerId::Timer2, 0x20)
            ]
        );
        // The reload 1234 becomes visible only after the wrap reloaded FFFE.
        assert_eq!(timers.read(6, 0x108), 0xfe);

        let mut timers = Timers::RESET;
        timers.write(9, 0x100, Size::Long, 0x0081_fffe);
        timers.step(10, |_, _| unreachable!());
        assert_eq!(timers.read(64, 0x100), 0xfe);
        assert_eq!(timers.read(65, 0x100), 0xff);
        timers.step(129, |id, irq| assert_eq!((id, irq), (TimerId::Timer0, 0)));
        assert_eq!(timers.read(129, 0x100), 0xfe);
    }
}
