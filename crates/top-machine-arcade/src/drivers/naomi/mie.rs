// SPDX-License-Identifier: MPL-2.0
//! The `315-6146` MIE on Maple port 0, with one Type 1 `837-13551` JVS I/O
//! board and the cabinet controls wired to it.
//!
//! [`MieController`] runs the program of the part on its own Z80 clock. This
//! module joins it to the Holly Maple host and keeps it at the time of the
//! driver. The [parent module](super) has the position in the schedule.

use top_arcade::{CabinetInput, CabinetSwitches, PlayerInput};
use top_arcade_naomi::{
    io::{
        ANALOG_CENTER, BoardEeprom, CABINET_COIN1, CABINET_COIN2, CABINET_SERVICE, CABINET_TEST,
        CABINET_TILT, JvsIoNode, PLAYER_DOWN, PLAYER_LEFT, PLAYER_PUSH1, PLAYER_PUSH2,
        PLAYER_PUSH3, PLAYER_PUSH4, PLAYER_PUSH5, PLAYER_PUSH6, PLAYER_RIGHT, PLAYER_START,
        PLAYER_UP,
    },
    jvs::{JvsBus, JvsNodeProfile},
    mie::{MIE_Z80_TICKS_PER_T, MieConfig, MieController, MieControllerState, Z80State},
};
use top_holly::maple::{MapleEndpoint, MapleReplyPoll, Pattern};
use top_state::{MemBlock, Pod, StateError};

/// The part as the motherboard wires it, with the 32 KiB SRAM on its bus.
const fn board_config(sw1_bits: u8) -> MieConfig {
    MieConfig::standard(sw1_bits).with_external_ram(true)
}

/// Path `[8, 0, 1, 0]` (`ANMM`): the MIE with its ×8 EEPROM pins and the JVS
/// board, and the controls the player holds. The Z80 of the MIE is the
/// instance `[8, 0, 2, 0]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieScalars {
    #[id(1)]
    pub controller: MieControllerState,
    #[id(2)]
    pub held_input: CabinetInput,
}

