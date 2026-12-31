// SPDX-License-Identifier: MPL-2.0
//! Sega NAOMI ROM PCBs and socket selection.
//!
//! # Used in
//! NAOMI and NAOMI 2, upstream of the G1 word latches.
//!
//! # Overview and port map
//! Offsets are physical bytes. IC22/IC11/IC7 selects a program part at zero.
//! Data starts at 8 MiB on M2, 16 MiB for M1 pairs and zero for M4.
//!
//! # Behaviour and quirks
//! 1. M2 PIO bit 29 selects full 8 MiB banks for both hosts when set.
//!    Otherwise each 4 MiB window selects the first half of a bank.
//!    Bit 28 selects another PCB. Empty selects return all ones \[1].
//! 2. Scatter M1 words before applying the repeated range. The mixed
//!    population also exposes the first member of its final pair linearly.
//!    These are distinct recipe views, not universal Actel wiring \[2].
//!    The two references decode an M2 address the same way \[1]\[3]. They
//!    differ where nothing answers: \[3] gives zeros past the last ROM, and
//!    zeros or an early end for a DMA that runs past it.
//! 3. Enabled program storage takes priority over flash. Physical serial
//!    storage and host ID pins are separate \[2]. Confidence: single-source.
//!
//! # Known unknowns
//! U-5842 covers partial G1 units, U-5843 the address latches and U-5846 bit 30
//! on a board without the 315-5881. No verified 171-7885B decode in \[2].
//! The 837-13551-92 sticker identifies a cabinet board.
//!
//! # References
//! MAME contributors, revision `163c0f30944484b8689670514e2d4e06ffbf1f40`.
//! - \[1] `src/mame/sega/naomim2.cpp:9-102,156-165`.
//! - \[2] `src/mame/sega/naomi.cpp:233-276,319-344,477-520,552-578,631-659,902-904,5185-5212,5815-5840`.
//!
//! Flycast contributors, revision `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`.
//! - \[3] `core/hw/naomi/naomi_cart.cpp:806-878,942-1019,1030-1135`.

use super::{
    CART_OFFSET_MASK, M2_MAP_MODE_BIT, M2_STACK_SELECT_BIT, MediaProfile, ProtectionDevice,
};
use alloc::{boxed::Box, vec, vec::Vec};

const MIB: usize = 1 << 20;

