// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance serial input/output controller (S-GBA-SYS).
//!
//! ## Used in
//!
//! AGB, AGS, OXY (different external connector) and GBP. The following
//! specifies native GBA mode. DMG/CGB link mode has its own controller ABI.
//!
//! ## Overview
//!
//! Link signals are SC (clock), SD (shared data or handshake), SI (input)
//! and SO (output). The local clock is 16,777,216 Hz. A link endpoint
//! supplies topology and timestamped line/command transitions. The core
//! owns effective line levels, decoder state and completion/IRQ deadlines.
//! Snapshot the active mode, latches, bits/frame progress and pending events
//! when saving state. Normal, Multiplayer and General-purpose are the base
//! modes. UART (#644) and JOY Bus (#648) use the contracts below.
//!
//! ## Register map
//!
//! All addresses below prefixed with 0400. Values are little-endian.
//! Halfwords at +0/+2 form words where indicated. Preserve byte lanes on
//! partial writes; dispatch the two halfword transactions of a word in
//! increasing address order, with mode and start effects at their bus write.
//!
//! | Offset | Register | Interpretation |
//! |--------|----------|----------------|
//! | 0120/0122 | SIODATA32 | Normal32 shift register low/high, RW |
//! | 0120/0122/0124/0126 | SIOMULTI0–3 | Multiplayer receive words, read-only by suite |
//! | 0128 | SIOCNT | Serial controls and link status, mode-specific |
//! | 012A | SIODATA8 / `SIOMLT_SEND` | Normal8/UART byte lane, or Multiplayer 16-bit transmit |
//! | 0134 | RCNT | Pin states, GPIO controls and mode override |
//! | 0140 | JOYCNT | JOY interrupt enable and W1C command flags |
//! | 0150/0152 | `JOY_RECV` | JOY receive word |
//! | 0154/0156 | `JOY_TRANS` | JOY transmit word |
//! | 0158 | JOYSTAT | JOY status and user flags |
//!
//! | RCNT[15:14] | SIOCNT[13:12] | Effective mode |
//! |-------------|---------------|----------------|
//! | 0x | 00 | Normal8 |
//! | 0x | 01 | Normal32 |
//! | 0x | 10 | Multiplayer |
//! | 0x | 11 | UART |
//! | 10 | xx | General-purpose |
//! | 11 | xx | JOY Bus |
//!
//! ## Behavior and quirks
//!
//! 1. **Common pins and IRQ** (single-source, GBATEK \[1]). RCNT bits 0–3
//!    read the resolved SC, SD, SI, SO levels in that order. Bits 4–8
//!    retain writes, bits 9–13 read zero, bits 14–15 select the override.
//!    In a pin override, SIOCNT remains CPU-visible with its selected
//!    register interpretation; its serial transmitter stops driving the
//!    connector. Serial IRQ events set IF bit 7; IE, IME and CPSR.I govern
//!    wake/entry separately. At a completion edge, commit data/status and
//!    clear busy before posting IF. Repeated starts while busy do not
//!    schedule another transfer. Pending U-2677, changing effective mode
//!    or clock source cancels the Normal continuation without an IRQ.
//!    Clearing Normal busy explicitly also cancels it.
//! 2. **Normal controls** (single-source, GBATEK, latency consensus
//!    \[1]\[2]\[4]). SIOCNT bits 0/1 select external/internal SC
//!    (1=internal on bit 0) and slow/fast rate (1=fast on bit 1).
//!    Bit 2 reads SI, bit 3 supplies the idle SO level, bits 4–6 and
//!    15 read zero, bit 7 starts/arms and reports active, bits 8–11
//!    retain writes, bit 12 selects width, bit 13 is zero and bit 14
//!    enables completion IRQ. Load data before arming. Internally clocked
//!    SC idles high, falls to present the next MSB-first output bit, and
//!    rises to sample SI while both ends shift simultaneously. An external
//!    clock endpoint waits for incoming edges; its baud selector has no
//!    effect. After the last rising edge the register holds the received
//!    value and SO reverts to the idle setting. The cable can cross SI/SO
//!    in two-peer mode, or chain SO to the next SI for one-way forwarding
//!    with the parent's SI grounded. A pulled-up, disconnected SI receives
//!    all ones. Store the upper byte of the Normal8 register for readback
//!    (suite \[3]); the shifter uses the low byte. Select Normal32 before
//!    writing the data halfwords.
//!
//!    | Internal divider | Rate | Half bit (cycles) | 8-bit completion | 32-bit completion |
//!    |------------------|------|-------------------|------------------|-------------------|
//!    | 64 | 262,144 bps | 32 | 512 | 2048 |
//!    | 8 | 2,097,152 bps | 4 | 64 | 256 |
//!
//!    Start the first falling edge half a period and six cycles after the
//!    accepted start write; the suite measures the completion interval plus
//!    harness overhead, and its four rows agree on the six cycles at every
//!    rate and width. Where in the exchange they fall is U-2677. SD reads low
//!    (suite). Suite timer values in table order (8 slow, 8 fast, 32 slow,
//!    32 fast) are 0279, 00B9, 0879, 0179 hex. NBA uses the same four
//!    completion intervals for its unlinked model; that model schedules
//!    a completion without an external peer even when external clock is
//!    selected. The cable contract requires actual external edges.
//! 3. **Multiplayer controls** (single-source, GBATEK and suite
//!    \[1]\[3]). SIOCNT bits 0–1 select baud. Bit 2 reads SI (0 parent,
//!    1 child); bit 3 reads SD readiness (1 ready); bits 4–5 report
//!    assigned slot (undefined before first exchange); bit 6 flags link
//!    error; bit 7 starts on parent and reads busy on all participants;
//!    bits 8–11 retain writes, bits 12–13 read 10, bit 14 enables
//!    completion IRQ and bit 15 reads zero. Writable send word is local
//!    to each player. Receive words start a transfer as FFFF and the
//!    sender's own word appears in the corresponding slot on every peer.
//!    GBATEK labels the receive words RW. The suite expects a write of
//!    FFFF to leave their initial zero unchanged, so treat writes as
//!    ignored. Nintendo also labels them RW \[7]. Before start, ready depends on all attached endpoints
//!    being in Multiplayer mode; software still needs to coordinate
//!    which round owns each send word.
//! 4. **Multiplayer wire and cycle schedule** (single-source, GBATEK
//!    and mGBA \[1]\[4]). Parent pulls SC low for the exchange; its SI
//!    is grounded by the cable. The parent sends a low start bit, 16
//!    data bits and a high stop bit on shared SD. It then asserts SO low
//!    to pass the turn to child 1's SI. Child 1, child 2 and child 3
//!    repeat in slot order while present. Send the 16 data bits low bit first, per the
//!    Nintendo transition diagram \[7]. Commit each slot
//!    to every participant. A missing following child ends the exchange
//!    after a timeout; untouched slots retain FFFF. A child recognizes
//!    busy after a low start indication lasting three master cycles
//!    (official, Nintendo \[7]). A child seeing busy
//!    without receiving its token, or seeing an invalid stop bit, can
//!    report error at completion. Complete by raising SC and releasing
//!    SO high, publishing slot IDs and clearing busy on all participants.
//!    These completion budgets are the mGBA cable model, in native cycles
//!    from the accepted parent start, with participant count including
//!    the parent. They include handoff and empty-slot time, and are a
//!    scheduling baseline pending bench traces.
//!
//!    | Rate | 1 | 2 | 3 | 4 |
//!    |------|---|---|---|---|
//!    | 9600 | 31976 | 63427 | 94884 | 125829 |
//!    | 38400 | 8378 | 16241 | 24104 | 31457 |
//!    | 57600 | 5750 | 10998 | 16241 | 20972 |
//!    | 115200 | 3140 | 5755 | 8376 | 10486 |
//!
//!    Position the 18 bits of each frame at the selected baud using
//!    fractional cycles (retain phase across bits). For the baseline,
//!    start with the parent frame. Distribute the time left after all
//!    participant frames across token gaps and any final timeout, in
//!    cable order. Clamp the final edge to the selected table deadline
//!    when integer rounding would exceed it. The table gives
//!    round completion, not measured boundaries within a round. A detached
//!    unit has no parent cable assertion and does not start a multiplayer
//!    round (suite times out without a cable); its start bit then stays set
//!    and SD reads ready (suite). NBA has only the generic
//!    Normal completion timer at these writes; mGBA can schedule a solo
//!    completion and drives idle SC high, which published observations
//!    suggest may float electrically. Present idle SC high to software.
//!    Pending U-2678, a stopped parent pauses the schedule. A stopped
//!    child ends the round with an error on the next cable dispatch. A
//!    child whose busy latch was already set retains receive words and
//!    busy until its first resumed oscillator edge, then reports error.
//!    The ideal local token follows the topology. A start without all
//!    seats ready to participate leaves the link idle and posts no IRQ.
//!    U-2678 tracks intra-round timing, idle polarity and the error latch.
//! 5. **General-purpose** (single-source, GBATEK \[1]). RCNT bits 4–7
//!    control output enable per pin (0=input, 1=output); bits 0–3 write
//!    output latches and read resolved pin states. Inputs have pull-ups.
//!    External level changes and output writes resolve at their scheduled
//!    bus timestamps; there is no bit clock, busy flag or transfer timer.
//!    RCNT.8 enables IRQ on a falling SI transition, including from
//!    external input while STOP has gated the shift clock. Steady low is
//!    not a second edge. Use SI as an input with compliant accessories.
//!    Exact synchronization and direction-change edges are U-2677.
//! 6. **UART** (official, Nintendo \[7]; GBATEK divergence \[1]).
//!    SIOCNT bits 0–1 select 9600/38400/57600/115200; bit 2 requests CTS
//!    gating (SC low); bit 3 chooses odd instead of even parity; 4 is TX
//!    full, 5 RX empty, 6 error (read clears); 7 chooses 8 rather than 7
//!    bits; 8 enables FIFO; 9 parity; 10 TX; 11 RX; 12–13 are 11; 14
//!    enables serial IRQ; 15 reads zero. SI/SO are RX/TX, SD is an
//!    active-low ready output that crosses to peer SC. Write SIODATA8 to
//!    enqueue, read to dequeue; four bytes in each enabled FIFO in
//!    addition to the shift stage, with FIFO disable clearing queued bytes.
//!    With FIFO off use the single data stage. RX ready requires receive
//!    enable and available capacity; CTS is tested before a new frame.
//!    Frame accounting is one start bit, 7/8 data bits, optional parity,
//!    one stop bit. At nominal baud B a frame of n bits occupies
//!    n×16777216/B cycles; carry the fractional phase. Discard a received frame on framing, parity or overrun error and
//!    set error. With FIFO disabled, IRQ on TX or RX completion or error.
//!    With FIFO enabled, IRQ when TX FIFO empties, RX FIFO fills, or on
//!    error. A first byte moving immediately from TX FIFO to the shifter
//!    can already trigger the empty condition. Disable TX and RX before
//!    switching modes. Both Nintendo and GBATEK describe a required
//!    zero-valued stop bit in their error descriptions. Adopt that value
//!    pending the direct UART capture in U-2679. UART serializes data low
//!    bit first as the initial interoperable baseline.
//! 7. **JOY Bus** (official command and IRQ behavior, Nintendo \[7];
//!    bit position and status order corroborated by the suite and mGBA
//!    \[3]\[4]). The GBA is a device addressed
//!    by an external host. SI is input, SO is output, and SC/SD drive
//!    low. Each wire byte is transmitted most significant bit first
//!    (official, Nintendo \[7]). JOYCNT bits 0/1/2 latch reset/receive/send and
//!    acknowledge on writes of one. Nintendo's command descriptions on
//!    pp. 153–154 apply the enable to reset and both completions.
//!    GBATEK leaves the send/receive IRQ scope open. Use bit 6 for all
//!    three, as mGBA does and as the suite confirms for enable readback
//!    (Nintendo's register prose names bit 5). Capture the delivery
//!    edge and scope on hardware for U-2679.
//!    JOYSTAT bit 1 marks transmit data available (set by a local TX
//!    write, cleared by a host read), bit 3 marks received data available
//!    (set by a host write, cleared by a local RX read), bits 4–5 are
//!    software flags. Other bits read zero. The host command behavior is:
//!
//!    | Command | Payload from host | Reply to host | Local effect |
//!    |---------|-------------------|---------------|--------------|
//!    | FF | none | 00 04 status | reset flag, optional IRQ |
//!    | 00 | none | 00 04 status | poll only |
//!    | 14 | none | TX word low byte first, then status | send flag and optional IRQ; status reply samples before clearing bit 1 |
//!    | 15 | RX word low byte first | status | commit RX and set status bit 3 and receive flag, then optionally IRQ |
//!
//!    Status means JOYSTAT low byte. SIOCNT bit 14 does not gate these
//!    interrupts. The byte protocol is usable independently of physical
//!    pulse timing. The mGBA model triggers RX/TX status effects on either halfword,
//!    while Nintendo documents word accesses. Use either halfword as
//!    the baseline and qualify narrower access in #648. Command
//!    timing and wire/status sampling edges remain U-2679.
//!
//! ## Acceptance vectors
//!
//! - Normal8 slow: exchange A5 and 3C over crossed data lines. After 512
//!   cycles the master reads 3C and the armed peer A5; bit 7 is clear and
//!   each enabled completion sets IF.7. An unclocked peer stays armed.
//! - Multiplayer fast: a parent sending 1234 and two children sending
//!   5678 and 9ABC receive `[1234,5678,9ABC,FFFF]` by cycle 8376, with IDs
//!   0/1/2, busy clear, and independent IRQ enables.
//! - General-purpose: with input SI=1, set RCNT=8100 and deliver SI=0
//!   at cycle t. RCNT.2 reads zero after t and one serial request is
//!   posted. Repeating SI=0 does not post another request.
//! - UART (Nintendo manual vector, pending wire qualification): with
//!   FIFO enabled, TX enabled and CTS low, queue one byte
//!   while idle. The byte moves to the shifter and empties the FIFO;
//!   SIOCNT.14 enables an IRQ on that transition.
//! - JOY: host writes 15 78 56 34 12. Local RX sees 12345678, JOYCNT.1
//!   latches, and the reply has JOYSTAT.3 set. Reading RX clears its ready
//!   bit; acknowledging JOYCNT.1 clears the completion flag.
//!
//! ## Known unknowns
//!
//! - U-2677 — Normal/GPIO pin edges, active writes, mode changes and IRQ latency.
//! - U-2678 — Multiplayer handoff/timeout, detached behavior and live pin/readback timing.
//! - U-2679 — UART framing/threshold timing and JOY Bus wire timing/status ordering.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK communication ports](https://problemkaputt.de/gbatek.htm#gbacommunicationports),
//!    `gbatek.htm:2417-2965`.
//! 2. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/bus/io.cc:607-627`.
//! 3. mGBA suite e6942030d25f, `src/sio-read.c:20-115,124-154` and
//!    `src/sio-timing.c:25-34,52-98`. Embedded expectations, single-source.
//! 4. mGBA c63a312f61a6, `src/gba/sio.c:14-19,143-235,249-267,351-434,442-489`
//!    and `src/gba/io.c:487-499,889-893,960-963` JOY data access effects.
//! 5. Deferred transport issues [#644](https://github.com/Tower-of-Power/topemu/issues/644)
//!    and [#648](https://github.com/Tower-of-Power/topemu/issues/648).
//! 6. Stephen Stair, [GBA Communications Information v0.2](https://www.akkit.org/info/gba_comms.html),
//!    Normal and Multiplayer timing diagrams and cable topology.
//! 7. Nintendo, [AGB Programming Manual](https://mutantstargoat.com/~nuclear/tmp/gba_prog_manual.pdf),
//!    AGB-06-0001-002B6 pp. 137–154, Multiplayer, UART and JOY Bus.

