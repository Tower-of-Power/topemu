// SPDX-License-Identifier: MPL-2.0
//! Atomiswave M4b communication board options and deterministic offline
//! local-link peer (`README.md` §7, `plan.md` §5 M4b, `U-5931..U-5932`).
//!
//! # Hardware options (`CommBoardKind`)
//!
//! | Option | Hardware | G2 expansion (`0x0100_0000`) & interfaces |
//! |---|---|---|
//! | [`CommBoardKind::None`] | Empty expansion slot | Unmapped (`None` on read, `false` on write); [`CommDiagnostic::Absent`] |
//! | [`CommBoardKind::Serial`] | DE-9 RS-232 (`RXD2`/`TXD2`/`DTR`/`RTS`/`CTS`) + `CN3` `TXD`/`RXD` / 56K modem | Deterministic TX/RX byte stream, carrier/CTS link sense (`S` pp. 6–7, U-5931) |
//! | [`CommBoardKind::SamLan`] | Sammy `AM3AJG-01` SAMLAN Rev D (`315-6310`, `RTL8139CL+`, RJ45, `L46R` 128 B 93C46 EEPROM) | G2 ID/status window, 64 × 16-bit `L46R` EEPROM, framed Ethernet TX/RX queues (U-5931) |
//! | [`CommBoardKind::SegaCommBoard`] | Sega `837-14508R` (`SH-3 DSP HD6417710`, FPGA, 8 MiB SDRAM, 4 MiB boot flash, 16 MiB buffer flash, `RTL8201` PHY) | G2 ID `+0x00`, host IRQ status/doorbell/mask `+0x20/+0x24/+0x28`, reset/status `+0x2C/+0x30`, 32 KiB shared RAM `+0x10000..=+0x17FFF` (U-5932) |
//!
//! # Register map (`0x0100_0000` G2 expansion base)
//!
//! ```text
//! Offset               Access   Function (provisional pending U-5931/U-5932)
//! +0x0000              R        Installed board G2 ID (absent -> unmapped)
//! +0x0020              R/W1C    Host interrupt status (bit 0 = RX ready,
//!                               bit 1 = doorbell, bit 2 = link change)
//! +0x0024              R/W      Host-to-module doorbell / trigger latch
//! +0x0028              R/W      Host interrupt mask
//! +0x002C              R/W      Board control / reset (bit 0 = hold in reset,
//!                               bit 1 = DTR/RTS or TX enable)
//! +0x0030              R        Board status (bit 0 = present & out-of-reset,
//!                               bit 1 = cable plugged / link up,
//!                               bit 2 = RX data available,
//!                               bit 3 = TX queue ready)
//! +0x10000..=+0x17FFF  R/W      Sega 837-14508R 32 KiB shared mailbox RAM
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Zero wall-clock, zero host sockets.** All packet/byte delivery uses
//!    explicit Arcade tick deadlines (`now + latency_ticks`) inside
//!    [`OfflineLinkPeer`]. No OS clock, thread timing, or network socket ever
//!    enters this crate.
//! 2. **Three distinct presence states (`xtrmhnt2` diagnostic boundary).**
//!    Hardware absent ([`CommDiagnostic::Absent`]), hardware installed with
//!    cable unplugged ([`CommDiagnostic::PresentOffline`]), and hardware
//!    installed with local link plugged ([`CommDiagnostic::PresentLinked`])
//!    are strictly distinct (`README.md` §7 quirk 6, `plan.md` §5 M4b, U-5932).
//!    No online service or title-specific handshake result is ever fabricated.
//! 3. **Explicit plug/unplug across execution cuts.** Unplugging
//!    [`OfflineLinkPeer`] timestamps the transition, drops in-flight frames
//!    deterministically (counting `dropped_frames`), and immediately drops the
//!    link-up status bit on both endpoints. Re-plugging restores deterministic
//!    FIFO delivery for subsequent transmissions.
//! 4. **Side-effect-free peek.** `peek_g2` inspects ID, status, and shared RAM
//!    without clearing interrupts or popping RX frames.
//!
//! # Known unknowns
//!
//! - `U-5931` — Serial, local link, and SAMLAN (`AM3AJG-01`) exact register
//!   and protocol contracts.
//! - `U-5932` — Sega `837-14508R` offline startup handshake and SH-3/FPGA
//!   timing.
//!
//! # References
//!
//! - \[1] `docs/research/atomiswave/README.md:382–432`.
//! - \[2] `docs/research/atomiswave/plan.md:317–324`.
//! - \[3] MAME `src/mame/sega/dc_atomiswave.cpp:323–395,558–600,634–640,1553`.
//! - \[4] Sammy *Atomiswave System Board Instruction Manual*, pp. 6–7, 20–23.

use alloc::{boxed::Box, collections::VecDeque, vec, vec::Vec};
use top_state::{Pod, StateError};

/// Physical base address of the Holly G2 expansion aperture (`README.md` §2).
pub const G2_EXPANSION_BASE: u32 = 0x0100_0000;
/// Inclusive physical end address of the Holly G2 expansion aperture.
pub const G2_EXPANSION_END: u32 = 0x01FF_FFFF;

