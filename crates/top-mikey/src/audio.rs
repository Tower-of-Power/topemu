// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

pub const AUDIO_CHUNK: [u8; 4] = *b"LXAU";
pub const AUDIO_VERSION: u16 = 1;

const SELECTOR: u8 = 7;
const COUNT: u8 = 8;
const RELOAD: u8 = 16;
const INTEGRATE: u8 = 32;
const RESET_DONE: u8 = 64;
const TAP7: u8 = 128;
const DONE: u8 = 8;
const LAST: u8 = 4;
const IN: u8 = 2;
const OUT: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Channel {
    #[id(1)]
    volume: i8,
    #[id(2)]
    feedback: u8,
    #[id(3)]
    output: i8,
    #[id(4)]
    lfsr: u16,
    #[id(5)]
    backup: u8,
    #[id(6)]
    control: u8,
    #[id(7)]
    count: u8,
    #[id(8)]
    status: u8,
    #[id(9)]
    linked: u32,
}

impl Channel {
    const COLD: Self = Self {
        volume: 0,
        feedback: 0,
        output: 0,
        lfsr: 0,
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

    fn taps_mask(&self) -> u16 {
        u16::from(self.feedback & 0x3f)
            | u16::from(self.control & TAP7)
            | (u16::from(self.feedback & 0xc0) << 4)
    }

    fn shift_and_output(&mut self) {
        let taps = self.taps_mask();
        self.lfsr = shift_lfsr(self.lfsr, taps);
        let data_in = self.lfsr & 1 != 0;
        let vol = i16::from(self.volume);
        let delta = if data_in { vol } else { -vol };
        let next = if self.control & INTEGRATE == 0 {
            delta.clamp(-128, 127)
        } else {
            (i16::from(self.output) + delta).clamp(-128, 127)
        };
        self.output = i8::try_from(next).expect("clamped audio output fits in i8");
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
            self.shift_and_output();
        } else {
            self.count -= 1;
        }
        terminal
    }
}

fn shift_lfsr(lfsr: u16, taps: u16) -> u16 {
    let feedback = ((lfsr & taps).count_ones() & 1) == 0;
    ((lfsr << 1) & 0x0ffe) | u16::from(feedback)
}

/// Mikey's four LFSR audio channels (`$FD20–$FD3F`) and Lynx II stereo mixer
/// registers (`$FD40–$FD44`, `$FD50`), persisted as chunk `LXAU` v1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Audio {
    #[id(1)]
    channels: [Channel; 4],
    #[id(2)]
    atten: [u8; 4],
    #[id(3)]
    mpan: u8,
    #[id(4)]
    mstereo: u8,
    #[id(5)]
    muted: u8,
    #[id(6)]
    lynx_ii: bool,
}

/// Side-effect-free snapshot of one Mikey LFSR audio channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioChannelView {
    pub volume: i8,
    pub feedback: u8,
    pub output: i8,
    pub lfsr: u16,
    pub tap_mask: u16,
    pub backup: u8,
    pub control: u8,
    pub count: u8,
    pub status: u8,
    pub linked: u32,
}

impl AudioChannelView {
    /// LFSR clocks per repeating pattern, excluding any transient prefix.
    #[must_use]
    pub fn lfsr_period(self) -> u16 {
        let shift = |value| shift_lfsr(value, self.tap_mask);
        // Floyd's cycle detection also handles tap masks with a transient.
        let mut slow = shift(self.lfsr);
        let mut fast = shift(slow);
        while slow != fast {
            slow = shift(slow);
            fast = shift(shift(fast));
        }
        let mut period = 1;
        fast = shift(slow);
        while slow != fast {
            fast = shift(fast);
            period += 1;
        }
        period
    }
}

/// Side-effect-free snapshot of Mikey's four audio channels and Lynx II stereo mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioDebugView {
    pub channels: [AudioChannelView; 4],
    pub atten: [u8; 4],
    pub mpan: u8,
    pub mstereo: u8,
    pub ultrasonic_mute: u8,
    pub active_weights: [[u8; 4]; 2],
    pub lynx_ii: bool,
}