use top_agb_ppu::ports::{Mmio, MmioReply};
use top_bus::Size;
use top_state::Pod;
use top_time::gba::MasterCycle;

use crate::{
    bus::{low_halfword, merge_bytes, read_mmio_lanes},
    ports::{SioDrive, SioPins, SioSignals},
};

const START: u16 = 0x0080;
const IRQ: u16 = 0x4000;
const CONTROL: u16 = 0x7f0f;
const RCNT: u16 = 0xc1ff;
/// From an accepted Normal start to the shift clock's first half period.
const START_DELAY: u64 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal8,
    Normal32,
    Multi,
    Gpio,
    Deferred,
}

impl Mode {
    const fn width(self) -> u8 {
        match self {
            Self::Normal8 => 8,
            Self::Normal32 => 32,
            _ => 0,
        }
    }
}

/// A shifter with board-local clock deadlines. Pin levels are active-low
/// in storage so the cold and disconnected state has pulled-up inputs.
#[derive(Clone, Copy, Pod)]
pub struct Sio {
    #[id(1)]
    control: u16,
    #[id(2)]
    rcnt: u16,
    #[id(3)]
    data32: u32,
    #[id(4)]
    send: u16,
    #[id(5)]
    words: [u16; 4],
    #[id(6)]
    remaining: u8,
    #[id(7)]
    shift: u32,
    #[id(8)]
    half_period: u8,
    #[id(9)]
    clock_low: bool,
    #[id(10)]
    next: Option<u64>,
    #[id(11)]
    pins_low: u8,
    #[id(12)]
    external_low: u8,
    #[id(13)]
    multi_status: u8,
    #[id(14)]
    multi_start: bool,
    #[id(15)]
    output_bit: bool,
}

