// SPDX-License-Identifier: MPL-2.0
//! KOF98 load-time program ROM descramble (`Kof98P`, S-NG-PROT T9, I-NG-PROT1).
//!
//! # Used in
//!
//! Content preparation (`top-content::neogeo::import`) for the encrypted MVS
//! revisions of *The King of Fighters '98*: `kof98`, `kof98a`, `kof98k`, and
//! `kof98ka` (the AES revision `kof98h` is a plain 5 MiB cartridge and uses no
//! transform) \[1]\[2].
//!
//! # Overview
//!
//! On the `PROGSF1` board an Altera `EPM7128` CPLD descrambles the first 1 MiB
//! of the 68000 program ROM from a 2 MiB scrambled image (`$000000..=$1FFFFF`),
//! while the remaining 4 MiB (`$200000..=$5FFFFF`) are stored plain. Because
//! the mapping is static and depends only on the ROM bytes, `TopEmu` runs it
//! once during content preparation so the core receives a normalized 6 MiB P
//! region (ADR-0021, S-NG-PROT T9).
//!
//! # Mapping
//!
//! All offsets are byte offsets in the big-endian normalized P region of
//! [`P_BYTES`] (6 MiB, `$000000..=$5FFFFF`) \[2]\[3]:
//!
//! 1. **Unchanged prefix.** Bytes `$000000..=$0007FF` (the first 2 KiB) are
//!    left as loaded.
//! 2. **First MiB word gather (`$000800..=$0FFFFF`).** Rebuilt word by word
//!    from a snapshot of `$000000..=$1FFFFF` in 512-byte groups:
//!    - The four group-header words at offsets `$000`, `$002`, `$100` and
//!      `$102` within each 512-byte group come from `group + $000000`,
//!      `group + $100000`, `group + $000100` and `group + $100100`.
//!    - Every other 16-bit word in a 16-byte stripe picks its MiB (`0` or
//!      `$100000`) and stripe-relative word lane (`$0`, `$4`, `$A`, `$E`) from
//!      the fixed 8-entry lane table below, and exchanges the lower and upper
//!      256-byte halves (`^ $100`) except for MiB-0 lanes when
//!      `$080000 <= group < $0C0000`.
//! 3. **Plain bank relocation.** The 4 MiB at `$200000..=$5FFFFF` are copied
//!    down to `$100000..=$4FFFFF`. The final MiB `$500000..=$5FFFFF` keeps its
//!    pre-move bytes (duplicating `$400000..=$4FFFFF`).
//!
//! ```text
//! Dest lane   Source MiB   Source lane
//! $0          $000000      $0
//! $2          $100000      $0
//! $4          $000000      $4
//! $6          $100000      $4
//! $8          $100000      $A
//! $A          $000000      $A
//! $C          $100000      $E
//! $E          $000000      $E
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Exact size.** The transform requires a 6 MiB (`$600000`) P buffer and
//!    returns [`Kof98TransformError`] for any other length; it never pads or
//!    truncates.
//! 2. **Confidence.** `consensus (MAME, FBNeo)` on the region shape and
//!    relocation \[2]\[3]; exact byte mapping follows MAME (`prot_kof98.cpp`)
//!    and is confirmed against the pinned oracle in I-NG-QUAL.
//!
//! # Known unknowns
//!
//! None for the load-time transform. Runtime overlay reset and byte-write
//! behaviour is tracked by U-2434 (`top_neogeo::protection::Kof98Overlay`).
//!
//! # References
//!
//! 1. MAME `neogeo` software list (`ref: MAME@7713cf7:hash/neogeo.xml:7329`).
//! 2. MAME KOF98 P descramble (`ref: MAME@7713cf7:src/devices/bus/neogeo/prot_kof98.cpp:28-74`).
//! 3. `FBNeo` KOF98 descramble (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp:7037-7069`).

use std::fmt;

/// Recipe transform token for `Kof98P` (lowercase catalogue grammar).
pub const TRANSFORM_TOKEN: &str = "kof98-p";

/// Required declared size of a KOF98 P region (6 MiB).
pub const P_BYTES: usize = 0x60_0000;
/// Length of the untouched header prefix at the start of P (2 KiB).
pub const UNCHANGED_PREFIX: usize = 0x00_0800;
/// Size of the descrambled fixed P window (1 MiB).
pub const FIRST_MIB: usize = 0x10_0000;
/// Size of the scrambled input span covering the first two MiB.
pub const SCRAMBLED_INPUT_BYTES: usize = 0x20_0000;
/// Source offset of the plain 4 MiB bank block before relocation.
pub const RELOC_SRC: usize = 0x20_0000;
/// Destination offset of the plain 4 MiB bank block after relocation.
pub const RELOC_DST: usize = 0x10_0000;
/// Length of the relocated plain bank block (4 MiB).
pub const RELOC_LEN: usize = 0x40_0000;

