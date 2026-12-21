// SPDX-License-Identifier: MPL-2.0
//! Barcode Boy — Sofel scanner, Namcot release T4907892052024 (set 1).
//!
//! ## Used in
//!
//! The Japanese Barcode Boy mounts on the DMG-01 and uses its link port.
//! Battle Space and Monster Maker: Barcode Saga require it. Kattobi Road,
//! Family Jockey 2 and Famista 3 use it for optional content. The scanner
//! takes two AA batteries and has a power switch. A swipe triggers the scan
//! without a separate scan button. The supplied cable carries link pin 1.
//! Baxter reports a working connection via the MGB-004 adapter and a failed
//! connection via the MGB-010 universal cable. Model-wide electrical
//! compatibility remains open (single-source, \[1]\[2]\[6]).
//!
//! ## Overview
//!
//! The Game Boy provides the serial clock for discovery. The reader provides
//! it for card delivery. The handheld uses the normal serial shift register
//! and interrupt throughout. No card means no reader-generated edges. A
//! disconnected console-clocked transfer sees the link pull-up, normally
//! yielding `$FF`, while an externally armed transfer stays pending without
//! edges (hw-measured packet observations, \[1], and GB bus rules, \[3]\[8]).
//!
//! ## Register / port map
//!
//! ```text
//! CPU port  Access  Meaning
//! FF01 SB   R/W     Outgoing bit 7 first, incoming bits shift into bit 0
//! FF02 SC   R/W     Bit 7 arms transfer, bit 0 selects clock (1 local, 0 external)
//!                   Bit 1 selects local fast serial only in native CGB mode
//! FF0F IF   R/W     Serial completion requests bit 3 on the eighth shift
//! ```
//!
//! There are no additional addressable reader registers in the known
//! protocol. `$81` and `$80` are SC write values for the DMG phases below.
//! SC readback and mid-transfer SB accesses follow the console serial spec
//! (\[2]\[3]\[8]).
//!
//! ## Behaviour and quirks
//!
//! 1. **Discovery.** Each column below is one simultaneous exchange. Games
//!    examined by Baxter check the last two *reply* bytes. That observation
//!    leaves reader-side validation of the first two *request* bytes open.
//!    The monochrome console clocks nominally 8,192 bit/s (512 base
//!    T-cycles, or 2,048 GB ticks, per bit), with byte starts and gaps set by
//!    the guest. The usual eight-bit clock budget is about 0.977 ms per
//!    byte. Use the existing divider phase and SC handling for the actual
//!    edges (hw-measured reply, \[1]\[2], and GB timing, \[3]\[8]\[10]).
//!
//!    ```text
//!    Transfer              1   2   3   4
//!    Console clocks out   10  07  10  07
//!    Reader returns       FF  FF  10  07
//!    ```
//!
//!    For the initial compatibility profile, accept any outgoing value
//!    in positions 1 and 2, then require `$10` and `$07` in positions 3 and
//!    4 respectively. Present each reply MSB first, with the reply selected
//!    by the current position before that byte shifts. If position 3 or 4
//!    fails validation, return to position 1 once that exchange completes.
//!    GBE+ substitutes `$00` at completion for the failing exchange. Its
//!    substitution is a byte-level shortcut. The reply on those malformed
//!    exchanges is provisional here (single-source GBE+ and inferred
//!    bit-level adaptation, \[4]\[8], U-2019).
//!
//! 2. **Ready, send, then rediscover.** After discovery, additional
//!    console-clocked polling reads `$FF`. A successful swipe during this
//!    phase starts one reader-clocked send. The guest arms external mode
//!    and rearms it for each byte. The reader ignores guest data during the
//!    send in the compatibility profile. The second ETX ends the send and
//!    enters post-send idle. In that state, a console-clocked `$10` or
//!    `$07` counts as exchange 1 of a new discovery. Every other
//!    console-clocked byte receives `$FF` and leaves the reader idle.
//!    Power-on discovery starts at position 1 and accepts any first byte
//!    (single-source, \[2]\[4]).
//!
//! 3. **Record framing.** The payload is the original thirteen ASCII digits
//!    in scan order, including leading zeroes and the final digit. Put one
//!    copy in each STX/ETX frame, with no length byte, separate checksum or
//!    terminator. The two frames total 30 serial bytes. These are decoded
//!    EAN/JAN-13 digits. JAN prefixes are examples of card data, and the
//!    reader has been reported with other prefixes as well (hw-measured
//!    framing, \[1]\[2]).
//!
//!    ```text
//!    Byte offset (decimal)   0   1..13  14  15  16..28  29
//!    Reader byte(s)         02   digits  03  02  digits  03
//!    ```
//!
//!    The GS1 check digit makes the weighted sum a multiple of ten. Starting
//!    just to its left and moving leftward, use weights 3, 1, 3, 1, and so
//!    on. This describes the printed EAN/JAN number. Host UI may validate
//!    it. The recorded decoded-digit event preserves all 13 supplied ASCII
//!    digits verbatim, allowing deterministic negative fixtures, since the
//!    reader's rejection behaviour is unresolved. Reject non-digits and
//!    lengths other than 13 at event admission. Support for EAN/JAN-8, UPC
//!    and their on-wire representation is unconfirmed. Keep an unset or
//!    missed swipe silent. Reported scanning errors and an occasional
//!    `$90 $07` discovery tail supply no basis for a synthetic error packet
//!    (official GS1, \[5], single-source device observations, \[2]\[4]\[7],
//!    U-2019 and U-2020).
//!
//! 4. **Reader clock fallback.** The published capture identifies clock
//!    ownership but gives no waveform or spacing. GBE+ uses the normal
//!    DMG serial period and waits for SC.7 between bytes, then fills SB at
//!    completion. For the bit-level compatibility profile, start a byte
//!    when both a send is pending and external SC is armed. Schedule the
//!    first bit one period later and deliver eight edges 2,048 GB ticks
//!    apart, independent of DIV and CGB CPU speed. After the eighth edge,
//!    start the next byte once external SC is armed again. This gives
//!    16,384 GB ticks from byte launch to its last bit, plus any rearm
//!    delay before the next launch. If the guest disarms or selects internal
//!    clock mid-byte, the reader still advances its eight scheduled edges.
//!    The existing console serial logic decides which edges it accepts.
//!    Preserve ordinary SC/IF behaviour, including partial SB reads, by
//!    delivering the data and edge through the serial boundary
//!    (single-source GBE+ cadence and inferred spacing policy,
//!    \[1]\[4]\[8]\[10], U-2018).
//!
//! 5. **Recorded host input.** One future swipe event carries a target
//!    endpoint and exactly 13 ASCII digits. The session resolves its GB
//!    timestamp once, using the current cut when the host omits it, and
//!    records the resolved timestamp, payload and order in the movie. Use
//!    timestamp order, then acceptance order for ties. Reject wrong domain,
//!    topology, past time, invalid payload or capacity exhaustion atomically.
//!    Consume a valid event when due. It starts a send only if the reader
//!    is ready at that tick, otherwise it has no wire effect. A second
//!    swipe during a send leaves the active digits untouched. Camera
//!    decoding, keyboard mapping and file I/O belong to the host. Replay
//!    supplies the owned bytes and never revisits the live source. Use a
//!    stable movie tag and payload storage whose lifetime includes rewind
//!    and restore. The existing `GbHostEvent.value` is one byte
//!    (`TopEmu` contract, inferred from \[4]\[9]\[10]).
//!
//! 6. **Endpoint and scheduler.** Attach the reader as an explicit serial
//!    endpoint, including a standalone seat and a selected seat if exposed
//!    in `GbPair`. The chosen port has one wired endpoint. Model discovery
//!    as a bit responder to the console's existing internal shifts. For
//!    scans, add the reader's next edge to the exclusive-cut scheduler,
//!    after due host input and at the wire-delivery phase before the CPU
//!    strobe. Use the same external bit seam used by pair link and raise
//!    IF.3 on its reported completion. Preserve the existing peer, printer,
//!    unplugged and IR routes, including their delivery ordering. A reader
//!    deadline must run even when the CPU has no instruction due at that
//!    tick. A cutoff at the deadline leaves the edge pending
//!    (`TopEmu` contract, inferred, \[8]\[10]).
//!
//! 7. **Reset and future state.** A powered attachment begins at discovery
//!    position 1, with idle high input, no swipe and no deadline. For
//!    compatibility, a console reset also aborts the active send and clears
//!    protocol progress while preserving future accepted events in their
//!    original order. Unplugging or explicitly powering off, if exposed,
//!    cancels the send and releases the wires. Physical reset interactions
//!    of the independently powered reader need a capture. Future append-only
//!    state (`GBBC` or an equivalent versioned chunk) must retain the
//!    attached seat/power identity, phase, discovery byte and bit position,
//!    partial request/reply, active digits, frame and bit positions, driven
//!    level, next deadline or wait-for-rearm state, and pending event
//!    payloads and order. The existing serial chunk owns guest SB, SC and
//!    partial shifts. Restore both together so resuming at any bit or byte
//!    boundary gives the same suffix and interrupt ticks. States for
//!    topologies without this device retain their existing layouts and
//!    serial behaviour (`TopEmu` contract, inferred from \[4]\[8]\[9]\[10]).
//!
//! ### Reference differences
//!
//! ```text
//! Source            Discovery / frame              Timing or missing coverage
//! Baxter [1,2]      DMG capture; 4 replies,        Ownership changes after
//!                  2 framed 13-digit copies       discovery; no measured spacing
//! GBE+ [4]          Same author; accepts any      DMG serial cadence; waits for
//!                  first 2 requests; bad         rearm; whole-byte SB delivery
//!                  last request yields 00        and raw 13-byte file input
//! SameBoy [11]      Generic serial callbacks      No Barcode Boy protocol in
//!                                                  the inspected serial path
//! Pan Docs [3]      Generic SB/SC protocol        Console divider and timeout
//!                                                  semantics; no reader clock rate
//! ```
//!
//! ## Known unknowns
//!
//! - U-2018 — Reader bit rate, byte gaps, clock contention and rearm timing.
//! - U-2019 — Malformed discovery, error/idle bytes, power and cable behaviour.
//! - U-2020 — Short symbologies, failed decodes and check-digit enforcement.
//!
//! ## References
//!
//! 1. D. S. Baxter, [Edge of Emulation: Barcode Boy](https://shonumi.github.io/articles/art7.html),
//!    `shonumi.github.io@490595c3b8506d3f155aa6be9d7a5cd7d0fa9a5b:articles/art7.html:64–95`.
//! 2. D. S. Baxter, [Barcode Boy Technical Documentation 0.5](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Barcode_Boy.txt#L12-L116),
//!    `src/docs/technical/Barcode_Boy.txt:12–116,123–234`.
//! 3. gbdev contributors, [Pan Docs: Serial Data Transfer](https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Serial_Data_Transfer_%28Link_Cable%29.md),
//!    `src/Serial_Data_Transfer_(Link_Cable).md:12–111`.
//! 4. D. S. Baxter and contributors, [GBE+](https://github.com/shonumi/gbe-plus/tree/4db249feade51e827d9690b28106b1273f2feebe),
//!    `src/dmg/sio.cpp:241–245,407–412,1717–1866`,
//!    `src/dmg/core.cpp:483–554,1199–1208`, `src/dmg/mmu.cpp:1358–1378`.
//! 5. GS1 Romania, [GTIN check digit calculation](https://gs1.ro/en/check-digit-calculator).
//! 6. Game Boy Museum, [Namcot Barcode Boy 1](https://www.gameboymuseum.com/game-boy-hardware-guide/accessories/t4907892052024/namcot-barcode-boy-1).
//! 7. Pocket Gamer GB, [Battle Space](https://gb.pocketgamer.info/gameguide/battle_space/),
//!    and loociano, [Battle Space reading-error report](https://www.reddit.com/r/Gameboy/comments/nkzgcp/does_anyone_have_a_barcode_boy_im_attempting_to/).
//! 8. `TopEmu` at `160d404e`, `crates/top-core/src/gb/serial.rs:12–74,156–257`.
//! 9. `TopEmu` at `160d404e`, `crates/top-host-api/src/lib.rs:222–227,306–311`,
//!    `crates/top-core/src/gb/board.rs:1910–1937` and
//!    `crates/top-core/src/gb/mod.rs:704–732,1853–1906`.
//! 10. `TopEmu` at `160d404e`, `crates/top-core/src/gb/pair.rs:821–840,1653–1687,1699–1828,1989–2023`
//!     and `crates/top-time/src/lib.rs:829–853`.
//! 11. Lior Halphon and contributors, [SameBoy](https://github.com/LIJI32/SameBoy/blob/ea667ad79aa28409f034b1fd6da7304e1844750d/Core/timing.c#L238-L280),
//!     `Core/timing.c:238–280`.

