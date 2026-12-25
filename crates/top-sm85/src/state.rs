// SPDX-License-Identifier: MPL-2.0
//! Core state, the register window and the stack (crate header, quirks 1 to 4).

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::bus::{Access, Bus};

/// PS1 bits \[1] p. 79.
pub mod flag {
    /// Carry.
    pub const C: u8 = 0x80;
    /// Zero.
    pub const Z: u8 = 0x40;
    /// Sign.
    pub const S: u8 = 0x20;
    /// Overflow.
    pub const V: u8 = 0x10;
    /// The last arithmetic operation was a subtract.
    pub const D: u8 = 0x08;
    /// Carry from bit 3 to bit 4.
    pub const H: u8 = 0x04;
    /// Result of the last bit instruction.
    pub const B: u8 = 0x02;
    /// Master enable of the maskable interrupts.
    pub const I: u8 = 0x01;
}

/// PS0 bits 7..3: the register pointer, in units of eight bytes.
pub const PS0_RP: u8 = 0xf8;
/// PS0 bits 2..0: the interrupt mask.
pub const PS0_IM: u8 = 0x07;
/// SYS bit 6: the stack pointer is 16 bits when set, SPL alone when clear.
pub const SYS_SPC: u8 = 0x40;
/// The program counter after a hardware reset \[1] p. 80.
pub const RESET_PC: u16 = 0x1020;
/// The first interrupt vector \[1]. Each vector is two bytes.
pub const VECTOR_BASE: u16 = 0x1000;
/// The first port address of the `p` addressing mode \[1] Table 2.
pub const PORT_BASE: u16 = 0x0010;
/// The first address of the short-call range \[1] Table 2.
pub const SHORT_CALL_BASE: u16 = 0x1000;

/// Register-file addresses of the control registers the core owns.
///
/// The core answers these addresses from its own state, so an instruction
/// that names PS1 as a register-file operand sees the live flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Layout {
    pub sys: u16,
    pub sph: u16,
    pub spl: u16,
    pub ps0: u16,
    pub ps1: u16,
}

impl Layout {
    /// The SM8502..SM8506 and SM8521 memory map (`official` \[3] pp. 20..21;
    /// corroborated by \[1] and \[6] p. 26).
    pub const SM8500_SERIES: Self = Self {
        sys: 0x0019,
        sph: 0x001c,
        spl: 0x001d,
        ps0: 0x001e,
        ps1: 0x001f,
    };
}

/// The control registers. The general registers are not here: they are
/// RAM, reached through [`Sm85::register_address`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Registers {
    #[id(1)]
    pub pc: u16,
    #[id(2)]
    pub sph: u8,
    #[id(3)]
    pub spl: u8,
    #[id(4)]
    pub ps0: u8,
    #[id(5)]
    pub ps1: u8,
    #[id(6)]
    pub sys: u8,
}

/// Whether the core is executing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Standby {
    Running = 0,
    /// After HALT. An enabled request ends it, at the board.
    Halted = 1,
    /// After STOP. As for HALT, with a warm-up.
    Stopped = 2,
}

/// Everything a savestate keeps for the core.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Snapshot {
    #[id(1)]
    pub registers: Registers,
    #[id(2)]
    pub standby: Standby,
}

impl Snapshot {
    /// The state after a hardware reset.
    ///
    /// The data sheets leave SP, PS0 and PS1 (except I, which is cleared)
    /// undefined \[1], \[3] p. 21. They are zero here so that a run is
    /// deterministic. SYS is zero except for an undefined bit 7, also zero
    /// here \[3] pp. 12, 21.
    pub const RESET: Self = Self {
        registers: Registers {
            pc: RESET_PC,
            sph: 0,
            spl: 0,
            ps0: 0,
            ps1: 0,
            sys: 0,
        },
        standby: Standby::Running,
    };
}

/// The SM85CPU core.
#[derive(Clone, Debug)]
pub struct Sm85 {
    pub(crate) layout: Layout,
    pub(crate) state: Snapshot,
}