/// (source MiB offset, source lane within a 16-byte stripe) indexed by
/// destination word lane `0..8` (`byte offset 0, 2, 4, 6, 8, A, C, E`).
const LANE_SOURCE: [(usize, usize); 8] = [
    (0, 0x0),
    (FIRST_MIB, 0x0),
    (0, 0x4),
    (FIRST_MIB, 0x4),
    (FIRST_MIB, 0xa),
    (0, 0xa),
    (FIRST_MIB, 0xe),
    (0, 0xe),
];

/// Why [`descramble_p`] refused its input buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kof98TransformError {
    /// Expected region length in bytes ([`P_BYTES`]).
    pub expected: usize,
    /// Actual length of the supplied buffer.
    pub actual: usize,
}

impl fmt::Display for Kof98TransformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "kof98-p transform requires {expected} bytes of P, got {actual}",
            expected = self.expected,
            actual = self.actual,
        )
    }
}

impl std::error::Error for Kof98TransformError {}

/// Source byte offset in `$000000..=$1FFFFF` for a word-aligned destination
/// address `dest` in `$000800..=$0FFFFE` (S-NG-PROT quirk 20).
///
/// The caller must pass an even address in `UNCHANGED_PREFIX..FIRST_MIB`.
#[must_use]
pub const fn source_word_offset(dest: usize) -> usize {
    let group = dest & !0x1ff;
    let off_in_group = dest & 0x1ff;
    if matches!(off_in_group, 0x000 | 0x002 | 0x100 | 0x102) {
        let mib = if off_in_group & 2 != 0 { FIRST_MIB } else { 0 };
        return group | mib | (off_in_group & 0x100);
    }
    let stripe = dest & 0x0f0;
    let half = dest & 0x100;
    let lane_idx = (dest & 0x00e) >> 1;
    let (mib, src_lane) = LANE_SOURCE[lane_idx];
    let in_middle_band = matches!(group, 0x08_0000..0x0c_0000);
    let swap_half = !(mib == 0 && in_middle_band);
    let src_half = if swap_half { half ^ 0x100 } else { half };
    group | mib | src_half | stripe | src_lane
}

