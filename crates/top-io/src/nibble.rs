// SPDX-License-Identifier: MPL-2.0
//! Mega Drive nibble-handshake peripherals — Sega Mouse / Mega Mouse, Sega Team Player / Sega Tap, EA 4-Way Play.
//!
//! # Used in
//!
//! Mega Drive / Genesis controller ports (mouse and taps on any port; EA 4-Way Play uses ports 1 and 2).
//!
//! # Overview
//!
//! Console sets Control to $60, drives TH and TR, and samples TL and D3–D0; each alternating TR request advances
//! one nibble when the device acknowledges it by matching TL to TR.
//!
//! # Register / port map
//!
//!
//!```text
//! State | TH | TR after write | TL when ready | D3–D0
//! Idle / end | 1 | 1 | 1 | `0`
//! 1 | 0 | 1 | 1 | `B`
//! 2 | 0 | 0 | 0 | `F`
//! 3 | 0 | 1 | 1 | `F`
//! 4 | 0 | 0 | 0 | Y overflow, X overflow, Y sign, X sign
//! 5 | 0 | 1 | 1 | Start, middle, right, left (pressed = 1)
//! 6 | 0 | 0 | 0 | X bits 7–4
//! 7 | 0 | 1 | 1 | X bits 3–0
//! 8 | 0 | 0 | 0 | Y bits 7–4
//! 9 | 0 | 1 | 1 | Y bits 3–0
//!```
//!
//!
//!```text
//! Nibble(s) after the TH-low start | D3–D0
//! 1–2 | `0, 0`
//! 3–6 | One type nibble per socket 1–4
//! 7 onward | Payloads for sockets 1–4 in the same order
//!```
//!
//!```text
//! Type | Device | Payload nibbles (each D3 through D0)
//! 0 | 3-button | Right/Left/Down/Up, Start/A/C/B
//! 1 | 6-button | 3-button payload followed by Mode/X/Y/Z
//! 2 | Mouse | flags, buttons, X high/low, Y high/low, as in the standalone mouse
//! F | Empty / unknown | none
//!```
//!
//!
//!```text
//! Port 2 Data | Port 1 source
//! `$0C, $1C, $2C, $3C` | Pad 1, 2, 3, 4 respectively
//! `$7C` | ID. D1–D0 read zero. GX and BlastEm use `$3C` for D5–D0
//! Other | See Divergences
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Handshake and two-sample detection probe.**
//!
//! For these devices the console typically sets Control to `$60`, drives TH and TR, and samples TL and D3–D0. The idle/end command drives both TH and TR high. On a normal request TH falls with TR still high. The first identification nibble becomes available on that selection, then each alternating TR request advances one nibble when the device acknowledges it by matching TL to TR. Between request and acknowledgment the host must treat the nibble as unstable. A host poll timeout should terminate the transaction by returning to idle. A timeout loop in software measures a failure to acknowledge, and gives no intrinsic accessory timeout. \[1\] direct-mode protocols, tables 3.29, 3.31, 3.38 (`official`), \[2\] #27 §2 (`official` for MD mouse).
//!
//! For two-sample peripheral detection, write Control `$40` (TH output, TR and TL left as inputs) and take D3–D0 once at each TH level after settling. Each nibble is folded into a pair: the OR of D3/D2 is the upper bit and the OR of D1/D0 is the lower bit. Concatenate the pairs for high then low. Conventional settled IDs are pad `D`, mouse `3`, Team Player `7`, Saturn keyboard family `5`, Justifier `1`, Menacer `0`, and open connector `F`. This probe changes TH and can consume a six-button phase; a six-button pad caught at its ID phase gives `C` instead of `D` (\[1\] p. 90, `official`; \[7\] lists `$0C`). All modern transaction tables below refer to raw pin nibbles, before this folding. \[2\] #27 §1, \[1\] Ch. 3 (`official` for algorithm and pad/mouse/tap), \[7\] and \[12\] pp. 4, 8 (`single-source` for the gun IDs).
//!
//!
//! 2. **Sega Mouse and Mega Mouse.**
//!
//! The Sega Mouse and North American Mega Mouse share the transaction. The North American model adds middle and Start buttons; the Japanese/European model has left and right. Use a model attachment with the absent buttons permanently clear. \[3\] regional variants (`single-source`), \[1\] tables 3.29 and 3.35 (`official` for format).
//!
//!
//!```text
//! State | TH | TR after write | TL when ready | D3–D0
//! Idle / end | 1 | 1 | 1 | `0`
//! 1 | 0 | 1 | 1 | `B`
//! 2 | 0 | 0 | 0 | `F`
//! 3 | 0 | 1 | 1 | `F`
//! 4 | 0 | 0 | 0 | Y overflow, X overflow, Y sign, X sign
//! 5 | 0 | 1 | 1 | Start, middle, right, left (pressed = 1)
//! 6 | 0 | 0 | 0 | X bits 7–4
//! 7 | 0 | 1 | 1 | X bits 3–0
//! 8 | 0 | 0 | 0 | Y bits 7–4
//! 9 | 0 | 1 | 1 | Y bits 3–0
//!```
//!
//! \[2\] #27 §2 and \[1\] table 3.29 (`official`); note the sign/payload disagreement below. With the idle identification read this is ten reads. Return to `$60` when finished; Sega warns of abnormal operation beyond the 11th state. The reset/readiness protocol in the related Saturn manual exposes TL low during initialization and high when ready. While TH is high, dropping TR requests reset, TL low acknowledges it, and returning TR high starts initialization. This has official provenance for the related Saturn mouse. Eke's MD hardware-test thread records missing acknowledgments when re-entering TH-low from an improperly ended transaction. \[2\] #27 §2, \[1\] tables 3.27–3.29, \[4\] July 9 hardware report (`hw-measured` for the reproducible MD cases). Internal timeout, power-on busy duration and reset cases still need MD captures under [U-0013].
//!
//! **Interpretation and delivery.** Motion is relative, +X right and +Y up per \[3\] (`single-source`). Sign 1 means negative; overflow 1 indicates exceeding the nominal magnitude 255; buttons are active high (\[2\] #27 §2, \[1\] table 3.29, `official`). The documentation labels the bytes absolute magnitudes. \[3\], \[8\] 59–111 and \[9\] 1590–1645 use low bytes of signed deltas. For that model encode `delta mod 256`, and for a negative nonzero byte decode by subtracting 256. A sign set with magnitude byte zero is an explicit discriminator for the \[3\] decoder, which treats it as zero. Overflow payload and negative representation on physical Sega and Mega Mouse remain [U-0013]. An implementation must support coherent X/Y across the four data nibbles. `BlastEm` samples position when the flags acknowledgment completes, carries movement relative to the previous sample, and updates that baseline on end when its counter is nonzero (\[9\] 573–594, 1336–1352, 1590–1645, `single-source`; the actual device's movement clear point, buttons sampling point, and abort semantics are open).
//!
//! **Timing comparator.** For the eight TR toggles after state 1, `BlastEm` schedules delays of 112, 120, 96, 132, 104, 96, 112, 96 68000 clocks respectively (2,352, 2,520, 2,016, 2,772, 2,184, 2,016, 2,352, 2,016 MD ticks, about 12.5–17.2 µs NTSC). GX waits for two read accesses after a TR transition; its pending TL is inverted TR and changes to matching TR on the third read. That creates a polling-speed dependency. Eke's hardware report shows differing wait counts and failed acknowledgments for different command sequences. The first acknowledgment after leaving the `$60` idle state is much slower than later ones (18–19 polling-loop reads against 0–3), and toggling TR with TH low without a proper `$60` re-initialisation leaves TL high with no acknowledgment. The counts are iterations of the test ROM's polling loop, whose cycle cost is not published, so they rank latencies but do not give times. Star Blade, Cannon Fodder, Shanghai II and Wacky Worlds are reported to depend on acknowledgment latency. Use a time-based state transition, with the delay values tagged according to their provenance, and replay the same wire sequence at different polling rates. \[9\] 1191, 1336–1352, \[8\] 113–158 (`single-source` each), \[4\] (`hw-measured` for wait counts, `single-source` for game effects). See [U-0013].
//!
//!
//! 3. **Sega Team Player / Sega Tap.**
//!
//! One console port serves four ordered sockets in MULTI mode. Two taps have independent packet state and socket numbering. Idle nibble is `3`, TH-low start nibble is `F` (allow 2 µs), then toggle TR from high to low and alternate, collecting one nibble only after each corresponding TL acknowledgment. Return to idle with TH/TR both high. At power-on TL remains low during initialization and rises when ready. \[1\] tables 3.30–3.35 (`official`), \[5\] (`single-source` for the physical mode and two-tap arrangement).
//!
//!
//!```text
//! Nibble(s) after the TH-low start | D3–D0
//! 1–2 | `0, 0`
//! 3–6 | One type nibble per socket 1–4
//! 7 onward | Payloads for sockets 1–4 in the same order
//!```
//!
//!
//!```text
//!```
//!
//!```text
//! Type | Device | Payload nibbles (each D3 through D0)
//! 0 | 3-button | Right/Left/Down/Up, Start/A/C/B
//! 1 | 6-button | 3-button payload followed by Mode/X/Y/Z
//! 2 | Mouse | flags, buttons, X high/low, Y high/low, as in the standalone mouse
//! F | Empty / unknown | none
//!```
//!
//! \[1\] tables 3.31–3.35 (`official`), \[5\] payload directions and omission of empty sockets (`single-source` where not explicit in the manual). Pad buttons here are active low. For the mouse, apply the same representation dispute as for the direct packet. The largest table-defined stream with four mice has 30 nibbles after the start. The tap has a separately timed TL return to idle after end. The manual specifies the ordering, with the exact duration, deadline for short TR pulses, behavior on unplug mid-stream and timing under changes on downstream sockets open in [U-0013]. `BlastEm`'s implementation uses 112 MCLK (16 CPU clocks) per transition after start with an explicit measurement TODO, and GX advances with no timed acknowledgment. `BlastEm`'s branch for identifying a mouse on a tap socket is unreachable (\[9\] 661), so it is not evidence for mouse-on-tap payloads. The protocol comprises both IDs and payloads, so a pads-only model is incomplete. \[9\] 597–704, 1434–1458 and \[11\] 49–157 (`single-source` each).
//!
//!
//! 4. **EA 4-Way Play.**
//!
//! Uses both console ports. Configure Port 1 Control/Data to `$40` and Port 2 Control to `$7F`. Port 2 Data selects the source of the Port 1 D5–D0 reads. No packet header or TL acknowledgment.
//!
//!
//!```text
//! Port 2 Data | Port 1 source
//! `$0C, $1C, $2C, $3C` | Pad 1, 2, 3, 4 respectively
//! `$7C` | ID. D1–D0 read zero. GX and BlastEm use `$3C` for D5–D0
//! Other | See Divergences
//!```
//!
//! TH originates at Port 1. The documented polling pattern drives one TH phase and reads each socket at that phase, then repeats for the next phase. Retain independent downstream six-button state. \[6\] documents shared TH and a software wait of a few NOPs after select (`single-source`), \[10\] 249–286 and \[9\] 1461–1490, 1791–1809 (`consensus` for conventional selection values and ID, `single-source` each for other values). Some Sega multitaps expose EA compatibility in EXTRA mode (\[6\], `single-source`); its variant switching and detailed timing are [U-0013].
//!
//!
//! # Known unknowns
//!
//! - [U-0013] — internal timeout, power-on busy duration, acknowledgement latency, unplug mid-stream, tap TL return-to-idle duration, EA variant switching, and mouse movement-clear and button-sampling points.
//!
//! # References
//!
//! 1. Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
//!
//! 2. Sega, [Genesis Software Manual](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf), Technical Bulletin #27 (January 24, 1994), §§1–3 and appended MD manual corrections.
//!
//! 3. [Plutiedev mouse protocol](https://plutiedev.com/mouse), and [Mega Mouse Usage, July 2017 hardware test reports](https://gendev.spritesmind.net/forum/viewtopic.php?t=2126).
//!
//! 4. [Plutiedev mouse protocol](https://plutiedev.com/mouse), and [Mega Mouse Usage, July 2017 hardware test reports](https://gendev.spritesmind.net/forum/viewtopic.php?t=2126).
//!
//! 5. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 6. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 7. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 8. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 9. `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
//!
//! 10. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 11. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 12. Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
//!
//! [U-0013]: archived source
use top_state::pod_struct;

