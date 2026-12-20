// SPDX-License-Identifier: MPL-2.0
//! NEO-PCM2 V-ROM static load transforms: `Pcm2V1` and `Pcm2V2` (S-NG-PROT T5 and T6, #917).
//!
//! Pure load-time transforms applied to the `VA` (ADPCM-A) sample region during
//! content preparation in `top-content::neogeo` (ADR-0021, plan decision D6).
//! Normalized bytes reach the core; no V-ROM decryption runs inside `top-core`
//! or `top-cart`.
//!
//! # Used in
//!
//! Late Neo Geo AES and MVS cartridges carrying a NEO-PCM2 chip \[1]:
//!
//! - **SNK 1999 (`Pcm2V1`, half-swap):** `mslug4`, `mslug4h`, `ms4plus` (block
//!   size 8), `rotd`, `rotdh` (block size 16), `pnyaa`, `pnyaaa` (block size 4).
//! - **Playmore 2002 (`Pcm2V2`, address and data descramble):** `kof2002`,
//!   `kf2k2pls`, `kf2k2pla` (variant 0), `matrim` (variant 1), `mslug5`,
//!   `mslug5h` (variant 2), `svc` (variant 3), `samsho5`, `samsho5a`,
//!   `samsho5h` (variant 4), `kof2003`, `kof2003h` (variant 5), `samsh5sp`,
//!   `samsh5sph`, `samsh5spho` (variant 6).
//!
//! # Overview
//!
//! Every NEO-PCM2 cartridge omits `VB`, so the YM2610 ADPCM-B bus shares the
//! normalized `VA` region (`top-cart::neogeo::pcm_buses` quirk 2) \[1].
//!
//! ```text
//! Recipe token   Transform             Region   Parameters
//! pcm2-v1-4      Pcm2V1(Bytes4)        VA       4-byte half-swap (pnyaa)
//! pcm2-v1-8      Pcm2V1(Bytes8)        VA       8-byte half-swap (mslug4)
//! pcm2-v1-16     Pcm2V1(Bytes16)       VA       16-byte half-swap (rotd)
//! pcm2-v2-0      Pcm2V2(V0)            VA       variant 0 (kof2002)
//! pcm2-v2-1      Pcm2V2(V1)            VA       variant 1 (matrim)
//! pcm2-v2-2      Pcm2V2(V2)            VA       variant 2 (mslug5)
//! pcm2-v2-3      Pcm2V2(V3)            VA       variant 3 (svc)
//! pcm2-v2-4      Pcm2V2(V4)            VA       variant 4 (samsho5)
//! pcm2-v2-5      Pcm2V2(V5)            VA       variant 5 (kof2003)
//! pcm2-v2-6      Pcm2V2(V6)            VA       variant 6 (samsh5sp)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`Pcm2V1` half swap (S-NG-PROT quirk 15).** `VA` is split into blocks of
//!    `B` bytes (`B` = 4, 8 or 16 per recipe). Inside each block the first and
//!    second halves are exchanged: byte `x` moves to `x XOR (B / 2)`. Every
//!    block is processed, including the last block (MAME contract; `FBNeo`
//!    stops one block early and leaves the last block unchanged). Confidence:
//!    `consensus (MAME, FBNeo)` for all blocks before the last, `single-source
//!    (MAME)` for the last block \[1]\[2]\[3]. Unaligned lengths are rejected
//!    with [`Pcm2Error::UnalignedLength`] without mutating the buffer.
//! 2. **`Pcm2V2` address and data descramble (S-NG-PROT quirk 16).** Applies to
//!    the first 16 MiB ([`PCM2_V2_SPAN`]) of `VA`. Every read observes the
//!    unmodified input before any destination byte is written. For each index
//!    `i` in `0..16 MiB`:
//!    - `dest = swap_bits_0_16(i) ^ addr_xor`
//!    - `src = (i + src_offset) mod 16 MiB`
//!    - `out[dest] = input[src] ^ data_xor[dest mod 8]`
//!
//!    Seven constant sets exist (`V0` through `V6`), taken as hardware facts
//!    from the cited reference table \[2]. Variants 2 and 3 share one 8-byte
//!    key, and variants 5 and 6 share one 8-byte key. Confidence: `consensus
//!    (MAME, FBNeo)` \[1]\[2]\[3]. Slices shorter than 16 MiB are rejected with
//!    [`Pcm2Error::RegionTooShort`] without mutating the buffer; bytes at or
//!    above 16 MiB are left untouched.
//! 3. **Pure and deterministic.** Both transforms are deterministic bijections
//!    on their input domain and never inspect BIOS, clock or runtime state.
//!
//! # Known unknowns
//!
//! None specific to the NEO-PCM2 transforms. V-ROM reads past region end are
//! U-2420; physical ADPCM bus routing is U-2421.
//!
//! # References
//!
//! 1. S-NG-PROT specification (`crates/top-cart/src/neogeo/protection.rs:68-69`,
//!    `:123-155`, `:290-310`).
//! 2. MAME NEO-PCM2 constant tables (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_pcm2.cpp:61-76`), cited by
//!    S-NG-PROT as hardware facts for the seven `Pcm2V2` constant sets.
//! 3. `FBNeo` NEO-PCM2 reference noted in S-NG-PROT (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:2203-2270`, not re-read
//!    here).

