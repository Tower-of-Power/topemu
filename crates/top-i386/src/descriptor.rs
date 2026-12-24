// SPDX-License-Identifier: MPL-2.0
//! Selectors, segment descriptors and gates \[1, chapters 5, 6, 7 and 9].

use crate::regs::Segment;

/// A selector: index, table and requested level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector(pub u16);

impl Selector {
    /// Byte offset of the descriptor in its table.
    #[must_use]
    pub const fn offset(self) -> u16 {
        self.0 & 0xfff8
    }

    /// Whether the descriptor is in the local table.
    #[must_use]
    pub const fn local(self) -> bool {
        self.0 & 4 != 0
    }

    /// Requested privilege level.
    #[must_use]
    pub const fn rpl(self) -> u8 {
        (self.0 & 3) as u8
    }

    /// Null selector: entry 0 of the global table, whatever its level bits.
    #[must_use]
    pub const fn is_null(self) -> bool {
        self.0 & 0xfffc == 0
    }

    /// Whether the whole 8-byte descriptor is inside a table with this limit.
    #[must_use]
    pub const fn within(self, table_limit: u32) -> bool {
        self.offset() as u32 + 7 <= table_limit
    }

    /// The selector part of an error code: index and table bit, with the
    /// level bits free for `EXT` and `IDT`.
    #[must_use]
    pub const fn error_code(self) -> u16 {
        self.0 & 0xfffc
    }
}

/// The eight bytes of a table entry, as two little-endian halves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    /// Bytes 0-3.
    pub low: u32,
    /// Bytes 4-7.
    pub high: u32,
}

/// What a descriptor describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Data or stack segment.
    Data {
        /// Offsets above the limit are valid instead of those below.
        expand_down: bool,
        /// Writes allowed.
        writable: bool,
    },
    /// Code segment.
    Code {
        /// Runs at the caller's level.
        conforming: bool,
        /// Data reads allowed.
        readable: bool,
    },
    /// Local descriptor table.
    Ldt,
    /// Task state segment.
    Tss {
        /// 80386 format; otherwise the 80286 format.
        wide: bool,
        /// The task is running or waiting on a nested task.
        busy: bool,
    },
    /// Call gate.
    CallGate {
        /// 32-bit offset and parameters.
        wide: bool,
    },
    /// Task gate.
    TaskGate,
    /// Interrupt gate: clears `IF` on entry.
    InterruptGate {
        /// 32-bit offset and frame.
        wide: bool,
    },
    /// Trap gate.
    TrapGate {
        /// 32-bit offset and frame.
        wide: bool,
    },
    /// Types 0, 8, 10 and 13, reserved by the manual.
    Reserved,
}

impl Kind {
    /// Kind from the access byte.
    #[must_use]
    pub const fn from_access(access: u8) -> Self {
        let wide = access & 8 != 0;
        if access & 0x10 != 0 {
            return if access & 8 != 0 {
                Self::Code {
                    conforming: access & 4 != 0,
                    readable: access & 2 != 0,
                }
            } else {
                Self::Data {
                    expand_down: access & 4 != 0,
                    writable: access & 2 != 0,
                }
            };
        }
        match access & 0x0f {
            0x2 => Self::Ldt,
            0x1 | 0x9 => Self::Tss { wide, busy: false },
            0x3 | 0xb => Self::Tss { wide, busy: true },
            0x4 | 0xc => Self::CallGate { wide },
            0x5 => Self::TaskGate,
            0x6 | 0xe => Self::InterruptGate { wide },
            0x7 | 0xf => Self::TrapGate { wide },
            _ => Self::Reserved,
        }
    }
}

impl Descriptor {
    /// Access byte: present, level, type.
    #[must_use]
    pub const fn access(self) -> u8 {
        (self.high >> 8) as u8
    }

    /// Present bit.
    #[must_use]
    pub const fn present(self) -> bool {
        self.access() & 0x80 != 0
    }

    /// Descriptor privilege level.
    #[must_use]
    pub const fn dpl(self) -> u8 {
        (self.access() >> 5) & 3
    }

    /// What it describes.
    #[must_use]
    pub const fn kind(self) -> Kind {
        Kind::from_access(self.access())
    }

    /// Linear base address, from its three fields.
    #[must_use]
    pub const fn base(self) -> u32 {
        (self.low >> 16) | ((self.high & 0xff) << 16) | (self.high & 0xff00_0000)
    }

    /// Limit in bytes. With the granularity bit the 20-bit field counts 4 KiB
    /// pages and the low twelve bits are ones.
    #[must_use]
    pub const fn limit(self) -> u32 {
        let field = (self.low & 0xffff) | (self.high & 0x000f_0000);
        if self.high & 0x0080_0000 != 0 {
            (field << 12) | 0xfff
        } else {
            field
        }
    }