/// Provisional G2 expansion register offsets (`README.md` §7, U-5931..U-5932).
pub const COMM_REG_ID: u32 = 0x0000;
pub const COMM_REG_IRQ_STATUS: u32 = 0x0020;
pub const COMM_REG_DOORBELL: u32 = 0x0024;
pub const COMM_REG_IRQ_MASK: u32 = 0x0028;
pub const COMM_REG_CONTROL: u32 = 0x002C;
pub const COMM_REG_STATUS: u32 = 0x0030;

/// Sega `837-14508R` shared mailbox RAM offset (`0x0101_0000..=0x0101_7FFF`).
pub const SEGA_COMM_SHARED_BASE: u32 = 0x0001_0000;
/// Size of the Sega `837-14508R` shared mailbox RAM (`32 KiB`).
pub const SEGA_COMM_SHARED_BYTES: usize = 0x8000;

/// SAMLAN `AM3AJG-01` `L46R` (93C46-compatible) EEPROM capacity (`128 B`).
pub const SAMLAN_EEPROM_BYTES: usize = 128;

/// Provisional G2 ID words distinguishing installed modules (`U-5931..U-5932`).
pub const COMM_ID_SERIAL: u32 = 0x4157_5352; // "AWSR"
pub const COMM_ID_SAMLAN: u32 = 0x4157_4C4E; // "AWLN"
pub const COMM_ID_SEGA_BOARD: u32 = 0x1450_8000; // 837-14508R marker

/// Status register (`+0x0030`) bit flags.
pub const COMM_STATUS_READY: u32 = 1 << 0;
pub const COMM_STATUS_LINK_UP: u32 = 1 << 1;
pub const COMM_STATUS_RX_AVAIL: u32 = 1 << 2;
pub const COMM_STATUS_TX_READY: u32 = 1 << 3;

/// Control register (`+0x002C`) bit flags.
pub const COMM_CTRL_RESET: u32 = 1 << 0;
pub const COMM_CTRL_ENABLE: u32 = 1 << 1;

/// Interrupt status/mask (`+0x0020` / `+0x0028`) bit flags.
pub const COMM_IRQ_RX_READY: u32 = 1 << 0;
pub const COMM_IRQ_DOORBELL: u32 = 1 << 1;
pub const COMM_IRQ_LINK_CHANGE: u32 = 1 << 2;
pub const COMM_IRQ_VALID_MASK: u32 = COMM_IRQ_RX_READY | COMM_IRQ_DOORBELL | COMM_IRQ_LINK_CHANGE;

/// Maximum byte length of one framed packet on [`OfflineLinkPeer`] (covers
/// Ethernet MTU + headers as well as serial byte bursts).
pub const MAX_LINK_FRAME_BYTES: usize = 1536;
/// Default maximum queued frames per direction on [`OfflineLinkPeer`].
pub const DEFAULT_MAX_QUEUED_FRAMES: usize = 64;
/// Default local TX/RX queue depth inside [`CommModule`].
pub const DEFAULT_MODULE_QUEUE_DEPTH: usize = 32;

/// Installed Atomiswave communication board option (`README.md` §7, `plan.md` §5 M4b).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum CommBoardKind {
    /// No communication board installed.
    #[default]
    None = 0,
    /// DE-9 RS-232 serial / CN3 link / 56K modem option.
    Serial = 1,
    /// Sammy `AM3AJG-01` SAMLAN Rev D Ethernet board (`315-6310` + `RTL8139CL+`).
    SamLan = 2,
    /// Sega `837-14508R` SH-3 DSP / FPGA / `RTL8201` communication board.
    SegaCommBoard = 3,
}

impl CommBoardKind {
    /// Hardware part/module label (`README.md` §7).
    #[must_use]
    pub const fn part_number(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Serial => "DE-9 / CN3 Serial",
            Self::SamLan => "AM3AJG-01 SAMLAN Rev D",
            Self::SegaCommBoard => "837-14508R",
        }
    }

    /// G2 ID register value (`+0x0000`), or `None` when no board is installed.
    #[must_use]
    pub const fn g2_id(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::Serial => Some(COMM_ID_SERIAL),
            Self::SamLan => Some(COMM_ID_SAMLAN),
            Self::SegaCommBoard => Some(COMM_ID_SEGA_BOARD),
        }
    }
}

/// Physical cable connection state of a local-link peer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum LinkCableState {
    #[default]
    Unplugged = 0,
    Plugged = 1,
}

/// Observable hardware presence vs. link diagnostics (`README.md` §7 quirk 6,
/// `plan.md` §5 M4b — distinguishes `xtrmhnt2` missing board vs. offline board).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum CommDiagnostic {
    /// No communication board is fitted (`CommBoardKind::None`).
    Absent = 0,
    /// Communication board is fitted and responds locally, but cable/peer is
    /// unplugged (offline).
    PresentOffline = 1,
    /// Communication board is fitted and connected to a plugged local-link peer.
    PresentLinked = 2,
}

/// Deterministic errors returned by [`OfflineLinkPeer`] and [`CommModule`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkError {
    /// Operation requires an installed communication board (`CommBoardKind::None`).
    BoardAbsent,
    /// Cable is unplugged; transmission refused.
    CableUnplugged,
    /// Frame payload is empty or exceeds [`MAX_LINK_FRAME_BYTES`].
    InvalidPayloadLength { max: usize, actual: usize },
    /// Destination link or module queue is full.
    QueueFull,
    /// Endpoint index must be `0` or `1`.
    InvalidEndpoint,
    /// Latency must be non-zero or deadline addition overflowed `u64`.
    InvalidTiming,
}

