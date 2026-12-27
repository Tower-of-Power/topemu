// SPDX-License-Identifier: MPL-2.0
//! Divider visits, three-clock borrow pipelines and delayed reload strobes.

use top_state::pod_struct;

use crate::audio::Audio;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Timers {
    pub(crate) audf: [u8; 4],
    pub(crate) counters: [u8; 4],
    borrow: [u8; 4],
    reload: [u8; 4],
    paired_low_reload: [u8; 2],
    prescale: [u8; 2],
    stimer_delay: u8,
    stimer_reload: Option<[u8; 4]>,
    resync: u8,
}

pod_struct!(Timers {
    1 => audf: [u8; 4],
    2 => counters: [u8; 4],
    3 => borrow: [u8; 4],
    4 => reload: [u8; 4],
    5 => prescale: [u8; 2],
    6 => stimer_delay: u8,
    7 => stimer_reload: Option<[u8; 4]>,
    8 => resync: u8,
    9 => paired_low_reload: [u8; 2],
});

fn advance_prescaler<const PERIOD: u8>(phase: &mut u8, clocks: u8) -> u8 {
    let first = (*phase).max(1);
    if clocks < first {
        *phase -= clocks;
        return 0;
    }
    let rest = clocks - first;
    *phase = PERIOD - rest % PERIOD;
    1 + rest / PERIOD
}

