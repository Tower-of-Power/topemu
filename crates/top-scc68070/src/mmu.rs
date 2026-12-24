// SPDX-License-Identifier: MPL-2.0
//! Memory management unit of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `8000` | status `MSR`, read-only | 7 not present, 6 stack segment, 5 length violation, 4 access error, 3–0 the segment's S, E, R, W |
//! | `8001` | control `MCR` | 7 enable, 6 number of segments (0: 8, 1: 128) |
//! | `8040 + 8n` | attributes of descriptor `n`, word | 14 S supervisor only, 13 E execute, 12 R read, 11 W write, 6 ST stack |
//! | `8042 + 8n` | length, word | 10–0 blocks of 1 KB |
//! | `8045 + 8n` | segment number, byte | 7 FN valid, 6–0 number |
//! | `8046 + 8n` | base address, word | 13–0, bits 23–10 of the physical address |
//!
//! Unused descriptor bits read 0. Official \[1] §7.3, §7.4. That the unused
//! control bits read 0 as well is inferred.
//!
//! # Behaviour and quirks
//!
//! 1. **Address split.** Bits 9–0 are the offset inside a block. With 8
//!    segments bits 23–21 are the segment number and 20–10 the displacement;
//!    with 128 segments bits 23–17 and 16–10. Official \[1] §7.2.
//! 2. **Left-justified fields.** The segment number is in the top bits of its
//!    field in both modes, so 8 segments use bits 6–4 of the byte. With 128
//!    segments only the top 7 bits of the length count. Official \[1]
//!    §7.3.2, §7.3.4. The unused low bits are ignored here (inferred).
//! 3. **Order of the checks.** Descriptor present, length, permission.
//!    Official \[1] §7.1. The first failure ends the access with a bus error,
//!    asserts the address strobe without data strobes, and is reported in the
//!    status register. The special status word of the frame gets its `BM`
//!    bit from it ([`crate::frame`]).
//! 4. **Length.** A displacement above the length is a violation: the status
//!    text says "exceeds", and only that reading lets the 11-bit field
//!    describe the full 2048 blocks. In a stack segment the length counts
//!    from the top (inferred from "grow from high to low addresses").
//!    [U-4613].
//! 5. **Permission.** Instruction fetches need E, data reads R and writes W.
//!    A segment with S needs the supervisor state. Official \[1] §7.3.1.
//! 6. **Physical address.** Base plus displacement, then the offset. The sum
//!    wraps at 16 MB (inferred from the 14 bits).
//! 7. **What is not translated.** On-chip addresses, the vector read of an
//!    interrupt acknowledge, and DMA cycles. Every other external cycle of
//!    the processor takes one clock more while the MMU is on. Official \[1]
//!    §7.1, §7.4.
//! 8. **Status lifetime.** Each fault replaces the status; nothing else
//!    changes it. Inferred: no text says when it is cleared ([U-4613]).
//!
//! # Known unknowns
//!
//! - [U-4613]: exact length limit, stack segments, status lifetime.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §7 (pages 39–44), Figs. 19–23.
//!
//! [U-4613]: ../../../docs/unknowns/U-4613-cdi-scc68070-mmu-length.md

use top_state::pod_struct;

/// `MSR` bits. The low four are the attributes S, E, R, W.
pub const MSR_NOT_PRESENT: u8 = 0x80;
pub const MSR_STACK: u8 = 0x40;
pub const MSR_LENGTH: u8 = 0x20;
pub const MSR_ACCESS: u8 = 0x10;

/// `MCR` bits.
pub const MCR_ENABLE: u8 = 0x80;
pub const MCR_SEGMENTS_128: u8 = 0x40;

/// Attribute bits of a descriptor.
pub const ATTRIBUTE_SUPERVISOR: u16 = 0x4000;
pub const ATTRIBUTE_EXECUTE: u16 = 0x2000;
pub const ATTRIBUTE_READ: u16 = 0x1000;
pub const ATTRIBUTE_WRITE: u16 = 0x0800;
pub const ATTRIBUTE_STACK: u16 = 0x0040;
/// Implemented bits of the descriptor words.
pub const ATTRIBUTE_MASK: u16 = 0x7840;
pub const LENGTH_MASK: u16 = 0x07ff;
pub const BASE_MASK: u16 = 0x3fff;
/// Segment number byte: a descriptor without this bit does not match.
pub const NUMBER_VALID: u8 = 0x80;

/// What an access does, from the function code of the cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Execute,
    Read,
    Write,
}

impl Access {
    const fn attribute(self) -> u16 {
        match self {
            Self::Execute => ATTRIBUTE_EXECUTE,
            Self::Read => ATTRIBUTE_READ,
            Self::Write => ATTRIBUTE_WRITE,
        }
    }
}

/// The MMU refused an access: the cycle ends in a bus error. The reason is
/// in the status register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fault;

/// One segment descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segment {
    pub attributes: u16,
    pub length: u16,
    pub number: u8,
    pub base: u16,
}

pod_struct!(Segment {
    1 => attributes: u16,
    2 => length: u16,
    3 => number: u8,
    4 => base: u16,
});

