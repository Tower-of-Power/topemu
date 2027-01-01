// SPDX-License-Identifier: MPL-2.0
//! CP System III security cartridge: the cipher between flash and the SH-2.
//!
//! # Overview
//! The program is stored enciphered in the boot flash and in SIMM 1/2. The
//! cipher is a fixed XOR stream. Its word depends only on the longword
//! address and on two 32-bit key words, so reading needs no history. Each
//! title has one key pair, kept with its recipe (`top-arcade`,
//! `romset/cps3.rs`). This module holds the function and no key.
//!
//! # Register / port map
//! None. The cipher is transparent and has no control port.
//!
//! | Window | Reader | [`Mode::Program`] | [`Mode::Fetch`] |
//! |---|---|---|---|
//! | 00000000..0007FFFF boot | CPU, all classes | deciphered | deciphered |
//! | 06000000..06FFFFFF program | CPU fetch | deciphered | deciphered |
//! | same | CPU operand | deciphered | raw |
//! | C0000000..C0000FFF data array | CPU fetch | deciphered | deciphered |
//! | same | CPU operand, both ways | raw | raw |
//! | any | SH-2 DMAC, video, PCM | raw | raw |
//!
//! # Behaviour and quirks
//! 1. The sixteen-bit mask repeats in both halves of the longword. Both
//!    halves of an instruction pair therefore use the same mask.
//! 2. The address is the one the program uses, with the cache-through bit
//!    clear. A word in the data array is enciphered for its array address,
//!    so the game copies it there through an operand write unchanged.
//! 3. An access served by the data array never reaches the board bus. The
//!    SH-2 applies [`Cartridge::fetch`] when an instruction word arrives,
//!    after the cache. A line filled in [`Mode::Fetch`] keeps raw bytes, so
//!    an operand that hits it still reads raw.
//! 4. Flash identification and status bytes are not stored data. The board
//!    returns them without the cipher. So does the 04200000 aperture.
//! 5. The bootleg cartridge has no cipher. So has the diagnostic.
//!
//! # Known unknowns
//! U-5680, the silicon that holds the key. It also decides whether the array
//! window covers 4 KiB or only the first 1 KiB of the reference (model: 4 KiB).
//!
//! # References
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:808–842 (mask), 844–855 (boot), 896–902
//!   (modes), 1332–1337 and 2169–2177 (array), 1538–1558 and 2310–2347
//!   (program), 2384–2425 (DMAC). `single-source`.
//! - `observed`: the boot flash of every set of the six titles deciphers to
//!   the reset pair 00000400, 02080000.
//! - `docs/research/cps3/README.md` §1 and §3.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AccessClass {
    Reset,
    Instruction,
    Operand,
    Dma,
}

/// Which CPU reads of the program SIMMs pass through the cipher.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Instructions and operands.
    Program,
    /// Instructions only.
    Fetch,
}

/// The profile identifies the implementation and revision of these pure
/// cartridge read functions. Key words stay outside the snapshot stream.
pub struct Cartridge {
    pub profile: [u8; 16],
    pub key: [u32; 2],
    /// A byte on its way from flash to the board bus.
    pub decode: fn([u32; 2], AccessClass, u32, u8) -> u8,
    /// Mask for both words of a pair as the SH-2 receives it from its cache
    /// or bus. None leaves fetches as they arrive.
    pub fetch: Option<fn([u32; 2], u32) -> u16>,
}

impl Cartridge {
    #[must_use]
    pub const fn keyed(key: [u32; 2], mode: Mode) -> Self {
        match mode {
            Mode::Program => Self {
                profile: *b"CPS3 program 1  ",
                key,
                decode: program_byte,
                fetch: Some(array_word),
            },
            Mode::Fetch => Self {
                profile: *b"CPS3 fetch 1    ",
                key,
                decode: boot_byte,
                fetch: Some(array_or_program_word),
            },
        }
    }
}

const BOOT: core::ops::RangeInclusive<u32> = 0..=0x0007_ffff;
const PROGRAM: core::ops::RangeInclusive<u32> = 0x0600_0000..=0x06ff_ffff;
const ARRAY: core::ops::RangeInclusive<u32> = 0xc000_0000..=0xc000_0fff;

fn program_byte(key: [u32; 2], class: AccessClass, address: u32, byte: u8) -> u8 {
    if class != AccessClass::Dma && (BOOT.contains(&address) || PROGRAM.contains(&address)) {
        unmask(key, address, byte)
    } else {
        byte
    }
}

fn boot_byte(key: [u32; 2], class: AccessClass, address: u32, byte: u8) -> u8 {
    if class != AccessClass::Dma && BOOT.contains(&address) {
        unmask(key, address, byte)
    } else {
        byte
    }
}

fn array_word(key: [u32; 2], address: u32) -> u16 {
    if ARRAY.contains(&address) {
        mask(key, address)
    } else {
        0
    }
}

fn array_or_program_word(key: [u32; 2], address: u32) -> u16 {
    let plain = address & !0x2000_0000;
    if PROGRAM.contains(&plain) {
        mask(key, plain)
    } else {
        array_word(key, address)
    }
}

fn unmask(key: [u32; 2], address: u32, byte: u8) -> u8 {
    byte ^ mask(key, address).to_be_bytes()[usize::from(address & 1 != 0)]
}

/// Two rounds over the halves of the keyed longword address.
pub(crate) fn mask(key: [u32; 2], address: u32) -> u16 {
    let halves = |word: u32| {
        let [a, b, c, d] = word.to_be_bytes();
        (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
    };
    let (high, low) = halves((address & !3) ^ key[0]);
    let (key_high, key_low) = halves(key[1]);
    round(round(!low, key_low) ^ !high, key_high) ^ low ^ key_low
}

const fn round(value: u16, key: u16) -> u16 {
    let sum = value.wrapping_add(value.rotate_left(2));
    sum.rotate_left(4) ^ (sum & (value ^ key))
}
