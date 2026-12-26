// SPDX-License-Identifier: MPL-2.0
//! Bus unit: the three-word instruction pipe, the cache holding register,
//! and at most one open transfer.
//!
//! The processor never calls an arbiter. It opens a transfer, marks it as
//! waiting for a grant, and the machine crate completes that transfer
//! (ADR-0057 section 5). A granted transfer then occupies
//! [`TRANSFER_CLOCKS`] processor clocks. That length is the minimum
//! documented bus cycle; Chip RAM stretching is C-21 and `U-4908`.
//! (Official \[1] sections 1.6, 5.2.6, 5.2.7 and 8.1.1.)
//!
//! The device answers a waiting cycle with an 8-, 16- or 32-bit port.
//! A cycle moves only the bytes that fit from the current address to the
//! end of that port; remaining bytes continue on the next cycle.
//! (Official \[1] sections 5.2.1 and 5.2.2.)
//!
//! A read-modify-write sequence holds [`BusUnit::rmw_lock`] from the first
//! cycle of the read until the last cycle of the write or the failed
//! comparison (official \[1] §5.3.3, p. 5-39). The lock stays
//! set when no transfer is open, between the read and the write. The
//! processor does not open a prefetch while the lock is held.
//! (Official \[1] sections 5.1.1 and 5.3.3; ADR-0057 section 5.)

use top_state::pod_struct;

use crate::ea::Size;
use crate::state::Registers;

/// Processor clocks of one granted transfer with no wait state.
/// (Official \[1] sections 5.2.6 and 5.2.7; timing specification section 6.)
pub const TRANSFER_CLOCKS: u8 = 3;

/// Address bits the EC020 drives. The upper eight bits stay internal and
/// still take part in the cache tag. (Official \[1] sections 3.3 and 4.1.)
pub const DRIVEN_ADDRESS_MASK: u32 = 0x00FF_FFFF;

/// User data space.
pub const FC_USER_DATA: u8 = 1;
/// User program space.
pub const FC_USER_PROGRAM: u8 = 2;
/// Supervisor data space.
pub const FC_SUPERVISOR_DATA: u8 = 5;
/// Supervisor program space.
pub const FC_SUPERVISOR_PROGRAM: u8 = 6;
/// CPU space: acknowledgements, module access control and coprocessor registers.
pub const FC_CPU: u8 = 7;

/// Stages of the instruction pipe. (Official \[1] section 1.6.)
pub const PIPE_STAGES: usize = 3;

/// Direction of a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Read from the addressed device.
    Read,
    /// Write to the addressed device.
    Write,
}

/// One bus transfer. At most one of these is open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer {
    /// Full 32-bit address. The pins carry [`Transfer::driven_address`].
    pub address: u32,
    /// Bytes requested: 1 to 4, including a three-byte bit field.
    /// A cycle may move fewer when the port
    /// is narrower or the address is not aligned to the port.
    pub size: u8,
    /// Read or write.
    pub write: bool,
    /// Function code of the cycle, 0 to 7.
    pub function_code: u8,
    /// Bytes still to move, including those of the current cycle.
    pub bytes_left: u8,
    /// Operand bits, right-aligned: a byte in bits 7 to 0, a word in bits
    /// 15 to 0, a long word in all 32 bits. The same alignment is used for
    /// a read result and for write data.
    pub data: u32,
    /// Minimum clocks still to run before the transfer may wait for a grant.
    pub clocks_left: u8,
    /// True after the minimum clocks, until
    /// [`crate::cpu::Cpu::complete_waiting_transfer`] takes the cycle.
    pub waiting: bool,
    /// [`PURPOSE_PREFETCH`] or [`PURPOSE_DATA`]. A program-space operand
    /// read is not a prefetch, even when it is a long word.
    pub purpose: u8,
}

/// Instruction-stream fetch that fills the holding register and the pipe.
pub const PURPOSE_PREFETCH: u8 = 0;
/// Operand or other data access. The data stays in [`Transfer::data`].
pub const PURPOSE_DATA: u8 = 1;

/// Width of the port that answered the cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    /// 8-bit port on `D31..D24`.
    Byte,
    /// 16-bit port on `D31..D16`.
    Word,
    /// 32-bit port on `D31..D0`.
    Long,
}

impl Port {
    /// Bytes the port can move in one cycle.
    #[must_use]
    pub const fn bytes(self) -> u8 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }
}

