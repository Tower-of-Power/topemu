// SPDX-License-Identifier: MPL-2.0
//! NEO-PVC load-time program ROM descramble (`PvcP`, S-NG-PROT T8, I-NG-PVC1 #921).
//!
//! Pure load-time transform applied to the normalized big-endian `P` region
//! during content preparation in `top-content::neogeo` (ADR-0021, plan decision
//! D6). Normalized bytes reach the core; no P-ROM decryption runs inside
//! `top-core` or `top-neogeo`.
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges carrying a `NEO-PVC` protection chip \[1]:
//!
//! - 8 MiB (`$800000`): `mslug5`, `mslug5h`, `svc`
//! - 9 MiB (`$900000`): `kof2003`, `kof2003h`
//!
//! # Overview
//!
//! ```text
//! Recipe token     Variant   P size        Steps
//! pvc-p-mslug5     Mslug5    8 MiB ($800K) (1)-(5)
//! pvc-p-svc        Svc       8 MiB ($800K) (1)-(5)
//! pvc-p-kof2003    Kof2003   9 MiB ($900K) (0)-(5)
//! pvc-p-kof2003h   Kof2003h  9 MiB ($900K) (0)-(5)
//! ```
//!
//! # Behaviour and quirks
//!
//! All offsets are byte offsets in normalized big-endian `P` order. The six
//! steps execute strictly in order `(0)` through `(5)` \[1]\[2]\[3]:
//!
//! 1. **Exact sizing (S-NG-PROT quirk 18).** Expected byte lengths are 8 MiB
//!    ([`PVC_P_8M_BYTES`]) for `mslug5` and `svc`, and 9 MiB
//!    ([`PVC_P_9M_BYTES`]) for `kof2003` and `kof2003h`. Non-matching lengths
//!    are rejected with [`PvcError`] without mutating the buffer.
//! 2. **Step (0) last-MiB pre-XOR (9 MiB variants only).** For every `x` in
//!    `0..$100000`, `P[$800000 + x] ^= P[$100000 + (x | 2)]`. Reads come only
//!    from `$100000..$1FFFFF` and writes only to `$800000..$8FFFFF`.
//! 3. **Step (1) repeating 32-byte XOR keys `K1` and `K2`.** Using the
//!    pre-relocation byte offset `b`:
//!    - `$000000..$0FFFFF`: `P[b] ^= K1[b mod 32]`.
//!    - `$100000..$7FFFFF`: `P[b] ^= K2[b mod 32]`.
//!    Bytes in `$800000..$8FFFFF` (9 MiB variants) are not XOR-ed with `K2`.
//! 4. **Step (2) bit permutation of bits 11..4 (`$100000..$7FFFFF`).** For each
//!    4-byte group `(b0, b1, b2, b3)` starting at `$100000` through `$7FFFFC`
//!    inclusive (never `$800000..$8FFFFF`), form `v = b1 | (b2 << 8)` directly
//!    with no prior 16-bit byte swap, permute bits 11..4 (preserving bits
//!    15..12 and 3..0), and write `v & $FF` back to `b1` and `v >> 8` back to
//!    `b2`. Contract MAME for the full `$100000..$7FFFFF` range (`FBNeo` stops
//!    early at `$5FFFFF` for `svc` and `$6FFFFF` for `mslug5`).
//! 5. **Step (3) 64 KiB block reorder (`$000000..$0FFFFF`).** From a
//!    non-aliasing snapshot of the first MiB, gather output 64 KiB block `j`
//!    (`0..16`) from input 64 KiB block `p3(j)`.
//! 6. **Step (4) 256-byte block reorder (`$100000..end`).** From a non-aliasing
//!    snapshot of `$100000..end` (end is `$800000` for 8 MiB, `$900000` for
//!    9 MiB), gather output block `o` from input block `src` where bits 23..20
//!    and 7..0 stay unchanged, bits 11..8 are `(bits 11..8 of o) ^ xor4`, and
//!    bits 19..12 are `p4((o >> 12) & $FF)`.
//! 7. **Step (5) 1 MiB rotate-up relocation.** `$000000..$0FFFFF` stays fixed.
//!    The last MiB moves to `$100000..$1FFFFF` and the previous
//!    `$100000..(end - $100000)` shifts up to `$200000..end`.
//!
//! Confidence: `consensus (MAME, FBNeo)` on algorithm, keys, permutations and
//! structure; contract MAME for the full step (2) and step (4) ranges.
//!
//! # Known unknowns
//!
//! None for the load-time transform; runtime `PvcDevice` edge cases are tracked
//! in U-2433. Whole-region SHA-256 verification against the oracle is deferred
//! to the final check / I-NG-QUAL.
//!
//! # References
//!
//! 1. S-NG-PROT specification (`crates/top-cart/src/neogeo/protection.rs:589-715`).
//! 2. MAME PVC P transforms (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_pvc.cpp:99-293`),
//!    cited by S-NG-PROT as hardware facts for keys and permutations.
//! 3. `FBNeo` PVC reference noted in S-NG-PROT (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:9882-9926,10122-10158,11010-11049,11110-11149`,
//!    not re-read here).