/// One framed packet or byte burst travelling across [`OfflineLinkPeer`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkFrame {
    /// Originating peer endpoint (`0` or `1`).
    pub from_endpoint: u8,
    /// Deterministic monotonic sequence number.
    pub seq: u32,
    /// Arcade tick at which the sender submitted the frame.
    pub sent_at: u64,
    /// Earliest Arcade tick at which the receiver may dequeue the frame.
    pub deliver_at: u64,
    /// Raw framed bytes.
    pub payload: Vec<u8>,
}

/// Serializable scalar state of [`OfflineLinkPeer`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct OfflineLinkPeerState {
    #[id(1)]
    pub cable: LinkCableState,
    #[id(2)]
    pub latency_ticks: u64,
    #[id(3)]
    pub next_seq: u32,
    #[id(4)]
    pub last_link_change_tick: u64,
    #[id(5)]
    pub dropped_frames: u32,
    #[id(6)]
    pub delivered_frames: u32,
}

impl OfflineLinkPeerState {
    /// Validate peer scalar invariants before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `latency_ticks == 0`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.latency_ticks == 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Full snapshot of [`OfflineLinkPeer`] preserving both scalar link state and
/// all in-flight frames (payloads, sequence numbers, and delivery deadlines).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfflineLinkPeerSnapshot {
    pub state: OfflineLinkPeerState,
    pub queues: [Vec<LinkFrame>; 2],
}

impl OfflineLinkPeerSnapshot {
    /// Validate snapshot invariants before restoring into an [`OfflineLinkPeer`].
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if scalar invariants fail, frames
    /// exist while unplugged, queues exceed `max_queued_frames`, or any frame
    /// has an invalid endpoint, empty/oversized payload, or inverted deadline.
    pub fn validate(&self, max_queued_frames: usize) -> Result<(), StateError> {
        self.state.validate()?;
        if !matches!(self.state.cable, LinkCableState::Plugged)
            && (!self.queues[0].is_empty() || !self.queues[1].is_empty())
        {
            return Err(StateError::InvalidScalar);
        }
        for (dest, queue) in self.queues.iter().enumerate() {
            if queue.len() > max_queued_frames {
                return Err(StateError::InvalidScalar);
            }
            let expected_sender = u8::try_from(1 - dest).unwrap_or(0);
            for frame in queue {
                if frame.from_endpoint != expected_sender
                    || frame.payload.is_empty()
                    || frame.payload.len() > MAX_LINK_FRAME_BYTES
                    || frame.deliver_at < frame.sent_at
                {
                    return Err(StateError::InvalidScalar);
                }
            }
        }
        Ok(())
    }
}

/// Deterministic offline two-endpoint local-link peer (`0 <-> 1`).
///
/// Zero host sockets, zero wall-clock time, zero randomness: every frame is
/// delivered strictly on the Arcade tick grid after `latency_ticks`, and
/// explicit [`plug`](Self::plug) / [`unplug`](Self::unplug) transitions can be
/// replayed identically across execution cuts.
pub struct OfflineLinkPeer {
    state: OfflineLinkPeerState,
    max_queued_frames: usize,
    queues: [VecDeque<LinkFrame>; 2],
}

impl OfflineLinkPeer {
    /// Construct an unplugged offline local-link peer with deterministic
    /// one-way `latency_ticks` (`> 0`).
    ///
    /// # Errors
    /// Returns [`LinkError::InvalidTiming`] if `latency_ticks == 0`.
    pub fn new(latency_ticks: u64) -> Result<Self, LinkError> {
        if latency_ticks == 0 {
            return Err(LinkError::InvalidTiming);
        }
        Ok(Self {
            state: OfflineLinkPeerState {
                cable: LinkCableState::Unplugged,
                latency_ticks,
                next_seq: 0,
                last_link_change_tick: 0,
                dropped_frames: 0,
                delivered_frames: 0,
            },
            max_queued_frames: DEFAULT_MAX_QUEUED_FRAMES,
            queues: [VecDeque::new(), VecDeque::new()],
        })
    }

    /// Construct a plugged offline local-link peer starting at `now`.
    ///
    /// # Errors
    /// Returns [`LinkError::InvalidTiming`] if `latency_ticks == 0`.
    pub fn plugged(now: u64, latency_ticks: u64) -> Result<Self, LinkError> {
        let mut peer = Self::new(latency_ticks)?;
        peer.plug(now);
        Ok(peer)
    }

    /// Plug the local link cable at `now`.
    pub fn plug(&mut self, now: u64) {
        if self.state.cable != LinkCableState::Plugged {
            self.state.cable = LinkCableState::Plugged;
            self.state.last_link_change_tick = now;
        }
    }

    /// Unplug the local link cable at `now`, deterministically dropping any
    /// in-flight frames.
    pub fn unplug(&mut self, now: u64) {
        let dropped = self.queues[0].len() + self.queues[1].len();
        self.queues[0].clear();
        self.queues[1].clear();
        self.state.dropped_frames = self
            .state
            .dropped_frames
            .saturating_add(u32::try_from(dropped).unwrap_or(u32::MAX));
        if self.state.cable != LinkCableState::Unplugged {
            self.state.cable = LinkCableState::Unplugged;
            self.state.last_link_change_tick = now;
        }
    }