impl Audio {
    /// Side-effect-free debug snapshot of all four audio channels and stereo mixer.
    #[must_use]
    pub fn debug_view(&self) -> AudioDebugView {
        AudioDebugView {
            channels: core::array::from_fn(|idx| {
                let ch = self.channels[idx];
                AudioChannelView {
                    volume: ch.volume,
                    feedback: ch.feedback,
                    output: ch.output,
                    lfsr: ch.lfsr,
                    tap_mask: ch.taps_mask(),
                    backup: ch.backup,
                    control: ch.control,
                    count: ch.count,
                    status: ch.status,
                    linked: ch.linked,
                }
            }),
            atten: self.atten,
            mpan: self.mpan,
            mstereo: self.mstereo,
            ultrasonic_mute: self.muted,
            active_weights: self.active_weights(),
            lynx_ii: self.lynx_ii,
        }
    }

    #[must_use]
    pub const fn power_on(lynx_ii: bool) -> Self {
        Self {
            channels: [Channel::COLD; 4],
            atten: [0; 4],
            mpan: 0,
            mstereo: 0,
            muted: 0,
            lynx_ii,
        }
    }

    /// Queue a linked borrow edge onto audio channel `0..4`.
    pub fn link_channel(&mut self, channel: usize) {
        let ch = &mut self.channels[channel];
        ch.linked = ch.linked.saturating_add(1);
        ch.status |= IN;
    }

    fn clock_channel(&mut self, channel: usize, software: bool) -> bool {
        if !self.channels[channel].clock(software) {
            return false;
        }
        if channel < 3 {
            self.link_channel(channel + 1);
            false
        } else {
            true
        }
    }

    /// Clock all audio channels attached to prescaler selector `0..=6`.
    /// Returns `true` if Audio 3 borrowed (closing the odd ring back to Timer 1).
    pub fn clock_prescaler(&mut self, selector: u8) -> bool {
        self.clock_prescaler_tracked(selector).0
    }

    pub(crate) fn clock_prescaler_tracked(&mut self, selector: u8) -> (bool, bool) {
        let mut audio3_borrow = false;
        let mut any_borrow = false;
        for channel in 0..4 {
            if self.channels[channel].control & SELECTOR == selector
                && self.channels[channel].clock(false)
            {
                any_borrow = true;
                if channel < 3 {
                    self.link_channel(channel + 1);
                } else {
                    audio3_borrow = true;
                }
            }
        }
        (audio3_borrow, any_borrow)
    }

    /// Service arbitration slot `8 + channel` (`channel` in `0..4`).
    /// Returns `true` if Audio 3 borrowed (closing the odd ring back to Timer 1).
    pub fn service_slot(&mut self, channel: usize) -> bool {
        self.service_slot_tracked(channel).0
    }

    pub(crate) fn service_slot_tracked(&mut self, channel: usize) -> (bool, bool) {
        let ch = &mut self.channels[channel];
        ch.status &= !(IN | OUT);
        ch.clear_done();
        let clock = ch.linked != 0 && {
            ch.linked -= 1;
            ch.control & SELECTOR == SELECTOR
        };
        if clock && self.channels[channel].clock(false) {
            if channel < 3 {
                self.link_channel(channel + 1);
                return (false, true);
            }
            return (true, true);
        }
        (false, false)
    }

    /// Bitmask of `phase & 15` positions where any audio channel needs tap or slot service.
    #[must_use]
    pub fn active_slot_mask(&self) -> u16 {
        let mut mask = 0u16;
        for (c, ch) in self.channels.iter().enumerate() {
            let needs_done = ch.control & RESET_DONE != 0 && ch.status & DONE != 0;
            let sel = ch.control & SELECTOR;
            if (ch.control & COUNT != 0 || needs_done) && sel < SELECTOR {
                mask |= if matches!(sel, 0 | 1 | 6) {
                    1 << 1
                } else {
                    1 << 8
                };
            }
            if ch.linked != 0 || ch.status & (IN | OUT) != 0 || needs_done {
                mask |= 1u16 << (8 + c);
            }
        }
        mask
    }

    fn compute_muted(&self, timer7_period: Option<u32>) -> u8 {
        let mut prev_period = timer7_period;
        let mut mask = 0u8;
        for (idx, ch) in self.channels.iter().enumerate() {
            let period = if ch.control & COUNT == 0 {
                None
            } else {
                let src = ch.control & SELECTOR;
                let base = if src < SELECTOR {
                    Some(16u32 << src)
                } else {
                    prev_period
                };
                base.map(|p| p.saturating_mul(u32::from(ch.backup) + 1))
            };
            if period.is_some_and(|p| p < 32) {
                mask |= 1 << idx;
            }
            prev_period = period;
        }
        mask
    }

    /// Recompute the `< 32`-tick ultrasonic mute mask from audio registers and Timer 7.
    pub fn refresh_ultrasonic(&mut self, timer7_period: Option<u32>) {
        self.muted = self.compute_muted(timer7_period);
    }