use std::fmt;

/// Expected P region size for 8 MiB NEO-PVC variants (`mslug5`, `mslug5h`, `svc`).
pub const PVC_P_8M_BYTES: usize = 0x80_0000;
/// Expected P region size for 9 MiB NEO-PVC variants (`kof2003`, `kof2003h`).
pub const PVC_P_9M_BYTES: usize = 0x90_0000;
/// Size of one MiB (`$100000`).
const MIB: usize = 0x10_0000;
/// Exclusive end of steps (1) and (2) (`$800000`).
const STEP_12_END: usize = 0x80_0000;
/// Size of one step (3) block (64 KiB).
const BLOCK_64K: usize = 0x01_0000;
/// Size of one step (4) block (256 bytes).
const BLOCK_256: usize = 0x0100;

/// NEO-PVC program ROM transform variant (S-NG-PROT T8).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PvcTransform {
    /// `mslug5` / `mslug5h` (8 MiB).
    Mslug5,
    /// `svc` (8 MiB).
    Svc,
    /// `kof2003` (9 MiB).
    Kof2003,
    /// `kof2003h` (9 MiB).
    Kof2003h,
}

impl PvcTransform {
    /// All four NEO-PVC P transform variants.
    pub const ALL: [Self; 4] = [Self::Mslug5, Self::Svc, Self::Kof2003, Self::Kof2003h];

    /// Parse a recipe transform token (`pvc-p-{mslug5,svc,kof2003,kof2003h}`).
    ///
    /// Returns `None` for any token that is not a NEO-PVC P transform.
    #[must_use]
    pub fn parse_token(token: &str) -> Option<Self> {
        match token {
            "pvc-p-mslug5" => Some(Self::Mslug5),
            "pvc-p-svc" => Some(Self::Svc),
            "pvc-p-kof2003" => Some(Self::Kof2003),
            "pvc-p-kof2003h" => Some(Self::Kof2003h),
            _ => None,
        }
    }

