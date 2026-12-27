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

pub mod rfu;

use top_agb_ppu::ports::{Mmio, MmioReply};
use top_bus::Size;
use top_state::Pod;
use top_time::gba::MasterCycle;

use crate::{
    bus::{low_halfword, merge_bytes, read_mmio_lanes},
    link_cable::BAUD,
    ports::{SioDrive, SioPins, SioSignals},
};

const START: u16 = 0x0080;
const IRQ: u16 = 0x4000;
const CONTROL: u16 = 0x7f0f;
const RCNT: u16 = 0xc1ff;
/// From an accepted Normal start to the shift clock's first half period.
const START_DELAY: u64 = 6;
/// GBA master clock in Hz, used as the UART baud numerator.
const MASTER_CLOCK: u64 = 16_777_216;
const UART_FIFO_CAP: usize = 4;
const UART_FIFO_MASK: usize = UART_FIFO_CAP - 1;
const _: () = assert!(UART_FIFO_CAP.is_power_of_two());

const UART_CTS: u16 = 0x0004;
const UART_PARITY_ODD: u16 = 0x0008;
const UART_TX_FULL: u16 = 0x0010;
const UART_RX_EMPTY: u16 = 0x0020;
const UART_ERROR: u16 = 0x0040;
const UART_DATA_8BIT: u16 = 0x0080;
const UART_FIFO_EN: u16 = 0x0100;
const UART_PARITY_EN: u16 = 0x0200;
const UART_TX_EN: u16 = 0x0400;
const UART_RX_EN: u16 = 0x0800;
const UART_MODE: u16 = 0x3000;
/// Both Nintendo and GBATEK describe a required zero stop bit (U-2679).
const UART_STOP_BIT: bool = false;

const UART_FLAG_TX_ACTIVE: u8 = 1 << 0;
const UART_FLAG_TX_PENDING: u8 = 1 << 1;
const UART_FLAG_RX_ACTIVE: u8 = 1 << 2;
const UART_FLAG_RX_HAS_DATA: u8 = 1 << 3;
const UART_FLAG_ERROR: u8 = 1 << 4;
const UART_FLAG_IRQ_PENDING: u8 = 1 << 5;
const UART_FLAG_TX_DONE: u8 = 1 << 6;
const UART_FLAG_MASK: u8 = 0x7f;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal8,
    Normal32,
    Multi,
    Uart,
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

/// One UART serial frame carried across the far-end seam.
///
/// Data is right-aligned and masked to `bits` (7 or 8). When parity is
/// enabled, `parity` holds the wire parity bit. Per quirk 6 and U-2679,
/// the expected stop bit is `false` (0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UartFrame {
    pub data: u8,
    pub bits: u8,
    pub parity: Option<bool>,
    pub stop_bit: bool,
}

/// Far-end peer for the GBA SIO UART mode.
///
/// A future link transport or test double implements this trait so the
/// machine-side UART logic remains independent of session or host I/O.
pub trait UartEndpoint {
    /// Called when the GBA completes transmitting one frame on SO.
    fn on_tx(&mut self, at: MasterCycle, frame: UartFrame);

    /// Whether the peer asserts CTS (active-low into the GBA's SC pin).
    fn cts_low(&self) -> bool {
        true
    }

    /// Supplies the next incoming frame when the receiver is idle.
    fn poll_rx(&mut self, _at: MasterCycle) -> Option<UartFrame> {
        None
    }
}

impl UartEndpoint for () {
    fn on_tx(&mut self, _at: MasterCycle, _frame: UartFrame) {}

    /// Detached SC is pulled up, so CTS is not asserted.
    fn cts_low(&self) -> bool {
        false
    }
}

/// Compute the even (`odd == false`) or odd (`odd == true`) parity bit for
/// `data`.
const fn compute_parity(data: u8, odd: bool) -> bool {
    ((data.count_ones() & 1) != 0) ^ odd
}

/// Exact rational frame duration in master cycles:
/// `n * 16_777_216 / BAUD[baud_idx]` with remainder carried in `rem`.
///
/// `n = 1 (start) + bits + parity + 1 (stop)`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "num % baud < baud <= 115_200, which fits in u32"
)]
pub const fn uart_frame_cycles(bits: u8, has_parity: bool, baud_idx: u8, rem: u32) -> (u64, u32) {
    let n = 2 + (bits as u64) + (has_parity as u64);
    let baud = BAUD[(baud_idx & 3) as usize];
    let num = n * MASTER_CLOCK + (rem as u64);
    let cycles = num / baud;
    (cycles, (num % baud) as u32)
}

const fn uart_bits(control: u16) -> u8 {
    if control & UART_DATA_8BIT != 0 { 8 } else { 7 }
}

const fn uart_data_mask(control: u16) -> u8 {
    if control & UART_DATA_8BIT != 0 {
        0xff
    } else {
        0x7f
    }
}

/// UART mode FIFOs, shift stages, fractional baud accumulators and flags.
#[derive(Clone, Copy, Pod)]
struct Uart {
    #[id(1)]
    tx_fifo: [u8; UART_FIFO_CAP],
    #[id(2)]
    tx_head: u8,
    #[id(3)]
    tx_len: u8,
    #[id(4)]
    rx_fifo: [u8; UART_FIFO_CAP],
    #[id(5)]
    rx_head: u8,
    #[id(6)]
    rx_len: u8,
    #[id(7)]
    rx_data: u8,
    #[id(8)]
    tx_byte: u8,
    #[id(9)]
    tx_bits: u8,
    #[id(10)]
    tx_parity: Option<bool>,
    #[id(11)]
    tx_deadline: Option<u64>,
    #[id(12)]
    tx_rem: u32,
    #[id(13)]
    rx_byte: u8,
    #[id(14)]
    rx_bits: u8,
    #[id(15)]
    rx_parity: Option<bool>,
    #[id(16)]
    rx_stop_bit: bool,
    #[id(17)]
    rx_deadline: Option<u64>,
    #[id(18)]
    rx_rem: u32,
    #[id(19)]
    last_tx_data: u8,
    #[id(20)]
    last_tx_bits: u8,
    #[id(21)]
    last_tx_parity: Option<bool>,
    #[id(22)]
    flags: u8,
}