impl Timers {
    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        audf: [0; 4],
        // Timer bytes start at zero with no borrow in flight.
        counters: [0; 4],
        borrow: [0; 4],
        // No reload, STIMER strobe or two-tone resync is pending.
        reload: [0; 4],
        paired_low_reload: [0; 2],
        stimer_delay: 0,
        stimer_reload: None,
        resync: 0,
        // INIT holds both prescalers. Leaving it loads their phases.
        prescale: [0; 2],
    };

    pub(crate) const fn strobe(&mut self) {
        self.stimer_delay = 3;
    }

    pub(crate) const fn schedule_resync(&mut self) {
        self.resync |= 2;
    }

    pub(crate) const fn restart_prescalers(&mut self) {
        self.prescale = [22, 81];
    }

    pub(crate) const fn before_pot_tap(&self, init: bool) -> bool {
        !init && self.prescale[1] == 1
    }

    pub(crate) fn hold_serial_pair(&mut self) {
        self.counters[2..].copy_from_slice(&self.audf[2..]);
    }

    pub(crate) fn prescalers(&mut self, init: bool) -> [bool; 2] {
        if init {
            return [false; 2];
        }
        let [short, long] = self.prescale;
        let taps = [short <= 1, long <= 1];
        self.prescale = [
            if taps[0] { 28 } else { short - 1 },
            if taps[1] { 114 } else { long - 1 },
        ];
        taps
    }

    // Stop before a watched borrow starts. The bulk divider update watches every channel.
    #[inline]
    pub(crate) fn quiet_clocks(
        &self,
        audctl: u8,
        init: bool,
        hold: bool,
        watched: [bool; 4],
    ) -> u8 {
        if self
            .borrow
            .iter()
            .zip(watched)
            .any(|(&delay, watch)| watch && delay != 0)
            || self.stimer_delay != 0
            || self.stimer_reload.is_some()
            || self.resync != 0
            || hold
        {
            return 0;
        }
        let mut limit = 64;
        let slow = usize::from(audctl & 1);
        let first = u16::from(self.prescale[slow].max(1));
        let period = [28, 114][slow];
        for (pair, counters) in self.counters.chunks_exact(2).enumerate() {
            if watched[2 * pair] {
                if audctl & (0x40 >> pair) != 0 {
                    limit = limit.min(u16::from(counters[0]));
                } else if !init {
                    limit = limit.min(first - 1 + u16::from(counters[0]) * period);
                }
            }
            if watched[2 * pair + 1] && !init && audctl & (0x10 >> pair) == 0 {
                limit = limit.min(first - 1 + u16::from(counters[1]) * period);
            }
        }
        limit.to_le_bytes()[0]
    }

    pub(crate) fn before_long_tap(&self) -> u8 {
        self.prescale[1].saturating_sub(1)
    }

    pub(crate) fn advance_quiet(&mut self, audctl: u8, init: bool, clocks: u8) {
        let slow = if init {
            0
        } else {
            let short = advance_prescaler::<28>(&mut self.prescale[0], clocks);
            let long = advance_prescaler::<114>(&mut self.prescale[1], clocks);
            if audctl & 1 == 0 { short } else { long }
        };
        for (pair, counters) in self.counters.chunks_exact_mut(2).enumerate() {
            counters[0] -= if audctl & (0x40 >> pair) != 0 {
                clocks
            } else {
                slow
            };
            if audctl & (0x10 >> pair) == 0 {
                counters[1] -= slow;
            }
        }
    }

    /// One slow visit and the gap up to (but excluding) the next visit.
    /// Called only in a constant span outside INIT, with no pending strobes.
    /// The visit starts a borrow at T, captures AUDF at T+2 and pulses at
    /// T+3. Leave enough room to drain the waveform pipeline through T+6.
    pub(crate) fn advance_slow_visit(&mut self, audctl: u8, left: u8) -> Option<(u8, [bool; 4])> {
        let slow = usize::from(audctl & 1);
        let clocks = left.min([28, 114][slow]);
        let fast = [audctl & 0x40 != 0, false, audctl & 0x20 != 0, false];
        if clocks < 7
            || audctl & 0x18 != 0
            || self.prescale[slow] > 1
            || self.borrow != [0; 4]
            || (fast[0] && self.counters[0] < clocks)
            || (fast[2] && self.counters[2] < clocks)
        {
            return None;
        }
        advance_prescaler::<28>(&mut self.prescale[0], clocks);
        advance_prescaler::<114>(&mut self.prescale[1], clocks);
        let mut pulses = [false; 4];
        for (i, pulse) in pulses.iter_mut().enumerate() {
            if fast[i] {
                self.counters[i] -= clocks;
            } else if self.counters[i] != 0 {
                self.counters[i] -= 1;
            } else {
                self.capture_reload(i);
                self.counters[i] = self.reload[i];
                *pulse = true;
            }
        }
        Some((clocks, pulses))
    }

    pub(crate) fn clock(
        &mut self,
        audctl: u8,
        taps: [bool; 2],
        hold_serial: bool,
        audio: &mut Audio,
    ) -> ([bool; 4], bool) {
        let slow = taps[usize::from(audctl & 1)];
        if !slow
            && self.borrow == [0; 4]
            && self.stimer_delay == 0
            && self.stimer_reload.is_none()
            && self.resync == 0
            && !hold_serial
        {
            // With no pending borrows, only fast low bytes can be visited.
            if audctl & 0x40 != 0 {
                self.clock_byte(0, true, false);
            }
            if audctl & 0x20 != 0 {
                self.clock_byte(2, true, false);
            }
            return ([false; 4], false);
        }
        self.clock_pending(audctl, slow, hold_serial, audio)
    }

    fn clock_pending(
        &mut self,
        audctl: u8,
        slow: bool,
        hold_serial: bool,
        audio: &mut Audio,
    ) -> ([bool; 4], bool) {
        let stimer = self.stimer_reload.take();
        if self.stimer_delay != 0 {
            self.stimer_delay -= 1;
            if self.stimer_delay == 0 {
                self.stimer_reload = Some(self.audf);
            }
        }
        let resync = self.resync & 1 != 0;
        self.resync >>= 1;
        if let Some(bytes) = stimer {
            self.counters = bytes;
            self.borrow = [0; 4];
            audio.preset();
            return ([false; 4], true);
        }

        let mut pulses = [false; 4];
        for pair in 0..2 {
            let low = pair * 2;
            let high = low + 1;
            if pair == 0 && resync {
                self.counters[..2].copy_from_slice(&self.audf[..2]);
                self.borrow[..2].fill(0);
                continue;
            }

            let held = pair == 1 && hold_serial;
            let linked = audctl & (0x10 >> pair) != 0;
            let fast = audctl & (0x40 >> pair) != 0;
            pulses[low] = self.clock_byte(low, !held && (fast || slow), linked);
            let high_visit = if linked { pulses[low] } else { slow };
            pulses[high] = self.clock_byte(high, !held && high_visit, false);
            if linked && pulses[high] {
                self.counters[low] = self.paired_low_reload[pair];
                self.borrow[low] = 0;
            }
            if held {
                self.hold_serial_pair();
            }
        }
        (pulses, false)
    }

    fn capture_reload(&mut self, channel: usize) {
        self.reload[channel] = self.audf[channel];
        // A high borrow can become linked after its reload deadline.
        // Keep its low-byte snapshot available in either mode.
        if channel & 1 != 0 {
            self.paired_low_reload[channel / 2] = self.audf[channel - 1];
        }
    }

    fn clock_byte(&mut self, channel: usize, visit: bool, free_run: bool) -> bool {
        let pending = self.borrow[channel];
        if pending != 0 {
            self.borrow[channel] -= 1;
            if pending == 2 {
                self.capture_reload(channel);
            }
            if pending == 1 && !free_run {
                self.counters[channel] = self.reload[channel];
            }
        }
        if visit && (pending == 0 || free_run) {
            let (count, underflow) = self.counters[channel].overflowing_sub(1);
            self.counters[channel] = count;
            if underflow {
                self.borrow[channel] = 3;
            }
        }
        pending == 1
    }

    pub(crate) fn valid(&self) -> bool {
        self.borrow.iter().all(|&b| b <= 3)
            && self.prescale[0] <= 28
            && self.prescale[1] <= 114
            && self.stimer_delay <= 3
            && self.resync <= 3
    }
}