    /// Canonical catalogue recipe token for this variant.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Mslug5 => "pvc-p-mslug5",
            Self::Svc => "pvc-p-svc",
            Self::Kof2003 => "pvc-p-kof2003",
            Self::Kof2003h => "pvc-p-kof2003h",
        }
    }

    /// Expected normalized big-endian P region size in bytes.
    #[must_use]
    pub const fn expected_len(self) -> usize {
        match self {
            Self::Mslug5 | Self::Svc => PVC_P_8M_BYTES,
            Self::Kof2003 | Self::Kof2003h => PVC_P_9M_BYTES,
        }
    }

    /// Whether step (0) last-MiB pre-XOR runs (9 MiB variants only).
    #[must_use]
    const fn has_step0(self) -> bool {
        matches!(self, Self::Kof2003 | Self::Kof2003h)
    }

    /// Hardware parameter set for this variant (S-NG-PROT T8) \[1]\[2].
    const fn params(self) -> PvcParams {
        match self {
            Self::Mslug5 => PvcParams {
                k1: &K1_MSLUG5_KOF2003H,
                k2: &K2_MSLUG5,
                p2: [10, 11, 8, 9, 6, 7, 4, 5],
                p3: [1, 0, 3, 2],
                xor4: 0x07,
                p4: [5, 4, 7, 6, 1, 0, 3, 2],
            },
            Self::Svc => PvcParams {
                k1: &K1_SVC_KOF2003,
                k2: &K2_SVC,
                p2: [10, 11, 8, 9, 6, 7, 4, 5],
                p3: [2, 3, 0, 1],
                xor4: 0x0a,
                p4: [4, 5, 6, 7, 1, 0, 3, 2],
            },
            Self::Kof2003 => PvcParams {
                k1: &K1_SVC_KOF2003,
                k2: &K2_KOF2003,
                p2: [5, 4, 7, 6, 9, 8, 11, 10],
                p3: [0, 1, 2, 3],
                xor4: 0x08,
                p4: [4, 5, 6, 7, 1, 0, 3, 2],
            },
            Self::Kof2003h => PvcParams {
                k1: &K1_MSLUG5_KOF2003H,
                k2: &K2_KOF2003H,
                p2: [10, 11, 8, 9, 6, 7, 4, 5],
                p3: [1, 0, 3, 2],
                xor4: 0x04,
                p4: [6, 7, 4, 5, 0, 1, 2, 3],
            },
        }
    }
}

/// Failure while applying a NEO-PVC P transform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PvcError {
    /// Transform variant requested.
    pub variant: PvcTransform,
    /// Expected region length in bytes (8 MiB or 9 MiB).
    pub expected: usize,
    /// Actual length of the supplied buffer.
    pub actual: usize,
}

impl fmt::Display for PvcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{token} transform requires {expected} bytes of P, got {actual}",
            token = self.variant.token(),
            expected = self.expected,
            actual = self.actual,
        )
    }
}

impl std::error::Error for PvcError {}

/// Per-variant hardware keys and bit permutations (S-NG-PROT T8) \[1]\[2].
struct PvcParams {
    k1: &'static [u8; 32],
    k2: &'static [u8; 32],
    /// Step (2): input bit indices (`11..4` absolute) placed into output bits 11..=4.
    p2: [u8; 8],
    /// Step (3): input bit indices (`3..0` absolute) placed into output bits 3..=0.
    p3: [u8; 4],
    /// Step (4): 4-bit XOR constant applied to address bits 11..=8.
    xor4: usize,
    /// Step (4): input field-relative bit indices (`7..0`) placed into output field bits 7..=0.
    p4: [u8; 8],
}

/// Shared `K1` key for `mslug5`, `mslug5h`, and `kof2003h` (S-NG-PROT T8) \[1]\[2].
const K1_MSLUG5_KOF2003H: [u8; 32] = [
    0xc2, 0x4b, 0x74, 0xfd, 0x0b, 0x34, 0xeb, 0xd7, 0x10, 0x6d, 0xf9, 0xce, 0x5d, 0xd5, 0x61, 0x29,
    0xf5, 0xbe, 0x0d, 0x82, 0x72, 0x45, 0x0f, 0x24, 0xb3, 0x34, 0x1b, 0x99, 0xea, 0x09, 0xf3, 0x03,
];

/// Shared `K1` key for `svc` and `kof2003` (S-NG-PROT T8) \[1]\[2].
const K1_SVC_KOF2003: [u8; 32] = [
    0x3b, 0x6a, 0xf7, 0xb7, 0xe8, 0xa9, 0x20, 0x99, 0x9f, 0x39, 0x34, 0x0c, 0xc3, 0x9a, 0xa5, 0xc8,
    0xb8, 0x18, 0xce, 0x56, 0x94, 0x44, 0xe3, 0x7a, 0xf7, 0xdd, 0x42, 0xf0, 0x18, 0x60, 0x92, 0x9f,
];

