// SPDX-License-Identifier: MPL-2.0
//! YM2413 bus interface: shared bus byte, strobe edges, mode/channel commits and split F-number. Citations use the claim IDs in `crates/top-ym2413/src/lib.rs`.
//!
//! ### Bus interface
//!
//! Pins used here are `CS`, `WE`, `A0`, `D0`–`D7` and `IC`. `CS` = 1 puts
//! `D0`–`D7` at high impedance. With `CS` = 0 and `WE` = 0, `A0` = 0 is an
//! address write and `A0` = 1 is a data write. Address and data share one bus
//! byte. A data write replaces that byte. It does not push a second slot. [C5, C6]
//!
//! | Write | Then wait |
//! |---|---|
//! | Address (`A0` = 0) | 12 φM before the data write |
//! | Data (`A0` = 1) | 84 φM before the next address or the next data |
//!
//! At 3.579545 MHz, 12 clocks are 3.352 µs and 84 clocks are 23.467 µs
//! (`84 / 3579545` seconds). Those waits are master clocks of the YM2413.
//! They are not Z80 cycles. Twelve master clocks are three operator steps.
//! Eighty-four are 21 operator steps. The manual says that skipping the waits
//! makes the data uncertain. It does not define a bus error. \[C5]
//!
//! Each strobe has its own 2-bit history, sampled once per operator step, at
//! the end of the step. An edge is the history value `01` at that sample: the
//! newer bit set, the older bit clear. A second presentation of the same strobe
//! on the next step, even with a new bus byte, produces history `11` and is not
//! an edge. \[C6]
//!
//! An address edge whose top two bits are `00` arms FM and stores the address.
//! Any other address disarms FM and does not replace the latched address.
//! `$00`–`$07`, `$0E` and `$0F` commit at the start of the step after the data
//! edge is recognized. They do not wait for a matching slot. `$08`–`$0D` match
//! that decode and change nothing. `$0E` stores its low 6 bits. `$0F` stores its
//! low 4 bits. DS1001 forces `$0E` bit 5 on. The SMS part does not. \[C6]
//!
//! Channel registers commit only when a data byte is already pending, this step
//! is not an address edge, the step is below 16, and the step equals the low
//! nibble of the latched address. The channel is `step mod 9`. The first data
//! edge loads the bus byte and raises the pending flag *after* that test, so
//! the matching step is missed on the consumption step as well. The byte waits
//! until that step returns, almost a full frame. Once pending is already set, a
//! later data edge updates the byte *before* the test and can commit on that
//! same step. \[C6]
//!
//! A new data byte replaces the pending byte. There is no queue. An address
//! edge clears the pending flag, including on the step that would have
//! committed a channel register, and it does so before a data edge on that
//! same step re-arms the flag. Address and data recognized on one step
//! therefore do not commit a *channel* register on that step. They can still
//! commit a *mode* register: the mode commit already ran, at the start of the
//! step, into the previously selected mode address. After a successful channel
//! commit the pending flag stays set, so the same byte is written again on
//! every later matching step until the next address edge. Repeating the same
//! value is idempotent. \[C6]
//!
//! An address whose top two bits are not `00` disarms FM. A data edge on that
//! same step does not arm a channel write, and it does not replace the data
//! latch. A later data edge while FM stays disarmed does not arm one either.
//! Only an address edge whose top two bits are `00` can arm the next data
//! edge. \[C6]
//!
//! Worked same-step pair. The mode-address latch holds `$0E`. During one
//! operator step the host presents an address strobe and a data strobe, data
//! last, bus byte `$3C`. The next step consumes both edges together. At the
//! start of that step the old mode address is still `$0E`, so `$3C` is written
//! to the rhythm register. Later in the same step the address edge decodes the
//! same byte `$3C` as a new FM address, clears the mode-address latch (the top
//! nibble is not 0), skips the channel commit, and leaves the channel-pending
//! flag set because the new address is an FM address. The following step's
//! mode commit sees a cleared mode address and writes nothing. \[C6]
//!
//! Edge flags do not survive the step that consumes them. Each strobe history
//! shifts at the end of the step. The next step sees an edge only if the
//! history it samples is `01`. A strobe that stays asserted produces `11` and
//! is not a second edge. \[C6]
//!
//! Addresses `$19`–`$1F`, `$29`–`$2F` and `$39`–`$3F` are not documented.
//! andete measured that undocumented addresses alias the same registers. In the
//! die schedule a low nibble of 9–15 still matches the step of that number and
//! writes channel `step mod 9`, so `$19` is a second window onto channel 1's
//! low F-number, not a same-slot mirror of `$10`. Software is not required to
//! use the windows. Whether the alias commits at the same latency as the
//! documented address on an SMS board is open.
//! [U-0482]. \[C6]
//!
//! A write one master clock earlier than a 4-clock boundary falls in the
//! previous operator step. Inside one step the pinned oracle samples the strobes
//! once, so master-clock residues that share a step are equivalent at that
//! oracle. Loss of a one-clock-early write is a property of which step, and
//! which register, the edge lands on. [C6, U-0482]
//!
//! #### Split F-number
//!
//! One commit of a single F-number byte is enough to skew the pair. The two
//! operators of a channel capture on different steps, so after the low byte
//! commits, and before the other operator's next capture, one operator runs
//! one sample on the new low byte while the other still has the old low byte.
//! There is one commit in that sequence, not a window between two commits.
//! Reserve "between the two commits" for a stimulus that actually writes both
//! bytes.
//!
//! An address strobe of `$10` followed by a data strobe of a new low byte, with
//! no write to `$20`, is the one-commit case. Channel 1's modulator is captured
//! for the increment that lands on phase slot 0, and its carrier for phase
//! slot 3. Those captures are steps apart, so one of them can see the new low
//! byte for one sample while the other still has the previous low byte. Grauw
//! and andete demonstrated that mismatched sample from a single F-number byte
//! on MSX hardware. This spec does not claim that holding the pair for a whole
//! frame removes the skew, and it does not claim that channels 4–9 always
//! absorb it. \[C3b]
//!
//! <https://www.msx.org/forum/development/msx-development/limitations-msx-music?page=4#comment-371860>
//!
//! Electrical limits from the application manual. Figures in the manual are
//! scans and were not re-measured off the page images. \[C5]
//!
//! | Symbol | Min | Meaning |
//! |---|---|---|
//! | TAS | 10 ns | A0 setup |
//! | TAH | 10 ns | A0 hold |
//! | TCSW | 80 ns | CS write width |
//! | TWW | 110 ns | WE pulse width |
//! | TWS | 30 ns | WE setup |
//! | TWDS | 10 ns | Data setup |
//! | TWDH | 25 ns | Data hold |
//! | NICW | 80 φM | IC low width |
//!
//! `TCSW`, `TWW` and `TWDH` were measured with either `CS` or `WE` high. `VIH`
//! is 2.0 V, `VIL` is 0.8 V. `IC` and `CS` have a typical 100 kΩ pull-up.
//! Standard timing levels are VDL = 2.0 V and VIL = 0.8 V. \[C5]
//!
//! `CS` = 0, `WE` = 1, `A0` = 0 is "bus inhibited" in the application manual's
//! mode table. The 1986 datasheet pin table says that combination drives test
//! data on D0 and D1. Serial format, bit timing and a YM2413 silicon capture of
//! those pins are open.
//! [U-0481]. \[C16a]
//!
//! The programmer-visible register file is write-only, apart from that test
//! readout. `IC` low clears the registers. The manual's register count is about
//! 271 bits. \[C5]
//!
//! [U-0481]: archived source
//! [U-0482]: archived source
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bus {
    pub(super) byte: u8,
    address: u8,
    data: u8,
    mode_address: Option<u8>,
    histories: [u8; 2],
    strobes: [bool; 2],
    armed: bool,
    pending: bool,
}

