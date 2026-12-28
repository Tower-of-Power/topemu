// SPDX-License-Identifier: MPL-2.0
//! Mega Drive cartridge PCB identity, parallel save wiring and loader defaults (Sega standard mapper 315-5779, extended flash-cart boards).
//!
//! # Used in
//!
//! Loader selection for Mega Drive / Genesis images of every size; register decode itself lives in `crate::mapper`.
//! Known-exceptions rows and the CSV schema live in `crate::profiles`; the CSV data file stays at `docs/specs/md/board-profiles.csv`.
//!
//! # Overview
//!
//! A passive cartridge never parses its own ROM header; address decode, save wiring and bank registers are fixed
//! PCB properties. These rules are loader policy selected from header declarations and image size only when no
//! explicit board metadata, verified revision profile, or exception-table match is supplied; unsupported cases
//! return `Selection::NeedsProfile` or disable the unknown save device rather than guessing or truncating.
//!
//! # Register / port map
//!
//!
//!```text
//! Wiring | Byte number in unmirrored range | Word transfer | Example span
//! Odd only, D7–D0 | `(A - first odd byte) / 2` | Low 8 bits drive or store. Other lane resolved by per-board decode. | `$200001–$203FFF` gives 8 KiB. `$200001–$20FFFF` gives 32 KiB.
//! Even only, D15–D8 | `(A - first even byte) / 2` | High 8 bits drive or store. Other lane resolved by per-board decode. | `$200000–$203FFE` gives 8 KiB.
//! Both lanes | `A - first byte` | High byte at even offset, low byte at next offset. Byte writes preserve the other lane. | `$200000–$20FFFF` gives 64 KiB.
//!```
//!
//!
//!```text
//! Header `$100–$10F` (trimmed) | Image size (`len`) | Additional header condition | Loader policy (default) | Underlying hardware evidence & confidence
//! `SEGA MEGASD` | `len <= 4 MiB` | any | `Mapper::MegaSdWritable` | \[18\] (`official` Terraonion Mode 1 spec, 4 MiB ceiling)
//! `SEGA MEGASD` | `len > 4 MiB` | any | **`NeedsProfile`** (never truncate) | \[18\] (`official`: Mode 1 ceiling is 4 MiB)
//! `SEGA SSF2` | `len <= 8 MiB` | any | `Mapper::MegaSdSsf2` | \[18\] (`official` Terraonion Enhanced SSF2 spec, 4-bit / 8 MiB ceiling)
//! `SEGA SSF2` | `len > 8 MiB` | any | **`NeedsProfile`** (never truncate) | \[18\] (`official`: documented ceiling is 8 MiB); FW `1.05 R02+` > 8 MiB path is `unknown` (\[32\], \[33\])
//! `SEGA SSF` | `len <= 32 MiB` | with or without `RA` | **`Mapper::Ssf`** (EverDrive extended mappers stay explicit-only) | Mapper evidence: \[2\] (`official` Sega 6-bit / 32 MiB); header-clash policy rationale: \[35\]/\[36\] (SGDK always emits `RA`, *Overdrive 2* needs standard SSF) and \[29\] (`SSF-FS` falls back to standard SSF by probing)
//! `SEGA SSF` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified
//! Any other `sys` (incl. `SEGA MEGA DRIVE`, `SEGA GENESIS`, `SEGA DOA`, `SEGA MEGAWIFI`) | `4 MiB < len <= 8 MiB` | `$1A4–$1A7 == $007FFFFF` **and** `$1B0–$1B1` not `"RA"` (blank as in \[35\], or `FL`) | **`Mapper::Flatmap64`** (new type) | Board & header evidence: \[35\] (`official` Flatmap64 README: `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, no SRAM); corpus SSF images (`SSF2`, *Asteborg*, *Astebros*, *Overdrive 2*) all keep `$1A4 == $003FFFFF`
//! Any other `sys` (incl. `SEGA DOA`, `SEGA MEGAWIFI` when not matching Flatmap64 above) | `4 MiB < len <= 32 MiB` | does not match Flatmap64 rule above | **`Mapper::Ssf`** | Mapper evidence: \[2\] (`official` Sega 6-bit / 32 MiB), \[36\] (`consensus`); loader policy for unannotated > 4 MiB images
//! Any other `sys` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified
//! Any other `sys` (incl. `SEGA MEGAWIFI`) | `len <= 4 MiB` | any | Existing logic (`Mapper::Linear`, or `SF-001/002/004`) | \[1\] (`official`), \[41\]; MegaWiFi `$A130C0–$A130CF` window & NOR remain `U-0266`
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Parallel save memory (SRAM/FRAM apertures and lanes).**
//!
//! \[2\] is authoritative for the standard control. At `$A130F1` D0 selects the
//! profile's RAM decode in the upper area starting at `$200000`. With D0 clear
//! the underlying ROM/absent decode is visible. D1 set inhibits writes while
//! reads remain enabled. Thus `00`/ `02` select ROM, `01` selects writable RAM
//! and `03` selects read-only RAM. A write to the bank register while RAM is
//! visible changes the ROM latch and can be observed after the overlay is
//! disabled. Sega's development board explicitly uses word writes `0001` and
//! `0003` at `$A130F0` (\[1\], \[2\], \[6\]). Save devices that bypass this latch need
//! their own profile, including always-selected devices and odd ranges outside
//! the standard window (\[5\], \[7\], U-0018). Whether D1 reaches the device
//! write-enable pin at all is a per-board wiring property: the reference
//! loader honours D1 on every standard board, while one accuracy-focused
//! core leaves its linear-board RAM always writable and records that many
//! boards do not appear to connect D1 to write-enable, so software that
//! never sets D1 still saves (\[6\], \[8\]). A board profile therefore carries
//! that wiring as data. The standard profile above stands as documented;
//! an unknown board follows it. See D9 and
//! [U-0161], which
//! already asks for the per-board polarity.
//!
//!
//!```text
//! Wiring | Byte number in unmirrored range | Word transfer | Example span
//! Odd only, D7–D0 | `(A - first odd byte) / 2` | Low 8 bits drive or store. Other lane resolved by per-board decode. | `$200001–$203FFF` gives 8 KiB. `$200001–$20FFFF` gives 32 KiB.
//! Even only, D15–D8 | `(A - first even byte) / 2` | High 8 bits drive or store. Other lane resolved by per-board decode. | `$200000–$203FFE` gives 8 KiB.
//! Both lanes | `A - first byte` | High byte at even offset, low byte at next offset. Byte writes preserve the other lane. | `$200000–$20FFFF` gives 64 KiB.
//!```
//!
//! Physical chip address pins determine repetition within the board's selected
//! aperture. Separate that aperture from the nominal header span. The Sega
//! bulletin example allows up to 256 Kbit of backup in a 64 KiB address window.
//! Genesis Plus GX restricts its ordinary overlay to 64 KiB and reports broader
//! mirroring through the upper 2 MiB. jgenesis restricts the overlay to a
//! header-derived range and implements only the enable bit. There is no generic
//! physical size inference from either shortcut. Reject structurally invalid
//! ranges as board metadata and allow a verified profile to correct bad headers
//! (\[1\], \[2\], \[5\], \[6\], \[7\], U-0018).
//!
//! For FRAM use the same lane, capacity, write gate and backing byte model given
//! the same parallel pin wiring. Retention requires no battery. Sonic 3 has a
//! documented FM1208S board variant (`171-6658A`) with ROM in the lower 2 MiB and
//! FRAM above it; note a capacity discrepancy between \[24\] (which reported 2 KiB ×
//! 8-bit) and the `RetroShock` `171-6658A` physical PCB inspection (\[25\]) / Ramtron
//! FM1208S datasheet (\[26\]) (512 × 8-bit, 4 Kbit; see
//! crates/top-cart/src/board.rs §5.3 and
//! [U-0161]). Preserve
//! profile-specific chip enable timing.
//! For example, the FM1808 replacement family requires a falling `/CE` edge
//! for each cycle. The FM1808-70 data sheet specifies 70 ns access and 130 ns
//! minimum cycle time, part-specific figures (\[24\]). Never initialize retained
//! bytes on a console reset. An unseeded SRAM power-up pattern and physical
//! alias extent are board-specific unknowns. Use an explicit deterministic
//! initial image and keep it separate from a claimed power-up pattern
//! ([U-0010], \[5\], \[7\]).
//!
//!
//! 2. **Loader-policy boundary and `NeedsProfile` triggers.**
//!
//! A passive Mega Drive cartridge never parses its own ROM header (`$100–$1FF`);
//! address decode, save wiring, and bank registers are fixed PCB properties
//! (crates/top-cart/src/lib.rs, \[1\]). A hash-keyed database alone cannot serve
//! new homebrew, translations, ROM hacks, or freshly generated images. This
//! document therefore separates two distinct layers:
//!
//! 1. **Loader default policy (§2–§3, primary deliverable):** explicit, documented
//!    default board profiles selected from header declarations and image size
//!    **only when neither explicit board metadata, a verified revision profile, nor
//!    an exception-table match is supplied**. Each rule below is **loader policy**,
//!    not a hardware claim about any individual retail cartridge. Where no default
//!    is supported by the evidence, the policy returns `Selection::NeedsProfile` for
//!    unknown mapping or disables an unknown save device
//!    rather than guessing or silently truncating.
//! 2. **Known-exceptions profile table (§5 and board-profiles.csv,
//!    secondary deliverable):** machine-readable per-image board profiles strictly
//!    limited to shipped titles whose physical PCB differs from the loader default
//!    for its header declaration, whose header declaration is missing or wrong, or
//!    whose hardware remains unresolved.
//!
//!
//! 3. **`NeedsProfile` trigger classes.**
//!
//! In `crates/top-cart/src/board.rs` (`Board::select`) and
//! `crates/top-cart/src/image.rs` (`Header::parallel_save`), an image without an
//! explicit or revision-matched board currently returns `Selection::NeedsProfile`
//! on five trigger classes:
//!
//!
//!```text
//! # | Trigger in `Board::select` / `parallel_save` | Covered in
//! 1 | `$1B0–$1B1 == "RA"` with `$1B4 != $FF0000` where `$1B2` bits 4–3 == `01` (`$E8`/`$A8`) and/or `$1B3 == $40` (serial EEPROM declaration) | §2.1
//! 2 | `$1B0–$1B1 == "FL"` (SGDK / `doragasu` CFI NOR flash-save declaration) | §2.2
//! 3 | `$1B0–$1B1 == "RA"` with malformed/odd `$1B2`, `$1B3`, or degenerate/out-of-range `$1B4–$1BB` (`$1B2 & $A7 != $A0`, `$1B3 != $20`, aligned `end < start`, `end == 0` on odd lane, or `end >= $800000`) | §2.3
//! 4 | `$183–$18A` starts with `"T-5740"` (WaterMelon *Pier Solar* product family) | §2.4
//! 5 | `$100–$10F` trimmed is `SEGA SSF` (any size), `SEGA SSF2` (> 8 MiB), or `SEGA MEGASD` (> 4 MiB); or `Mapper::Linear` with image length > 4 MiB (`0x40_0000`) | §2.5 and §3
//!```
//!
//!
//!
//! 4. **Serial EEPROM `RA` declarations (default and collisions).**
//!
//! **What the header encodes and what it omits**
//!
//! The official Sega header layout (\[1\], \[4\]) encodes serial EEPROM at
//! `$1B0–$1BB` using `$1B0–$1B1 = "RA"`, `$1B2 = $E8` (retained) or `$A8`
//! (volatile, bits 4–3 = `01`), `$1B3 = $40` (EEPROM space), and two 32-bit
//! addresses at `$1B4–$1B7` (start) and `$1B8–$1BB` (end). As noted in
//! crates/top-cart/src/lib.rs, this declaration carries **no part number, no
//! memory capacity, no addressing mode (Mode 1 vs Mode 2 vs Mode 3), and no
//! SCL/SDA bit positions**.
//!
//! **Survey of shipped retail wirings and header declarations**
//!
//! Cross-referencing Eke-Eke's v1 and v2 serial EEPROM documents (\[27\], \[28\]),
//! `RetroShock` physical PCB inspections (\[25\]), and crates/top-cart/src/lib.rs
//! (\[41\], \[9\], \[10\]):
//!
//!
//!```text
//! PCB family | Shipped PCBs (\[25\], \[41\]) | `top-cart` wiring | Shipped parts | Header at `$1B0–$1BB` (\[27\], corpus)
//! Sega / Capcom | `171-5878`, `171-6111A`, `171-6304A`, `171-6584A` | `Wiring::Sega` (odd `$200001`: D1 SCL, D0 SDA) | `Part::X24c01` (128 B, Mode 1, 4 B page) | **`RA E8 40 $200001–$200001`** on *Wonder Boy in Monster World*, *Wonder Boy V*, *Turma da Mônica*, *Evander Holyfield*, *Greatest Heavyweights*, *Mega Man: The Wily Wars*, *Rockman Mega World*, *Ninja Burai Densetsu* (*Dodge Danpei* header unverified); *Sports Talk Baseball* declares `$030D41–$030D41` (`header KO`)
//! Acclaim Type #1 (16M) | `670120 REV 2` | `Wiring::Acclaim16` (bit assignment per \[41\]; \[27\]/\[28\] list SDA-in D0, SDA-out D1, SCL D1 at `$200001`) | `Part::X24c02` (256 B, Mode 2, 4 B page) | **`RA E8 40 $200001–$200001`** (*NBA Jam* UE/J) — **collides with Sega**
//! Acclaim Type #2 (32M) | `670125 REV 2`, `670127 REV 1` (`LZ95A53`) | `Wiring::Acclaim32` (`$200000` D0 SCL, `$200001` D0 SDA) | `24C02` (256 B), `24C04` (512 B), `24C16` (2 KiB), `24C64`/`24C65` (8 KiB) | **`RA E8 40 $200000–$200001`** on *NFL Quarterback Club*, *NFL QBC '96*, *Frank Thomas Big Hurt Baseball*; **`$200001–$200001`** on *College Slam* (**collides with Sega**); **`header KO`** on *NBA Jam TE*
//! Electronic Arts | `PWA P10003 REV F`, `PWA P10004 REV A` | `Wiring::Ea` (D6 SCL, D7 SDA — see decode disagreement in \[41\] D4 / §5.3) | `Part::X24c01` (128 B, Mode 1) | **`header KO`** in \[27\] for *NHLPA '93* and *Rings of Power*; *Bill Walsh*, *Madden '93* and *Madden '93 CE* are not in \[27\] and their header bytes are unverified (all five are CSV exception rows, so the default never sees them)
//! Codemasters | `SRJCV2` / Cricket PCBs | `Wiring::Codemasters` (`$300000` D1 SCL / D0 SDA-in, `$380001` D7 SDA-out) | `X24C01`/`24C08`/`24C16`/`24C64`/`24C65` | **`header KO`** in \[27\] for *Micro Machines 2*, *MM Military*, *MM '96*, *Brian Lara '96* and *Shane Warne Cricket*; *Brian Lara Cricket* (1995) is not in \[27\] and its header bytes are unverified (all six are CSV rows)
//!```
//!
//! **Supported default policy for `RA` serial EEPROM declarations**
//!
//! - **Exact port `$200001–$200001` (`$1B2 ∈ {$E8, $A8}`, `$1B3 == $40`,
//!   `start == 0x200001 && end == 0x200001`):**
//!   - **Loader policy:** select
//!     `Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))`
//!     The EEPROM is always treated as non-volatile: bit 6 of `$1B2` (`$E8` vs
//!     `$A8`) is accepted but ignored, because `top_cart::Eeprom` has no volatility
//!     field and an EEPROM is non-volatile by construction (project loader policy).
//!   - **Underlying hardware evidence:** \[1\] (`official` Sega header convention),
//!     \[4\] (`consensus` developer reference), \[27\]/\[28\] (`consensus` title
//!     tables), and \[25\] (`hw-measured` Sega `171-6111A` PCB). Matching **exactly**
//!     `start == end == $200001` covers the Sega/Capcom family, *Turma da Mônica*,
//!     *Rockman: Mega World*, and homebrew emitting the canonical Sega header while
//!     deliberately **not** matching *Sports Talk Baseball*'s malformed
//!     `$030D41–$030D41` header (decimal `200001` encoded as hex), which is handled
//!     explicitly via board-profiles.csv.
//!   - **Header provenance:** \[27\] (v1, July 2007) records `header OK
//!     ($200001-$200001)` for *Wonder Boy in Monster World* / *Wonder Boy V*,
//!     *Evander Holyfield*, *Greatest Heavyweights*, and *Mega Man: The Wily Wars*
//!     / *Rockman Mega World*, and `header KO` for *Sports Talk Baseball*. \[28\]
//!     (v2, 2010-09-30) adds *Dodge Danpei*, *Ninja Burai Densetsu*, *Bill Walsh*,
//!     *John Madden Football '93* / *Championship Edition*, and *Brian Lara
//!     Cricket*, and removes *Blockbuster World Video Game Championship II*,
//!     without carrying v1's header-OK column. The `RA E8 40 $200001–$200001`
//!     headers of *Turma da Mônica* (SHA-1 `80FC2A6A…`), *Ninja Burai Densetsu*
//!     (SHA-1 `9CC3419C…`), *Rockman - Mega World* (SHA-1 `A435AC53…`), and
//!     *College Slam* (SHA-1 `0DBBE740…`), and *Sports Talk Baseball*'s
//!     `$030D41–$030D41` declaration, were verified by reading corpus image headers
//!     by SHA-1 during cross-family review (2026-12-04); *Dodge Danpei*'s header
//!     bytes remain unverified.
//!   - **Known collisions (§5 and `board-profiles.csv`):** *NBA Jam* (Acclaim Type #1, `Wiring::Acclaim16`,
//!     `Part::X24c02`, `role=exception`) and *College Slam* (Acclaim Type #2,
//!     `Part::C24c65`, `role=exception`; the size is disputed, see `profiles`).
//! - **Two-byte even-to-odd span (`$200000–$200001`):**
//!   - **Wiring evidence:** every shipped title declaring `$200000–$200001` uses
//!     `Wiring::Acclaim32` (`LZ95A53`, even byte SCL / odd byte SDA).
//!   - **Chip-size ambiguity (no default supported):** shipped `$200000–$200001`
//!     titles span **incompatible I²C addressing modes** — Mode 2 8-bit word
//!     address (*NFL Quarterback Club* 24C02, *NFL QBC '96* 24C16) and Mode 3
//!     16-bit word address (*Frank Thomas Big Hurt Baseball* 24C64/24C65). Picking
//!     one `Part` breaks the other mode outright. **Loader policy:** disable saves unless a
//!     profile resolves the device. Resolve the three shipped titles via
//!     board-profiles.csv.
//! - **Any other serial EEPROM address or range (including `$030D41–$030D41`,
//!   `$300000–$380001`, or non-standard `$1B2`):**
//!   - **Loader policy:** disable saves when the mapper is known.
//!
//!
//!
//! 5. **`FL` declarations (no default) and malformed `RA` ranges.**
//!
//! **Documented specification (\[34\], \[35\])**
//!
//! Jesús Alonso (`doragasu`) authored the SGDK flash-save manager (\[34\],
//! `Stephane-D/SGDK` `src/ext/flash-save/README.md`). Its documented header format
//! at `$1B0–$1BB` is:
//!
//!
//!```text
//! Offset | Value | Meaning
//! `$1B0–$1B1` | `"FL"` | AMD-compatible CFI NOR flash-save declaration (replaces `"RA"`)
//! `$1B2–$1B3` | `$0020` | Fixed marker word (`0x0020`)
//! `$1B4–$1B7` | `save_start` | Inclusive even byte address of the first save sector
//! `$1B8–$1BB` | `save_end` | Inclusive odd byte address of the second adjacent save sector
//!```
//!
//! Documented canonical ranges (\[34\], `official` for the devkit convention):
//! - `$3E0000–$3FFFFF` (128 KiB: last two 64 KiB sectors of a 4 MiB cart — default
//!   recommendation),
//! - `$3D0000–$3EFFFF` (128 KiB: compatible with `MegaWiFi`, reserving `$3F0000–$3FFFFF`),
//! - `$1E0000–$1FFFFF` (128 KiB on a 2 MiB cart),
//! - `$7D0000–$7EFFFF` (128 KiB on an 8 MiB `Flatmap64` / `MegaWiFi` 64M cart),
//! - `$002000–$005FFF` (16 KiB: bottom-boot sectors 1–2 of `M29W640FB`, leaving
//!   sector 0 `$0000–$1FFF` for vectors/boot code).
//!
//! \[34\] states that the save manager requires a flash cart with `#WE` wired and an
//! AMD-compatible chip implementing CFI, and names two example NOR parts:
//! - **Micron `M29W640FB`** (8 MiB / 64 Mbit bottom-boot: `8 × 8 KiB` sectors at
//!   `$000000–$00FFFF`, followed by `127 × 64 KiB` sectors up to `$7FFFFF`, used on
//!   Krikzz `FlashKit` carts),
//! - **Spansion/Cypress `S29GL032A90TFIR3`** (4 MiB / 32 Mbit top-boot: `63 × 64 KiB`
//!   sectors followed by `8 × 8 KiB` sectors at `$3F0000–$3FFFFF`).
//!
//! **Loader policy for `FL` declarations — NO default**
//!
//! The loader uses the inferred mapper with `Save::None` and
//! `Provenance::SaveDisabled`. A supplied board can select a verified flash
//! descriptor, and the Cartridge board menu offers the one of
//! `Header::flash_save`.
//!
//! Rationale: `top_cart::Flash` requires a concrete NOR descriptor carrying
//! manufacturer/device autoselect IDs, CFI query table words, unlock addresses,
//! and exact sector/aperture geometry (4 MiB linear vs 8 MiB `Flatmap64`). The
//! `FL` header carries only `\[save_start, save_end\]`, and \[34\] documents example
//! sector layouts without supplying autoselect IDs or CFI query tables. An `FL`
//! default therefore stays off while [U-0265] is open. The data-sheet values of
//! one part are in `flash`, rule 2, with the costs that also speak against it.
//!
//!
//! **2.3 Odd or malformed `RA` ranges**
//!
//! In `crates/top-cart/src/image.rs` (`Header::parallel_save`), after excluding
//! serial EEPROM (§2.1) and console-WRAM mistakes (`$1B4 == $FF0000`, which maps
//! to `Save::None` per `crates/top-cart/src/lib.rs`), the remaining malformed `RA` cases disable saves:
//!
//!
//!```text
//! Condition in `parallel_save()` | Meaning | Loader policy | Hardware evidence & confidence
//! `$1B2 & $A7 != $A0` (e.g., `$F0`, `$B0`, `$00`, ASCII spaces after `"RA"`) | Reserved fixed bits 7, 5, 2–0 violate Sega header spec | **Save disabled** (never guess parallel SRAM; speculative SRAM breaks write-probing copy protection such as *Puggsy*) | \[1\] (`official`), \[3\] (`single-source`)
//! `$1B3 != $20` and `$1B3 != $40` (e.g., `$00` or byte-swapped `$F8`) | Unrecognized external memory space byte | **Save disabled** | \[1\] (`official`)
//! `Lane::Odd` with `end == 0`, or lane-aligned `end < start` (e.g., `Lane::Odd` with `start == end == $200000`; `Lane::Even` with `start == end == $200001`) | Zero-length or mismatched-lane single-byte range | **Save disabled** (structurally inconsistent; could be a botched EEPROM or parallel header) | \[1\] (`official` layout); policy choice
//! `start < $800000` and clamped `end = start + $FFFF >= $800000` | Clamped 64 KiB window crosses out of the 8 MiB cartridge/expansion space | **Save disabled** | \[41\] (\[5\] `single-source` clamp rule); policy choice
//!```
//!
//! Shipped retail games with missing or corrupt `RA` headers belong in
//! board-profiles.csv (§5), not in speculative header
//! heuristics.
//!
//!
//!
//! 6. **`T-5740` product family (Pier Solar).**
//!
//! - **Scope:** In the No-Intro 2026-11-14 Mega Drive database (\[40\]), the product
//!   prefix `T-5740` belongs exclusively to `WaterMelon`'s *Pier Solar and the Great
//!   Architects* (five 8 MiB releases: `T-574013-00`, `T-574016-01`, `T-574023-00`,
//!   `T-574023-01`, `T-574023-02`). No 1988–1998 licensed title uses `T-5740`.
//! - **Save device alignment with crates/top-cart/src/lib.rs:** As documented in
//!   `crates/top-cart/src/lib.rs` (\[21\], \[22\], \[23\]), the compatibility model uses a 25-series
//!   **512 Kbit-class (64 KiB)** SPI EEPROM accessed through `/TIME` (`$A13009` /
//!   `$A1300B`), and `top-cart` already models that 64 KiB SPI EEPROM inside
//!   `Mapper::PierSolar` (`crates/top-cart/src/pier_spi.rs`). No separate `Save`
//!   enum variant is missing.
//! - **Loader policy:** The hash of each of the five releases selects
//!   `Mapper::PierSolar { boot_offset: 0 }` (`crate::profiles`, "*Pier Solar*").
//!   Auto returns `Selection::NeedsProfile` for any other `T-5740` image. The
//!   explicit `pier-solar` choice applies the same profile to a normalized
//!   8 MiB image. Its `Save::None` means the mapper owns the EEPROM. The
//!   physical SPI part/wiring and the retail protection handshake remain open in
//!   [U-0168] and
//!   [U-0263].
//!
//!
//!
//! 7. **Decision table for `SEGA SSF` / `SEGA SSF2` / `SEGA MEGASD` and > 4 MiB.**
//!
//! Full banking analysis, `MegaSD` vs Mega `EverDrive` comparison, and capacity-overflow
//! rules follow in **§3**. Each row below separates the **loader policy choice**
//! from the **underlying hardware evidence and confidence**:
//!
//!
//!```text
//! Header `$100–$10F` (trimmed) | Image size (`len`) | Additional header condition | Loader policy (default) | Underlying hardware evidence & confidence
//! `SEGA MEGASD` | `len <= 4 MiB` | any | `Mapper::MegaSdWritable` | \[18\] (`official` Terraonion Mode 1 spec, 4 MiB ceiling)
//! `SEGA MEGASD` | `len > 4 MiB` | any | **`NeedsProfile`** (never truncate) | \[18\] (`official`: Mode 1 ceiling is 4 MiB)
//! `SEGA SSF2` | `len <= 8 MiB` | any | `Mapper::MegaSdSsf2` | \[18\] (`official` Terraonion Enhanced SSF2 spec, 4-bit / 8 MiB ceiling)
//! `SEGA SSF2` | `len > 8 MiB` | any | **`NeedsProfile`** (never truncate) | \[18\] (`official`: documented ceiling is 8 MiB); FW `1.05 R02+` > 8 MiB path is `unknown` (\[32\], \[33\])
//! `SEGA SSF` | `len <= 32 MiB` | with or without `RA` | **`Mapper::Ssf`** (EverDrive extended mappers stay explicit-only) | Mapper evidence: \[2\] (`official` Sega 6-bit / 32 MiB); header-clash policy rationale: \[35\]/\[36\] (SGDK always emits `RA`, *Overdrive 2* needs standard SSF) and \[29\] (`SSF-FS` falls back to standard SSF by probing)
//! `SEGA SSF` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified
//! Any other `sys` (incl. `SEGA MEGA DRIVE`, `SEGA GENESIS`, `SEGA DOA`, `SEGA MEGAWIFI`) | `4 MiB < len <= 8 MiB` | `$1A4–$1A7 == $007FFFFF` **and** `$1B0–$1B1` not `"RA"` (blank as in \[35\], or `FL`) | **`Mapper::Flatmap64`** (new type) | Board & header evidence: \[35\] (`official` Flatmap64 README: `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, no SRAM); corpus SSF images (`SSF2`, *Asteborg*, *Astebros*, *Overdrive 2*) all keep `$1A4 == $003FFFFF`
//! Any other `sys` (incl. `SEGA DOA`, `SEGA MEGAWIFI` when not matching Flatmap64 above) | `4 MiB < len <= 32 MiB` | does not match Flatmap64 rule above | **`Mapper::Ssf`** | Mapper evidence: \[2\] (`official` Sega 6-bit / 32 MiB), \[36\] (`consensus`); loader policy for unannotated > 4 MiB images
//! Any other `sys` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified
//! Any other `sys` (incl. `SEGA MEGAWIFI`) | `len <= 4 MiB` | any | Existing logic (`Mapper::Linear`, or `SF-001/002/004`) | \[1\] (`official`), \[41\]; MegaWiFi `$A130C0–$A130CF` window & NOR remain `U-0266`
//!```
//!
//! **Consistent `SEGA MEGAWIFI` rule:** `SEGA MEGAWIFI` has no dedicated mapper
//! special case here. SGDK `SEGA MEGAWIFI` builds emit ROM end `$000FFFFF` (\[35\]),
//! so `SEGA MEGAWIFI` simply follows the "any other `sys`" rows above (`len <= 4 MiB`
//! → linear; `4 MiB < len <= 8 MiB` with `$1A4 == $007FFFFF` and `$1B0–$1B1` not `"RA"` →
//! `Flatmap64`; else `len <= 32 MiB` → `Ssf`; `> 32 MiB` → bounded compatibility policy (§6.2)). The
//! `MegaWiFi` cartridge UART window (`$A130C0–$A130CF`) and fitted NOR descriptor
//! are tracked separately in [U-0266].
//!
//!
//!
//! 8. **Large-ROM banking catalog.**
//!
//!
//!```text
//! Scheme | Header / trigger | Registers & write width | Bank size & index width | Max addressable capacity | Slot 0 remappable? | ROM write-enable? | Backup save mechanism | `top-cart` type (or missing) | Citations & confidence
//! **Sega Standard Mapper (`315-5779`, TB #20)** | None required (standard `SEGA MEGA DRIVE` / `SEGA GENESIS`, or SGDK/Plutiedev `SEGA SSF`) | `$A130F1` SRAM ctrl; `$A130F3..FF` (odd byte) windows 1–7 | 512 KiB; **6-bit** (`D5–D0`, 64 banks) | **32 MiB** | No (fixed bank 0) | No | Standard `$A130F1` D0/D1 parallel SRAM at `$200000–$3FFFFF` | `Mapper::Ssf` | \[2\], \[36\] — `official`
//! **Terraonion MegaSD Enhanced SSF2** | `SEGA SSF2` at `$100` | `$A130F0` (`P` D7, `W` D5); `$A130F1` slot 0 (16-bit write to `$A130F0` updates both); `$A130F3..FD` slots 1–6; `$A130FF` slot 7 (`S` D7 + 4-bit) | 512 KiB; **4-bit** (`D3–D0`, 16 banks) | **8 MiB** | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | `$A130FF = $80` maps 16 KiB odd-byte NV-SRAM in slot 7 (`W=1` required); `$81` maps Mega-CD PCM chip | `Mapper::MegaSdSsf2` | \[18\] — `official`
//! **Terraonion MegaSD ROM + Mega-CD Mode 1** | `SEGA MEGASD` at `$100` | No bank registers; `$A130FF = $57` (`'W'`) enables ROM writes | Flat linear | **4 MiB** | N/A | Yes (`$A130FF = $57`) | 8 KiB Mega-CD internal BRAM (`$400000` CD BIOS/PRG/Word RAM) | `Mapper::MegaSdWritable` | \[18\] — `official`
//! **Terraonion MegaSD > 8 MiB path (FW `1.05 R02+`)** | Observed running *Demons of Asteborg* (~15 MiB) | Unpublished | Unpublished | ≥ 15–16 MiB (exact ceiling unpublished) | Unpublished | Unpublished | Unpublished | `unknown` | \[32\], \[33\] — `single-source` / `unknown`
//! **Krikzz Extended-SSF v2 (Mega EverDrive PRO)** | `SEGA SSF` at `$100` | `$A130F0–FE` **16-bit word writes** (`CTRL0` bits `P`(15), `W`(13), `L`(12), `C`(11, `#CART`)); see \[41\] D2 / `U-0163` for low-byte alias question | 512 KiB; **5-bit** (`D4–D0`, 32 banks) | **16 MiB** (banks 0–30 ROM = 15.5 MiB + bank 31 backup RAM) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 31 = full **512 KiB** battery backup RAM | `Mapper::EverDrivePro` | \[15\] — `official`
//! **Krikzz Extended-SSF v2 (Mega EverDrive X-series)** | `SEGA SSF` at `$100` | `$A130F0–FE` 16-bit word writes; `CTRL0` bits `P`(15), `X`(14, 32X), `W`(13), `L`(12) (plus `$A130E0–E6` SD/USB; `$A130D0–DA` math removed in later OS) | 512 KiB; **5-bit** (`D4–D0`, 32 banks; docs note "16 or 32 Mbyte depending on installed chip") | **16 MiB** (banks 30–31 reserved by OS) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 31 upper **256 KiB** battery SRAM | `Mapper::EverDriveX` | \[14\] — `official`
//! **Krikzz Extended-SSF v2 (Mega EverDrive v1/v2)** | `SEGA SSF` at `$100` | Same `CTRL0`–`CTRL7` layout as X-series (math regs retained) | 512 KiB; **5-bit** (`D4–D0`) | **16 MiB** (banks 30–31 reserved by OS) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 28 first **32 KiB** copied to SD | `Mapper::EverDriveV2` | \[14\] — `official`
//! **Krikzz `SSF-FS` (Dec 2026, PRO FW `v26.1202`)** | `SEGA SSF` at `$100` + guest startup detection | On PRO: banks 0–15 preloaded in PSRAM0, banks ≥ 16 LRU-cached from SD into 7 MiB (14-bank) PSRAM1 cache. On emulators and other carts: switches banks "as in the regular SSF mapper" (no register width specified in README) | 512 KiB; register width beyond standard SSF unspecified in \[29\] | **Virtually unlimited** on PRO SD; "limited by the emulator" elsewhere | Per underlying mapper | Per underlying mapper | Extended-SSF bank 31 on EverDrive, or `$A130F1` bit 0 + `$200000` SRAM on emulators | Out of scope for header default (see §3.4, `U-0018`) | \[29\], \[30\] — `official` for README behaviour; wider register width `unknown`
//! **Flatmap64 (`doragasu`)** | `SEGA MEGA DRIVE` with ROM end `$007FFFFF` and blank `$1B0` (no SRAM) | No bank registers; hardware ties `A22` to `#CART` so `$000000–$7FFFFF` maps continuously without colliding with Mega-CD | Flat linear | **8 MiB** | N/A | Flash `#WE` for CFI NOR save | Optional CFI NOR flash-save (`FL`, e.g. `$7D0000–$7EFFFF`, tracked in `U-0265`) | **Missing (`Mapper::Flatmap64`)** | \[35\], \[34\] — `official`
//! **Pier Solar (`T-5740`)** | Product code `T-5740*` (8 MiB) | Custom `/TIME` banking + boot protection + `/TIME` SPI EEPROM (`$A13009`/`$A1300B`) | Custom | **8 MiB** | Custom | No | 25-series 512 Kbit-class (64 KiB) SPI EEPROM inside `Mapper::PierSolar` | `Mapper::PierSolar { boot_offset }` (already models SPI EEPROM) | \[41\] (\[21\], \[22\], \[23\]), `U-0168`, `U-0263` — `single-source` / `unknown`
//! **Paprium (WaterMelon)** | Revision profile (~10 MiB / 80 Mbit) | Custom replacement boundary in `crates/top-cart/src/lib.rs` | Custom | **~10 MiB** (80 Mbit) | Custom | SDRAM | Custom | `Mapper::PapriumReplacement` | \[41\] (`W1`, `W2`), `U-0169` — `single-source` / `unknown`
//! **Sonic & Knuckles Lock-On** | Revision / paired-cart profile | `$A130F1` D0 toggles 256 KiB UPMEM patch at `$300000–$3FFFFF` (see `crates/top-cart/src/lib.rs`) | Base 2 MiB + top cart + 256 KiB patch | **4.25–5.25 MiB** combined | No | No | Inherited from locked top cart | `Mapper::LockOnUnit` with the top cart on its edge; `Mapper::LockOn` is the superseded one-image form | \[41\] (\[19\]), \[25\] (`sk`) — `hw-measured` / `consensus`
//!```
//!
//! Note: crates/top-cart/src/lib.rs (\[41\], citing its `K4`) also lists a `10M` mapper ID among
//! Mega `EverDrive` PRO's internal firmware IDs, with no public documentation of its
//! register or selection rules ([U-0163]).
//! No loader selection rule reaches it, so it is out of scope for `top-cart`.
//!
//!
//!
//! 9. **Terraonion `MegaSD` reference behaviour.**
//!
//! Terraonion's official **`MEGA SD DEV MANUAL REV.2`** (\[18\]) and
//! **`MegaSD_user_manual.pdf`** (\[31\]) are the authoritative primary sources for
//! `MegaSD` hardware modes. Terraonion's firmware binaries and full release notes
//! are gated behind a hardware serial-number login on Terraonion's support portal
//! (\[32\]), so undocumented firmware heuristics cannot be verified directly and are
//! marked `unknown` below rather than guessed.
//!
//! 1. **Header-based detection (\[18\] — `official`):**
//!    - **`SEGA MEGASD`** (space-padded to 16 bytes at `$100–$10F`): activates
//!      **ROM + Mega-CD Mode 1** hardware access. `MegaSD` loads the ROM (at
//!      `$000000–$3FFFFF`), loads the CD BIOS matching the disc's security sector
//!      (defaulting to EU if absent) at `$400000`, PRG RAM window at `$402000`,
//!      Word RAM at `$600000`, and CD ASIC registers at `$A12000`.
//!    - **`SEGA SSF2`** (at `$100–$10F`): activates the **`MegaSD` Enhanced SSF2**
//!      bank-switching mapper.
//!    - **Standard `SEGA MEGA DRIVE` / `SEGA GENESIS` + `.cue` in same folder:**
//!      activates the MD+ command overlay (`$03F7F6–$03FFFF`, opened by a single
//!      word write of `$CD54` to `$03F7FA`) without extra CD hardware.
//!    - **Undocumented strings (`SEGA SSF`, `SEGA DOA`, etc.):** not documented in
//!      `MegaSD_DEV_Manual.pdf` Rev. 2 (\[18\]) or `MegaSD_user_manual.pdf` (\[31\]).
//!      Community firmware summaries (\[32\], \[33\], `single-source`, lower confidence)
//!      record that **Firmware `1.05 R02`** added support for *Demons of Asteborg*
//!      (~15 MiB), confirming that `MegaSD`'s firmware loader contains additional
//!      title/header handling beyond the published Rev. 2 DEV manual, but its
//!      exact detection rules are unpublished (`unknown`). Plutiedev (\[36\],
//!      `single-source` on this point) states that `SEGA SSF` enables the mapper on
//!      Mega `EverDrive`, `MegaSD`, and `BlastEm`, without giving `MegaSD`'s register width
//!      or size limit. The *Astebros* demo (~15.5 MiB) declares `SEGA DOA` together
//!      with the SGDK `RA F8 20 $200000–$20FFFF` header (read from the corpus image
//!      during review, 2026-12-04); §2.5 sends it to the general > 4 MiB rule
//!      (`Mapper::Ssf`).
//!
//! 2. **Address map & max size per mode vs Sega standard mapper (\[18\] — `official`):**
//!    - **`SEGA MEGASD` mode:** No banking mapper; **4 MiB maximum**. Writing
//!      `$57` (`'W'`) to `$A130FF` makes the 4 MiB ROM space read/write RAM.
//!    - **`SEGA SSF2` Enhanced SSF2 mode:** **8 MiB maximum** (16 × 512 KiB banks,
//!      **4-bit** bank register `D3–D0`, max `$0F`, vs Sega TB #20's **6-bit**
//!      32 MiB). Key differences from Sega TB #20 (`315-5779`):
//!      - `$A130F0` is a dedicated control byte (`P-W-----`: bit 7 `P` = protect
//!        unlock, bit 5 `W` = ROM/SRAM/PCM write enable).
//!      - `$A130F1` (`----RRRR`) remaps **window 0** (`$000000–$07FFFF`) instead of
//!        acting as the Sega SRAM latch (window 0 is fixed to bank 0 on `315-5779`).
//!        **Reconciliation with crates/top-cart/src/lib.rs:** \[18\] p. 8
//!        explicitly states that `$A130F0` and `$A130F1` can be written in a single
//!        16-bit write to `$A130F0` (setting `P`/`W` in the upper byte and bank 0
//!        in the lower byte atomically). The GPGX model summarized in `crates/top-cart/src/lib.rs`
//!        (\[17\]) leaves window 0 stuck at 0 on `$A130F0` writes and applies the
//!        bit 7 / bit 5 masks to the low byte on a word write — a documented
//!        divergence from the official Terraonion DEV manual.
//!      - `$A130F3`, `$A130F5`, `$A130F7`, `$A130F9`, `$A130FB`, `$A130FD` select
//!        windows 1–6 using 4 bits (`----RRRR`).
//!      - `$A130FF` (`S---RRRR`) selects window 7 (`$380000–$3FFFFF`): when `S=0`,
//!        4-bit ROM bank `0–15`; when `S=1`, `$80` maps **16 KiB odd-byte
//!        non-volatile SRAM** and `$81` maps the **Mega-CD RF5C164 PCM chip**
//!        (`$380001–$381FFF` odd-byte registers, `$382001–$383FFF` odd-byte wave
//!        memory). Writing to either `$80` or `$81` requires `W=1` in `$A130F0`.
//!      - **MD+ overlay ID reconciliation (\[18\] p. 2):** \[18\] specifies `$03F7F6 =
//!        $4241` (`"BA"`) and `$03F7F8 = $5445` (`"TE"`), which actually spell
//!        `"BATE"` even though \[18\]'s prose contains a typo saying *"they form the
//!        word 'RATE'"* — explaining why `crates/top-cart/src/lib.rs` observes `"BATE"` on `MegaSD`
//!        vs `"RATE"` on Mega `EverDrive` PRO.
//!      - **MD+ file/DMA commands `$1C–$21` (\[18\] pp. 4–5):** Added in Firmware
//!        1.04; command `$1D` can DMA file bytes directly into `MegaSD`'s physical
//!        ROM space (`$000000–$7FFFFF`, 8 MiB physical offset), and \[18\] explicitly
//!        directs developers to use the SSF2 extended mapper to access data stored
//!        beyond `$400000`.
//!
//! 3. **Defaults for unannotated images > 4 MiB (`unknown`):**
//!    - Neither `MegaSD_DEV_Manual.pdf` Rev. 2 (\[18\]), `MegaSD_user_manual.pdf`
//!      (\[31\]), nor the Terraonion product page (\[17\]) documents what `MegaSD`'s
//!      loader does with an unannotated > 4 MiB ROM (standard `SEGA MEGA DRIVE` /
//!      `SEGA GENESIS` header, > 4 MiB). Community notes confirm `MegaSD` runs
//!      *Super Street Fighter II* (5 MiB) and *Demons of Asteborg* (~15 MiB as of
//!      FW `1.05 R02`, \[32\]), showing an undocumented > 4 MiB / > 8 MiB path
//!      exists, but its default threshold, bank-register width, and size limit are
//!      **unpublished (`unknown`)** and tracked in
//!      [U-0018].
//!
//! 4. **Saves (SRAM and EEPROM handling):**
//!    - **`SEGA MEGASD` mode (\[18\], `official`):** uses 8 KiB Mega-CD internal
//!      BRAM (auto-formatted on first run if no save file exists).
//!    - **`SEGA SSF2` mode (\[18\], `official`):** uses 16 KiB odd-byte NV-SRAM in
//!      special bank `$80` at `$380000–$3FFFFF` (`W=1` required; writes trigger
//!      SD card persistence).
//!    - **Standard ROMs with `RA` SRAM or serial EEPROM headers (\[31\], \[17\]):**
//!      The product page (\[17\]) and user manual (\[31\]) advertise automatic SRAM
//!      and EEPROM save support per game, but **neither document specifies how
//!      `MegaSD` resolves ambiguous `RA E8 40` EEPROM headers** or malformed `RA`
//!      ranges. Whether `MegaSD` uses an internal checksum/serial table, header
//!      heuristics, or both is **unpublished (`unknown`)**.
//!
//!
//!
//! 10. **`MegaSD` vs Mega `EverDrive` PRO/X7 and the `SEGA SSF` clash.**
//!
//! Krikzz's public documentation (\[14\], \[15\], \[16\], \[29\], \[30\]) provides a
//! verifiable contrast to `MegaSD`:
//!
//!
//!```text
//! Aspect | Terraonion MegaSD (\[17\], \[18\], \[31\], \[32\]) | Krikzz Mega EverDrive PRO / X7 (\[14\], \[15\], \[16\], \[29\], \[30\])
//! **Header trigger for extended mapper** | `SEGA SSF2` (Enhanced SSF2, 8 MiB) and `SEGA MEGASD` (4 MiB Mode 1) | `SEGA SSF` (Extended-SSF v2, 16 MiB on PRO/X/v1-v2; also used by `SSF-FS` Dec 2026)
//! **Max ROM capacity** | 8 MiB documented in `SEGA SSF2` (\[18\]); ≥ 15 MiB undocumented (`1.05 R02`, \[32\]) | 16 MiB in Extended-SSF (\[14\], \[15\]); **virtually unlimited** via `SSF-FS` SD bank-caching on PRO (\[29\], \[30\] `v26.1202`)
//! **Slot 0 & `CTRL0` width** | `$A130F0` byte (`P/W`) + `$A130F1` byte (`D3–D0`), or one 16-bit write to `$A130F0` | `$A130F0` 16-bit word (`P/W/L/C` on PRO, `P/X/W/L` on X + `D4–D0`; see \[41\] D2 / `U-0163` regarding low-byte alias)
//! **SRAM in extended mapper** | Special bank `$80` at `$A130FF` (16 KiB odd-byte NV-SRAM) | Bank 31 (512 KiB on PRO, upper 256 KiB on X; bank 28 first 32 KiB on v1/v2)
//! **Save handling on standard ROMs (SRAM/EEPROM ambiguity)** | Unpublished (`unknown`) | **Header + internal title database + user override menu** (\[16\], \[30\]): official `MEGAOS` changelogs (\[30\]) explicitly show per-title database fixes (*Wonder Boy V* and *Rockman Mega World Alt 1* in `MEGAOS-V4.11`, *Turma da Mônica* in `MEGAOS-V4.20`, `24C04`/`24X02` EEPROM support in `megapro-fw-v24.1129`) plus a **"Rom Configuration" manual override menu** (`MEGAOS-V4.20`) so users can override save type and region for unknown or homebrew images
//!```
//!
//! **The critical `SEGA SSF` header clash (SGDK / Plutiedev vs Krikzz Extended-SSF)**
//!
//! Two major ecosystems emit `"SEGA SSF        "` at `$100–$10F` with
//! **mutually incompatible register expectations**:
//!
//! 1. **SGDK (\[35\] showing the SGDK header template when banking is enabled) and
//!    Plutiedev (\[36\]):** emit `"SEGA SSF        "` for the **Sega standard TB #20
//!    6-bit mapper** (`Mapper::Ssf`, up to **32 MiB**, bank 0 fixed, `$A130F1`
//!    D0/D1 SRAM latch at `$200000`). SGDK's default banking header emits
//!    `"SEGA SSF        "` together with `"RA" 0xF820 0x00200000..0x0020FFFF`
//!    (\[35\]), and *Overdrive 2* (~8 MiB, no `RA`, read from corpus) expects the
//!    standard SSF mapper.
//! 2. **Krikzz Extended-SSF v2 (\[14\], \[15\]):** also specifies `"SEGA SSF"` at
//!    `$100` for its **5-bit, 16 MiB mapper** (`Mapper::EverDrivePro`, slot 0
//!    remappable, bank 31 backup RAM, no `$A130F1` SRAM latch).
//!
//! Mapping an SGDK `SEGA SSF` + `RA` image to `Mapper::EverDrivePro` breaks
//! `$A130F1` SRAM enable and wraps any ROM above 16 MiB. Conversely, Krikzz's own
//! `SSF-FS` documentation (\[29\]) explicitly specifies that the same `SEGA SSF`
//! binary runs on both Mega `EverDrive` PRO (SD-backed cache + bank-31 backup RAM)
//! and emulators (regular SSF banking + `$A130F1` bit 0 / `$200000` backup RAM) by
//! detecting the environment at startup. Defaulting `SEGA SSF` (≤ 32 MiB, with or
//! without `RA`) to `Mapper::Ssf` therefore serves SGDK, *Overdrive 2*, and
//! `SSF-FS` binaries cleanly, while keeping Krikzz Extended-SSF-only images on
//! explicit board selection (`Mapper::EverDrivePro` / `EverDriveX` / `EverDriveV2`).
//!
//!
//! **3.4 Default rule for images > 4 MiB and capacity-overflow policy**
//!
//! 1. **Documented Terraonion `MegaSD` strings (\[18\], `official`):**
//!    `SEGA SSF2` (`len <= 8 MiB`) → `Mapper::MegaSdSsf2`; `SEGA MEGASD`
//!    (`len <= 4 MiB`) → `Mapper::MegaSdWritable`. Do **not** adopt `MegaSD`'s
//!    undocumented > 8 MiB or unannotated > 4 MiB behaviour because Terraonion has
//!    not published it (`unknown`).
//! 2. **`SEGA SSF` (`len <= 32 MiB`, with or without `RA`):**
//!    **Loader policy:** select `Mapper::Ssf` (mapper evidence: \[2\] `official`;
//!    header-clash rationale: \[35\], \[36\], \[29\]). `EverDrive` extended mappers stay
//!    explicit-only.
//! 3. **Any other system string (including `SEGA MEGA DRIVE`, `SEGA GENESIS`,
//!    `SEGA DOA`, and `SEGA MEGAWIFI`) with `len > 4 MiB`:**
//!    - **Flatmap64 (`4 MiB < len <= 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and
//!      `$1B0–$1B1` not `"RA"`):** select **`Mapper::Flatmap64`** (\[35\] `official` Flatmap64 README
//!      documents `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, and no SRAM;
//!      verified corpus SSF images — *Super Street Fighter II*, *Demons of
//!      Asteborg*, *Astebros* demo, and *Overdrive 2* — all keep `$1A4 == $003FFFFF`,
//!      making `$1A4 == $007FFFFF` with `$1B0–$1B1` not `"RA"` a clean discriminator).
//!    - **Otherwise, `len <= 32 MiB`:** select **`Mapper::Ssf`** (mapper evidence:
//!      \[2\] `official`, \[36\] `consensus`; loader policy for unannotated > 4 MiB
//!      ROMs).
//! 4. **Capacity-overflow policy — NEVER silently truncate:**
//!    Known-board capacities remain unchanged. Other images above 32 MiB follow
//!    the adopted bounded `SsfWide8` policy in §6.2 and
//!    crates/top-cart/src/mapper.rs §6. No public hardware claim
//!    extends Sega TB #20 beyond six bits. This decision supersedes earlier
//!    statements here that all > 32 MiB images require an explicit profile.
//!
//!
//!
//! 11. **Default rule for > 4 MiB images and capacity overflow.**
//!
//! 1. **Documented Terraonion `MegaSD` strings (\[18\], `official`):**
//!    `SEGA SSF2` (`len <= 8 MiB`) → `Mapper::MegaSdSsf2`; `SEGA MEGASD`
//!    (`len <= 4 MiB`) → `Mapper::MegaSdWritable`. Do **not** adopt `MegaSD`'s
//!    undocumented > 8 MiB or unannotated > 4 MiB behaviour because Terraonion has
//!    not published it (`unknown`).
//! 2. **`SEGA SSF` (`len <= 32 MiB`, with or without `RA`):**
//!    **Loader policy:** select `Mapper::Ssf` (mapper evidence: \[2\] `official`;
//!    header-clash rationale: \[35\], \[36\], \[29\]). `EverDrive` extended mappers stay
//!    explicit-only.
//! 3. **Any other system string (including `SEGA MEGA DRIVE`, `SEGA GENESIS`,
//!    `SEGA DOA`, and `SEGA MEGAWIFI`) with `len > 4 MiB`:**
//!    - **Flatmap64 (`4 MiB < len <= 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and
//!      `$1B0–$1B1` not `"RA"`):** select **`Mapper::Flatmap64`** (\[35\] `official` Flatmap64 README
//!      documents `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, and no SRAM;
//!      verified corpus SSF images — *Super Street Fighter II*, *Demons of
//!      Asteborg*, *Astebros* demo, and *Overdrive 2* — all keep `$1A4 == $003FFFFF`,
//!      making `$1A4 == $007FFFFF` with `$1B0–$1B1` not `"RA"` a clean discriminator).
//!    - **Otherwise, `len <= 32 MiB`:** select **`Mapper::Ssf`** (mapper evidence:
//!      \[2\] `official`, \[36\] `consensus`; loader policy for unannotated > 4 MiB
//!      ROMs).
//! 4. **Capacity-overflow policy — NEVER silently truncate:**
//!    Known-board capacities remain unchanged. Other images above 32 MiB follow
//!    the adopted bounded `SsfWide8` policy in §6.2 and
//!    crates/top-cart/src/mapper.rs §6. No public hardware claim
//!    extends Sega TB #20 beyond six bits. This decision supersedes earlier
//!    statements here that all > 32 MiB images require an explicit profile.
//!
//!
//!
//! 12. **Header default rules (implementation contract).**
//!
//! Let `len` be the normalized image byte length and `sys` be `$100–$10F` with
//! trailing ASCII spaces trimmed:
//!
//! 1. `product` (`$183–$18A`) starts with `"T-5740"` → `NeedsProfile`.
//! 2. `sys == "SEGA SSF2"`: `len <= 8 MiB` → `Mapper::MegaSdSsf2`, else
//!    `NeedsProfile`.
//!    `sys == "SEGA MEGASD"`: `len <= 4 MiB` → `Mapper::MegaSdWritable`, else
//!    `NeedsProfile` (unchanged).
//! 3. **Compatibility decision:** after the known-board
//!    rules above, images with `32 MiB < len <= 128 MiB`
//!    automatically select **`Mapper::SsfWide8`**, including `SEGA SSF`.
//!    This is an unverified compatibility profile (`single-source` behavior),
//!    not a wider Sega hardware claim. A partial final bank is accepted and zero-filled
//!    beyond its original bytes. Images over 128 MiB return
//!    `NeedsProfile(WideSsfCapacityExceeded)` with their own capacity sentence. Explicit
//!    choice `ssf-wide8` is also available in the per-game Cartridge board menu
//!    for otherwise valid nonempty images through 128 MiB, including small/partial images.
//!    See crates/top-cart/src/mapper.rs §6.
//!    For `sys == "SEGA SSF"`, `len <= 32 MiB` still selects `Mapper::Ssf`.
//!    Applies with or without `RA`; `EverDrive` extended mappers stay explicit-only.
//! 4. Any other `sys` (including `SEGA DOA` and `SEGA MEGAWIFI`), when
//!    `len > 4 MiB`:
//!    - `len <= 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and `$1B0–$1B1` is not `"RA"` →
//!      `Mapper::Flatmap64` (new). The test is on the two marker bytes only:
//!      \[35\]'s header patch blanks `$1B0–$1B1` to two spaces but leaves the SGDK
//!      `$1B2–$1BB` bytes (`$F820`, `$200000`, `$20FFFF`) in place, so the loader
//!      must not parse `$1B2–$1BB` to decide this rule. An `FL` image here gets
//!      `Flatmap64` with saves disabled under rule 6;
//!    - else `len <= 32 MiB` → `Mapper::Ssf`;
//!    - else → rule 3's bounded compatibility profile or refusal.
//!      When `len <= 4 MiB` → existing logic (`Mapper::Linear`, or the
//!      `SF-001/002/004` mappers).
//! 5. Save selection, after the mapper:
//!    - valid parallel `RA` → as today;
//!    - `RA` with `$1B2 ∈ {$E8, $A8}`, `$1B3 == $40`, and range **exactly**
//!      `$200001–$200001` →
//!      `Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))`,
//!      always non-volatile (bit 6 of `$1B2` ignored, see §2.1);
//!    - other serial-EEPROM `RA`, malformed `RA`, or `FL` → rule 6;
//!    - start `$FF0000` → `Save::None` (unchanged).
//! 6. When the mapper can address the image and the save device is the only
//!    unsupported part, the loader selects that mapper with `Save::None` and
//!    `Provenance::SaveDisabled` ("save hardware unknown — saves disabled"). A
//!    supplied board can override the fallback.
//!
//!
//! 13. **Types to build and not to build.**
//!
//! - **Build:**
//!   - `Mapper::Flatmap64` (8 MiB flat linear `$000000–$7FFFFF`, `#CART` tied to
//!     `A22`)
//!   - `ParallelKind::ParallelEeprom` (built, see `eeprom::parallel`. Its write
//!     cycle uses the maxima of the Samsung data books, so it needs no entry in
//!     `docs/hacks/REGISTRY.toml`; the measured time is [U-3630])
//!   - `Mapper::Codemasters2In1` (built, see `reset_pair`; for paired `SR16V7-2`
//!     profiles). Two-chip boards
//!     (`Codemasters2In1`, Sonic & Knuckles `LockOn`) are selectable **only** through
//!     explicit board metadata or a revision profile, never from a CSV row: the
//!     CSV rows for them stay `reference`, and combining several images into one
//!     load is out of scope for the table (project loader policy).
//!   - Selection-provenance enum (`Explicit` | `Revision` | `Exception` |
//!     `HeaderDefault(rule_id)`) carried on `Selection::Board`
//!   - Typed `BoardProfileRow` parser for the structured board-profiles.csv
//!     schema (§1.1)
//! - **Do NOT build:**
//!   - Hardware-backed wider SSF (unresolved; `SsfWide8` is only compatibility policy)
//!   - `Mapper::Map10M` (no selection rule reaches it; out of scope)
//!   - `Save::SpiEeprom95320` (512 Kbit-class SPI EEPROM is already modeled inside
//!     `Mapper::PierSolar`)
//!
//!
//! # Known unknowns
//!
//! - [U-0018] — generic loader-policy and > 32 MiB open questions.
//! - [U-0161] — SRAM/FRAM capacity, aperture and unverified bad-RA PCBs.
//! - [U-0162] — per-title EEPROM chip/wiring disputes and reset.
//! - [U-0163] — `EverDrive` model/firmware map.
//! - [U-0164] — Lock-On and J-Cart.
//! - [U-0167] — flash-cart command matrix.
//! - [U-0168] — Pier Solar SPI part and protection handshake.
//! - [U-0263] — T-5740 SPI wiring and part selection.
//! - [U-0265] — FL CFI part tables.
//! - [U-0266] — SEGA MEGAWIFI window and NOR descriptor.
//! - [U-0262] — cartridge save access from the 32X side.
//! - [U-3630] — parallel EEPROM write time and untraced boards.
//!
//! # References
//!
//! 1. Header and external RAM convention, development board word writes | [Sega Genesis Software Manual](https://segaretro.org/images/9/95/GenesisSoftwareManual.pdf), 1991/07/09 reference 229 “Cartridge,” §§1–3 pp. 1–3 and 02/20/92 S-W revision p. 86. Territory extensions: ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:1078–1117 | `official` for the manual fields, `single-source` for latter parser conventions
//!
//! 2. Standard six-bit mapper map, reset, RAM control | [Sega Genesis Technical Bulletin #20](https://segaretro.org/images/2/27/GenesisTechnicalBulletins.pdf), “Regarding the Production of Games over 16 Mbits,” p. 2, “Regarding MEGA DRIVE Bank Switching,” pp. 3–4 | `official`
//!
//! 3. Protection and compatibility symptoms | Known-bugs research, MD-073–088, 106, 110–111, 120–124, 130, 132, 134–135 and CD-044 | `single-source` per report
//!
//! 4. TMSS boot cartridge read and distinction between console and metadata | Sega Genesis Technical Bulletin #18 and [Plutiedev ROM header](https://www.plutiedev.com/rom-header), System Type; [MegaDrive Wiki, TMSS](https://md.railgun.works/index.php?title=Trademark_Security_System) | `official` for requirement, `single-source` for read observation
//!
//! 5. SRAM header corrections, fill choices, other flash convention | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sram.c:48–155 | `single-source`
//!
//! 6. Sega mapper and lock-on implementation | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1223–1329, 2287–2314 | `single-source`
//!
//! 7. Header-derived lane ranges and save evidence, lock-on metadata | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external.rs:12–112; ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:72–124 | `single-source`
//!
//! 8. Linear-board RAM always writable; D1-to-write-enable wiring doubt | ref: ares@1875ec6:ares/md/cartridge/board/linear.cpp, standard.cpp | `single-source`
//!
//! 9. EEPROM part and board map, phase and generic lane wrappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_i2c.c:65–155, 178–264, 286–618, 623–890; [author's Genesis Serial EEPROM notes](https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf) | `single-source` for PCB/part mapping
//!
//! 10. Differing EEPROM addresses and part associations | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external/metadata.rs:27–153 | `single-source`
//!
//! 11. X24C01/02 protocol and part timings | [Xicor Data Book](https://bitsavers.trailing-edge.com/components/xicor/1990_Xicor_Data_Book.pdf), X24C01 and X24C02 individual data sheets | `official`
//!
//! 12. Conventional 24C01C/02C/04C/08C/16C protocol, timing and addressing | [Microchip DS20006141A](https://ww1.microchip.com/downloads/en/DeviceDoc/AT24C01C-AT24C02C-AT24C04C-AT24C08C-Data-Sheet-20006141A.pdf), AC characteristics and device operation; [DS20006051](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/AT24C16C-16-Kbit-I2C-Serial-EEPROM-DS20006051.pdf), same sections | `official`
//!
//! 13. 24C65 cache, pointer and programming times | [Microchip DS21073J](https://ww1.microchip.com/downloads/en/DeviceDoc/21073j.pdf), §§1, 3–5, 7–8 | `official`
//!
//! 14. X-series Extended SSF and I/O | [Krikzz, extended_ssf-v2.txt](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt), 2014-09-22, lines 4–65; [original Mega EverDrive v1 version](https://krikzz.com/pub/support/mega-everdrive/v1/dev/extended_ssf-v2.txt) | `official`
//!
//! 15. PRO/CORE word spec and SSF reference RTL behaviour | ref: mega-ed-pub@7064f45:extended-ssf.md:1–51; ref: mega-ed-pub@7064f45:fpga/mapper/map_ssf/map_ssf.sv:16–111 | `official`
//!
//! 16. PRO usage, modes, restrictions and ROM suffixes | [Krikzz, Mega EverDrive PRO user manual](https://krikzz.com/pub/support/mega-everdrive/pro-series/mega-ed-pro-manual.pdf), pp. 2–3, 12–13; ref: mega-ed-pub@7064f45:edio/README.md:1–13 | `official`
//!
//! 17. Terraonion `MegaSD` interface evidence | [Terraonion MegaSD product and DEV manual](https://terraonion.com/en/product/megasd/index.html); ref: Genesis-Plus-GX@2499cd3:core/cart_hw/megasd.c:77–101, 150–343, 479–971; ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:537–575 | `official` for product scope, `single-source` for driver behavior
//!
//! 18. Terraonion `MegaSD` DEV manual Rev. 2 | Terraonion, *MEGA SD DEV MANUAL REV.2* (`https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf`, 9 pp.; Wayback snapshot `20230314184450`), MD+ commands `$10–$21`, `SEGA MEGASD` Mode 1, `SEGA SSF2` enhanced mapper | `official`
//!
//! 19. Lock-on decode and patch overlay | [Plutiedev, Sonic & Knuckles Lock-on](https://plutiedev.com/lockon); [sanni cartridge reader, MD support](https://github.com/sanni/cartreader/blob/master/Cart_Reader/MD.ino), lock-on path; G2 | `single-source` for full physical forwarding; independent agreement on patch window
//!
//! 20. Pad packing and shared TH | ref: Genesis-Plus-GX@2499cd3:core/input_hw/gamepad.c:290–305; I1 | `single-source`
//!
//! 21. Pier Solar mapper and protection approximation | ref: PicoDrive@91a378c:pico/carthw/carthw.c:310–498 | `single-source`
//!
//! 22. SPI model and phase behavior | ref: `PicoDrive@91a378c:pico/carthw/eeprom_spi.c:43–359` | `single-source`
//!
//! 23. CFI NOR parts and layouts, T-5740 SPI EEPROM board | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/flash_cfi.c, `flash_cfi.h`, `md_cart.c` (CFI and T-5740 selection), `eeprom_spi.h` | `single-source`
//!
//! 24. FM1208S Sonic 3 variant and FM1808 part behaviours | [Sonic 3 FeRAM adapter](https://test.hackaday.io/project/13425-sonic-3-feram-adapter/discussion-173644); [Radio 2005-11, Japanese Sonic 3 PCB tracing, fig. 9](https://tehnoarhiv.cc/ra/2005-11.pdf); [Ramtron FM1808 data sheet](https://www.tme.eu/Document/c5908833f432af44bdcf17ff6a3c32df/fm1808ds_r3_1.pdf), AC characteristics | `single-source` for mapped board details, `official` for FM1808
//!
//! 25. Sonic 3 `171-6658A` physical PCB inspection (`512 × 8` FRAM) | `RetroShock`, *Mega Drive / Genesis PCB Preservation Project* (`http://retroshock.bplaced.net/mdg_pcb.html` and `http://retroshock.bplaced.net/downloads/megadriv.xml`, 2015-04-04, `sonic3`) | `hw-measured`
//!
//! 26. Ramtron `FM1208S` 4-Kbit (`512 × 8`) organization | Ramtron International, *FM1208S 4Kb Nonvolatile FRAM* datasheet (512 × 8-bit parallel FRAM) | `official`
//!
//! 27. Eke-Eke, *Serial EEPROM emulation* v1 (`gen_eeprom.pdf`, July 2007, `https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf`) | `consensus` / `single-source`
//!
//! 28. Eke-Eke, *Serial EEPROMs in Sega Genesis / Mega Drive cartridges* v2 (`gen_eeprom.pdf`, 2010-09-30, 5 pp., Wayback Machine archive `https://web.archive.org/web/20130107164242/http://genplus-gx.googlecode.com/files/gen_eeprom.pdf`) | `consensus` / `single-source`
//!
//! 29. Krikzz, *SSF-FS README* (`https://github.com/krikzz/mega-ed-pub/blob/afcca4b5eb2b46360125cf05fd492c09592704cb/ssf-fs/README.md`, added in `006cca4`, revised in `afcca4b`, 2026-12-04; documentation README only) | `official` for README statements
//!
//! 30. Krikzz, Official *Mega `EverDrive` PRO* (`https://krikzz.com/pub/support/mega-everdrive/pro-series/firmware/changelog.txt`, through `mega-pro-fw-v26.1202`, incl. `MEGAOS-V4.11`, `MEGAOS-V4.20`, and `megapro-fw-v24.1129`) & *X-series* (`https://krikzz.com/pub/support/mega-everdrive/x3x5x7/OS/changelist.txt`) firmware changelogs | `official` (`single-source` for specific title DB entries)
//!
//! 31. Terraonion, *`MegaSD` User Manual* (`MegaSD_user_manual.pdf`, archived 2022-04-30 from `downloads.terraonion.com`) | `official`
//!
//! 32. MD Nomad / Japanese `MegaSD` firmware overview (`mdnomad.com`, covering FW `1.05 R02` *Demons of Asteborg* & serial-gated support portal) | `single-source` (lower confidence, community summary)
//!
//! 33. `RetroGamingBanter` `MegaSD` firmware `1.06 R12` notes | `single-source` (lower confidence, community summary)
//!
//! 34. Jesús Alonso (`doragasu`), *SGDK Flash Save Manager README* (`https://github.com/Stephane-D/SGDK/blob/394ceb05e28f86d29725397a4c58cf7b99fe63a4/src/ext/flash-save/README.md`, commit `394ceb0`, 2026-01-29) | `official` (devkit/hardware author)
//!
//! 35. Jesús Alonso (`doragasu`), *Flatmap64* cartridge hardware README (`https://gitlab.com/doragasu/flatmap64/-/blob/7cbf3ca5ecba14c668f87765fb7a05601dfb894a/README.md`, commit `7cbf3ca5`, 2025-02-05) | `official` (hardware author)
//!
//! 36. Sik / Plutiedev, *Beyond 4MB* (`https://www.plutiedev.com/beyond-4mb`) | `consensus` (developer reference)
//!
//! 37. Black Falcon Games, *Console Save Types* & 2019-04-30 physical teardowns of Accolade *Summer Challenge* (`KM28C16-15`) and *Winter Challenge* (`KM28C16-20`) | `hw-measured` (physical teardown) / `single-source` (list)
//!
//! 38. Catapult patent US5624316A, physical cartridge backup utility and private image observations. XBAND evidence and trace | `single-source` for the register bit, `consensus` for the bank exchange
//!
//! 39. archived project notes, *Tec Toy Mega Net (Brazil, 1995): cartridge, modem and online protocol* (`knowledge/topics/meganet-tectoy-protocol.md`, 2026-12), our own disassembly of the cartridge program; see meganet.md | `single-source` (code reading, no hardware)
//!
//! 40. No-Intro, *Sega - Mega Drive - Genesis* DAT v2026.11.14 (2,800 entries, `libretro-database`) | `consensus` (hash/identity reference only)
//!
//! 41. This repo, crates/top-cart/src/lib.rs | Internal spec cross-reference
//!
//! [U-0018]: archived source
//! [U-0161]: archived source
//! [U-0162]: archived source
//! [U-0163]: archived source
//! [U-0164]: archived source
//! [U-0167]: archived source
//! [U-0168]: archived source
//! [U-0262]: archived source
//! [U-0263]: archived source
//! [U-0265]: archived source
//! [U-0266]: archived source
//!
//! [U-3630]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3630-md-parallel-eeprom-write-cycle.md