#[cfg(test)]
mod reference {
    use super::*;

    impl Timers {
        pub(crate) fn reference_prescalers(&mut self, init: bool) -> [bool; 2] {
            if init {
                return [false; 2];
            }
            core::array::from_fn(|i| {
                self.prescale[i] = self.prescale[i].saturating_sub(1);
                if self.prescale[i] == 0 {
                    self.prescale[i] = [28, 114][i];
                    true
                } else {
                    false
                }
            })
        }

        pub(crate) fn reference_clock(
            &mut self,
            audctl: u8,
            taps: [bool; 2],
            hold_serial: bool,
            audio: &mut Audio,
        ) -> [bool; 4] {
            let stimer = self.stimer_reload.take();
            if self.stimer_delay != 0 {
                self.stimer_delay -= 1;
                if self.stimer_delay == 0 {
                    self.stimer_reload = Some(self.audf);
                }
            }
            let resync = self.resync & 1 != 0;
            self.resync >>= 1;
            if let Some(bytes) = stimer {
                self.counters = bytes;
                self.borrow = [0; 4];
                audio.preset();
                return [false; 4];
            }

            let slow = taps[usize::from(audctl & 1)];
            let mut pulses = [false; 4];
            for pair in 0..2 {
                let low = pair * 2;
                let high = low + 1;
                if pair == 0 && resync {
                    self.counters[..2].copy_from_slice(&self.audf[..2]);
                    self.borrow[..2].fill(0);
                    continue;
                }

                let held = pair == 1 && hold_serial;
                let linked = audctl & (0x10 >> pair) != 0;
                let fast = audctl & (0x40 >> pair) != 0;
                pulses[low] = self.clock_byte(low, !held && (fast || slow), linked);
                let high_visit = if linked { pulses[low] } else { slow };
                pulses[high] = self.clock_byte(high, !held && high_visit, false);
                if linked && pulses[high] {
                    self.counters[low] = self.paired_low_reload[pair];
                    self.borrow[low] = 0;
                }
                if held {
                    self.hold_serial_pair();
                }
            }
            pulses
        }
    }
}
