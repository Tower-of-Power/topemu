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
//!    schedule another transfer. Exact abort/readback edges are U-2677.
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
//!    Start the first falling edge at half a period after the accepted
//!    start write in the edge model; the suite measures the completion
//!    interval plus harness overhead, and the precise first edge is
//!    U-2677. Suite timer values in table order (8 slow, 8 fast, 32 slow,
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
//!    unit has no parent cable assertion and should not start a multiplayer
//!    round (suite times out without a cable). NBA has only the generic
//!    Normal completion timer at these writes; mGBA can schedule a solo
//!    completion and drives idle SC high, which published observations
//!    suggest may float electrically. Present idle SC high to software.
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

use super::board::{low_halfword, merge_bytes};

/// Partial standalone shifter. Full pin-level serial replaces this in #518.
#[derive(Clone, Copy, Default, Pod)]
pub(super) struct SerialBaseline {
    #[id(1)]
    siocnt: u16,
    #[id(2)]
    rcnt: u16,
    #[id(3)]
    end: Option<u64>,
    #[id(4)]
    pins_low: u8,
}

impl SerialBaseline {
    pub(super) fn reset(&mut self) {
        *self = Self {
            pins_low: self.pins_low,
            ..Self::default()
        };
    }

    pub(super) fn advance(&mut self, at: MasterCycle) -> u16 {
        if self.end != Some(at.0) {
            return 0;
        }
        self.end = None;
        self.siocnt &= !0x80;
        if self.siocnt & 0x4000 != 0 { 1 << 7 } else { 0 }
    }

    /// Deliver external levels without advancing the internal shift clock.
    pub(super) fn receive(&mut self, pins: super::SioPins) -> u16 {
        let low = pins.bits() ^ 0x0f;
        let falling_si = low & !self.pins_low & 4 != 0;
        self.pins_low = low;
        if falling_si && self.rcnt & 0xc140 == 0x8100 {
            super::power::SIO
        } else {
            0
        }
    }

    pub(super) fn read(&self, offset: u16) -> Option<u8> {
        let word = match offset & !1 {
            0x128 => self.siocnt,
            0x134 if self.rcnt & 0xc000 == 0x8000 => {
                let inputs = !(self.rcnt >> 4) & 0xf;
                (self.rcnt & !inputs) | (u16::from(self.pins_low ^ 0xf) & inputs)
            }
            0x134 => self.rcnt,
            0x136 | 0x142 | 0x15a => 0,
            _ => return None,
        };
        Some(word.to_le_bytes()[usize::from(offset & 1)])
    }

    pub(super) fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply {
        match op {
            Mmio::Read { offset, size } => {
                super::board::read_mmio_lanes(offset, size, |lane| self.read(lane))
            }
            Mmio::Write {
                offset,
                size,
                value,
            } => {
                let size = if size == Size::Long { Size::Word } else { size };
                match offset & !1 {
                    0x128 => {
                        let old = self.siocnt;
                        self.siocnt =
                            low_halfword(merge_bytes(u32::from(old), offset & 1, size, value));
                        if self.siocnt & 0x80 == 0 {
                            self.end = None;
                        } else if old & 0x80 == 0 {
                            let shift = if self.siocnt & 0x1000 != 0 { 2 } else { 0 };
                            let base = if self.siocnt & 2 != 0 { 64 } else { 512 };
                            self.end = Some(at.0 + (base << shift));
                        }
                    }
                    0x134 => {
                        self.rcnt = low_halfword(merge_bytes(
                            u32::from(self.rcnt),
                            offset & 1,
                            size,
                            value,
                        ));
                    }
                    _ => {}
                }
                MmioReply::default()
            }
        }
    }

    pub(super) fn valid(&self, tick: u64) -> bool {
        self.pins_low <= 0xf
            && self.end.is_some() == (self.siocnt & 0x80 != 0)
            && self
                .end
                .is_none_or(|end| (tick..=tick + 2048).contains(&end))
    }
}
