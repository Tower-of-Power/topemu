// SPDX-License-Identifier: MPL-2.0
//! Board interface of the processor.

/// Bytes of a prefetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fetched {
    pub low: u8,
    /// The byte behind it: only from an even address of a 16-bit memory.
    pub high: Option<u8>,
    /// Clocks more than a fetch without a wait state.
    pub wait: u32,
}

/// What the board gives the processor.
///
/// Every access of an instruction carries `clock`: the processor clocks that
/// have passed in the step when the access takes effect, its own included. The
/// board brings its other devices up to that point first (plan decision D3).
/// No document gives the place of an access inside an instruction, so it
/// follows the reference emulator (U-4360).
pub trait Bus {
    /// What a prefetch at this address brings. It must not change anything on
    /// the board, because the queue may ask again for the same address. The
    /// clocks of a wait state are returned here and not added to
    /// [`Bus::take_wait`].
    fn fetch(&mut self, address: u32) -> Fetched;

    /// Read one byte of memory at a 20-bit physical address.
    fn read(&mut self, address: u32, clock: u32) -> u8;

    /// Read a word at an even address, in one access. A board that needs two
    /// for it adds the second one to [`Bus::take_wait`].
    fn read_word(&mut self, address: u32, clock: u32) -> u16 {
        u16::from_le_bytes([self.read(address, clock), self.read(address + 1, clock)])
    }

    /// Write a word at an even address, as [`Bus::read_word`].
    fn write_word(&mut self, address: u32, value: u16, clock: u32) {
        let [low, high] = value.to_le_bytes();
        self.write(address, low, clock);
        self.write(address + 1, high, clock);
    }

    /// Write one byte of memory at a 20-bit physical address.
    fn write(&mut self, address: u32, value: u8, clock: u32);

    /// Read one byte from an I/O port.
    fn port_in(&mut self, port: u16, clock: u32) -> u8;

    /// Write one byte to an I/O port.
    fn port_out(&mut self, port: u16, value: u8, clock: u32);

    /// Read two ports from an even number, as [`Bus::read_word`].
    fn port_in_word(&mut self, port: u16, clock: u32) -> u16 {
        u16::from_le_bytes([self.port_in(port, clock), self.port_in(port + 1, clock)])
    }

    /// Write two ports from an even number, as [`Bus::read_word`].
    fn port_out_word(&mut self, port: u16, value: u16, clock: u32) {
        let [low, high] = value.to_le_bytes();
        self.port_out(port, low, clock);
        self.port_out(port + 1, high, clock);
    }

    /// The processor accepted the maskable interrupt: return its vector
    /// number. On the WonderSwan the system chip supplies `base + source`.
    fn interrupt_acknowledge(&mut self) -> u8;

    /// Clocks the board adds for the accesses made since the last call: wait
    /// states, the second access of a word on an 8-bit bus, and transfers that
    /// stop the processor. Drained after every access and at the end of a step.
    fn take_wait(&mut self) -> u32 {
        0
    }
}
