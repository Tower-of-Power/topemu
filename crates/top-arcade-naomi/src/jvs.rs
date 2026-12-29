// SPDX-License-Identifier: MPL-2.0
//! NAOMI multi-node JVS serial bus (`0`, `1`, or `2` daisy-chained nodes),
//! authentic `SENSE` line progression (`5 V` open -> `2.5 V` unaddressed ->
//! `0 V` addressed), rotary channel reads (`0x23`), bad-checksum rejection
//! (`JVS_STATUS_CHECKSUM_ERR`), and stalled-node timeout handling
//! (`README.md` §6, `plan.md` §5 M2, `U-5861`).
//!
//! # Overview
//!
//! JVS connects the `315-6146` MIE RS-485 serial interface (115,200 bit/s,
//! 8N1) to zero, one, or two daisy-chained cabinet I/O boards. Addressing
//! proceeds from the far end of the chain back toward the host using the
//! analog `SENSE` line:
//!
//! - `0` attached nodes -> [`JvsSenseLevel::Open5V`] (missing I/O board).
//! - `>= 1` attached node, at least one unassigned -> [`JvsSenseLevel::Unaddressed2V5`].
//! - `>= 1` attached node, all nodes addressed -> [`JvsSenseLevel::Addressed0V`].
//!
//! # Behaviour and quirks
//!
//! 1. **Far-to-near address assignment.** On broadcast `0xF1 <addr>`, only
//!    the unassigned node whose downstream `SENSE` input is already grounded
//!    (`0 V`, or far-end terminator) claims `<addr>` and returns
//!    `[JVS_STATUS_OK, JVS_REPORT_OK]` (`single-source`, `[JD 40-105]`).
//! 2. **Addressed checksum rejection.** A structurally valid frame whose
//!    destination matches an addressed node but fails checksum validation
//!    produces a host-addressed `[JVS_STATUS_CHECKSUM_ERR]` (`0x03`) reply
//!    instead of mutating node outputs or coin counters (`single-source`,
//!    `[JD 107-190]`). Broadcast frames with bad checksums remain silent to
//!    avoid RS-485 bus contention.
//! 3. **Single-edge coin retention.** Each node delegates switch/coin/analog
//!    state to [`JvsIoNode`], preserving strict rising-edge coin counting
//!    (`mod 16,384`) across repeated `0x21` polls and state restores
//!    (`README.md` §9 quirk 7).
//! 4. **Stall and timeout isolation.** A stalled or slow node returns
//!    [`JvsBusExchange::Timeout`] without claiming an address or mutating
//!    peer nodes (`U-5861`).
//!
//! # Known unknowns
//!
//! - `U-5861` — Exact JVS `SENSE` propagation delay, bus turnaround and
//!   recovery timing after reset or a truncated frame.
//!
//! # References
//!
//! - `docs/research/naomi/README.md` §6 (`JVS wire and device contract`).
//! - `docs/research/naomi/plan.md` §5 M2.
//! - MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`:
//!   `src/devices/bus/jvs/jvs.cpp:181-205`,
//!   `src/devices/machine/jvshost.cpp:43-72,117-158`,
//!   `src/devices/machine/jvsdev.cpp:40-190`,
//!   `src/mame/sega/jvs13551.cpp:27-53,105-195` (`single-source`).

use crate::cabinets::Panel;
use crate::io::{
    JVS_115200_PERIOD, JVS_BROADCAST_ADDR, JVS_CMD_ADD_COIN, JVS_CMD_CMD_REV, JVS_CMD_COMM_REV,
    JVS_CMD_FEATURES, JVS_CMD_IO_IDENT, JVS_CMD_JVS_REV, JVS_CMD_MAIN_ID, JVS_CMD_READ_ANALOG,
    JVS_CMD_READ_COINS, JVS_CMD_READ_ROTARY, JVS_CMD_READ_SWITCHES, JVS_CMD_RESET,
    JVS_CMD_RESET_ARG, JVS_CMD_SET_ADDR, JVS_CMD_SUB_COIN, JVS_CMD_WRITE_GPO,
    JVS_CMD_WRITE_GPO_BIT, JVS_HOST_ADDR, JVS_MARK, JVS_REPORT_OK, JVS_REPORT_PARAM_ERR,
    JVS_STATUS_CHECKSUM_ERR, JVS_STATUS_OK, JVS_STATUS_UNKNOWN_CMD, JVS_SYNC, JvsFrameError,
    JvsIoNode, JvsIoState, JvsPacket, TYPE1_ANALOG_BITS, TYPE1_ANALOG_CHANNELS, TYPE1_COIN_SLOTS,
    TYPE1_GPO_COUNT, TYPE1_IO_IDENT, TYPE1_PLAYERS, TYPE1_SWITCH_BITS, decode_jvs_frame,
    encode_jvs_frame,
};
use alloc::{vec, vec::Vec};
use top_state::{Pod, StateError};

