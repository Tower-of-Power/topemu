// SPDX-License-Identifier: MPL-2.0
//! NEO-SMA load-time program ROM decryption (`SmaP`, S-NG-PROT T4, I-NG-SMA1).
//!
//! Pure load-time transform applied to the 9 MiB big-endian normalized `P`
//! region during content preparation in `top-content::neogeo` (ADR-0021, plan
//! decision D6). Normalized bytes reach the core; no SMA decryption runs inside
//! `top-core` or `top-cart`.
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges carrying a NEO-SMA chip \[1]\[2]\[3]:
//!
//! - `kof99`, `kof99h`, `kof99e`, `kof99k` (`sma-p-kof99`)
//! - `garou`, `garouha` (`sma-p-garou`)
//! - `garouh` (`sma-p-garouh`)
//! - `mslug3` (`sma-p-mslug3`)
//! - `mslug3a` (`sma-p-mslug3a`)
//! - `kof2000` (`sma-p-kof2000`)
//!
//! # Overview
//!
//! ```text
//! Recipe token    Variant   (b) block / bits   (b) area           (c) base   Order
//! sma-p-kof99     Kof99     2 KiB (10-bit)     $100000..$6FFFFF   $700000    a, b, c
//! sma-p-garou     Garou     32 KiB (14-bit)    $100000..$8FFFFF   $710000    a, c, b
//! sma-p-garouh    Garouh    32 KiB (14-bit)    $100000..$8FFFFF   $7F8000    a, c, b
//! sma-p-mslug3    Mslug3    64 KiB (15-bit)    $100000..$8FFFFF   $5D0000    a, c, b
//! sma-p-mslug3a   Mslug3a   64 KiB (15-bit)    $100000..$8FFFFF   $5D0000    a, c, b
//! sma-p-kof2000   Kof2000   2 KiB (10-bit)     $100000..$739FFF   $73A000    a, b, c
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Exact region size (S-NG-PROT quirk 13).** The `P` buffer must be
//!    exactly 9 MiB ([`P_BYTES`]); any other length returns
//!    [`SmaTransformError`] without mutating the buffer. The encrypted program
//!    members occupy `$100000..=$8FFFFF` (8 MiB). Bytes `$0C0000..=$0FFFFF`
//!    (the SMA chip's own 256 KiB) are untouched by every step. Bytes
//!    `$000000..=$0BFFFF` (768 KiB) are populated by step (c).
//! 2. **Three big-endian word steps (S-NG-PROT quirk 14).** Every step operates
//!    on big-endian 16-bit words (`word i` at bytes `2i`, `2i+1`). Every
//!    permutation vector lists the **input bit index** (`0` = LSB, MSB first on
//!    the left) placed into each output bit from MSB down to LSB.
//!    - **(a) Data lines.** Pure 16-bit bit permutation (no XOR or inversion)
//!      on every 16-bit word in `$100000..=$8FFFFF`.
//!    - **(c) Fixed part (gather, byte offset `base + 2 * p_c(k)`).** For each
//!      word index `k` in `0..$60000`, `p_c(k)` keeps bit 18 (`$40000`) unchanged
//!      and bijectively permutes bits 17..0. Reads the big-endian word at byte
//!      offset `base + 2 * p_c(k)` and writes it to byte offset `2 * k`.
//!    - **(b) Banked address lines (gather, non-aliasing).** Splits the
//!      variant's step (b) byte area (starting at `$100000`) into blocks of size
//!      `B` (`2 KiB`, `32 KiB`, or `64 KiB`). Copies each block to a scratch
//!      buffer and gathers word `j` from `buf[p_b(j)]`.
//! 3. **Step ordering.** For `garou`, `garouh`, `mslug3`, and `mslug3a`, the
//!    step (c) source overlaps the step (b) area, so step (c) MUST read
//!    post-(a), pre-(b) words (`a, c, b`). For `kof99` and `kof2000`, step (c)
//!    lies strictly outside the step (b) area, so `a, c, b` produces identical
//!    bytes to `a, b, c`. Confidence: `consensus (MAME, FBNeo)` \[1]\[2]\[3].
//!
//! # Known unknowns
//!
//! None for the load-time `SmaP` transform. Runtime register and RNG questions
//! are tracked by U-2431 and U-2432 (`top_neogeo::protection::SmaDevice`).
//!
//! # References
//!
//! 1. S-NG-PROT specification (`crates/top-cart/src/neogeo/protection.rs:382-487`).
//! 2. MAME SMA P transforms (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_sma.cpp:353-498`).
//! 3. `FBNeo` SMA init/transforms (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:7573-8540`).