/// Bytes this cycle moves: the lesser of the bytes still requested and the
/// bytes from the current address to the end of the port. (Official \[1]
/// sections 5.2.1 and 5.2.2, table 5-6.)
#[must_use]
pub const fn cycle_bytes(address: u32, bytes_left: u8, port: Port) -> u8 {
    let offset = match port {
        Port::Byte => 0,
        Port::Word => match address & 1 {
            0 => 0,
            _ => 1,
        },
        Port::Long => match address & 3 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        },
    };
    let room = port.bytes() - offset;
    if bytes_left < room { bytes_left } else { room }
}

pod_struct!(Transfer {
    1 => address: u32,
    2 => size: u8 => 1..5,
    3 => write: bool,
    4 => function_code: u8 => 0..8,
    5 => bytes_left: u8 => 0..5,
    6 => data: u32,
    7 => clocks_left: u8,
    8 => waiting: bool,
    9 => purpose: u8 => 0..2,
});

impl Default for Transfer {
    fn default() -> Self {
        Self {
            address: 0,
            size: 1,
            write: false,
            function_code: 0,
            bytes_left: 0,
            data: 0,
            clocks_left: 0,
            waiting: false,
            purpose: PURPOSE_DATA,
        }
    }
}

impl Transfer {
    /// Address driven on `A23..A0`.
    #[must_use]
    pub const fn driven_address(self) -> u32 {
        self.address & DRIVEN_ADDRESS_MASK
    }

    /// Direction of the cycle.
    #[must_use]
    pub const fn direction(self) -> Direction {
        if self.write {
            Direction::Write
        } else {
            Direction::Read
        }
    }

    /// Bytes this cycle moves when the device answers with `port`.
    #[must_use]
    pub const fn cycle_bytes(self, port: Port) -> u8 {
        cycle_bytes(self.address, self.bytes_left, port)
    }

    /// Operand bytes of this write cycle, in address order. Unused slots
    /// are zero. The count is [`Self::cycle_bytes`]. The machine reads
    /// these at completion; [`Self::data`] stays the whole right-aligned
    /// operand.
    #[must_use]
    pub fn cycle_write_bytes(self, port: Port) -> [u8; 4] {
        let moved = self.cycle_bytes(port);
        let already = self.size.saturating_sub(self.bytes_left);
        let operand = self.data.to_be_bytes();
        let start = usize::from(4u8.saturating_sub(self.size).saturating_add(already));
        let mut bytes = [0; 4];
        for index in 0..moved {
            let slot = start + usize::from(index);
            if slot < 4 {
                bytes[usize::from(index)] = operand[slot];
            }
        }
        bytes
    }
}

/// Instruction pipe and cache holding register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pipe {
    /// Words in the pipe, oldest first. Occupied slots are `0..filled`.
    pub words: [u16; PIPE_STAGES],
    /// Address of each occupied word.
    pub addresses: [u32; PIPE_STAGES],
    /// Number of occupied stages, 0 to 3.
    pub filled: u8,
    /// Last long word fetched for the instruction stream.
    pub holding: u32,
    /// Long-word address of [`Self::holding`].
    pub holding_address: u32,
    /// True when [`Self::holding`] holds a fetched long word.
    pub holding_valid: bool,
    /// Address of the next word the pipe will accept.
    pub next_address: u32,
}

pod_struct!(Pipe {
    1 => words: [u16; PIPE_STAGES],
    2 => addresses: [u32; PIPE_STAGES],
    3 => filled: u8 => 0..4,
    4 => holding: u32,
    5 => holding_address: u32,
    6 => holding_valid: bool,
    7 => next_address: u32,
});

impl Pipe {
    /// An empty pipe whose next word is at `address`.
    #[must_use]
    pub const fn empty(address: u32) -> Self {
        Self {
            words: [0; PIPE_STAGES],
            addresses: [0; PIPE_STAGES],
            filled: 0,
            holding: 0,
            holding_address: 0,
            holding_valid: false,
            next_address: address,
        }
    }

    /// True when the pipe can take another word.
    #[must_use]
    pub const fn has_room(self) -> bool {
        (self.filled as usize) < PIPE_STAGES
    }

    /// The oldest word, if any.
    #[must_use]
    pub fn peek(self) -> Option<(u16, u32)> {
        if self.filled == 0 {
            None
        } else {
            Some((self.words[0], self.addresses[0]))
        }
    }

    /// Drops the oldest word.
    pub fn pop(&mut self) -> Option<(u16, u32)> {
        let word = self.peek()?;
        let filled = usize::from(self.filled);
        for index in 1..filled {
            self.words[index - 1] = self.words[index];
            self.addresses[index - 1] = self.addresses[index];
        }
        self.filled -= 1;
        Some(word)
    }

