// SPDX-License-Identifier: MPL-2.0
//! PC Engine debugger coordinates shared by the workspace and debugger clients.

use super::{AddressSpace, SourceId, TraceCpuMask};
pub use top_bus::pce_observe::BankAddress as PceBankAddress;

pub const PCE_CPU_SOURCE: SourceId = SourceId(0);
pub const PCE_TRACE_CPU: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
pub const PCE_CPU_NAME: &str = "HuC6280";
pub const PCE_LOGICAL_SPACE: AddressSpace = AddressSpace(0);
pub const PCE_PHYSICAL_SPACE: AddressSpace = AddressSpace(1);
pub const PCE_WRAM_SPACE: AddressSpace = AddressSpace(2);
pub const PCE_CARD_SPACE: AddressSpace = AddressSpace(3);
/// Rule coordinates in this space select an MPR index, from 0 to 7.
pub const PCE_MPR_SPACE: AddressSpace = AddressSpace(20);

const PHYSICAL_LISTING: u32 = 0x20_0000;
const ROM_LISTING: u32 = 0x40_0000;
const ROM_END: u32 = ROM_LISTING + 0x100_0000;

/// The coordinate for a PCE listing row, instruction breakpoint or run-to target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceCodeAddress {
    Logical(u16),
    Physical(PceBankAddress),
    /// Linear byte offset in the headerless HuCard image.
    Rom(u32),
}

impl PceCodeAddress {
    #[must_use]
    pub fn from_pc(pc: u32) -> Option<Self> {
        if let Ok(logical) = u16::try_from(pc) {
            Some(Self::Logical(logical))
        } else if (ROM_LISTING..ROM_END).contains(&pc) {
            Some(Self::Rom(pc - ROM_LISTING))
        } else {
            PceBankAddress::from_physical(pc.checked_sub(PHYSICAL_LISTING)?).map(Self::Physical)
        }
    }

    #[must_use]
    pub const fn pc(self) -> u32 {
        match self {
            Self::Logical(logical) => logical as u32,
            Self::Physical(physical) => PHYSICAL_LISTING + physical.physical(),
            Self::Rom(offset) => ROM_LISTING.saturating_add(offset),
        }
    }
}

/// Parse the hexadecimal bank and 13-bit offset of a physical address.
#[must_use]
pub fn parse_pce_bank_address(text: &str) -> Option<PceBankAddress> {
    let (bank, offset) = text.trim().split_once(':')?;
    let bank = u8::try_from(parse_pce_hex(bank)?).ok()?;
    let offset = u16::try_from(parse_pce_hex(offset)?).ok()?;
    PceBankAddress::new(bank, offset)
}

/// Parse a hexadecimal PCE debugger address component.
#[must_use]
pub fn parse_pce_hex(text: &str) -> Option<u64> {
    let text = text.trim();
    let digits = text
        .strip_prefix('$')
        .or_else(|| text.strip_prefix("0x"))
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u64::from_str_radix(digits, 16).ok()
}