impl Sio {
    /// Port at power-on with no cable. The detached readings of the test suite
    /// start from this state.
    pub const COLD: Self = Self {
        // Normal8 with nothing started. The references give no reset value for
        // SIOCNT and RCNT, and initial register latches are U-2670.
        control: 0,
        rcnt: 0,
        // The receive words are zero until a round completes (note 3). The
        // other data latches use the same baseline value.
        data32: 0,
        send: 0,
        words: [0; 4],
        // No transfer is running.
        remaining: 0,
        shift: 0,
        half_period: 0,
        clock_low: false,
        next: None,
        multi_status: 0,
        multi_start: false,
        output_bit: false,
        // Active-low storage: no pin is pulled low.
        pins_low: 0,
        external_low: 0,
    };

    pub fn reset(&mut self) {
        *self = Self {
            external_low: self.external_low,
            ..Self::COLD
        };
    }

    pub const fn mode(&self) -> Mode {
        match (self.rcnt >> 14, (self.control >> 12) & 3) {
            (2, _) => Mode::Gpio,
            (3, _) => Mode::Deferred,
            (_, 0) => Mode::Normal8,
            (_, 1) => Mode::Normal32,
            (_, 2) => Mode::Multi,
            _ => Mode::Deferred,
        }
    }

    const fn control_mask(control: u16) -> u16 {
        match control & 0x3000 {
            0x2000 => 0x7f03,
            // Bit 7 is the UART's data length.
            0x3000 => CONTROL | START,
            _ => 0x7f0b,
        }
    }