impl Uart {
    const COLD: Self = Self {
        tx_fifo: [0; UART_FIFO_CAP],
        tx_head: 0,
        tx_len: 0,
        rx_fifo: [0; UART_FIFO_CAP],
        rx_head: 0,
        rx_len: 0,
        rx_data: 0,
        tx_byte: 0,
        tx_bits: 0,
        tx_parity: None,
        tx_deadline: None,
        tx_rem: 0,
        rx_byte: 0,
        rx_bits: 0,
        rx_parity: None,
        rx_stop_bit: false,
        rx_deadline: None,
        rx_rem: 0,
        last_tx_data: 0,
        last_tx_bits: 0,
        last_tx_parity: None,
        flags: 0,
    };

    const fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    fn set(&mut self, flag: u8, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }

    const fn tx_full(&self, control: u16) -> bool {
        if control & UART_FIFO_EN != 0 {
            self.tx_len as usize == UART_FIFO_CAP
        } else {
            self.has(UART_FLAG_TX_ACTIVE) || self.has(UART_FLAG_TX_PENDING)
        }
    }

    const fn rx_empty(&self, control: u16) -> bool {
        if control & UART_FIFO_EN != 0 {
            self.rx_len == 0
        } else {
            !self.has(UART_FLAG_RX_HAS_DATA)
        }
    }

    const fn rx_full(&self, control: u16) -> bool {
        if control & UART_FIFO_EN != 0 {
            self.rx_len as usize == UART_FIFO_CAP
        } else {
            self.has(UART_FLAG_RX_HAS_DATA)
        }
    }

    const fn error(&self) -> bool {
        self.has(UART_FLAG_ERROR)
    }

    const fn has_tx_waiting(&self, control: u16) -> bool {
        control & UART_TX_EN != 0
            && !self.has(UART_FLAG_TX_ACTIVE)
            && (self.has(UART_FLAG_TX_PENDING) || (control & UART_FIFO_EN != 0 && self.tx_len != 0))
    }

    fn has_deadline_at(&self, at: u64) -> bool {
        self.tx_deadline == Some(at) || self.rx_deadline == Some(at)
    }

    fn clear_error(&mut self) {
        self.set(UART_FLAG_ERROR, false);
    }

    fn clear_fifos(&mut self) {
        self.tx_head = 0;
        self.tx_len = 0;
        self.rx_head = 0;
        self.rx_len = 0;
    }

    fn cancel_transfers(&mut self) {
        self.set(UART_FLAG_TX_ACTIVE, false);
        self.set(UART_FLAG_TX_PENDING, false);
        self.set(UART_FLAG_RX_ACTIVE, false);
        self.set(UART_FLAG_IRQ_PENDING, false);
        self.set(UART_FLAG_TX_DONE, false);
        self.tx_deadline = None;
        self.rx_deadline = None;
        self.tx_rem = 0;
        self.rx_rem = 0;
        self.clear_fifos();
    }

    const fn next_deadline(&self) -> u64 {
        let tx = match self.tx_deadline {
            Some(at) => at,
            None => u64::MAX,
        };
        let rx = match self.rx_deadline {
            Some(at) => at,
            None => u64::MAX,
        };
        if tx < rx { tx } else { rx }
    }

    fn take_irq(&mut self) -> bool {
        let pending = self.has(UART_FLAG_IRQ_PENDING);
        self.set(UART_FLAG_IRQ_PENDING, false);
        pending
    }

    fn take_tx(&mut self) -> Option<UartFrame> {
        if !self.has(UART_FLAG_TX_DONE) {
            return None;
        }
        self.set(UART_FLAG_TX_DONE, false);
        Some(UartFrame {
            data: self.last_tx_data,
            bits: self.last_tx_bits,
            parity: self.last_tx_parity,
            stop_bit: UART_STOP_BIT,
        })
    }

    fn peek_rx(&self, control: u16) -> u8 {
        if control & UART_FIFO_EN != 0 {
            if self.rx_len == 0 {
                0
            } else {
                self.rx_fifo[usize::from(self.rx_head) & UART_FIFO_MASK]
            }
        } else if self.has(UART_FLAG_RX_HAS_DATA) {
            self.rx_data
        } else {
            0
        }
    }

    fn pop_rx(&mut self, control: u16) {
        if control & UART_FIFO_EN != 0 {
            if self.rx_len > 0 {
                self.rx_head = (self.rx_head + 1) & 3;
                self.rx_len -= 1;
            }
        } else {
            self.set(UART_FLAG_RX_HAS_DATA, false);
        }
    }

    fn push_tx_fifo(&mut self, byte: u8) -> bool {
        if usize::from(self.tx_len) >= UART_FIFO_CAP {
            return false;
        }
        let slot = usize::from(self.tx_head + self.tx_len) & UART_FIFO_MASK;
        self.tx_fifo[slot] = byte;
        self.tx_len += 1;
        true
    }

    fn pop_tx_fifo(&mut self) -> Option<u8> {
        if self.tx_len == 0 {
            return None;
        }
        let byte = self.tx_fifo[usize::from(self.tx_head) & UART_FIFO_MASK];
        self.tx_head = (self.tx_head + 1) & 3;
        self.tx_len -= 1;
        Some(byte)
    }

    fn push_rx_fifo(&mut self, byte: u8) -> bool {
        if usize::from(self.rx_len) >= UART_FIFO_CAP {
            return false;
        }
        let slot = usize::from(self.rx_head + self.rx_len) & UART_FIFO_MASK;
        self.rx_fifo[slot] = byte;
        self.rx_len += 1;
        true
    }

    fn start_tx_frame(&mut self, control: u16, byte: u8, at: MasterCycle) {
        let masked = byte & uart_data_mask(control);
        let bits = uart_bits(control);
        let has_parity = control & UART_PARITY_EN != 0;
        let odd = control & UART_PARITY_ODD != 0;
        let parity = has_parity.then_some(compute_parity(masked, odd));
        let (cycles, rem) =
            uart_frame_cycles(bits, has_parity, control.to_le_bytes()[0], self.tx_rem);
        self.tx_byte = masked;
        self.tx_bits = bits;
        self.tx_parity = parity;
        self.tx_rem = rem;
        self.tx_deadline = Some(at.0.saturating_add(cycles));
        self.set(UART_FLAG_TX_ACTIVE, true);
    }

