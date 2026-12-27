// SPDX-License-Identifier: MPL-2.0
//! The memory management unit of the ARM920T: descriptor formats, the table walk, domain
//! and permission checks (parent module, quirk 2).
//!
//! The walk reads descriptors through a callback and cannot report an external abort on a
//! table read. Translation buffers are not modelled: every call walks the tables. Both are
//! later cuts (plan tickets A-09 and A-10).

use super::cp15::{Registers, control};

/// Fault status codes, bits 3:0 of a fault status register (parent module, ref. 2, recalled).
pub mod status {
    pub const TRANSLATION_SECTION: u32 = 0b0101;
    pub const TRANSLATION_PAGE: u32 = 0b0111;
    pub const DOMAIN_SECTION: u32 = 0b1001;
    pub const DOMAIN_PAGE: u32 = 0b1011;
    pub const PERMISSION_SECTION: u32 = 0b1101;
    pub const PERMISSION_PAGE: u32 = 0b1111;
}

/// A translation that did not complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fault {
    /// One of the [`status`] codes.
    pub status: u32,
    /// The domain of the descriptor that faulted; zero when no descriptor was valid.
    pub domain: u32,
}

impl Fault {
    /// The value a fault status register takes: the domain in bits 7:4, the code in 3:0.
    #[must_use]
    pub const fn status_word(self) -> u32 {
        ((self.domain & 0xF) << 4) | (self.status & 0xF)
    }
}

/// A first-level descriptor, selected by bits 1:0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FirstLevel {
    /// 00: no mapping.
    Fault,
    /// 01: a coarse second-level table of 256 entries; `table` is its base (bits 31:10).
    Coarse { table: u32, domain: u32 },
    /// 10: a section of 1 MiB; `base` is bits 31:20, `ap` bits 11:10.
    Section { base: u32, domain: u32, ap: u32 },
    /// 11: a fine second-level table of 1,024 entries; `table` is its base (bits 31:12).
    Fine { table: u32, domain: u32 },
}

impl FirstLevel {
    #[must_use]
    pub const fn decode(descriptor: u32) -> Self {
        let domain = (descriptor >> 5) & 0xF;
        match descriptor & 0b11 {
            0b01 => Self::Coarse {
                table: descriptor & 0xFFFF_FC00,
                domain,
            },
            0b10 => Self::Section {
                base: descriptor & 0xFFF0_0000,
                domain,
                ap: (descriptor >> 10) & 0b11,
            },
            0b11 => Self::Fine {
                table: descriptor & 0xFFFF_F000,
                domain,
            },
            _ => Self::Fault,
        }
    }
}

/// A second-level descriptor, selected by bits 1:0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecondLevel {
    /// 00: no mapping.
    Fault,
    /// 01: a large page of 64 KiB; `ap` holds the four sub-page fields (bits 11:4).
    Large { base: u32, ap: u32 },
    /// 10: a small page of 4 KiB; `ap` holds the four sub-page fields (bits 11:4).
    Small { base: u32, ap: u32 },
    /// 11: a tiny page of 1 KiB; `ap` is the single field (bits 5:4).
    Tiny { base: u32, ap: u32 },
}

impl SecondLevel {
    #[must_use]
    pub const fn decode(descriptor: u32) -> Self {
        match descriptor & 0b11 {
            0b01 => Self::Large {
                base: descriptor & 0xFFFF_0000,
                ap: (descriptor >> 4) & 0xFF,
            },
            0b10 => Self::Small {
                base: descriptor & 0xFFFF_F000,
                ap: (descriptor >> 4) & 0xFF,
            },
            0b11 => Self::Tiny {
                base: descriptor & 0xFFFF_FC00,
                ap: (descriptor >> 4) & 0b11,
            },
            _ => Self::Fault,
        }
    }
}