use std::fmt;

/// Byte span transformed by `Pcm2V2` (16 MiB, the full 24-bit ADPCM address space).
pub const PCM2_V2_SPAN: usize = 16 * 1024 * 1024;

/// Bitmask for modulo-[`PCM2_V2_SPAN`] indexing (`0x00ff_ffff`).
const PCM2_V2_MASK: usize = PCM2_V2_SPAN - 1;

/// Block size for the SNK 1999 NEO-PCM2 half-swap transform (S-NG-PROT T5).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Pcm2V1BlockSize {
    /// 4-byte blocks (`pnyaa`, `pnyaaa`).
    Bytes4 = 4,
    /// 8-byte blocks (`mslug4`, `mslug4h`, `ms4plus`).
    Bytes8 = 8,
    /// 16-byte blocks (`rotd`, `rotdh`).
    Bytes16 = 16,
}

impl Pcm2V1BlockSize {
    /// All valid `Pcm2V1` block sizes.
    pub const ALL: [Self; 3] = [Self::Bytes4, Self::Bytes8, Self::Bytes16];

    /// Block size in bytes (4, 8 or 16).
    #[must_use]
    pub const fn bytes(self) -> usize {
        self as usize
    }

    /// Canonical catalogue recipe token for this block size.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Bytes4 => "pcm2-v1-4",
            Self::Bytes8 => "pcm2-v1-8",
            Self::Bytes16 => "pcm2-v1-16",
        }
    }
}

/// Variant selector for the Playmore 2002 NEO-PCM2 transform (S-NG-PROT T6).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Pcm2V2Variant {
    /// Variant 0 (`kof2002`, `kf2k2pls`, `kf2k2pla`).
    V0 = 0,
    /// Variant 1 (`matrim`).
    V1 = 1,
    /// Variant 2 (`mslug5`, `mslug5h`).
    V2 = 2,
    /// Variant 3 (`svc`).
    V3 = 3,
    /// Variant 4 (`samsho5`, `samsho5a`, `samsho5h`).
    V4 = 4,
    /// Variant 5 (`kof2003`, `kof2003h`).
    V5 = 5,
    /// Variant 6 (`samsh5sp`, `samsh5sph`, `samsh5spho`).
    V6 = 6,
}

impl Pcm2V2Variant {
    /// All seven Playmore NEO-PCM2 variants in S-NG-PROT order.
    pub const ALL: [Self; 7] = [
        Self::V0,
        Self::V1,
        Self::V2,
        Self::V3,
        Self::V4,
        Self::V5,
        Self::V6,
    ];