use top_state::{MemBlock, Pod, Put, StateError, Stateful};
use top_time::{GbTimebase, Time};

use crate::SubmitError;

/// Exact number of ASCII digits carried by one Barcode Boy EAN/JAN-13 swipe.
pub const BARCODE_DIGITS: usize = 13;

/// Total serial bytes emitted per swipe: two `[STX, 13 digits, ETX]` frames.
pub const BARCODE_FRAME_BYTES: usize = 30;

/// Reader-clocked bit period in `DomainId::Gb` ticks (512 base T-cycles,
/// independent of console `DIV` and CGB double-speed mode).
pub const BARCODE_BIT_PERIOD_TICKS: u64 = 512 * GbTimebase::T_CYCLE;

/// Fixed capacity of the deterministic pending-swipe event queue.
pub const BARCODE_EVENT_SLOTS: usize = 16;

const STX: u8 = 0x02;
const ETX: u8 = 0x03;

/// Fixed byte length of a standalone encoded `GBBC` v1 Barcode Boy state record.
pub const BARCODE_STATE_LEN: usize = 6 + BarcodeBoyState::WIRE_LEN;

/// Protocol phase of an attached Barcode Boy scanner.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BarcodePhase {
    /// Four-exchange console-clocked discovery sequence (positions 1..=4).
    Discovery = 0,
    /// Discovered and idle, returning `$FF` to console polling and armed for swipes.
    Ready = 1,
    /// Delivering the 30-byte dual STX/ETX record under reader-owned clock edges.
    Sending = 2,
    /// Post-send idle awaiting a `$10` or `$07` byte to start exchange 1 of rediscovery.
    PostSendIdle = 3,
}