    #[must_use]
    pub const fn cable_state(&self) -> LinkCableState {
        self.state.cable
    }

    #[must_use]
    pub const fn is_plugged(&self) -> bool {
        matches!(self.state.cable, LinkCableState::Plugged)
    }

    #[must_use]
    pub const fn latency_ticks(&self) -> u64 {
        self.state.latency_ticks
    }

    #[must_use]
    pub const fn last_link_change_tick(&self) -> u64 {
        self.state.last_link_change_tick
    }

    #[must_use]
    pub const fn dropped_frames(&self) -> u32 {
        self.state.dropped_frames
    }

    #[must_use]
    pub const fn delivered_frames(&self) -> u32 {
        self.state.delivered_frames
    }

    /// Capture scalar link state only (omits in-flight frames; prefer
    /// [`Self::save_snapshot`] for full save/restore).
    #[must_use]
    pub const fn save_state(&self) -> OfflineLinkPeerState {
        self.state
    }

    /// Validate and restore peer scalar state only, clearing any in-flight
    /// frames. Prefer [`Self::load_snapshot`] to preserve in-flight frames.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` is invalid.
    pub fn load_state(&mut self, state: OfflineLinkPeerState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        self.queues[0].clear();
        self.queues[1].clear();
        Ok(())
    }

    /// Capture a complete snapshot of scalar state and all in-flight frames.
    #[must_use]
    pub fn save_snapshot(&self) -> OfflineLinkPeerSnapshot {
        OfflineLinkPeerSnapshot {
            state: self.state,
            queues: [
                self.queues[0].iter().cloned().collect(),
                self.queues[1].iter().cloned().collect(),
            ],
        }
    }

    /// Validate and restore complete peer state including all in-flight frames
    /// without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if snapshot validation fails.
    pub fn load_snapshot(&mut self, snapshot: OfflineLinkPeerSnapshot) -> Result<(), StateError> {
        snapshot.validate(self.max_queued_frames)?;
        let [q0, q1] = snapshot.queues;
        self.state = snapshot.state;
        self.queues[0] = q0.into();
        self.queues[1] = q1.into();
        Ok(())
    }

    /// Enqueue a framed packet from `from_endpoint` (`0` or `1`) to the
    /// opposite endpoint (`1 - from_endpoint`), scheduled for delivery at
    /// `now + latency_ticks`.
    ///
    /// # Errors
    /// Refuses invalid endpoints, unplugged cables, empty/oversized payloads,
    /// full queues, or `u64` tick overflow.
    pub fn send_packet(
        &mut self,
        now: u64,
        from_endpoint: u8,
        payload: &[u8],
    ) -> Result<u64, LinkError> {
        if from_endpoint >= 2 {
            return Err(LinkError::InvalidEndpoint);
        }
        if !self.is_plugged() {
            return Err(LinkError::CableUnplugged);
        }
        if payload.is_empty() || payload.len() > MAX_LINK_FRAME_BYTES {
            return Err(LinkError::InvalidPayloadLength {
                max: MAX_LINK_FRAME_BYTES,
                actual: payload.len(),
            });
        }
        let dest = usize::from(1 - from_endpoint);
        if self.queues[dest].len() >= self.max_queued_frames {
            return Err(LinkError::QueueFull);
        }
        let deliver_at = now
            .checked_add(self.state.latency_ticks)
            .ok_or(LinkError::InvalidTiming)?;
        let seq = self.state.next_seq;
        self.state.next_seq = self.state.next_seq.wrapping_add(1);
        self.queues[dest].push_back(LinkFrame {
            from_endpoint,
            seq,
            sent_at: now,
            deliver_at,
            payload: payload.to_vec(),
        });
        Ok(deliver_at)
    }

    /// Convenience wrapper for queuing a raw serial byte burst as a framed
    /// message from `from_endpoint`.
    ///
    /// # Errors
    /// Same error conditions as [`Self::send_packet`].
    pub fn send_bytes(
        &mut self,
        now: u64,
        from_endpoint: u8,
        bytes: &[u8],
    ) -> Result<u64, LinkError> {
        self.send_packet(now, from_endpoint, bytes)
    }

    /// Side-effect-free count of in-flight frames addressed to `for_endpoint`.
    #[must_use]
    pub fn in_flight_count(&self, for_endpoint: u8) -> usize {
        if for_endpoint < 2 {
            self.queues[usize::from(for_endpoint)].len()
        } else {
            0
        }
    }

    /// Earliest delivery tick for frames addressed to `for_endpoint`, if any.
    #[must_use]
    pub fn next_delivery_tick(&self, for_endpoint: u8) -> Option<u64> {
        if !self.is_plugged() || for_endpoint >= 2 {
            return None;
        }
        self.queues[usize::from(for_endpoint)]
            .front()
            .map(|f| f.deliver_at)
    }

