// SPDX-License-Identifier: MPL-2.0
//! Paks for the connector of the Nintendo 64 controller (`doc-verified` \[5]\[6]).
//!
//! # Memory maps
//!
//! ```text
//! Address           Controller Pak (OEM / multi-bank)      Rumble Pak
//! 0x0000 to 0x7FFF  read/write active 32 KiB bank          nothing (reads 0)
//! 0x8000 to 0xBFFF  reads 0; write at 0x8000 selects bank  0x80 when unlocked; write 0x80 to unlock
//! 0xC000 to 0xFFFF  reads 0                                motor: odd is on, even is off
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. An OEM Controller Pak holds one 32 KiB bank (`0x0000..=0x7FFF`); reads
//!    of `0x8000..=0xFFFF` return 0 and writes there are ignored
//!    (`doc-verified` \[5]).
//! 2. Multi-bank third-party Controller Paks (for example Datel) hold up to
//!    62 banks of 32 KiB (`doc-verified` \[5]\[7], `Controller Pak/Filesystem`
//!    ID-block byte `0x20 + 0x1A`). A 1-bank pak is a special case whose bank
//!    register can only remain at 0.
//! 3. Bank selection follows the reference emulator (`single-source (ares)`
//!    \[8]): a write at `0x8000` sets the active bank to the first byte of the
//!    32-byte payload when it is less than the pak's bank count; out-of-range
//!    bank numbers and writes at other addresses above `0x7FFF` are ignored.
//!    The N64brew wiki notes unresolved differences (full `0x8000..=0xFFFF`
//!    range, mirroring of out-of-range bank numbers, and clone paks with
//!    address line A15 disconnected); see U-5182.
//! 4. A Controller Pak starts at bank 0 on power-on and when plugged in.
//! 5. For the Rumble Pak, a pak command always moves 32 bytes. The last byte
//!    of a write counts here, because the others come before it (`derived`;
//!    the pages do not name the byte). Whether a locked Rumble Pak drives its
//!    motor and what its lower half reads are not defined by the pages; here
//!    the motor runs and the lower half reads 0 (`choice`).
//!
//! # Known unknowns
//!
//! - U-5182: multi-bank Controller Pak write range, sampled byte, out-of-range
//!   bank handling, and A15-disconnected clones.
//!
//! # References
//!
//! 5. N64brew wiki, *Controller Pak*,
//!    <https://n64brew.dev/wiki/Controller_Pak?oldid=5635>. Read 2026-12-25.
//! 6. N64brew wiki, *Rumble Pak*, <https://n64brew.dev/wiki/Rumble_Pak>. Read
//!    2026-12-24.
//! 7. N64brew wiki, *Controller Pak/Filesystem*,
//!    <https://n64brew.dev/wiki/Controller_Pak/Filesystem>. Read 2026-12-25.
//! 8. ares, commit `99a40a48677075c4b6b120ef69c656fe48fbed98`:
//!    `ares/n64/controller/gamepad/gamepad.cpp:222-227,278-315`. Read for
//!    behaviour; no code was taken.

use top_state::pod_struct;

use crate::CONTROLLER_PAK_BYTES;
use crate::controller::Pak;

/// Address that switches the active 32 KiB bank on a multi-bank Controller Pak
/// (`single-source (ares)` \[8]; see U-5182).
const BANK_SWITCH_ADDRESS: u16 = 0x8000;
/// Value that unlocks a Rumble Pak and that an unlocked one reads.
const UNLOCK: u8 = 0x80;

/// State of a Controller Pak: the active 32 KiB bank index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerPak {
    /// Active 32 KiB bank, in `0..MAX_CONTROLLER_PAK_BANKS`.
    pub bank: u8,
}

impl Default for ControllerPak {
    fn default() -> Self {
        Self::blank()
    }
}

impl ControllerPak {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self { bank: 0 }
    }
}

const _: () = assert!(crate::MAX_CONTROLLER_PAK_BANKS == 62);
pod_struct!(ControllerPak { 1 => bank: u8 => 0..62 });

impl ControllerPak {
    /// Reads 32 bytes from `address` in the active bank, or returns zeros
    /// above `0x7FFF` or past the end of `memory`.
    pub fn read(self, memory: &[u8], address: u16, data: &mut [u8]) {
        if address >= BANK_SWITCH_ADDRESS {
            data.fill(0);
            return;
        }
        let start = usize::from(self.bank) * CONTROLLER_PAK_BYTES + usize::from(address);
        match memory.get(start..start + data.len()) {
            Some(bytes) => data.copy_from_slice(bytes),
            None => data.fill(0),
        }
    }

    /// Writes 32 bytes to `address` in the active bank, or switches banks on
    /// a write to `0x8000` (quirk 3, U-5182).
    pub fn write(&mut self, memory: &mut [u8], address: u16, data: &[u8]) {
        if address == BANK_SWITCH_ADDRESS {
            let banks = memory.len() / CONTROLLER_PAK_BYTES;
            if let Some(&requested) = data.first().filter(|&&bank| usize::from(bank) < banks) {
                self.bank = requested;
            }
            return;
        }
        if address > BANK_SWITCH_ADDRESS {
            return;
        }
        let start = usize::from(self.bank) * CONTROLLER_PAK_BYTES + usize::from(address);
        if let Some(bytes) = memory.get_mut(start..start + data.len()) {
            bytes.copy_from_slice(data);
        }
    }
}

/// A pak with a motor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RumblePak {
    pub unlocked: bool,
    /// The motor runs.
    pub motor: bool,
}

impl Default for RumblePak {
    fn default() -> Self {
        Self::blank()
    }
}

impl RumblePak {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            unlocked: false,
            motor: false,
        }
    }
}

pod_struct!(RumblePak { 1 => unlocked: bool, 2 => motor: bool });

impl Pak for RumblePak {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        data.fill(match address {
            0x8000..=0xbfff if self.unlocked => UNLOCK,
            0..=0xbfff => 0,
            0xc000.. => u8::from(self.motor),
        });
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        let Some(&value) = data.last() else {
            return;
        };
        match address {
            0..=0x7fff => {}
            0x8000..=0xbfff => self.unlocked = value == UNLOCK,
            0xc000.. => self.motor = value & 1 != 0,
        }
    }
}

/// What is in the connector of a controller, as the machine plugs it in.
#[derive(Debug, Default)]
pub enum Connector<'a> {
    #[default]
    Empty,
    /// A Controller Pak (1 to [`crate::MAX_CONTROLLER_PAK_BANKS`] banks of
    /// [`crate::CONTROLLER_PAK_BYTES`]) and its active bank register. The pak
    /// owns the memory, not the console.
    Memory(&'a mut ControllerPak, &'a mut [u8]),
    Rumble(&'a mut RumblePak),
}

impl Pak for Connector<'_> {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        match self {
            Self::Empty => data.fill(0),
            Self::Memory(pak, memory) => pak.read(memory, address, data),
            Self::Rumble(pak) => pak.read(address, data),
        }
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        match self {
            Self::Empty => {}
            Self::Memory(pak, memory) => pak.write(memory, address, data),
            Self::Rumble(pak) => pak.write(address, data),
        }
    }
}