/// One queued Barcode Boy swipe event stamped on `DomainId::Gb`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BarcodeSwipeEvent {
    /// Scheduled delivery tick on `DomainId::Gb`, or `None` when the slot is vacant.
    #[id(1)]
    pub at: Option<u64>,
    /// Monotonic admission sequence number used to break same-tick ties.
    #[id(2)]
    pub order: u64,
    /// Verbatim 13 ASCII decimal digits (`b'0'..=b'9'`).
    #[id(3)]
    pub digits: [u8; BARCODE_DIGITS],
}

impl BarcodeSwipeEvent {
    /// Empty queue slot marker.
    pub const VACANT: Self = Self {
        at: None,
        order: 0,
        digits: [0; BARCODE_DIGITS],
    };
}

/// Deterministic `Pod` state of the Barcode Boy serial peripheral (`GBBC` v1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BarcodeBoyState {
    /// Whether the scanner is attached and powered on.
    #[id(1)]
    pub attached: bool,
    /// Target console seat index (`0` for standalone).
    #[id(2)]
    pub seat: u8,
    /// Current protocol phase.
    #[id(3)]
    pub phase: BarcodePhase,
    /// Discovery exchange index (`0..=3`, corresponding to positions 1..=4).
    #[id(4)]
    pub discovery_pos: u8,
    /// Number of console-clocked bits received in the current byte (`0..=7`).
    #[id(5)]
    pub discovery_bit: u8,
    /// Partial outgoing request byte shifted in MSB-first from the console.
    #[id(6)]
    pub partial_request: u8,
    /// Reply byte presented MSB-first on `SIN` for the current console exchange.
    #[id(7)]
    pub partial_reply: u8,
    /// Active 13 ASCII digits being transmitted during [`BarcodePhase::Sending`].
    #[id(8)]
    pub active_digits: [u8; BARCODE_DIGITS],
    /// Current byte index within the 30-byte dual STX/ETX record (`0..30`).
    #[id(9)]
    pub frame_index: u8,
    /// Current bit index within the active reader-clocked byte (`0..8`).
    #[id(10)]
    pub frame_bit: u8,
    /// Whether an 8-bit reader-clocked byte is currently in flight (`false` waits for rearm).
    #[id(11)]
    pub byte_in_flight: bool,
    /// Current `SIN` line level driven by the scanner (`true` = idle high).
    #[id(12)]
    pub driven_level: bool,
    /// Next scheduled reader-clocked bit edge on `DomainId::Gb`, if a byte is in flight.
    #[id(13)]
    pub next_edge_at: Option<u64>,
    /// Next monotonic admission order for queued swipe events.
    #[id(14)]
    pub next_order: u64,
    /// Number of occupied slots at the front of `events` (`0..=BARCODE_EVENT_SLOTS`).
    #[id(15)]
    pub event_len: u8,
    /// Pending swipe events ordered by `(at, order)`.
    #[id(16)]
    pub events: [BarcodeSwipeEvent; BARCODE_EVENT_SLOTS],
}