impl Sm85 {
    /// A core in its reset state.
    #[must_use]
    pub const fn new(layout: Layout) -> Self {
        Self {
            layout,
            state: Snapshot::RESET,
        }
    }

    /// Apply a hardware reset.
    pub fn reset(&mut self) {
        self.state = Snapshot::RESET;
    }

    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.state.registers
    }

    #[must_use]
    pub const fn standby(&self) -> Standby {
        self.state.standby
    }

    /// Leave HALT or STOP. The board calls this for the wake-up sources
    /// it models.
    pub fn wake(&mut self) {
        self.state.standby = Standby::Running;
    }

    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// The address of general register `number` (0..15).
    ///
    /// The window starts at the register pointer times eight \[1] p. 78.
    /// With the pointer above 30 the window would pass `00FFh`. The data
    /// book says the window stays inside `0000h..00FFh` and does not say
    /// how: the address is not wrapped here, as in \[5] (U-4423).
    #[must_use]
    pub const fn register_address(&self, number: u8) -> u16 {
        (self.state.registers.ps0 & PS0_RP) as u16 + (number & 15) as u16
    }

    /// The stack address. With SYS bit 6 clear only SPL counts \[1] p. 79,
    /// and the high byte is zero, as in \[5].
    #[must_use]
    pub const fn stack_pointer(&self) -> u16 {
        let registers = self.state.registers;
        if registers.sys & SYS_SPC == 0 {
            registers.spl as u16
        } else {
            u16::from_be_bytes([registers.sph, registers.spl])
        }
    }

    pub(crate) fn set_stack_pointer(&mut self, value: u16) {
        let [high, low] = value.to_be_bytes();
        self.state.registers.spl = low;
        if self.state.registers.sys & SYS_SPC != 0 {
            self.state.registers.sph = high;
        }
    }

    /// Turn an address below `0010h` into the RAM cell of that general
    /// register in the current window (crate header, quirk 1).
    fn cell(&self, address: u16) -> Option<u16> {
        u8::try_from(address)
            .ok()
            .filter(|&number| number < 16)
            .map(|number| self.register_address(number))
    }

    /// Read a byte, answering the core's own registers from its state.
    /// For [`Access::Register`] the address is a register number.
    pub(crate) fn load<B: Bus>(&self, bus: &mut B, address: u16, access: Access) -> u8 {
        if let Some(cell) = self.cell(address) {
            return bus.read(cell, Access::Register);
        }
        let registers = self.state.registers;
        let layout = self.layout;
        if address == layout.ps1 {
            registers.ps1
        } else if address == layout.ps0 {
            registers.ps0
        } else if address == layout.spl {
            registers.spl
        } else if address == layout.sph {
            registers.sph
        } else if address == layout.sys {
            registers.sys
        } else {
            bus.read(address, access)
        }
    }

    /// Write a byte, keeping the core's own registers in its state.
    pub(crate) fn store<B: Bus>(&mut self, bus: &mut B, address: u16, value: u8, access: Access) {
        if let Some(cell) = self.cell(address) {
            bus.write(cell, value, Access::Register);
            return;
        }
        let layout = self.layout;
        let registers = &mut self.state.registers;
        if address == layout.ps1 {
            registers.ps1 = value;
        } else if address == layout.ps0 {
            registers.ps0 = value;
        } else if address == layout.spl {
            registers.spl = value;
        } else if address == layout.sph {
            registers.sph = value;
        } else if address == layout.sys {
            registers.sys = value;
        } else {
            bus.write(address, value, access);
        }
    }

    /// Read the byte at PC and advance PC.
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B, access: Access) -> u8 {
        let pc = self.state.registers.pc;
        self.state.registers.pc = pc.wrapping_add(1);
        bus.read(pc, access)
    }

    /// Read a 16-bit operand, high byte first \[2].
    pub(crate) fn fetch_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let high = self.fetch(bus, Access::Operand);
        let low = self.fetch(bus, Access::Operand);
        u16::from_be_bytes([high, low])
    }

    /// PUSH: decrement SP, then store \[1] p. 135.
    pub(crate) fn push<B: Bus>(&mut self, bus: &mut B, value: u8) {
        self.set_stack_pointer(self.stack_pointer().wrapping_sub(1));
        // Read back: an 8-bit pointer wraps from 00h to 00FFh.
        self.store(bus, self.stack_pointer(), value, Access::Stack);
    }

    /// POP: load, then increment SP \[1] p. 135.
    pub(crate) fn pop<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let address = self.stack_pointer();
        let value = self.load(bus, address, Access::Stack);
        self.set_stack_pointer(address.wrapping_add(1));
        value
    }

    /// Push a word so that its high byte is at the lower address, the
    /// layout of a word in the register file \[1] Fig. 1. The order on the
    /// stack is `single-source (MAME)` \[5].
    pub(crate) fn push_word<B: Bus>(&mut self, bus: &mut B, value: u16) {
        let [high, low] = value.to_be_bytes();
        self.push(bus, low);
        self.push(bus, high);
    }

    pub(crate) fn pop_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let high = self.pop(bus);
        let low = self.pop(bus);
        u16::from_be_bytes([high, low])
    }

    /// Evaluate one of the 16 conditions of JMP and BR.
    ///
    /// The order is the notes' \[2]: F, LT, LE, ULE, OV, MI, Z, C, then
    /// the eight opposites. The flag formulas are `single-source (MAME)`
    /// \[5] and are the usual ones for these names.
    #[must_use]
    pub const fn condition(&self, code: u8) -> bool {
        let ps1 = self.state.registers.ps1;
        let carry = ps1 & flag::C != 0;
        let zero = ps1 & flag::Z != 0;
        let sign = ps1 & flag::S != 0;
        let overflow = ps1 & flag::V != 0;
        let base = match code & 7 {
            0 => false,
            1 => sign != overflow,
            2 => zero || sign != overflow,
            3 => carry || zero,
            4 => overflow,
            5 => sign,
            6 => zero,
            _ => carry,
        };
        base != (code & 8 != 0)
    }

    /// Enter the interrupt whose vector is entry `index` of the table at
    /// [`VECTOR_BASE`].
    ///
    /// The core pushes PC and then PS1 \[1] pp. 79, 135, \[3] p. 12, and
    /// vectors are stored high byte first (`official` \[3] p. 20;
    /// interrupt sources and priorities \[3] p. 24). Clearing I on entry,
    /// entry cycle count, flag auto-clear and the pushed PC for an illegal
    /// instruction are not stated in the data sheets (U-4425): I is
    /// cleared, `single-source (MAME)`. The board decides when a request
    /// is accepted (enable bits, PS0 mask, I).
    pub fn interrupt<B: Bus>(&mut self, bus: &mut B, index: u8) {
        self.state.standby = Standby::Running;
        let pc = self.state.registers.pc;
        self.push_word(bus, pc);
        let ps1 = self.state.registers.ps1;
        self.push(bus, ps1);
        self.state.registers.ps1 = ps1 & !flag::I;
        let vector = VECTOR_BASE.wrapping_add(u16::from(index & 15) * 2);
        let high = bus.read(vector, Access::Vector);
        let low = bus.read(vector.wrapping_add(1), Access::Vector);
        self.state.registers.pc = u16::from_be_bytes([high, low]);
    }
}

impl Stateful for Sm85 {
    type Scalars = Snapshot;
    type Config = Layout;
    const CHUNK: [u8; 4] = *b"SM85";
    const VERSION: u16 = 1;

    fn config(&self) -> &Layout {
        &self.layout
    }
    fn save_scalars(&self, out: &mut Snapshot) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Snapshot) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    /// Every bit pattern of the control registers is a state the program
    /// can reach, so nothing is refused.
    fn validate(_scalars: &Snapshot, _layout: &Layout) -> Result<(), StateError> {
        Ok(())
    }
}