    /// Numeric variant index (`0..=6`) from S-NG-PROT T6.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical catalogue recipe token for this variant.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::V0 => "pcm2-v2-0",
            Self::V1 => "pcm2-v2-1",
            Self::V2 => "pcm2-v2-2",
            Self::V3 => "pcm2-v2-3",
            Self::V4 => "pcm2-v2-4",
            Self::V5 => "pcm2-v2-5",
            Self::V6 => "pcm2-v2-6",
        }
    }
}

/// One NEO-PCM2 V-ROM load transform (S-NG-PROT T5 or T6).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Pcm2Transform {
    /// SNK 1999 half-swap (`Pcm2V1`).
    V1(Pcm2V1BlockSize),
    /// Playmore 2002 address-and-data descramble (`Pcm2V2`).
    V2(Pcm2V2Variant),
}

impl Pcm2Transform {
    /// Parse a recipe transform token (`pcm2-v1-{4,8,16}` or `pcm2-v2-{0..6}`).
    ///
    /// Returns `None` for any token that is not a NEO-PCM2 transform.
    #[must_use]
    pub fn parse_token(token: &str) -> Option<Self> {
        match token {
            "pcm2-v1-4" => Some(Self::V1(Pcm2V1BlockSize::Bytes4)),
            "pcm2-v1-8" => Some(Self::V1(Pcm2V1BlockSize::Bytes8)),
            "pcm2-v1-16" => Some(Self::V1(Pcm2V1BlockSize::Bytes16)),
            "pcm2-v2-0" => Some(Self::V2(Pcm2V2Variant::V0)),
            "pcm2-v2-1" => Some(Self::V2(Pcm2V2Variant::V1)),
            "pcm2-v2-2" => Some(Self::V2(Pcm2V2Variant::V2)),
            "pcm2-v2-3" => Some(Self::V2(Pcm2V2Variant::V3)),
            "pcm2-v2-4" => Some(Self::V2(Pcm2V2Variant::V4)),
            "pcm2-v2-5" => Some(Self::V2(Pcm2V2Variant::V5)),
            "pcm2-v2-6" => Some(Self::V2(Pcm2V2Variant::V6)),
            _ => None,
        }
    }

    /// Canonical recipe token for this transform.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::V1(block_size) => block_size.token(),
            Self::V2(variant) => variant.token(),
        }
    }
}

/// Failure while applying a NEO-PCM2 V-ROM transform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pcm2Error {
    /// `Pcm2V1` received a `VA` buffer whose length is not a multiple of the block size.
    UnalignedLength {
        /// Actual buffer length in bytes.
        len: usize,
        /// Required block size in bytes (4, 8 or 16).
        block_size: usize,
    },
    /// `Pcm2V2` received a `VA` buffer shorter than the 16 MiB transform span.
    RegionTooShort {
        /// Actual buffer length in bytes.
        len: usize,
        /// Minimum required length ([`PCM2_V2_SPAN`]).
        required: usize,
    },
}

impl fmt::Display for Pcm2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnalignedLength { len, block_size } => write!(
                f,
                "NEO-PCM2 V1 requires a VA length divisible by {block_size}, got {len} bytes"
            ),
            Self::RegionTooShort { len, required } => write!(
                f,
                "NEO-PCM2 V2 requires at least {required} bytes of VA, got {len} bytes"
            ),
        }
    }
}

impl std::error::Error for Pcm2Error {}

/// Hardware constant set for one Playmore NEO-PCM2 (`Pcm2V2`) variant \[2].
#[derive(Clone, Copy, Debug)]
struct Pcm2V2Params {
    /// Additive source offset modulo 16 MiB.
    src_offset: usize,
    /// 24-bit XOR constant applied to the destination address after bit 0/16 exchange.
    addr_xor: usize,
    /// 8-byte key indexed by `destination & 7`.
    data_xor: [u8; 8],
}