impl BarcodeBoyState {
    /// Detached, unpowered state with idle high `SIN` and no pending events.
    #[must_use]
    pub const fn detached() -> Self {
        Self {
            attached: false,
            seat: 0,
            phase: BarcodePhase::Discovery,
            discovery_pos: 0,
            discovery_bit: 0,
            partial_request: 0,
            partial_reply: 0xff,
            active_digits: [0; BARCODE_DIGITS],
            frame_index: 0,
            frame_bit: 0,
            byte_in_flight: false,
            driven_level: true,
            next_edge_at: None,
            next_order: 0,
            event_len: 0,
            events: [BarcodeSwipeEvent::VACANT; BARCODE_EVENT_SLOTS],
        }
    }

    /// Powered attachment beginning at discovery position 1 with idle high `SIN`.
    #[must_use]
    pub const fn attached(seat: u8) -> Self {
        Self {
            attached: true,
            seat,
            ..Self::detached()
        }
    }

    /// Validate all structural, phase, framing and event-queue invariants.
    #[must_use]
    pub fn valid(&self) -> bool {
        let len = usize::from(self.event_len);
        if self.discovery_pos >= 4
            || self.discovery_bit >= 8
            || usize::from(self.frame_index) >= BARCODE_FRAME_BYTES
            || self.frame_bit >= 8
            || len > BARCODE_EVENT_SLOTS
        {
            return false;
        }
        if !self.attached {
            return *self == Self::detached();
        }
        if !self.phase_valid() {
            return false;
        }
        let mut prev: Option<(u64, u64)> = None;
        for (idx, ev) in self.events.iter().enumerate() {
            if idx < len {
                let Some(at) = ev.at else {
                    return false;
                };
                if at == GbTimebase::HORIZON
                    || ev.order >= self.next_order
                    || !valid_barcode_digits(&ev.digits)
                {
                    return false;
                }
                if prev.is_some_and(|p| p >= (at, ev.order)) {
                    return false;
                }
                prev = Some((at, ev.order));
            } else if *ev != BarcodeSwipeEvent::VACANT {
                return false;
            }
        }
        true
    }

