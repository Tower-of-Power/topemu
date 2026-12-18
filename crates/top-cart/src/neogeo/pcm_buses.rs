// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge sample memory: the two logical YM2610 buses and their routing (S-NG-CART, part 6).
//!
//! The specification and its routing implementation, [`PcmRegions`]
//! (I-NG-CORE1, #874). It covers what bytes each YM2610 sample engine can read
//! from the cartridge. Delta-N, phase, repeat and the end flags of ADPCM-B are
//! S-NG-AV and are implemented in `top-opnb` (`AdpcmB`, I-NG-OPNB2, #879), which
//! reads only the B bus. The ADPCM-A engine is documented in `top-opnb` (section
//! 4 of its header).
//!
//! # Used in
//!
//! Every Neo Geo AES and MVS cartridge. The YM2610 (not the `B` variant) sits on
//! the console board. Its two ROM interfaces reach the cartridge connector. The
//! V ROM chips are on the PROG board and a few late boards add decryption and
//! bus logic (NEO-PCM2) \[1].
//!
//! # Overview
//!
//! The YM2610 has two independent sample engines, ADPCM-A (six short-sample
//! voices) and ADPCM-B (one variable-rate voice). Each reads bytes from external
//! ROM through its own interface. In this spec each interface is a *logical
//! bus*: a 24-bit byte address in, one byte out, read-only.
//!
//! ```text
//! Logical bus      Address source                               Range
//! ADPCM-A bus      6 voices; start and end blocks of 256 bytes  $000000..$FFFFFF (16 MiB)
//! ADPCM-B bus      1 voice; start and end blocks of 256 bytes   $000000..$FFFFFF (16 MiB)
//! ```
//!
//! A block register is 16 bits and a block is 256 bytes, so both buses are 24
//! bits wide \[2]\[3]. The ADPCM-A engine also keeps its running address inside
//! the low 20 bits of its start and end window, so one A sample stays inside a
//! 1 MiB window (`top-opnb` section 4.1). The largest V-A in the pinned
//! catalogue is `$1000000` bytes, which fills the 24-bit bus \[4].
//!
//! # Region to bus routing
//!
//! A cartridge routes its V ROMs to the buses in one of two ways. The recipe
//! (catalogue layer 2) states which one. The prepared image (`prepared.rs`)
//! carries V-A and V-B as two regions.
//!
//! ```text
//! Routing    Prepared image                Bus A reads        Bus B reads
//! Shared     V-A present, V-B absent        V-A at address     V-A at the same address
//! Separate   V-A present, V-B present       V-A at address     V-B at address
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Two buses.** Reads on the two buses are independent. A read on one never
//!    changes what the other returns. Neither bus can write (the YM2610 ignores
//!    external memory writes in Geolith and the buses are ROM only) \[5].
//! 2. **Shared routing.** When V-B is absent the ADPCM-B bus reads the V-A
//!    bytes at the same address, with V-A's length. 286 of the 307 catalogue
//!    entries have no separate ADPCM-B data \[4]. MAME falls back to the V-A
//!    region for the B space, `FBNeo` points the B ROM at the A ROM, and Geolith
//!    uses one V for both when a `.neo` has V2 size zero \[3]\[5]\[6]. Confidence
//!    `consensus (MAME, FBNeo, Geolith)`. This rule is the contract.
//! 3. **Separate routing.** 21 catalogue entries carry an ADPCM-B region
//!    (`$80000` to `$200000` bytes) \[4]. Bus B reads V-B and never V-A, bus A
//!    reads V-A and never V-B. Confidence `consensus` for the emulation
//!    contract. The physical wiring (separate ROM chips on separate address
//!    lines versus the PCM bus-latch chip multiplexing the two interfaces onto
//!    shared chips) is board evidence nobody in our references measured \[1].
//!    U-2421.
//! 4. **Reads past the region.** Both buses are 16 MiB wide, regions are
//!    smaller, and sizes are often not a power of two (for example `$600000`
//!    or `$300000`). MAME maps the ROM at its length and leaves the rest of the
//!    24-bit space unmapped. Geolith returns `$00` past the stored length. It
//!    uses `>` against the length, so it reads one byte past the buffer at the
//!    length itself; we treat that as a defect and not as behaviour \[3]\[5].
//!    No source mirrors a short V ROM. Contract: any read at or past the
//!    region length returns `$00`, with no mirroring. Confidence
//!    `single-source (Geolith)` for the value, with MAME consistent in
//!    mapping and not re-read for its default unmapped value. A real board
//!    may mirror (unconnected high address lines) or return bus noise. U-2420.
//! 5. **Missing V-A.** A cartridge with no V-A returns `$00` on both buses
//!    unless V-B is present, in which case bus A returns `$00` and bus B reads
//!    V-B. No catalogue entry is in this state; the rule only fixes behaviour
//!    for fixtures and for a failed import. Confidence `unknown`, `TopEmu` choice.
//! 6. **Decryption comes first.** V data encrypted by NEO-PCM2 or by a PCM2
//!    variant is decrypted by a static transform before the buses see it
//!    (S-NG-PROT, plan D6). The buses read the normalized bytes. A word-swapped
//!    V member (18 catalogue entries) is a load operation of the recipe, not a
//!    bus property (`layout` quirk 1).
//! 7. **Bus timing and wait states.** The cartridge ROM is read by the YM2610 on
//!    its own clock with no 68000 or Z80 wait. The cycle the byte arrives is
//!    part of the ADPCM engine model (S-NG-AV, `top-opnb`). This spec only
//!    fixes which byte.
//! 8. **Per-slot state.** On MVS the V regions are per slot, and a slot switch
//!    replaces both buses (S-NG-MVS). The core never mixes bytes of two slots in
//!    one read.
//! 9. **Debug.** A mute or solo of one engine acts on the engine output and not on
//!    the buses (plan D10, I-NG-OPNB2).
//!
//! # Known unknowns
//!
//! - U-2420: bytes read beyond the end of V-A or V-B on a real board.
//! - U-2421: physical routing of the two interfaces per board, and whether a
//!   Shared board can differ in the upper address bits between A and B.
//!
//! # References
//!
//! 1. MAME board notes for the PCM bus-latch and multiplexer chip and for NEO-PCM2
//!    (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`). `single-source
//!    (MAME)`, quoting community research.
//! 2. YM2610 ADPCM register granularity (256-byte blocks, 16-bit start and end
//!    for both engines), as recorded in `crates/top-opnb/src/lib.rs:498-545`
//!    and `:633-670` (official, Yamaha application manual, not re-read here).
//! 3. MAME ADPCM spaces and the fallback of B onto A (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:1352-1370`) and the cartridge loader
//!    (`ref: MAME@7713cf7:src/devices/bus/neogeo/slot.cpp:261-272`).
//! 4. MAME software list region sizes and counts, measured on the pinned
//!    revision (`ref: MAME@7713cf7:hash/neogeo.xml`).
//! 5. Geolith external memory reads and writes (`ref:
//!    Geolith@b165a0d:src/geo_ymfm.c:52-65`) and the `.neo` shared-V rule
//!    (`ref: Geolith@b165a0d:src/geo_neo.c:113-122`).
//! 6. `FBNeo` shared V and sample ROM mapping (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:860-868,1283` and
//!    `:4284-4286`).
//!
//! Provenance. The three emulators were read at the pinned revisions. No code or
//! comment text is copied. MAME's default value for an unmapped address was not
//! checked. The Yamaha manual was not re-read.

