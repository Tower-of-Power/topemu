// SPDX-License-Identifier: MPL-2.0
//! KOF2002-family load-time program ROM block reorder: `K2k2P` (S-NG-PROT T7, #919).
//!
//! Pure load-time transform applied to the big-endian normalized `P` region
//! during content preparation in `top-content::neogeo` (ADR-0021, plan
//! decision D6). Normalized bytes reach the core; no P-ROM reordering runs
//! inside `top-core` or `top-cart`.
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges of the KOF2002 family carrying Playmore
//! PCM2 and CMC50 boards (outside SMA and PVC) \[1]:
//!
//! - **Order A (`k2k2-p-a`):** `kof2002`, `kf2k2pls`, `kf2k2pla`, `matrim`
//!   (5 MiB span; first MiB unchanged, eight 512 KiB blocks in
//!   `$100000..$4FFFFF` reordered).
//! - **Order B (`k2k2-p-b`):** `samsho5`, `samsho5a`, `samsho5h`
//!   (8 MiB span; all sixteen 512 KiB blocks in `$000000..$7FFFFF` reordered).
//! - **Order C (`k2k2-p-c`):** `samsh5sp`, `samsh5sph`, `samsh5spho`
//!   (8 MiB span; all sixteen 512 KiB blocks in `$000000..$7FFFFF` reordered).
//!
//! # Overview
//!
//! ```text
//! Recipe token   Transform     Region   Span      Unchanged prefix
//! k2k2-p-a       K2k2P(A)      P        5 MiB     $000000..$0FFFFF
//! k2k2-p-b       K2k2P(B)      P        8 MiB     none (blocks 0, 1 are identity)
//! k2k2-p-c       K2k2P(C)      P        8 MiB     none (blocks 0, 1 are identity)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Pure gather reorder (S-NG-PROT quirk 17).** Cuts `P` (after
//!    `WordSwap` load steps) into 512 KiB ([`K2K2_BLOCK_BYTES`]) blocks and
//!    gathers each output block from a non-aliasing snapshot:
//!    `output_block[j] = input_block[s[j]]`. No XOR, bit swap, or extra pass
//!    is performed. None of the three orders is an involution (verified by the
//!    double-apply unit test), so the snapshot is mandatory.
//! 2. **No cross-region ordering constraint.** `K2k2P` acts solely on `P` and
//!    has no ordering constraint with `Cmc50M1`, `CmcC`, `CmcS`, or `Pcm2V2`.
//! 3. **Block tables (hardware facts, S-NG-PROT T7) \[1]\[2]\[3].**
//!    - Order A (0-based relative to `$100000`):
//!      `[2, 5, 6, 3, 0, 7, 4, 1]`.
//!    - Order B (0-based relative to `$000000`):
//!      `[0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7]`.
//!    - Order C (0-based relative to `$000000`):
//!      `[0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3]`.
//! 4. **Sizing and trailing bytes.** Lengths shorter than the order's permuted
//!    span (`5 MiB` for Order A, `8 MiB` for Orders B and C) fail with
//!    [`K2k2Error::RegionTooShort`] and lengths not aligned to 512 KiB fail
//!    with [`K2k2Error::UnalignedLength`], in both cases without mutating the
//!    buffer. Unlike `SmaP` and `PvcP`, larger aligned buffers are accepted and
//!    any trailing bytes past the permuted span are left untouched.
//! 5. **No runtime device.** The KOF2002-family PROG board uses the plain P
//!    bank latch (`top-cart::neogeo`).
//! 6. **Confidence.** `consensus (MAME, FBNeo)` \[1]\[2]\[3].
//!
//! # Known unknowns
//!
//! None for the `K2k2P` load-time transform.
//!
//! # References
//!
//! 1. S-NG-PROT specification (`crates/top-cart/src/neogeo/protection.rs:70`,
//!    `:126-133`, `:153-154`, `:533-587`).
//! 2. MAME KOF2002-family block orders (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_kof2k2.cpp:25-70`), cited by
//!    S-NG-PROT T7 (not re-read here).
//! 3. `FBNeo` KOF2002-family block orders noted in S-NG-PROT T7 (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:2203-2219,10627-10631,11503-11507`,
//!    not re-read here).

use std::fmt;

/// Block size of every `K2k2P` permutation (512 KiB).
pub const K2K2_BLOCK_BYTES: usize = 0x08_0000;

/// Byte offset where the Order A permuted region begins (1 MiB).
pub const K2K2_ORDER_A_BASE: usize = 0x10_0000;