/// Maximum number of daisy-chained JVS nodes modelled on the serial bus.
pub const JVS_MAX_NODES: usize = 2;
const JVS_MAX_NODES_U8: u8 = 2;
/// Number of 16-bit rotary encoder channels exposed by a rotary-capable node.
pub const JVS_ROTARY_CHANNELS: usize = 2;
/// Serial frame width per JVS byte (8N1: 1 start + 8 data + 1 stop = 10 bits).
pub const JVS_BITS_PER_BYTE: u64 = 10;
/// Arcade ticks to shift one 8N1 byte on the 115,200 bit/s JVS wire.
pub const JVS_TICKS_PER_BYTE: u64 = JVS_BITS_PER_BYTE * JVS_115200_PERIOD;
/// Provisional JVS node turnaround delay (`200 µs` on the `529.2 GHz` grid; `U-5861`).
pub const JVS_DEFAULT_TURNAROUND_TICKS: u64 = 200 * 529_200;
/// Provisional JVS host reply timeout (`5 ms` on the `529.2 GHz` grid; `U-5861`).
pub const JVS_DEFAULT_TIMEOUT_TICKS: u64 = 5_000 * 529_200;

/// Identification string for the Sega `837-13938` trackball/rotary secondary I/O board.
pub const TYPE1_ROTARY_IO_IDENT: &[u8] =
    b"SEGA ENTERPRISES,LTD.;I/O BD JVS;837-13938 ;Ver1.00;99/05";

/// JVS feature table function codes (`README.md` §6).
pub const JVS_FEATURE_END: u8 = 0x00;
pub const JVS_FEATURE_SWITCH: u8 = 0x01;
pub const JVS_FEATURE_COIN: u8 = 0x02;
pub const JVS_FEATURE_ANALOG: u8 = 0x03;
pub const JVS_FEATURE_ROTARY: u8 = 0x04;
pub const JVS_FEATURE_GPO: u8 = 0x12;

/// Internal flag bit inside [`JvsBusNodeState::flags`] indicating a stalled node.
const NODE_FLAG_STALLED: u8 = 0x01;
const NODE_FLAG_VALID_MASK: u8 = NODE_FLAG_STALLED;

/// Physical JVS `SENSE` line state observed at the host (`README.md` §6, `U-5861`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum JvsSenseLevel {
    /// Open / `5 V`: zero JVS I/O boards connected (missing I/O board diagnostic).
    Open5V = 0,
    /// `2.5 V`: at least one connected JVS node is still unassigned.
    Unaddressed2V5 = 1,
    /// `0 V`: all connected JVS nodes have received addresses.
    Addressed0V = 2,
}

/// Hardware profile of a node attached to [`JvsBus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum JvsNodeProfile {
    /// Standard Sega Type 1 `837-13551` (2P × 13 switches, 2 coins, 8 analog, 6 GPO).
    Type1Standard = 0,
    /// Sega `837-13938`-class auxiliary node adding 2 × 16-bit rotary channels (`0x23`).
    Type1Rotary = 1,
}

impl JvsNodeProfile {
    /// Identification string reported by JVS command `0x10`.
    #[must_use]
    pub const fn ident(self) -> &'static [u8] {
        match self {
            Self::Type1Standard => TYPE1_IO_IDENT,
            Self::Type1Rotary => TYPE1_ROTARY_IO_IDENT,
        }
    }

    /// Number of rotary channels advertised in JVS capability discovery (`0x14`).
    #[must_use]
    pub const fn rotary_channels(self) -> u8 {
        match self {
            Self::Type1Standard => 0,
            Self::Type1Rotary => 2,
        }
    }
}

/// Serializable POD state for a single node slot on [`JvsBus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct JvsBusNodeState {
    #[id(1)]
    pub profile: JvsNodeProfile,
    #[id(2)]
    pub io: JvsIoState,
    #[id(3)]
    pub rotary: [u16; JVS_ROTARY_CHANNELS],
    #[id(4)]
    pub flags: u8,
    #[id(5)]
    pub turnaround_ticks: u64,
}

impl JvsBusNodeState {
    #[must_use]
    pub const fn reset_state(profile: JvsNodeProfile) -> Self {
        Self {
            profile,
            io: JvsIoState::reset_state(),
            rotary: [0; JVS_ROTARY_CHANNELS],
            flags: 0,
            turnaround_ticks: JVS_DEFAULT_TURNAROUND_TICKS,
        }
    }

    /// Validate node scalar invariants before state restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if flag bits or inner [`JvsIoState`]
    /// are out of range.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.flags & !NODE_FLAG_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        self.io.validate()
    }
}

/// One physical JVS I/O board attached to a [`JvsBus`] daisy-chain.
pub struct JvsBusNode {
    profile: JvsNodeProfile,
    io: JvsIoNode,
    rotary: [u16; JVS_ROTARY_CHANNELS],
    flags: u8,
    turnaround_ticks: u64,
}