impl MieScalars {
    /// Validate the controller against its `cpu`, the board straps, the cut
    /// and the controls held at the cut.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if one of them disagrees or the
    /// controller state is invalid.
    pub fn validate(&self, cpu: &Z80State, sw1_bits: u8, tick: u64) -> Result<(), StateError> {
        self.controller.validate(cpu)?;
        let hardware = &self.controller.hardware;
        let node = &hardware.jvs_bus.nodes[0];
        let switches = map_switches_to_jvs(self.held_input.switches);
        if !self.held_input.valid()
            || hardware.config != board_config(sw1_bits)
            || self.controller.z80_clock != tick.div_ceil(MIE_Z80_TICKS_PER_T)
            || hardware.jvs_bus.node_count != 1
            || node.profile != JvsNodeProfile::Type1Standard
            || node.io.players != map_players(&self.held_input)
            || node.io.switches != switches
            || hardware.cabinet_switches != switches
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

const fn map_player_to_jvs(player: PlayerInput) -> u16 {
    let b = player.bits;
    let mut out = 0u16;
    if b & PlayerInput::START != 0 {
        out |= PLAYER_START;
    }
    if b & PlayerInput::UP != 0 {
        out |= PLAYER_UP;
    }
    if b & PlayerInput::DOWN != 0 {
        out |= PLAYER_DOWN;
    }
    if b & PlayerInput::LEFT != 0 {
        out |= PLAYER_LEFT;
    }
    if b & PlayerInput::RIGHT != 0 {
        out |= PLAYER_RIGHT;
    }
    if b & (1 << 4) != 0 {
        out |= PLAYER_PUSH1;
    }
    if b & (1 << 5) != 0 {
        out |= PLAYER_PUSH2;
    }
    if b & (1 << 6) != 0 {
        out |= PLAYER_PUSH3;
    }
    if b & (1 << 7) != 0 {
        out |= PLAYER_PUSH4;
    }
    if b & (1 << 8) != 0 {
        out |= PLAYER_PUSH5;
    }
    if b & (1 << 9) != 0 {
        out |= PLAYER_PUSH6;
    }
    out
}

/// The Type 1 board has inputs for two players.
const fn map_players(held: &CabinetInput) -> [u16; 2] {
    [
        map_player_to_jvs(held.players[0]),
        map_player_to_jvs(held.players[1]),
    ]
}

const fn map_switches_to_jvs(switches: CabinetSwitches) -> u8 {
    let b = switches.bits;
    let mut out = 0u8;
    if b & CabinetSwitches::TEST != 0 {
        out |= CABINET_TEST;
    }
    if b & CabinetSwitches::TILT != 0 {
        out |= CABINET_TILT;
    }
    if b & CabinetSwitches::COIN1 != 0 {
        out |= CABINET_COIN1;
    }
    if b & CabinetSwitches::COIN2 != 0 {
        out |= CABINET_COIN2;
    }
    if b & CabinetSwitches::SERVICE1 != 0 {
        out |= CABINET_SERVICE;
    }
    out
}

/// The MIE as the Holly Maple host sees it: a device on port 0.
pub struct NaomiMie {
    controller: MieController,
    held_input: CabinetInput,
}

impl NaomiMie {
    /// Fit the MIE with its `program`, its ×8 `eeprom` and one Type 1 board.
    ///
    /// # Errors
    /// Returns [`StateError::Identity`] if the program does not fit its ROM.
    pub fn new(sw1_bits: u8, program: &[u8], eeprom: BoardEeprom) -> Result<Self, StateError> {
        let controller = MieController::new(
            board_config(sw1_bits),
            program,
            eeprom,
            JvsBus::single_type1(),
        )
        .map_err(|_| StateError::Identity)?;
        Ok(Self {
            controller,
            held_input: CabinetInput::IDLE,
        })
    }

    /// The JVS I/O board.
    #[must_use]
    pub fn jvs(&self) -> Option<&JvsIoNode> {
        let bus = self.controller.hardware().jvs_bus();
        bus.node(0).map(top_arcade_naomi::jvs::JvsBusNode::io)
    }

    /// The ×8 EEPROM on the MIE pins.
    #[must_use]
    pub const fn eeprom(&self) -> &BoardEeprom {
        self.controller.hardware().eeprom()
    }

    #[must_use]
    pub const fn held_input(&self) -> CabinetInput {
        self.held_input
    }

    /// Put the held controls on the JVS board and on the MIE panel pins.
    pub fn set_inputs(&mut self, held: CabinetInput) {
        self.held_input = held;
        let players = map_players(&held);
        let switches = map_switches_to_jvs(held.switches);
        let hardware = self.controller.hardware_mut();
        hardware.set_cabinet_signals(switches, [ANALOG_CENTER; 8]);
        if let Some(node) = hardware.jvs_bus_mut().node_mut(0) {
            let analog = node.io().state().analog;
            let accepted = node.set_inputs(players, switches, analog);
            debug_assert!(accepted.is_ok(), "mapped inputs");
        }
    }

    /// Run every T-state that starts before `now`.
    pub fn run_until(&mut self, now: u64) {
        self.controller.run_until_arcade(now);
    }

    pub fn reset(&mut self) {
        self.controller.reset();
    }

    #[must_use]
    pub fn save_state(&self) -> MieScalars {
        MieScalars {
            controller: self.controller.save_state(),
            held_input: self.held_input,
        }
    }

    /// The Z80 of the MIE at the same cut as [`Self::save_state`].
    #[must_use]
    pub fn save_cpu(&self) -> Z80State {
        self.controller.save_cpu()
    }

    /// Restore a state that [`MieScalars::validate`] accepted.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on an invalid controller state.
    pub fn load_state(&mut self, state: &MieScalars, cpu: &Z80State) -> Result<(), StateError> {
        self.controller.load_state(&state.controller, cpu)?;
        self.held_input = state.held_input;
        Ok(())
    }

    /// Visit the ×8 EEPROM, the internal RAM and the external RAM.
    pub fn visit_blocks(&self, visit: impl FnMut(&MemBlock)) {
        self.controller.visit_blocks(visit);
    }

    /// Mutably visit the ×8 EEPROM, the internal RAM and the external RAM.
    pub fn visit_blocks_mut(&mut self, visit: impl FnMut(&mut MemBlock)) {
        self.controller.visit_blocks_mut(visit);
    }
}

impl MapleEndpoint for NaomiMie {
    fn submit_frame(&mut self, port: u8, words: &[u32], now: u64) {
        if port == 0 {
            self.run_until(now);
            let accepted = self.controller.host_submit_maple(words);
            debug_assert!(accepted.is_ok(), "the host sends 1 to 256 words");
        }
    }

    fn poll_reply(&mut self, port: u8, now: u64, out: &mut [u32]) -> MapleReplyPoll {
        if port != 0 {
            return MapleReplyPoll::Silent;
        }
        self.run_until(now);
        let Some(reply) = self.controller.take_host_maple_reply() else {
            return MapleReplyPoll::Pending {
                retry_at: Some(self.controller.earliest_reply_at()),
            };
        };
        let words = reply.len().min(out.len());
        out[..words].copy_from_slice(&reply[..words]);
        MapleReplyPoll::Chunk {
            words,
            is_final: true,
        }
    }

    fn line_pattern(&mut self, port: u8, pattern: Pattern, now: u64) {
        if port == 0 && pattern == Pattern::Reset {
            self.run_until(now);
            self.controller.host_maple_reset();
        }
    }
}
