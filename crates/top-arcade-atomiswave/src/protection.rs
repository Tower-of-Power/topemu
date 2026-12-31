// SPDX-License-Identifier: MPL-2.0
//! Atomiswave cartridge board logic: the word transform of the G1 DMA path and
//! the key that selects it.
//!
//! # Overview
//!
//! The ROMs of a commercial cartridge do not hold plain data. A gate array on
//! the board restores every 16-bit word that leaves by the G1 DMA path, and
//! also the file origin that the cartridge port reads for itself. Words read
//! by PIO leave as they are stored. The logic has one parameter per game: an
//! 8-bit key that the cartridge CPLD supplies \[1] \[2].
//!
//! The output depends on three things only: the stored word, bits 1 to 16 of
//! its cartridge byte address, and the key. It is a total function. There is no
//! word it refuses, so a refusal can only happen once, when the cartridge is
//! loaded ([`crate::cart::Cartridge::keyed`]).
//!
//! # The transform
//!
//! ```text
//! key bit   7 6          5 4             3 2 1 0
//!           bit order    substitution    final XOR constant
//! ```
//!
//! 1. Reorder the 16 bits of the stored word. The key picks one of four orders
//!    (`BIT_ORDERS`).
//! 2. XOR the result with the low 16 bits of the *word* address, reordered by
//!    one fixed order (`ADDRESS_ORDER`). The pattern therefore repeats every
//!    128 KiB, and the bank of a Type 2 board has no part in it.
//! 3. Split the result into fields of 5, 4, 4 and 3 bits, from bit 0 up, and
//!    replace each field through its own table. The key picks one of four sets
//!    of tables (`SUBSTITUTIONS`).
//! 4. XOR with one of sixteen constants (`FINAL_XOR`).
//!
//! Steps 1 and 2 only move bits, so each is the XOR of what its two bytes
//! give. [`KeyedLogic`] holds them as tables of 256 entries per byte, and
//! step 3 as one table for bits 0 to 8 and one for bits 9 to 15.
//!
//! # The key and the program checksum
//!
//! While program words are transferred, the board adds up the restored bytes,
//! each with its two nibbles exchanged. The low eight bits of the sum must
//! equal the key. The 256-byte cartridge header is not part of the sum \[1].
//! The range is the one the header names (program offset at `+0x60`, length at
//! `+0x68`). `observed`: the rule holds for the 34 dumps listed in both
//! references, with the key that both give.
//!
//! `TopEmu` checks this once, when it loads the cartridge. A wrong key or a
//! changed program byte is refused with its reason. Nothing is substituted.
//!
//! # Rules for keys and tables
//!
//! Owner's decision, 2026-12-31: `TopEmu` treats this device as the established
//! emulators do. The tables below are properties of the chip, and the key of
//! each game is a property of its cartridge CPLD. Both are cited facts in the
//! source, as for the Neo Geo cartridges (ADR-0021). This replaces the earlier
//! rule of this module, which kept both outside the repository.
//!
//! - The key is part of the set's recipe, next to the ROM hashes that identify
//!   the set. It is never searched for or derived from the ROMs, and there is
//!   no default key.
//! - No ROM bytes, no restored program and no patched code are in the tree.
//! - A key that selects a constant nobody has documented is refused.
//!
//! # Known unknowns
//!
//! - Five of the sixteen constants of step 4 (1, 6, 12, 14 and 15). No known
//!   game uses them.
//! - `U-5913`: on the board the checksum also opens the data ROMs. When it
//!   does so, and what a closed ROM returns, is not documented.
//!
//! # References
//!
//! - \[1] MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!   `src/mame/sega/awboard.cpp:22–66` (checksum and data ROM access),
//!   `:176–270` (transform and tables).
//! - \[2] Flycast `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/naomi/awcartridge.cpp:235–355`. Its header says it derives from
//!   MAME, so the two together are one source (`single-source`).
//! - \[3] `docs/research/atomiswave/README.md` §4.

use alloc::boxed::Box;

/// Step 1: for each output bit, from bit 0 up, the stored bit it comes from
/// (\[1] `awboard.cpp:176–270`).
const BIT_ORDERS: [[u8; 16]; 4] = [
    [14, 1, 11, 15, 7, 3, 8, 13, 0, 4, 2, 12, 6, 10, 5, 9],
    [8, 10, 1, 3, 7, 4, 11, 2, 5, 15, 6, 0, 12, 13, 9, 14],
    [4, 5, 9, 6, 1, 13, 7, 11, 10, 0, 14, 12, 8, 15, 2, 3],
    [12, 7, 11, 2, 0, 5, 15, 6, 1, 8, 14, 4, 9, 13, 3, 10],
];