    const fn internal(&self) -> bool {
        self.control & 1 != 0
    }

    fn cancel(&mut self) {
        self.remaining = 0;
        self.shift = 0;
        self.half_period = 0;
        self.clock_low = false;
        self.output_bit = false;
        self.next = None;
        self.multi_start = false;
        self.multi_status &= !0x80;
    }

    fn arm(&mut self, at: MasterCycle) {
        self.remaining = self.mode().width();
        self.output_bit = self.control & 8 != 0;
        self.shift = if self.remaining == 8 {
            u32::from(self.send.to_le_bytes()[0])
        } else {
            self.data32
        };
        if self.internal() {
            self.half_period = if self.control & 2 == 0 { 32 } else { 4 };
            self.next = Some(at.0 + START_DELAY + u64::from(self.half_period));
        }
    }

    pub fn clock_edge(&mut self, at: MasterCycle) -> bool {
        if self.next != Some(at.0) {
            return false;
        }
        self.clock_low = !self.clock_low;
        self.next = Some(at.0 + u64::from(self.half_period));
        true
    }

    /// The next edge of the internal shift clock.
    pub fn next_clock(&self) -> u64 {
        self.next.unwrap_or(u64::MAX)
    }

    pub fn drive(&self) -> SioDrive {
        let (mask, levels) = match self.mode() {
            Mode::Gpio => {
                let gpio = self.rcnt.to_le_bytes()[0];
                (gpio >> 4, gpio & 15)
            }
            Mode::Normal8 | Mode::Normal32 => {
                let so = if self.remaining == 0 {
                    self.control & 8 != 0
                } else {
                    self.output_bit
                };
                // SD is low outside Multiplayer, UART and GPIO.
                (
                    8 | 2 | u8::from(self.internal()),
                    u8::from(so) << 3 | u8::from(!self.clock_low),
                )
            }
            Mode::Deferred if self.rcnt >> 14 == 3 => (3, 0),
            Mode::Multi | Mode::Deferred => (0, 0),
        };
        SioDrive {
            mask: SioPins::from_bits(mask),
            levels: SioPins::from_bits(levels),
        }
    }

