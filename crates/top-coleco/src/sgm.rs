// SPDX-License-Identifier: MPL-2.0
//! Super Game Module: 32 KiB of RAM and an AY-3-8910 on the expansion
//! connector.
//!
//! # Used in
//!
//! The `ColecoVision` expansion connector. Homebrew cartridges written for the
//! module do not run without it.
//!
//! # Overview
//!
//! The module adds 32 KiB of RAM that can replace the console's 1 KiB and,
//! separately, its firmware ROM, and a second sound chip that plays together
//! with the console's SN76489AN. It decodes ports below `$80`, which the
//! console leaves alone. \[1]\[2]
//!
//! # Register / port map
//!
//! ```text
//! Port | Access | Function
//! $50  | write  | AY-3-8910 register select
//! $51  | write  | AY-3-8910 data write
//! $52  | read   | AY-3-8910 data read
//! $53  | write  | bit 0 = 1: module RAM at $2000-$7FFF (console RAM hidden)
//! $7F  | write  | bit 1 = 0: module RAM at $0000-$1FFF (firmware hidden)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. After power-on the upper RAM is off and the firmware is visible, so
//!    the console behaves as if nothing were plugged in. \[1]
//!    (`single-source`; the reset value of the `$7F` latch is U-4005.) The
//!    board gives the reset signal of the expansion connector the same
//!    effect.
//! 2. Software is told to write only `$0F` (firmware) or `$0D` (RAM) to
//!    `$7F`, for compatibility with the ADAM, where the other bits of that
//!    port do other things. This module looks at bit 1 only. \[1]
//! 3. The two RAM areas are one 32 KiB memory addressed by the CPU address,
//!    so the area at `$0000–1FFF` is the first quarter of it. \[1] gives the
//!    total and the two ranges (`single-source`).
//! 4. Detection sequence used by software: look for RAM at `$2000–5FFF`
//!    first (RAM there without enabling means an ADAM); if none, write `$01`
//!    to `$53` and look again. \[1]
//! 5. The sound chip decodes three ports: select, write and read. \[2]
//!    (`consensus`.) Its clock and its level against the SN76489AN are not
//!    documented in what was read (U-4002).
//! 6. Whether the ports are fully decoded, whether the latches read back and
//!    whether RAM contents survive a disable are U-4005. This module matches
//!    the five port numbers exactly and keeps RAM contents.
//!
//! # Known unknowns
//!
//! - U-4002 — clock input and mix level of the module's sound chip.
//! - U-4005 — latch reset values, read-back, port mirrors, RAM persistence.
//!
//! # References
//!
//! 1. Opcode Games' programming notes for the Super Game Module, as relayed
//!    at <https://colecovision.dk/sem.htm>.
//! 2. RC2014 `MegaCart`-compatible board notes
//!    (<https://github.com/ezod/rc2014-cv-megacart-ram>) and `AtariAge`
//!    forum topic 203851 (sound chip ports).

use top_state::{MemBlock, MemClass, MemId, file::PowerOn, pod_struct};

/// Port that selects the sound chip register.
pub const AY_SELECT_PORT: u8 = 0x50;
/// Port that writes the selected sound chip register.
pub const AY_WRITE_PORT: u8 = 0x51;
/// Port that reads the selected sound chip register.
pub const AY_READ_PORT: u8 = 0x52;
/// Port whose bit 0 enables the RAM at `$2000–7FFF`.
pub const RAM_ENABLE_PORT: u8 = 0x53;
/// Port whose bit 1 keeps the firmware at `$0000–1FFF`.
pub const FIRMWARE_SELECT_PORT: u8 = 0x7f;
/// Bytes of RAM in the module.
pub const RAM_LEN: usize = 0x8000;
/// First address of the RAM area enabled through [`RAM_ENABLE_PORT`].
pub const UPPER_RAM_BASE: u16 = 0x2000;
/// Value software writes to [`FIRMWARE_SELECT_PORT`] to show the firmware.
pub const FIRMWARE_VISIBLE: u8 = 0x0f;
/// Value software writes to [`FIRMWARE_SELECT_PORT`] to show RAM instead.
pub const FIRMWARE_HIDDEN: u8 = 0x0d;

const RAM_MASK: usize = RAM_LEN - 1;
const _: () = assert!(RAM_LEN.is_power_of_two());

/// The two mapping latches of the module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgmState {
    upper_ram: bool,
    firmware_hidden: bool,
}

impl Default for SgmState {
    fn default() -> Self {
        Self::POWER_ON
    }
}

pod_struct!(SgmState {
    1 => upper_ram: bool,
    2 => firmware_hidden: bool,
});

impl SgmState {
    /// Upper RAM off and firmware visible (note 1; the second is U-4005).
    pub const POWER_ON: Self = Self {
        upper_ram: false,
        firmware_hidden: false,
    };

    /// Whether module RAM answers at `$2000–7FFF`.
    #[must_use]
    pub const fn upper_ram(self) -> bool {
        self.upper_ram
    }