/// Descramble a 6 MiB KOF98 P region in place (S-NG-PROT T9, quirks 19–20).
///
/// # Errors
/// Returns [`Kof98TransformError`] if `p.len() != P_BYTES`.
pub fn descramble_p(p: &mut [u8]) -> Result<(), Kof98TransformError> {
    if p.len() != P_BYTES {
        return Err(Kof98TransformError {
            expected: P_BYTES,
            actual: p.len(),
        });
    }
    let snapshot = p[..SCRAMBLED_INPUT_BYTES].to_vec();
    for dest in (UNCHANGED_PREFIX..FIRST_MIB).step_by(2) {
        let src = source_word_offset(dest);
        p[dest] = snapshot[src];
        p[dest + 1] = snapshot[src + 1];
    }
    p.copy_within(RELOC_SRC..RELOC_SRC + RELOC_LEN, RELOC_DST);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encode a unique 16-bit tag for word offset `off` so tests can verify
    /// exact gather positions without relying on any ROM data.
    fn tag(word_index: usize) -> [u8; 2] {
        let mixed = word_index
            .wrapping_mul(0x9e37)
            .wrapping_add(word_index >> 11)
            ^ (word_index >> 5);
        let [lo, hi, ..] = mixed.to_le_bytes();
        [hi, lo]
    }

    #[test]
    fn wrong_length_is_refused_without_mutating_the_buffer() {
        let mut short = vec![0x5a; 0x10_0000];
        assert_eq!(
            descramble_p(&mut short),
            Err(Kof98TransformError {
                expected: P_BYTES,
                actual: 0x10_0000,
            })
        );
        assert!(short.iter().all(|&b| b == 0x5a));

        let mut long = vec![0u8; P_BYTES + 2];
        assert_eq!(
            descramble_p(&mut long),
            Err(Kof98TransformError {
                expected: P_BYTES,
                actual: P_BYTES + 2,
            })
        );
    }

    #[test]
    fn source_word_offset_covers_all_three_bands_and_group_headers() {
        // Group headers in every band map identically without half swap.
        for group in [
            0x00_0800, 0x07_fe00, 0x08_0000, 0x0b_fe00, 0x0c_0000, 0x0f_fe00,
        ] {
            assert_eq!(source_word_offset(group), group);
            assert_eq!(source_word_offset(group + 0x002), group + 0x10_0000);
            assert_eq!(source_word_offset(group + 0x100), group + 0x00_0100);
            assert_eq!(source_word_offset(group + 0x102), group + 0x10_0100);
        }

        // Below $080000: all 8 lanes swap the 256-byte half.
        let low = 0x00_0800 + 0x020;
        assert_eq!(source_word_offset(low), 0x00_0920);
        assert_eq!(source_word_offset(low + 0x002), 0x10_0920);
        assert_eq!(source_word_offset(low + 0x004), 0x00_0924);
        assert_eq!(source_word_offset(low + 0x006), 0x10_0924);
        assert_eq!(source_word_offset(low + 0x008), 0x10_092a);
        assert_eq!(source_word_offset(low + 0x00a), 0x00_092a);
        assert_eq!(source_word_offset(low + 0x00c), 0x10_092e);
        assert_eq!(source_word_offset(low + 0x00e), 0x00_092e);
        assert_eq!(source_word_offset(low + 0x100), 0x00_0820);
        assert_eq!(source_word_offset(low + 0x102), 0x10_0820);

        // Middle band $080000..$0BFFFF: MiB-0 lanes ($0, $4, $A, $E) keep their half;
        // MiB-1 lanes ($2, $6, $8, $C) still swap halves.
        let mid = 0x08_0000 + 0x020;
        assert_eq!(source_word_offset(mid), 0x08_0020);
        assert_eq!(source_word_offset(mid + 0x004), 0x08_0024);
        assert_eq!(source_word_offset(mid + 0x00a), 0x08_002a);
        assert_eq!(source_word_offset(mid + 0x00e), 0x08_002e);
        assert_eq!(source_word_offset(mid + 0x100), 0x08_0120);
        assert_eq!(source_word_offset(mid + 0x002), 0x18_0120);
        assert_eq!(source_word_offset(mid + 0x102), 0x18_0020);

        // Upper band $0C0000..$0FFFFF: MiB-0 lanes swap halves again.
        let high = 0x0c_0000 + 0x020;
        assert_eq!(source_word_offset(high), 0x0c_0120);
        assert_eq!(source_word_offset(high + 0x004), 0x0c_0124);
        assert_eq!(source_word_offset(high + 0x00a), 0x0c_012a);
        assert_eq!(source_word_offset(high + 0x00e), 0x0c_012e);
        assert_eq!(source_word_offset(high + 0x100), 0x0c_0020);
        assert_eq!(source_word_offset(high + 0x002), 0x1c_0120);
    }

    #[test]
    fn descramble_p_preserves_prefix_gathers_first_mib_and_relocates_upper_four_mib() {
        let mut raw = vec![0u8; P_BYTES];
        for (index, chunk) in raw.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            chunk.copy_from_slice(&tag(index));
        }
        // Distinct markers for each of the four plain MiBs ($200000..$5FFFFF).
        for mib in 2..6 {
            raw[mib * FIRST_MIB] = u8::try_from(0xa0 + mib).unwrap();
            raw[mib * FIRST_MIB + 1] = u8::try_from(0x50 + mib).unwrap();
        }
        let original = raw.clone();

        descramble_p(&mut raw).unwrap();

        // First 2 KiB unchanged.
        assert_eq!(&raw[..UNCHANGED_PREFIX], &original[..UNCHANGED_PREFIX]);

        // Spot-check gathered words across all three bands and group headers.
        for dest in [
            0x00_0800, 0x00_0802, 0x00_0820, 0x00_0826, 0x00_0900, 0x00_0902, 0x00_0928, 0x07_fffe,
            0x08_0000, 0x08_0020, 0x08_0024, 0x08_0120, 0x08_0122, 0x0b_fffe, 0x0c_0000, 0x0c_0020,
            0x0c_002a, 0x0c_012e, 0x0f_fffe,
        ] {
            let src = source_word_offset(dest);
            assert_eq!(
                &raw[dest..dest + 2],
                &original[src..src + 2],
                "dest {dest:#08x} <- src {src:#08x}"
            );
        }

        // $200000..$5FFFFF moved to $100000..$4FFFFF, and $500000..$5FFFFF keeps
        // its pre-move bytes (duplicating $400000..$4FFFFF).
        assert_eq!(
            &raw[RELOC_DST..RELOC_DST + RELOC_LEN],
            &original[RELOC_SRC..RELOC_SRC + RELOC_LEN]
        );
        assert_eq!(&raw[0x50_0000..0x60_0000], &original[0x50_0000..0x60_0000]);
        assert_eq!(&raw[0x40_0000..0x50_0000], &raw[0x50_0000..0x60_0000]);
    }
}
