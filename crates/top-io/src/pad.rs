// SPDX-License-Identifier: MPL-2.0
//! Mega Drive 3-button and 6-button pads (TH-multiplexed DE-9 controllers).
//!
//! # Used in
//!
//! Mega Drive / Genesis controller ports 1–3; direct TH protocol, no nibble handshake.
//!
//! # Overview
//!
//! Set TH as an output, leave bits 5–0 as inputs and idle TH high; a pad responds to the physical TH level and transitions.
//!
//! # Register / port map
//!
//!
//!```text
//! TH | D5 | D4 | D3 | D2 | D1 | D0
//! 1 | C | B | Right | Left | Down | Up
//! 0 | Start | A | 0 | 0 | Down | Up
//!```
//!
//!```text
//! Read starting at first low | TH | Phase after settled transition | D5 | D4 | D3 | D2 | D1 | D0
//! initial idle | 1 | 0 | C | B | Right | Left | Down | Up
//! 1 | 0 | 1 | Start | A | 0 | 0 | Down | Up
//! 2 | 1 | 2 | C | B | Right | Left | Down | Up
//! 3 | 0 | 3 | Start | A | 0 | 0 | Down | Up
//! 4 | 1 | 4 | C | B | Right | Left | Down | Up
//! 5 | 0 | 5 | Start | A | 0 | 0 | 0 | 0
//! 6 | 1 | 6 | C | B | Mode | X | Y | Z
//! 7 | 0 | 7 | Start | A | 1 | 1 | 1 | 1
//! 8 onward | alternates | post-sequence | 3-button table |  |  |  |  |
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Phase tables, Mode, settle, timeout and fast-poll failures.**
//!
//! Set TH output, leave bits 5–0 as inputs and idle TH high. A pad responds to the physical TH level and transitions. Three-button pad data:
//!
//!
//!```text
//! TH | D5 | D4 | D3 | D2 | D1 | D0
//! 1 | C | B | Right | Left | Down | Up
//! 0 | Start | A | 0 | 0 | Down | Up
//!```
//!
//! Simultaneous opposed inputs can occur and must be independently visible at the pins. \[1\] table 3.25 (`official`), \[2\] Appendix/technical corrections on simultaneous direction inputs (`official`).
//!
//! For the six-button pad, begin at phase 0 with TH high after idle. Number both the initial high read and the states reached after each transition. The three noteworthy states are reads 5, 6 and 7 when numbering reads starting with the first **low** after idle and using one-based numbers. Count edges even if software skips a read.
//!
//!
//!```text
//!```
//!
//!```text
//! Read starting at first low | TH | Phase after settled transition | D5 | D4 | D3 | D2 | D1 | D0
//! initial idle | 1 | 0 | C | B | Right | Left | Down | Up
//! 1 | 0 | 1 | Start | A | 0 | 0 | Down | Up
//! 2 | 1 | 2 | C | B | Right | Left | Down | Up
//! 3 | 0 | 3 | Start | A | 0 | 0 | Down | Up
//! 4 | 1 | 4 | C | B | Right | Left | Down | Up
//! 5 | 0 | 5 | Start | A | 0 | 0 | 0 | 0
//! 6 | 1 | 6 | C | B | Mode | X | Y | Z
//! 7 | 0 | 7 | Start | A | 1 | 1 | 1 | 1
//! 8 onward | alternates | post-sequence | 3-button table |  |  |  |  |
//!```
//!
//! The ID, extra and trailer phases are therefore reads 5–7 in this counting, equivalently zero-based reads 4–6 after the first low. The Sega table counts the initial idle as its first read and puts them at data 6–8. Implement using a count of low-to-high edges since reset: 2 plus low yields ID, 3 plus high yields extras, 3 plus low yields trailer, and 4 or more gives ordinary data until timeout. A repeated level does not advance it. After timeout return ordinary data for the current TH. \[1\] table 3.26 (`official` for valid sequences); \[7\] 100–221 (saturating count), \[8\] 1259–1334, 1561–1587 (unbounded 16-bit count, only 2 and 3 decode specially) and \[9\] 59–106 (count saturating at 4) agree that every rise after the third gives ordinary data until timeout (`consensus`), and the coarse \[6\] trace agrees (`hw-measured`, coarse). No reference wraps the count.
//!
//! - **Mode.** On a wired Sega pad, Mode held at power-on selects three-button behavior. Otherwise the Mode key participates in the extended nibble. The cordless pad has a different mode-selection procedure using Mode+X+C after powering the receiver. \[3\] pp. 1–2 and \[2\] #27 §3 (`official`). Preserve the wired mode across ordinary reads and timeout resets. Exact electrical latch sampling is open in [U-0013].
//! - **Settle.** Sega requires 2 µs after a TH change for either pad (four 68000 NOPs, 16 CPU clocks or 336 MD ticks). 2 µs is about 15.34 NTSC or 15.20 PAL CPU clocks. A hardware-report lead gives ~200–600 ns for six-button output changes with driven TH, about 1.5–4.6 68000 clocks. GX cites an MK-1650 release-to-input effect and keeps the low decode for 172 MCLK (516 ticks, ~3.20 µs NTSC). `BlastEm` distinguishes the peripheral threshold (210 MCLK, 630 ticks) from input readback (84 MCLK, 252 ticks). Treat Sega's interval as a valid software read bound and use per-profile output/pull-up delays for reads before that interval, with [U-0013] tracking the missing per-pin traces. \[2\] #27 §1, \[1\] tables 3.25–3.26 (`official`), \[5\], \[7\] 111–119, 183–221 and \[8\] 547–570, 1259–1334, 1837–1841 (`single-source` per reported/model value).
//! - **Timeout.** ~1.5 ms is a rough description, not a universal threshold. Sega requires over 2 ms TH high between acquisitions. A PC-timer hardware report gives 1.1 ms to get its first two rising edges, ~1.6 ms for reliable data from the first rise and ~1.8 ms before re-entry, and attributes variation to an RC candidate. `MacDonald` gives about 8192 CPU clocks or less (~1.07 ms NTSC). `BlastEm` restarts a 56,000 MCLK deadline on every TH transition, rising or falling (~1.043 ms NTSC, 168,000 ticks); ares restarts ~1.6 ms on each rise; GX restarts 27 line refresh calls on each rise (92,340 MCLK or ~1.72 ms NTSC on 3420-MCLK lines, with line phase quantization). \[6\] instead times its windows from the **first** rise of the sequence (re-entry blocked for 1.8 ms after it, data reliable for 1.6 ms after it), which is a one-shot, not a retriggered deadline. Every MD machine selects the PADPC first-rise origin and a 1.8 ms deadline in emulated time. The coarse hardware measurement shows a re-entry window measured from the first rise. BlastEm’s every-edge rule extends that window during continuous polling, keeping the pad in its saturated phase until polling stops. The I/O component retains the three origins as accessory-profile options. Exact origin, refresh edge and expiry tie remain [U-0013]. \[1\] p. 90 (`official` safe interval), \[6\] (`hw-measured`, coarse), \[4\] §3.2, \[8\] 547–552, 1259–1334, \[9\] 20–29, 99–106 and \[7\] 76–84, 194–201 (`single-source` per estimate/model).
//! - **Fast-poll failures.** Early reads can sample a previous or transient mux response. Multiple otherwise legal three-button reads in one burst can reach the six-button signature and hide directions. The reported Ms. Pac-Man burst has three pulses in 100 µs. GX models Decap Attack's low decode after direction release; the Trouble Shooter / Battle Mania compatibility reports involve Control writes changing TH. Track these separately from game reports such as Golden Axe II and Forgotten Worlds, which demonstrate a pad-type symptom with the precise cause unverified. \[2\] #27 §1 (`official`), \[5\], \[7\] 111–119 and known-bugs MD-093/117/129 (`single-source`).
//!
//!
//! # Known unknowns
//!
//! - [U-0013] — exact latch sampling, settle and timeout edges, and per-pin pad traces.
//!
//! # References
//!
//! 1. Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
//!
//! 2. Sega, [Genesis Software Manual](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf), Technical Bulletin #27 (January 24, 1994), §§1–3 and appended MD manual corrections.
//!
//! 3. Sega, Software Production Specifications for Mega Drive 6-Button Control Pad (May 14, 1993), pp. 1–2, archived project notes ref `segaretro-mega-drive-official-software-production-specifications-for-mega-drive-6-button-control-pad-14-05-1993`.
//!
//! 4. Charles `MacDonald`, [Sega Genesis hardware notes](https://www.neperos.com/article/picov96e5792f069), §§3.0–3.2.
//!
//! 5. [pcm720 captures and pad notes](https://github.com/pcm720/mdpp-r/wiki/Some-notes-on-Mega-Drive-Controller-Pad), and [PC-timer six-button measurements](https://www.gbppr.net/nutsvolts/files/md6bpad-.htm).
//!
//! 6. [pcm720 captures and pad notes](https://github.com/pcm720/mdpp-r/wiki/Some-notes-on-Mega-Drive-Controller-Pad), and [PC-timer six-button measurements](https://www.gbppr.net/nutsvolts/files/md6bpad-.htm).
//!
//! 7. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 8. `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
//!
//! 9. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! [U-0013]: archived source
use top_state::pod_struct;