    pub fn external(&mut self, pins: SioPins) {
        self.external_low = pins.bits() ^ 15;
    }

    pub const fn external_low(&self) -> u8 {
        self.external_low
    }

    pub fn resolve_detached(&mut self, shift: bool) -> SioSignals {
        let drive = self.drive();
        let clock_low = (self.external_low | (drive.mask.bits() & !drive.levels.bits())) & 1 != 0;
        if shift {
            self.present(clock_low);
        }
        let drive = self.drive();
        let levels = !(self.external_low | (drive.mask.bits() & !drive.levels.bits()));
        self.receive(SioPins::from_bits(levels), shift)
    }

    pub fn present(&mut self, clock_low: bool) {
        if clock_low && self.pins_low & 1 == 0 && self.remaining != 0 {
            self.output_bit = self.shift & (1 << (self.mode().width() - 1)) != 0;
        }
    }

    pub fn receive(&mut self, pins: SioPins, shift: bool) -> SioSignals {
        let low = pins.bits() ^ 15;
        let falling_si = low & !self.pins_low & 4 != 0;
        let rising_sc = self.pins_low & 1 != 0 && pins.sc;
        self.pins_low = low;
        if falling_si && self.mode() == Mode::Gpio && self.rcnt & 0x0140 == 0x0100 {
            return SioSignals {
                serial_irq: true,
                gpio_si_wake: true,
            };
        }
        if shift && rising_sc && self.remaining != 0 {
            self.shift = (self.shift << 1) | u32::from(pins.si);
            self.remaining -= 1;
            if self.remaining == 0 {
                if self.mode() == Mode::Normal8 {
                    self.send = (self.send & 0xff00) | u16::from(self.shift.to_le_bytes()[0]);
                } else {
                    self.data32 = self.shift;
                }
                self.cancel();
                return self.completion();
            }
        }
        SioSignals::default()
    }