/// Step 2: the same kind of list for the word address (\[1]).
const ADDRESS_ORDER: [u8; 16] = [0, 3, 7, 8, 12, 1, 6, 11, 15, 4, 9, 10, 14, 2, 5, 13];

/// Step 3: one set of substitution tables, named by the bits they replace.
struct Substitution {
    bits_0_to_4: [u8; 32],
    bits_5_to_8: [u8; 16],
    bits_9_to_12: [u8; 16],
    bits_13_to_15: [u8; 8],
}

/// Step 3: the four sets of tables (\[1]).
const SUBSTITUTIONS: [Substitution; 4] = [
    Substitution {
        bits_0_to_4: [
            11, 8, 6, 25, 2, 7, 23, 28, 5, 10, 21, 20, 1, 26, 17, 19, 14, 27, 22, 30, 15, 4, 9, 24,
            31, 3, 16, 12, 0, 18, 29, 13,
        ],
        bits_5_to_8: [13, 5, 9, 6, 4, 2, 11, 10, 12, 0, 8, 1, 3, 14, 15, 7],
        bits_9_to_12: [1, 13, 11, 3, 8, 7, 9, 10, 12, 15, 4, 14, 0, 5, 6, 2],
        bits_13_to_15: [3, 0, 5, 6, 2, 4, 1, 7],
    },
    Substitution {
        bits_0_to_4: [
            9, 15, 28, 7, 13, 24, 2, 23, 21, 1, 22, 16, 18, 8, 17, 31, 27, 6, 30, 12, 4, 20, 5, 19,
            0, 25, 3, 29, 10, 14, 11, 26,
        ],
        bits_5_to_8: [5, 2, 13, 11, 8, 6, 12, 1, 4, 3, 0, 10, 14, 15, 7, 9],
        bits_9_to_12: [11, 6, 10, 0, 12, 1, 8, 14, 2, 9, 13, 3, 7, 4, 15, 5],
        bits_13_to_15: [1, 5, 6, 2, 4, 7, 3, 0],
    },
    Substitution {
        bits_0_to_4: [
            17, 25, 29, 27, 5, 11, 10, 21, 2, 8, 13, 0, 30, 3, 14, 16, 22, 1, 7, 15, 31, 18, 4, 20,
            9, 19, 26, 24, 23, 28, 12, 6,
        ],
        bits_5_to_8: [15, 3, 2, 11, 7, 14, 6, 12, 1, 13, 0, 8, 9, 4, 10, 5],
        bits_9_to_12: [6, 12, 5, 7, 4, 8, 2, 3, 1, 14, 13, 11, 9, 10, 0, 15],
        bits_13_to_15: [5, 1, 0, 3, 4, 6, 2, 7],
    },
    Substitution {
        bits_0_to_4: [
            7, 21, 9, 20, 10, 28, 31, 11, 16, 15, 14, 30, 27, 23, 5, 25, 0, 22, 24, 2, 6, 17, 3,
            18, 4, 12, 13, 19, 26, 1, 29, 8,
        ],
        bits_5_to_8: [10, 6, 5, 1, 13, 0, 9, 2, 15, 14, 7, 11, 8, 3, 12, 4],
        bits_9_to_12: [8, 6, 15, 13, 2, 7, 1, 3, 11, 0, 14, 10, 4, 5, 12, 9],
        bits_13_to_15: [6, 5, 4, 1, 0, 2, 3, 7],
    },
];

/// Step 4: the constants (\[1]). `None` is not documented.
const FINAL_XOR: [Option<u16>; 16] = [
    Some(0x0000),
    None,
    Some(0x97CF),
    Some(0x4BE3),
    Some(0x2255),
    Some(0x8DD6),
    None,
    Some(0xC6A2),
    Some(0xA1E8),
    Some(0xB3BF),
    Some(0x3B1A),
    Some(0x547A),
    None,
    Some(0x935F),
    None,
    None,
];

/// Why a cartridge with a key was refused when it was loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectionError {
    /// The key selects a constant that is not documented.
    UnknownConstant {
        /// The refused key.
        key: u8,
    },
    /// The restored header places the data area outside the cartridge.
    DataBase {
        /// Data-area base from the header.
        base: u32,
    },
    /// The restored header names a program range that the program ROMs do not
    /// hold.
    ProgramRange {
        /// Program offset from the header.
        offset: u32,
        /// Program length from the header.
        bytes: u32,
    },
    /// The sum of the restored program is not the key.
    Checksum {
        /// The key of the recipe.
        key: u8,
        /// The sum of the program.
        sum: u8,
    },
}