impl JvsBusNode {
    #[must_use]
    pub const fn new(profile: JvsNodeProfile) -> Self {
        Self {
            profile,
            io: JvsIoNode::new(),
            rotary: [0; JVS_ROTARY_CHANNELS],
            flags: 0,
            turnaround_ticks: JVS_DEFAULT_TURNAROUND_TICKS,
        }
    }

    #[must_use]
    pub const fn type1() -> Self {
        Self::new(JvsNodeProfile::Type1Standard)
    }

    #[must_use]
    pub const fn type1_rotary() -> Self {
        Self::new(JvsNodeProfile::Type1Rotary)
    }

    #[must_use]
    pub const fn profile(&self) -> JvsNodeProfile {
        self.profile
    }

    #[must_use]
    pub const fn io(&self) -> &JvsIoNode {
        &self.io
    }

    pub const fn io_mut(&mut self) -> &mut JvsIoNode {
        &mut self.io
    }

    #[must_use]
    pub const fn address(&self) -> Option<u8> {
        self.io.address()
    }

    /// Local sense output (`true` = `2.5 V` unassigned, `false` = `0 V` addressed).
    #[must_use]
    pub const fn sense_out(&self) -> bool {
        self.io.sense_out()
    }

    #[must_use]
    pub const fn coin_counts(&self) -> [u16; 2] {
        self.io.coin_counts()
    }

    #[must_use]
    pub const fn outputs(&self) -> u8 {
        self.io.outputs()
    }

    #[must_use]
    pub const fn rotary(&self) -> [u16; JVS_ROTARY_CHANNELS] {
        self.rotary
    }

    pub const fn set_rotary(&mut self, rotary: [u16; JVS_ROTARY_CHANNELS]) {
        self.rotary = rotary;
    }

    /// Increment one rotary encoder channel modulo 65,536.
    pub const fn add_rotary_delta(&mut self, channel: usize, delta: i16) {
        if channel < JVS_ROTARY_CHANNELS {
            self.rotary[channel] = self.rotary[channel].wrapping_add_signed(delta);
        }
    }

    #[must_use]
    pub const fn is_stalled(&self) -> bool {
        self.flags & NODE_FLAG_STALLED != 0
    }

    pub const fn set_stalled(&mut self, stalled: bool) {
        if stalled {
            self.flags |= NODE_FLAG_STALLED;
        } else {
            self.flags &= !NODE_FLAG_STALLED;
        }
    }

    #[must_use]
    pub const fn turnaround_ticks(&self) -> u64 {
        self.turnaround_ticks
    }

    pub const fn set_turnaround_ticks(&mut self, ticks: u64) {
        self.turnaround_ticks = ticks;
    }

    /// Update 2P digital switches, cabinet switches and 8 analog channels.
    ///
    /// # Errors
    /// Propagates [`StateError::InvalidScalar`] from [`JvsIoNode::set_inputs`].
    pub const fn set_inputs(
        &mut self,
        players: [u16; 2],
        switches: u8,
        analog: [u16; 8],
    ) -> Result<(), StateError> {
        self.io.set_inputs(players, switches, analog)
    }

    /// Reset assigned JVS address and GPO latches while keeping coin counters
    /// and physical switch levels intact (equivalent to power/cable reset).
    pub const fn reset_link(&mut self) {
        let mut st = self.io.save_state();
        st.address = 0;
        st.outputs = 0;
        let _ = self.io.load_state(st);
    }

    #[must_use]
    pub const fn save_state(&self) -> JvsBusNodeState {
        JvsBusNodeState {
            profile: self.profile,
            io: self.io.save_state(),
            rotary: self.rotary,
            flags: self.flags,
            turnaround_ticks: self.turnaround_ticks,
        }
    }

    /// Validate and restore node state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if validation fails.
    pub const fn load_state(&mut self, state: JvsBusNodeState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.io.load_state(state.io) {
            return Err(err);
        }
        self.profile = state.profile;
        self.rotary = state.rotary;
        self.flags = state.flags;
        self.turnaround_ticks = state.turnaround_ticks;
        Ok(())
    }

    /// Process a decoded JVS packet on this node, supporting both standard
    /// Type 1 commands and rotary channel reads (`0x23`).
    #[must_use]
    pub fn handle_packet(
        &mut self,
        packet: &JvsPacket,
        downstream_unassigned: bool,
    ) -> Option<Vec<u8>> {
        self.handle_panel_packet(packet, downstream_unassigned, None)
    }