impl Default for Segment {
    fn default() -> Self {
        Self::CLEARED
    }
}

impl Segment {
    /// A descriptor with every field zero, which matches nothing.
    pub const CLEARED: Self = Self {
        attributes: 0,
        length: 0,
        number: 0,
        base: 0,
    };

    const fn attribute(self, bit: u16) -> bool {
        self.attributes & bit != 0
    }

    /// Quirk 4, for a displacement and a largest displacement.
    const fn holds(self, displacement: u16, length: u16, last: u16) -> bool {
        if self.attribute(ATTRIBUTE_STACK) {
            displacement >= last - length
        } else {
            displacement <= length
        }
    }
}

/// The registers and the descriptor memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mmu {
    status: u8,
    control: u8,
    segments: [Segment; 8],
}

pod_struct!(Mmu {
    1 => status: u8,
    2 => control: u8,
    3 => segments: [Segment; 8],
});

impl Default for Mmu {
    fn default() -> Self {
        Self::RESET
    }
}

impl Mmu {
    /// Translation off, descriptors zero.
    pub const RESET: Self = Self {
        status: 0,
        control: 0,
        segments: [Segment::CLEARED; 8],
    };

    /// True when translation is on (and bus cycles take one more clock).
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & MCR_ENABLE != 0
    }

    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    pub const fn write_control(&mut self, value: u8) {
        self.control = value & (MCR_ENABLE | MCR_SEGMENTS_128);
    }

    /// Descriptor `index` (0–7).
    #[must_use]
    pub const fn segment(&self, index: u8) -> &Segment {
        &self.segments[(index & 7) as usize]
    }

    /// Reads byte `offset` (0–7) of descriptor `index`. Byte 4 is not
    /// assigned.
    #[must_use]
    pub const fn read_descriptor(&self, index: u8, offset: u8) -> u8 {
        let segment = self.segment(index);
        match offset & 7 {
            0 => segment.attributes.to_be_bytes()[0],
            1 => segment.attributes.to_be_bytes()[1],
            2 => segment.length.to_be_bytes()[0],
            3 => segment.length.to_be_bytes()[1],
            5 => segment.number,
            6 => segment.base.to_be_bytes()[0],
            7 => segment.base.to_be_bytes()[1],
            _ => 0,
        }
    }

    /// Writes byte `offset` (0–7) of descriptor `index`.
    pub const fn write_descriptor(&mut self, index: u8, offset: u8, value: u8) {
        let segment = &mut self.segments[(index & 7) as usize];
        let low = offset & 1 != 0;
        match offset & 7 {
            0 | 1 => {
                segment.attributes = replace_byte(segment.attributes, low, value) & ATTRIBUTE_MASK;
            }
            2 | 3 => segment.length = replace_byte(segment.length, low, value) & LENGTH_MASK,
            5 => segment.number = value,
            6 | 7 => segment.base = replace_byte(segment.base, low, value) & BASE_MASK,
            _ => {}
        }
    }

    /// The physical address of a processor access to the 24-bit `address`.
    /// The caller leaves out the cycles of quirk 7.
    ///
    /// # Errors
    ///
    /// [`Fault`] when no descriptor matches, or the segment is too short or
    /// does not permit the access. The status register then has the reason.
    pub fn translate(
        &mut self,
        address: u32,
        access: Access,
        supervisor: bool,
    ) -> Result<u32, Fault> {
        if !self.enabled() {
            return Ok(address);
        }
        let many = self.control & MCR_SEGMENTS_128 != 0;
        let [_, high, middle, _] = address.to_be_bytes();
        let number_mask = if many { 0x7f } else { 0x70 };
        let number = (high >> 1) & number_mask;
        let last: u16 = if many { 0x7f } else { 0x7ff };
        let displacement = (u16::from_be_bytes([high, middle]) >> 2) & last;

        let found = self
            .segments
            .iter()
            .find(|s| s.number & NUMBER_VALID != 0 && s.number & number_mask == number);
        let Some(segment) = found else {
            return self.fault(MSR_NOT_PRESENT);
        };
        let stack = if segment.attribute(ATTRIBUTE_STACK) {
            MSR_STACK
        } else {
            0
        };
        let length = if many {
            segment.length >> 4
        } else {
            segment.length
        };
        if !segment.holds(displacement, length, last) {
            return self.fault(MSR_LENGTH | stack);
        }
        let permitted = segment.attribute(access.attribute())
            && (supervisor || !segment.attribute(ATTRIBUTE_SUPERVISOR));
        if !permitted {
            let attributes = segment.attributes.to_be_bytes()[0] >> 3;
            return self.fault(MSR_ACCESS | stack | attributes);
        }
        let block = segment.base.wrapping_add(displacement) & BASE_MASK;
        Ok((u32::from(block) << 10) | (address & 0x3ff))
    }

    const fn fault(&mut self, status: u8) -> Result<u32, Fault> {
        self.status = status;
        Err(Fault)
    }
}

const fn replace_byte(word: u16, low: bool, value: u8) -> u16 {
    if low {
        (word & 0xff00) | value as u16
    } else {
        (word & 0x00ff) | ((value as u16) << 8)
    }
}