/// Constant sets for `Pcm2V2` variants 0 to 6, taken as hardware facts from \[2].
///
/// Variants 2 and 3 share their 8-byte data key, and variants 5 and 6 share theirs.
const PCM2_V2_TABLE: [Pcm2V2Params; 7] = [
    // Variant 0: kof2002, kf2k2pls, kf2k2pla
    Pcm2V2Params {
        src_offset: 0x0000_0000,
        addr_xor: 0x000a_5000,
        data_xor: [0xf9, 0xe0, 0x5d, 0xf3, 0xea, 0x92, 0xbe, 0xef],
    },
    // Variant 1: matrim
    Pcm2V2Params {
        src_offset: 0x00ff_ce20,
        addr_xor: 0x0000_1000,
        data_xor: [0xc4, 0x83, 0xa8, 0x5f, 0x21, 0x27, 0x64, 0xaf],
    },
    // Variant 2: mslug5, mslug5h
    Pcm2V2Params {
        src_offset: 0x00fe_2cf6,
        addr_xor: 0x0004_e001,
        data_xor: [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
    },
    // Variant 3: svc (shares data_xor with variant 2)
    Pcm2V2Params {
        src_offset: 0x00ff_ac28,
        addr_xor: 0x000c_2000,
        data_xor: [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
    },
    // Variant 4: samsho5, samsho5a, samsho5h
    Pcm2V2Params {
        src_offset: 0x00fe_b2c0,
        addr_xor: 0x0000_a000,
        data_xor: [0xcb, 0x29, 0x7d, 0x43, 0xd2, 0x3a, 0xc2, 0xb4],
    },
    // Variant 5: kof2003, kof2003h
    Pcm2V2Params {
        src_offset: 0x00ff_14ea,
        addr_xor: 0x000a_7001,
        data_xor: [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
    },
    // Variant 6: samsh5sp, samsh5sph, samsh5spho (shares data_xor with variant 5)
    Pcm2V2Params {
        src_offset: 0x00ff_b440,
        addr_xor: 0x0000_2000,
        data_xor: [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
    },
];

/// Exchange bits 0 and 16 of a 24-bit index (`0..PCM2_V2_SPAN`).
#[inline]
const fn swap_bits_0_16(index: usize) -> usize {
    let other = index & 0x00fe_fffe;
    let bit0_to_16 = (index & 1) << 16;
    let bit16_to_0 = (index >> 16) & 1;
    other | bit0_to_16 | bit16_to_0
}

/// Apply the SNK 1999 NEO-PCM2 half-swap transform (`Pcm2V1`) in place (S-NG-PROT T5) \[1].
///
/// Splits `va` into consecutive `block_size`-byte blocks and exchanges the
/// first and second half of every block, including the final block (MAME
/// contract).
///
/// # Errors
/// [`Pcm2Error::UnalignedLength`] if `va.len()` is not a multiple of
/// `block_size.bytes()`. On error, `va` is left unmodified.
pub fn apply_pcm2_v1(va: &mut [u8], block_size: Pcm2V1BlockSize) -> Result<(), Pcm2Error> {
    let size = block_size.bytes();
    if !va.len().is_multiple_of(size) {
        return Err(Pcm2Error::UnalignedLength {
            len: va.len(),
            block_size: size,
        });
    }
    let half = size / 2;
    for block in va.chunks_exact_mut(size) {
        let (first, second) = block.split_at_mut(half);
        first.swap_with_slice(second);
    }
    Ok(())
}

/// Apply the Playmore 2002 NEO-PCM2 V-ROM transform (`Pcm2V2`) in place (S-NG-PROT T6) \[1]\[2].
///
/// Transforms the first 16 MiB ([`PCM2_V2_SPAN`]) of `va` using the constant
/// set for `variant`. Any bytes at or beyond 16 MiB are left untouched.
///
/// # Errors
/// [`Pcm2Error::RegionTooShort`] if `va.len() < PCM2_V2_SPAN`. On error, `va`
/// is left unmodified.
pub fn apply_pcm2_v2(va: &mut [u8], variant: Pcm2V2Variant) -> Result<(), Pcm2Error> {
    if va.len() < PCM2_V2_SPAN {
        return Err(Pcm2Error::RegionTooShort {
            len: va.len(),
            required: PCM2_V2_SPAN,
        });
    }
    let params = PCM2_V2_TABLE[variant.index()];
    let span = &mut va[..PCM2_V2_SPAN];
    let mut out = vec![0_u8; PCM2_V2_SPAN];
    for i in 0..PCM2_V2_SPAN {
        let dest = swap_bits_0_16(i) ^ params.addr_xor;
        let src_index = i.wrapping_add(params.src_offset) & PCM2_V2_MASK;
        out[dest] = span[src_index] ^ params.data_xor[dest & 7];
    }
    span.copy_from_slice(&out);
    Ok(())
}

/// Apply either NEO-PCM2 V-ROM transform variant to `va` in place.
///
/// # Errors
/// The [`Pcm2Error`] of [`apply_pcm2_v1`] or [`apply_pcm2_v2`].
pub fn apply_pcm2(va: &mut [u8], transform: Pcm2Transform) -> Result<(), Pcm2Error> {
    match transform {
        Pcm2Transform::V1(block_size) => apply_pcm2_v1(va, block_size),
        Pcm2Transform::V2(variant) => apply_pcm2_v2(va, variant),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic non-periodic byte generator for synthetic 16 MiB vectors.
    #[inline]
    fn synth_byte(index: usize) -> u8 {
        let x = index.wrapping_mul(0x9e37_79b1) ^ (index >> 7) ^ (index >> 16);
        u8::try_from(x & 0xff).unwrap_or(0)
    }

    fn fill_synth(buf: &mut [u8]) {
        for (i, byte) in buf.iter_mut().enumerate() {
            *byte = synth_byte(i);
        }
    }

    /// Independent inverse of `Pcm2V2` derived directly from S-NG-PROT quirk 16:
    /// given a decrypted buffer, recover the original encrypted bytes.
    fn invert_pcm2_v2(decrypted: &[u8], variant: Pcm2V2Variant) -> Vec<u8> {
        let params = PCM2_V2_TABLE[variant.index()];
        let mut recovered = vec![0_u8; PCM2_V2_SPAN];
        for i in 0..PCM2_V2_SPAN {
            let dest = swap_bits_0_16(i) ^ params.addr_xor;
            let src_index = i.wrapping_add(params.src_offset) & PCM2_V2_MASK;
            recovered[src_index] = decrypted[dest] ^ params.data_xor[dest & 7];
        }
        recovered
    }

    #[test]
    fn pcm2_v1_swaps_halves_for_all_three_block_sizes_including_last_block() {
        // S-NG-PROT quirk 15: byte x -> x XOR (B / 2). Last block is processed
        // (MAME contract, single-source (MAME) for the final block; FBNeo skips it).
        let mut b4 = vec![
            0x00, 0x01, 0x02, 0x03, // block 0
            0x10, 0x11, 0x12, 0x13, // block 1 (last block)
        ];
        apply_pcm2_v1(&mut b4, Pcm2V1BlockSize::Bytes4).unwrap();
        assert_eq!(b4, vec![0x02, 0x03, 0x00, 0x01, 0x12, 0x13, 0x10, 0x11]);

        let mut b8 = vec![
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, // block 0
            0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, // block 1 (last block)
        ];
        apply_pcm2_v1(&mut b8, Pcm2V1BlockSize::Bytes8).unwrap();
        assert_eq!(
            b8,
            vec![
                0x04, 0x05, 0x06, 0x07, 0x00, 0x01, 0x02, 0x03, // block 0
                0xa4, 0xa5, 0xa6, 0xa7, 0xa0, 0xa1, 0xa2, 0xa3, // block 1 (last block)
            ]
        );

        let mut b16: Vec<u8> = (0_u8..32).collect();
        apply_pcm2_v1(&mut b16, Pcm2V1BlockSize::Bytes16).unwrap();
        assert_eq!(
            b16,
            vec![
                8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7, // block 0
                24, 25, 26, 27, 28, 29, 30, 31, 16, 17, 18, 19, 20, 21, 22, 23, // block 1
            ]
        );
    }

    #[test]
    fn pcm2_v1_single_block_is_processed_mame_contract() {
        // Explicit regression for S-NG-PROT quirk 15 (single-source (MAME)):
        // a buffer consisting of a single block must still be half-swapped.
        let mut single = vec![0xde, 0xad, 0xbe, 0xef];
        apply_pcm2_v1(&mut single, Pcm2V1BlockSize::Bytes4).unwrap();
        assert_eq!(single, vec![0xbe, 0xef, 0xde, 0xad]);
    }

    #[test]
    fn pcm2_v1_is_an_involution_and_accepts_empty_slice() {
        for block_size in Pcm2V1BlockSize::ALL {
            let mut empty = Vec::new();
            apply_pcm2_v1(&mut empty, block_size).unwrap();
            assert!(empty.is_empty());

            let original: Vec<u8> = (0_u8..64).map(|x| x.wrapping_mul(37) ^ 0x5a).collect();
            let mut data = original.clone();
            apply_pcm2_v1(&mut data, block_size).unwrap();
            assert_ne!(data, original);
            apply_pcm2_v1(&mut data, block_size).unwrap();
            assert_eq!(data, original);
        }
    }

    #[test]
    fn pcm2_v1_rejects_unaligned_lengths_without_mutation() {
        for (block_size, bad_len) in [
            (Pcm2V1BlockSize::Bytes4, 1),
            (Pcm2V1BlockSize::Bytes4, 6),
            (Pcm2V1BlockSize::Bytes8, 4),
            (Pcm2V1BlockSize::Bytes8, 12),
            (Pcm2V1BlockSize::Bytes16, 8),
            (Pcm2V1BlockSize::Bytes16, 17),
        ] {
            let original: Vec<u8> = (0..bad_len)
                .map(|i| u8::try_from((i * 13) & 0xff).unwrap_or(0))
                .collect();
            let mut data = original.clone();
            let err = apply_pcm2_v1(&mut data, block_size).unwrap_err();
            assert_eq!(
                err,
                Pcm2Error::UnalignedLength {
                    len: bad_len,
                    block_size: block_size.bytes(),
                }
            );
            assert_eq!(data, original);
        }
    }

    #[test]
    fn swap_bits_0_16_exchanges_only_bits_0_and_16() {
        assert_eq!(swap_bits_0_16(0x0000_0000), 0x0000_0000);
        assert_eq!(swap_bits_0_16(0x0000_0001), 0x0001_0000);
        assert_eq!(swap_bits_0_16(0x0001_0000), 0x0000_0001);
        assert_eq!(swap_bits_0_16(0x0001_0001), 0x0001_0001);
        assert_eq!(swap_bits_0_16(0x00fe_fffe), 0x00fe_fffe);
        assert_eq!(swap_bits_0_16(0x00ff_ffff), 0x00ff_ffff);
        assert_eq!(swap_bits_0_16(0x00aa_55aa), 0x00aa_55aa);
        assert_eq!(swap_bits_0_16(0x00aa_55ab), 0x00ab_55aa);
        assert_eq!(swap_bits_0_16(0x00ab_55aa), 0x00aa_55ab);
    }

    #[test]
    fn pcm2_v2_matches_hand_derived_vectors_for_all_seven_variants() {
        // Hand-derived expectations for every variant (V0..V6) at critical indices:
        // - i = 0, 1, 0x10000, 0x10001 (bit 0/16 swap + addr_xor)
        // - i = 0x00ff_ffff (modulo 16 MiB wrap-around)
        // - i producing dest & 7 in 0..8 (exercises all 8 bytes of data_xor)
        let mut buf = vec![0_u8; PCM2_V2_SPAN];

        // Independent constant table copy to verify every variant against S-NG-PROT T6.
        let expected_constants: [(Pcm2V2Variant, usize, usize, [u8; 8]); 7] = [
            (
                Pcm2V2Variant::V0,
                0x0000_0000,
                0x000a_5000,
                [0xf9, 0xe0, 0x5d, 0xf3, 0xea, 0x92, 0xbe, 0xef],
            ),
            (
                Pcm2V2Variant::V1,
                0x00ff_ce20,
                0x0000_1000,
                [0xc4, 0x83, 0xa8, 0x5f, 0x21, 0x27, 0x64, 0xaf],
            ),
            (
                Pcm2V2Variant::V2,
                0x00fe_2cf6,
                0x0004_e001,
                [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
            ),
            (
                Pcm2V2Variant::V3,
                0x00ff_ac28,
                0x000c_2000,
                [0xc3, 0xfd, 0x81, 0xac, 0x6d, 0xe7, 0xbf, 0x9e],
            ),
            (
                Pcm2V2Variant::V4,
                0x00fe_b2c0,
                0x0000_a000,
                [0xcb, 0x29, 0x7d, 0x43, 0xd2, 0x3a, 0xc2, 0xb4],
            ),
            (
                Pcm2V2Variant::V5,
                0x00ff_14ea,
                0x000a_7001,
                [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
            ),
            (
                Pcm2V2Variant::V6,
                0x00ff_b440,
                0x0000_2000,
                [0x4b, 0xa4, 0x63, 0x46, 0xf0, 0x91, 0xea, 0x62],
            ),
        ];

        // Check shared 8-byte keys stated in S-NG-PROT quirk 16.
        assert_eq!(PCM2_V2_TABLE[2].data_xor, PCM2_V2_TABLE[3].data_xor);
        assert_eq!(PCM2_V2_TABLE[5].data_xor, PCM2_V2_TABLE[6].data_xor);

        for (variant, src_offset, addr_xor, data_xor) in expected_constants {
            fill_synth(&mut buf);
            apply_pcm2_v2(&mut buf, variant).unwrap();

            // Probe indices covering bits 0/16, wrap boundary, and all 8 key lanes.
            let wrap_zero = (PCM2_V2_SPAN - src_offset) & PCM2_V2_MASK;
            let probes = [
                0x0000_0000,
                0x0000_0001,
                0x0000_0002,
                0x0000_0003,
                0x0000_0004,
                0x0000_0005,
                0x0000_0006,
                0x0000_0007,
                0x0001_0000,
                0x0001_0001,
                0x0001_0002,
                0x0001_0004,
                0x0001_0006,
                0x00ff_ffff,
                wrap_zero,
                (wrap_zero + 1) & PCM2_V2_MASK,
            ];
            for i in probes {
                let swapped = (i & 0x00fe_fffe) | ((i & 1) << 16) | ((i >> 16) & 1);
                let dest = swapped ^ addr_xor;
                let src = (i + src_offset) & PCM2_V2_MASK;
                let expected = synth_byte(src) ^ data_xor[dest & 7];
                assert_eq!(
                    buf[dest], expected,
                    "variant {variant:?} mismatch at i={i:#x} -> dest={dest:#x}"
                );
            }
        }
    }

    #[test]
    fn pcm2_v2_is_bijective_and_inverts_exactly_across_full_16_mib() {
        // Test V0 (zero offset, even addr_xor), V2 (odd addr_xor, non-zero offset),
        // and V5 (odd addr_xor, shared key).
        for variant in [Pcm2V2Variant::V0, Pcm2V2Variant::V2, Pcm2V2Variant::V5] {
            let mut original = vec![0_u8; PCM2_V2_SPAN];
            fill_synth(&mut original);

            let mut transformed = original.clone();
            apply_pcm2_v2(&mut transformed, variant).unwrap();
            assert_ne!(transformed, original);

            let recovered = invert_pcm2_v2(&transformed, variant);
            assert_eq!(recovered, original);
        }
    }

    #[test]
    fn pcm2_v2_leaves_bytes_beyond_16_mib_untouched() {
        let mut data = vec![0_u8; PCM2_V2_SPAN + 32];
        fill_synth(&mut data[..PCM2_V2_SPAN]);
        let tail: Vec<u8> = (0_u8..32).map(|x| x ^ 0xa5).collect();
        data[PCM2_V2_SPAN..].copy_from_slice(&tail);

        apply_pcm2_v2(&mut data, Pcm2V2Variant::V0).unwrap();

        // Trailing bytes above 16 MiB must remain untouched.
        assert_eq!(&data[PCM2_V2_SPAN..], tail.as_slice());
        // Spot-check transformed head: i = 0 -> dest = 0x0a5000, src = 0, key[0] = 0xf9.
        assert_eq!(data[0x000a_5000], synth_byte(0) ^ 0xf9);
    }

    #[test]
    fn pcm2_v2_rejects_regions_shorter_than_16_mib_without_mutation() {
        for bad_len in [0, 16, 4096, PCM2_V2_SPAN - 1] {
            let mut data = vec![0x5c_u8; bad_len];
            let err = apply_pcm2_v2(&mut data, Pcm2V2Variant::V0).unwrap_err();
            assert_eq!(
                err,
                Pcm2Error::RegionTooShort {
                    len: bad_len,
                    required: PCM2_V2_SPAN,
                }
            );
            assert!(data.iter().all(|&b| b == 0x5c));
        }
    }

    #[test]
    fn tokens_parse_and_round_trip_and_reject_unknown_names() {
        let cases = [
            ("pcm2-v1-4", Pcm2Transform::V1(Pcm2V1BlockSize::Bytes4)),
            ("pcm2-v1-8", Pcm2Transform::V1(Pcm2V1BlockSize::Bytes8)),
            ("pcm2-v1-16", Pcm2Transform::V1(Pcm2V1BlockSize::Bytes16)),
            ("pcm2-v2-0", Pcm2Transform::V2(Pcm2V2Variant::V0)),
            ("pcm2-v2-1", Pcm2Transform::V2(Pcm2V2Variant::V1)),
            ("pcm2-v2-2", Pcm2Transform::V2(Pcm2V2Variant::V2)),
            ("pcm2-v2-3", Pcm2Transform::V2(Pcm2V2Variant::V3)),
            ("pcm2-v2-4", Pcm2Transform::V2(Pcm2V2Variant::V4)),
            ("pcm2-v2-5", Pcm2Transform::V2(Pcm2V2Variant::V5)),
            ("pcm2-v2-6", Pcm2Transform::V2(Pcm2V2Variant::V6)),
        ];
        for (token, expected) in cases {
            assert_eq!(Pcm2Transform::parse_token(token), Some(expected));
            assert_eq!(expected.token(), token);
        }

        for unknown in [
            "",
            "pcm2",
            "pcm2-v1",
            "pcm2-v1-2",
            "pcm2-v1-32",
            "pcm2-v2",
            "pcm2-v2-7",
            "PCM2-V1-8",
            "pcm2_v1_8",
            "cmc42",
        ] {
            assert_eq!(Pcm2Transform::parse_token(unknown), None);
        }
    }

    #[test]
    fn apply_pcm2_dispatches_and_errors_format_cleanly() {
        let mut v1 = vec![1, 2, 3, 4, 5, 6, 7, 8];
        apply_pcm2(&mut v1, Pcm2Transform::V1(Pcm2V1BlockSize::Bytes8)).unwrap();
        assert_eq!(v1, vec![5, 6, 7, 8, 1, 2, 3, 4]);

        let unaligned = Pcm2Error::UnalignedLength {
            len: 6,
            block_size: 4,
        };
        assert!(unaligned.to_string().contains('6'));
        assert!(unaligned.to_string().contains('4'));

        let short = Pcm2Error::RegionTooShort {
            len: 1024,
            required: PCM2_V2_SPAN,
        };
        assert!(short.to_string().contains("1024"));
    }
}
