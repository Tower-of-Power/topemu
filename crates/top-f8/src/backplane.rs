// SPDX-License-Identifier: MPL-2.0
//! The memory-device side of the ROMC bus (crate header §2).
//!
//! The 3850 has no address bus. Each memory device (3851 PSU, 3852 DMI,
//! 3853 SMI, 3856 and the boards built around them) keeps its own copy of
//! the program counter PC0, the stack register PC1 and the data counter DC0,
//! and updates the copy from the ROMC command and the data bus. A device
//! drives the data bus only when the address in its own copy falls in the
//! address space it was built for. [`AddressRegisters`] is that per-device
//! copy; a board holds one per device and walks them in every cycle.

use top_state::Pod;

use crate::romc::Romc;

/// What a memory device does with the data bus in one cycle, decided from the
/// ROMC state and the device's own address registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BusUse {
    /// The device does not use the bus; the CPU or nobody drives it.
    None,
    /// The memory byte at this address drives the bus, if the address is in
    /// the device's space.
    MemoryRead(u16),
    /// The bus byte is stored at this address, if the address is in the
    /// device's space and writable.
    MemoryWrite(u16),
    /// The device drives this byte of an address register, if the address
    /// given is in the device's space (the rule for ROMC 06, 07, 09, 0B, 1E
    /// and 1F, §2.3).
    Register { value: u8, selected_by: u16 },
    /// The device with the highest-priority pending request drives the low
    /// byte of its interrupt vector.
    VectorLow,
    /// The same device drives the high byte and clears its request.
    VectorHigh,
    /// The port addressed in the cycle before takes the bus byte.
    PortWrite,
    /// The port addressed in the cycle before drives the bus.
    PortRead,
}

/// One device's copy of PC0, PC1, DC0 and, in devices that have it, DC1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct AddressRegisters {
    /// Program counter.
    #[id(1)]
    pub pc0: u16,
    /// Stack register: the single return address.
    #[id(2)]
    pub pc1: u16,
    /// Data counter.
    #[id(3)]
    pub dc0: u16,
    /// Auxiliary data counter. Meaningful only when `has_dc1` is set.
    #[id(4)]
    pub dc1: u16,
    /// The 3852 and 3853 have DC1; the 3851 does not (§2.4, U-4063).
    #[id(5)]
    pub has_dc1: bool,
}

const fn low(value: u16) -> u8 {
    value.to_be_bytes()[1]
}

const fn high(value: u16) -> u8 {
    value.to_be_bytes()[0]
}

const fn with_low(value: u16, byte: u8) -> u16 {
    u16::from_be_bytes([high(value), byte])
}

const fn with_high(value: u16, byte: u8) -> u16 {
    u16::from_be_bytes([byte, low(value)])
}

fn add_signed(value: u16, displacement: u8) -> u16 {
    value.wrapping_add_signed(i16::from(i8::from_ne_bytes([displacement])))
}

impl AddressRegisters {
    /// All registers zero. The values after power-on are not specified
    /// (U-4064); reset loads PC0 through ROMC 08.
    #[must_use]
    pub const fn new(has_dc1: bool) -> Self {
        Self {
            pc0: 0,
            pc1: 0,
            dc0: 0,
            dc1: 0,
            has_dc1,
        }
    }

    /// The device's use of the data bus in a cycle with this ROMC state.
    #[must_use]
    pub const fn bus_use(&self, romc: Romc) -> BusUse {
        match romc {
            Romc::FetchOpcode
            | Romc::BranchRelative
            | Romc::FetchOperand
            | Romc::FetchPc0Low
            | Romc::FetchDc0Low
            | Romc::FetchDc0High => BusUse::MemoryRead(self.pc0),
            Romc::ReadData => BusUse::MemoryRead(self.dc0),
            Romc::WriteData => BusUse::MemoryWrite(self.dc0),
            Romc::DriveDc0High => BusUse::Register {
                value: high(self.dc0),
                selected_by: self.dc0,
            },
            Romc::DriveDc0Low => BusUse::Register {
                value: low(self.dc0),
                selected_by: self.dc0,
            },
            Romc::DrivePc1High => BusUse::Register {
                value: high(self.pc1),
                selected_by: self.pc1,
            },
            Romc::DrivePc1Low => BusUse::Register {
                value: low(self.pc1),
                selected_by: self.pc1,
            },
            Romc::DrivePc0Low => BusUse::Register {
                value: low(self.pc0),
                selected_by: self.pc0,
            },
            Romc::DrivePc0High => BusUse::Register {
                value: high(self.pc0),
                selected_by: self.pc0,
            },
            Romc::InterruptVectorLow => BusUse::VectorLow,
            Romc::InterruptVectorHigh => BusUse::VectorHigh,
            Romc::PortWrite => BusUse::PortWrite,
            Romc::PortRead => BusUse::PortRead,
            Romc::ReturnAddress
            | Romc::Reset
            | Romc::AddToDc0
            | Romc::SaveNextAddress
            | Romc::FreezeInterrupt
            | Romc::CallLow
            | Romc::LoadPc0High
            | Romc::LoadPc1High
            | Romc::LoadDc0High
            | Romc::LoadPc0Low
            | Romc::LoadPc1Low
            | Romc::LoadDc0Low
            | Romc::Idle
            | Romc::SwapDataCounters => BusUse::None,
        }
    }

    /// Updates the registers at the end of a cycle, once the data bus byte is
    /// known. Every device does this in every cycle, whether or not it drove
    /// the bus.
    pub fn commit(&mut self, romc: Romc, data: u8) {
        match romc {
            Romc::FetchOpcode | Romc::FetchOperand => self.pc0 = self.pc0.wrapping_add(1),
            Romc::BranchRelative => self.pc0 = add_signed(self.pc0, data),
            Romc::ReadData | Romc::WriteData => self.dc0 = self.dc0.wrapping_add(1),
            Romc::ReturnAddress => self.pc0 = self.pc1,
            Romc::Reset => {
                self.pc1 = self.pc0;
                self.pc0 = u16::from_be_bytes([data, data]);
            }
            Romc::AddToDc0 => self.dc0 = add_signed(self.dc0, data),
            Romc::FetchPc0Low | Romc::LoadPc0Low => self.pc0 = with_low(self.pc0, data),
            Romc::SaveNextAddress => self.pc1 = self.pc0.wrapping_add(1),
            Romc::FetchDc0Low | Romc::LoadDc0Low => self.dc0 = with_low(self.dc0, data),
            Romc::InterruptVectorLow | Romc::CallLow => {
                self.pc1 = self.pc0;
                self.pc0 = with_low(self.pc0, data);
            }
            Romc::FetchDc0High | Romc::LoadDc0High => self.dc0 = with_high(self.dc0, data),
            Romc::InterruptVectorHigh | Romc::LoadPc0High => {
                self.pc0 = with_high(self.pc0, data);
            }
            Romc::LoadPc1High => self.pc1 = with_high(self.pc1, data),
            Romc::LoadPc1Low => self.pc1 = with_low(self.pc1, data),
            Romc::SwapDataCounters => {
                if self.has_dc1 {
                    core::mem::swap(&mut self.dc0, &mut self.dc1);
                }
            }
            Romc::DriveDc0High
            | Romc::DrivePc1High
            | Romc::DriveDc0Low
            | Romc::DrivePc1Low
            | Romc::FreezeInterrupt
            | Romc::PortWrite
            | Romc::PortRead
            | Romc::Idle
            | Romc::DrivePc0Low
            | Romc::DrivePc0High => {}
        }
    }
}