    fn handle_panel_packet(
        &mut self,
        packet: &JvsPacket,
        downstream_unassigned: bool,
        mut panel: Option<&mut Panel>,
    ) -> Option<Vec<u8>> {
        let is_broadcast = packet.node == JVS_BROADCAST_ADDR;
        if !is_broadcast && self.address() != Some(packet.node) {
            return None;
        }
        if is_broadcast {
            return self.io.handle_packet(packet, downstream_unassigned);
        }

        let mut reply = Vec::new();
        reply.push(JVS_STATUS_OK);
        let mut cursor = 0usize;
        let data = &packet.payload;
        let mut produced = false;

        while cursor < data.len() {
            let cmd = data[cursor];
            cursor += 1;
            let handled = panel
                .as_deref_mut()
                .is_some_and(|p| p.command(self, cmd, data, &mut cursor, &mut reply));
            if !handled && !self.dispatch_command(cmd, data, &mut cursor, &mut reply) {
                return Some(vec![JVS_STATUS_UNKNOWN_CMD]);
            }
            produced = true;
        }

        if produced { Some(reply) } else { None }
    }

    fn dispatch_command(
        &mut self,
        cmd: u8,
        data: &[u8],
        cursor: &mut usize,
        reply: &mut Vec<u8>,
    ) -> bool {
        match cmd {
            JVS_CMD_IO_IDENT => {
                reply.push(JVS_REPORT_OK);
                reply.extend_from_slice(self.profile.ident());
                reply.push(0x00);
                true
            }
            JVS_CMD_FEATURES => {
                self.push_features(reply);
                true
            }
            JVS_CMD_READ_ROTARY => {
                self.handle_read_rotary(data, cursor, reply);
                true
            }
            JVS_CMD_RESET => {
                if data.get(*cursor) == Some(&JVS_CMD_RESET_ARG) {
                    *cursor += 1;
                    let pkt = JvsPacket {
                        node: JVS_BROADCAST_ADDR,
                        payload: vec![JVS_CMD_RESET, JVS_CMD_RESET_ARG],
                    };
                    let _ = self.io.handle_packet(&pkt, false);
                    true
                } else {
                    false
                }
            }
            JVS_CMD_SET_ADDR => {
                if *cursor < data.len() {
                    *cursor += 1;
                    reply.push(JVS_REPORT_OK);
                } else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                }
                true
            }
            JVS_CMD_CMD_REV
            | JVS_CMD_JVS_REV
            | JVS_CMD_COMM_REV
            | JVS_CMD_MAIN_ID
            | JVS_CMD_READ_SWITCHES
            | JVS_CMD_READ_COINS
            | JVS_CMD_READ_ANALOG
            | JVS_CMD_SUB_COIN
            | JVS_CMD_ADD_COIN
            | JVS_CMD_WRITE_GPO
            | JVS_CMD_WRITE_GPO_BIT => self.forward_single_io_cmd(cmd, data, cursor, reply),
            _ => false,
        }
    }

    fn push_features(&self, reply: &mut Vec<u8>) {
        reply.push(JVS_REPORT_OK);
        reply.extend_from_slice(&[
            JVS_FEATURE_SWITCH,
            TYPE1_PLAYERS,
            TYPE1_SWITCH_BITS,
            0x00,
            JVS_FEATURE_COIN,
            TYPE1_COIN_SLOTS,
            0x00,
            0x00,
            JVS_FEATURE_ANALOG,
            TYPE1_ANALOG_CHANNELS,
            TYPE1_ANALOG_BITS,
            0x00,
        ]);
        let rotary_count = self.profile.rotary_channels();
        if rotary_count > 0 {
            reply.extend_from_slice(&[JVS_FEATURE_ROTARY, rotary_count, 0x00, 0x00]);
        }
        reply.extend_from_slice(&[
            JVS_FEATURE_GPO,
            TYPE1_GPO_COUNT,
            0x00,
            0x00,
            JVS_FEATURE_END,
        ]);
    }

    fn handle_read_rotary(&self, data: &[u8], cursor: &mut usize, reply: &mut Vec<u8>) {
        let Some(&channels) = data.get(*cursor) else {
            reply.push(JVS_REPORT_PARAM_ERR);
            *cursor = data.len();
            return;
        };
        *cursor += 1;
        if channels > self.profile.rotary_channels() {
            reply.push(JVS_REPORT_PARAM_ERR);
            return;
        }
        reply.push(JVS_REPORT_OK);
        for ch in 0..usize::from(channels) {
            reply.extend_from_slice(&self.rotary[ch].to_be_bytes());
        }
    }

    fn forward_single_io_cmd(
        &mut self,
        cmd: u8,
        data: &[u8],
        cursor: &mut usize,
        reply: &mut Vec<u8>,
    ) -> bool {
        let start = *cursor - 1;
        let end = compute_cmd_end(cmd, data, *cursor);
        let sub_slice = &data[start..end];
        *cursor = end;
        let Some(addr) = self.address() else {
            return false;
        };
        let sub_pkt = JvsPacket {
            node: addr,
            payload: sub_slice.to_vec(),
        };
        let Some(sub_reply) = self.io.handle_packet(&sub_pkt, false) else {
            return false;
        };
        if sub_reply.first() != Some(&JVS_STATUS_OK) {
            return false;
        }
        reply.extend_from_slice(&sub_reply[1..]);
        true
    }
}

