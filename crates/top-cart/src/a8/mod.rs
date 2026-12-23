// SPDX-License-Identifier: MPL-2.0
//! # Atari XEGS cartridge schemes
//!
//! ## Used in
//!
//! The XEGS slot can drive either memory window. The host supplies the
//! address and bus strobes. Cartridge logic uses RD4 and RD5 to claim the
//! windows and /CCTL for control cycles. \[1] \[3] \[9]
//!
//! ## Register and port map
//!
//! | CPU address | Select | Cartridge function |
//! |---|---|---|
//! | `$8000–$9FFF` | RD4 high | L, lower 8 KiB. Data reads and device-specific writes. |
//! | `$A000–$BFFF` | RD5 high | H, upper 8 KiB. Data reads and device-specific writes. |
//! | `$D500–$D5FF` | /CCTL low | Control. Each mapper specifies which reads or writes it decodes. |
//!
//! When RD4 or RD5 drops, the underlying host mapping becomes visible again.
//! On XEGS, RD5 also reaches GTIA TRIG3 and takes precedence over BASIC in H.
//! CCTL can still reach a cartridge with both data windows disabled. \[1]
//! \[3] \[9] (consensus for the window overlays, otherwise single-source,
//! Altirra).
//!
//! ## Behaviour and quirks
//!
//! 1. **Bus accesses.** For a read hotspot, count every real read at the
//!    decoded address, including a CPU dummy read or an ANTIC DMA read.
//!    For example, an indexed read whose final address is `$D607` can first
//!    read `$D507` and change a bank. Apply the mapper side effect during
//!    that bus cycle, before the next access. Debug peeks leave latches
//!    and counters alone. A read may switch banks while leaving the data
//!    bus undriven. Preserve the distinction between an undriven read and
//!    a reference handler that explicitly returns `$FF`. \[1] \[3] \[9]
//!    (consensus for real read strobes and debugger peeks, Altirra for
//!    ANTIC CCTL dispatch and readback values).
//! 2. **Power-on.** The tables give deterministic cold-start states, with
//!    zero-based bank numbers measured from the payload start. They are
//!    reference defaults where physical power-up is unspecified. The
//!    connector carries no system reset line, so pressing System Reset
//!    retains the cartridge state. \[1] \[3] (single-source, Altirra).
//! 3. **CART envelope.** A8 and 5200 use the same 16-byte header. Bytes 0–3
//!    are ASCII `CART`. The next three fields are big-endian u32 values:
//!    type, wrapping sum of unsigned payload bytes, and reserved word.
//!    The shared reader should only split the envelope, decode these
//!    fields, and check its platform-neutral invariants. Keep scheme lookup,
//!    exact accepted lengths,
//!    header evidence policy, hash catalogues, and raw detection in the
//!    family resolvers. Preserve the existing 5200 rules for the zero
//!    reserved word, truncated envelopes, rejection reasons and hashing
//!    the payload even if header evidence is rejected. Hash the original
//!    payload before any board-specific rewiring or padding. A type is a
//!    shared namespace entry for specific wiring, so equal payload sizes
//!    across the two families imply nothing about their maps. \[2] \[6] \[10]
//!    (published format and existing TopEmu policy).
//!
//! ### Tier 1
//!
//! `A0` through `A7` below mean bits of the control **address**, and
//! `D0` through `D7` mean bits of the byte being **written**. `R/W` means
//! either access independently triggers the stated action. CCTL reads
//! have no bank side effects on a write-only row. Unless a row supplies a
//! read value, a CCTL read is unclaimed by that mapper. `N` is the number
//! of payload banks of the stated width. All sizes exclude the header.
//!
//! | Scheme | Decimal CART ID / payload | Window and control | Cold state | Confidence |
//! |---|---|---|---|---|
//! | Standard | 57 / 2 KiB, 58 / 4 KiB, 1 / 8 KiB | H, ROM at `$B800–$BFFF`, `$B000–$BFFF`, or all of H respectively. Unpopulated bytes in the claimed H aperture read `$FF`. No hotspots. | Fixed | consensus \[3] \[4] \[6] |
//! | Standard | 2 / 16 KiB | L+H in file order. No hotspots. | Fixed | consensus \[3] \[6] \[9] |
//! | Low bank in left slot | 53 / 8 KiB | L only, ROM at `$8000–$9FFF`. No hotspots. | Fixed | consensus \[2] \[3] \[6] |
//! | XEGS | 12 / 32 KiB, 13 / 64 KiB, 14 / 128 KiB, 23 / 256 KiB, 24 / 512 KiB, 25 / 1 MiB | L is selected by a CCTL write, low bits of data modulo N. H is fixed at N−1. Banks are 8 KiB. | L 0, H N−1 | consensus \[3] \[6] |
//! | XEGS 64 KiB, alternate decode | 67 / 64 KiB | Same fixed H as 13. After any CCTL write, D3=1 selects L using D2:D0. D3=0 leaves L claimed but undriven. | L 0, H 7 | consensus for decode, Altirra cold state \[3] \[6]. See U-3357. |
//! | Switchable XEGS | 33 / 32 KiB, 34 / 64 KiB, 35 / 128 KiB, 36 / 256 KiB, 37 / 512 KiB, 38 / 1 MiB | Same windows and bank widths as XEGS. CCTL write with D7 set disables **both** windows. Clear D7 to restore both and select L. | L 0, H N−1 | consensus \[3] \[6] |
//! | MegaCart | 26–32 / 16, 32, 64, 128, 256, 512 KiB, 1 MiB respectively, 64 / 2 MiB | L+H is one 16 KiB bank. CCTL write uses the low bank bits modulo N, with D7 disabling both. No bank change on reads. | 0 | consensus \[3] \[6] |
//! | DB 32 | 5 / 32 KiB | L selected by A1:A0 on a CCTL **write**, with H fixed at bank 3. Banks are 8 KiB. | L 0, H 3 | single-source (Altirra write-only) \[3] \[7]. See U-3351. |
//! | Williams | 76 / 16 KiB, 22 / 32 KiB, 8 / 64 KiB | H, 8 KiB banks. CCTL R/W uses low address bits modulo N, A3=1 disables. Altirra returns `$FF` on reads. | 0 | single-source (Altirra full-page decode) \[3] \[6] \[9]. See U-3351. |
//! | Express, Diamond | 9, 10 / 64 KiB each | H, 8 KiB banks. Writes only, at `$D570–$D57F` for Express and `$D5D0–$D5DF` for Diamond. A3=0 selects 7 minus A2:A0, A3=1 disables. | 0 | single-source (Altirra write-only) \[3] \[7] \[9]. See U-3351. |
//! | `SpartaDOS` X | 11 / 64 KiB, 43 / 128 KiB | H, 8 KiB banks. Writes only. See note 5 for address decode and pass-through. | 0, pass-through ROM windows blocked | single-source (Altirra write-only) \[3] \[7] \[9]. See U-3351. |
//! | Atrax SDX | 48 / 64 KiB, 49 / 128 KiB | Same control addresses and 8 KiB windows as corresponding `SpartaDOS` X. A3=1 disables ROM with no pass-through mapping. Decode the raw image wiring in note 6. | 0 | single-source (Altirra) \[3] \[4] \[7]. See U-3351. |
//! | Atrax | 17, 68 / 128 KiB each | H, 8 KiB banks. CCTL write D3:D0 selects, D7 disables. 17 is already in CPU byte order, 68 needs note 6. | 0 | consensus \[3] \[4] \[6] |
//! | Phoenix | 39 / 8 KiB | H. Any CCTL R/W drops RD5 until cold start. Read is undriven. | Fixed, enabled | consensus \[3] \[6] \[9] |
//! | Blizzard | 46 / 4 KiB, 40 / 16 KiB | 46 mirrors a 4 KiB ROM twice in H. 40 spans L+H. Any CCTL R/W disables until cold start. Read is undriven. | Fixed, enabled | consensus \[3] \[6] \[9] |
//! | Blizzard 32 | 60 / 32 KiB | H, 8 KiB banks. CCTL writes advance 0→1→2→3→off, off is absorbing. A CCTL read disables immediately and is undriven in Altirra. | 0 | single-source (Altirra read action) \[3] \[6] \[9]. See U-3352. |
//!
//! 4. **OSS (all four forms).** The two 4 KiB windows at `$A000–$AFFF`
//!    and `$B000–$BFFF` jointly claim H. Any CCTL read or write decodes the
//!    address. The read itself is undriven. These numbers refer to the
//!    order of 4 KiB pages in each file, independent of the printed
//!    chip/bank labels. \[2] \[3] \[4] \[6] \[7] \[9]
//!
//!    | Variant | CART ID / payload | A000 decode | B000 while enabled | Cold A000 / B000 | Confidence |
//!    |---|---|---|---|---|---|
//!    | 034M | 3 / 16 KiB | A3=1 drops all H. For low nibble 0–7: page 0, 0 AND 1, FF, 1, 2, 1 AND 2, FF, 1. | 3 | 2 / 3 | single-source (Altirra cold and AND behaviour) |
//!    | 043M | 45 / 16 KiB | A3=1 drops all H. For low nibble 0–7: page 0, 0 AND 2, FF, 2, 1, 1 AND 2, FF, 2. | 3 | 2 / 3 | single-source (Altirra cold and AND behaviour) |
//!    | M091 | 15 / 16 KiB | For address masked with `$09`: 0→page 1, 1→page 3, 8→drop all H, 9→page 2. | 0 | 3 / 0 | single-source (Altirra cold state) |
//!    | OSS 8K | 44 / 8 KiB | For address masked with `$09`: 0 or 1→page 1, 8→drop all H, 9→page 0. | 0 | 1 / 0 | consensus |
//!
//!    FF entries keep H claimed. AND entries combine the corresponding
//!    byte of the two indicated pages. Atari800 returns FF for simultaneous
//!    selects and initializes the larger OSS carts differently. The Altirra
//!    rule is the contract. See U-3350.
//! 5. **`SpartaDOS` X window arbitration.** Type 11 decodes `$D5E0–$D5EF`.
//!    Type 43 also decodes `$D5F0–$D5FF`. If A3=0, select 7 minus A2:A0.
//!    For 43 add 8 when A4=0. If A3=1, drop the local ROM and enable the
//!    downstream L/H windows only if A2=0. The pass-through control path
//!    stays available when its ROM windows are blocked. \[3] \[7] \[9]
//!    (Altirra contract, with distinct CCTL policies across references).
//! 6. **Atrax file order.** For each logical output byte, form the source
//!    address by moving each logical address bit to the EPROM pin in the
//!    lists below, in order from bit 0. For the returned byte, each logical
//!    data bit reads the indicated EPROM bit. Do the SDX wiring separately
//!    within each 64 KiB half of type 49. \[4] \[6] (single-source wiring
//!    for SDX, Atari800 and Altirra agree on 68).
//!
//!    | Type | Logical address bits → EPROM bits | Logical data bits → EPROM bits |
//!    |---|---|---|
//!    | 48/49 | 6, 7, 12, 15, 14, 13, 8, 5, 4, 3, 0, 1, 2, 9, 11, 10 | 4, 0, 5, 1, 7, 6, 3, 2 |
//!    | 68 | 5, 6, 7, 12, 0, 1, 2, 3, 4, 8, 10, 11, 9, 13, 14, 15, 16 | 5, 6, 2, 4, 0, 1, 7, 3 |
//!
//! ## Known unknowns
//!
//! - U-3350: physical OSS cold banks and simultaneous EPROM selects.
//! - U-3351: read strobes and aliases on DB, Williams and SDX-derived boards.
//! - U-3352: Blizzard 32 KiB read strobes.
//! - U-3357: alternate XEGS 64 KiB physical cold state.
//!
//! ## References
//!
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf),
//!    §§1.1 and 2.8 (bus and RD5), 185–187 (slot, reset and DMA).
//! 2. [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z),
//!    `src/ATIO/source/cartridgetypes.cpp:26–140,270–389` (IDs and sizes).
//! 3. Altirra 4.40, `src/Altirra/source/cartridge.cpp:255–656,939–979`
//!    (initial maps), `:1512–1899,1971–2243` (hotspots),
//!    `:2776–3326,3463–3473` (dispatch and ANTIC), and
//!    `:3490–3563,3658–3904,4026–4047` (mapping).
//! 4. Altirra 4.40, `src/ATIO/source/cartridgeimage.cpp:27–162,395–492`
//!    (file transforms).
//! 6. [Atari800 CART format notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt),
//!    `DOC/cart.txt:8–141,166–374,397–1107,1246–1258,1329–1350,1370–1730`.
//! 7. [Atari800 cartridge implementation](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c),
//!    `src/cartridge.c:90–111,238–272,809–1116,1121–1270,1436–1456`
//!    (control direction and state).
//! 9. [MAME at revision 83e7f7b5](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726),
//!    `src/mame/atari/atari400.cpp:525–558,605–615,666–678,1811–1840`
//!    (computer maps) and `src/devices/bus/a800/cart/`
//!    `rom.cpp:31–188`, `oss.cpp:51–251`, `williams.cpp:9–156`,
//!    `sparta.cpp:52–189`, `phoenix.cpp:35–133` (board comparison).
//! 10. TopEmu `crates/top-cart/src/cart_envelope.rs:4–38` (shared envelope),
//!     `crates/top-cart/src/a5200/resolve.rs:133–152` and
//!     `crates/top-cart/src/a5200/mod.rs:89–112` (5200 evidence policy).

mod cartridge;
mod edge;
mod oss;
#[cfg(feature = "identify")]
mod resolve;
mod scheme;
mod sparta;

pub use cartridge::{Cartridge, CartridgeError, Window};
pub use edge::{CartEdge, Claims, Driven, Select, Slot};
#[cfg(feature = "identify")]
pub use resolve::{
    AtariChoice, AtariResolution, AtariResolveError, CandidateFamily, Fact, HeaderEvidence,
    HeaderRejection, Provenance, Resolution, ResolveError, resolve, resolve_atari_cartridge,
    resolve_with_family_candidates,
};
pub use scheme::{Geometry, Scheme, SlotConstraint};

#[cfg(test)]
mod tests;