    /// Read Mikey audio register offset `$20..=$50` without side effects.
    #[must_use]
    pub fn read(&self, reg: u8) -> u8 {
        match reg {
            0x20..=0x3f => {
                let ch = self.channels[usize::from((reg - 0x20) >> 3)];
                match reg & 7 {
                    0 => ch.volume.to_le_bytes()[0],
                    1 => ch.feedback,
                    2 => ch.output.to_le_bytes()[0],
                    3 => ch.lfsr.to_le_bytes()[0],
                    4 => ch.backup,
                    5 => ch.control,
                    6 => ch.count,
                    _ => (ch.lfsr.to_le_bytes()[1] << 4) | (ch.status & 0x0f),
                }
            }
            0x40..=0x50 if !self.lynx_ii => 0xfd,
            0x40..=0x43 => self.atten[usize::from(reg - 0x40)],
            0x44 => self.mpan,
            0x50 => self.mstereo,
            _ => 0xff,
        }
    }

    /// Write Mikey audio register offset `$20..=$50`.
    /// Returns `true` if a software `AUD3MISC.1` borrow-in caused Audio 3 to borrow.
    pub fn write(&mut self, reg: u8, data: u8, timer7_period: Option<u32>) -> bool {
        match reg {
            0x20..=0x3f => {
                let idx = usize::from((reg - 0x20) >> 3);
                let mut audio3_borrow = false;
                match reg & 7 {
                    0 => self.channels[idx].volume = i8::from_le_bytes([data]),
                    1 => self.channels[idx].feedback = data,
                    2 => self.channels[idx].output = i8::from_le_bytes([data]),
                    3 => {
                        let ch = &mut self.channels[idx];
                        ch.lfsr = (ch.lfsr & 0x0f00) | u16::from(data);
                    }
                    4 => {
                        self.channels[idx].backup = data;
                        self.refresh_ultrasonic(timer7_period);
                    }
                    5 => {
                        let ch = &mut self.channels[idx];
                        if (ch.control ^ data) & SELECTOR != 0 || (!ch.control & data) & COUNT != 0
                        {
                            ch.linked = 0;
                        }
                        ch.control = data;
                        ch.clear_done();
                        self.refresh_ultrasonic(timer7_period);
                    }
                    6 => self.channels[idx].count = data,
                    _ => {
                        if data & !self.channels[idx].status & IN != 0 {
                            audio3_borrow = self.clock_channel(idx, true);
                        }
                        let ch = &mut self.channels[idx];
                        ch.status = data & DONE;
                        ch.lfsr = (ch.lfsr & 0x00ff) | (u16::from(data & 0xf0) << 4);
                    }
                }
                audio3_borrow
            }
            0x40..=0x50 if self.lynx_ii => {
                match reg {
                    0x40..=0x43 => self.atten[usize::from(reg - 0x40)] = data,
                    0x44 => self.mpan = data,
                    0x50 => self.mstereo = data,
                    _ => {}
                }
                false
            }
            _ => false,
        }
    }

    /// Current signed 8-bit DAC outputs for channels 0–3.
    #[must_use]
    pub const fn stems(&self) -> [i8; 4] {
        [
            self.channels[0].output,
            self.channels[1].output,
            self.channels[2].output,
            self.channels[3].output,
        ]
    }

    /// Bitmask of channels currently suppressed by the `< 32`-tick ultrasonic rule.
    #[must_use]
    pub const fn ultrasonic_mute(&self) -> u8 {
        self.muted
    }

    /// Effective per-ear integer weights (`[left, right]`, each `0..=15`) incorporating
    /// ultrasonic muting, Lynx I mono parity, and Lynx II `MSTEREO`/`MPAN`/`ATTEN_A–D`.
    #[must_use]
    pub const fn active_weights(&self) -> [[u8; 4]; 2] {
        let mut weights = [[0u8; 4]; 2];
        let mut ch = 0;
        while ch < 4 {
            if self.muted & (1 << ch) == 0 {
                if self.lynx_ii {
                    let left_bit = 1u8 << (4 + ch);
                    let right_bit = 1u8 << ch;
                    weights[0][ch] = if self.mstereo & left_bit != 0 {
                        0
                    } else if self.mpan & left_bit != 0 {
                        self.atten[ch] >> 4
                    } else {
                        15
                    };
                    weights[1][ch] = if self.mstereo & right_bit != 0 {
                        0
                    } else if self.mpan & right_bit != 0 {
                        self.atten[ch] & 0x0f
                    } else {
                        15
                    };
                } else {
                    weights[0][ch] = 15;
                    weights[1][ch] = 15;
                }
            }
            ch += 1;
        }
        weights
    }