fn compute_cmd_end(cmd: u8, data: &[u8], arg_start: usize) -> usize {
    let end = match cmd {
        JVS_CMD_CMD_REV | JVS_CMD_JVS_REV | JVS_CMD_COMM_REV => arg_start,
        JVS_CMD_MAIN_ID => {
            let mut pos = arg_start;
            while pos < data.len() {
                let byte = data[pos];
                pos += 1;
                if byte == 0 {
                    break;
                }
            }
            pos
        }
        JVS_CMD_READ_SWITCHES | JVS_CMD_WRITE_GPO_BIT => arg_start.saturating_add(2),
        JVS_CMD_READ_COINS | JVS_CMD_READ_ANALOG => arg_start.saturating_add(1),
        JVS_CMD_SUB_COIN | JVS_CMD_ADD_COIN => arg_start.saturating_add(3),
        JVS_CMD_WRITE_GPO => {
            if let Some(&count) = data.get(arg_start) {
                arg_start
                    .saturating_add(1)
                    .saturating_add(usize::from(count))
            } else {
                data.len()
            }
        }
        _ => data.len(),
    };
    end.min(data.len())
}

/// Outcome of a single JVS wire exchange across [`JvsBus`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JvsBusExchange {
    /// Target node replied with an encoded JVS wire frame addressed to `0x00`.
    /// This includes valid `[JVS_STATUS_CHECKSUM_ERR]` error replies when an
    /// addressed node rejects a corrupted checksum byte.
    Reply {
        reply_wire: Vec<u8>,
        responder: u8,
        complete_at: u64,
    },
    /// No node replied (broadcast reset, unmatched address, or zero nodes connected).
    NoResponse { complete_at: u64 },
    /// Target node was stalled or exceeded the caller's `timeout_ticks`.
    Timeout { target_node: u8, deadline: u64 },
    /// Frame failed wire framing/escaping/length validation (or broadcast checksum).
    FrameError(JvsFrameError),
}

/// Serializable POD state of [`JvsBus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct JvsBusState {
    #[id(1)]
    pub node_count: u8,
    #[id(2)]
    pub nodes: [JvsBusNodeState; JVS_MAX_NODES],
    #[id(3)]
    pub last_exchange_end: u64,
    #[id(4)]
    pub timeout_count: u32,
    #[id(5)]
    pub checksum_error_count: u32,
}

impl JvsBusState {
    #[must_use]
    pub const fn reset_state(node_count: u8, profiles: [JvsNodeProfile; JVS_MAX_NODES]) -> Self {
        Self {
            node_count,
            nodes: [
                JvsBusNodeState::reset_state(profiles[0]),
                JvsBusNodeState::reset_state(profiles[1]),
            ],
            last_exchange_end: 0,
            timeout_count: 0,
            checksum_error_count: 0,
        }
    }

