---
system: md
component: "Cartridge mappers / save"
question: "What are the hardware-true generic rules for SSF-class large-ROM banking and for detecting SRAM/EEPROM/flash when header metadata is missing, wrong..."
impact: medium
impact_note: "no artificial ROM size limit is a VISION requirement"
---
# U-0018 — Generic rules for large-ROM banking and save-device fallback detection

- System: `md`
- Component: Cartridge mappers / save
- Impact: **medium** — no artificial ROM size limit is a VISION requirement
- Status: **partially resolved** (2026-12-04) — loader default policy and structured known-exceptions table documented in [board profiles](../../crates/top-cart/src/board.rs) and [board-profiles.csv](../specs/md/board-profiles.csv); open generic policy and hardware questions remain below.
- Source keys: see *What the references say* and [board profiles](../../crates/top-cart/src/board.rs) §7 (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the hardware-true generic rules for SSF-class large-ROM banking and for detecting SRAM/EEPROM/flash when header metadata is missing, wrong, or ambiguous?

## Why it matters

Modern homebrew (*Demons of Asteborg*, *Pier Solar* class, SGDK/SSF-FS builds up to and beyond 32 MiB) uses the largest ROMs and varied save devices, and freshly produced images will never appear in a hash database. The loader must handle unknown images through documented, non-truncating default policy while reserving per-title entries strictly for real exceptions.

## What is now covered (`../../crates/top-cart/src/board.rs` & `board-profiles.csv`)

- **Loader default policy per header declaration (`../../crates/top-cart/src/board.rs` §2–§3, §6):**
  - `RA E8 40` and `RA A8 40` at exactly `$200001–$200001` select durable `Part::X24c01` with `Wiring::Sega`. Other serial EEPROM declarations and malformed `RA` leave saves disabled when the mapper is known.
  - `FL` leaves saves disabled when the mapper is known. A verified flash profile still requires the descriptors tracked in [U-0265](U-0265-md-fl-cfi-part-profiles.md).
  - `T-5740` (*Pier Solar*) → `NeedsProfile` pending per-revision `boot_offset` and physical SPI wiring ([U-0168](U-0168-md-pier-solar-spi-protection.md), [U-0263](U-0263-md-t5740-spi-wiring.md); `Mapper::PierSolar` already models the 512 Kbit-class SPI EEPROM).
  - `SEGA MEGASD` ≤ 4 MiB → `Mapper::MegaSdWritable` and `SEGA SSF2` ≤ 8 MiB → `Mapper::MegaSdSsf2` (`official`, Terraonion `MegaSD_DEV_Manual.pdf` Rev. 2); exceeding those limits → `NeedsProfile` (never truncate).
  - `SEGA SSF` (≤ 32 MiB, with or without `RA`) → `Mapper::Ssf` (Sega TB #20 6-bit, up to 32 MiB); EverDrive extended mappers stay explicit-only.
  - Any other system string (including `SEGA MEGA DRIVE`, `SEGA GENESIS`, `SEGA DOA`, and `SEGA MEGAWIFI`) with `4 MiB < len ≤ 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and `$1B0–$1B1` not `"RA"` → `Mapper::Flatmap64`; otherwise `len ≤ 32 MiB` → `Mapper::Ssf`.
  - Any image `> 32 MiB` → **`NeedsProfile`** (never truncate; no wider standard is documented).
- **Runtime evidence audit (`../../crates/top-cart/src/board.rs` §4):** documented Plutiedev's legacy Kega Fusion `$A130F3..FF` write-watch note and Krikzz `SSF-FS` README's guest-side startup detection; confirmed no inspected hardware/flashcart document describes runtime I²C EEPROM wiring disambiguation from bus activity (any future heuristic would require a registered hack under `docs/process/HACKS.md`).
- **Secondary known-exceptions table (`board-profiles.csv`):** structured, one-image-per-row table (no `|` alternatives, disagreements split into `disagreement_group` rows, non-exceptions *Turma da Mônica* and *Rockman: Mega World* omitted because §2.1 covers them).

## Remaining open questions (generic policy scope)

1. **Undocumented Terraonion MegaSD firmware loader rules (`unknown`):** Terraonion's firmware binaries and full release notes are serial-gated. While `MegaSD_DEV_Manual.pdf` Rev. 2 specifies `SEGA MEGASD` (4 MiB) and `SEGA SSF2` (8 MiB), community notes confirm Firmware `1.05 R02` runs *Demons of Asteborg* (~15 MiB). MegaSD's actual > 8 MiB bank-register width/ceiling, default handling of unannotated > 4 MiB ROMs, and `RA` SRAM/EEPROM auto-detection rules remain unpublished.
2. **> 32 MiB banking standardization beyond Sega TB #20 (`unknown`):** Sega TB #20 specifies a 6-bit bank register (32 MiB maximum), and Krikzz's `SSF-FS` README (`K11`) states only that emulator mode switches banks "as in the regular SSF mapper" and that ROM size is "limited by the emulator" without defining a register width. Whether any documented > 32 MiB standard exists (for example, 8-bit odd-byte bank indices up to 128 MiB vs 16-bit word bank indices up to 32 GiB) — or whether > 32 MiB requires a registered project decision — remains open. Until a source or decision settles this, images > 32 MiB return `Selection::NeedsProfile`.
3. **`SEGA SSF` header ambiguity when no `RA` header is present (`unknown`):** Both SGDK/Plutiedev (standard Sega TB #20) and Krikzz Extended-SSF v2 use `"SEGA SSF        "` at `$100`. Defaulting to `Mapper::Ssf` serves SGDK, *Overdrive 2*, and `SSF-FS`, while legacy Extended-SSF-only ROMs relying on bank-31 backup RAM, writable ROM, or slot-0 remapping require explicit selection.
4. **Runtime I²C EEPROM bus-activity inference (`unknown`):** Physical cartridge boards are fixed hardware and every documented flash cart selects save profiles before boot; no hardware rule exists for runtime I²C wiring detection. If an emulator heuristic is ever desired for unrecognized images, it must be designed separately and registered under `docs/process/HACKS.md`.
5. **Parallel EEPROM write-cycle timing & unverified standalone boards (`unknown`):**
   - Accolade `ACSGEE1191` Samsung `KM28C16` parallel EEPROM write-cycle timing (*Summer Challenge*, *Winter Challenge*, *Jack Nicklaus' Power Challenge Golf*) is unmeasured (any modeled timing default needs a `HACKS.md` registration).
   - Direct physical PCB teardown is still missing for *Blockbuster World Video Game Championship II (USA)* (`T-81406-00`, listed in Eke-Eke v1, removed in v2, unconfirmed in Black Falcon Games) and Tectoy *Turma da Mônica na Terra dos Monstros (Brazil)* (currently `single-source` EEPROM via Krikzz `MEGAOS-V4.20`; board equivalence with `171-6111A` is inferred).
6. **Related component unknowns (tracked in their own files, not duplicated here):**
   - [U-0161](U-0161-md-sram-fram-aperture-lanes.md) — SRAM/FRAM capacity (*Sonic 3* `FM1208S` 512×8 vs 2 KiB×8), aperture, D1 protect, and unverified bad/missing-`RA` retail SRAM PCBs.
   - [U-0162](U-0162-md-eeprom-part-and-reset.md) — per-title EEPROM chip/wiring disputes (*College Slam*, *NBA Jam TE*, *Brian Lara Cricket*, *Micro Machines 2*, *Frank Thomas*, *Brian Lara '96*, EA decode).
   - [U-0163](U-0163-md-everdrive-model-firmware-map.md) — Mega EverDrive model/firmware map & `$A130F1` alias.
   - [U-0167](U-0167-md-flash-cart-command-matrix.md) — flash-cart command matrix.
   - [U-0168](U-0168-md-pier-solar-spi-protection.md) & [U-0263](U-0263-md-t5740-spi-wiring.md) — `T-5740` *Pier Solar* `boot_offset`, SPI wiring, and protection.
   - [U-0265](U-0265-md-fl-cfi-part-profiles.md) — `FL` CFI part IDs, query tables, and aperture profiles.
   - [U-0266](U-0266-md-megawifi-cart-window.md) — `SEGA MEGAWIFI` cartridge window and NOR profile.

## What the references say

- **../../crates/top-cart/src/board.rs & board-profiles.csv** — loader default policy, Terraonion `MegaSD_DEV_Manual.pdf` Rev. 2 (`official`), Krikzz Extended-SSF / `SSF-FS` READMEs & `MEGAOS` changelogs (`official`/`single-source`), SGDK `flash-save` README & `Flatmap64` README (`official`), RetroShock physical PCBs (`hw-measured`), Black Falcon Games `KM28C16` teardowns (`hw-measured`), Eke-Eke `gen_eeprom.pdf` v1/v2 (`consensus`/`single-source`).
- **docs/research/known-bugs.md, Accuracy priorities and inventory** — cartridge save devices (15 records) and mappers/detection (11 records) are the #2/#8 bug classes; extensive per-title loader corrections in PicoDrive, Genesis Plus GX, jgenesis, ares and BlastEm (`single-source` each).
- **docs/research/test-rom-census.md, §6 gap 10** — no torture ROMs for large-ROM mappers (SSF2-class banking as used by Pier Solar/modern homebrew) or save types; partially covered only by owning the titles (`unknown`).
- **docs/research/docs-census.md, §6.10** — SSFII Genesis Technical Information documents the Sega 315-5779 bank switch (`official`).

## How it could be settled

Self-measuring banking/save ROM (E1.7): a flash-cart-resident probe run on MegaSD (firmware `1.05+`/`1.06+`), Mega EverDrive PRO/X7, and standard SSF/Flatmap64 boards that walks bank boundaries (8/16/32/> 32 MiB) and save windows (`RA`, `FL`, EEPROM), verifying read-back identity per window. Direct PCB inspections settle the remaining `unknown` retail boards.

## Current implementation choice

The loader gives explicit and verified revision boards precedence, then
uses applicable exception rows and finally the header rules. Unresolved
catalog rows only add diagnostic context and use the same mapping and save
rules as images absent from the catalog. When only save hardware is unknown,
including the parallel-EEPROM exceptions, the selected mapper boots with
`Save::None` and `Provenance::SaveDisabled`. Inferred mappings that cannot fit
the image still return `NeedsProfile`. See [board profiles](../../crates/top-cart/src/board.rs)
§6 for the selection rules.

## 2026-12-09 research follow-up

[cartridge mappers](../../crates/top-cart/src/mapper.rs) documents PicoDrive's
unmasked bank indices and SSF-FS word-write fallback with pinned citations.
This partially answers the emulator-convention question, not physical mapper
width or automatic selection. See [U-0534](U-0534-md-owner-large-image-mapper.md)
for the missing owner-image identity and
[U-0535](U-0535-md-wide-ssf-capacity-and-bounds.md) for capacity/bounds gaps.
The current loader policy is unchanged.
