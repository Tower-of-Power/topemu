// SPDX-License-Identifier: MPL-2.0
//! PlayStation firmware images and the ROM region.
//!
//! # Used in
//!
//! - Every console model. Each model shipped with one image; the table
//!   names the models.
//!
//! # Overview
//!
//! The firmware is a 512 KiB ROM at physical address `0x1fc0_0000`, where
//! the processor starts. The user supplies the image. It is known by its
//! SHA-1 value only: file names differ between collections. The machine
//! always runs the image on the emulated processor; no part of it is
//! replaced.
//!
//! This module holds hashes, versions, regions and model numbers. It
//! computes no hash: the caller does that.
//!
//! # Register / port map
//!
//! None: read-only memory.
//!
//! # Behaviour and quirks
//!
//! 1. Models sold in Asia (numbers that end in 3) carry the North American
//!    image \[1].
//! 2. An image that is not in the table is refused, and the error shows its
//!    hash. Images of development stations and of the Video CD model are
//!    not listed: the plan leaves these machines out (decision D1).
//!
//! # Known unknowns
//!
//! None.
//!
//! # References
//!
//! 1. psx-spx, "Kernel (BIOS)", section "BIOS Versions",
//!    <https://psx-spx.consoledev.net/kernelbios/>: versions, dates, models
//!    and CRC-32 values.
//! 2. SHA-1 values: the Redump firmware list, and
//!    `ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/mame/sony/psx.cpp:598-692`,
//!    which gives them next to the CRC-32 values of \[1]. The 4.4 image for
//!    North America is in the Redump list only.

use crate::clock::ConsoleRegion;
use crate::map::FIRMWARE_LEN;
use core::fmt;

/// A firmware image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Firmware {
    /// SHA-1 of the whole image.
    pub sha1: [u8; 20],
    /// Major and minor version.
    pub version: (u8, u8),
    /// The region it was made for.
    pub region: ConsoleRegion,
    /// Model numbers that shipped with it.
    pub models: &'static [u16],
}

/// Turns 40 hexadecimal digits into bytes. Fails to compile in a constant
/// if a digit is wrong.
const fn hash(text: &str) -> [u8; 20] {
    const fn digit(byte: u8) -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => panic!("not a lower-case hexadecimal digit"),
        }
    }
    let text = text.as_bytes();
    assert!(text.len() == 40, "a SHA-1 value has 40 digits");
    let mut out = [0; 20];
    let mut at = 0;
    while at < 20 {
        out[at] = (digit(text[at * 2]) << 4) | digit(text[at * 2 + 1]);
        at += 1;
    }
    out
}

const fn image(
    text: &str,
    version: (u8, u8),
    region: ConsoleRegion,
    models: &'static [u16],
) -> Firmware {
    Firmware {
        sha1: hash(text),
        version,
        region,
        models,
    }
}

use ConsoleRegion::{Europe, Japan, NorthAmerica};

/// Every known retail image, by version and region.
pub static FIRMWARE: [Firmware; 21] = [
    image(
        "343883a7b555646da8cee54aadd2795b6e7dd070",
        (1, 0),
        Japan,
        &[1000],
    ),
    image(
        "b06f4a861f74270be819aa2a07db8d0563a7cc4e",
        (1, 1),
        Japan,
        &[3000],
    ),
    image(
        "649895efd79d14790eabb362e94eb0622093dfb9",
        (2, 0),
        NorthAmerica,
        &[1001],
    ),
    image(
        "20b98f3d80f11cbf5a7bfd0779b0e63760ecc62c",
        (2, 0),
        Europe,
        &[1002],
    ),
    image(
        "e38466a4ba8005fba7e9e3c7b9efeba7205bee3f",
        (2, 1),
        Japan,
        &[3500],
    ),
    image(
        "ca7af30b50d9756cbd764640126c454cff658479",
        (2, 1),
        NorthAmerica,
        &[1001],
    ),
    image(
        "76cf6b1b2a7c571a6ad07f2bac0db6cd8f71e2cc",
        (2, 1),
        Europe,
        &[1002],
    ),
    image(
        "ffa7f9a7fb19d773a0c3985a541c8e5623d2c30d",
        (2, 2),
        Japan,
        &[5000],
    ),
    image(
        "10155d8d6e6e832d6ea66db9bc098321fb5e8ebf",
        (2, 2),
        NorthAmerica,
        &[1001, 5003],
    ),
    image(
        "b6a11579caef3875504fcf3831b8e3922746df2c",
        (2, 2),
        Europe,
        &[1002],
    ),
    image(
        "b05def971d8ec59f346f2d9ac21fb742e3eb6917",
        (3, 0),
        Japan,
        &[5500],
    ),
    image(
        "0555c6fae8906f3f09baf5988f00e55f88e9f30b",
        (3, 0),
        NorthAmerica,
        &[5501, 5503, 7003],
    ),
    image(
        "f6bc2d1f5eb6593de7d089c425ac681d6fffd3f0",
        (3, 0),
        Europe,
        &[5502, 5552],
    ),
    image(
        "77b10118d21ac7ffa9b35f9c4fd814da240eb3e9",
        (4, 0),
        Japan,
        &[7000, 7500, 9000],
    ),
    image(
        "14df4f6c1e367ce097c11deae21566b4fe5647a9",
        (4, 1),
        NorthAmerica,
        &[7001, 7501, 7503, 9001, 9003],
    ),
    image(
        "8d5de56a79954f29e9006929ba3fed9b6a418c1d",
        (4, 1),
        Europe,
        &[7002, 7502, 9002],
    ),
    image(
        "339a48f4fcf63e10b5b867b8c93cfd40945faf6c",
        (4, 3),
        Japan,
        &[100],
    ),
    image(
        "7771d6e90980408f753891648685def6dd42ef6d",
        (4, 4),
        NorthAmerica,
        &[101],
    ),
    image(
        "beb0ac693c0dc26daf5665b3314db81480fa5c7c",
        (4, 4),
        Europe,
        &[102],
    ),
    image(
        "dcffe16bd90a723499ad46c641424981338d8378",
        (4, 5),
        NorthAmerica,
        &[101],
    ),
    image(
        "dbc7339e5d85827c095764fc077b41f78fd2ecae",
        (4, 5),
        Europe,
        &[102],
    ),
];

/// Why an image is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// The image does not have 524,288 bytes. Holds its length.
    Size(usize),
    /// No known image has this SHA-1 value.
    Unknown([u8; 20]),
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(length) => write!(
                f,
                "a PlayStation firmware image has {FIRMWARE_LEN} bytes, this one has {length}"
            ),
            Self::Unknown(sha1) => {
                f.write_str("no known PlayStation firmware image has the SHA-1 value ")?;
                sha1.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }
    }
}

impl core::error::Error for FirmwareError {}

/// Finds an image by its length and its SHA-1 value.
///
/// # Errors
/// Returns [`FirmwareError`] if the length is wrong or the image is not in
/// [`FIRMWARE`] (quirk 2).
pub fn identify(length: usize, sha1: [u8; 20]) -> Result<&'static Firmware, FirmwareError> {
    if length != FIRMWARE_LEN as usize {
        return Err(FirmwareError::Size(length));
    }
    FIRMWARE
        .iter()
        .find(|firmware| firmware.sha1 == sha1)
        .ok_or(FirmwareError::Unknown(sha1))
}