    /// D/B bit.
    #[must_use]
    pub const fn big(self) -> bool {
        self.high & 0x0040_0000 != 0
    }

    /// The hidden part that a load of this descriptor gives.
    #[must_use]
    pub const fn segment(self, selector: Selector) -> Segment {
        Segment {
            base: self.base(),
            limit: self.limit(),
            selector: selector.0,
            access: self.access(),
            big: self.big(),
        }
    }

    /// The gate fields. Meaningful for gate kinds only.
    #[must_use]
    pub const fn gate(self) -> Gate {
        let wide = self.access() & 8 != 0;
        let high = if wide { self.high & 0xffff_0000 } else { 0 };
        Gate {
            selector: Selector((self.low >> 16) as u16),
            offset: (self.low & 0xffff) | high,
            parameters: (self.high & 0x1f) as u8,
        }
    }
}

/// Fields of a call, interrupt, trap or task gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    /// Target code segment, or the task state segment of a task gate.
    pub selector: Selector,
    /// Entry point.
    pub offset: u32,
    /// Stack parameters a call gate copies: words or doublewords.
    pub parameters: u8,
}

impl Segment {
    /// What the segment is.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        Kind::from_access(self.access)
    }

    /// Privilege level of the descriptor.
    #[must_use]
    pub const fn dpl(&self) -> u8 {
        (self.access >> 5) & 3
    }

    /// Whether `bytes` (at least 1) starting at `offset` are all inside the
    /// limit. No operand wraps around the end of the offset range.
    ///
    /// An expand-down segment holds the offsets above its limit, up to `FFFFh`
    /// or `FFFF_FFFFh` by its B bit \[1, section 6.3.1].
    #[must_use]
    pub const fn contains(&self, offset: u32, bytes: u32) -> bool {
        let Some(last) = offset.checked_add(bytes - 1) else {
            return false;
        };
        match self.kind() {
            Kind::Data {
                expand_down: true, ..
            } => {
                let top = if self.big { u32::MAX } else { 0xffff };
                offset > self.limit && last <= top
            }
            _ => last <= self.limit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT_CODE: Descriptor = Descriptor {
        low: 0x0000_ffff,
        high: 0x00cf_9a00,
    };

    #[test]
    fn flat_code_segment() {
        assert_eq!(FLAT_CODE.base(), 0);
        assert_eq!(FLAT_CODE.limit(), u32::MAX);
        assert!(FLAT_CODE.big() && FLAT_CODE.present());
        assert_eq!(FLAT_CODE.dpl(), 0);
        assert_eq!(
            FLAT_CODE.kind(),
            Kind::Code {
                conforming: false,
                readable: true
            }
        );
    }

    #[test]
    fn base_and_limit_fields_are_scattered() {
        let d = Descriptor {
            low: 0x5678_4321,
            high: 0x120a_f234,
        };
        assert_eq!(d.base(), 0x1234_5678);
        assert_eq!(d.limit(), 0x000a_4321);
        assert_eq!(d.dpl(), 3);
    }

    #[test]
    fn gate_offset_depends_on_the_format() {
        let mut d = Descriptor {
            low: 0x0008_5678,
            high: 0x1234_8c03,
        };
        assert_eq!(d.kind(), Kind::CallGate { wide: true });
        assert_eq!(d.gate().offset, 0x1234_5678);
        assert_eq!(d.gate().parameters, 3);
        d.high = 0x1234_8400;
        assert_eq!(d.kind(), Kind::CallGate { wide: false });
        assert_eq!(d.gate().offset, 0x5678);
    }

    #[test]
    fn limits() {
        let mut s = Segment {
            base: 0,
            limit: 0x0fff,
            selector: 0,
            access: 0x93,
            big: false,
        };
        assert!(s.contains(0x0ffc, 4) && !s.contains(0x0ffd, 4));
        s.access = 0x97;
        assert!(!s.contains(0x0fff, 1) && s.contains(0x1000, 4));
        assert!(s.contains(0xfffc, 4) && !s.contains(0xfffd, 4));
        s.big = true;
        assert!(s.contains(0xfffd, 4) && !s.contains(0xffff_fffd, 4));
    }

    #[test]
    fn selectors() {
        assert!(Selector(3).is_null() && !Selector(4).is_null());
        assert!(Selector(8).within(15) && !Selector(8).within(14));
        assert_eq!(Selector(0x1f).error_code(), 0x1c);
    }
}