/// The two logical ADPCM buses of one cartridge (quirks 1 to 3). Each read is a
/// pure function of the regions. A byte past the end of a region reads zero.
#[derive(Clone, Copy, Debug)]
pub struct PcmRegions<'a> {
    /// V-A: the ADPCM-A bus.
    pub a: &'a [u8],
    /// V-B: the ADPCM-B bus. `None` shares V-A at the same address (quirk 2).
    pub b: Option<&'a [u8]>,
}

impl PcmRegions<'_> {
    /// One byte of the ADPCM-A bus, 24-bit address.
    #[must_use]
    pub fn read_a(&self, address: u32) -> u8 {
        self.a
            .get((address & 0xff_ffff) as usize)
            .copied()
            .unwrap_or(0)
    }

    /// One byte of the ADPCM-B bus, 24-bit address.
    #[must_use]
    pub fn read_b(&self, address: u32) -> u8 {
        self.b
            .unwrap_or(self.a)
            .get((address & 0xff_ffff) as usize)
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_b_region_shares_the_a_bytes_and_a_present_one_never_does() {
        let a = [1u8, 2, 3];
        let shared = PcmRegions { a: &a, b: None };
        assert_eq!((shared.read_a(1), shared.read_b(1)), (2, 2));
        let b = [9u8];
        let separate = PcmRegions { a: &a, b: Some(&b) };
        assert_eq!((separate.read_a(1), separate.read_b(0)), (2, 9));
        // Past the end, and a present empty B, read zero.
        assert_eq!((separate.read_a(3), separate.read_b(1)), (0, 0));
        let empty = PcmRegions {
            a: &a,
            b: Some(&[]),
        };
        assert_eq!(empty.read_b(0), 0);
        // The bus is 24 bits wide.
        assert_eq!(shared.read_a(0x0100_0001), 2);
    }
}