/// Minimum required and permuted `P` span for Order A (5 MiB).
pub const K2K2_ORDER_A_SPAN: usize = 0x50_0000;

/// Minimum required and permuted `P` span for Orders B and C (8 MiB).
pub const K2K2_ORDER_BC_SPAN: usize = 0x80_0000;

/// Order A gather table relative to `$100000` (S-NG-PROT T7) \[1].
const ORDER_A: [usize; 8] = [2, 5, 6, 3, 0, 7, 4, 1];

/// Order B gather table relative to `$000000` (S-NG-PROT T7) \[1].
const ORDER_B: [usize; 16] = [0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7];

/// Order C gather table relative to `$000000` (S-NG-PROT T7) \[1].
const ORDER_C: [usize; 16] = [0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3];

/// Block permutation selector for the KOF2002-family `K2k2P` transform (S-NG-PROT T7).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum K2k2Order {
    /// Order A (`kof2002`, `kf2k2pls`, `kf2k2pla`, `matrim`).
    A,
    /// Order B (`samsho5`, `samsho5a`, `samsho5h`).
    B,
    /// Order C (`samsh5sp`, `samsh5sph`, `samsh5spho`).
    C,
}

impl K2k2Order {
    /// All three `K2k2P` block orders in S-NG-PROT T7 order.
    pub const ALL: [Self; 3] = [Self::A, Self::B, Self::C];

    /// Parse a canonical recipe transform token (`k2k2-p-a`, `k2k2-p-b`, or `k2k2-p-c`).
    ///
    /// Returns `None` for any token that is not a `K2k2P` transform.
    #[must_use]
    pub fn parse_token(token: &str) -> Option<Self> {
        match token {
            "k2k2-p-a" => Some(Self::A),
            "k2k2-p-b" => Some(Self::B),
            "k2k2-p-c" => Some(Self::C),
            _ => None,
        }
    }

    /// Canonical catalogue recipe token for this block order.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::A => "k2k2-p-a",
            Self::B => "k2k2-p-b",
            Self::C => "k2k2-p-c",
        }
    }

    /// Byte offset where the permuted block span begins (`$100000` for A, `0` for B and C).
    #[must_use]
    pub const fn base_offset(self) -> usize {
        match self {
            Self::A => K2K2_ORDER_A_BASE,
            Self::B | Self::C => 0,
        }
    }

    /// End offset and minimum required `P` length in bytes (`5 MiB` for A, `8 MiB` for B and C).
    #[must_use]
    pub const fn span_bytes(self) -> usize {
        match self {
            Self::A => K2K2_ORDER_A_SPAN,
            Self::B | Self::C => K2K2_ORDER_BC_SPAN,
        }
    }

    /// Gather index table relative to [`Self::base_offset`].
    #[must_use]
    pub const fn block_order(self) -> &'static [usize] {
        match self {
            Self::A => &ORDER_A,
            Self::B => &ORDER_B,
            Self::C => &ORDER_C,
        }
    }
}

/// Failure while applying the `K2k2P` program ROM block reorder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum K2k2Error {
    /// The `P` buffer is shorter than the permuted span for `order`.
    RegionTooShort {
        /// Selected block order.
        order: K2k2Order,
        /// Actual buffer length in bytes.
        len: usize,
        /// Minimum required length in bytes.
        required: usize,
    },
    /// The `P` buffer length is not a multiple of the 512 KiB block size.
    UnalignedLength {
        /// Selected block order.
        order: K2k2Order,
        /// Actual buffer length in bytes.
        len: usize,
    },
}

impl fmt::Display for K2k2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RegionTooShort {
                order,
                len,
                required,
            } => write!(
                f,
                "{} requires at least {required} bytes of P, got {len} bytes",
                order.token()
            ),
            Self::UnalignedLength { order, len } => write!(
                f,
                "{} requires a P length divisible by {K2K2_BLOCK_BYTES}, got {len} bytes",
                order.token()
            ),
        }
    }
}

impl std::error::Error for K2k2Error {}