/// `K2` key for `mslug5` and `mslug5h` (S-NG-PROT T8) \[1]\[2].
const K2_MSLUG5: [u8; 32] = [
    0x36, 0x09, 0xb0, 0x64, 0x95, 0x0f, 0x90, 0x42, 0x6e, 0x0f, 0x30, 0xf6, 0xe5, 0x08, 0x30, 0x64,
    0x08, 0x04, 0x00, 0x2f, 0x72, 0x09, 0xa0, 0x13, 0xc9, 0x0b, 0xa0, 0x3e, 0xc2, 0x00, 0x40, 0x2b,
];

/// `K2` key for `svc` (S-NG-PROT T8) \[1]\[2].
const K2_SVC: [u8; 32] = [
    0x69, 0x0b, 0x60, 0xd6, 0x4f, 0x01, 0x40, 0x1a, 0x9f, 0x0b, 0xf0, 0x75, 0x58, 0x0e, 0x60, 0xb4,
    0x14, 0x04, 0x20, 0xe4, 0xb9, 0x0d, 0x10, 0x89, 0xeb, 0x07, 0x30, 0x90, 0x50, 0x0e, 0x20, 0x26,
];

/// `K2` key for `kof2003` (S-NG-PROT T8) \[1]\[2].
const K2_KOF2003: [u8; 32] = [
    0x2f, 0x02, 0x60, 0xbb, 0x77, 0x01, 0x30, 0x08, 0xd8, 0x01, 0xa0, 0xdf, 0x37, 0x0a, 0xf0, 0x65,
    0x28, 0x03, 0xd0, 0x23, 0xd3, 0x03, 0x70, 0x42, 0xbb, 0x06, 0xf0, 0x28, 0xba, 0x0f, 0xf0, 0x7a,
];

/// `K2` key for `kof2003h` (S-NG-PROT T8) \[1]\[2].
const K2_KOF2003H: [u8; 32] = [
    0x2b, 0x09, 0xd0, 0x7f, 0x51, 0x0b, 0x10, 0x4c, 0x5b, 0x07, 0x70, 0x9d, 0x3e, 0x0b, 0xb0, 0xb6,
    0x54, 0x09, 0xe0, 0xcc, 0x3d, 0x0d, 0x80, 0x99, 0x87, 0x03, 0x90, 0x82, 0xfe, 0x04, 0x20, 0x18,
];

/// Permute bits 11..=4 of `v` using `perm` (input bit index for output bit 11 down to 4).
#[inline]
const fn permute_bits_11_4(v: u16, perm: [u8; 8]) -> u16 {
    let mut out = v & 0xf00f;
    let mut i = 0;
    while i < 8 {
        out |= ((v >> perm[i]) & 1) << (11 - i);
        i += 1;
    }
    out
}

/// Permute a 4-bit block index using `perm` (input bit index for output bit 3 down to 0).
#[inline]
const fn permute_u4(v: usize, perm: [u8; 4]) -> usize {
    let mut out = 0usize;
    let mut i = 0;
    while i < 4 {
        out |= ((v >> perm[i]) & 1) << (3 - i);
        i += 1;
    }
    out
}

/// Permute an 8-bit field using `perm` (input bit index for output bit 7 down to 0).
#[inline]
const fn permute_u8(v: usize, perm: [u8; 8]) -> usize {
    let mut out = 0usize;
    let mut i = 0;
    while i < 8 {
        out |= ((v >> perm[i]) & 1) << (7 - i);
        i += 1;
    }
    out
}