    fn completion(&self) -> SioSignals {
        SioSignals {
            serial_irq: self.control & IRQ != 0,
            gpio_si_wake: false,
        }
    }

    pub fn multi_ready(&mut self, ready: bool) {
        self.multi_status = (self.multi_status & !8) | (u8::from(ready) << 3);
    }

    pub fn take_multi_start(&mut self) -> Option<u8> {
        (self.mode() == Mode::Multi && core::mem::take(&mut self.multi_start))
            .then_some(self.control.to_le_bytes()[0] & 3)
    }

    pub fn multi_begin(&mut self) {
        self.words = [u16::MAX; 4];
        self.multi_status = (self.multi_status & !0x40) | 0x80;
    }

    pub const fn multi_busy(&self) -> bool {
        self.multi_status & 0x80 != 0
    }

    pub const fn multi_send(&self) -> u16 {
        self.send
    }

    pub fn multi_word(&mut self, slot: usize, word: u16) {
        self.words[slot] = word;
    }

    pub fn multi_finish(&mut self, slot: u8, error: bool) -> SioSignals {
        self.multi_status = (self.multi_status & 8) | (slot << 4) | (u8::from(error) << 6);
        self.completion()
    }

    pub fn read(&self, offset: u16) -> Option<u8> {
        let word = match offset & !1 {
            0x120..=0x126 => match (self.control & 0x3000, offset & 6) {
                (0x2000, _) => self.words[usize::from((offset - 0x120) / 2)],
                (0x1000, 0) => low_halfword(self.data32),
                (0x1000, 2) => low_halfword(self.data32 >> 16),
                _ => 0,
            },
            0x128 => {
                let si = u16::from(self.pins_low & 4 == 0) << 2;
                match self.control & 0x3000 {
                    0x2000 => {
                        self.control & !0xf
                            | si
                            | u16::from(self.multi_status)
                            | self.control & 3
                            | (u16::from(self.multi_start) * START)
                    }
                    // The receiver is empty.
                    0x3000 => self.control | 0x20,
                    _ => {
                        let busy = self.remaining != 0 || self.multi_start;
                        self.control & !4 | si | (u16::from(busy) * START)
                    }
                }
            }
            0x12a if self.control & 0x3000 == 0x3000 => 0,
            0x12a => self.send,
            0x134 => self.rcnt & !15 | u16::from(self.pins_low ^ 15),
            // JOY Bus registers read as idle until #648.
            0x136 | 0x140 | 0x142 | 0x150..=0x15a => 0,
            _ => return None,
        };
        Some(word.to_le_bytes()[usize::from(offset & 1)])
    }