    /// Validate JVS bus topology and every active node slot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `node_count > 2`, any node
    /// state fails validation, or two active nodes share the same non-zero
    /// JVS address.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.node_count > JVS_MAX_NODES_U8 {
            return Err(StateError::InvalidScalar);
        }
        let mut idx = 0usize;
        while idx < JVS_MAX_NODES {
            if let Err(err) = self.nodes[idx].validate() {
                return Err(err);
            }
            idx += 1;
        }
        if self.node_count == 2 {
            let addr_near = self.nodes[0].io.address;
            let addr_far = self.nodes[1].io.address;
            if addr_near != 0 && addr_near == addr_far {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

/// Multi-node JVS serial daisy-chain supporting `0`, `1`, or `2` nodes ordered
/// from near (host/MIE side, index `0`) to far (terminator end, index `len - 1`).
pub struct JvsBus {
    node_count: u8,
    nodes: [JvsBusNode; JVS_MAX_NODES],
    last_exchange_end: u64,
    timeout_count: u32,
    checksum_error_count: u32,
}

impl JvsBus {
    /// Construct an empty JVS bus (`0` nodes connected -> [`JvsSenseLevel::Open5V`]).
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            node_count: 0,
            nodes: [JvsBusNode::type1(), JvsBusNode::type1()],
            last_exchange_end: 0,
            timeout_count: 0,
            checksum_error_count: 0,
        }
    }

    /// Construct a single-node bus with one Type 1 `837-13551` I/O board.
    #[must_use]
    pub const fn single_type1() -> Self {
        Self {
            node_count: 1,
            nodes: [JvsBusNode::type1(), JvsBusNode::type1()],
            last_exchange_end: 0,
            timeout_count: 0,
            checksum_error_count: 0,
        }
    }

    /// Construct a two-node daisy-chain ordered `[near, far]` from the MIE host.
    #[must_use]
    pub const fn two_node_chain(near_profile: JvsNodeProfile, far_profile: JvsNodeProfile) -> Self {
        Self {
            node_count: 2,
            nodes: [JvsBusNode::new(near_profile), JvsBusNode::new(far_profile)],
            last_exchange_end: 0,
            timeout_count: 0,
            checksum_error_count: 0,
        }
    }

    /// Construct a bus from `0..=2` node profiles ordered `[near, far]`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `profiles.len() > 2`.
    pub fn from_profiles(profiles: &[JvsNodeProfile]) -> Result<Self, StateError> {
        match profiles {
            [] => Ok(Self::empty()),
            [only] => Ok(Self {
                node_count: 1,
                nodes: [JvsBusNode::new(*only), JvsBusNode::type1()],
                last_exchange_end: 0,
                timeout_count: 0,
                checksum_error_count: 0,
            }),
            [near_profile, far_profile] => Ok(Self::two_node_chain(*near_profile, *far_profile)),
            _ => Err(StateError::InvalidScalar),
        }
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        usize::from(self.node_count)
    }

    #[must_use]
    pub fn node(&self, index: usize) -> Option<&JvsBusNode> {
        if index < self.node_count() {
            Some(&self.nodes[index])
        } else {
            None
        }
    }

    pub fn node_mut(&mut self, index: usize) -> Option<&mut JvsBusNode> {
        if index < self.node_count() {
            Some(&mut self.nodes[index])
        } else {
            None
        }
    }

    #[must_use]
    pub fn node_by_address(&self, addr: u8) -> Option<&JvsBusNode> {
        if addr == 0 {
            return None;
        }
        (0..self.node_count())
            .map(|i| &self.nodes[i])
            .find(|n| n.address() == Some(addr))
    }

    pub fn node_by_address_mut(&mut self, addr: u8) -> Option<&mut JvsBusNode> {
        if addr == 0 {
            return None;
        }
        let count = self.node_count();
        self.nodes[..count]
            .iter_mut()
            .find(|n| n.address() == Some(addr))
    }

    /// Host-visible analog `SENSE` line level across the daisy-chain.
    #[must_use]
    pub fn sense_level(&self) -> JvsSenseLevel {
        let count = self.node_count();
        if count == 0 {
            return JvsSenseLevel::Open5V;
        }
        for idx in 0..count {
            if self.nodes[idx].sense_out() {
                return JvsSenseLevel::Unaddressed2V5;
            }
        }
        JvsSenseLevel::Addressed0V
    }

    /// Whether any node downstream of `index` (`j > index`) is still unassigned.
    #[must_use]
    pub fn downstream_unassigned_for(&self, index: usize) -> bool {
        let count = self.node_count();
        let mut downstream = index + 1;
        while downstream < count {
            if self.nodes[downstream].sense_out() {
                return true;
            }
            downstream += 1;
        }
        false
    }

    #[must_use]
    pub const fn last_exchange_end(&self) -> u64 {
        self.last_exchange_end
    }

    #[must_use]
    pub const fn timeout_count(&self) -> u32 {
        self.timeout_count
    }

    #[must_use]
    pub const fn checksum_error_count(&self) -> u32 {
        self.checksum_error_count
    }

    /// Reset link addressing and outputs across all attached nodes (e.g. cabinet reboot).
    pub fn reset_all_links(&mut self) {
        let count = self.node_count();
        for idx in 0..count {
            self.nodes[idx].reset_link();
        }
    }

    /// Convenience transaction at timestamp `0` with [`JVS_DEFAULT_TIMEOUT_TICKS`].
    #[must_use]
    pub fn transact(&mut self, wire: &[u8]) -> JvsBusExchange {
        self.transact_timed(0, wire, JVS_DEFAULT_TIMEOUT_TICKS)
    }

    /// Transmit one raw JVS wire frame over the daisy-chain at `now`, enforcing
    /// serial byte duration, `SENSE` gating, checksum error reporting and
    /// per-node stall/timeout budgets.
    #[must_use]
    pub fn transact_timed(&mut self, now: u64, wire: &[u8], timeout_ticks: u64) -> JvsBusExchange {
        self.transact_panel(now, wire, timeout_ticks, None)
    }

    pub(crate) fn transact_panel(
        &mut self,
        now: u64,
        wire: &[u8],
        timeout_ticks: u64,
        panel: Option<&mut Panel>,
    ) -> JvsBusExchange {
        let outbound_ticks = u64::try_from(wire.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(JVS_TICKS_PER_BYTE);
        let wire_end = now.saturating_add(outbound_ticks);

        let packet = match decode_jvs_frame(wire) {
            Ok(pkt) => pkt,
            Err(JvsFrameError::BadChecksum { expected, actual }) => {
                return self.handle_bad_checksum(wire, wire_end, timeout_ticks, expected, actual);
            }
            Err(err) => return JvsBusExchange::FrameError(err),
        };

        if self.node_count == 0 {
            self.last_exchange_end = wire_end;
            return JvsBusExchange::NoResponse {
                complete_at: wire_end,
            };
        }

        if packet.node == JVS_BROADCAST_ADDR {
            self.handle_broadcast(&packet, wire_end, timeout_ticks, panel)
        } else {
            self.handle_addressed(&packet, wire_end, timeout_ticks, panel)
        }
    }

    fn handle_bad_checksum(
        &mut self,
        wire: &[u8],
        wire_end: u64,
        timeout_ticks: u64,
        expected: u8,
        actual: u8,
    ) -> JvsBusExchange {
        let Some(target) = peek_unescaped_node(wire) else {
            return JvsBusExchange::FrameError(JvsFrameError::BadChecksum { expected, actual });
        };
        if target == JVS_BROADCAST_ADDR || target == JVS_HOST_ADDR {
            return JvsBusExchange::FrameError(JvsFrameError::BadChecksum { expected, actual });
        }
        let count = self.node_count();
        let Some(idx) = (0..count).find(|&i| self.nodes[i].address() == Some(target)) else {
            return JvsBusExchange::FrameError(JvsFrameError::BadChecksum { expected, actual });
        };
        let turnaround = self.nodes[idx].turnaround_ticks();
        if self.nodes[idx].is_stalled() || turnaround > timeout_ticks {
            self.timeout_count = self.timeout_count.saturating_add(1);
            let deadline = wire_end.saturating_add(timeout_ticks);
            self.last_exchange_end = deadline;
            return JvsBusExchange::Timeout {
                target_node: target,
                deadline,
            };
        }

        self.checksum_error_count = self.checksum_error_count.saturating_add(1);
        let reply_wire =
            encode_jvs_frame(JVS_HOST_ADDR, &[JVS_STATUS_CHECKSUM_ERR]).unwrap_or_default();
        let reply_ticks = u64::try_from(reply_wire.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(JVS_TICKS_PER_BYTE);
        let complete_at = wire_end
            .saturating_add(turnaround)
            .saturating_add(reply_ticks);
        self.last_exchange_end = complete_at;
        JvsBusExchange::Reply {
            reply_wire,
            responder: target,
            complete_at,
        }
    }

    fn handle_broadcast(
        &mut self,
        packet: &JvsPacket,
        wire_end: u64,
        timeout_ticks: u64,
        mut panel: Option<&mut Panel>,
    ) -> JvsBusExchange {
        let count = self.node_count();
        let data = &packet.payload;
        let mut cursor = 0usize;
        let mut reply_payload: Option<(Vec<u8>, u8, u64)> = None;

        while cursor < data.len() {
            let cmd = data[cursor];
            cursor += 1;
            match cmd {
                JVS_CMD_RESET => {
                    if data.get(cursor) != Some(&JVS_CMD_RESET_ARG) {
                        return self.encode_bus_reply(
                            &[JVS_STATUS_UNKNOWN_CMD],
                            JVS_BROADCAST_ADDR,
                            wire_end,
                            0,
                        );
                    }
                    cursor += 1;
                    let sub_pkt = JvsPacket {
                        node: JVS_BROADCAST_ADDR,
                        payload: vec![JVS_CMD_RESET, JVS_CMD_RESET_ARG],
                    };
                    if let Some(p) = panel.as_deref_mut() {
                        p.reset_link(&mut self.nodes);
                    }
                    for idx in 0..count {
                        let _ = self.nodes[idx].handle_packet(&sub_pkt, false);
                    }
                }
                JVS_CMD_SET_ADDR => {
                    let Some(&new_addr) = data.get(cursor) else {
                        return self.encode_bus_reply(
                            &[JVS_STATUS_OK, JVS_REPORT_PARAM_ERR],
                            JVS_BROADCAST_ADDR,
                            wire_end,
                            0,
                        );
                    };
                    cursor += 1;
                    match self.apply_broadcast_set_addr(new_addr, wire_end, timeout_ticks) {
                        BroadcastSetAddr::Timeout(exchange) => return exchange,
                        BroadcastSetAddr::Claimed(entry) => reply_payload = Some(entry),
                        BroadcastSetAddr::Ignored => {}
                    }
                }
                _ => break,
            }
        }

        if let Some((payload, responder, turnaround)) = reply_payload {
            self.encode_bus_reply(&payload, responder, wire_end, turnaround)
        } else {
            self.last_exchange_end = wire_end;
            JvsBusExchange::NoResponse {
                complete_at: wire_end,
            }
        }
    }

    fn apply_broadcast_set_addr(
        &mut self,
        new_addr: u8,
        wire_end: u64,
        timeout_ticks: u64,
    ) -> BroadcastSetAddr {
        let count = self.node_count();
        let eligible = (0..count).find(|&idx| {
            self.nodes[idx].address().is_none() && !self.downstream_unassigned_for(idx)
        });
        let Some(idx) = eligible else {
            return BroadcastSetAddr::Ignored;
        };

        let turnaround = self.nodes[idx].turnaround_ticks();
        if self.nodes[idx].is_stalled() || turnaround > timeout_ticks {
            self.timeout_count = self.timeout_count.saturating_add(1);
            let deadline = wire_end.saturating_add(timeout_ticks);
            self.last_exchange_end = deadline;
            return BroadcastSetAddr::Timeout(JvsBusExchange::Timeout {
                target_node: JVS_BROADCAST_ADDR,
                deadline,
            });
        }

        if new_addr == JVS_HOST_ADDR
            || new_addr == JVS_BROADCAST_ADDR
            || (0..count).any(|j| self.nodes[j].address() == Some(new_addr))
        {
            return BroadcastSetAddr::Ignored;
        }

        let sub_pkt = JvsPacket {
            node: JVS_BROADCAST_ADDR,
            payload: vec![JVS_CMD_SET_ADDR, new_addr],
        };
        if let Some(payload) = self.nodes[idx].handle_packet(&sub_pkt, false) {
            BroadcastSetAddr::Claimed((payload, new_addr, turnaround))
        } else {
            BroadcastSetAddr::Ignored
        }
    }

    fn encode_bus_reply(
        &mut self,
        payload: &[u8],
        responder: u8,
        wire_end: u64,
        turnaround: u64,
    ) -> JvsBusExchange {
        let Ok(reply_wire) = encode_jvs_frame(JVS_HOST_ADDR, payload) else {
            return JvsBusExchange::FrameError(JvsFrameError::PayloadTooLarge);
        };
        let reply_ticks = u64::try_from(reply_wire.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(JVS_TICKS_PER_BYTE);
        let complete_at = wire_end
            .saturating_add(turnaround)
            .saturating_add(reply_ticks);
        self.last_exchange_end = complete_at;
        JvsBusExchange::Reply {
            reply_wire,
            responder,
            complete_at,
        }
    }

    fn handle_addressed(
        &mut self,
        packet: &JvsPacket,
        wire_end: u64,
        timeout_ticks: u64,
        panel: Option<&mut Panel>,
    ) -> JvsBusExchange {
        let count = self.node_count();
        let Some(idx) = (0..count).find(|&i| self.nodes[i].address() == Some(packet.node)) else {
            self.last_exchange_end = wire_end;
            return JvsBusExchange::NoResponse {
                complete_at: wire_end,
            };
        };

        let turnaround = self.nodes[idx].turnaround_ticks();
        if self.nodes[idx].is_stalled() || turnaround > timeout_ticks {
            self.timeout_count = self.timeout_count.saturating_add(1);
            let deadline = wire_end.saturating_add(timeout_ticks);
            self.last_exchange_end = deadline;
            return JvsBusExchange::Timeout {
                target_node: packet.node,
                deadline,
            };
        }

        let downstream = self.downstream_unassigned_for(idx);
        let Some(payload) =
            self.nodes[idx].handle_panel_packet(packet, downstream, panel.filter(|_| idx == 0))
        else {
            self.last_exchange_end = wire_end;
            return JvsBusExchange::NoResponse {
                complete_at: wire_end,
            };
        };

        let Ok(reply_wire) = encode_jvs_frame(JVS_HOST_ADDR, &payload) else {
            return JvsBusExchange::FrameError(JvsFrameError::PayloadTooLarge);
        };
        let reply_ticks = u64::try_from(reply_wire.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(JVS_TICKS_PER_BYTE);
        let complete_at = wire_end
            .saturating_add(turnaround)
            .saturating_add(reply_ticks);
        self.last_exchange_end = complete_at;
        JvsBusExchange::Reply {
            reply_wire,
            responder: packet.node,
            complete_at,
        }
    }

    #[must_use]
    pub const fn save_state(&self) -> JvsBusState {
        JvsBusState {
            node_count: self.node_count,
            nodes: [self.nodes[0].save_state(), self.nodes[1].save_state()],
            last_exchange_end: self.last_exchange_end,
            timeout_count: self.timeout_count,
            checksum_error_count: self.checksum_error_count,
        }
    }

    /// Validate and restore full JVS bus state without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub const fn load_state(&mut self, state: JvsBusState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.nodes[0].load_state(state.nodes[0]) {
            return Err(err);
        }
        if let Err(err) = self.nodes[1].load_state(state.nodes[1]) {
            return Err(err);
        }
        self.node_count = state.node_count;
        self.last_exchange_end = state.last_exchange_end;
        self.timeout_count = state.timeout_count;
        self.checksum_error_count = state.checksum_error_count;
        Ok(())
    }
}

enum BroadcastSetAddr {
    Ignored,
    Claimed((Vec<u8>, u8, u64)),
    Timeout(JvsBusExchange),
}

fn peek_unescaped_node(wire: &[u8]) -> Option<u8> {
    if wire.first() != Some(&JVS_SYNC) {
        return None;
    }
    let second = *wire.get(1)?;
    if second == JVS_MARK {
        let escaped = *wire.get(2)?;
        if escaped == JVS_MARK - 1 || escaped == JVS_SYNC - 1 {
            Some(escaped + 1)
        } else {
            None
        }
    } else if second == JVS_SYNC {
        None
    } else {
        Some(second)
    }
}