    /// Validate structural invariants for state loading.
    #[must_use]
    pub fn valid(&self, lynx_ii: bool, timer7_period: Option<u32>) -> bool {
        self.lynx_ii == lynx_ii
            && (lynx_ii || (self.atten == [0; 4] && self.mpan == 0 && self.mstereo == 0))
            && self.muted == self.compute_muted(timer7_period)
            && self
                .channels
                .iter()
                .all(|ch| ch.lfsr < 4096 && ch.status < 16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mikey;

    #[test]
    fn lfsr_all_nine_taps_and_unmapped_bits() {
        // Test each of the 9 selectable taps: bits 0..=5, 7, 10, 11.
        let tap_configs: [(u16, u8, u8); 9] = [
            (0x001, 0x01, 0x00),
            (0x002, 0x02, 0x00),
            (0x004, 0x04, 0x00),
            (0x008, 0x08, 0x00),
            (0x010, 0x10, 0x00),
            (0x020, 0x20, 0x00),
            (0x080, 0x00, 0x80),
            (0x400, 0x40, 0x00),
            (0x800, 0x80, 0x00),
        ];
        for (bit, feedback, ctl) in tap_configs {
            let mut a = Audio::power_on(true);
            a.write(0x20, 10, None);
            a.write(0x21, feedback, None);
            a.write(0x25, ctl, None);
            a.write(0x23, bit.to_le_bytes()[0], None);
            a.write(0x27, bit.to_le_bytes()[1] << 4, None);
            // Single matching tap bit -> odd parity -> XNOR data_in = 0 -> output = -10.
            a.write(0x27, (bit.to_le_bytes()[1] << 4) | IN, None);
            assert_eq!(a.stems()[0], -10, "tap bit {bit:#05x}");
        }

        // Bits 6, 8, and 9 have no tap enables: even with all taps set ($FF/$80),
        // setting only bits 6, 8, or 9 yields even parity (0 matching bits) -> data_in = 1.
        for bit in [0x040u16, 0x100, 0x200] {
            let mut a = Audio::power_on(true);
            a.write(0x20, 10, None);
            a.write(0x21, 0xff, None);
            a.write(0x25, 0x80, None);
            a.write(0x23, bit.to_le_bytes()[0], None);
            a.write(0x27, bit.to_le_bytes()[1] << 4, None);
            a.write(0x27, (bit.to_le_bytes()[1] << 4) | IN, None);
            assert_eq!(a.stems()[0], 10, "untapped bit {bit:#05x}");
        }

        // Zero taps -> XNOR produces 1, shifting 1s into bit 0.
        let mut a = Audio::power_on(true);
        a.write(0x20, 0x7f, None);
        a.write(0x25, RELOAD, None);
        a.write(0x27, IN, None);
        assert_eq!(a.read(0x23), 1);
        assert_eq!(a.stems()[0], 127);
    }

    #[test]
    fn direct_neg_128_clamps_and_integrate_saturates() {
        // Direct mode: VOL = -128 ($80) with data_in = 0 clamps +128 to +127 ($7F).
        let mut a = Audio::power_on(true);
        a.write(0x20, 0x80, None);
        a.write(0x21, 0x01, None);
        a.write(0x23, 0x01, None);
        a.write(0x25, RELOAD, None);
        a.write(0x27, IN, None);
        assert_eq!(a.stems()[0], 127);
        assert_eq!(a.read(0x22), 0x7f);

        // Next shift: lfsr was shifted to 0x002 -> bit 0 is 0 -> data_in = 1 -> -128 ($80).
        a.write(0x27, IN, None);
        assert_eq!(a.stems()[0], -128);
        assert_eq!(a.read(0x22), 0x80);

        // Integrate mode: VOL = 1, data_in = 0 -> -1 ($FF), -2 ($FE), -3 ($FD), clamping at -128.
        let mut b = Audio::power_on(true);
        b.write(0x20, 1, None);
        b.write(0x21, 0x01, None);
        b.write(0x25, RELOAD | INTEGRATE, None);
        for expected in [-1i8, -2, -3] {
            b.write(0x23, 0x01, None);
            b.write(0x27, IN, None);
            assert_eq!(b.stems()[0], expected);
        }
        b.write(0x20, 100, None);
        b.write(0x23, 0x01, None);
        b.write(0x27, IN, None);
        assert_eq!(b.stems()[0], -103);
        b.write(0x23, 0x01, None);
        b.write(0x27, IN, None);
        assert_eq!(b.stems()[0], -128);

        // Positive clamp at +127.
        b.write(0x21, 0x00, None);
        b.write(0x22, 100, None);
        b.write(0x27, IN, None);
        assert_eq!(b.stems()[0], 127);
    }

    #[test]
    fn ultrasonic_mute_and_stereo_matrix() {
        let mut l2 = Audio::power_on(true);
        assert_eq!(l2.active_weights(), [[15; 4]; 2]);

        // Direct DAC (COUNT = 0, backup = 0, src = 0) stays audible.
        l2.write(0x22, 40, None);
        assert_eq!(l2.ultrasonic_mute(), 0);
        assert_eq!(l2.active_weights()[0][0], 15);

        // COUNT = 1 with 1 us (16 ticks) and backup = 0 (< 32 ticks) mutes channel 0.
        l2.write(0x25, COUNT | RELOAD, None);
        assert_eq!(l2.ultrasonic_mute(), 1);
        assert_eq!(l2.active_weights()[0][0], 0);
        assert_eq!(l2.active_weights()[1][0], 0);

        // backup = 1 -> 32 ticks -> audible again.
        l2.write(0x24, 1, None);
        assert_eq!(l2.ultrasonic_mute(), 0);
        assert_eq!(l2.active_weights()[0][0], 15);

        // Linked to Timer 7 at 16 ticks -> muted at backup 0, audible at backup 1.
        l2.write(0x24, 0, Some(16));
        l2.write(0x25, COUNT | RELOAD | SELECTOR, Some(16));
        assert_eq!(l2.ultrasonic_mute(), 1);
        l2.write(0x24, 1, Some(16));
        assert_eq!(l2.ultrasonic_mute(), 0);

        // Lynx II ATTEN / MPAN / MSTEREO routing.
        l2.write(0x40, 0xa5, None);
        l2.write(0x44, 0x11, None); // CH0 L & R atten enable
        assert_eq!(l2.active_weights()[0][0], 0x0a);
        assert_eq!(l2.active_weights()[1][0], 0x05);
        l2.write(0x50, 0x10, None); // Disable CH0 Left
        assert_eq!(l2.active_weights()[0][0], 0);
        assert_eq!(l2.active_weights()[1][0], 0x05);
        assert_eq!(l2.read(0x40), 0xa5);
        assert_eq!(l2.read(0x44), 0x11);
        assert_eq!(l2.read(0x45), 0xff);
        assert_eq!(l2.read(0x50), 0x10);

        // Lynx I ignores $FD40-$FD50 writes and reads $FD.
        let mut l1 = Audio::power_on(false);
        l1.write(0x40, 0x12, None);
        l1.write(0x44, 0xff, None);
        l1.write(0x50, 0xff, None);
        assert_eq!(l1.read(0x40), 0xfd);
        assert_eq!(l1.read(0x44), 0xfd);
        assert_eq!(l1.read(0x50), 0xfd);
        assert_eq!(l1.active_weights(), [[15; 4]; 2]);
        assert!(l1.valid(false, None));
    }

    #[test]
    fn closed_odd_timer_ring_wraps_to_timer1() {
        let mut mikey = Mikey::power_on(true, 0);
        let mut audio = Audio::power_on(true);
        // Timer 7 driven by 1 us prescaler (backup = 0), reload enabled.
        mikey.write(0x1d, COUNT | RELOAD, false);
        // Audio 0..=3 linked in chain, backup = 0, reload enabled.
        for ch in 0u8..4 {
            audio.write(
                0x25 + ch * 8,
                COUNT | RELOAD | SELECTOR,
                mikey.timer7_period(),
            );
        }
        // Timer 1 linked to Audio 3, IRQ enabled, reload enabled.
        mikey.write(0x05, 0x80 | COUNT | RELOAD | SELECTOR, false);

        assert!(!mikey.irq());
        for _ in 0..48 {
            mikey.tick_timers_with_audio(&mut audio);
        }
        // Timer 7 -> Aud0 -> Aud1 -> Aud2 -> Aud3 -> Timer 1 latched IRQ bit 1.
        assert_ne!(mikey.read(0x80, true, true) & 2, 0);
        assert!(mikey.irq());
        assert!(audio.valid(true, mikey.timer7_period()));
    }
}