    /// Earliest delivery tick across both endpoints for event scheduling.
    #[must_use]
    pub fn next_any_delivery_tick(&self) -> Option<u64> {
        match (self.next_delivery_tick(0), self.next_delivery_tick(1)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Whether a frame addressed to `for_endpoint` is ready to dequeue at `now`.
    #[must_use]
    pub fn poll_ready(&self, now: u64, for_endpoint: u8) -> bool {
        self.next_delivery_tick(for_endpoint)
            .is_some_and(|due| due <= now)
    }

    /// Dequeue the next ready frame addressed to `for_endpoint` at `now`.
    pub fn recv_ready(&mut self, now: u64, for_endpoint: u8) -> Option<LinkFrame> {
        if !self.poll_ready(now, for_endpoint) {
            return None;
        }
        let frame = self.queues[usize::from(for_endpoint)].pop_front()?;
        self.state.delivered_frames = self.state.delivered_frames.saturating_add(1);
        Some(frame)
    }
}

/// Summary of packets transferred during [`CommModule::sync_with_peer`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SyncStats {
    pub tx_sent: u32,
    pub rx_received: u32,
}

/// Serializable scalar state of [`CommModule`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CommModuleState {
    #[id(1)]
    pub kind: CommBoardKind,
    #[id(2)]
    pub control: u32,
    #[id(3)]
    pub irq_status: u32,
    #[id(4)]
    pub irq_mask: u32,
    #[id(5)]
    pub doorbell: u32,
    #[id(6)]
    pub last_seen_link: LinkCableState,
    #[id(7)]
    pub tx_packets: u32,
    #[id(8)]
    pub rx_packets: u32,
    #[id(9)]
    pub last_activity_tick: u64,
}

impl CommModuleState {
    #[must_use]
    pub const fn reset_state(kind: CommBoardKind) -> Self {
        Self {
            kind,
            control: 0,
            irq_status: 0,
            irq_mask: 0,
            doorbell: 0,
            last_seen_link: LinkCableState::Unplugged,
            tx_packets: 0,
            rx_packets: 0,
            last_activity_tick: 0,
        }
    }

