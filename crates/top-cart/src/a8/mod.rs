// SPDX-License-Identifier: MPL-2.0
//! # Atari 8-bit computer cartridge schemes
//!
//! ## Used in
//!
//! Atari 400, 800, XL, XE and XEGS. Only the original 800 has the second,
//! right-hand slot. The left slot can drive either memory window. The
//! right-hand slot can drive the lower window and respond to cartridge
//! control cycles. On the 800 use the primary slot ahead of the right slot
//! for overlapping reads, as in Altirra's separate layer priorities. CCTL
//! write strobes reach both slots subject to downstream gating. \[1] \[9]
//! (consensus for window decode; single-source \[12] for priority).
//!
//! ## Overview
//!
//! The host supplies the address and bus strobes. Cartridge logic uses RD4
//! and RD5 to claim the two memory windows and uses /CCTL for control cycles.
//! There is no common mapper clock or reset register. Flash and RTC devices
//! have their own timing. \[1] (single-source, Altirra manual).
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
//! On XL/XE, RD5 also reaches GTIA TRIG3 and takes precedence over BASIC in H.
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
//! | 800 right slot | 21 / 8 KiB, 59 / 4 KiB | L. For 59 the ROM is at `$9000–$9FFF`, with `$FF` at `$8000–$8FFF`. No hotspots. | Fixed | consensus \[3] \[4] \[6] |
//! | Low bank in left slot | 53 / 8 KiB | L only, same address map as 21. No hotspots. | Fixed | consensus \[2] \[3] \[6] |
//! | XEGS | 12 / 32 KiB, 13 / 64 KiB, 14 / 128 KiB, 23 / 256 KiB, 24 / 512 KiB, 25 / 1 MiB | L is selected by a CCTL write, low bits of data modulo N. H is fixed at N−1. Banks are 8 KiB. | L 0, H N−1 | consensus \[3] \[6] |
//! | XEGS 64 KiB, alternate decode | 67 / 64 KiB | Same fixed H as 13. After any CCTL write, D3=1 selects L using D2:D0. D3=0 leaves L claimed but undriven. | L 0, H 7 | consensus for decode, Altirra cold state \[3] \[6]. See U-3357. |
//! | Switchable XEGS | 33 / 32 KiB, 34 / 64 KiB, 35 / 128 KiB, 36 / 256 KiB, 37 / 512 KiB, 38 / 1 MiB | Same windows and bank widths as XEGS. CCTL write with D7 set disables **both** windows. Clear D7 to restore both and select L. | L 0, H N−1 | consensus \[3] \[6] |
//! | MegaCart | 26–32 / 16, 32, 64, 128, 256, 512 KiB, 1 MiB respectively, 64 / 2 MiB | L+H is one 16 KiB bank. CCTL write uses the low bank bits modulo N, with D7 disabling both. No bank change on reads. | 0 | consensus \[3] \[6] |
//! | Flash MegaCart | 63 / 4 MiB | L+H is one 16 KiB bank. A CCTL write selects 0–254 or disables at `$FF`. CCTL reads return the latch, including `$FF` when off. Bank 255 is outside the visible bank set. | 254 | single-source (Altirra full-page decode) \[3] \[6]. See U-3353. |
//! | DB 32 | 5 / 32 KiB | L selected by A1:A0 on a CCTL **write**, with H fixed at bank 3. Banks are 8 KiB. | L 0, H 3 | single-source (Altirra write-only) \[3] \[7]. See U-3351. |
//! | Williams | 76 / 16 KiB, 22 / 32 KiB, 8 / 64 KiB | H, 8 KiB banks. CCTL R/W uses low address bits modulo N, A3=1 disables. Altirra returns `$FF` on reads. | 0 | single-source (Altirra full-page decode) \[3] \[6] \[9]. See U-3351. |
//! | Express, Diamond | 9, 10 / 64 KiB each | H, 8 KiB banks. Writes only, at `$D570–$D57F` for Express and `$D5D0–$D5DF` for Diamond. A3=0 selects 7 minus A2:A0, A3=1 disables. | 0 | single-source (Altirra write-only) \[3] \[7] \[9]. See U-3351. |
//! | `SpartaDOS` X | 11 / 64 KiB, 43 / 128 KiB | H, 8 KiB banks. Writes only. See note 5 for address decode and pass-through. | 0, pass-through ROM windows blocked | single-source (Altirra write-only) \[3] \[7] \[9]. See U-3351. |
//! | Atrax SDX | 48 / 64 KiB, 49 / 128 KiB | Same control addresses and 8 KiB windows as corresponding `SpartaDOS` X. A3=1 disables ROM with no pass-through mapping. Decode the raw image wiring in note 6. | 0 | single-source (Altirra) \[3] \[4] \[7]. See U-3351. |
//! | Atrax | 17, 68 / 128 KiB each | H, 8 KiB banks. CCTL write D3:D0 selects, D7 disables. 17 is already in CPU byte order, 68 needs note 6. | 0 | consensus \[3] \[4] \[6] |
//! | Phoenix | 39 / 8 KiB | H. Any CCTL R/W drops RD5 until cold start. Read is undriven. | Fixed, enabled | consensus \[3] \[6] \[9] |
//! | Blizzard | 46 / 4 KiB, 40 / 16 KiB | 46 mirrors a 4 KiB ROM twice in H. 40 spans L+H. Any CCTL R/W disables until cold start. Read is undriven. | Fixed, enabled | consensus \[3] \[6] \[9] |
//! | Blizzard 32 | 60 / 32 KiB | H, 8 KiB banks. CCTL writes advance 0→1→2→3→off, off is absorbing. A CCTL read disables immediately and is undriven in Altirra. | 0 | single-source (Altirra read action) \[3] \[6] \[9]. See U-3352. |
//! | Atarimax `MaxFlash` | 41 / 128 KiB | H, CCTL R/W at `$D500–$D50F` selects an 8 KiB bank, `$D510–$D51F` disables. Those reads return `$FF`. | 0 | consensus \[1] \[3] \[7] \[9] |
//! | Atarimax `MaxFlash` | 42, 75 / 1 MiB each | H, CCTL R/W at `$D500–$D57F` selects an 8 KiB bank using A6:A0, `$D580–$D5FF` disables. Reads return `$FF`. | 127 for 42, 0 for 75 | consensus \[1] \[3] \[7] |
//! | SIC! | 54 / 128 KiB, 55 / 256 KiB, 56 / 512 KiB | 16 KiB bank split L+H. CCTL `$D500–$D51F` mirrors a latch with full byte readback. D4:D0 selects the bank modulo N, D5 enables L, D6 disables H, D7 arms flash writes in tier 2. Other addresses do not change the latch. | L off, H upper half of bank 0, latch `$00` | consensus \[1] \[3] \[6] \[9] |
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
//! ### Tier 2
//!
//! | Scheme | Decimal CART ID / payload | Windows and hotspots | Cold state | Confidence |
//! |---|---|---|---|---|
//! | `MaxFlash` programming | 41 / 128 KiB, 42, 75 / 1 MiB | Keep tier 1 CCTL decode. Enabled H reads and writes go to the selected flash chip. See note 7. | Tier 1 banks, array read mode | single-source (Altirra reference profile) \[1] \[3] \[5] |
//! | SIC! programming | 54–56 / 128, 256, 512 KiB | Keep tier 1 CCTL decode. Writes through either enabled half reach flash only with D7 set. Reads can see flash ID or status through an enabled half while the flash is in that mode. See note 7. | Tier 1 latch, array read mode | single-source (Altirra reference profile) \[1] \[3] \[5] |
//! | The!Cart | 65 / 32 MiB, 66 / 64 MiB, 62 / 128 MiB | H and optional L, two independent 8 KiB banks in Flexi mode. Mode and chip registers are at `$D5A0–$D5AF`. See note 8. | H flash bank 0, L disabled, mode 1 | single-source (Altirra extended registers and modes) \[3] \[6] |
//! | `MegaMax` | 61 / 2 MiB | L+H, 16 KiB bank. Any CCTL R/W selects A6:A0 or disables with A7 set. Reads return `$FF`. | 0 | consensus \[3] \[6] |
//! | Turbosoft | 50 / 64 KiB, 51 / 128 KiB | H, 8 KiB bank. Any CCTL R/W selects A2:A0 or A3:A0 respectively. A4 disables, high address bits ignored. Reads return `$FF`. | 0 | consensus \[3] \[6] |
//! | Ultracart (`MicroCalc`) | 52 / 32 KiB | H, 8 KiB bank. Any CCTL R/W cycles 0→1→2→3→off→0. Reads return `$FF`. | 0 | consensus \[3] \[6] \[9] |
//! | AST | 47 / 32 KiB | Page 0 initially repeats 32 times in H. CCTL read gives the byte at its low address in the selected 256-byte page, without changing banks. Any CCTL write drops RD5 and advances the CCTL page modulo 128. | H on, CCTL page 0 | single-source (Altirra; Atari800 code agrees on wrap, its format prose says 32) \[3] \[6] \[7] |
//! | Corina | 84 / 1 MiB + 8 KiB, 85 / 512 KiB + 8 KiB | L+H, 16 KiB bank. Only `$D500` writes select, D7 disables. D6:D5 00 selects low ROM, 01 selects high ROM (84) or SRAM (85), using D4:D0 within each group. 10 selects the trailing EEPROM mirrored in L and H, writable without unlock. 11 drops the mapping. CCTL reads do not switch or return a latch. | ROM bank 0 and zero-filled SRAM (85) | single-source (Altirra reserved mode and startup) \[1] \[2] \[3] \[9] |
//! | RAM-Cart | 94 / 64 KiB, 95 / 128 KiB, 96 / 256 KiB, 97–102 / 1, 2, 4, 8, 16, 32 MiB | L+H, independently visible halves of a 16 KiB battery-backed RAM bank. See note 9. | Control 0, bank 0, H on with write-protect switch | single-source (Atari800, Altirra has no CART mapping) \[2] \[6] \[7]. See U-3355. |
//! | R-Time 8 | No CART ID or payload | Pass-through peripheral. R/W at `$D5B8–$D5BF` accesses one nibble port. No RD4/RD5 contribution. See note 10. | Idle phase, address 0 | single-source (Altirra for protocol defaults) \[1] \[8] \[9] |
//!
//! 7. **Flash commands.** Decode commands at the translated physical flash
//!    address. A `MaxFlash` 1 MiB cart uses bank bit 6 to select one of two
//!    independently commanded 512 KiB chips. SIC! uses the selected
//!    16 KiB bank and CPU offset in L+H. The unlock pair is AA at the
//!    first chip address below, then 55 at the second. A third write at
//!    the first address chooses 90 for ID, A0 for a following byte program,
//!    or 80 to begin erasing. Erase repeats the unlock pair, followed by
//!    10 at the first address for chip erase or 30 at the sector address.
//!    Program clears bits from 1 to 0, erase restores 1s, and F0 in the
//!    idle command phase returns to array reads. During the sector-erase
//!    command window, real reads toggle DQ6 and DQ2 and further sector
//!    commands can extend the window. Both SIC! windows share one command
//!    state. Tier 1 ignores array writes. Use the epic's hash-bound delta
//!    for persistence and emulated time for flash events. \[1] \[3] \[5]
//!    \[11] (Altirra defaults and TopEmu persistence policy). See U-3354.
//!
//!    | CART ID | Default flash part | Mask and unlock addresses | Manufacturer/device ID |
//!    |---|---|---|---|
//!    | 41 | `Am29F010` | $7FFF: $5555 / $2AAA | $01 / $20 |
//!    | 42, 75 | Two `Am29F040B` | $07FF: $0555 / $02AA | $01 / $A4 |
//!    | 54 | `Am29F010B` | $07FF: $0555 / $02AA | $01 / $20 |
//!    | 55 | `Am29F002BT` | $07FF: $0555 / $02AA | $01 / $B0 |
//!    | 56 | `Am29F040B` | $07FF: $0555 / $02AA | $01 / $A4 |
//!
//!    Altirra's `Am29F010`/F010B use 16 KiB erase sectors and an 89 CPU
//!    cycle command window. `Am29F040B` uses 64 KiB sectors and 143 cycles.
//!    The `Am29F002BT` top-boot sector sizes in ascending address order
//!    are 64, 64, 64, 32, 8, 8 and 16 KiB. \[5] (single-source, Altirra).
//! 8. **The!Cart configuration.** A0/A1 and A3/A4 hold the primary and
//!    secondary bank numbers respectively. The high fields have six bits.
//!    A2/A5 bit 0 gates that window, and a write to either byte of a bank
//!    number also enables its window. A6 low six bits select the mode. A7
//!    bits 0/1 are primary write enable/RAM select and bits 2/3 are the
//!    secondary counterparts. ROM wraps at payload capacity and the
//!    512 KiB RAM wraps at 64 banks. A8 carries EEPROM clock on bit 0,
//!    active-low chip select on bit 1 and serial data on bit 7. Writing AF
//!    locks the configuration aperture until cartridge reset. Unlocked
//!    A0–A8 read back as registers, A9–AF read FF. The reset bytes A0–A8
//!    are `00 00 01 00 00 00 01 00 82`. Register decode takes priority
//!    over compatibility-mode hotspots while unlocked. \[3] (single-source,
//!    Altirra. Atari800 implements the primary bank registers only).
//!
//!    Mode 00 drops both windows, 01 enables primary H only, 20 maps the
//!    two independent windows, and 21 maps a 16 KiB pair (even primary
//!    bank in L, next bank in H). Compatibility modes are 02/03 `MaxFlash`,
//!    04 OSS M091, 08/09/0A SDX/Diamond/Express, 0C Atrax, 0D Williams,
//!    22 `MegaMax`, 23 Blizzard 16, 24 SIC!, 28–2F MegaCart, 30–35 XEGS
//!    and 38–3D switchable XEGS. They update only the bank bits wired by
//!    the selected mode and retain the high bank bits that choose the
//!    containing flash region. Altirra strobes address-based compatibility
//!    modes on CCTL reads as well as writes and returns FF on a strobed
//!    read, except the SIC! latch readback at `$D500–$D51F`. Mode 38–3D
//!    enables on D7=1, opposite to standalone switchable XEGS. Mode 24
//!    limits both latch accesses to $D500–$D51F and uses A7 for write
//!    permission. Mode 03 only accepts $D58x as disable. Mode 08 has no
//!    downstream cartridge. Mode 23 is disabled by CCTL writes, and
//!    restarts with a register write that enables the primary window.
//!    Mode 04 splits primary H into two 4 KiB intervals. The A000 page
//!    selector values 1, 3 and 2 correspond to masked addresses 0, 1
//!    and 9 respectively. Altirra ignores the lookup's negative entry
//!    for 8 in this compatibility mode. \[3] (single-source, Altirra).
//! 9. **RAM-Cart controls.** D1 enables L. D0 disables H in read-only
//!    mode and enables H in read/write mode. 94 and 95 mirror writes
//!    throughout CCTL, with D2 locking the latch until cartridge reset.
//!    D4:D3 (94) or D5:D3 (95) select the bank. 96 adds two physical
//!    switches. In 2×128 KiB mode D2 still locks and a switch selects the
//!    half. In 256 KiB mode D2 selects the half, inverted by the half-select
//!    switch. In 97–99, the A/B/C switches replace D2/D6/D7 on stock
//!    boards to select a 128 KiB module, and 98/99 have extra module
//!    switches for the added capacity. Use D5:D3 within a module.
//!    Atari800 decodes 97 as full-page by default (jumper options select
//!    D500-only and readable latch). Types 98/99 decode R/W at D500.
//!    Types 100–102 decode R/W at D500 (bank bits in order from low to
//!    high: D3, D4, D5, D2, D6, D7) and D501 (module bits 2:0, 3:0,
//!    4:0 respectively). Reads do not change banks. Atari800 leaves
//!    reads at FF on 94–96 by default, with optional readback for 96.
//!    Keep the battery-backed image across reset. \[6] \[7] (single-source,
//!    Atari800. See U-3355 for switch and readback divergences).
//! 10. **R-Time 8 phases.** In idle, a read returns status (zero in
//!     Altirra) and a write selects one of 16 locations with D3:D0.
//!     The next two accesses transfer high nibble then low nibble and
//!     return to idle. Two reads always reach idle. Drive just D3:D0,
//!     sourcing the high nibble from the host bus. The manual describes
//!     writable BCD time/calendar values. Altirra reads live time for
//!     registers 0–6 and accepts writes only for registers 7–15.
//!     Use externally supplied initial time and advance by emulated time.
//!     Serialize the phase, address and clock state. \[1] \[8] \[11]
//!     (Altirra protocol and TopEmu determinism policy). See U-3356.
//!
//! ## Known unknowns
//!
//! - U-3350: physical OSS cold banks and simultaneous EPROM selects.
//! - U-3351: read strobes and aliases on DB, Williams and SDX-derived boards.
//! - U-3352: Blizzard 32 KiB read strobes.
//! - U-3353: Flash MegaCart 4 MiB CCTL alias range.
//! - U-3354: physical `MaxFlash`/SIC! chip profiles and busy behavior.
//! - U-3355: RAM-Cart latch readback and stock switch/jumper wiring.
//! - U-3356: R-Time 8 writable clock registers and update status.
//! - U-3357: alternate XEGS 64 KiB physical cold state.
//! - U-3358: flash completion effects, busy status and F002BT timing.
//! - U-3359: The!Cart chip profiles and compatibility interactions.
//! - U-3360: R-Time 8 calendar layout and nibble boundaries.
//!
//! ## References
//!
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf),
//!    §§1.1 and 2.8 (bus and RD5), 185–187 (slot, reset, DMA, `MaxFlash`),
//!    191 (SIC!), 207–208 (Corina and R-Time 8).
//! 2. [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z),
//!    `src/ATIO/source/cartridgetypes.cpp:26–140,270–389` (IDs and sizes).
//! 3. Altirra 4.40, `src/Altirra/source/cartridge.cpp:255–656,939–979`
//!    (initial maps), `:1086–1139,1335–1380` (flash routing),
//!    `:1512–1899,1971–2243` (hotspots), `:2776–3326,3463–3473`
//!    (dispatch and ANTIC), `:3490–3563,3658–3904,4026–4047` (mapping),
//!    `:4094–4409` (The!Cart modes).
//! 4. Altirra 4.40, `src/ATIO/source/cartridgeimage.cpp:27–162,395–492`
//!    (file transforms).
//! 5. Altirra 4.40, `src/ATEmulation/source/flash.cpp:41–160,318–506,513–1009,1014–1219`
//!    (flash identities, commands, polling and geometry).
//! 6. [Atari800 CART format notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt),
//!    `DOC/cart.txt:8–141,166–374,397–1107,1246–1258,1329–1350,1370–1730`.
//! 7. [Atari800 cartridge implementation](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c),
//!    `src/cartridge.c:90–111,238–272,809–1116,1121–1270,1436–1456`
//!    (control direction, state and RAM-Cart).
//! 8. Altirra 4.40, `src/Altirra/source/rtime8.cpp:43–140,165–185`
//!    and `:199–291` (clock and cartridge device).
//! 9. [MAME at revision 83e7f7b5](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726),
//!    `src/mame/atari/atari400.cpp:525–558,605–615,666–678,1811–1840`
//!    (computer maps) and `src/devices/bus/a800/cart/`
//!    `rom.cpp:31–188`, `oss.cpp:51–251`, `williams.cpp:9–156`,
//!    `sparta.cpp:52–189`, `phoenix.cpp:35–133`, `maxflash.cpp:40–123`,
//!    `sic.cpp:44–114`, `corina.cpp:46–135`, `ultracart.cpp:5–104`,
//!    `rtime8.cpp:25–60` (board comparison).
//! 10. TopEmu `crates/top-cart/src/cart_envelope.rs:4–38` (shared envelope),
//!     `crates/top-cart/src/a5200/resolve.rs:133–152` and
//!     `crates/top-cart/src/a5200/mod.rs:89–112` (5200 evidence policy).
//! 11. [M-A8 epic #1805](https://github.com/Tower-of-Power/topemu/issues/1805),
//!     D11 and the repository's determinism rule.
//! 12. Altirra 4.40, `src/Altirra/source/simulator.cpp:3098–3104` and
//!     `src/Altirra/h/memorymanager.h:110–125` (primary/right slot priorities).

mod cartridge;
mod edge;
mod flash;
mod oss;
mod ram;
#[cfg(feature = "identify")]
mod resolve;
mod rtime;
mod scheme;
mod sparta;
mod state;
mod the_cart;
mod tier2;

pub use cartridge::{Cartridge, CartridgeError};
pub use edge::{CartEdge, Claims, Driven, Select, Slot};
pub use flash::{FlashDelta, FlashDeltaError};
pub use ram::RamCartOptions;
#[cfg(feature = "identify")]
pub use resolve::{
    CandidateFamily, Fact, HeaderEvidence, HeaderRejection, Provenance, Resolution, ResolveError,
    resolve, resolve_with_family_candidates,
};
pub use rtime::{ClockSeed, RTime8, RTime8State};
pub use scheme::{Geometry, Scheme, SlotConstraint};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tier2_tests;