    fn try_start_tx(&mut self, control: u16, at: MasterCycle, sc_low: bool) {
        if control & UART_TX_EN == 0 || self.has(UART_FLAG_TX_ACTIVE) {
            return;
        }
        let cts_ok = control & UART_CTS == 0 || sc_low;
        if !cts_ok {
            return;
        }
        if self.has(UART_FLAG_TX_PENDING) {
            self.set(UART_FLAG_TX_PENDING, false);
            self.start_tx_frame(control, self.tx_byte, at);
            return;
        }
        if control & UART_FIFO_EN != 0 {
            if let Some(byte) = self.pop_tx_fifo() {
                self.start_tx_frame(control, byte, at);
                if self.tx_len == 0 && control & IRQ != 0 {
                    self.set(UART_FLAG_IRQ_PENDING, true);
                }
            }
        }
    }

    fn enqueue_tx(&mut self, control: u16, raw: u8, at: MasterCycle, sc_low: bool) {
        if control & UART_TX_EN == 0 {
            return;
        }
        let byte = raw & uart_data_mask(control);
        let cts_ok = control & UART_CTS == 0 || sc_low;
        if control & UART_FIFO_EN != 0 {
            if !self.push_tx_fifo(byte) {
                return;
            }
            if !self.has(UART_FLAG_TX_ACTIVE) && cts_ok {
                if let Some(next) = self.pop_tx_fifo() {
                    self.start_tx_frame(control, next, at);
                    // Nintendo AGB manual: moving the first byte immediately
                    // from TX FIFO to the shifter already triggers empty IRQ.
                    if self.tx_len == 0 && control & IRQ != 0 {
                        self.set(UART_FLAG_IRQ_PENDING, true);
                    }
                }
            }
        } else if !self.has(UART_FLAG_TX_ACTIVE) && !self.has(UART_FLAG_TX_PENDING) {
            if cts_ok {
                self.start_tx_frame(control, byte, at);
            } else {
                self.tx_byte = byte;
                self.set(UART_FLAG_TX_PENDING, true);
            }
        }
    }

    fn begin_rx(&mut self, control: u16, at: MasterCycle, frame: UartFrame) -> bool {
        if control & UART_RX_EN == 0 || self.has(UART_FLAG_RX_ACTIVE) {
            return false;
        }
        let bits = uart_bits(control);
        let has_parity = control & UART_PARITY_EN != 0;
        let (cycles, rem) =
            uart_frame_cycles(bits, has_parity, control.to_le_bytes()[0], self.rx_rem);
        self.rx_byte = frame.data;
        self.rx_bits = frame.bits;
        self.rx_parity = frame.parity;
        self.rx_stop_bit = frame.stop_bit;
        self.rx_rem = rem;
        self.rx_deadline = Some(at.0.saturating_add(cycles));
        self.set(UART_FLAG_RX_ACTIVE, true);
        true
    }

    fn finish_rx(&mut self, control: u16, frame: UartFrame) {
        if control & UART_RX_EN == 0 {
            return;
        }
        let expected_bits = uart_bits(control);
        let data = frame.data & uart_data_mask(control);
        let framing_err = frame.bits != expected_bits || frame.stop_bit != UART_STOP_BIT;
        let parity_err = if control & UART_PARITY_EN != 0 {
            let odd = control & UART_PARITY_ODD != 0;
            frame.parity != Some(compute_parity(data, odd))
        } else {
            false
        };
        let overrun_err = self.rx_full(control);
        if framing_err || parity_err || overrun_err {
            self.set(UART_FLAG_ERROR, true);
            if control & IRQ != 0 {
                self.set(UART_FLAG_IRQ_PENDING, true);
            }
            return;
        }
        if control & UART_FIFO_EN != 0 {
            if self.push_rx_fifo(data)
                && usize::from(self.rx_len) == UART_FIFO_CAP
                && control & IRQ != 0
            {
                self.set(UART_FLAG_IRQ_PENDING, true);
            }
        } else {
            self.rx_data = data;
            self.set(UART_FLAG_RX_HAS_DATA, true);
            if control & IRQ != 0 {
                self.set(UART_FLAG_IRQ_PENDING, true);
            }
        }
    }

    fn on_deadline(&mut self, control: u16, at: MasterCycle, sc_low: bool) {
        if self.tx_deadline == Some(at.0) {
            self.last_tx_data = self.tx_byte;
            self.last_tx_bits = self.tx_bits;
            self.last_tx_parity = self.tx_parity;
            self.set(UART_FLAG_TX_DONE, true);
            self.set(UART_FLAG_TX_ACTIVE, false);
            self.tx_deadline = None;
            if control & UART_FIFO_EN != 0 {
                self.try_start_tx(control, at, sc_low);
            } else if control & IRQ != 0 {
                self.set(UART_FLAG_IRQ_PENDING, true);
            }
        }
        if self.rx_deadline == Some(at.0) {
            let frame = UartFrame {
                data: self.rx_byte,
                bits: self.rx_bits,
                parity: self.rx_parity,
                stop_bit: self.rx_stop_bit,
            };
            self.set(UART_FLAG_RX_ACTIVE, false);
            self.rx_deadline = None;
            self.finish_rx(control, frame);
        }
    }