    fn phase_valid(&self) -> bool {
        match self.phase {
            BarcodePhase::Discovery => {
                let expected_reply = discovery_reply(self.discovery_pos);
                self.partial_reply == expected_reply
                    && self.driven_level == bit_at(expected_reply, self.discovery_bit)
                    && self.active_digits == [0; BARCODE_DIGITS]
                    && self.frame_index == 0
                    && self.frame_bit == 0
                    && !self.byte_in_flight
                    && self.next_edge_at.is_none()
            }
            BarcodePhase::Ready => {
                self.discovery_pos == 0
                    && self.discovery_bit == 0
                    && self.partial_request == 0
                    && self.partial_reply == 0xff
                    && self.driven_level
                    && self.active_digits == [0; BARCODE_DIGITS]
                    && self.frame_index == 0
                    && self.frame_bit == 0
                    && !self.byte_in_flight
                    && self.next_edge_at.is_none()
            }
            BarcodePhase::Sending => {
                let edge_ok = match self.next_edge_at {
                    Some(edge) => self.byte_in_flight && edge < GbTimebase::HORIZON,
                    None => !self.byte_in_flight && self.frame_bit == 0,
                };
                let driven_ok = if self.byte_in_flight {
                    self.driven_level
                        == bit_at(
                            frame_byte(&self.active_digits, self.frame_index),
                            self.frame_bit,
                        )
                } else {
                    self.driven_level
                };
                valid_barcode_digits(&self.active_digits)
                    && edge_ok
                    && driven_ok
                    && self.discovery_pos == 0
                    && self.discovery_bit == 0
                    && self.partial_request == 0
                    && self.partial_reply == 0xff
            }
            BarcodePhase::PostSendIdle => {
                self.discovery_pos == 0
                    && self.partial_reply == 0xff
                    && self.driven_level
                    && self.active_digits == [0; BARCODE_DIGITS]
                    && self.frame_index == 0
                    && self.frame_bit == 0
                    && !self.byte_in_flight
                    && self.next_edge_at.is_none()
            }
        }
    }
}

/// Deterministic Barcode Boy serial peripheral endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BarcodeBoy {
    state: BarcodeBoyState,
}

impl BarcodeBoy {
    /// Create a detached, unpowered Barcode Boy endpoint.
    #[must_use]
    pub const fn detached() -> Self {
        Self {
            state: BarcodeBoyState::detached(),
        }
    }

    /// Create an attached, powered Barcode Boy endpoint bound to `seat`.
    #[must_use]
    pub const fn attached(seat: u8) -> Self {
        Self {
            state: BarcodeBoyState::attached(seat),
        }
    }

    /// Attach and power on the scanner on `seat` at discovery position 1.
    pub const fn attach(&mut self, seat: u8) {
        self.state = BarcodeBoyState::attached(seat);
    }

    /// Unplug or power off the scanner, cancelling any active send and releasing the wire.
    pub const fn detach(&mut self) {
        self.state = BarcodeBoyState::detached();
    }

    /// Whether the Barcode Boy is currently attached and powered on.
    #[must_use]
    pub const fn is_attached(&self) -> bool {
        self.state.attached
    }

    /// Immutable snapshot of all deterministic Barcode Boy state fields.
    #[must_use]
    pub const fn state(&self) -> BarcodeBoyState {
        self.state
    }

    /// Current protocol phase.
    #[must_use]
    pub const fn phase(&self) -> BarcodePhase {
        self.state.phase
    }