impl ProtectionError {
    /// One sentence for the player.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::UnknownConstant { .. } => {
                "The cartridge key selects a board logic setting that is not documented"
            }
            Self::DataBase { .. } | Self::ProgramRange { .. } => {
                "The cartridge header is not valid with the key of this set"
            }
            Self::Checksum { .. } => {
                "The cartridge program does not match the checksum of its key. \
                 The ROM files are damaged or belong to another version"
            }
        }
    }
}

/// The logic between the cartridge ROMs and the G1 DMA path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardLogic {
    /// DMA words leave as they are stored: diagnostic cartridges and boards
    /// without a key.
    Plain,
    /// A commercial cartridge.
    Keyed(Box<KeyedLogic>),
}

impl BoardLogic {
    /// Builds the logic that `key` selects.
    ///
    /// # Errors
    ///
    /// [`ProtectionError::UnknownConstant`] when the key selects one of the
    /// five constants that are not documented.
    pub fn keyed(key: u8) -> Result<Self, ProtectionError> {
        KeyedLogic::new(key).map(|logic| Self::Keyed(Box::new(logic)))
    }

    /// The key, for a commercial cartridge.
    #[must_use]
    pub fn key(&self) -> Option<u8> {
        match self {
            Self::Plain => None,
            Self::Keyed(logic) => Some(logic.key),
        }
    }

    /// The word that the DMA path delivers for `stored`, read from the
    /// cartridge byte address `cart_addr`.
    #[must_use]
    pub fn dma_word(&self, cart_addr: u64, stored: u16) -> u16 {
        match self {
            Self::Plain => stored,
            Self::Keyed(logic) => logic.restore(cart_addr, stored),
        }
    }
}

/// The transform for one key, as lookup tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyedLogic {
    key: u8,
    /// Step 1, by low and high byte of the stored word.
    data: [[u16; 256]; 2],
    /// Step 2, by low and high byte of the word address.
    address: [[u16; 256]; 2],
    /// Step 3 for bits 0 to 8.
    low: [u16; 512],
    /// Step 3 for bits 9 to 15, in place.
    high: [u16; 128],
    /// Step 4.
    constant: u16,
}

impl KeyedLogic {
    fn new(key: u8) -> Result<Self, ProtectionError> {
        let constant =
            FINAL_XOR[usize::from(key & 0x0F)].ok_or(ProtectionError::UnknownConstant { key })?;
        let tables = &SUBSTITUTIONS[usize::from((key >> 4) & 0x03)];
        Ok(Self {
            key,
            data: reorder_tables(&BIT_ORDERS[usize::from(key >> 6)]),
            address: reorder_tables(&ADDRESS_ORDER),
            low: core::array::from_fn(|value| {
                u16::from(tables.bits_0_to_4[value & 0x1F])
                    | (u16::from(tables.bits_5_to_8[value >> 5]) << 5)
            }),
            high: core::array::from_fn(|value| {
                (u16::from(tables.bits_9_to_12[value & 0x0F]) << 9)
                    | (u16::from(tables.bits_13_to_15[value >> 4]) << 13)
            }),
            constant,
        })
    }

    fn restore(&self, cart_addr: u64, stored: u16) -> u16 {
        let [data_low, data_high] = stored.to_le_bytes();
        let [address_low, address_high, ..] = (cart_addr >> 1).to_le_bytes();
        let mixed = self.data[0][usize::from(data_low)]
            ^ self.data[1][usize::from(data_high)]
            ^ self.address[0][usize::from(address_low)]
            ^ self.address[1][usize::from(address_high)];
        (self.low[usize::from(mixed & 0x01FF)] | self.high[usize::from(mixed >> 9)]) ^ self.constant
    }
}

/// The 16-bit result of `order` for every low byte and for every high byte.
fn reorder_tables(order: &[u8; 16]) -> [[u16; 256]; 2] {
    let mut tables = [[0; 256]; 2];
    for (shift, table) in [0, 8].into_iter().zip(&mut tables) {
        for (byte, entry) in (0u16..).zip(table.iter_mut()) {
            *entry = reorder(order, byte << shift);
        }
    }
    tables
}

/// Moves bit `order[n]` of `value` to bit `n`.
fn reorder(order: &[u8; 16], value: u16) -> u16 {
    order
        .iter()
        .enumerate()
        .fold(0, |bits, (to, &from)| bits | (((value >> from) & 1) << to))
}
