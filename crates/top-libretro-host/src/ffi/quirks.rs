// SPDX-License-Identifier: MPL-2.0
use top_libretro_abi as abi;

/// Core-declared restrictions on serialized states (ADR-0006 §2.6).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct SerializationQuirks {
    pub incomplete: bool,
    pub must_initialize: bool,
    pub core_variable_size: bool,
    pub single_session: bool,
    pub endian_dependent: bool,
    pub platform_dependent: bool,
}

impl SerializationQuirks {
    /// Decodes core flags. Frontend acknowledgments and unknown bits are ignored.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self {
            incomplete: bits & abi::RETRO_SERIALIZATION_QUIRK_INCOMPLETE != 0,
            must_initialize: bits & abi::RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE != 0,
            core_variable_size: bits & abi::RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE != 0,
            single_session: bits & abi::RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION != 0,
            endian_dependent: bits & abi::RETRO_SERIALIZATION_QUIRK_ENDIAN_DEPENDENT != 0,
            platform_dependent: bits & abi::RETRO_SERIALIZATION_QUIRK_PLATFORM_DEPENDENT != 0,
        }
    }

    /// Encodes the core flags for storage and negotiation.
    #[must_use]
    #[allow(clippy::cast_lossless)] // From is unavailable in const functions on Rust 1.85.
    pub const fn to_bits(self) -> u64 {
        (self.incomplete as u64 * abi::RETRO_SERIALIZATION_QUIRK_INCOMPLETE)
            | (self.must_initialize as u64 * abi::RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE)
            | (self.core_variable_size as u64 * abi::RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE)
            | (self.single_session as u64 * abi::RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION)
            | (self.endian_dependent as u64 * abi::RETRO_SERIALIZATION_QUIRK_ENDIAN_DEPENDENT)
            | (self.platform_dependent as u64 * abi::RETRO_SERIALIZATION_QUIRK_PLATFORM_DEPENDENT)
    }
}
