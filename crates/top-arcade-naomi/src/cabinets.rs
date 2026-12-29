// SPDX-License-Identifier: MPL-2.0
//! Sega NAOMI 837-13844 and specialist cabinet attachments.
//!
//! # Used in
//! Type 2 panels, 837-13551-92 with 837-13938, driving, gun, mahjong,
//! touch, card, keyboard, output and hopper fixtures.
//!
//! # Overview and port map
//! JVS 10/14 identify functions, 20/22/23/25 read switches, analog,
//! encoders and screen position. 32/38 drive outputs. SCIF touch,
//! card enquiry, Maple keys and drive replies use independent ports.
//!
//! # Behaviour and quirks
//! 1. Type 2 has two 12-bit rows, eight axes and 22 outputs. Encoders
//!    are optional. A separate rotary node claims its own address \[1].
//! 2. Mahjong outputs 4..8 select rows. Returns are start, directions
//!    and push 1. A gun position is a one-based channel with X then Y,
//!    high bytes first \[1]\[2]. The fixture uses zero for invalid aim.
//! 3. Card ACK precedes completion and enquiry. Three 69-byte tracks
//!    survive reset. Touch reports two 10-bit pairs with additive check
//!    and a first-contact flag \[3]. Confidence: single-source.
//! 4. Attachment combinations, panel polarity, gear buttons, encoder load,
//!    hopper pulses and report cuts are synthetic test wiring \[4]. No
//!    physical motor, mechanical timing or vendor firmware is assumed.
//!
//! # Known unknowns
//! U-5861 covers sense timing. U-5862 covers optical and touch sampling.
//!
//! # References
//! - \[1] MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomi.cpp:902-945,993-1035,1093-1126,1174-1194,3116-3172`.
//! - \[2] Flycast `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`,
//!   `core/hw/maple/maple_jvs.cpp:317-329,2212-2218,2456-2473`.
//! - \[3] Same revision, `core/hw/naomi/touchscreen.cpp:53-60,100-143`,
//!   `core/hw/naomi/card_reader.cpp:94-124,221-358`.
//! - \[4] `docs/research/naomi/README.md:444-488`, `plan.md:180-190,398-412`.

use crate::{
    io::{
        ANALOG_CENTER, JVS_CMD_FEATURES, JVS_CMD_IO_IDENT, JVS_CMD_READ_ROTARY,
        JVS_CMD_READ_SCREEN_POS, JVS_CMD_READ_SWITCHES, JVS_CMD_RESET, JVS_CMD_RESET_ARG,
        JVS_CMD_WRITE_GPO, JVS_CMD_WRITE_GPO_BIT, JVS_MAX_PAYLOAD, JVS_REPORT_OK,
        JVS_REPORT_PARAM_ERR, PLAYER_PUSH1, PLAYER_PUSH2, TYPE1_ANALOG_BITS,
    },
    jvs::{JvsBus, JvsBusExchange, JvsBusNode, JvsBusState, JvsNodeProfile, JvsSenseLevel},
};
use alloc::{boxed::Box, vec::Vec};
use top_state::StateError;