use std::fmt;
pub use top_cart::neogeo::SmaVariant;

/// Required declared size of a NEO-SMA `P` region (9 MiB).
pub const P_BYTES: usize = 0x90_0000;
/// Start byte offset of the 8 MiB encrypted program area (`$100000`).
pub const ENCRYPTED_START: usize = 0x10_0000;
/// Exclusive end byte offset of the 8 MiB encrypted program area (`$900000`).
pub const ENCRYPTED_END: usize = P_BYTES;
/// Byte length populated by step (c) (`$000000..=$0BFFFF`, 768 KiB = `$60000` words).
pub const FIXED_DEST_LEN: usize = 0x0c_0000;
/// Number of 16-bit words populated by step (c) (`393,216`).
pub const FIXED_DEST_WORDS: usize = FIXED_DEST_LEN / 2;
/// Start byte offset of the SMA chip's own untouched 256 KiB data (`$0C0000`).
pub const SMA_CHIP_DATA_START: usize = 0x0c_0000;
/// Exclusive end byte offset of the SMA chip's own untouched 256 KiB data (`$100000`).
pub const SMA_CHIP_DATA_END: usize = 0x10_0000;

/// Per-variant `SmaP` parameters and hardware-fact permutation vectors \[1]\[2]\[3].
struct SmaPParams {
    /// Step (b) block size in bytes (`2 KiB`, `32 KiB`, or `64 KiB`).
    bank_block_bytes: usize,
    /// Exclusive end byte offset of the step (b) area (starts at `$100000`).
    bank_area_end: usize,
    /// Step (c) base byte offset within the 9 MiB `P` region.
    fixed_base: usize,
    /// Step (a) 16-bit data permutation (input bit indices for out bit 15 down to 0).
    data_perm: [u8; 16],
    /// Step (b) word-index permutation (MSB-to-LSB input bit indices).
    addr_b_perm: &'static [u8],
    /// Step (c) 19-bit word-index permutation (input bit indices for out bit 18 down to 0).
    addr_c_perm: [u8; 19],
}

/// Hardware-fact `SmaP` table indexed by [`SmaVariant::index`] \[1]\[2]\[3].
const SMA_P_TABLE: [SmaPParams; 6] = [
    // Kof99
    SmaPParams {
        bank_block_bytes: 0x0800,
        bank_area_end: 0x70_0000,
        fixed_base: 0x70_0000,
        data_perm: [13, 7, 3, 0, 9, 4, 5, 6, 1, 12, 8, 14, 10, 11, 2, 15],
        addr_b_perm: &[6, 2, 4, 9, 8, 3, 1, 7, 0, 5],
        addr_c_perm: [
            18, 11, 6, 14, 17, 16, 5, 8, 10, 12, 0, 4, 3, 2, 7, 9, 15, 13, 1,
        ],
    },
    // Garou
    SmaPParams {
        bank_block_bytes: 0x8000,
        bank_area_end: 0x90_0000,
        fixed_base: 0x71_0000,
        data_perm: [13, 12, 14, 10, 8, 2, 3, 1, 5, 9, 11, 4, 15, 0, 6, 7],
        addr_b_perm: &[9, 4, 8, 3, 13, 6, 2, 7, 0, 12, 1, 11, 10, 5],
        addr_c_perm: [
            18, 4, 5, 16, 14, 7, 9, 6, 13, 17, 15, 3, 1, 2, 12, 11, 8, 10, 0,
        ],
    },
    // Garouh
    SmaPParams {
        bank_block_bytes: 0x8000,
        bank_area_end: 0x90_0000,
        fixed_base: 0x7f_8000,
        data_perm: [14, 5, 1, 11, 7, 4, 10, 15, 3, 12, 8, 13, 0, 2, 9, 6],
        addr_b_perm: &[12, 8, 1, 7, 11, 3, 13, 10, 6, 9, 5, 4, 0, 2],
        addr_c_perm: [
            18, 5, 16, 11, 2, 6, 7, 17, 3, 12, 8, 14, 4, 0, 9, 1, 10, 15, 13,
        ],
    },
    // Mslug3
    SmaPParams {
        bank_block_bytes: 0x1_0000,
        bank_area_end: 0x90_0000,
        fixed_base: 0x5d_0000,
        data_perm: [4, 11, 14, 3, 1, 13, 0, 7, 2, 8, 12, 15, 10, 9, 5, 6],
        addr_b_perm: &[2, 11, 0, 14, 6, 4, 13, 8, 9, 3, 10, 7, 5, 12, 1],
        addr_c_perm: [
            18, 15, 2, 1, 13, 3, 0, 9, 6, 16, 4, 11, 5, 7, 12, 17, 14, 10, 8,
        ],
    },
    // Mslug3a
    SmaPParams {
        bank_block_bytes: 0x1_0000,
        bank_area_end: 0x90_0000,
        fixed_base: 0x5d_0000,
        data_perm: [2, 11, 12, 14, 9, 3, 1, 4, 13, 7, 6, 8, 10, 15, 0, 5],
        addr_b_perm: &[12, 0, 11, 3, 4, 13, 6, 8, 14, 7, 5, 2, 10, 9, 1],
        addr_c_perm: [
            18, 1, 16, 14, 7, 17, 5, 8, 4, 15, 6, 3, 2, 0, 13, 10, 12, 9, 11,
        ],
    },
    // Kof2000
    SmaPParams {
        bank_block_bytes: 0x0800,
        bank_area_end: 0x73_a000,
        fixed_base: 0x73_a000,
        data_perm: [12, 8, 11, 3, 15, 14, 7, 0, 10, 13, 6, 5, 9, 2, 1, 4],
        addr_b_perm: &[4, 1, 3, 8, 6, 2, 7, 0, 9, 5],
        addr_c_perm: [
            18, 8, 4, 15, 13, 3, 14, 16, 2, 6, 17, 7, 12, 10, 0, 5, 11, 1, 9,
        ],
    },
];