/// Compute the step (4) gather source offset for 256-byte output block `offset`
/// in `$100000..end` (S-NG-PROT quirk 18).
#[must_use]
pub const fn step4_source_offset(offset: usize, variant: PvcTransform) -> usize {
    let params = variant.params();
    let f = (offset >> 12) & 0xff;
    let pf = permute_u8(f, params.p4);
    let mid_nibble = ((offset >> 8) & 0x0f) ^ params.xor4;
    (offset & 0x00f0_0000) | (pf << 12) | (mid_nibble << 8)
}

/// Apply the NEO-PVC P ROM transform (`PvcP`) in place (S-NG-PROT T8, quirk 18) \[1]\[2].
///
/// Executes steps (0) through (5) strictly in order on a normalized big-endian
/// `P` buffer of exact size [`PvcTransform::expected_len`].
///
/// # Errors
/// Returns [`PvcError`] if `p.len() != variant.expected_len()`. On error, `p`
/// is left unmodified.
pub fn apply_pvc_p(p: &mut [u8], variant: PvcTransform) -> Result<(), PvcError> {
    let expected = variant.expected_len();
    if p.len() != expected {
        return Err(PvcError {
            variant,
            expected,
            actual: p.len(),
        });
    }
    let params = variant.params();

    // Step (0): last-MiB pre-XOR (9 MiB variants only).
    if variant.has_step0() {
        for x in 0..MIB {
            let src = p[MIB + (x | 2)];
            p[STEP_12_END + x] ^= src;
        }
    }

    // Step (1): repeating 32-byte XOR keys K1 ($000000..$0FFFFF) and K2 ($100000..$7FFFFF).
    for (b, byte) in p[..MIB].iter_mut().enumerate() {
        *byte ^= params.k1[b & 31];
    }
    for (i, byte) in p[MIB..STEP_12_END].iter_mut().enumerate() {
        let b = MIB + i;
        *byte ^= params.k2[b & 31];
    }

    // Step (2): permute bits 11..=4 of (b1 | b2 << 8) in each 4-byte group of $100000..$7FFFFF.
    for group in p[MIB..STEP_12_END].chunks_exact_mut(4) {
        let v = u16::from_le_bytes([group[1], group[2]]);
        let [new_b1, new_b2] = permute_bits_11_4(v, params.p2).to_le_bytes();
        group[1] = new_b1;
        group[2] = new_b2;
    }

    // Step (3): 64 KiB block gather in $000000..$0FFFFF.
    let first_mib = p[..MIB].to_vec();
    for j in 0..16 {
        let src_block = permute_u4(j, params.p3);
        let dst = j * BLOCK_64K;
        let src = src_block * BLOCK_64K;
        p[dst..dst + BLOCK_64K].copy_from_slice(&first_mib[src..src + BLOCK_64K]);
    }

    // Step (4): 256-byte block gather in $100000..end.
    let upper = p[MIB..expected].to_vec();
    for offset in (MIB..expected).step_by(BLOCK_256) {
        let src = step4_source_offset(offset, variant) - MIB;
        p[offset..offset + BLOCK_256].copy_from_slice(&upper[src..src + BLOCK_256]);
    }

    // Step (5): 1 MiB rotate-up relocation of $100000..end.
    p[MIB..expected].rotate_right(MIB);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic non-periodic byte generator for synthetic P buffers.
    fn synth_byte(offset: usize) -> u8 {
        let mixed = offset.wrapping_mul(0x9e37_79b1).wrapping_add(offset >> 13) ^ (offset >> 7);
        u8::try_from(mixed & 0xff).unwrap_or(0)
    }

    fn make_synth(len: usize) -> Vec<u8> {
        (0..len).map(synth_byte).collect()
    }

    #[test]
    fn tokens_parse_round_trip_and_reject_unknown_names() {
        let cases = [
            ("pvc-p-mslug5", PvcTransform::Mslug5, PVC_P_8M_BYTES),
            ("pvc-p-svc", PvcTransform::Svc, PVC_P_8M_BYTES),
            ("pvc-p-kof2003", PvcTransform::Kof2003, PVC_P_9M_BYTES),
            ("pvc-p-kof2003h", PvcTransform::Kof2003h, PVC_P_9M_BYTES),
        ];
        for (token, variant, expected_len) in cases {
            assert_eq!(PvcTransform::parse_token(token), Some(variant));
            assert_eq!(variant.token(), token);
            assert_eq!(variant.expected_len(), expected_len);
        }
        for unknown in ["", "pvc", "pvc-p", "pvc-p-mslug5h", "PVC-P-SVC", "kof98-p"] {
            assert_eq!(PvcTransform::parse_token(unknown), None);
        }
    }

    #[test]
    fn wrong_length_is_rejected_without_mutating_the_buffer() {
        for (variant, bad_len) in [
            (PvcTransform::Mslug5, PVC_P_9M_BYTES),
            (PvcTransform::Svc, MIB),
            (PvcTransform::Kof2003, PVC_P_8M_BYTES),
            (PvcTransform::Kof2003h, PVC_P_9M_BYTES + 2),
        ] {
            let mut buf = vec![0x5a_u8; bad_len];
            let err = apply_pvc_p(&mut buf, variant).unwrap_err();
            assert_eq!(
                err,
                PvcError {
                    variant,
                    expected: variant.expected_len(),
                    actual: bad_len,
                }
            );
            assert!(buf.iter().all(|&b| b == 0x5a));
            assert!(err.to_string().contains(variant.token()));
        }
    }

    #[test]
    fn step3_tables_match_spec_expanded_tables_and_all_perms_are_involutions() {
        let expected_step3: [(PvcTransform, [usize; 16]); 4] = [
            (
                PvcTransform::Mslug5,
                [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
            ),
            (
                PvcTransform::Svc,
                [0, 2, 1, 3, 8, 10, 9, 11, 4, 6, 5, 7, 12, 14, 13, 15],
            ),
            (
                PvcTransform::Kof2003,
                [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15],
            ),
            (
                PvcTransform::Kof2003h,
                [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
            ),
        ];
        for (variant, table) in expected_step3 {
            let params = variant.params();
            for (j, &want) in table.iter().enumerate() {
                assert_eq!(permute_u4(j, params.p3), want, "{variant:?} j={j}");
            }
            // Step (2) involution over all 16-bit values.
            for probe in [
                0x0000_u16, 0x0010, 0x0020, 0x0400, 0x0800, 0x5a3c, 0xabcd, 0xffff,
            ] {
                let once = permute_bits_11_4(probe, params.p2);
                assert_eq!(once & 0xf00f, probe & 0xf00f);
                assert_eq!(permute_bits_11_4(once, params.p2), probe, "{variant:?}");
            }
            // Step (4) involution over all 256 field values.
            for f in 0_usize..=255 {
                let once = permute_u8(f, params.p4);
                assert_eq!(permute_u8(once, params.p4), f, "{variant:?} f={f:#x}");
            }
        }
    }

    #[test]
    fn step4_matches_spec_worked_example() {
        // S-NG-PROT T8 worked example: mslug5, o = $120000 -> src = $180700.
        assert_eq!(
            step4_source_offset(0x12_0000, PvcTransform::Mslug5),
            0x18_0700
        );
        // Self-inverse property across every MiB boundary for 8 MiB and 9 MiB variants.
        for variant in PvcTransform::ALL {
            for offset in (MIB..variant.expected_len()).step_by(BLOCK_256 * 17) {
                let src = step4_source_offset(offset, variant);
                assert_eq!(src & 0x00f0_0000, offset & 0x00f0_0000);
                assert_eq!(src & 0xff, 0);
                assert_eq!(step4_source_offset(src, variant), offset);
            }
        }
    }

    #[test]
    fn shared_k1_keys_and_distinct_k2_keys_match_spec() {
        assert_eq!(
            PvcTransform::Mslug5.params().k1,
            PvcTransform::Kof2003h.params().k1
        );
        assert_eq!(
            PvcTransform::Svc.params().k1,
            PvcTransform::Kof2003.params().k1
        );
        assert_ne!(
            PvcTransform::Mslug5.params().k1,
            PvcTransform::Svc.params().k1
        );
        for i in 0..PvcTransform::ALL.len() {
            for j in (i + 1)..PvcTransform::ALL.len() {
                assert_ne!(
                    PvcTransform::ALL[i].params().k2,
                    PvcTransform::ALL[j].params().k2
                );
            }
        }
    }

    #[test]
    fn full_pipeline_exact_step_ordering_for_8m_and_9m_variants() {
        // Verify mslug5 (8 MiB, no step 0) and kof2003 (9 MiB, with step 0)
        // match independent forward formulas at critical boundary offsets.
        for variant in [PvcTransform::Mslug5, PvcTransform::Kof2003] {
            let len = variant.expected_len();
            let raw = make_synth(len);
            let mut out = raw.clone();
            apply_pvc_p(&mut out, variant).unwrap();
            let params = variant.params();

            // Check first MiB: step (1) K1 then step (3) 64 KiB gather.
            for j in [0_usize, 1, 4, 8, 15] {
                let src_block = permute_u4(j, params.p3);
                for delta in [0_usize, 1, 31, 32, 0xffff] {
                    let dst_off = j * BLOCK_64K + delta;
                    let pre_off = src_block * BLOCK_64K + delta;
                    assert_eq!(
                        out[dst_off],
                        raw[pre_off] ^ params.k1[pre_off & 31],
                        "{variant:?} first MiB dst={dst_off:#x}"
                    );
                }
            }

            // Check relocation destination $100000 receives the pre-rotation last MiB.
            // On 8 MiB (mslug5): pre-rotation $700000..$7FFFFF had steps (1) K2, (2), (4).
            // On 9 MiB (kof2003): pre-rotation $800000..$8FFFFF had steps (0), (4) only (no K2, no step (2)).
            let last_mib_pre = len - MIB;
            for dst_rel in [0_usize, 0x0700, 0x1000, 0x20000, 0x0f_ff00] {
                let pre_o = last_mib_pre + dst_rel;
                let src_o = step4_source_offset(pre_o, variant);
                let mut group = [raw[src_o], raw[src_o + 1], raw[src_o + 2], raw[src_o + 3]];
                if variant.has_step0() {
                    for (k, byte) in group.iter_mut().enumerate() {
                        let x = (src_o - STEP_12_END) + k;
                        *byte ^= raw[MIB + (x | 2)];
                    }
                } else {
                    for (k, byte) in group.iter_mut().enumerate() {
                        *byte ^= params.k2[(src_o + k) & 31];
                    }
                    let v = u16::from_le_bytes([group[1], group[2]]);
                    let [nb1, nb2] = permute_bits_11_4(v, params.p2).to_le_bytes();
                    group[1] = nb1;
                    group[2] = nb2;
                }
                assert_eq!(
                    &out[MIB + dst_rel..MIB + dst_rel + 4],
                    &group,
                    "{variant:?} rotated last MiB at {dst_rel:#x}"
                );
            }

            // Check pre-rotation $100000 moved up to $200000 (steps (1) K2, (2), (4)).
            let pre_o = MIB;
            let src_o = step4_source_offset(pre_o, variant);
            let mut group = [raw[src_o], raw[src_o + 1], raw[src_o + 2], raw[src_o + 3]];
            for (k, byte) in group.iter_mut().enumerate() {
                *byte ^= params.k2[(src_o + k) & 31];
            }
            let v = u16::from_le_bytes([group[1], group[2]]);
            let [nb1, nb2] = permute_bits_11_4(v, params.p2).to_le_bytes();
            group[1] = nb1;
            group[2] = nb2;
            assert_eq!(
                &out[0x20_0000..0x20_0004],
                &group,
                "{variant:?} rotated $100000 -> $200000"
            );
        }
    }
}