/// Reorder the 512 KiB blocks of a normalized big-endian `P` region in place
/// (S-NG-PROT T7, quirk 17) \[1].
///
/// For Order A, bytes `$000000..$0FFFFF` are left untouched and the eight
/// 512 KiB blocks in `$100000..$4FFFFF` are gathered via `ORDER_A`. For Orders
/// B and C, all sixteen 512 KiB blocks in `$000000..$7FFFFF` are gathered via
/// `ORDER_B` or `ORDER_C`. Any trailing bytes past [`K2k2Order::span_bytes`]
/// are left untouched.
///
/// # Errors
/// Returns [`K2k2Error::RegionTooShort`] if `p.len() < order.span_bytes()`, or
/// [`K2k2Error::UnalignedLength`] if `p.len()` is not a multiple of
/// [`K2K2_BLOCK_BYTES`]. On error, `p` is left unmodified.
pub fn apply_k2k2_p(p: &mut [u8], order: K2k2Order) -> Result<(), K2k2Error> {
    let span = order.span_bytes();
    if p.len() < span {
        return Err(K2k2Error::RegionTooShort {
            order,
            len: p.len(),
            required: span,
        });
    }
    if !p.len().is_multiple_of(K2K2_BLOCK_BYTES) {
        return Err(K2k2Error::UnalignedLength {
            order,
            len: p.len(),
        });
    }

    let base = order.base_offset();
    let table = order.block_order();
    let snapshot = p[base..span].to_vec();
    for (out_idx, &in_idx) in table.iter().enumerate() {
        let dst_start = base + out_idx * K2K2_BLOCK_BYTES;
        let src_start = in_idx * K2K2_BLOCK_BYTES;
        p[dst_start..dst_start + K2K2_BLOCK_BYTES]
            .copy_from_slice(&snapshot[src_start..src_start + K2K2_BLOCK_BYTES]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic `P` buffer where every 512 KiB block carries its own
    /// block index and intra-block offset tag, without any ROM data.
    fn fill_block_markers(buf: &mut [u8]) {
        for (block_idx, block) in buf
            .as_chunks_mut::<K2K2_BLOCK_BYTES>()
            .0
            .iter_mut()
            .enumerate()
        {
            let id = u8::try_from(block_idx & 0xff).unwrap_or(0);
            block.fill(id ^ 0xa0);
            block[0] = id;
            block[1] = id.wrapping_mul(13).wrapping_add(7);
            block[K2K2_BLOCK_BYTES - 2] = !id;
            block[K2K2_BLOCK_BYTES - 1] = id.wrapping_add(0x55);
        }
    }

    #[test]
    fn tables_are_bijections_matching_s_ng_prot_t7() {
        let expected_a: [usize; 8] = [2, 5, 6, 3, 0, 7, 4, 1];
        let expected_b: [usize; 16] = [0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7];
        let expected_c: [usize; 16] = [0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3];

        assert_eq!(K2k2Order::A.block_order(), expected_a.as_slice());
        assert_eq!(K2k2Order::B.block_order(), expected_b.as_slice());
        assert_eq!(K2k2Order::C.block_order(), expected_c.as_slice());

        for order in K2k2Order::ALL {
            let table = order.block_order();
            let mut sorted = table.to_vec();
            sorted.sort_unstable();
            let identity: Vec<usize> = (0..table.len()).collect();
            assert_eq!(sorted, identity, "{order:?} table must be a bijection");
            assert_eq!(
                order.base_offset() + table.len() * K2K2_BLOCK_BYTES,
                order.span_bytes()
            );
        }
    }

    #[test]
    fn order_a_keeps_first_mib_and_gathers_eight_blocks_relative_to_1_mib() {
        let mut p = vec![0_u8; K2K2_ORDER_A_SPAN];
        fill_block_markers(&mut p);
        let raw = p.clone();

        apply_k2k2_p(&mut p, K2k2Order::A).unwrap();

        // First MiB (blocks 0 and 1) is unchanged.
        assert_eq!(&p[..K2K2_ORDER_A_BASE], &raw[..K2K2_ORDER_A_BASE]);

        // Output block j (rel. $100000) receives input block s[j] (rel. $100000).
        let expected_abs_src: [usize; 8] = [4, 7, 8, 5, 2, 9, 6, 3];
        for (rel_out, &abs_in) in expected_abs_src.iter().enumerate() {
            let dst_start = K2K2_ORDER_A_BASE + rel_out * K2K2_BLOCK_BYTES;
            let src_start = abs_in * K2K2_BLOCK_BYTES;
            assert_eq!(
                &p[dst_start..dst_start + K2K2_BLOCK_BYTES],
                &raw[src_start..src_start + K2K2_BLOCK_BYTES],
                "order A out rel block {rel_out} <- abs block {abs_in}"
            );
        }
    }

    #[test]
    fn order_b_and_c_gather_all_sixteen_blocks_from_non_aliasing_snapshot() {
        for (order, expected) in [
            (
                K2k2Order::B,
                [0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7],
            ),
            (
                K2k2Order::C,
                [0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3],
            ),
        ] {
            let mut p = vec![0_u8; K2K2_ORDER_BC_SPAN];
            fill_block_markers(&mut p);
            let raw = p.clone();

            apply_k2k2_p(&mut p, order).unwrap();

            for (out_idx, &in_idx) in expected.iter().enumerate() {
                let dst_start = out_idx * K2K2_BLOCK_BYTES;
                let src_start = in_idx * K2K2_BLOCK_BYTES;
                assert_eq!(
                    &p[dst_start..dst_start + K2K2_BLOCK_BYTES],
                    &raw[src_start..src_start + K2K2_BLOCK_BYTES],
                    "{order:?} out block {out_idx} <- in block {in_idx}"
                );
            }
        }
    }

    #[test]
    fn none_of_the_three_orders_is_an_involution() {
        // Applying any order twice must differ from the original, proving
        // gather direction (output[j] = input[s[j]]) and snapshot semantics.
        for order in K2k2Order::ALL {
            let mut p = vec![0_u8; order.span_bytes()];
            fill_block_markers(&mut p);
            let raw = p.clone();

            apply_k2k2_p(&mut p, order).unwrap();
            assert_ne!(p, raw);
            apply_k2k2_p(&mut p, order).unwrap();
            assert_ne!(p, raw);
        }
    }

    #[test]
    fn trailing_bytes_past_span_are_left_untouched() {
        for order in K2k2Order::ALL {
            let extra = K2K2_BLOCK_BYTES;
            let span = order.span_bytes();
            let mut p = vec![0_u8; span + extra];
            fill_block_markers(&mut p);
            let raw = p.clone();

            apply_k2k2_p(&mut p, order).unwrap();

            assert_eq!(&p[span..], &raw[span..]);
            assert_ne!(
                &p[order.base_offset()..span],
                &raw[order.base_offset()..span]
            );
        }
    }

    #[test]
    fn rejects_short_and_unaligned_lengths_without_mutation() {
        for order in K2k2Order::ALL {
            let span = order.span_bytes();
            for short_len in [0, K2K2_BLOCK_BYTES, span - K2K2_BLOCK_BYTES] {
                let mut data = vec![0x5a_u8; short_len];
                let err = apply_k2k2_p(&mut data, order).unwrap_err();
                assert_eq!(
                    err,
                    K2k2Error::RegionTooShort {
                        order,
                        len: short_len,
                        required: span,
                    }
                );
                assert!(data.iter().all(|&b| b == 0x5a));
            }

            for unaligned_len in [span + 1, span + 2, span + K2K2_BLOCK_BYTES / 2] {
                let mut data = vec![0xa5_u8; unaligned_len];
                let err = apply_k2k2_p(&mut data, order).unwrap_err();
                assert_eq!(
                    err,
                    K2k2Error::UnalignedLength {
                        order,
                        len: unaligned_len,
                    }
                );
                assert!(data.iter().all(|&b| b == 0xa5));
            }
        }
    }

    #[test]
    fn tokens_parse_and_round_trip_and_errors_format_cleanly() {
        let cases = [
            ("k2k2-p-a", K2k2Order::A),
            ("k2k2-p-b", K2k2Order::B),
            ("k2k2-p-c", K2k2Order::C),
        ];
        for (token, expected) in cases {
            assert_eq!(K2k2Order::parse_token(token), Some(expected));
            assert_eq!(expected.token(), token);
        }

        for unknown in ["", "k2k2", "k2k2-p", "k2k2-p-d", "K2K2-P-A", "kof98-p"] {
            assert_eq!(K2k2Order::parse_token(unknown), None);
        }

        let short = K2k2Error::RegionTooShort {
            order: K2k2Order::A,
            len: 1024,
            required: K2K2_ORDER_A_SPAN,
        };
        assert!(short.to_string().contains("k2k2-p-a"));
        assert!(short.to_string().contains("1024"));

        let unaligned = K2k2Error::UnalignedLength {
            order: K2k2Order::B,
            len: K2K2_ORDER_BC_SPAN + 2,
        };
        assert!(unaligned.to_string().contains("k2k2-p-b"));
        assert!(
            unaligned
                .to_string()
                .contains(&K2K2_BLOCK_BYTES.to_string())
        );
    }
}