/// Why [`descramble_p`] refused its input buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmaTransformError {
    /// Expected region length in bytes ([`P_BYTES`]).
    pub expected: usize,
    /// Actual length of the supplied buffer.
    pub actual: usize,
}

impl fmt::Display for SmaTransformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "sma-p transform requires {expected} bytes of P, got {actual}",
            expected = self.expected,
            actual = self.actual,
        )
    }
}

impl std::error::Error for SmaTransformError {}

/// Parse a proposed `SmaP` recipe transform token (`sma-p-<variant>`).
///
/// Returns `None` for any token that is not one of the six `SmaP` tokens.
#[must_use]
pub fn parse_token(token: &str) -> Option<SmaVariant> {
    match token {
        "sma-p-kof99" => Some(SmaVariant::Kof99),
        "sma-p-garou" => Some(SmaVariant::Garou),
        "sma-p-garouh" => Some(SmaVariant::Garouh),
        "sma-p-mslug3" => Some(SmaVariant::Mslug3),
        "sma-p-mslug3a" => Some(SmaVariant::Mslug3a),
        "sma-p-kof2000" => Some(SmaVariant::Kof2000),
        _ => None,
    }
}

/// Canonical proposed `SmaP` recipe transform token for `variant`.
#[must_use]
pub const fn token(variant: SmaVariant) -> &'static str {
    variant.p_transform_token()
}

/// Permute bits of `input` according to `perm`, where `perm[0]` selects the
/// input bit placed at the MSB of the output and `perm[perm.len() - 1]` selects
/// the input bit placed at bit 0.
#[inline]
const fn permute_bits(input: usize, perm: &[u8]) -> usize {
    let mut out = 0_usize;
    let mut i = 0_usize;
    while i < perm.len() {
        out = (out << 1) | ((input >> perm[i]) & 1);
        i += 1;
    }
    out
}

/// Permute the 16 data bits of one big-endian word (step (a)).
#[must_use]
pub const fn permute_data_word(variant: SmaVariant, word: u16) -> u16 {
    let perm = &SMA_P_TABLE[variant.index()].data_perm;
    let mut out = 0_u16;
    let mut i = 0_usize;
    while i < 16 {
        out = (out << 1) | ((word >> perm[i]) & 1);
        i += 1;
    }
    out
}

/// Permute a step (b) block-local word index `j` for `variant`.
#[must_use]
pub const fn permute_bank_addr(variant: SmaVariant, index: usize) -> usize {
    permute_bits(index, SMA_P_TABLE[variant.index()].addr_b_perm)
}

/// Permute a step (c) 19-bit word index `k` (keeping bit 18 unchanged) for `variant`.
#[must_use]
pub const fn permute_fixed_addr(variant: SmaVariant, index: usize) -> usize {
    permute_bits(index, &SMA_P_TABLE[variant.index()].addr_c_perm)
}