mod peripherals;
pub use peripherals::{
    CardCommand, CardPosition, CardReader, CardReply, DriveBoard, Hopper, Keyboard, TRACK_BYTES,
    Touch, TouchPort,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Attachment {
    Type1,
    Type2,
    Encoders,
    RotaryNode,
    WheelPedals,
    DriveBoard,
    GunSense,
    Matrix,
    SerialTouch,
    CardReader,
    MapleKeyboard,
    OutputBoard,
    SingleHopper,
    DualHopper,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Type2,
    Rotary,
    Driving,
    Gun,
    Mahjong,
    Touch,
    Card,
    Keyboard,
    Outputs,
    Hopper,
    DualHopper,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CabinetError {
    Missing(Attachment),
    Unexpected(Attachment),
    WrongPanel,
    InvalidInput,
    Busy,
    Idle,
}

impl Profile {
    /// Required sockets for this particular fixture, including optional
    /// boards enabled by its DIP configuration.
    #[must_use]
    pub const fn required(self) -> &'static [Attachment] {
        use Attachment as A;
        match self {
            Self::Type2 => &[A::Type2, A::Encoders],
            Self::Rotary => &[A::Type1, A::RotaryNode],
            Self::Driving => &[A::Type2, A::WheelPedals, A::DriveBoard],
            Self::Gun => &[A::Type2, A::GunSense],
            Self::Mahjong => &[A::Type2, A::Matrix],
            Self::Touch => &[A::Type2, A::SerialTouch],
            Self::Card => &[A::Type1, A::CardReader],
            Self::Keyboard => &[A::Type1, A::MapleKeyboard],
            Self::Outputs => &[A::Type2, A::OutputBoard],
            Self::Hopper => &[A::Type2, A::SingleHopper],
            Self::DualHopper => &[A::Type2, A::DualHopper],
        }
    }

    fn bus(self) -> JvsBus {
        if self == Self::Rotary {
            JvsBus::two_node_chain(JvsNodeProfile::Type1Standard, JvsNodeProfile::Type1Rotary)
        } else {
            JvsBus::single_type1()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gear {
    Neutral,
    Low,
    High,
    Reverse,
}

#[derive(Clone, Default)]
pub(crate) struct Panel {
    encoders: bool,
    gun: bool,
    matrix: Option<[u8; 5]>,
    aim: [Option<(u16, u16)>; 2],
    outputs: [u8; 3],
}

impl Panel {
    fn new(profile: Profile) -> Option<Self> {
        profile
            .required()
            .contains(&Attachment::Type2)
            .then_some(Self {
                encoders: profile == Profile::Type2,
                gun: profile == Profile::Gun,
                matrix: (profile == Profile::Mahjong).then_some([0; 5]),
                ..Self::default()
            })
    }

    pub(crate) fn reset_link(&mut self, nodes: &mut [JvsBusNode]) {
        self.outputs = [0; 3];
        for node in nodes {
            node.set_rotary([0; 2]);
        }
    }

    fn scan(&self, node: &mut JvsBusNode) {
        if let Some(rows) = self.matrix {
            let mut columns = 0;
            for (row, keys) in rows.iter().enumerate() {
                if self.outputs[0] & (0x10 >> row) != 0 {
                    columns |= *keys;
                }
            }
            // Skip the service line between START and UP.
            let switches = u16::from((columns & 1) | ((columns & 0x3e) << 1));
            let io = node.io().save_state();
            let _ = node.set_inputs([switches, 0], io.switches, io.analog);
        }
    }

    fn features(&self, reply: &mut Vec<u8>) {
        reply.extend_from_slice(&[
            JVS_REPORT_OK,
            1,
            2,
            12,
            0,
            2,
            2,
            0,
            0,
            3,
            8,
            TYPE1_ANALOG_BITS,
            0,
        ]);
        if self.encoders {
            reply.extend_from_slice(&[4, 2, 0, 0]);
        }
        if self.gun {
            reply.extend_from_slice(&[6, 16, 16, 2]);
        }
        reply.extend_from_slice(&[0x12, 22, 0, 0, 0]);
    }

    fn write_outputs(&mut self, args: &[u8], bit: bool) -> bool {
        if bit {
            let &[index @ 1..=22, level] = args else {
                return false;
            };
            let pos = usize::from(index - 1);
            let mask = 0x80 >> (pos % 8);
            let byte = &mut self.outputs[pos / 8];
            if level == 0 {
                *byte &= !mask;
            } else {
                *byte |= mask;
            }
        } else {
            let Some((&count, bytes)) = args.split_first() else {
                return false;
            };
            if bytes.len() != usize::from(count) || count > 3 {
                return false;
            }
            self.outputs[..bytes.len()].copy_from_slice(bytes);
            self.outputs[2] &= 0xfc;
        }
        true
    }

    pub(crate) fn command(
        &mut self,
        node: &mut JvsBusNode,
        cmd: u8,
        data: &[u8],
        cursor: &mut usize,
        reply: &mut Vec<u8>,
    ) -> bool {
        match cmd {
            JVS_CMD_IO_IDENT => {
                reply.push(JVS_REPORT_OK);
                reply.extend_from_slice(b"SEGA 837-13844\0");
            }
            JVS_CMD_FEATURES => self.features(reply),
            JVS_CMD_READ_SWITCHES => {
                self.scan(node);
                return false;
            }
            JVS_CMD_RESET if data.get(*cursor) == Some(&JVS_CMD_RESET_ARG) => {
                self.reset_link(core::slice::from_mut(node));
                return false;
            }
            JVS_CMD_READ_SCREEN_POS if self.gun => {
                if let Some(channel @ 1..=2) = data.get(*cursor).copied() {
                    let (x, y) = self.aim[usize::from(channel - 1)].unwrap_or_default();
                    reply.push(JVS_REPORT_OK);
                    reply.extend_from_slice(&x.to_be_bytes());
                    reply.extend_from_slice(&y.to_be_bytes());
                } else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                }
                *cursor = (*cursor + 1).min(data.len());
            }
            JVS_CMD_READ_ROTARY if self.encoders => {
                if let Some(count @ 1..=2) = data.get(*cursor).copied() {
                    reply.push(JVS_REPORT_OK);
                    for value in &node.rotary()[..usize::from(count)] {
                        reply.extend_from_slice(&value.to_be_bytes());
                    }
                } else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                }
                *cursor = (*cursor + 1).min(data.len());
            }
            JVS_CMD_WRITE_GPO | JVS_CMD_WRITE_GPO_BIT => {
                let bit = cmd == JVS_CMD_WRITE_GPO_BIT;
                let len = if bit {
                    2
                } else {
                    1 + usize::from(data.get(*cursor).copied().unwrap_or(0))
                };
                let end = (*cursor + len).min(data.len());
                let ok = self.write_outputs(&data[*cursor..end], bit);
                *cursor = end;
                reply.push(if ok {
                    JVS_REPORT_OK
                } else {
                    JVS_REPORT_PARAM_ERR
                });
            }
            _ => return false,
        }
        true
    }
}

#[derive(Clone)]
enum Peripheral {
    None,
    Drive(DriveBoard),
    Touch(TouchPort),
    Card(Box<CardReader>),
    Keys(Keyboard),
    Hopper(Hopper),
}

impl Peripheral {
    fn valid(&self, profile: Profile) -> bool {
        match self {
            Self::Touch(port) => port.valid(),
            Self::Card(reader) => reader.valid(),
            Self::Hopper(hopper) => hopper.valid(profile == Profile::DualHopper),
            Self::Drive(_) | Self::Keys(_) | Self::None => true,
        }
    }

    fn new(profile: Profile) -> Self {
        match profile {
            Profile::Driving => Self::Drive(DriveBoard::default()),
            Profile::Touch => Self::Touch(TouchPort::default()),
            Profile::Card => Self::Card(Box::default()),
            Profile::Keyboard => Self::Keys(Keyboard::default()),
            Profile::Hopper | Profile::DualHopper => {
                Self::Hopper(Hopper::new(profile == Profile::DualHopper))
            }
            _ => Self::None,
        }
    }
}

// Even destination, length and checksum can need two wire bytes each.
const MAX_WIRE: usize = 1 + 2 * (JVS_MAX_PAYLOAD + 3);

/// In-memory continuation of the bus and fitted peripheral. Kept separate
/// from the original MIE/JVS machine chunk.
#[derive(Clone)]
pub struct CabinetCheckpoint {
    profile: Profile,
    bus: JvsBusState,
    panel: Option<Panel>,
    peripheral: Peripheral,
    wire: Vec<u8>,
}

pub struct Cabinet {
    profile: Profile,
    bus: JvsBus,
    panel: Option<Panel>,
    peripheral: Peripheral,
    wire: Vec<u8>,
}

impl Cabinet {
    /// # Errors
    /// Requires exactly one of each declared attachment, in any order.
    pub fn new(profile: Profile, fitted: &[Attachment]) -> Result<Self, CabinetError> {
        for (index, &part) in fitted.iter().enumerate() {
            if !profile.required().contains(&part) || fitted[..index].contains(&part) {
                return Err(CabinetError::Unexpected(part));
            }
        }
        for &part in profile.required() {
            if !fitted.contains(&part) {
                return Err(CabinetError::Missing(part));
            }
        }
        Ok(Self {
            profile,
            bus: profile.bus(),
            panel: Panel::new(profile),
            peripheral: Peripheral::new(profile),
            wire: Vec::new(),
        })
    }

    #[must_use]
    pub fn sense(&self) -> JvsSenseLevel {
        self.bus.sense_level()
    }

    /// Append a fragment of a JVS request, including wire escapes.
    /// No command takes effect until the complete frame is checked.
    ///
    /// # Errors
    /// An oversized frame is discarded without dispatch.
    pub fn receive(&mut self, fragment: &[u8]) -> Result<(), CabinetError> {
        if fragment.len() > MAX_WIRE - self.wire.len() {
            self.wire.clear();
            return Err(CabinetError::InvalidInput);
        }
        self.wire.extend_from_slice(fragment);
        Ok(())
    }

    /// End the request, timing the exchange from the first byte.
    #[must_use]
    pub fn finish_frame(&mut self, started_at: u64, timeout: u64) -> JvsBusExchange {
        let exchange =
            self.bus
                .transact_panel(started_at, &self.wire, timeout, self.panel.as_mut());
        self.wire.clear();
        exchange
    }

    #[must_use]
    pub fn outputs(&self) -> [u8; 3] {
        self.panel.as_ref().map_or_else(
            || [self.bus.node(0).map_or(0, JvsBusNode::outputs), 0, 0],
            |p| p.outputs,
        )
    }

    fn node(&mut self, index: usize) -> Result<&mut JvsBusNode, CabinetError> {
        self.bus.node_mut(index).ok_or(CabinetError::WrongPanel)
    }

    /// # Errors
    /// Rejects unconnected switch lines or malformed cabinet bits.
    pub fn inputs(
        &mut self,
        players: [u16; 2],
        switches: u8,
        analog: [u16; 8],
    ) -> Result<(), CabinetError> {
        if self.panel.is_some() && players.iter().any(|&p| p > 0xfff) {
            return Err(CabinetError::InvalidInput);
        }
        self.node(0)?
            .set_inputs(players, switches, analog)
            .map_err(|_| CabinetError::InvalidInput)
    }

    /// # Errors
    /// Requires a connected encoder and channel 0 or 1.
    pub fn rotate(&mut self, channel: usize, delta: i16) -> Result<(), CabinetError> {
        let idx = match self.profile {
            Profile::Type2 => 0,
            Profile::Rotary => 1,
            _ => return Err(CabinetError::WrongPanel),
        };
        if channel >= 2 {
            return Err(CabinetError::InvalidInput);
        }
        self.node(idx)?.add_rotary_delta(channel, delta);
        Ok(())
    }

    /// # Errors
    /// Requires a wheel, shifter and drive board.
    pub fn drive(
        &mut self,
        wheel: u16,
        gas: u16,
        brake: u16,
        gear: Gear,
    ) -> Result<(), CabinetError> {
        if self.profile != Profile::Driving {
            return Err(CabinetError::WrongPanel);
        }
        let mut axes = [ANALOG_CENTER; 8];
        axes[..3].copy_from_slice(&[wheel, gas, brake]);
        let shift = match gear {
            Gear::Neutral => 0,
            Gear::Low => PLAYER_PUSH1,
            Gear::High => PLAYER_PUSH2,
            Gear::Reverse => PLAYER_PUSH1 | PLAYER_PUSH2,
        };
        let switches = self.node(0)?.io().state().switches;
        self.inputs([shift, 0], switches, axes)
    }

    /// # Errors
    /// Requires a gun panel and a zero-based player index in range.
    pub fn aim(
        &mut self,
        player: usize,
        position: Option<(u16, u16)>,
        trigger: bool,
        reload: bool,
    ) -> Result<(), CabinetError> {
        if self.profile != Profile::Gun {
            return Err(CabinetError::WrongPanel);
        }
        if player >= 2 {
            return Err(CabinetError::InvalidInput);
        }
        let panel = self.panel.as_mut().ok_or(CabinetError::WrongPanel)?;
        panel.aim[player] = if reload { None } else { position };
        let mut io = self.node(0)?.io().save_state();
        io.players[player] &= !(PLAYER_PUSH1 | PLAYER_PUSH2);
        if trigger {
            io.players[player] |= PLAYER_PUSH1;
        }
        if reload {
            io.players[player] |= PLAYER_PUSH2;
        }
        self.inputs(io.players, io.switches, io.analog)
    }

    /// # Errors
    /// Requires five matrix rows of six columns.
    pub fn matrix(&mut self, rows: [u8; 5]) -> Result<(), CabinetError> {
        if self.profile != Profile::Mahjong {
            return Err(CabinetError::WrongPanel);
        }
        if rows.iter().any(|&row| row > 63) {
            return Err(CabinetError::InvalidInput);
        }
        self.panel.as_mut().ok_or(CabinetError::WrongPanel)?.matrix = Some(rows);
        Ok(())
    }

    pub fn force_feedback(&mut self) -> Option<&mut DriveBoard> {
        if let Peripheral::Drive(board) = &mut self.peripheral {
            Some(board)
        } else {
            None
        }
    }

    pub fn touch(&mut self) -> Option<&mut TouchPort> {
        if let Peripheral::Touch(port) = &mut self.peripheral {
            Some(port)
        } else {
            None
        }
    }

    pub fn card(&mut self) -> Option<&mut CardReader> {
        if let Peripheral::Card(reader) = &mut self.peripheral {
            Some(reader)
        } else {
            None
        }
    }

    pub fn keyboard(&mut self) -> Option<&mut Keyboard> {
        if let Peripheral::Keys(keys) = &mut self.peripheral {
            Some(keys)
        } else {
            None
        }
    }

    pub fn hopper(&mut self) -> Option<&mut Hopper> {
        if let Peripheral::Hopper(hopper) = &mut self.peripheral {
            Some(hopper)
        } else {
            None
        }
    }

    /// Sample the two high output bits at a mechanical cut.
    ///
    /// # Errors
    /// Requires a fitted payout board.
    pub fn payout(&mut self) -> Result<[bool; 2], CabinetError> {
        let signals = self.outputs()[0];
        let hopper = self.hopper().ok_or(CabinetError::WrongPanel)?;
        Ok(hopper.step(signals))
    }

    pub fn reset(&mut self) {
        let mut bus = self.profile.bus();
        for index in 0..bus.node_count() {
            if let (Some(old), Some(new)) = (self.bus.node(index), bus.node_mut(index)) {
                let mut state = old.io().save_state();
                state.address = 0;
                state.outputs = 0;
                state.players = [0; 2];
                state.analog = [ANALOG_CENTER; 8];
                let _ = new.io_mut().load_state(state);
            }
        }
        self.wire.clear();
        self.bus = bus;
        self.panel = Panel::new(self.profile);
        match &mut self.peripheral {
            Peripheral::Card(reader) => reader.reset(),
            Peripheral::Hopper(hopper) => hopper.reset(),
            _ => self.peripheral = Peripheral::new(self.profile),
        }
    }

    #[must_use]
    pub fn save_state(&self) -> CabinetCheckpoint {
        CabinetCheckpoint {
            profile: self.profile,
            bus: self.bus.save_state(),
            panel: self.panel.clone(),
            peripheral: self.peripheral.clone(),
            wire: self.wire.clone(),
        }
    }

    /// # Errors
    /// Validates cabinet identity, topology, I/O and active peripheral
    /// before replacing any live state.
    pub fn load_state(&mut self, cut: &CabinetCheckpoint) -> Result<(), StateError> {
        let expected = self.profile.bus().save_state();
        if cut.wire.len() > MAX_WIRE
            || self.profile != cut.profile
            || cut.bus.node_count != expected.node_count
            || cut
                .bus
                .nodes
                .iter()
                .zip(expected.nodes)
                .any(|(a, b)| a.profile != b.profile)
            || !cut.peripheral.valid(self.profile)
            || self.panel.is_some() != cut.panel.is_some()
            || core::mem::discriminant(&self.peripheral) != core::mem::discriminant(&cut.peripheral)
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(panel) = &cut.panel {
            if panel.outputs[2] & 3 != 0
                || cut.bus.nodes[0].io.players.iter().any(|&p| p > 0xfff)
                || panel
                    .matrix
                    .is_some_and(|rows| rows.iter().any(|&keys| keys > 63))
                || (!panel.gun && panel.aim != [None; 2])
                || panel.gun != (self.profile == Profile::Gun)
                || panel.encoders != (self.profile == Profile::Type2)
                || panel.matrix.is_some() != (self.profile == Profile::Mahjong)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        self.bus.load_state(cut.bus)?;
        self.wire.clone_from(&cut.wire);
        self.panel.clone_from(&cut.panel);
        self.peripheral.clone_from(&cut.peripheral);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Cabinet, Peripheral, Profile, StateError};

    #[test]
    fn reject_invalid_packet_cursor_before_applying_the_bus() {
        let mut cab = Cabinet::new(Profile::Touch, Profile::Touch.required()).unwrap();
        let mut cut = cab.save_state();
        cut.bus.nodes[0].io.address = 4;
        let Peripheral::Touch(port) = &mut cut.peripheral else {
            unreachable!()
        };
        port.invalidate();
        assert_eq!(cab.load_state(&cut), Err(StateError::InvalidScalar));
        assert_eq!(cab.save_state().bus.nodes[0].io.address, 0);
    }
}