    fn valid(&self, control: u16, mode: Mode, tick: u64) -> bool {
        let baud = BAUD[usize::from(control & 3)];
        let fifo_en = control & UART_FIFO_EN != 0;
        let tx_active = self.has(UART_FLAG_TX_ACTIVE);
        let rx_active = self.has(UART_FLAG_RX_ACTIVE);
        let tx_pending = self.has(UART_FLAG_TX_PENDING);
        let tx_done = self.has(UART_FLAG_TX_DONE);
        let in_uart = mode == Mode::Uart;

        self.flags & !UART_FLAG_MASK == 0
            && usize::from(self.tx_head) < UART_FIFO_CAP
            && usize::from(self.rx_head) < UART_FIFO_CAP
            && usize::from(self.tx_len) <= UART_FIFO_CAP
            && usize::from(self.rx_len) <= UART_FIFO_CAP
            && (fifo_en || (self.tx_len == 0 && self.rx_len == 0))
            && self.tx_deadline.is_some() == tx_active
            && self.rx_deadline.is_some() == rx_active
            && self.tx_deadline.is_none_or(|due| in_uart && due >= tick)
            && self.rx_deadline.is_none_or(|due| in_uart && due >= tick)
            && (!tx_pending || (in_uart && !tx_active && !fifo_en))
            && (!tx_active || matches!(self.tx_bits, 7 | 8))
            && (!rx_active || matches!(self.rx_bits, 7 | 8))
            && (!tx_done || matches!(self.last_tx_bits, 7 | 8))
            && u64::from(self.tx_rem) < baud
            && u64::from(self.rx_rem) < baud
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
    #[id(16)]
    uart: Uart,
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
        uart: Uart::COLD,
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
            _ => Mode::Uart,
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
        if self.mode() != Mode::Uart {
            self.uart.cancel_transfers();
        }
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
        if self.next == Some(at.0) {
            self.clock_low = !self.clock_low;
            self.next = Some(at.0 + u64::from(self.half_period));
            return true;
        }
        if self.uart.has_deadline_at(at.0) && self.mode() == Mode::Uart {
            let sc_low = self.pins_low & 1 != 0;
            self.uart.on_deadline(self.control, at, sc_low);
        }
        false
    }

    /// The next edge of the internal shift clock or UART frame deadline.
    pub fn next_clock(&self) -> u64 {
        self.next.unwrap_or(u64::MAX).min(self.uart.next_deadline())
    }

    /// Whether the receiver asserts its active-low SD ready line in UART mode.
    pub const fn uart_rx_ready(&self) -> bool {
        matches!(self.mode(), Mode::Uart)
            && self.control & UART_RX_EN != 0
            && !self.uart.rx_full(self.control)
    }

    /// Take the most recently completed transmitted UART frame, if any.
    pub fn uart_take_tx(&mut self) -> Option<UartFrame> {
        self.uart.take_tx()
    }

    /// Begin receiving `frame` on the UART RX shifter, scheduling completion
    /// on the GBA's master clock using the exact rational baud divider.
    ///
    /// Returns `false` if not in UART mode, RX is disabled, or RX is busy.
    pub fn uart_begin_rx(&mut self, at: MasterCycle, frame: UartFrame) -> bool {
        if self.mode() != Mode::Uart {
            return false;
        }
        self.uart.begin_rx(self.control, at, frame)
    }

    /// Deliver an already-timed UART frame directly to the RX completion stage.
    pub fn uart_deliver_rx(&mut self, frame: UartFrame) -> SioSignals {
        if self.mode() != Mode::Uart {
            return SioSignals::default();
        }
        self.uart.finish_rx(self.control, frame);
        SioSignals {
            serial_irq: self.uart.take_irq(),
            gpio_si_wake: false,
        }
    }