/// Descramble a 9 MiB NEO-SMA `P` region in place (S-NG-PROT T4, quirks 13–14).
///
/// Steps execute in order (a), (c), (b) so step (c) always reads post-(a),
/// pre-(b) words on `garou`, `garouh`, `mslug3` and `mslug3a` (and yields
/// identical bytes on `kof99` and `kof2000`, where step (c) lies strictly
/// outside the step (b) area).
///
/// # Errors
/// Returns [`SmaTransformError`] if `p.len() != P_BYTES`. On error, `p` is left
/// unmodified.
pub fn descramble_p(p: &mut [u8], variant: SmaVariant) -> Result<(), SmaTransformError> {
    if p.len() != P_BYTES {
        return Err(SmaTransformError {
            expected: P_BYTES,
            actual: p.len(),
        });
    }
    let params = &SMA_P_TABLE[variant.index()];

    // Step (a): pure 16-bit data-line permutation across $100000..=$8FFFFF.
    for pair in p[ENCRYPTED_START..ENCRYPTED_END].chunks_exact_mut(2) {
        let word = u16::from_be_bytes([pair[0], pair[1]]);
        let out = permute_data_word(variant, word);
        let [hi, lo] = out.to_be_bytes();
        pair[0] = hi;
        pair[1] = lo;
    }

    // Step (c): fixed-part gather from byte offset `base + 2 * p_c(k)` into
    // `$000000..=$0BFFFF` (strictly disjoint from all source offsets).
    for k in 0..FIXED_DEST_WORDS {
        let src = params.fixed_base + 2 * permute_fixed_addr(variant, k);
        let dst = 2 * k;
        p[dst] = p[src];
        p[dst + 1] = p[src + 1];
    }

    // Step (b): banked address-line gather per block using a non-aliasing buffer.
    let block_bytes = params.bank_block_bytes;
    let words_per_block = block_bytes / 2;
    let mut scratch = vec![0_u8; block_bytes];
    for block in p[ENCRYPTED_START..params.bank_area_end].chunks_exact_mut(block_bytes) {
        scratch.copy_from_slice(block);
        for j in 0..words_per_block {
            let src = 2 * permute_bank_addr(variant, j);
            let dst = 2 * j;
            block[dst] = scratch[src];
            block[dst + 1] = scratch[src + 1];
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic non-trivial 16-bit marker for word index `i`.
    fn marker(word_index: usize) -> u16 {
        let mixed = word_index
            .wrapping_mul(0x9e37)
            .wrapping_add(word_index >> 9)
            ^ (word_index >> 3)
            ^ 0x5aa5;
        let [lo, hi, ..] = mixed.to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    fn is_perm<const N: usize>(perm: &[u8]) -> bool {
        if perm.len() != N {
            return false;
        }
        let mut seen = [false; N];
        for &bit in perm {
            let idx = usize::from(bit);
            if idx >= N || seen[idx] {
                return false;
            }
            seen[idx] = true;
        }
        true
    }

    #[test]
    fn wrong_length_is_refused_without_mutating_the_buffer() {
        for bad_len in [0, 0x10_0000, 0x80_0000, P_BYTES - 2, P_BYTES + 2] {
            let mut buf = vec![0x5a_u8; bad_len];
            assert_eq!(
                descramble_p(&mut buf, SmaVariant::Kof99),
                Err(SmaTransformError {
                    expected: P_BYTES,
                    actual: bad_len,
                })
            );
            assert!(buf.iter().all(|&b| b == 0x5a));
        }
    }

    #[test]
    fn tokens_parse_and_round_trip() {
        let cases = [
            ("sma-p-kof99", SmaVariant::Kof99),
            ("sma-p-garou", SmaVariant::Garou),
            ("sma-p-garouh", SmaVariant::Garouh),
            ("sma-p-mslug3", SmaVariant::Mslug3),
            ("sma-p-mslug3a", SmaVariant::Mslug3a),
            ("sma-p-kof2000", SmaVariant::Kof2000),
        ];
        for (tok, expected) in cases {
            assert_eq!(parse_token(tok), Some(expected));
            assert_eq!(token(expected), tok);
        }
        for unknown in ["", "sma", "sma-p", "sma-kof99", "kof98-p", "SMA-P-KOF99"] {
            assert_eq!(parse_token(unknown), None);
        }
    }

    #[test]
    fn all_permutation_vectors_are_bijective_distinct_and_in_bounds() {
        let expected_max_c_src = [
            0x7f_7ffe, // kof99
            0x80_fbfe, // garou
            0x8f_6ffe, // garouh
            0x6c_ffee, // mslug3
            0x6c_bffe, // mslug3a
            0x83_9dfe, // kof2000
        ];

        for (i, &variant) in SmaVariant::ALL.iter().enumerate() {
            let params = &SMA_P_TABLE[variant.index()];
            assert!(is_perm::<16>(&params.data_perm), "{variant:?} data_perm");
            assert_eq!(params.addr_c_perm[0], 18, "{variant:?} keeps bit 18");
            assert!(
                is_perm::<19>(&params.addr_c_perm),
                "{variant:?} addr_c_perm"
            );
            let b_bits = params.addr_b_perm.len();
            assert_eq!(params.bank_block_bytes, 2 * (1_usize << b_bits));
            assert!(
                (params.bank_area_end - ENCRYPTED_START).is_multiple_of(params.bank_block_bytes),
                "{variant:?} bank area alignment"
            );
            match b_bits {
                10 => assert!(is_perm::<10>(params.addr_b_perm)),
                14 => assert!(is_perm::<14>(params.addr_b_perm)),
                15 => assert!(is_perm::<15>(params.addr_b_perm)),
                _ => panic!("unexpected step (b) width {b_bits}"),
            }

            // Verify max step (c) source byte offset matches S-NG-PROT table.
            let mut max_src = 0_usize;
            for k in 0..FIXED_DEST_WORDS {
                let p_c = permute_fixed_addr(variant, k);
                assert_eq!((p_c >> 18) & 1, (k >> 18) & 1);
                let src = params.fixed_base + 2 * p_c;
                max_src = max_src.max(src);
            }
            assert_eq!(max_src, expected_max_c_src[i], "{variant:?} max (c) src");
            assert!(max_src + 2 <= P_BYTES);
        }

        // All six variants are pairwise distinct in each of steps (a), (b) and (c).
        for i in 0..SMA_P_TABLE.len() {
            for j in (i + 1)..SMA_P_TABLE.len() {
                assert_ne!(SMA_P_TABLE[i].data_perm, SMA_P_TABLE[j].data_perm);
                assert_ne!(SMA_P_TABLE[i].addr_b_perm, SMA_P_TABLE[j].addr_b_perm);
                assert_ne!(SMA_P_TABLE[i].addr_c_perm, SMA_P_TABLE[j].addr_c_perm);
            }
        }
    }

    #[test]
    fn descramble_preserves_sma_chip_data_and_orders_c_before_b() {
        // Check Garou (step (c) inside step (b) area) and Kof99 (disjoint).
        for variant in [SmaVariant::Kof99, SmaVariant::Garou] {
            let params = &SMA_P_TABLE[variant.index()];
            let mut buf = vec![0_u8; P_BYTES];
            for (word_idx, pair) in buf.chunks_exact_mut(2).enumerate() {
                let [hi, lo] = marker(word_idx).to_be_bytes();
                pair[0] = hi;
                pair[1] = lo;
            }
            let raw = buf.clone();

            descramble_p(&mut buf, variant).unwrap();

            // $0C0000..=$0FFFFF (SMA chip data) is never modified.
            assert_eq!(
                &buf[SMA_CHIP_DATA_START..SMA_CHIP_DATA_END],
                &raw[SMA_CHIP_DATA_START..SMA_CHIP_DATA_END],
                "{variant:?} chip data modified"
            );

            // Step (c) words read post-(a), pre-(b) words at byte offset `base + 2 * p_c(k)`.
            for k in [0_usize, 1, 0x1_2345, 0x3_ffff, 0x4_0000, 0x5_ffff] {
                let src = params.fixed_base + 2 * permute_fixed_addr(variant, k);
                let raw_word = u16::from_be_bytes([raw[src], raw[src + 1]]);
                let expected = permute_data_word(variant, raw_word);
                let got = u16::from_be_bytes([buf[2 * k], buf[2 * k + 1]]);
                assert_eq!(got, expected, "{variant:?} step (c) k={k:#x}");
            }

            // Step (b) block 0 gathers post-(a) words from `ENCRYPTED_START + 2 * p_b(j)`.
            for j in [0_usize, 1, 7, 511, 1023] {
                let src = ENCRYPTED_START + 2 * permute_bank_addr(variant, j);
                let raw_word = u16::from_be_bytes([raw[src], raw[src + 1]]);
                let expected = permute_data_word(variant, raw_word);
                let dst = ENCRYPTED_START + 2 * j;
                let got = u16::from_be_bytes([buf[dst], buf[dst + 1]]);
                assert_eq!(got, expected, "{variant:?} step (b) j={j:#x}");
            }
        }
    }
}