/// Distinct unqualified inventory roles cannot enter the socket builder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inventory {
    Nrs7930B,
    NamcoMaskB,
    NamcoMaskC,
    UnverifiedM3,
    Unverified7885B,
    ReadoutOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Flash7885A,
    Mask7919A,
    Wide8132B,
    Paired7978B,
    Mixed7978B,
    Nfs8346C,
    InventoryOnly(Inventory),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialPart {
    X76F100,
    Spi25Lc040,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Socket {
    Program,
    /// Zero-based physical socket in ascending order, starting at IC1,
    /// IC17 or IC8 depending on the PCB.
    Data(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PopulationError {
    InventoryOnly(Inventory),
    WrongSerial,
    WrongSocket,
    WrongSize,
    Occupied,
    InvalidStack,
    MissingProgram,
    MissingLane,
    /// The board always carries a protection device.
    NeedsDevice,
}

/// A single PCB. A stack is a second independent set of socket selects.
#[derive(Clone, Eq, PartialEq)]
pub struct Board {
    layout: Layout,
    serial: Option<SerialPart>,
    program: Option<Box<[u8]>>,
    data: Vec<Option<Box<[u8]>>>,
    slave: Option<Box<Self>>,
}

impl Board {
    /// Declare the fitted part, including an explicit absent serial socket.
    ///
    /// # Errors
    /// Rejects unqualified boards and incompatible serial technologies.
    pub fn new(layout: Layout, serial: Option<SerialPart>) -> Result<Self, PopulationError> {
        let (count, allowed) = match layout {
            Layout::Flash7885A | Layout::Mask7919A => (21, Some(SerialPart::X76F100)),
            Layout::Wide8132B => (11, Some(SerialPart::X76F100)),
            Layout::Paired7978B => (22, Some(SerialPart::Spi25Lc040)),
            Layout::Mixed7978B => (16, Some(SerialPart::Spi25Lc040)),
            Layout::Nfs8346C => (8, None),
            Layout::InventoryOnly(kind) => return Err(PopulationError::InventoryOnly(kind)),
        };
        if serial.is_some() && serial != allowed {
            return Err(PopulationError::WrongSerial);
        }
        Ok(Self {
            layout,
            serial,
            program: None,
            data: vec![None; count],
            slave: None,
        })
    }

    #[must_use]
    pub const fn layout(&self) -> Layout {
        self.layout
    }

    #[must_use]
    pub const fn serial(&self) -> Option<SerialPart> {
        self.serial
    }

    #[must_use]
    pub const fn profile(&self) -> MediaProfile {
        match self.layout {
            Layout::Paired7978B | Layout::Mixed7978B => MediaProfile::M1,
            Layout::Nfs8346C => MediaProfile::M4,
            _ => MediaProfile::M2,
        }
    }

    pub(crate) fn accepts(&self, device: ProtectionDevice) -> bool {
        match self.profile() {
            MediaProfile::M1 => device == ProtectionDevice::M1Actel,
            MediaProfile::M2 => matches!(
                device,
                ProtectionDevice::None | ProtectionDevice::Sega315_5881
            ),
            MediaProfile::M4 => device == ProtectionDevice::Pic16c621a,
            MediaProfile::Plain => false,
        }
    }

    /// Install a complete socket. Omission represents an empty select.
    ///
    /// # Errors
    /// Rejects duplicate, out-of-range and incorrectly sized parts.
    pub fn fit(&mut self, socket: Socket, bytes: Box<[u8]>) -> Result<(), PopulationError> {
        let (slot, min, max) = match socket {
            Socket::Program => (&mut self.program, 2, 4),
            Socket::Data(index) => {
                let slot = self
                    .data
                    .get_mut(usize::from(index))
                    .ok_or(PopulationError::WrongSocket)?;
                let (min, max) = match self.layout {
                    Layout::Wide8132B => (16, 16),
                    Layout::Nfs8346C => (64, 64),
                    Layout::Mixed7978B if index >= 14 => (4, 4),
                    Layout::Mixed7978B => (8, 8),
                    _ => (4, 8),
                };
                (slot, min, max)
            }
        };
        if bytes.len() != min * MIB && bytes.len() != max * MIB {
            return Err(PopulationError::WrongSize);
        }
        if slot.is_some() {
            return Err(PopulationError::Occupied);
        }
        *slot = Some(bytes);
        Ok(())
    }

    /// Attach the jumper-selected secondary PCB.
    ///
    /// # Errors
    /// Rejects nested stacks, occupied selects and incompatible PCBs.
    pub fn stack(&mut self, slave: Self) -> Result<(), PopulationError> {
        // Only the 171-7885A has verified slave straps [1]. A 171-7919A
        // remains unverified as the secondary PCB.
        if self.profile() != MediaProfile::M2
            || self.slave.is_some()
            || slave.layout != Layout::Flash7885A
            || slave.slave.is_some()
        {
            return Err(PopulationError::InvalidStack);
        }
        self.slave = Some(Box::new(slave));
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), PopulationError> {
        if self.program.is_none() && (self.layout != Layout::Nfs8346C || self.data[0].is_none()) {
            return Err(PopulationError::MissingProgram);
        }
        if self.profile() == MediaProfile::M1 {
            let first = if self.layout == Layout::Mixed7978B {
                14
            } else {
                0
            };
            for pair in self.data[first..].chunks_exact(2) {
                if pair[0].as_deref().map(<[u8]>::len) != pair[1].as_deref().map(<[u8]>::len) {
                    return Err(PopulationError::MissingLane);
                }
            }
        }
        Ok(())
    }

    /// Decode a byte for PIO or DMA with the current PIO mapping strap.
    #[must_use]
    pub fn byte(&self, address: u32, pio: u32) -> u8 {
        let mut offset = address & CART_OFFSET_MASK;
        let mut board = self;
        if self.profile() == MediaProfile::M2 {
            if offset & M2_STACK_SELECT_BIT != 0 {
                let Some(slave) = &self.slave else {
                    return 0xff;
                };
                board = slave;
                offset &= !M2_STACK_SELECT_BIT;
            }
            if pio & M2_MAP_MODE_BIT == 0 {
                let bank = (offset >> 22) & 31;
                offset = (bank << 23) | (offset & 0x003f_ffff);
            }
        }
        board.decoded(offset as usize).unwrap_or(0xff)
    }

    fn decoded(&self, offset: usize) -> Option<u8> {
        if let Some(program) = &self.program {
            if offset < program.len() || (self.profile() == MediaProfile::M2 && offset < 4 * MIB) {
                return Some(program[offset % program.len()]);
            }
        }
        let (socket, local) = match self.layout {
            Layout::Nfs8346C => (offset / (64 * MIB), offset % (64 * MIB)),
            Layout::Paired7978B => {
                let pos = match offset {
                    n if n < 4 * MIB => return None,
                    n if n < 16 * MIB => n - 4 * MIB,
                    _ => offset - 16 * MIB,
                };
                Self::pair(pos)
            }
            Layout::Mixed7978B if offset >= 128 * MIB => {
                let (index, pos) = Self::pair(offset - 128 * MIB);
                (14 + index, pos)
            }
            Layout::Mixed7978B if (4 * MIB..8 * MIB).contains(&offset) => (1, offset - 2 * MIB),
            _ => {
                let pos = offset.checked_sub(8 * MIB)?;
                let stride = if self.layout == Layout::Wide8132B {
                    16 * MIB
                } else {
                    8 * MIB
                };
                (pos / stride, pos % stride)
            }
        };
        self.data.get(socket)?.as_ref()?.get(local).copied()
    }

    fn pair(pos: usize) -> (usize, usize) {
        let lane = (pos >> 1) & 1;
        let index = 2 * (pos / (16 * MIB)) + lane;
        let local = (pos % (16 * MIB) / 4) * 2 + (pos & 1);
        (index, local)
    }
}
