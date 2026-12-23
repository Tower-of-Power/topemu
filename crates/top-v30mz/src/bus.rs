// SPDX-License-Identifier: MPL-2.0
//! Board interface of the processor.

/// What the board gives the processor.
///
/// Every access carries `clock`: the number of processor clocks the current
/// instruction has consumed before the access. The board brings its other
/// devices up to that point before it applies the access (plan decision D3).
/// The position of an access inside an instruction is not documented, so the
/// value is the running count of the documented totals, not a measured strobe
/// time (U-4360).
pub trait Bus {
    /// Read one byte of memory at a 20-bit physical address.
    fn read(&mut self, address: u32, clock: u32) -> u8;

    /// Write one byte of memory at a 20-bit physical address.
    fn write(&mut self, address: u32, value: u8, clock: u32);

    /// Read one byte from an I/O port.
    fn port_in(&mut self, port: u16, clock: u32) -> u8;

    /// Write one byte to an I/O port.
    fn port_out(&mut self, port: u16, value: u8, clock: u32);

    /// The processor accepted the maskable interrupt: return its vector
    /// number. On the WonderSwan the system chip supplies `base + source`.
    fn interrupt_acknowledge(&mut self) -> u8;

    /// Clocks the board adds for the accesses made since the last call: wait
    /// states of the cartridge bus and the split of a word access on an 8-bit
    /// device. Drained once per instruction.
    fn take_wait(&mut self) -> u32 {
        0
    }
}