    /// Whether module RAM answers at `$0000–1FFF` in place of the firmware.
    #[must_use]
    pub const fn firmware_hidden(self) -> bool {
        self.firmware_hidden
    }
}

/// What a port write asks of the machine that owns the sound chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgmWrite {
    /// Select a sound chip register.
    AySelect(u8),
    /// Write the selected sound chip register.
    AyData(u8),
    /// A mapping latch changed; the next bus access sees the new map.
    Mapping,
}

/// The module: latches and RAM. The sound chip lives in the machine crate.
pub struct SuperGameModule {
    state: SgmState,
    ram: MemBlock,
}

impl SuperGameModule {
    /// Power the module on with both latches clear and RAM filled from the
    /// durable power-on seed.
    #[must_use]
    pub fn new(power: PowerOn, ram_id: MemId) -> Self {
        let mut ram = MemBlock::new(ram_id, MemClass::Volatile, RAM_LEN);
        for offset in 0..RAM_LEN {
            let byte = power.byte(ram_id.path, 0, u16::from(ram_id.key), offset as u64);
            let written = ram.set(offset, byte);
            debug_assert!(written);
        }
        Self {
            state: SgmState::POWER_ON,
            ram,
        }
    }

    #[must_use]
    pub const fn state(&self) -> SgmState {
        self.state
    }

    /// Restore saved latches. Every encodable value is valid.
    pub const fn set_state(&mut self, state: SgmState) {
        self.state = state;
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// RAM block for the state visitor.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// Decode a write to a port below `$80`. `None` means the module does
    /// not decode the port (note 6).
    pub const fn write_port(&mut self, port: u8, value: u8) -> Option<SgmWrite> {
        match port {
            AY_SELECT_PORT => Some(SgmWrite::AySelect(value)),
            AY_WRITE_PORT => Some(SgmWrite::AyData(value)),
            RAM_ENABLE_PORT => {
                self.state.upper_ram = value & 1 != 0;
                Some(SgmWrite::Mapping)
            }
            FIRMWARE_SELECT_PORT => {
                self.state.firmware_hidden = value & 2 == 0;
                Some(SgmWrite::Mapping)
            }
            _ => None,
        }
    }

    /// Whether a read of this port reaches the sound chip.
    #[must_use]
    pub const fn reads_sound_chip(port: u8) -> bool {
        port == AY_READ_PORT
    }

    /// Read module RAM at a CPU address inside an enabled area.
    #[must_use]
    pub fn read_ram(&self, address: u16) -> u8 {
        self.ram.bytes()[usize::from(address) & RAM_MASK]
    }

    /// Write module RAM at a CPU address inside an enabled area.
    pub fn write_ram(&mut self, address: u16, value: u8) {
        let written = self.ram.set(usize::from(address) & RAM_MASK, value);
        debug_assert!(written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM_ID: MemId = MemId {
        path: [3, 0, 0, 0],
        key: 1,
    };

    #[test]
    fn ports_and_latches() {
        let mut module = SuperGameModule::new(PowerOn::default(), RAM_ID);
        assert_eq!(module.state(), SgmState::default());
        assert!(!module.state().upper_ram() && !module.state().firmware_hidden());
        assert_eq!(
            module.write_port(AY_SELECT_PORT, 7),
            Some(SgmWrite::AySelect(7))
        );
        assert_eq!(
            module.write_port(AY_WRITE_PORT, 0x38),
            Some(SgmWrite::AyData(0x38))
        );
        assert_eq!(module.write_port(AY_READ_PORT, 0), None);
        assert_eq!(module.write_port(0x54, 1), None);
        assert!(SuperGameModule::reads_sound_chip(AY_READ_PORT));
        assert!(!SuperGameModule::reads_sound_chip(AY_WRITE_PORT));
        assert_eq!(
            module.write_port(RAM_ENABLE_PORT, 1),
            Some(SgmWrite::Mapping)
        );
        assert!(module.state().upper_ram());
        assert_eq!(
            module.write_port(FIRMWARE_SELECT_PORT, FIRMWARE_HIDDEN),
            Some(SgmWrite::Mapping)
        );
        assert!(module.state().firmware_hidden());
        let _ = module.write_port(FIRMWARE_SELECT_PORT, FIRMWARE_VISIBLE);
        assert!(!module.state().firmware_hidden());
        let _ = module.write_port(RAM_ENABLE_PORT, 0);
        assert!(!module.state().upper_ram());
    }

    #[test]
    fn ram_is_addressed_by_the_cpu_address_and_survives_a_disable() {
        let mut module = SuperGameModule::new(PowerOn::default(), RAM_ID);
        module.write_ram(0x0000, 0x11);
        module.write_ram(0x2000, 0x22);
        module.write_ram(0x7fff, 0x33);
        let _ = module.write_port(RAM_ENABLE_PORT, 1);
        let _ = module.write_port(RAM_ENABLE_PORT, 0);
        assert_eq!(module.read_ram(0x0000), 0x11);
        assert_eq!(module.read_ram(0x2000), 0x22);
        assert_eq!(module.read_ram(0x7fff), 0x33);
        assert_eq!(module.ram().len(), RAM_LEN);
    }
}