    pub fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply {
        match op {
            Mmio::Read { offset, size } => read_mmio_lanes(offset, size, |lane| self.read(lane)),
            Mmio::Write {
                offset,
                size,
                value,
            } => {
                if size == Size::Long {
                    self.write(at, offset, Size::Word, value);
                    self.write(at, offset + 2, Size::Word, value >> 16);
                } else {
                    self.write(at, offset, size, value);
                }
                MmioReply::default()
            }
        }
    }

    fn write(&mut self, at: MasterCycle, offset: u16, size: Size, value: u32) {
        let merge = |old| low_halfword(merge_bytes(u32::from(old), offset & 1, size, value));
        match offset & !1 {
            0x120 | 0x122 if self.control & 0x3000 == 0x1000 => {
                self.data32 = merge_bytes(self.data32, offset & 3, size, value);
            }
            0x128 => {
                let mode = self.mode();
                let internal = self.internal();
                let busy = self.remaining != 0 || self.multi_busy() || self.multi_start;
                let next = merge(self.control | (u16::from(busy) * START));
                self.control = next & Self::control_mask(next);
                if self.mode() != mode || (mode.width() != 0 && self.internal() != internal) {
                    self.cancel();
                }
                match self.mode() {
                    Mode::Normal8 | Mode::Normal32 if next & START == 0 => self.cancel(),
                    Mode::Normal8 | Mode::Normal32 if self.remaining == 0 && offset == 0x128 => {
                        self.arm(at);
                    }
                    // Without a cable the start stays pending and reads busy,
                    // and the pulled-up SD reads ready. The link takes both.
                    Mode::Multi if !self.multi_busy() && offset == 0x128 => {
                        self.multi_start = next & START != 0;
                        self.multi_status |= 8;
                    }
                    // A pin override keeps the bit without a transfer.
                    Mode::Gpio | Mode::Deferred if self.control & 0x2000 == 0 => {
                        self.multi_start = next & START != 0;
                    }
                    _ => {}
                }
            }
            0x12a => self.send = merge(self.send),
            0x134 => {
                let mode = self.mode();
                self.rcnt = merge(self.rcnt) & RCNT;
                if self.mode() != mode {
                    self.cancel();
                }
            }
            _ => {}
        }
    }