    /// Advance UART deadlines and exchange frames with a far-end [`UartEndpoint`].
    pub fn uart_pump(&mut self, at: MasterCycle, endpoint: &mut impl UartEndpoint) -> SioSignals {
        if self.mode() != Mode::Uart {
            return SioSignals::default();
        }
        let mut sc_low = self.pins_low & 1 != 0 || endpoint.cts_low();
        self.uart.on_deadline(self.control, at, sc_low);
        if let Some(frame) = self.uart.take_tx() {
            endpoint.on_tx(at, frame);
            sc_low = self.pins_low & 1 != 0 || endpoint.cts_low();
        }
        self.uart.try_start_tx(self.control, at, sc_low);
        if self.control & UART_RX_EN != 0 && !self.uart.has(UART_FLAG_RX_ACTIVE) {
            if let Some(frame) = endpoint.poll_rx(at) {
                self.uart.begin_rx(self.control, at, frame);
            }
        }
        SioSignals {
            serial_irq: self.uart.take_irq(),
            gpio_si_wake: false,
        }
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
            // UART drives SO (idle high) and active-low SD (RX ready).
            Mode::Uart => (8 | 2, 8 | (u8::from(!self.uart_rx_ready()) << 1)),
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

    fn detached_low(&self) -> u8 {
        let drive = self.drive();
        self.external_low | (drive.mask.bits() & !drive.levels.bits())
    }

    /// Resolving without a shift would leave both pins and requests alone.
    /// UART can start a queued transmit or deliver an IRQ even on stable pins.
    #[must_use]
    pub fn detached_settled(&self) -> bool {
        self.mode() != Mode::Uart && self.pins_low == self.detached_low()
    }

    pub fn resolve_detached(&mut self, at: MasterCycle, shift: bool) -> SioSignals {
        if shift {
            self.present(self.detached_low() & 1 != 0);
        }
        self.receive(at, SioPins::from_bits(!self.detached_low()), shift)
    }

    pub fn present(&mut self, clock_low: bool) {
        if clock_low && self.pins_low & 1 == 0 && self.remaining != 0 {
            self.output_bit = self.shift & (1 << (self.mode().width() - 1)) != 0;
        }
    }

    pub fn receive(&mut self, at: MasterCycle, pins: SioPins, shift: bool) -> SioSignals {
        let low = pins.bits() ^ 15;
        let falling_si = low & !self.pins_low & 4 != 0;
        let rising_sc = self.pins_low & 1 != 0 && pins.sc;
        self.pins_low = low;
        if self.mode() == Mode::Uart {
            if !pins.sc && self.uart.has_tx_waiting(self.control) {
                self.uart.try_start_tx(self.control, at, true);
            }
            return SioSignals {
                serial_irq: self.uart.take_irq(),
                gpio_si_wake: false,
            };
        }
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
                    UART_MODE => {
                        let status = (u16::from(self.uart.tx_full(self.control)) * UART_TX_FULL)
                            | (u16::from(self.uart.rx_empty(self.control)) * UART_RX_EMPTY)
                            | (u16::from(self.uart.error()) * UART_ERROR);
                        self.control | status
                    }
                    _ => {
                        let busy = self.remaining != 0 || self.multi_start;
                        self.control & !4 | si | (u16::from(busy) * START)
                    }
                }
            }
            0x12a if self.control & UART_MODE == UART_MODE => {
                u16::from(self.uart.peek_rx(self.control))
            }
            0x12a => self.send,
            0x134 => self.rcnt & !15 | u16::from(self.pins_low ^ 15),
            // JOY Bus registers read as idle until #648.
            0x136 | 0x140 | 0x142 | 0x150..=0x15a => 0,
            _ => return None,
        };
        Some(word.to_le_bytes()[usize::from(offset & 1)])
    }

    fn read_bus(&mut self, lane: u16) -> Option<u8> {
        let byte = self.read(lane)?;
        if self.control & UART_MODE == UART_MODE {
            match lane {
                0x128 => self.uart.clear_error(),
                0x12a => self.uart.pop_rx(self.control),
                _ => {}
            }
        }
        Some(byte)
    }

    pub fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply {
        match op {
            Mmio::Read { offset, size } => {
                read_mmio_lanes(offset, size, |lane| self.read_bus(lane))
            }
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
                let old_control = self.control;
                let busy = self.remaining != 0 || self.multi_busy() || self.multi_start;
                let raw_next = merge(self.control);
                let next = if raw_next & UART_MODE == UART_MODE {
                    raw_next
                } else {
                    merge(self.control | (u16::from(busy) * START))
                };
                self.control = next & Self::control_mask(next);
                if self.mode() != mode || (mode.width() != 0 && self.internal() != internal) {
                    self.cancel();
                }
                if self.control & UART_MODE == UART_MODE {
                    if self.control & 3 != old_control & 3 {
                        self.uart.tx_rem = 0;
                        self.uart.rx_rem = 0;
                    }
                    if self.control & UART_FIFO_EN == 0 {
                        self.uart.clear_fifos();
                    } else if old_control & UART_FIFO_EN == 0 && self.uart.has(UART_FLAG_TX_PENDING)
                    {
                        self.uart.set(UART_FLAG_TX_PENDING, false);
                        let _ = self.uart.push_tx_fifo(self.uart.tx_byte);
                    }
                    if self.mode() == Mode::Uart {
                        let sc_low = self.pins_low & 1 != 0;
                        self.uart.try_start_tx(self.control, at, sc_low);
                    }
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
            0x12a if self.control & UART_MODE == UART_MODE => {
                if offset == 0x12a && self.mode() == Mode::Uart {
                    let sc_low = self.pins_low & 1 != 0;
                    self.uart
                        .enqueue_tx(self.control, value.to_le_bytes()[0], at, sc_low);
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
            && self.uart.valid(self.control, self.mode(), tick)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MasterCycle, Mmio, MmioReply, Mode, Sio, SioPins, Size, UART_CTS, UART_DATA_8BIT,
        UART_ERROR, UART_FIFO_EN, UART_MODE, UART_PARITY_EN, UART_PARITY_ODD, UART_RX_EMPTY,
        UART_RX_EN, UART_TX_EN, UART_TX_FULL, UartEndpoint, UartFrame, uart_frame_cycles,
    };
    use crate::link_cable::BAUD;

    fn write_at(sio: &mut Sio, at: u64, offset: u16, size: Size, value: u32) {
        let op = Mmio::Write {
            offset,
            size,
            value,
        };
        assert_eq!(sio.mmio(MasterCycle(at), op), MmioReply::default());
        assert!(sio.valid(at + 1));
    }

    fn write(sio: &mut Sio, offset: u16, value: u32) {
        let size = Size::Word;
        let op = Mmio::Write {
            offset,
            size,
            value,
        };
        assert_eq!(sio.mmio(MasterCycle(0), op), MmioReply::default());
        sio.resolve_detached(MasterCycle(0), false);
        assert!(sio.valid(1));
    }

    fn read_bus_half(sio: &mut Sio, at: u64, offset: u16) -> u16 {
        let reply = sio.mmio(
            MasterCycle(at),
            Mmio::Read {
                offset,
                size: Size::Word,
            },
        );
        assert_eq!(reply.decoded_lanes, 0b11);
        reply.value.to_le_bytes()[0..2]
            .try_into()
            .map(u16::from_le_bytes)
            .unwrap()
    }

    fn read_bus_byte(sio: &mut Sio, at: u64, offset: u16) -> u8 {
        let reply = sio.mmio(
            MasterCycle(at),
            Mmio::Read {
                offset,
                size: Size::Byte,
            },
        );
        assert_eq!(reply.decoded_lanes, 1);
        reply.value.to_le_bytes()[0]
    }

    fn read_peek_half(sio: &Sio, offset: u16) -> u16 {
        u16::from_le_bytes([sio.read(offset).unwrap(), sio.read(offset + 1).unwrap()])
    }

    fn step_to(sio: &mut Sio, at: u64) -> bool {
        let _ = sio.clock_edge(MasterCycle(at));
        let sig = sio.resolve_detached(MasterCycle(at), false);
        assert!(sio.valid(at));
        sig.serial_irq
    }

    #[test]
    fn detached_settling_requires_stable_pins_and_no_uart() {
        let mut sio = Sio::COLD;
        write(&mut sio, 0x134, 0x8100);
        assert!(sio.detached_settled());
        sio.external(SioPins::from_bits(0b1011));
        assert!(!sio.detached_settled());
        let edge = sio.resolve_detached(MasterCycle(1), false);
        assert!(edge.serial_irq && edge.gpio_si_wake);
        assert!(sio.detached_settled());
        assert!(!sio.resolve_detached(MasterCycle(2), false).serial_irq);

        let mut uart = Sio::COLD;
        write(&mut uart, 0x128, u32::from(UART_MODE));
        assert!(!uart.detached_settled());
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

    #[test]
    fn uart_frame_timing_preserves_exact_rational_phase() {
        for (baud_idx, baud) in BAUD.iter().enumerate() {
            for (bits, has_parity) in [(7u8, false), (7, true), (8, false), (8, true)] {
                let frame_bits = u64::from(2 + bits + u8::from(has_parity));
                let mut total_cycles = 0u64;
                let mut rem = 0u32;
                let frames = 100u64;
                for _ in 0..frames {
                    let (cycles, next_rem) =
                        uart_frame_cycles(bits, has_parity, baud_idx.to_le_bytes()[0], rem);
                    total_cycles += cycles;
                    rem = next_rem;
                }
                let exact = frames * frame_bits * super::MASTER_CLOCK;
                assert_eq!(total_cycles * baud + u64::from(rem), exact);
                assert!(u64::from(rem) < *baud);
            }
        }
    }

    #[test]
    fn uart_single_stage_tx_rx_and_irqs() {
        let mut sio = Sio::COLD;
        // UART, 8N1, TX+RX enable, IRQ enable, 115200 bps, FIFO disabled.
        let cnt = UART_MODE | UART_DATA_8BIT | UART_TX_EN | UART_RX_EN | super::IRQ | 3;
        write_at(&mut sio, 0, 0x128, Size::Word, u32::from(cnt));
        assert_eq!(sio.mode(), Mode::Uart);
        assert!(sio.uart_rx_ready());
        assert_eq!(
            read_peek_half(&sio, 0x128) & (UART_TX_FULL | UART_RX_EMPTY),
            UART_RX_EMPTY
        );

        // SD is driven low when RX is ready.
        assert!(!sio.drive().levels.sd);

        // Queue one byte; single stage immediately reports TX full.
        write_at(&mut sio, 10, 0x12a, Size::Word, 0x125a);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_TX_FULL, UART_TX_FULL);
        let due = sio.next_clock();
        let (expected_cycles, _) = uart_frame_cycles(8, false, 3, 0);
        assert_eq!(due, 10 + expected_cycles);

        // Writing while full is ignored (does not overwrite 0x5a).
        write_at(&mut sio, 15, 0x12a, Size::Word, 0xa5);
        assert!(!sio.resolve_detached(MasterCycle(15), false).serial_irq);

        // At completion, TX clears full, fires IRQ, and yields masked byte 0x5a.
        assert!(step_to(&mut sio, due));
        assert_eq!(read_peek_half(&sio, 0x128) & UART_TX_FULL, 0);
        assert_eq!(
            sio.uart_take_tx(),
            Some(UartFrame {
                data: 0x5a,
                bits: 8,
                parity: None,
                stop_bit: false,
            })
        );
        assert_eq!(sio.uart_take_tx(), None);

        // RX completion sets not-empty, pulls SD high (not ready), and fires IRQ.
        let rx_sig = sio.uart_deliver_rx(UartFrame {
            data: 0x3c,
            bits: 8,
            parity: None,
            stop_bit: false,
        });
        assert!(rx_sig.serial_irq);
        assert!(!sio.uart_rx_ready());
        assert!(sio.drive().levels.sd);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_RX_EMPTY, 0);

        // Pure peek does not dequeue; upper byte is always 0.
        assert_eq!(read_peek_half(&sio, 0x12a), 0x003c);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_RX_EMPTY, 0);

        // Bus read of 0x12b does not dequeue.
        assert_eq!(read_bus_byte(&mut sio, due + 1, 0x12b), 0);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_RX_EMPTY, 0);

        // Bus read of 0x12a returns 0x3c and clears RX data (sets empty + SD low).
        assert_eq!(read_bus_half(&mut sio, due + 2, 0x12a), 0x003c);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_RX_EMPTY, UART_RX_EMPTY);
        assert!(sio.uart_rx_ready());
        assert_eq!(read_bus_half(&mut sio, due + 3, 0x12a), 0);

        // With IRQ enable cleared, TX completion does not raise serial_irq.
        write_at(
            &mut sio,
            due + 4,
            0x128,
            Size::Word,
            u32::from(cnt & !super::IRQ),
        );
        write_at(&mut sio, due + 5, 0x12a, Size::Word, 0x77);
        let due2 = sio.next_clock();
        assert!(!step_to(&mut sio, due2));
        assert!(sio.uart_take_tx().is_some());
    }

    #[test]
    fn uart_fifo_tx_empty_rx_full_and_disable_clear() {
        let mut sio = Sio::COLD;
        // UART, 8N1, FIFO + TX + RX + IRQ enable, 115200 bps.
        let cnt =
            UART_MODE | UART_DATA_8BIT | UART_FIFO_EN | UART_TX_EN | UART_RX_EN | super::IRQ | 3;
        write_at(&mut sio, 0, 0x128, Size::Word, u32::from(cnt));

        // First byte moves immediately from TX FIFO to shifter -> empty IRQ!
        write_at(&mut sio, 0, 0x12a, Size::Word, 0x10);
        assert!(sio.resolve_detached(MasterCycle(0), false).serial_irq);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_TX_FULL, 0);

        // Fill all 4 TX FIFO slots; 5th write is dropped.
        for b in [0x11u32, 0x12, 0x13, 0x14] {
            write_at(&mut sio, 1, 0x12a, Size::Word, b);
            assert!(!sio.resolve_detached(MasterCycle(1), false).serial_irq);
        }
        assert_eq!(read_peek_half(&sio, 0x128) & UART_TX_FULL, UART_TX_FULL);
        write_at(&mut sio, 1, 0x12a, Size::Word, 0x99);

        // Drain 0x10 -> 0x11 popped (len 3, no IRQ).
        let t1 = sio.next_clock();
        assert!(!step_to(&mut sio, t1));
        assert_eq!(sio.uart_take_tx().unwrap().data, 0x10);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_TX_FULL, 0);

        // Drain 0x11 -> 0x12 popped (len 2, no IRQ).
        let t2 = sio.next_clock();
        assert!(!step_to(&mut sio, t2));
        assert_eq!(sio.uart_take_tx().unwrap().data, 0x11);

        // Drain 0x12 -> 0x13 popped (len 1, no IRQ).
        let t3 = sio.next_clock();
        assert!(!step_to(&mut sio, t3));
        assert_eq!(sio.uart_take_tx().unwrap().data, 0x12);

        // Drain 0x13 -> 0x14 popped (len 0, empty IRQ!).
        let t4 = sio.next_clock();
        assert!(step_to(&mut sio, t4));
        assert_eq!(sio.uart_take_tx().unwrap().data, 0x13);

        // Drain 0x14 -> shifter goes idle (no duplicate empty IRQ).
        let t5 = sio.next_clock();
        assert!(!step_to(&mut sio, t5));
        assert_eq!(sio.uart_take_tx().unwrap().data, 0x14);
        assert_eq!(sio.next_clock(), u64::MAX);

        // RX FIFO: bytes 1..=3 do not raise IRQ; byte 4 (full) raises IRQ.
        for b in [0xa1u8, 0xa2, 0xa3] {
            let sig = sio.uart_deliver_rx(UartFrame {
                data: b,
                bits: 8,
                parity: None,
                stop_bit: false,
            });
            assert!(!sig.serial_irq);
            assert!(sio.uart_rx_ready());
        }
        let full_sig = sio.uart_deliver_rx(UartFrame {
            data: 0xa4,
            bits: 8,
            parity: None,
            stop_bit: false,
        });
        assert!(full_sig.serial_irq);
        assert!(!sio.uart_rx_ready());

        // 5th RX byte triggers overrun error, discarded, fires IRQ.
        let overrun = sio.uart_deliver_rx(UartFrame {
            data: 0xff,
            bits: 8,
            parity: None,
            stop_bit: false,
        });
        assert!(overrun.serial_irq);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_ERROR, UART_ERROR);

        // Byte read of 0x129 must NOT clear error; byte read of 0x128 MUST clear it.
        let _ = read_bus_byte(&mut sio, t5 + 1, 0x129);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_ERROR, UART_ERROR);
        assert_eq!(
            read_bus_byte(&mut sio, t5 + 2, 0x128) & UART_ERROR.to_le_bytes()[0],
            UART_ERROR.to_le_bytes()[0]
        );
        assert_eq!(read_peek_half(&sio, 0x128) & UART_ERROR, 0);

        // Dequeue first two bytes in order, verify remaining two are still intact.
        assert_eq!(read_bus_half(&mut sio, t5 + 3, 0x12a), 0x00a1);
        assert!(sio.uart_rx_ready());
        assert_eq!(read_bus_half(&mut sio, t5 + 4, 0x12a), 0x00a2);

        // Disabling FIFO clears queued RX and TX bytes.
        write_at(&mut sio, t5 + 5, 0x12a, Size::Word, 0x55);
        write_at(&mut sio, t5 + 6, 0x12a, Size::Word, 0x56);
        write_at(
            &mut sio,
            t5 + 7,
            0x128,
            Size::Word,
            u32::from(cnt & !UART_FIFO_EN),
        );
        assert_eq!(read_peek_half(&sio, 0x128) & UART_RX_EMPTY, UART_RX_EMPTY);
        assert!(sio.valid(t5 + 7));
    }

    #[test]
    fn uart_parity_framing_width_and_overrun_errors() {
        let mut sio = Sio::COLD;
        // 7-bit, odd parity, IRQ enable, RX+TX enable, single stage.
        let cnt =
            UART_MODE | UART_PARITY_EN | UART_PARITY_ODD | UART_TX_EN | UART_RX_EN | super::IRQ;
        write_at(&mut sio, 0, 0x128, Size::Word, u32::from(cnt));

        // TX masks 0x85 -> 0x05 (two 1-bits -> odd parity bit = 1).
        write_at(&mut sio, 0, 0x12a, Size::Word, 0x85);
        let due = sio.next_clock();
        assert!(step_to(&mut sio, due));
        assert_eq!(
            sio.uart_take_tx(),
            Some(UartFrame {
                data: 0x05,
                bits: 7,
                parity: Some(true),
                stop_bit: false,
            })
        );

        // Bad stop bit (stop_bit = true) -> framing error, discarded.
        assert!(
            sio.uart_deliver_rx(UartFrame {
                data: 0x05,
                bits: 7,
                parity: Some(true),
                stop_bit: true,
            })
            .serial_irq
        );
        assert_eq!(
            read_bus_half(&mut sio, due + 1, 0x128) & (UART_ERROR | UART_RX_EMPTY),
            UART_ERROR | UART_RX_EMPTY
        );
        assert_eq!(read_peek_half(&sio, 0x128) & UART_ERROR, 0);

        // Parity mismatch -> parity error, discarded.
        assert!(
            sio.uart_deliver_rx(UartFrame {
                data: 0x05,
                bits: 7,
                parity: Some(false),
                stop_bit: false,
            })
            .serial_irq
        );
        assert_eq!(
            read_bus_half(&mut sio, due + 2, 0x128) & (UART_ERROR | UART_RX_EMPTY),
            UART_ERROR | UART_RX_EMPTY
        );

        // Width mismatch (8 bits sent into 7-bit receiver) -> framing error.
        assert!(
            sio.uart_deliver_rx(UartFrame {
                data: 0x05,
                bits: 8,
                parity: Some(true),
                stop_bit: false,
            })
            .serial_irq
        );
        assert_eq!(
            read_bus_half(&mut sio, due + 3, 0x128) & (UART_ERROR | UART_RX_EMPTY),
            UART_ERROR | UART_RX_EMPTY
        );

        // Valid 7-bit odd-parity frame succeeds.
        assert!(
            sio.uart_deliver_rx(UartFrame {
                data: 0x05,
                bits: 7,
                parity: Some(true),
                stop_bit: false,
            })
            .serial_irq
        );
        assert_eq!(
            read_peek_half(&sio, 0x128) & (UART_ERROR | UART_RX_EMPTY),
            0
        );
        // Single-stage overrun leaves 0x05 intact and raises error.
        assert!(
            sio.uart_deliver_rx(UartFrame {
                data: 0x07,
                bits: 7,
                parity: Some(true),
                stop_bit: false,
            })
            .serial_irq
        );
        assert_eq!(
            read_bus_half(&mut sio, due + 4, 0x128) & UART_ERROR,
            UART_ERROR
        );
        // Dequeue RX byte and verify SD ready line returns low in RCNT.
        assert_eq!(read_bus_half(&mut sio, due + 5, 0x12a), 0x0005);
        assert!(sio.uart_rx_ready());
        assert!(!sio.resolve_detached(MasterCycle(due + 5), false).serial_irq);
        assert_eq!(read_peek_half(&sio, 0x134) & 0x02, 0);
    }

    #[test]
    fn uart_cts_gating_and_endpoint_trait() {
        struct MockPeer {
            cts: bool,
            tx_log: [Option<UartFrame>; 4],
            tx_count: usize,
            rx_next: Option<UartFrame>,
        }

        impl UartEndpoint for MockPeer {
            fn on_tx(&mut self, _at: MasterCycle, frame: UartFrame) {
                self.tx_log[self.tx_count] = Some(frame);
                self.tx_count += 1;
            }

            fn cts_low(&self) -> bool {
                self.cts
            }

            fn poll_rx(&mut self, _at: MasterCycle) -> Option<UartFrame> {
                self.rx_next.take()
            }
        }

        let mut sio = Sio::COLD;
        // CTS enabled, 8N1, FIFO + TX + RX + IRQ, 115200 bps.
        let cnt = UART_MODE
            | UART_CTS
            | UART_DATA_8BIT
            | UART_FIFO_EN
            | UART_TX_EN
            | UART_RX_EN
            | super::IRQ
            | 3;
        write_at(&mut sio, 0, 0x128, Size::Word, u32::from(cnt));
        // SC pulled high (not clear to send).
        sio.external(SioPins::from_bits(0x0f));
        assert!(!sio.resolve_detached(MasterCycle(0), false).serial_irq);

        // Queue bytes while SC is high; no frame starts and no empty IRQ fires.
        write_at(&mut sio, 5, 0x12a, Size::Word, 0x21);
        write_at(&mut sio, 6, 0x12a, Size::Word, 0x22);
        assert!(!sio.resolve_detached(MasterCycle(6), false).serial_irq);
        assert_eq!(sio.next_clock(), u64::MAX);

        // Lower SC -> first frame starts immediately.
        sio.external(SioPins::from_bits(0x0e));
        assert!(!sio.resolve_detached(MasterCycle(10), false).serial_irq);
        let due1 = sio.next_clock();
        assert!(due1 > 10 && due1 < u64::MAX);

        // Raise SC before first frame finishes -> second frame pauses after first completes.
        sio.external(SioPins::from_bits(0x0f));
        let mut peer = MockPeer {
            cts: false,
            tx_log: [None; 4],
            tx_count: 0,
            rx_next: Some(UartFrame {
                data: 0x99,
                bits: 8,
                parity: None,
                stop_bit: false,
            }),
        };
        let _ = sio.resolve_detached(MasterCycle(due1 - 1), false);
        let sig = sio.uart_pump(MasterCycle(due1), &mut peer);
        assert!(!sig.serial_irq);
        assert_eq!(peer.tx_count, 1);
        assert_eq!(peer.tx_log[0].unwrap().data, 0x21);
        // RX started at due1, TX paused waiting for CTS.
        let rx_due = sio.next_clock();
        assert!(rx_due > due1);

        // Wait for RX completion at rx_due and allow CTS through peer trait to drain 0x22.
        peer.cts = true;
        let _ = sio.uart_pump(MasterCycle(rx_due), &mut peer);
        assert!(sio.valid(rx_due));
        assert_eq!(read_bus_half(&mut sio, rx_due + 1, 0x12a), 0x0099);
        let due2 = sio.next_clock();
        assert!(due2 > rx_due);
        let _ = sio.uart_pump(MasterCycle(due2), &mut peer);
        assert!(sio.valid(due2));
        assert_eq!(peer.tx_count, 2);
        assert_eq!(peer.tx_log[1].unwrap().data, 0x22);
    }

    #[test]
    fn uart_mode_switch_and_gpio_override_cancel_transfers() {
        let mut sio = Sio::COLD;
        let cnt = UART_MODE | UART_DATA_8BIT | UART_FIFO_EN | UART_TX_EN | UART_RX_EN | 3;
        write_at(&mut sio, 0, 0x128, Size::Word, u32::from(cnt));
        write_at(&mut sio, 1, 0x12a, Size::Word, 0xaa);
        write_at(&mut sio, 2, 0x12a, Size::Word, 0xbb);
        assert!(sio.next_clock() < u64::MAX);

        // RCNT override to GPIO keeps UART SIOCNT view while cancelling active transfers.
        write_at(&mut sio, 3, 0x134, Size::Word, 0x8000);
        assert_eq!(sio.mode(), Mode::Gpio);
        assert_eq!(sio.next_clock(), u64::MAX);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_MODE, UART_MODE);
        assert_eq!(
            read_peek_half(&sio, 0x128) & (UART_TX_FULL | UART_RX_EMPTY),
            UART_RX_EMPTY
        );
        assert!(sio.valid(3));
    }

    #[test]
    fn uart_mode_switch_from_busy_normal_or_multi_does_not_force_8bit() {
        // Case 1: busy Normal8 (`remaining != 0`, `control` bit 7 is 0).
        let mut sio = Sio::COLD;
        write_at(&mut sio, 0, 0x128, Size::Word, 0x0081);
        assert_eq!(sio.mode(), Mode::Normal8);
        assert_ne!(sio.remaining, 0);
        assert_eq!(sio.control & UART_DATA_8BIT, 0);
        write_at(&mut sio, 1, 0x129, Size::Byte, 0x30);
        assert_eq!(sio.mode(), Mode::Uart);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_DATA_8BIT, 0);
        assert!(sio.valid(1));

        // Case 2: pending Multiplayer round (`multi_start == true`, `control` bit 7 is 0).
        let mut sio = Sio::COLD;
        write_at(&mut sio, 0, 0x128, Size::Word, 0x2080);
        assert_eq!(sio.mode(), Mode::Multi);
        assert!(sio.multi_start);
        assert_eq!(sio.control & UART_DATA_8BIT, 0);
        write_at(&mut sio, 1, 0x129, Size::Byte, 0x30);
        assert_eq!(sio.mode(), Mode::Uart);
        assert_eq!(read_peek_half(&sio, 0x128) & UART_DATA_8BIT, 0);
        assert!(sio.valid(1));
    }
}