    /// Number of pending swipe events in the queue.
    #[must_use]
    pub const fn pending_swipes(&self) -> u8 {
        self.state.event_len
    }

    /// Current `SIN` line level driven toward the console (`true` when detached or idle high).
    #[must_use]
    pub const fn incoming_line(&self) -> bool {
        if self.state.attached {
            self.state.driven_level
        } else {
            true
        }
    }

    /// Next scheduled reader clock edge, if a byte is currently in flight.
    #[must_use]
    pub const fn next_edge_at(&self) -> Option<u64> {
        if self.state.attached {
            self.state.next_edge_at
        } else {
            None
        }
    }

    /// Earliest `DomainId::Gb` tick at which this peripheral needs scheduler service
    /// (either a queued swipe admission or a reader-clocked bit edge).
    #[must_use]
    pub const fn next_deadline(&self) -> Option<u64> {
        if !self.state.attached {
            return None;
        }
        let event_at = if self.state.event_len > 0 {
            self.state.events[0].at
        } else {
            None
        };
        match (event_at, self.state.next_edge_at) {
            (Some(a), Some(b)) => Some(if a < b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Console reset policy: abort any active send and return to discovery position 1,
    /// while preserving future accepted swipe events in their original order.
    pub const fn reset(&mut self) {
        if !self.state.attached {
            return;
        }
        let seat = self.state.seat;
        let next_order = self.state.next_order;
        let event_len = self.state.event_len;
        let events = self.state.events;
        self.state = BarcodeBoyState::attached(seat);
        self.state.next_order = next_order;
        self.state.event_len = event_len;
        self.state.events = events;
    }

    /// Admit a timestamped 13-digit ASCII swipe event atomically.
    ///
    /// Rejects foreign domains, terminal horizon timestamps, past timestamps,
    /// detached/wrong-seat topologies, non-13-digit or non-ASCII-digit payloads,
    /// and full queues without mutating state.
    ///
    /// # Errors
    /// Returns [`SubmitError::Invalid`], [`SubmitError::Past`], or [`SubmitError::Full`].
    pub fn submit_swipe(
        &mut self,
        at: Time,
        cut: Time,
        seat: u8,
        digits: &[u8],
    ) -> Result<(), SubmitError> {
        if !self.state.attached || seat != self.state.seat || !GbTimebase.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        let payload = parse_barcode_digits(digits).ok_or(SubmitError::Invalid)?;
        let len = usize::from(self.state.event_len);
        if len >= BARCODE_EVENT_SLOTS {
            return Err(SubmitError::Full);
        }
        let order = self.state.next_order;
        let next_order = order.checked_add(1).ok_or(SubmitError::Full)?;
        let pos = self.state.events[..len]
            .partition_point(|event| event.at.is_some_and(|tick| tick <= at.edge));
        self.state.events[pos..=len].rotate_right(1);
        self.state.events[pos] = BarcodeSwipeEvent {
            at: Some(at.edge),
            order,
            digits: payload,
        };
        self.state.next_order = next_order;
        self.state.event_len += 1;
        Ok(())
    }

    /// Consume all swipe events due at `at` in `(at, order)` sequence.
    ///
    /// A consumed swipe starts a 30-byte send only when the reader is in
    /// [`BarcodePhase::Ready`]; otherwise it has no wire effect and leaves
    /// any active send untouched.
    pub fn consume_due_events(&mut self, at: u64) {
        if !self.state.attached {
            return;
        }
        while self.state.event_len > 0 && self.state.events[0].at.is_some_and(|due| due <= at) {
            let len = usize::from(self.state.event_len);
            let event = core::mem::replace(&mut self.state.events[0], BarcodeSwipeEvent::VACANT);
            self.state.events[..len].rotate_left(1);
            self.state.events[len - 1] = BarcodeSwipeEvent::VACANT;
            self.state.event_len -= 1;

            if self.state.phase == BarcodePhase::Ready {
                self.state.phase = BarcodePhase::Sending;
                self.state.active_digits = event.digits;
                self.state.frame_index = 0;
                self.state.frame_bit = 0;
                self.state.byte_in_flight = false;
                self.state.next_edge_at = None;
                self.state.driven_level = true;
            }
        }
    }

    /// If a send is active and waiting for rearm while external `SC` is armed,
    /// launch the next byte and schedule its first bit 2,048 GB ticks later.
    pub fn maybe_launch_byte(&mut self, at: u64, external_armed: bool) {
        if !self.state.attached
            || self.state.phase != BarcodePhase::Sending
            || self.state.byte_in_flight
            || !external_armed
        {
            return;
        }
        let byte = frame_byte(&self.state.active_digits, self.state.frame_index);
        self.state.byte_in_flight = true;
        self.state.frame_bit = 0;
        self.state.driven_level = bit_at(byte, 0);
        self.state.next_edge_at = Some(at.saturating_add(BARCODE_BIT_PERIOD_TICKS));
    }

    /// Deliver the reader-clocked bit due at `at`, advancing the 8-bit shift
    /// schedule and transitioning to [`BarcodePhase::PostSendIdle`] after the
    /// final bit of the second `ETX` (byte 29).
    pub fn take_due_edge(&mut self, at: u64) -> Option<bool> {
        if !self.state.attached
            || self.state.phase != BarcodePhase::Sending
            || !self.state.byte_in_flight
            || self.state.next_edge_at != Some(at)
        {
            return None;
        }
        let byte = frame_byte(&self.state.active_digits, self.state.frame_index);
        let delivered = bit_at(byte, self.state.frame_bit);
        self.state.frame_bit += 1;
        if self.state.frame_bit < 8 {
            self.state.driven_level = bit_at(byte, self.state.frame_bit);
            self.state.next_edge_at = Some(at.saturating_add(BARCODE_BIT_PERIOD_TICKS));
        } else {
            self.state.frame_bit = 0;
            self.state.byte_in_flight = false;
            self.state.next_edge_at = None;
            self.state.driven_level = true;
            self.state.frame_index += 1;
            if usize::from(self.state.frame_index) >= BARCODE_FRAME_BYTES {
                self.state.phase = BarcodePhase::PostSendIdle;
                self.state.frame_index = 0;
                self.state.active_digits = [0; BARCODE_DIGITS];
                self.state.discovery_pos = 0;
                self.state.discovery_bit = 0;
                self.state.partial_request = 0;
                self.state.partial_reply = 0xff;
            }
        }
        Some(delivered)
    }

    /// Observe one console-clocked outgoing bit during an internal-clock shift.
    pub fn on_console_bit(&mut self, out_bit: bool) {
        if !self.state.attached {
            return;
        }
        match self.state.phase {
            BarcodePhase::Discovery => {
                self.state.partial_request = (self.state.partial_request << 1) | u8::from(out_bit);
                self.state.discovery_bit += 1;
                if self.state.discovery_bit < 8 {
                    self.state.driven_level =
                        bit_at(self.state.partial_reply, self.state.discovery_bit);
                } else {
                    let req = self.state.partial_request;
                    self.state.discovery_bit = 0;
                    self.state.partial_request = 0;
                    match self.state.discovery_pos {
                        0 => {
                            self.state.discovery_pos = 1;
                            self.state.partial_reply = 0xff;
                        }
                        1 => {
                            self.state.discovery_pos = 2;
                            self.state.partial_reply = 0x10;
                        }
                        2 if req == 0x10 => {
                            self.state.discovery_pos = 3;
                            self.state.partial_reply = 0x07;
                        }
                        3 if req == 0x07 => {
                            self.state.phase = BarcodePhase::Ready;
                            self.state.discovery_pos = 0;
                            self.state.partial_reply = 0xff;
                        }
                        _ => {
                            self.state.discovery_pos = 0;
                            self.state.partial_reply = 0xff;
                        }
                    }
                    self.state.driven_level = bit_at(self.state.partial_reply, 0);
                }
            }
            BarcodePhase::Ready => {
                self.state.partial_reply = 0xff;
                self.state.driven_level = true;
            }
            BarcodePhase::Sending => {}
            BarcodePhase::PostSendIdle => {
                self.state.partial_request = (self.state.partial_request << 1) | u8::from(out_bit);
                self.state.discovery_bit += 1;
                if self.state.discovery_bit < 8 {
                    self.state.driven_level = true;
                } else {
                    let req = self.state.partial_request;
                    self.state.discovery_bit = 0;
                    self.state.partial_request = 0;
                    if req == 0x10 || req == 0x07 {
                        self.state.phase = BarcodePhase::Discovery;
                        self.state.discovery_pos = 1;
                        self.state.partial_reply = 0xff;
                    }
                    self.state.driven_level = true;
                }
            }
        }
    }

    /// Encode this `GBBC` v1 peripheral state into `out` (`BARCODE_STATE_LEN` bytes).
    ///
    /// # Errors
    /// Returns [`StateError::Truncated`] when `out.len() < BARCODE_STATE_LEN`.
    pub fn encode_bytes(&self, out: &mut [u8]) -> Result<usize, StateError> {
        if out.len() < BARCODE_STATE_LEN {
            return Err(StateError::Truncated);
        }
        out[..4].copy_from_slice(&Self::CHUNK);
        out[4..6].copy_from_slice(&Self::VERSION.to_le_bytes());
        let mut writer = SlicePut {
            buf: &mut out[6..BARCODE_STATE_LEN],
            pos: 0,
        };
        self.state.put(&mut writer);
        Ok(BARCODE_STATE_LEN)
    }

    /// Decode and structurally validate a `GBBC` v1 peripheral state record.
    ///
    /// # Errors
    /// Rejects truncated, malformed, wrong-version, or invalid scalar records.
    pub fn decode_bytes(bytes: &[u8]) -> Result<BarcodeBoyState, StateError> {
        if bytes.len() != BARCODE_STATE_LEN {
            return Err(if bytes.len() < BARCODE_STATE_LEN {
                StateError::Truncated
            } else {
                StateError::Layout
            });
        }
        if bytes[..4] != Self::CHUNK {
            return Err(StateError::Envelope);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != Self::VERSION {
            return Err(StateError::Layout);
        }
        let mut state = BarcodeBoyState::detached();
        let mut cursor = &bytes[6..];
        state.get(&mut cursor)?;
        if !cursor.is_empty() {
            return Err(StateError::Layout);
        }
        <Self as Stateful>::validate(&state, &())?;
        Ok(state)
    }
}

impl Stateful for BarcodeBoy {
    type Scalars = BarcodeBoyState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBBC";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut BarcodeBoyState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &BarcodeBoyState) {
        self.state = *src;
    }

    fn validate(scalars: &BarcodeBoyState, (): &()) -> Result<(), StateError> {
        if scalars.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(scalars: &BarcodeBoyState, (): &(), cut: Time) -> Result<(), StateError> {
        Self::validate(scalars, &())?;
        if !GbTimebase.is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        if scalars.next_edge_at.is_some_and(|edge| edge < cut.edge) {
            return Err(StateError::InvalidScalar);
        }
        if scalars.event_len > 0 && scalars.events[0].at.is_some_and(|tick| tick < cut.edge) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

struct SlicePut<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl Put for SlicePut<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.pos + bytes.len();
        self.buf[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
    }
}

/// Return `true` when every byte is an ASCII decimal digit (`b'0'..=b'9'`).
#[must_use]
pub const fn valid_barcode_digits(digits: &[u8; BARCODE_DIGITS]) -> bool {
    let mut i = 0;
    while i < BARCODE_DIGITS {
        if !digits[i].is_ascii_digit() {
            return false;
        }
        i += 1;
    }
    true
}

/// Compute the GS1 EAN/JAN-13 check digit (ASCII `b'0'..=b'9'`) for the leading
/// twelve ASCII digits, or `None` if any input byte is not an ASCII digit.
#[must_use]
pub const fn gs1_check_digit(first_twelve: &[u8; 12]) -> Option<u8> {
    let mut rem: u8 = 0;
    let mut i = 0;
    while i < 12 {
        let byte = first_twelve[i];
        if !byte.is_ascii_digit() {
            return None;
        }
        let digit = byte - b'0';
        let weight = if (i & 1) == 1 { 3 } else { 1 };
        rem = (rem + digit * weight) % 10;
        i += 1;
    }
    let check = if rem == 0 { 0 } else { 10 - rem };
    Some(b'0' + check)
}

/// Return `true` when `digits` are 13 ASCII digits satisfying the GS1 check-digit rule.
///
/// Note that event admission accepts any 13 ASCII digits verbatim to support
/// deterministic negative fixtures; this helper is provided for host validation.
#[must_use]
pub const fn valid_gs1_check_digit(digits: &[u8; BARCODE_DIGITS]) -> bool {
    let first_twelve = [
        digits[0], digits[1], digits[2], digits[3], digits[4], digits[5], digits[6], digits[7],
        digits[8], digits[9], digits[10], digits[11],
    ];
    match gs1_check_digit(&first_twelve) {
        Some(expected) => digits[12] == expected,
        None => false,
    }
}

fn parse_barcode_digits(bytes: &[u8]) -> Option<[u8; BARCODE_DIGITS]> {
    let digits: [u8; BARCODE_DIGITS] = bytes.try_into().ok()?;
    valid_barcode_digits(&digits).then_some(digits)
}

const fn discovery_reply(pos: u8) -> u8 {
    match pos {
        2 => 0x10,
        3 => 0x07,
        _ => 0xff,
    }
}

const fn bit_at(byte: u8, bit_index: u8) -> bool {
    ((byte >> (7 - bit_index)) & 1) != 0
}

fn frame_byte(digits: &[u8; BARCODE_DIGITS], index: u8) -> u8 {
    match index {
        0 | 15 => STX,
        14 | 29 => ETX,
        1..=13 => digits[usize::from(index - 1)],
        16..=28 => digits[usize::from(index - 16)],
        _ => 0xff,
    }
}
