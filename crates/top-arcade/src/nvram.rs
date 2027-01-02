// SPDX-License-Identifier: MPL-2.0
//! Board-local persistent storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NvramKind {
    BatterySram,
    Eeprom93c46,
    Eeprom93c56,
    /// A byte-wide EEPROM on the processor bus.
    ParallelEeprom,
    Flash,
    RtcNvram,
    Fram,
    /// An AT28C16, 2 KiB. The image is the array alone.
    Eeprom28c16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvramDecl {
    pub key: &'static str,
    pub kind: NvramKind,
    pub length: usize,
    pub erased: u8,
}