use crate::{NEVER, PadTiming, TimeoutOrigin, deadline};

/// Button masks for a timestamped pad input. A set bit means pressed.
pub mod buttons {
    pub const UP: u16 = 1 << 0;
    pub const DOWN: u16 = 1 << 1;
    pub const LEFT: u16 = 1 << 2;
    pub const RIGHT: u16 = 1 << 3;
    pub const B: u16 = 1 << 4;
    pub const C: u16 = 1 << 5;
    pub const A: u16 = 1 << 6;
    pub const START: u16 = 1 << 7;
    pub const Z: u16 = 1 << 8;
    pub const Y: u16 = 1 << 9;
    pub const X: u16 = 1 << 10;
    pub const MODE: u16 = 1 << 11;
}

#[derive(Clone, Copy)]
pub(crate) struct Pad {
    pub(crate) pressed: u16,
    pub(crate) six: bool,
    th: bool,
    mux_th: bool,
    rises: u8,
    mux_rises: u8,
    settle: u64,
    expiry: u64,
}

pod_struct!(Pad {
    1 => pressed: u16, 2 => six: bool, 3 => th: bool, 4 => mux_th: bool,
    5 => rises: u8 => 0..5, 6 => mux_rises: u8 => 0..5, 7 => settle: u64, 8 => expiry: u64,
});