use crate::{NEVER, TR, deadline, pad::Pad};

#[derive(Clone, Copy)]
pub(crate) struct Handshake {
    pub(crate) selected: bool,
    pub(crate) phase: u8,
    pub(crate) tl: bool,
    request: bool,
    pub(crate) next: u64,
}

pod_struct!(Handshake {
    1 => selected: bool, 2 => phase: u8 => 0..31, 3 => tl: bool,
    4 => request: bool, 5 => next: u64,
});

impl Handshake {
    pub(crate) const fn power() -> Self {
        Self {
            selected: false,
            phase: 0,
            tl: true,
            request: true,
            next: NEVER,
        }
    }

    pub(crate) fn select(&mut self, at: u64, delay: u32) {
        *self = Self {
            selected: true,
            ..Self::power()
        };
        self.next = deadline(at, delay);
    }

    pub(crate) fn end(&mut self, tr: bool, at: u64, delay: u32) {
        self.selected = false;
        self.phase = 0;
        self.request = tr;
        self.next = deadline(at, delay);
    }

    pub(crate) fn request(&mut self, tr: bool, at: u64, delay: u32, end: u8) {
        if tr != self.request && self.phase < end {
            self.request = tr;
            // A request returning to the acknowledged level cancels an unacknowledged step.
            self.next = if tr == self.tl {
                NEVER
            } else {
                deadline(at, delay)
            };
        }
    }