    pub fn valid(&self, tick: u64) -> bool {
        let active = self.remaining != 0;
        let timed = active && self.internal();
        self.control & !Self::control_mask(self.control) == 0
            && self.rcnt & !RCNT == 0
            && self.pins_low < 16
            && self.external_low < 16
            && self.remaining <= self.mode().width()
            && self.next.is_some() == timed
            && (!self.clock_low || timed)
            && if let Some(next) = self.next {
                matches!(self.half_period, 4 | 32)
                    && (tick..tick.saturating_add(START_DELAY + u64::from(self.half_period)))
                        .contains(&next)
            } else {
                self.half_period == 0
            }
            && (!self.multi_start
                || !self.multi_busy()
                    && !matches!(self.mode(), Mode::Normal8 | Mode::Normal32)
                    && self.control & 0x3000 != 0x3000)
            && self.multi_status.trailing_zeros() >= 3
            && (!self.multi_busy() || self.mode() == Mode::Multi)
    }
}

#[cfg(test)]
mod tests {
    use super::{MasterCycle, Mmio, MmioReply, Sio, Size};

    fn write(sio: &mut Sio, offset: u16, value: u32) {
        let size = Size::Word;
        let op = Mmio::Write {
            offset,
            size,
            value,
        };
        assert_eq!(sio.mmio(MasterCycle(0), op), MmioReply::default());
        sio.resolve_detached(false);
        assert!(sio.valid(1));
    }

    /// The register read suite of mgba-emu's test ROM, measured without a
    /// cable. JOYCNT waits for #648.
    #[test]
    fn detached_registers_read_as_measured() {
        const OFFSETS: [u16; 8] = [0x120, 0x122, 0x124, 0x126, 0x128, 0x12a, 0x134, 0x15a];
        for (control, rcnt, expected) in [
            (0x2000, 0, [0, 0, 0, 0, 0x6f8f, 0xffff, 0x01ff, 0]),
            (0x0000, 0, [0, 0, 0, 0, 0x4f8f, 0xffff, 0x01f5, 0]),
            (0x1000, 0, [0xffff, 0xffff, 0, 0, 0x5f8f, 0xffff, 0x01f5, 0]),
            (0x3000, 0, [0, 0, 0, 0, 0x7faf, 0, 0x01ff, 0]),
            (0, 0x8000, [0, 0, 0, 0, 0x4f8f, 0xffff, 0x81ff, 0]),
            (0, 0xc000, [0, 0, 0, 0, 0x4f8f, 0xffff, 0xc1fc, 0]),
        ] {
            for (offset, expected) in OFFSETS.into_iter().zip(expected) {
                let mut sio = Sio::COLD;
                write(&mut sio, 0x134, rcnt);
                write(&mut sio, 0x128, control);
                let value = match offset {
                    0x128 => control | 0xcfff,
                    0x134 => rcnt | 0x3fff,
                    _ => 0xffff,
                };
                write(&mut sio, offset, value);
                let read = [offset, offset + 1].map(|lane| sio.read(lane).unwrap());
                assert_eq!(
                    u16::from_le_bytes(read),
                    expected,
                    "{control:04x} {rcnt:04x} {offset:03x}"
                );
            }
        }
    }
}