use core::num::NonZeroU32;
use top_bus::MasterId;
use top_state::{Pod, Put, Xxh64};

use crate::{CartError, Eeprom, Flash, Header, Image, Part, Wiring};

const LINEAR_LIMIT: usize = 0x40_0000;
const FLATMAP64_LIMIT: usize = 0x80_0000;
const SSF_LIMIT: usize = 0x200_0000;
const WIDE_SSF_LIMIT: usize = 0x800_0000;

/// Capacity ID on a non-bootable Mega CD backup cartridge (gate array §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdBackupSize(u8);

impl CdBackupSize {
    /// Only powers of two from 8 through 512 KiB have a defined ID.
    #[must_use]
    pub const fn from_kib(kib: u16) -> Option<Self> {
        match kib {
            8 => Some(Self(0)),
            16 => Some(Self(1)),
            32 => Some(Self(2)),
            64 => Some(Self(3)),
            128 => Some(Self(4)),
            256 => Some(Self(5)),
            512 => Some(Self(6)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn bytes(self) -> usize {
        8192 << self.0
    }

    pub(crate) const fn id(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapper {
    Linear,
    /// Linear cartridge ROM with an attached SVP coprocessor.
    Svp,
    Ssf,
    Flatmap64,
    EverDriveX,
    EverDriveV2,
    EverDrivePro,
    EverDriveCdRam128,
    EverDriveCdRam256,
    /// Mega CD Mode 2. No program ROM or flash cartridge ports.
    CdBackup(CdBackupSize),
    MegaSdSsf2,
    MegaSdWritable,
    /// Lock-on over one pre-combined image. Superseded by [`Self::LockOnUnit`]
    /// with a second cartridge on its edge; removal is step 9 of ADR-0041.
    /// Build it from no new code.
    LockOn {
        top_present: bool,
        top_mask: u32,
    },
    RealtecPins,
    RealtecSpan,
    MulticartBase,
    MulticartRotate,
    Radica64,
    Radica128,
    Multicart1800 {
        menu: u8,
    },
    Golden250,
    Wd1601,
    Sf001,
    Sf002,
    Sf004,
    /// P5/P6 compatibility model. The verified profile supplies the boot
    /// slice's byte offset in the normalized image.
    PierSolar {
        boot_offset: u32,
    },
    /// W1 public replacement boundary. The composition supplies the CPU
    /// initiator and the peer profile supplies the populated SDRAM capacity.
    PapriumReplacement {
        cpu: MasterId,
        sdram_bytes: u32,
    },
    /// Eight-bit wide SSF compatibility profile (single-source: `PicoDrive`).
    /// Slot 0 is fixed; standard SRAM and the 4 MiB aperture are independent.
    /// Not verified on hardware. The final bank is zero-padded at construction.
    SsfWide8,
    /// Tec Toy Mega Net: linear ROM below `$200000` and a modem UART on
    /// the odd bytes of `$200001`-`$20000F` (`crates/top-cart/src/meganet.rs`).
    MegaNet,
    /// Catapult XBAND (USA) modem cartridge.
    Xband,
    /// Lock-on unit with its own cartridge edge (`crates/top-cart/src/lock_on.rs`).
    /// `patch` tells whether the 256 KiB patch chip is fitted.
    LockOnUnit {
        patch: bool,
    },
    /// Two ROMs that change places on each console reset
    /// (`crates/top-cart/src/reset_pair.rs`). `split` is the size of the first.
    Codemasters2In1 {
        split: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lane {
    Even = 0,
    Odd = 1,
    Both = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ParallelKind {
    Sram = 0,
    Fram = 1,
    /// 2 KiB part with a timed page write (`crates/top-cart/src/eeprom/parallel.rs`).
    ParallelEeprom = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveGate {
    Always,
    Standard { protect_wired: bool },
    Mapper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelSave {
    /// First and last decoded byte on the wired lane(s), inclusive.
    pub start: u32,
    pub end: u32,
    pub lane: Lane,
    /// Physical capacity. Selected addresses beyond it repeat the chip.
    pub bytes: u32,
    pub gate: SaveGate,
    pub kind: ParallelKind,
    pub retained: bool,
    pub other_lane_rom: bool,
}

impl ParallelSave {
    pub(crate) fn valid(self) -> bool {
        self.start <= self.end
            && self.end < 0x80_0000
            && self.bytes != 0
            && self.bytes <= 0x80_0000
            && match self.lane {
                Lane::Even => (self.start | self.end) & 1 == 0,
                Lane::Odd => (self.start & self.end) & 1 == 1,
                Lane::Both => true,
            }
            && (self.kind != ParallelKind::ParallelEeprom
                || self.bytes == crate::eeprom::parallel::CAPACITY
                    && self.retained
                    && self.lane != Lane::Both)
    }

    pub(crate) fn index(self, addr: u32) -> Option<usize> {
        let rel = addr.checked_sub(self.start)?;
        if addr > self.end {
            return None;
        }
        let offset = match self.lane {
            Lane::Both => rel,
            Lane::Odd | Lane::Even if rel & 1 == 0 => rel / 2,
            Lane::Odd | Lane::Even => return None,
        };
        Some((offset % self.bytes) as usize)
    }

    pub(crate) fn aperture(self, addr: u32) -> bool {
        addr & !1 >= self.start & !1 && addr & !1 <= self.end & !1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    None,
    Parallel(ParallelSave),
    Eeprom(Eeprom),
    Flash(Flash),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board {
    /// Loader metadata. Excluded from hardware and savestate identity.
    pub provenance: Provenance,
    pub mapper: Mapper,
    pub save: Save,
    /// Physical ROM address lines. Apply before checking for populated bytes.
    pub rom_mask: u32,
    pub jcart: bool,
    /// MD reference ticks per millisecond, from the composition's clock.
    pub ticks_per_ms: u32,
    pub md_plus: bool,
    /// Explicit `MegaSD` MD+ device; independent of the legacy transport flag.
    pub megasd: Option<crate::megasd::Config>,
    pub x_math: bool,
    /// Populated writable ROM memory on `EverDrive` and `MegaSD` profiles.
    /// Without verified capacity, only the loaded image is populated.
    pub psram_bytes: Option<NonZeroU32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    PlainLinear,
    Explicit,
    Revision,
    Exception,
    HeaderDefault(HeaderRule),
    /// A known unresolved image loaded using the ordinary header rules.
    Unverified(Option<HeaderRule>),
    /// Save hardware unknown. The board loads with saves disabled.
    SaveDisabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderRule {
    MegaSdSsf2,
    MegaSdWritable,
    SsfMarker,
    LargeSsf,
    WideSsfCompatibility,
    Flatmap64,
    SfProduct,
    ParallelRam,
    SegaEeprom,
    SvpMarker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Board(Board),
    /// The header does not determine a mapper that can address the image.
    NeedsProfile,
    ImageTooLarge {
        bytes: usize,
        capacity: usize,
    },
}

/// Which declaration still needs a board profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileReason {
    /// A `T-5740` product code on an image that is not a known release.
    SerialEeprom,
    /// An extended mapper marker with an image larger than the board supports.
    ExtendedMapper,
    /// An image requiring an unidentified large-ROM board.
    LargeImage,
    /// The bounded wide-SSF compatibility profile cannot address this image.
    WideSsfCapacityExceeded,
    /// An unresolved catalog entry whose header also leaves the mapper open.
    KnownUnresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionError {
    NeedsProfile(ProfileReason),
    ImageTooLarge { bytes: usize, capacity: usize },
}

pub(super) enum ProfileMatch {
    None,
    #[cfg(feature = "board-exceptions")]
    Exception(Board),
    #[cfg(feature = "board-exceptions")]
    Unresolved,
}

impl ProfileMatch {
    fn unresolved(&self) -> bool {
        match self {
            #[cfg(feature = "board-exceptions")]
            Self::Unresolved => true,
            _ => false,
        }
    }
}

impl Board {
    #[must_use]
    pub fn fingerprint(self, seed: u64) -> u64 {
        let mut w = Xxh64::new(seed);
        self.describe_identity(&mut w);
        w.finish()
    }

    /// The canonical PCB configuration used by fingerprints and File identity.
    pub fn describe_identity(self, w: &mut impl Put) {
        w.put(b"MDPCB\0\x01");
        self.mapper.identity(w);
        self.save.identity(w);
        self.rom_mask.put(w);
        self.jcart.put(w);
        self.ticks_per_ms.put(w);
        self.md_plus.put(w);
        self.x_math.put(w);
        if let Some(config) = self.megasd {
            config.identity(w);
        }
        // Keep existing machine identities for profiles without a capacity.
        if let Some(bytes) = self.psram_bytes {
            w.put(b"PSRAM");
            bytes.get().put(w);
        }
    }

    #[must_use]
    pub const fn linear(ticks_per_ms: u32) -> Self {
        Self {
            provenance: Provenance::PlainLinear,
            mapper: Mapper::Linear,
            save: Save::None,
            rom_mask: u32::MAX,
            jcart: false,
            ticks_per_ms,
            md_plus: false,
            megasd: None,
            x_math: false,
            psram_bytes: None,
        }
    }

    /// Explicit board metadata, then verified revisions and optional
    /// exceptions, then the default loader rules.
    #[must_use]
    pub fn select(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
    ) -> Selection {
        match Self::select_explained(image, ticks_per_ms, explicit, revision) {
            Ok(board) => Selection::Board(board),
            Err(SelectionError::NeedsProfile(_)) => Selection::NeedsProfile,
            Err(SelectionError::ImageTooLarge { bytes, capacity }) => {
                Selection::ImageTooLarge { bytes, capacity }
            }
        }
    }

    /// Select the board and identify any declaration that needs a profile.
    ///
    /// # Errors
    /// Returns the reason a profile is needed, or the size and capacity
    /// when a supplied board cannot address the whole image.
    pub fn select_explained(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
    ) -> Result<Self, SelectionError> {
        #[cfg(feature = "board-exceptions")]
        let lookup = crate::profiles::lookup;
        #[cfg(not(feature = "board-exceptions"))]
        let lookup = |_: &Image, _: u32| ProfileMatch::None;
        Self::select_with_lookup(image, ticks_per_ms, explicit, revision, lookup)
    }

    pub(super) fn select_with_lookup(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
        lookup: impl FnOnce(&Image, u32) -> ProfileMatch,
    ) -> Result<Self, SelectionError> {
        let len = image.bytes().len();
        if let Some((mut board, provenance)) = explicit
            .map(|board| (board, Provenance::Explicit))
            .or_else(|| revision.map(|board| (board, Provenance::Revision)))
        {
            board.provenance = provenance;
            return board.finish_selection(len);
        }
        let profile = lookup(image, ticks_per_ms);
        #[cfg(feature = "board-exceptions")]
        if let ProfileMatch::Exception(board) = profile {
            return board.finish_selection(len);
        }
        match Self::select_from_header(image, ticks_per_ms) {
            Ok(mut board) => {
                if profile.unresolved() {
                    board.provenance = match board.provenance {
                        Provenance::HeaderDefault(rule) => Provenance::Unverified(Some(rule)),
                        Provenance::PlainLinear => Provenance::Unverified(None),
                        other => other,
                    };
                }
                Ok(board)
            }
            Err(reason) => Err(SelectionError::NeedsProfile(if profile.unresolved() {
                ProfileReason::KnownUnresolved
            } else {
                reason
            })),
        }
    }

    fn select_from_header(image: &Image, ticks_per_ms: u32) -> Result<Self, ProfileReason> {
        let len = image.bytes().len();
        let mut board = Self::linear(ticks_per_ms);
        let Some(header) = image.header() else {
            return Ok(board);
        };
        // A stale RA declaration cannot resolve this board's SPI wiring.
        if header.product().starts_with(b"T-5740") {
            return Err(ProfileReason::SerialEeprom);
        }

        let save_marker = &header.bytes()[0x1b0..0x1b2];
        let system = header.system();
        let system_end = system
            .iter()
            .rposition(|&byte| byte != b' ')
            .map_or(0, |i| i + 1);
        let system = &system[..system_end];
        let (mapper, rule) = if system == b"SEGA SSF2" {
            (Mapper::MegaSdSsf2, HeaderRule::MegaSdSsf2)
        } else if system == b"SEGA MEGASD" {
            (Mapper::MegaSdWritable, HeaderRule::MegaSdWritable)
        } else if len > SSF_LIMIT {
            if len > WIDE_SSF_LIMIT {
                return Err(ProfileReason::WideSsfCapacityExceeded);
            }
            (Mapper::SsfWide8, HeaderRule::WideSsfCompatibility)
        } else if system == b"SEGA SSF" {
            (Mapper::Ssf, HeaderRule::SsfMarker)
        } else if len > LINEAR_LIMIT {
            if len <= FLATMAP64_LIMIT && header.rom_range().1 == 0x7f_ffff && save_marker != b"RA" {
                (Mapper::Flatmap64, HeaderRule::Flatmap64)
            } else {
                (Mapper::Ssf, HeaderRule::LargeSsf)
            }
        } else if &header.bytes()[0x1c8..0x1ca] == b"SV" {
            (Mapper::Svp, HeaderRule::SvpMarker)
        } else {
            (sf_mapper(header), HeaderRule::SfProduct)
        };
        board.mapper = mapper;
        if board.check_image_size(len).is_err() {
            return Err(ProfileReason::ExtendedMapper);
        }
        let save_rule = if save_marker == b"FL" {
            return Ok(Board {
                provenance: save_disabled_provenance(mapper, rule),
                ..board
            });
        } else if save_marker == b"RA" && header.save_range().0 != 0xff_0000 {
            if let Some(p) = header.parallel_save() {
                board.save = Save::Parallel(p);
                Some(HeaderRule::ParallelRam)
            } else if let Some(e) = header.sega_eeprom(ticks_per_ms) {
                board.save = Save::Eeprom(e);
                Some(HeaderRule::SegaEeprom)
            } else {
                return Ok(Board {
                    provenance: save_disabled_provenance(mapper, rule),
                    ..board
                });
            }
        } else {
            None
        };
        board.provenance = if mapper == Mapper::SsfWide8 {
            Provenance::Unverified(Some(rule))
        } else if mapper != Mapper::Linear {
            Provenance::HeaderDefault(rule)
        } else if let Some(rule) = save_rule {
            Provenance::HeaderDefault(rule)
        } else {
            Provenance::PlainLinear
        };
        Ok(board)
    }

    fn finish_selection(self, len: usize) -> Result<Self, SelectionError> {
        if self.mapper == Mapper::SsfWide8 && len > WIDE_SSF_LIMIT {
            return Err(SelectionError::NeedsProfile(
                ProfileReason::WideSsfCapacityExceeded,
            ));
        }
        match self.check_image_size(len) {
            Err(CartError::ImageTooLarge { bytes, capacity }) => {
                Err(SelectionError::ImageTooLarge { bytes, capacity })
            }
            Err(_) => Err(SelectionError::NeedsProfile(
                ProfileReason::WideSsfCapacityExceeded,
            )),
            Ok(()) => Ok(self),
        }
    }

    pub(crate) fn check_image_size(self, bytes: usize) -> Result<(), CartError> {
        let capacity = match (self.mapper, self.save) {
            (Mapper::CdBackup(_), _) => 0,
            (Mapper::Linear, Save::Flash(f)) if f.upper_rom => FLATMAP64_LIMIT,
            (Mapper::Linear, Save::Flash(f)) if f.bank.is_some() => f.bytes as usize,
            (Mapper::Linear, Save::Flash(f)) => f.aperture as usize,
            (Mapper::Flatmap64 | Mapper::MegaSdSsf2, _) => FLATMAP64_LIMIT,
            (Mapper::Ssf, _) => SSF_LIMIT,
            (Mapper::SsfWide8, _) => WIDE_SSF_LIMIT,
            (Mapper::Xband, _) => 0x8_0000,
            // The upper cartridge or the Mega Net UART decodes from $200000.
            (Mapper::LockOnUnit { patch: false } | Mapper::MegaNet, _) => LINEAR_LIMIT / 2,
            (Mapper::LockOnUnit { patch: true }, _) => LINEAR_LIMIT / 2 + 0x4_0000,
            (Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro, _) => 0x100_0000,
            (
                Mapper::Linear
                | Mapper::Svp
                | Mapper::MegaSdWritable
                | Mapper::Sf001
                | Mapper::Sf002
                | Mapper::Sf004,
                _,
            ) => LINEAR_LIMIT,
            // Verified layouts can have holes, overlays and companion chips.
            _ => usize::MAX,
        };
        let capacity = self
            .psram_bytes
            .map_or(capacity, |psram| capacity.min(psram.get() as usize));
        let capacity = capacity.min((self.rom_mask as usize).saturating_add(1));
        if bytes > capacity {
            return Err(CartError::ImageTooLarge { bytes, capacity });
        }
        if self.mapper == Mapper::SsfWide8 && bytes == 0 {
            return Err(CartError::Board);
        }
        Ok(())
    }
}

fn save_disabled_provenance(mapper: Mapper, rule: HeaderRule) -> Provenance {
    if mapper == Mapper::SsfWide8 {
        Provenance::Unverified(Some(rule))
    } else {
        Provenance::SaveDisabled
    }
}

fn sf_mapper(header: Header<'_>) -> Mapper {
    if &header.bytes()[0x180..0x182] == b"SF" {
        let product = header.product().trim_ascii_end();
        if product.ends_with(b"001") {
            return Mapper::Sf001;
        }
        if product.ends_with(b"002") {
            return Mapper::Sf002;
        }
        if product.ends_with(b"004") {
            return Mapper::Sf004;
        }
    }
    Mapper::Linear
}

impl Header<'_> {
    fn sega_eeprom(self, ticks_per_ms: u32) -> Option<Eeprom> {
        let [b'R', b'A', 0xe8 | 0xa8, 0x40] = self.bytes()[0x1b0..0x1b4] else {
            return None;
        };
        (self.save_range() == (0x20_0001, 0x20_0001))
            .then(|| Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))
    }
}

impl Mapper {
    fn identity(self, w: &mut impl Put) {
        let tag: u8 = match self {
            Self::Linear => 0,
            Self::Ssf => 1,
            Self::EverDriveX => 2,
            Self::EverDriveV2 => 3,
            Self::EverDrivePro => 4,
            Self::EverDriveCdRam128 => 5,
            Self::EverDriveCdRam256 => 6,
            Self::MegaSdSsf2 => 7,
            Self::MegaSdWritable => 8,
            Self::LockOn { .. } => 9,
            Self::RealtecPins => 10,
            Self::RealtecSpan => 11,
            Self::MulticartBase => 12,
            Self::MulticartRotate => 13,
            Self::Radica64 => 14,
            Self::Radica128 => 15,
            Self::Multicart1800 { .. } => 16,
            Self::Golden250 => 17,
            Self::Wd1601 => 18,
            Self::Sf001 => 19,
            Self::Sf002 => 20,
            Self::Sf004 => 21,
            Self::PierSolar { .. } => 22,
            Self::PapriumReplacement { .. } => 23,
            Self::Svp => 24,
            Self::Flatmap64 => 25,
            Self::SsfWide8 => 26,
            Self::MegaNet => 27,
            Self::Xband => 28,
            Self::LockOnUnit { .. } => 29,
            Self::Codemasters2In1 { .. } => 30,
            Self::CdBackup(_) => 31,
        };
        tag.put(w);
        match self {
            Self::LockOn {
                top_present,
                top_mask,
            } => {
                top_present.put(w);
                top_mask.put(w);
            }
            Self::LockOnUnit { patch } => patch.put(w),
            Self::Multicart1800 { menu } => menu.put(w),
            Self::Codemasters2In1 { split } => split.put(w),
            Self::CdBackup(size) => size.id().put(w),
            Self::PierSolar { boot_offset } => boot_offset.put(w),
            Self::PapriumReplacement { cpu, sdram_bytes } => {
                cpu.put(w);
                sdram_bytes.put(w);
            }
            _ => {}
        }
    }
}

impl Save {
    fn identity(self, w: &mut impl Put) {
        match self {
            Self::None => 0_u8.put(w),
            Self::Parallel(p) => {
                1_u8.put(w);
                p.start.put(w);
                p.end.put(w);
                (p.lane as u8).put(w);
                p.bytes.put(w);
                match p.gate {
                    SaveGate::Always => 0_u8.put(w),
                    SaveGate::Standard { protect_wired } => {
                        1_u8.put(w);
                        protect_wired.put(w);
                    }
                    SaveGate::Mapper => 2_u8.put(w),
                }
                (p.kind as u8).put(w);
                p.retained.put(w);
                p.other_lane_rom.put(w);
            }
            Self::Eeprom(e) => {
                2_u8.put(w);
                (e.part as u8).put(w);
                (e.wiring as u8).put(w);
                e.straps.put(w);
                e.page_ticks.put(w);
            }
            Self::Flash(f) => {
                3_u8.put(w);
                f.bytes.put(w);
                f.aperture.put(w);
                f.upper_rom.put(w);
                f.unlock.put(w);
                f.query_address.put(w);
                for table in [f.autoselect, f.query] {
                    (table.len() as u64).put(w);
                    for &(address, data) in table {
                        address.put(w);
                        data.put(w);
                    }
                }
                (f.sectors.len() as u64).put(w);
                for r in f.sectors {
                    r.count.put(w);
                    r.bytes_per_sector.put(w);
                }
                f.save_start.put(w);
                f.save_end.put(w);
                f.bank.is_some().put(w);
                if let Some(b) = f.bank {
                    b.register.put(w);
                    b.select.put(w);
                    b.window_start.put(w);
                }
            }
        }
    }
}
