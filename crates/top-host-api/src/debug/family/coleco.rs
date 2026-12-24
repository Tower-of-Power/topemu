// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the `ColecoVision`: what the main board, the
//! cartridge and the Super Game Module hold outside the processor and the
//! memories.

use crate::{DebugError, Probe};

/// One controller connector.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColecoPortView {
    /// The byte a read would get in the joystick half.
    pub joystick: u8,
    /// The byte a read would get in the keypad half.
    pub keypad: u8,
    /// The pulse of a turning control holds bit 7 high.
    pub pulse: bool,
}

/// The board inside the cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColecoCartridgeBoard {
    Standard,
    MegaCart,
    Activision,
}

/// The bank a cartridge shows at `$C000-$FFFF`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColecoBankView {
    pub bank: u8,
    pub banks: u8,
}

/// Lines to the serial memory of an Activision board, as the board drives
/// them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColecoEepromLines {
    pub clock: bool,
    pub data: bool,
}

/// The cartridge in the slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColecoCartridgeView {
    pub board: ColecoCartridgeBoard,
    /// `None` on a board without banks.
    pub bank: Option<ColecoBankView>,
    /// `None` on a board without those latches. The memory itself may be
    /// absent.
    pub eeprom: Option<ColecoEepromLines>,
}

/// The Super Game Module.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColecoModuleView {
    /// Its RAM answers at `$2000-$7FFF`.
    pub upper_ram: bool,
    /// Its RAM answers at `$0000-$1FFF` in place of the firmware.
    pub firmware_hidden: bool,
    /// Selected register of its sound chip.
    pub sound_register: u8,
    pub sound_registers: [u8; 16],
}

/// The board at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent board lines.
pub struct ColecoBoardView {
    /// The controllers show the keypad half, not the joystick half.
    pub keypad_half: bool,
    /// The video chip asserts the non-maskable interrupt line.
    pub video_interrupt: bool,
    /// A turning control asserts the maskable interrupt line.
    pub controller_interrupt: bool,
    /// The reset line is active.
    pub reset: bool,
    pub ports: [ColecoPortView; 2],
    /// `None` with an empty slot.
    pub cartridge: Option<ColecoCartridgeView>,
    /// `None` without the module.
    pub module: Option<ColecoModuleView>,
}

/// Debugger methods of the `ColecoVision`.
pub trait ColecoProbeExt: Probe {
    /// The board, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no board to show.
    fn coleco_board(&self) -> Result<ColecoBoardView, DebugError>;
}

/// Debugger commands of the `ColecoVision`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ColecoCommand {}

impl ColecoCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn ColecoProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