impl Pad {
    pub(crate) const fn power(six: bool, pressed: u16) -> Self {
        Self {
            pressed,
            six: six && pressed & buttons::MODE == 0,
            th: true,
            mux_th: true,
            rises: 0,
            mux_rises: 0,
            settle: NEVER,
            expiry: NEVER,
        }
    }

    pub(crate) fn th(&mut self, high: bool, floating: bool, at: u64, timing: PadTiming) {
        if self.th == high {
            return;
        }
        self.th = high;
        if self.six && (!high || !floating || timing.count_released_th) {
            let restart = match timing.origin {
                TimeoutOrigin::FirstRise => high && self.rises == 0,
                TimeoutOrigin::EveryRise => high,
                TimeoutOrigin::EveryEdge => true,
            };
            if restart {
                self.expiry = deadline(at, timing.timeout);
            }
            if high {
                self.rises = self.rises.saturating_add(1).min(4);
            }
        }
        self.settle = deadline(at, timing.mux);
        if self.settle == at {
            self.tick(at);
        }
    }

    pub(crate) fn next(self) -> u64 {
        self.settle.min(self.expiry)
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.expiry == at {
            self.rises = 0;
            self.mux_rises = 0;
            self.expiry = NEVER;
        }
        if self.settle == at {
            self.mux_th = self.th;
            self.mux_rises = self.rises;
            self.settle = NEVER;
        }
    }

    pub(crate) fn parallel(self) -> u8 {
        let keys = !self.pressed;
        let [normal, extra] = keys.to_le_bytes();
        let shared = normal & 0x30;
        if self.mux_th {
            return if self.mux_rises == 3 {
                shared | extra & 0x0f
            } else {
                normal & 0x3f
            };
        }
        (normal >> 2) & 0x30
            | match self.mux_rises {
                2 => 0,
                3 => 0x0f,
                _ => normal & 3,
            }
    }

    pub(crate) fn parallel_with_th(mut self, th: bool) -> u8 {
        self.mux_th = th;
        self.parallel()
    }

    pub(crate) fn tap_nibble(self, index: usize) -> u8 {
        let [normal, extra] = (!self.pressed).to_le_bytes();
        match index {
            0 => normal & 0xf,
            1 => normal >> 4,
            _ => extra & 0xf,
        }
    }
}