    /// Returns true when a new payload nibble was acknowledged.
    pub(crate) fn tick(&mut self, at: u64) -> bool {
        if self.next != at {
            return false;
        }
        self.next = NEVER;
        if self.selected && self.tl != self.request {
            self.tl = self.request;
            self.phase = self.phase.saturating_add(1).min(30);
            return true;
        }
        self.tl = self.request;
        false
    }

    pub(crate) const fn tl_bit(self) -> u8 {
        if self.tl { crate::TL } else { 0 }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Mouse {
    pending_x: i32,
    pending_y: i32,
    sample_x: i32,
    sample_y: i32,
    pub(crate) buttons: u8,
    pub(crate) sampled: bool,
    mega: bool,
}

pod_struct!(Mouse {
    1 => pending_x: i32, 2 => pending_y: i32, 3 => sample_x: i32,
    4 => sample_y: i32, 5 => buttons: u8, 6 => sampled: bool, 7 => mega: bool,
});

impl Mouse {
    pub(crate) const fn power(mega: bool) -> Self {
        Self {
            pending_x: 0,
            pending_y: 0,
            sample_x: 0,
            sample_y: 0,
            buttons: 0,
            sampled: false,
            mega,
        }
    }

    pub(crate) fn motion(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.pending_x = self.pending_x.saturating_add(dx);
        self.pending_y = self.pending_y.saturating_add(dy);
        self.buttons = buttons & if self.mega { 15 } else { 3 };
    }

    pub(crate) fn sample(&mut self) {
        self.sampled = true;
        self.sample_x = self.pending_x;
        self.sample_y = self.pending_y;
    }

    pub(crate) fn end(&mut self) {
        if self.sampled {
            self.pending_x = self.pending_x.saturating_sub(self.sample_x);
            self.pending_y = self.pending_y.saturating_sub(self.sample_y);
            self.sampled = false;
        }
    }

    pub(crate) fn nibble(self, index: usize) -> u8 {
        let [x, ..] = self.sample_x.to_le_bytes();
        let [y, ..] = self.sample_y.to_le_bytes();
        match index {
            0 => {
                u8::from(self.sample_x < 0)
                    | u8::from(self.sample_y < 0) << 1
                    | u8::from(self.sample_x.unsigned_abs() > 255) << 2
                    | u8::from(self.sample_y.unsigned_abs() > 255) << 3
            }
            1 => self.buttons,
            2 => x >> 4,
            3 => x & 15,
            4 => y >> 4,
            _ => y & 15,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pins {
    pub(crate) mask: u8,
    pub(crate) high: u8,
}

pod_struct!(Pins { 1 => mask: u8, 2 => high: u8 });

impl Pins {
    pub(crate) const OPEN: Self = Self { mask: 0, high: 0 };

    pub(crate) const fn new(mask: u8, high: u8) -> Self {
        Self {
            mask,
            high: high & mask,
        }
    }

    pub(crate) const fn level(self, bit: u8) -> bool {
        (self.high | !self.mask) & bit != 0
    }

    pub(crate) const fn nibble(handshake: Handshake, nibble: u8) -> Self {
        Self::new(0x1f, handshake.tl_bit() | nibble)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TapSlot {
    pub(crate) kind: crate::Socket,
    pub(crate) pad: Pad,
    pub(crate) mouse: Mouse,
}

pod_struct!(TapSlot { 1 => kind: crate::Socket, 2 => pad: Pad, 3 => mouse: Mouse });

impl TapSlot {
    pub(crate) const fn power(kind: crate::Socket, held: u16) -> Self {
        Self {
            kind,
            pad: Pad::power(matches!(kind, crate::Socket::Pad6), held),
            mouse: Mouse::power(matches!(kind, crate::Socket::MegaMouse)),
        }
    }

    fn id(self) -> u8 {
        match self.kind {
            crate::Socket::Pad3 | crate::Socket::Pad6 => u8::from(self.pad.six),
            crate::Socket::SegaMouse | crate::Socket::MegaMouse => 2,
            crate::Socket::Empty => 15,
        }
    }

    fn len(self) -> usize {
        match self.id() {
            0 => 2,
            1 => 3,
            2 => 6,
            _ => 0,
        }
    }

    fn nibble(self, index: usize) -> u8 {
        match self.kind {
            crate::Socket::Pad3 | crate::Socket::Pad6 => self.pad.tap_nibble(index),
            crate::Socket::SegaMouse | crate::Socket::MegaMouse => self.mouse.nibble(index),
            crate::Socket::Empty => 15,
        }
    }
}

pub(crate) fn tap_end(slots: &[TapSlot; 4]) -> u8 {
    6 + slots
        .iter()
        .map(|slot| u8::try_from(slot.len()).unwrap_or(0))
        .sum::<u8>()
}

pub(crate) fn tap_nibble(slots: &[TapSlot; 4], phase: u8) -> u8 {
    match phase {
        0 => 15,
        1 | 2 => 0,
        3..=6 => slots[usize::from(phase - 3)].id(),
        _ => {
            let mut index = usize::from(phase - 7);
            for slot in slots {
                if index < slot.len() {
                    return slot.nibble(index);
                }
                index -= slot.len();
            }
            15
        }
    }
}

pub(crate) fn tap_ack(slots: &mut [TapSlot; 4], phase: u8) {
    let Some(mut index) = phase.checked_sub(7).map(usize::from) else {
        return;
    };
    for slot in slots {
        if index < slot.len() {
            if index == 0 && slot.id() == 2 {
                slot.mouse.sample();
            }
            return;
        }
        index -= slot.len();
    }
}

pub(crate) fn tap_finish(slots: &mut [TapSlot; 4]) {
    for slot in slots {
        slot.mouse.end();
    }
}

pub(crate) fn keypad(bytes: [u8; 10], phase: u8, tr: bool) -> u8 {
    const MASKS: [u8; 10] = [0xc0, 0, 0xa0, 0xd0, 0xff, 0x83, 9, 6, 0, 0x81];
    let idx = usize::from(phase / 2);
    let value = bytes.get(idx).copied().unwrap_or(0) & MASKS.get(idx).copied().unwrap_or(0);
    if tr { value & 15 } else { value >> 4 }
}

pub(crate) const fn tr(high: u8) -> bool {
    high & TR != 0
}