pod_struct!(Bus {
    1 => byte: u8, 2 => address: u8, 3 => data: u8, 4 => mode_address: Option<u8>,
    5 => histories: [u8; 2], 6 => strobes: [bool; 2], 7 => armed: bool, 8 => pending: bool,
});

impl Bus {
    /// Latches, strobe histories and flags are clear, and no mode address is
    /// held (C16c).
    pub(super) const COLD: Self = Self {
        byte: 0,
        address: 0,
        data: 0,
        mode_address: None,
        histories: [0; 2],
        strobes: [false; 2],
        armed: false,
        pending: false,
    };

    pub(super) fn write(&mut self, data_port: bool, value: u8) {
        self.byte = value;
        self.strobes[usize::from(data_port)] = true;
    }

    pub(super) fn mode_write(&self) -> Option<(u8, u8)> {
        self.mode_address
            .filter(|_| self.histories[1] == 1)
            .map(|address| (address, self.byte))
    }

    pub(super) fn channel_write(&mut self, step: u8) -> Option<(u8, u8)> {
        let address_edge = self.histories[0] == 1;
        let data_edge = self.histories[1] == 1;
        if address_edge {
            self.armed = self.byte < 0x40;
            self.pending = false;
            self.mode_address = (self.byte < 0x10).then_some(self.byte);
            if self.armed {
                self.address = self.byte;
            }
        }
        let commit = self.pending && step == self.address & 15;
        if data_edge && self.armed {
            self.data = self.byte;
            self.pending = true;
        }
        commit.then_some((self.address >> 4, self.data))
    }

    pub(super) fn finish_step(&mut self) {
        for (history, strobe) in self.histories.iter_mut().zip(&mut self.strobes) {
            *history = (*history << 1 | u8::from(*strobe)) & 3;
            *strobe = false;
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.address < 0x40
            && self.histories.iter().all(|&h| h <= 3)
            && self.mode_address.is_none_or(|a| a < 0x10)
    }
}