/// Address of the first-level descriptor of `address`: the table base (bits 31:14 of c2)
/// and the top twelve address bits as a word index.
#[must_use]
pub const fn first_level_address(translation_base: u32, address: u32) -> u32 {
    (translation_base & 0xFFFF_C000) | ((address >> 20) << 2)
}

/// Whether a two-bit access permission allows an access. `control_word` supplies the S and
/// R bits. The encoding 00 with both S and R set is reserved and refused here (parent module,
/// quirk 4).
#[must_use]
pub const fn permits(ap: u32, control_word: u32, privileged: bool, write: bool) -> bool {
    let system = control_word & control::SYSTEM != 0;
    let rom = control_word & control::ROM != 0;
    match ap & 0b11 {
        0b00 => match (system, rom) {
            (true, false) => privileged && !write,
            (false, true) => !write,
            _ => false,
        },
        0b01 => privileged,
        0b10 => privileged || !write,
        _ => true,
    }
}

fn check(
    registers: &Registers,
    domain: u32,
    ap: u32,
    privileged: bool,
    write: bool,
    codes: (u32, u32),
) -> Result<(), Fault> {
    let (domain_code, permission_code) = codes;
    match (registers.domain_access >> ((domain & 0xF) * 2)) & 0b11 {
        // Manager: permissions are not checked.
        0b11 => Ok(()),
        // Client: permissions are checked.
        0b01 => {
            if permits(ap, registers.control, privileged, write) {
                Ok(())
            } else {
                Err(Fault {
                    status: permission_code,
                    domain,
                })
            }
        }
        // No access. The reserved value 10 is treated the same way (U-5310).
        _ => Err(Fault {
            status: domain_code,
            domain,
        }),
    }
}

/// Translate a virtual address by walking the tables. The caller applies the process
/// identifier first ([`Registers::remap`]) and calls this only while the unit is enabled.
///
/// A tiny page found in a coarse table, and a large page whose descriptor is not repeated
/// as the architecture requires, are translated as found: what the macrocell does with them
/// is not specified here (U-5310).
///
/// # Errors
///
/// A [`Fault`] with the translation, domain or permission code of the level that refused.
pub fn translate(
    registers: &Registers,
    address: u32,
    privileged: bool,
    write: bool,
    mut read_word: impl FnMut(u32) -> u32,
) -> Result<u32, Fault> {
    let first = read_word(first_level_address(registers.translation_base, address));
    let (second, domain) = match FirstLevel::decode(first) {
        FirstLevel::Fault => {
            return Err(Fault {
                status: status::TRANSLATION_SECTION,
                domain: 0,
            });
        }
        FirstLevel::Section { base, domain, ap } => {
            let codes = (status::DOMAIN_SECTION, status::PERMISSION_SECTION);
            check(registers, domain, ap, privileged, write, codes)?;
            return Ok(base | (address & 0x000F_FFFF));
        }
        FirstLevel::Coarse { table, domain } => {
            let entry = table | (((address >> 12) & 0xFF) << 2);
            (SecondLevel::decode(read_word(entry)), domain)
        }
        FirstLevel::Fine { table, domain } => {
            let entry = table | (((address >> 10) & 0x3FF) << 2);
            (SecondLevel::decode(read_word(entry)), domain)
        }
    };
    let (physical, ap) = match second {
        SecondLevel::Fault => {
            return Err(Fault {
                status: status::TRANSLATION_PAGE,
                domain,
            });
        }
        SecondLevel::Large { base, ap } => {
            let field = (ap >> (((address >> 14) & 0b11) * 2)) & 0b11;
            (base | (address & 0xFFFF), field)
        }
        SecondLevel::Small { base, ap } => {
            let field = (ap >> (((address >> 10) & 0b11) * 2)) & 0b11;
            (base | (address & 0x0FFF), field)
        }
        SecondLevel::Tiny { base, ap } => (base | (address & 0x03FF), ap),
    };
    let codes = (status::DOMAIN_PAGE, status::PERMISSION_PAGE);
    check(registers, domain, ap, privileged, write, codes)?;
    Ok(physical)
}