    /// Pushes one word at the young end.
    pub fn push(&mut self, word: u16, address: u32) {
        let index = usize::from(self.filled);
        self.words[index] = word;
        self.addresses[index] = address;
        self.filled += 1;
    }

    /// Word of the holding register that belongs to `address`, if the
    /// holding register contains that long word.
    #[must_use]
    pub fn holding_word(self, address: u32) -> Option<u16> {
        if !self.holding_valid || (address & !3) != self.holding_address {
            return None;
        }
        let [high_hi, high_lo, low_hi, low_lo] = self.holding.to_be_bytes();
        Some(if address & 2 == 0 {
            u16::from_be_bytes([high_hi, high_lo])
        } else {
            u16::from_be_bytes([low_hi, low_lo])
        })
    }
}

/// Saved bus-unit state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusUnit {
    /// Instruction pipe and holding register.
    pub pipe: Pipe,
    /// The single open transfer, if any.
    pub transfer: Option<Transfer>,
    /// Read-modify-write lock. Held with no transfer open between the
    /// read and the write of `TAS`, `CAS` and `CAS2`.
    pub rmw_lock: bool,
}

pod_struct!(BusUnit {
    1 => pipe: Pipe,
    2 => transfer: Option<Transfer>,
    3 => rmw_lock: bool,
});

impl BusUnit {
    /// Empty pipe, no transfer, lock clear.
    #[must_use]
    pub const fn reset(pc: u32) -> Self {
        Self {
            pipe: Pipe::empty(pc),
            transfer: None,
            rmw_lock: false,
        }
    }

    /// The open transfer, if it is waiting for a grant.
    #[must_use]
    pub fn waiting(self) -> Option<Transfer> {
        self.transfer.filter(|transfer| transfer.waiting)
    }

    /// Takes the read-modify-write lock. The lock stays set until
    /// [`Self::unlock_rmw`].
    pub fn lock_rmw(&mut self) {
        self.rmw_lock = true;
    }

    /// Releases the read-modify-write lock.
    pub fn unlock_rmw(&mut self) {
        self.rmw_lock = false;
    }

    /// Opens the only transfer. The caller guarantees none is open.
    pub fn open(&mut self, transfer: Transfer) {
        self.transfer = Some(transfer);
    }

    /// Builds an aligned read.
    #[must_use]
    pub fn read_request(address: u32, size: Size, function_code: u8) -> Transfer {
        Transfer {
            address,
            size: size_bytes(size),
            write: false,
            function_code,
            bytes_left: size_bytes(size),
            data: 0,
            clocks_left: TRANSFER_CLOCKS,
            waiting: false,
            purpose: PURPOSE_DATA,
        }
    }

    /// Builds an instruction-stream prefetch.
    #[must_use]
    pub fn prefetch_request(address: u32, function_code: u8) -> Transfer {
        let mut transfer = Self::read_request(address, Size::Long, function_code);
        transfer.purpose = PURPOSE_PREFETCH;
        transfer
    }

    /// Builds an aligned write.
    #[must_use]
    pub fn write_request(address: u32, size: Size, function_code: u8, data: u32) -> Transfer {
        Transfer {
            address,
            size: size_bytes(size),
            write: true,
            function_code,
            bytes_left: size_bytes(size),
            data,
            clocks_left: TRANSFER_CLOCKS,
            waiting: false,
            purpose: PURPOSE_DATA,
        }
    }

    /// Instruction-stream function code for the current privilege.
    #[must_use]
    pub const fn program_space(registers: &Registers) -> u8 {
        if registers.supervisor() {
            FC_SUPERVISOR_PROGRAM
        } else {
            FC_USER_PROGRAM
        }
    }

    /// Data-space function code for the current privilege.
    #[must_use]
    pub const fn data_space(registers: &Registers) -> u8 {
        if registers.supervisor() {
            FC_SUPERVISOR_DATA
        } else {
            FC_USER_DATA
        }
    }
}

/// True when `address` is aligned for `size`.
#[must_use]
pub const fn aligned(address: u32, size: Size) -> bool {
    match size {
        Size::Byte => true,
        Size::Word => address & 1 == 0,
        Size::Long => address.trailing_zeros() >= 2,
    }
}

const fn size_bytes(size: Size) -> u8 {
    match size {
        Size::Byte => 1,
        Size::Word => 2,
        Size::Long => 4,
    }
}