    /// Validate module scalar invariants against the mounted `expected_kind`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on board kind mismatch or
    /// undefined IRQ bits.
    pub const fn validate(&self, expected_kind: CommBoardKind) -> Result<(), StateError> {
        if self.kind as u8 != expected_kind as u8 {
            return Err(StateError::InvalidScalar);
        }
        if (self.irq_status & !COMM_IRQ_VALID_MASK) != 0
            || (self.irq_mask & !COMM_IRQ_VALID_MASK) != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Full snapshot of [`CommModule`] preserving scalar registers/IRQs, local
/// TX/RX packet buffers, SAMLAN `L46R` EEPROM, and Sega `837-14508R` 32 KiB
/// shared mailbox RAM.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommModuleSnapshot {
    pub state: CommModuleState,
    pub tx_queue: Vec<Vec<u8>>,
    pub rx_queue: Vec<Vec<u8>>,
    pub samlan_eeprom: Option<Box<[u8; SAMLAN_EEPROM_BYTES]>>,
    pub sega_shared_ram: Option<Box<[u8]>>,
}

impl CommModuleSnapshot {
    /// Validate snapshot invariants against `expected_kind` and queue limits
    /// before restoring into a [`CommModule`].
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if board kind, IRQ bits, queue
    /// bounds, RX-IRQ coherence, or board-specific backing memory fail checks.
    pub fn validate(
        &self,
        expected_kind: CommBoardKind,
        max_queue_depth: usize,
    ) -> Result<(), StateError> {
        self.state.validate(expected_kind)?;
        if matches!(expected_kind, CommBoardKind::None)
            && (!self.tx_queue.is_empty() || !self.rx_queue.is_empty())
        {
            return Err(StateError::InvalidScalar);
        }
        if self.tx_queue.len() > max_queue_depth || self.rx_queue.len() > max_queue_depth {
            return Err(StateError::InvalidScalar);
        }
        if self.rx_queue.is_empty() && (self.state.irq_status & COMM_IRQ_RX_READY) != 0 {
            return Err(StateError::InvalidScalar);
        }
        for pkt in self.tx_queue.iter().chain(self.rx_queue.iter()) {
            if pkt.is_empty() || pkt.len() > MAX_LINK_FRAME_BYTES {
                return Err(StateError::InvalidScalar);
            }
        }
        let eeprom_ok = match expected_kind {
            CommBoardKind::SamLan => self.samlan_eeprom.is_some(),
            _ => self.samlan_eeprom.is_none(),
        };
        let shared_ok = match expected_kind {
            CommBoardKind::SegaCommBoard => self
                .sega_shared_ram
                .as_deref()
                .is_some_and(|ram| ram.len() == SEGA_COMM_SHARED_BYTES),
            _ => self.sega_shared_ram.is_none(),
        };
        if !eeprom_ok || !shared_ok {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Atomiswave G2 communication module stub covering absent, Serial, SAMLAN
/// (`AM3AJG-01`), and Sega `837-14508R` network board options.
pub struct CommModule {
    state: CommModuleState,
    max_queue_depth: usize,
    tx_queue: VecDeque<Vec<u8>>,
    rx_queue: VecDeque<Vec<u8>>,
    /// `L46R` 128-byte 93C46-compatible EEPROM (present on `SamLan`).
    samlan_eeprom: Option<Box<[u8; SAMLAN_EEPROM_BYTES]>>,
    /// 32 KiB shared mailbox RAM (present on `SegaCommBoard`).
    sega_shared_ram: Option<Box<[u8]>>,
}

impl CommModule {
    /// Construct an absent communication slot (`CommBoardKind::None`).
    #[must_use]
    pub fn absent() -> Self {
        Self::new(CommBoardKind::None)
    }

    /// Construct a Serial (`DE-9` / `CN3`) communication module stub.
    #[must_use]
    pub fn serial() -> Self {
        Self::new(CommBoardKind::Serial)
    }

    /// Construct a Sammy `AM3AJG-01` SAMLAN Rev D module stub with an optional
    /// 128-byte `L46R` EEPROM image (erased to `0xFF` when omitted).
    #[must_use]
    pub fn samlan(eeprom: Option<&[u8; SAMLAN_EEPROM_BYTES]>) -> Self {
        let mut module = Self::new(CommBoardKind::SamLan);
        if let (Some(dst), Some(src)) = (module.samlan_eeprom.as_mut(), eeprom) {
            dst.copy_from_slice(src);
        }
        module
    }

    /// Construct a Sega `837-14508R` communication board stub (32 KiB shared
    /// mailbox RAM initialized to zero; offline until plugged into a peer).
    #[must_use]
    pub fn sega_comm_board() -> Self {
        Self::new(CommBoardKind::SegaCommBoard)
    }

    /// Construct a communication module for `kind`.
    #[must_use]
    pub fn new(kind: CommBoardKind) -> Self {
        let samlan_eeprom =
            matches!(kind, CommBoardKind::SamLan).then(|| Box::new([0xFFu8; SAMLAN_EEPROM_BYTES]));
        let sega_shared_ram = matches!(kind, CommBoardKind::SegaCommBoard)
            .then(|| vec![0u8; SEGA_COMM_SHARED_BYTES].into_boxed_slice());
        Self {
            state: CommModuleState::reset_state(kind),
            max_queue_depth: DEFAULT_MODULE_QUEUE_DEPTH,
            tx_queue: VecDeque::new(),
            rx_queue: VecDeque::new(),
            samlan_eeprom,
            sega_shared_ram,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> CommBoardKind {
        self.state.kind
    }

    #[must_use]
    pub const fn is_installed(&self) -> bool {
        !matches!(self.state.kind, CommBoardKind::None)
    }

    /// Observable diagnostic state distinguishing absent hardware, installed
    /// offline hardware (e.g., `xtrmhnt2` offline cabinet), and plugged local
    /// link (`README.md` §7 quirk 6, `plan.md` §5 M4b).
    #[must_use]
    pub const fn diagnostic(&self, peer: Option<&OfflineLinkPeer>) -> CommDiagnostic {
        if !self.is_installed() {
            return CommDiagnostic::Absent;
        }
        match peer {
            Some(p) if p.is_plugged() => CommDiagnostic::PresentLinked,
            _ => CommDiagnostic::PresentOffline,
        }
    }

    /// Whether any enabled host interrupt source is currently asserted.
    #[must_use]
    pub const fn irq_pending(&self) -> bool {
        self.is_installed() && (self.state.irq_status & self.state.irq_mask) != 0
    }

    /// Capture scalar register/IRQ state only (omits TX/RX packet buffers and
    /// module memory; prefer [`Self::save_snapshot`] for full save/restore).
    #[must_use]
    pub const fn save_state(&self) -> CommModuleState {
        self.state
    }

    /// Validate and restore communication module scalar state only, clearing
    /// stale TX/RX queues and clearing `COMM_IRQ_RX_READY` so IRQ state stays
    /// coherent with empty queues. Prefer [`Self::load_snapshot`] to preserve
    /// buffered packets and board RAM/EEPROM.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if board kind or IRQ fields fail
    /// validation.
    pub fn load_state(&mut self, mut state: CommModuleState) -> Result<(), StateError> {
        state.validate(self.state.kind)?;
        self.tx_queue.clear();
        self.rx_queue.clear();
        state.irq_status &= !COMM_IRQ_RX_READY;
        self.state = state;
        Ok(())
    }

    /// Capture a complete snapshot of scalar state, TX/RX packet queues, and
    /// module backing storage (SAMLAN EEPROM / Sega shared RAM).
    #[must_use]
    pub fn save_snapshot(&self) -> CommModuleSnapshot {
        CommModuleSnapshot {
            state: self.state,
            tx_queue: self.tx_queue.iter().cloned().collect(),
            rx_queue: self.rx_queue.iter().cloned().collect(),
            samlan_eeprom: self.samlan_eeprom.clone(),
            sega_shared_ram: self.sega_shared_ram.clone(),
        }
    }

    /// Validate and restore complete module state including TX/RX queues and
    /// backing storage without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if snapshot validation fails.
    pub fn load_snapshot(&mut self, snapshot: CommModuleSnapshot) -> Result<(), StateError> {
        snapshot.validate(self.state.kind, self.max_queue_depth)?;
        self.state = snapshot.state;
        self.tx_queue = snapshot.tx_queue.into();
        self.rx_queue = snapshot.rx_queue.into();
        self.samlan_eeprom = snapshot.samlan_eeprom;
        self.sega_shared_ram = snapshot.sega_shared_ram;
        Ok(())
    }

    /// Side-effect-free inspection of the 128-byte SAMLAN `L46R` EEPROM.
    #[must_use]
    pub fn samlan_eeprom(&self) -> Option<&[u8; SAMLAN_EEPROM_BYTES]> {
        self.samlan_eeprom.as_deref()
    }

    /// Write one 16-bit LE word (`word_addr` in `0..64`) into the SAMLAN
    /// `L46R` EEPROM. Returns `false` if not `SamLan` or out of range.
    pub fn write_samlan_eeprom_word(&mut self, word_addr: u8, value: u16) -> bool {
        let Some(eeprom) = self.samlan_eeprom.as_deref_mut() else {
            return false;
        };
        let byte_off = usize::from(word_addr) * 2;
        if byte_off + 2 > SAMLAN_EEPROM_BYTES {
            return false;
        }
        let [lo, hi] = value.to_le_bytes();
        eeprom[byte_off] = lo;
        eeprom[byte_off + 1] = hi;
        true
    }

    /// Side-effect-free read from the Sega `837-14508R` 32 KiB shared mailbox
    /// RAM (`offset` relative to `0x0101_0000`).
    #[must_use]
    pub fn read_shared_ram(&self, offset: u32, dst: &mut [u8]) -> bool {
        let Some(ram) = self.sega_shared_ram.as_deref() else {
            return false;
        };
        let start = offset as usize;
        let Some(end) = start.checked_add(dst.len()) else {
            return false;
        };
        if end > ram.len() {
            return false;
        }
        dst.copy_from_slice(&ram[start..end]);
        true
    }

    /// Write bytes into the Sega `837-14508R` 32 KiB shared mailbox RAM
    /// (`offset` relative to `0x0101_0000`).
    pub fn write_shared_ram(&mut self, offset: u32, src: &[u8]) -> bool {
        let Some(ram) = self.sega_shared_ram.as_deref_mut() else {
            return false;
        };
        let start = offset as usize;
        let Some(end) = start.checked_add(src.len()) else {
            return false;
        };
        if end > ram.len() {
            return false;
        }
        ram[start..end].copy_from_slice(src);
        true
    }

    /// Side-effect-free G2 expansion register read (`offset` relative to
    /// `0x0100_0000`). Returns `None` when no board is installed or `offset`
    /// is unmapped.
    #[must_use]
    pub fn peek_g2(&self, offset: u32, peer: Option<&OfflineLinkPeer>) -> Option<u32> {
        let id = self.state.kind.g2_id()?;
        match offset {
            COMM_REG_ID => Some(id),
            COMM_REG_IRQ_STATUS => Some(self.state.irq_status),
            COMM_REG_DOORBELL => Some(self.state.doorbell),
            COMM_REG_IRQ_MASK => Some(self.state.irq_mask),
            COMM_REG_CONTROL => Some(self.state.control),
            COMM_REG_STATUS => Some(self.status_word(peer)),
            off if off >= SEGA_COMM_SHARED_BASE => {
                let ram = self.sega_shared_ram.as_deref()?;
                let rel = (off - SEGA_COMM_SHARED_BASE) as usize;
                let end = rel.checked_add(4)?;
                if end > ram.len() {
                    return None;
                }
                Some(u32::from_le_bytes([
                    ram[rel],
                    ram[rel + 1],
                    ram[rel + 2],
                    ram[rel + 3],
                ]))
            }
            _ => None,
        }
    }

    /// Guest G2 expansion register read (`offset` relative to `0x0100_0000`).
    #[must_use]
    pub fn read_g2(&self, offset: u32, peer: Option<&OfflineLinkPeer>) -> Option<u32> {
        self.peek_g2(offset, peer)
    }

    /// Guest G2 expansion register write (`offset` relative to `0x0100_0000`).
    /// Returns `false` if no board is installed or `offset` is unmapped.
    pub fn write_g2(&mut self, now: u64, offset: u32, value: u32) -> bool {
        if !self.is_installed() {
            return false;
        }
        match offset {
            COMM_REG_ID | COMM_REG_STATUS => true,
            COMM_REG_IRQ_STATUS => {
                // Write-1-to-clear latched interrupt bits.
                self.state.irq_status &= !(value & COMM_IRQ_VALID_MASK);
                self.state.last_activity_tick = now;
                true
            }
            COMM_REG_DOORBELL => {
                self.state.doorbell = value;
                if value != 0 {
                    self.state.irq_status |= COMM_IRQ_DOORBELL;
                }
                self.state.last_activity_tick = now;
                true
            }
            COMM_REG_IRQ_MASK => {
                self.state.irq_mask = value & COMM_IRQ_VALID_MASK;
                self.state.last_activity_tick = now;
                true
            }
            COMM_REG_CONTROL => {
                self.state.control = value;
                if value & COMM_CTRL_RESET != 0 {
                    self.tx_queue.clear();
                    self.rx_queue.clear();
                    self.state.irq_status = 0;
                    self.state.doorbell = 0;
                }
                self.state.last_activity_tick = now;
                true
            }
            off if off >= SEGA_COMM_SHARED_BASE => {
                let Some(ram) = self.sega_shared_ram.as_deref_mut() else {
                    return false;
                };
                let rel = (off - SEGA_COMM_SHARED_BASE) as usize;
                let Some(end) = rel.checked_add(4) else {
                    return false;
                };
                if end > ram.len() {
                    return false;
                }
                ram[rel..end].copy_from_slice(&value.to_le_bytes());
                self.state.last_activity_tick = now;
                true
            }
            _ => false,
        }
    }

    /// Queue a local packet or byte burst for transmission on the next
    /// [`sync_with_peer`](Self::sync_with_peer).
    ///
    /// # Errors
    /// Rejects absent boards, empty/oversized payloads, or full TX queues.
    pub fn queue_tx(&mut self, payload: &[u8]) -> Result<(), LinkError> {
        if !self.is_installed() {
            return Err(LinkError::BoardAbsent);
        }
        if payload.is_empty() || payload.len() > MAX_LINK_FRAME_BYTES {
            return Err(LinkError::InvalidPayloadLength {
                max: MAX_LINK_FRAME_BYTES,
                actual: payload.len(),
            });
        }
        if self.tx_queue.len() >= self.max_queue_depth {
            return Err(LinkError::QueueFull);
        }
        self.tx_queue.push_back(payload.to_vec());
        Ok(())
    }

    /// Pop the next received packet or byte burst from the local RX queue.
    pub fn pop_rx(&mut self) -> Option<Vec<u8>> {
        let packet = self.rx_queue.pop_front()?;
        if self.rx_queue.is_empty() {
            self.state.irq_status &= !COMM_IRQ_RX_READY;
        }
        Some(packet)
    }

    #[must_use]
    pub fn tx_queued(&self) -> usize {
        self.tx_queue.len()
    }

    #[must_use]
    pub fn rx_queued(&self) -> usize {
        self.rx_queue.len()
    }

    /// Synchronize this communication module with `peer` as `endpoint` (`0` or
    /// `1`) at Arcade tick `now`.
    ///
    /// - Updates link-change IRQ when cable state transitions.
    /// - When plugged and out of reset, transmits queued TX frames onto `peer`
    ///   and pulls all ready RX frames (`deliver_at <= now`) into the local RX
    ///   queue.
    /// - When unplugged, leaves locally queued TX frames untransmitted cleanly
    ///   and never fabricates peer replies.
    ///
    /// # Errors
    /// Returns [`LinkError::BoardAbsent`] or [`LinkError::InvalidEndpoint`].
    pub fn sync_with_peer(
        &mut self,
        now: u64,
        endpoint: u8,
        peer: &mut OfflineLinkPeer,
    ) -> Result<SyncStats, LinkError> {
        if !self.is_installed() {
            return Err(LinkError::BoardAbsent);
        }
        if endpoint >= 2 {
            return Err(LinkError::InvalidEndpoint);
        }

        let current_link = peer.cable_state();
        if current_link != self.state.last_seen_link {
            self.state.last_seen_link = current_link;
            self.state.irq_status |= COMM_IRQ_LINK_CHANGE;
            self.state.last_activity_tick = now;
        }

        if self.state.control & COMM_CTRL_RESET != 0 || !peer.is_plugged() {
            return Ok(SyncStats::default());
        }

        let mut stats = SyncStats::default();
        while let Some(front) = self.tx_queue.front() {
            match peer.send_packet(now, endpoint, front) {
                Ok(_) => {
                    self.tx_queue.pop_front();
                    self.state.tx_packets = self.state.tx_packets.saturating_add(1);
                    self.state.last_activity_tick = now;
                    stats.tx_sent = stats.tx_sent.saturating_add(1);
                }
                Err(LinkError::QueueFull) => break,
                Err(err) => return Err(err),
            }
        }

        while self.rx_queue.len() < self.max_queue_depth {
            let Some(frame) = peer.recv_ready(now, endpoint) else {
                break;
            };
            self.rx_queue.push_back(frame.payload);
            self.state.rx_packets = self.state.rx_packets.saturating_add(1);
            self.state.irq_status |= COMM_IRQ_RX_READY;
            self.state.last_activity_tick = now;
            stats.rx_received = stats.rx_received.saturating_add(1);
        }

        Ok(stats)
    }

    fn status_word(&self, peer: Option<&OfflineLinkPeer>) -> u32 {
        let mut word = 0u32;
        if self.state.control & COMM_CTRL_RESET == 0 {
            word |= COMM_STATUS_READY;
        }
        if peer.is_some_and(OfflineLinkPeer::is_plugged) {
            word |= COMM_STATUS_LINK_UP;
        }
        if !self.rx_queue.is_empty() {
            word |= COMM_STATUS_RX_AVAIL;
        }
        if self.tx_queue.len() < self.max_queue_depth && self.state.control & COMM_CTRL_RESET == 0 {
            word |= COMM_STATUS_TX_READY;
        }
        word
    }
}

/// Synchronize a pair of local-link cabinets (`module_a` on endpoint 0,
/// `module_b` on endpoint 1) through `peer` at Arcade tick `now`.
///
/// # Errors
/// Propagates any [`LinkError`] from either endpoint.
pub fn exchange_pair(
    now: u64,
    module_a: &mut CommModule,
    module_b: &mut CommModule,
    peer: &mut OfflineLinkPeer,
) -> Result<(SyncStats, SyncStats), LinkError> {
    let a = module_a.sync_with_peer(now, 0, peer)?;
    let b = module_b.sync_with_peer(now, 1, peer)?;
    Ok((a, b))
}
