<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega Drive Cartridge Loader Defaults, Large-ROM Banking Policy, and Known-Exception Profiles

- System / component: `md` / `top-cart`
- Status: draft (companion to [cartridge.md](cartridge.md) and [U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md))

## 1. Scope, loader-policy boundary, and CSV schema

A passive Mega Drive cartridge never parses its own ROM header (`$100–$1FF`);
address decode, save wiring, and bank registers are fixed PCB properties
([cartridge.md](cartridge.md), `S1`). A hash-keyed database alone cannot serve
new homebrew, translations, ROM hacks, or freshly generated images. This
document therefore separates two distinct layers:

1. **Loader default policy (§2–§3, primary deliverable):** explicit, documented
   default board profiles selected from header declarations and image size
   **only when neither explicit board metadata, a verified revision profile, nor
   an exception-table match is supplied**. Each rule below is **loader policy**,
   not a hardware claim about any individual retail cartridge. Where no default
   is supported by the evidence, the policy returns `Selection::NeedsProfile` for
   unknown mapping or disables an unknown save device
   rather than guessing or silently truncating.
2. **Known-exceptions profile table (§5 and [board-profiles.csv](board-profiles.csv),
   secondary deliverable):** machine-readable per-image board profiles strictly
   limited to shipped titles whose physical PCB differs from the loader default
   for its header declaration, whose header declaration is missing or wrong, or
   whose hardware remains unresolved.

### 1.1 CSV schema (`docs/specs/md/board-profiles.csv`)

[board-profiles.csv](board-profiles.csv) is RFC 4180 UTF-8 CSV with a single
header row and **one normalized ROM image per row**. Every column is strongly
typed so `top-cart` can deserialize rows directly into a `BoardProfileRow`
without parsing prose:

| Column | Type / domain | Rules & semantics |
|---|---|---|
| `sha1` | `^[0-9A-F]{40}$` | SHA-1 of the single normalized ROM image. Never `+`-joined; multi-chip boards are split into one row per ROM chip. |
| `crc32` | `^[0-9A-F]{8}$` | CRC32 of the same single normalized ROM image. Never `+`-joined. |
| `title` | string | Human-readable title (with chip suffix for split multi-chip boards). |
| `region` | string | Release region string (e.g. `USA`, `Europe`, `USA, Europe`, `World`, `Japan`). |
| `revision` | string | Revision / printing identifier (e.g. `Rev 0`, `Rev 1`, `Reprint A`). |
| `serial` | string | Cartridge product serial (e.g. `T-081326-00`, `MK-1079-00`). |
| `rom_size_bytes` | unsigned int | Byte length of this individual normalized ROM image. |
| `role` | `exception` \| `reference` \| `unresolved` | `exception`: concrete board assignment with a known mapper (**at most one** `exception` row per `sha1`). `unresolved`: known exception whose hardware is disputed or incomplete; leaves selection to the normal header rules (**zero** `exception` rows may share a `sha1` with an `unresolved` row). `reference`: informational row (competing source claim in a `disagreement_group`, or an individual chip of a multi-chip board); never auto-selected alone. |
| `disagreement_group` | empty or `DG-<id>` | Empty when sources agree. When sources disagree on a structured field, **no `A \| B` values are written**; instead, one row per source claim is emitted sharing the same `disagreement_group` id (≥ 2 rows per group). |
| `mapper` | `Linear` \| `Svp` \| `LockOn` \| `PierSolar` \| `Codemasters2In1` \| `Flatmap64` \| `Ssf` \| `MegaSdSsf2` \| `MegaSdWritable` \| `MegaNet` \| `Xband` | Target `top_cart::Mapper` variant. `MegaNet` is the Tec Toy modem cartridge (`crates/top-cart/src/meganet.rs`). See `crates/top-cart/src/xband.rs` for the hash-only headerless exception and switched SRAM aperture. |
| `save_kind` | `none` \| `sram` \| `fram` \| `parallel_eeprom` \| `i2c_eeprom` \| `spi_eeprom` \| `flash` \| `from_top_cart` \| `unknown` | Save device class. `unknown` is permitted **only** when `role == unresolved`. `spi_eeprom` denotes the 512 Kbit-class SPI EEPROM built into `Mapper::PierSolar` (`P6`, `X1`). `from_top_cart` denotes `Mapper::LockOn` inheriting the upper cart's save profile. |
| `save_chip` | structured part id or empty | Concrete chip identifier (`X24c01`, `X24c02`, `At24c02`, `At24c04`, `At24c08`, `At24c16`, `C24c65`, `24C64`, `KM28C16-15`, `KM28C16-20`, `2Kx8_parallel_eeprom`, `FM1208S`, `8Kx8_sram`, `25xxx_512kbit`). Empty when `save_kind` is `none`, `from_top_cart`, or `unknown`. |
| `wiring` | `Sega` \| `Ea` \| `Acclaim16` \| `Acclaim32` \| `Codemasters` \| empty | Required iff `save_kind == i2c_eeprom`; empty otherwise. |
| `sda_in_bit` | int `0..7` or empty | Host-to-device SDA data bit index (required iff `save_kind == i2c_eeprom`). |
| `sda_out_bit` | int `0..7` or empty | Device-to-host SDA data bit index (required iff `save_kind == i2c_eeprom`; distinct from `sda_in_bit` on `Acclaim16` and `Codemasters`). |
| `scl_bit` | int `0..7` or empty | Host-to-device SCL clock bit index (required iff `save_kind == i2c_eeprom`). |
| `lane` | `Odd` \| `Even` \| `Both` \| empty | Wired data bus lane; required iff `save_kind` ∈ {`sram`, `fram`, `parallel_eeprom`}; empty otherwise. |
| `save_start` | `0x[0-9A-F]{6}` or empty | Inclusive start byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise). |
| `save_end` | `0x[0-9A-F]{6}` or empty | Inclusive end byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise). |
| `save_size_bytes` | unsigned int or empty | Physical save capacity in bytes (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `spi_eeprom`, `flash`; empty otherwise). |
| `retained` | `true` \| `false` \| empty | Non-volatile retention flag (required whenever a save device is specified; empty for `none`, `from_top_cart`, `unknown`). |
| `jcart` | `true` \| `false` | Whether Codemasters J-Cart extra controller ports are fitted. Always populated. |
| `confidence` | `hw-measured` \| `official` \| `consensus` \| `single-source` \| `unknown` | Evidence confidence per [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). |
| `source_keys` | `;`-delimited keys | Reference keys from §7 (reusing [cartridge.md](cartridge.md) keys verbatim where the source is the same). |
| `inferred` | `true` \| `false` | `true` when the board/chip assignment on this row is inferred from a sibling revision or regional release rather than directly named or physically measured for this exact dump; `false` otherwise. |
| `notes` | string | Free-text provenance, PCB model, companion-chip SHA-1, and open-unknown links (`U-0161`, `U-0162`, `U-0168`, `U-0263`, `U-0018`). Contains no `\|` alternatives and no copied third-party code identifiers. |

For `i2c_eeprom` rows, `wiring` is authoritative: the existing `top_cart::Wiring`
variant fixes the whole decode (which bytes carry each line, mirrors, and bit
positions). `sda_in_bit`, `sda_out_bit` and `scl_bit` are a documentary
cross-check and must equal the bit assignment [cartridge.md](cartridge.md)
gives for that wiring (a mismatch is a CSV error for a loader test to catch);
they cannot say which byte carries each line on `Acclaim32` or `Codemasters`,
so a decode is never built from them. `save_start`/`save_end` on these rows
record the declared port, not the decoded aperture. On `role=exception` rows,
`save_chip` for `i2c_eeprom` is always a `top_cart::Part` variant name
(`X24c01` … `C24c65`); other `save_chip` values (`24C64`, `FM1208S`,
`KM28C16-15`, `8Kx8_sram`, …) are documentary and map to no type.

For parallel saves (`sram`, `fram`, `parallel_eeprom`), `ParallelSave::gate`
follows [cartridge.md](cartridge.md) D9 (`SaveGate::Standard { protect_wired: true }`)
unless a verified PCB profile under [U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md)
establishes `SaveGate::Always`. For `i2c_eeprom` rows, `Eeprom::straps` defaults
to `0` pending physical strap confirmation ([U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).

### 1.2 Current `Selection::NeedsProfile` triggers in `top-cart`

In `crates/top-cart/src/board.rs` (`Board::select`) and
`crates/top-cart/src/image.rs` (`Header::parallel_save`), an image without an
explicit or revision-matched board currently returns `Selection::NeedsProfile`
on five trigger classes:

| # | Trigger in `Board::select` / `parallel_save` | Covered in |
|---|---|---|
| 1 | `$1B0–$1B1 == "RA"` with `$1B4 != $FF0000` where `$1B2` bits 4–3 == `01` (`$E8`/`$A8`) and/or `$1B3 == $40` (serial EEPROM declaration) | §2.1 |
| 2 | `$1B0–$1B1 == "FL"` (SGDK / `doragasu` CFI NOR flash-save declaration) | §2.2 |
| 3 | `$1B0–$1B1 == "RA"` with malformed/odd `$1B2`, `$1B3`, or degenerate/out-of-range `$1B4–$1BB` (`$1B2 & $A7 != $A0`, `$1B3 != $20`, aligned `end < start`, `end == 0` on odd lane, or `end >= $800000`) | §2.3 |
| 4 | `$183–$18A` starts with `"T-5740"` (WaterMelon *Pier Solar* product family) | §2.4 |
| 5 | `$100–$10F` trimmed is `SEGA SSF` (any size), `SEGA SSF2` (> 8 MiB), or `SEGA MEGASD` (> 4 MiB); or `Mapper::Linear` with image length > 4 MiB (`0x40_0000`) | §2.5 and §3 |

---

## 2. Default board profile per header declaration (loader policy)

### 2.1 Serial EEPROM declarations (`RA` with `$1B3 == $40` or `$1B2` serial bits)

#### What the header encodes and what it omits

The official Sega header layout (`S1`, `B3`) encodes serial EEPROM at
`$1B0–$1BB` using `$1B0–$1B1 = "RA"`, `$1B2 = $E8` (retained) or `$A8`
(volatile, bits 4–3 = `01`), `$1B3 = $40` (EEPROM space), and two 32-bit
addresses at `$1B4–$1B7` (start) and `$1B8–$1BB` (end). As noted in
[cartridge.md](cartridge.md), this declaration carries **no part number, no
memory capacity, no addressing mode (Mode 1 vs Mode 2 vs Mode 3), and no
SCL/SDA bit positions**.

#### Survey of shipped retail wirings and header declarations

Cross-referencing Eke-Eke's v1 and v2 serial EEPROM documents (`E1`, `E2`),
RetroShock physical PCB inspections (`R2`), and [cartridge.md](cartridge.md)
(`C1`, `I1`, `I2`):

| PCB family | Shipped PCBs (`R2`, `C1`) | `top-cart` wiring | Shipped parts | Header at `$1B0–$1BB` (`E1`, corpus) |
|---|---|---|---|---|
| Sega / Capcom | `171-5878`, `171-6111A`, `171-6304A`, `171-6584A` | `Wiring::Sega` (odd `$200001`: D1 SCL, D0 SDA) | `Part::X24c01` (128 B, Mode 1, 4 B page) | **`RA E8 40 $200001–$200001`** on *Wonder Boy in Monster World*, *Wonder Boy V*, *Turma da Mônica*, *Evander Holyfield*, *Greatest Heavyweights*, *Mega Man: The Wily Wars*, *Rockman Mega World*, *Ninja Burai Densetsu* (*Dodge Danpei* header unverified); *Sports Talk Baseball* declares `$030D41–$030D41` (`header KO`) |
| Acclaim Type #1 (16M) | `670120 REV 2` | `Wiring::Acclaim16` (bit assignment per `C1`; `E1`/`E2` list SDA-in D0, SDA-out D1, SCL D1 at `$200001`) | `Part::X24c02` (256 B, Mode 2, 4 B page) | **`RA E8 40 $200001–$200001`** (*NBA Jam* UE/J) — **collides with Sega** |
| Acclaim Type #2 (32M) | `670125 REV 2`, `670127 REV 1` (`LZ95A53`) | `Wiring::Acclaim32` (`$200000` D0 SCL, `$200001` D0 SDA) | `24C02` (256 B), `24C04` (512 B), `24C16` (2 KiB), `24C64`/`24C65` (8 KiB) | **`RA E8 40 $200000–$200001`** on *NFL Quarterback Club*, *NFL QBC '96*, *Frank Thomas Big Hurt Baseball*; **`$200001–$200001`** on *College Slam* (**collides with Sega**); **`header KO`** on *NBA Jam TE* |
| Electronic Arts | `PWA P10003 REV F`, `PWA P10004 REV A` | `Wiring::Ea` (D6 SCL, D7 SDA — see decode disagreement in `C1` D4 / §5.3) | `Part::X24c01` (128 B, Mode 1) | **`header KO`** in `E1` for *NHLPA '93* and *Rings of Power*; *Bill Walsh*, *Madden '93* and *Madden '93 CE* are not in `E1` and their header bytes are unverified (all five are CSV exception rows, so the default never sees them) |
| Codemasters | `SRJCV2` / Cricket PCBs | `Wiring::Codemasters` (`$300000` D1 SCL / D0 SDA-in, `$380001` D7 SDA-out) | `X24C01`/`24C08`/`24C16`/`24C64`/`24C65` | **`header KO`** in `E1` for *Micro Machines 2*, *MM Military*, *MM '96*, *Brian Lara '96* and *Shane Warne Cricket*; *Brian Lara Cricket* (1995) is not in `E1` and its header bytes are unverified (all six are CSV rows) |

#### Supported default policy for `RA` serial EEPROM declarations

- **Exact port `$200001–$200001` (`$1B2 ∈ {$E8, $A8}`, `$1B3 == $40`,
  `start == 0x200001 && end == 0x200001`):**
  - **Loader policy:** select
    `Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))`
    The EEPROM is always treated as non-volatile: bit 6 of `$1B2` (`$E8` vs
    `$A8`) is accepted but ignored, because `top_cart::Eeprom` has no volatility
    field and an EEPROM is non-volatile by construction (decided by the
    orchestrator under the owner's delegation, re-check R1 on prior discussion).
  - **Underlying hardware evidence:** `S1` (`official` Sega header convention),
    `B3` (`consensus` developer reference), `E1`/`E2` (`consensus` title
    tables), and `R2` (`hw-measured` Sega `171-6111A` PCB). Matching **exactly**
    `start == end == $200001` covers the Sega/Capcom family, *Turma da Mônica*,
    *Rockman: Mega World*, and homebrew emitting the canonical Sega header while
    deliberately **not** matching *Sports Talk Baseball*'s malformed
    `$030D41–$030D41` header (decimal `200001` encoded as hex), which is handled
    explicitly via [board-profiles.csv](board-profiles.csv).
  - **Header provenance:** `E1` (v1, July 2007) records `header OK
    ($200001-$200001)` for *Wonder Boy in Monster World* / *Wonder Boy V*,
    *Evander Holyfield*, *Greatest Heavyweights*, and *Mega Man: The Wily Wars*
    / *Rockman Mega World*, and `header KO` for *Sports Talk Baseball*. `E2`
    (v2, 2010-09-30) adds *Dodge Danpei*, *Ninja Burai Densetsu*, *Bill Walsh*,
    *John Madden Football '93* / *Championship Edition*, and *Brian Lara
    Cricket*, and removes *Blockbuster World Video Game Championship II*,
    without carrying v1's header-OK column. The `RA E8 40 $200001–$200001`
    headers of *Turma da Mônica* (SHA-1 `80FC2A6A…`), *Ninja Burai Densetsu*
    (SHA-1 `9CC3419C…`), *Rockman - Mega World* (SHA-1 `A435AC53…`), and
    *College Slam* (SHA-1 `0DBBE740…`), and *Sports Talk Baseball*'s
    `$030D41–$030D41` declaration, were verified by reading corpus image headers
    by SHA-1 during cross-family review (2026-12-04); *Dodge Danpei*'s header
    bytes remain unverified.
  - **Known collisions (§5 and `board-profiles.csv`):** *NBA Jam* (Acclaim Type #1, `Wiring::Acclaim16`,
    `Part::X24c02`, `role=exception`) and *College Slam* (Acclaim Type #2,
    disputed 256 B vs 8 KiB Mode 3, `role=unresolved` → follows the header default).
- **Two-byte even-to-odd span (`$200000–$200001`):**
  - **Wiring evidence:** every shipped title declaring `$200000–$200001` uses
    `Wiring::Acclaim32` (`LZ95A53`, even byte SCL / odd byte SDA).
  - **Chip-size ambiguity (no default supported):** shipped `$200000–$200001`
    titles span **incompatible I²C addressing modes** — Mode 2 8-bit word
    address (*NFL Quarterback Club* 24C02, *NFL QBC '96* 24C16) and Mode 3
    16-bit word address (*Frank Thomas Big Hurt Baseball* 24C64/24C65). Picking
    one `Part` breaks the other mode outright. **Loader policy:** disable saves unless a
    profile resolves the device. Resolve the three shipped titles via
    [board-profiles.csv](board-profiles.csv).
- **Any other serial EEPROM address or range (including `$030D41–$030D41`,
  `$300000–$380001`, or non-standard `$1B2`):**
  - **Loader policy:** disable saves when the mapper is known.

---

### 2.2 `FL` declarations (`$1B0–$1B1 == "FL"`, SGDK / `doragasu` CFI NOR flash-save)

#### Documented specification (`H1`, `H2`)

Jesús Alonso (`doragasu`) authored the SGDK flash-save manager (`H1`,
`Stephane-D/SGDK` `src/ext/flash-save/README.md`). Its documented header format
at `$1B0–$1BB` is:

| Offset | Value | Meaning |
|---|---|---|
| `$1B0–$1B1` | `"FL"` | AMD-compatible CFI NOR flash-save declaration (replaces `"RA"`) |
| `$1B2–$1B3` | `$0020` | Fixed marker word (`0x0020`) |
| `$1B4–$1B7` | `save_start` | Inclusive even byte address of the first save sector |
| `$1B8–$1BB` | `save_end` | Inclusive odd byte address of the second adjacent save sector |

Documented canonical ranges (`H1`, `official` for the devkit convention):
- `$3E0000–$3FFFFF` (128 KiB: last two 64 KiB sectors of a 4 MiB cart — default
  recommendation),
- `$3D0000–$3EFFFF` (128 KiB: compatible with MegaWiFi, reserving `$3F0000–$3FFFFF`),
- `$1E0000–$1FFFFF` (128 KiB on a 2 MiB cart),
- `$7D0000–$7EFFFF` (128 KiB on an 8 MiB `Flatmap64` / MegaWiFi 64M cart),
- `$002000–$005FFF` (16 KiB: bottom-boot sectors 1–2 of `M29W640FB`, leaving
  sector 0 `$0000–$1FFF` for vectors/boot code).

`H1` states that the save manager requires a flash cart with `#WE` wired and an
AMD-compatible chip implementing CFI, and names two example NOR parts:
- **Micron `M29W640FB`** (8 MiB / 64 Mbit bottom-boot: `8 × 8 KiB` sectors at
  `$000000–$00FFFF`, followed by `127 × 64 KiB` sectors up to `$7FFFFF`, used on
  Krikzz FlashKit carts),
- **Spansion/Cypress `S29GL032A90TFIR3`** (4 MiB / 32 Mbit top-boot: `63 × 64 KiB`
  sectors followed by `8 × 8 KiB` sectors at `$3F0000–$3FFFFF`).

#### Loader policy for `FL` declarations — NO default

The loader uses the inferred mapper with `Save::None` and
`Provenance::SaveDisabled`. A supplied board can select a verified flash
descriptor.

Rationale: `top_cart::Flash` requires a concrete NOR descriptor carrying
manufacturer/device autoselect IDs, CFI query table words, unlock addresses,
and exact sector/aperture geometry (4 MiB linear vs 8 MiB `Flatmap64`). The
`FL` header carries only `[save_start, save_end]`, and `H1` documents example
sector layouts without supplying autoselect IDs or CFI query tables. An `FL`
default cannot be built cleanly until
[U-0265](../../unknowns/U-0265-md-fl-cfi-part-profiles.md) supplies verified
chip IDs, CFI query tables, and aperture rules from manufacturer datasheets and
bus captures.

---

### 2.3 Odd or malformed `RA` ranges

In `crates/top-cart/src/image.rs` (`Header::parallel_save`), after excluding
serial EEPROM (§2.1) and console-WRAM mistakes (`$1B4 == $FF0000`, which maps
to `Save::None` per `cartridge.md`), the remaining malformed `RA` cases disable saves:

| Condition in `parallel_save()` | Meaning | Loader policy | Hardware evidence & confidence |
|---|---|---|---|
| `$1B2 & $A7 != $A0` (e.g., `$F0`, `$B0`, `$00`, ASCII spaces after `"RA"`) | Reserved fixed bits 7, 5, 2–0 violate Sega header spec | **Save disabled** (never guess parallel SRAM; speculative SRAM breaks write-probing copy protection such as *Puggsy*) | `S1` (`official`), `B2` (`single-source`) |
| `$1B3 != $20` and `$1B3 != $40` (e.g., `$00` or byte-swapped `$F8`) | Unrecognized external memory space byte | **Save disabled** | `S1` (`official`) |
| `Lane::Odd` with `end == 0`, or lane-aligned `end < start` (e.g., `Lane::Odd` with `start == end == $200000`; `Lane::Even` with `start == end == $200001`) | Zero-length or mismatched-lane single-byte range | **Save disabled** (structurally inconsistent; could be a botched EEPROM or parallel header) | `S1` (`official` layout); policy choice |
| `start < $800000` and clamped `end = start + $FFFF >= $800000` | Clamped 64 KiB window crosses out of the 8 MiB cartridge/expansion space | **Save disabled** | `C1` (`G1` `single-source` clamp rule); policy choice |

Shipped retail games with missing or corrupt `RA` headers belong in
[board-profiles.csv](board-profiles.csv) (§5), not in speculative header
heuristics.

---

### 2.4 `T-5740` product code family (*Pier Solar*)

- **Scope:** In the No-Intro 2026-11-14 Mega Drive database (`N1`), the product
  prefix `T-5740` belongs exclusively to WaterMelon's *Pier Solar and the Great
  Architects* (five 8 MiB releases: `T-574013-00`, `T-574016-01`, `T-574023-00`,
  `T-574023-01`, `T-574023-02`). No 1988–1998 licensed title uses `T-5740`.
- **Save device alignment with [cartridge.md](cartridge.md):** As documented in
  `cartridge.md` (`P5`, `P6`, `X1`), the compatibility model uses a 25-series
  **512 Kbit-class (64 KiB)** SPI EEPROM accessed through `/TIME` (`$A13009` /
  `$A1300B`), and `top-cart` already models that 64 KiB SPI EEPROM inside
  `Mapper::PierSolar` (`crates/top-cart/src/pier_spi.rs`). No separate `Save`
  enum variant is missing.
- **Loader policy:** Keep `Selection::NeedsProfile` for `T-5740` (`unknown`):
  `Mapper::PierSolar { boot_offset }` requires each revision's verified
  `boot_offset`, and the physical SPI part/wiring and retail protection
  handshake remain open in
  [U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md) and
  [U-0263](../../unknowns/U-0263-md-t5740-spi-wiring.md).

---

### 2.5 Summary decision table for `SEGA SSF` / `SEGA SSF2` / `SEGA MEGASD` and > 4 MiB images

Full banking analysis, MegaSD vs Mega EverDrive comparison, and capacity-overflow
rules follow in **§3**. Each row below separates the **loader policy choice**
from the **underlying hardware evidence and confidence**:

| Header `$100–$10F` (trimmed) | Image size (`len`) | Additional header condition | Loader policy (default) | Underlying hardware evidence & confidence |
|---|---|---|---|---|
| `SEGA MEGASD` | `len <= 4 MiB` | any | `Mapper::MegaSdWritable` | `K10` (`official` Terraonion Mode 1 spec, 4 MiB ceiling) |
| `SEGA MEGASD` | `len > 4 MiB` | any | **`NeedsProfile`** (never truncate) | `K10` (`official`: Mode 1 ceiling is 4 MiB) |
| `SEGA SSF2` | `len <= 8 MiB` | any | `Mapper::MegaSdSsf2` | `K10` (`official` Terraonion Enhanced SSF2 spec, 4-bit / 8 MiB ceiling) |
| `SEGA SSF2` | `len > 8 MiB` | any | **`NeedsProfile`** (never truncate) | `K10` (`official`: documented ceiling is 8 MiB); FW `1.05 R02+` > 8 MiB path is `unknown` (`M4`, `M5`) |
| `SEGA SSF` | `len <= 32 MiB` | with or without `RA` | **`Mapper::Ssf`** (EverDrive extended mappers stay explicit-only) | Mapper evidence: `S2` (`official` Sega 6-bit / 32 MiB); header-clash policy rationale: `H2`/`H4` (SGDK always emits `RA`, *Overdrive 2* needs standard SSF) and `K11` (`SSF-FS` falls back to standard SSF by probing) |
| `SEGA SSF` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified |
| Any other `sys` (incl. `SEGA MEGA DRIVE`, `SEGA GENESIS`, `SEGA DOA`, `SEGA MEGAWIFI`) | `4 MiB < len <= 8 MiB` | `$1A4–$1A7 == $007FFFFF` **and** `$1B0–$1B1` not `"RA"` (blank as in `H2`, or `FL`) | **`Mapper::Flatmap64`** (new type) | Board & header evidence: `H2` (`official` Flatmap64 README: `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, no SRAM); corpus SSF images (`SSF2`, *Asteborg*, *Astebros*, *Overdrive 2*) all keep `$1A4 == $003FFFFF` |
| Any other `sys` (incl. `SEGA DOA`, `SEGA MEGAWIFI` when not matching Flatmap64 above) | `4 MiB < len <= 32 MiB` | does not match Flatmap64 rule above | **`Mapper::Ssf`** | Mapper evidence: `S2` (`official` Sega 6-bit / 32 MiB), `H4` (`consensus`); loader policy for unannotated > 4 MiB images |
| Any other `sys` | `len > 32 MiB` | any | **`SsfWide8`** through 128 MiB, including partial banks; otherwise `NeedsProfile` | Owner compatibility policy (§6.2), `single-source`; not hardware verified |
| Any other `sys` (incl. `SEGA MEGAWIFI`) | `len <= 4 MiB` | any | Existing logic (`Mapper::Linear`, or `SF-001/002/004`) | `S1` (`official`), `C1`; MegaWiFi `$A130C0–$A130CF` window & NOR remain `U-0266` |

**Consistent `SEGA MEGAWIFI` rule:** `SEGA MEGAWIFI` has no dedicated mapper
special case here. SGDK `SEGA MEGAWIFI` builds emit ROM end `$000FFFFF` (`H2`),
so `SEGA MEGAWIFI` simply follows the "any other `sys`" rows above (`len <= 4 MiB`
→ linear; `4 MiB < len <= 8 MiB` with `$1A4 == $007FFFFF` and `$1B0–$1B1` not `"RA"` →
`Flatmap64`; else `len <= 32 MiB` → `Ssf`; `> 32 MiB` → bounded compatibility policy (§6.2)). The
MegaWiFi cartridge UART window (`$A130C0–$A130CF`) and fitted NOR descriptor
are tracked separately in [U-0266](../../unknowns/U-0266-md-megawifi-cart-window.md).

---

## 3. Large-ROM banking schemes (> 4 MiB through 32 MiB and beyond), MegaSD, and Mega EverDrive

Follow-up research: [large-rom-mappers.md](large-rom-mappers.md) pins
PicoDrive and Genesis Plus GX behavior beyond Sega's six-bit mapper and
distinguishes it from resident flash-cart hardware and SSF-FS. It defines a
compatibility profile; the owner selection decision in §6.2 takes precedence.

### 3.1 Catalog of documented Mega Drive large-ROM banking schemes

| Scheme | Header / trigger | Registers & write width | Bank size & index width | Max addressable capacity | Slot 0 remappable? | ROM write-enable? | Backup save mechanism | `top-cart` type (or missing) | Citations & confidence |
|---|---|---|---|---|---|---|---|---|---|
| **Sega Standard Mapper (`315-5779`, TB #20)** | None required (standard `SEGA MEGA DRIVE` / `SEGA GENESIS`, or SGDK/Plutiedev `SEGA SSF`) | `$A130F1` SRAM ctrl; `$A130F3..FF` (odd byte) windows 1–7 | 512 KiB; **6-bit** (`D5–D0`, 64 banks) | **32 MiB** | No (fixed bank 0) | No | Standard `$A130F1` D0/D1 parallel SRAM at `$200000–$3FFFFF` | `Mapper::Ssf` | `S2`, `H4` — `official` |
| **Terraonion MegaSD Enhanced SSF2** | `SEGA SSF2` at `$100` | `$A130F0` (`P` D7, `W` D5); `$A130F1` slot 0 (16-bit write to `$A130F0` updates both); `$A130F3..FD` slots 1–6; `$A130FF` slot 7 (`S` D7 + 4-bit) | 512 KiB; **4-bit** (`D3–D0`, 16 banks) | **8 MiB** | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | `$A130FF = $80` maps 16 KiB odd-byte NV-SRAM in slot 7 (`W=1` required); `$81` maps Mega-CD PCM chip | `Mapper::MegaSdSsf2` | `K10` — `official` |
| **Terraonion MegaSD ROM + Mega-CD Mode 1** | `SEGA MEGASD` at `$100` | No bank registers; `$A130FF = $57` (`'W'`) enables ROM writes | Flat linear | **4 MiB** | N/A | Yes (`$A130FF = $57`) | 8 KiB Mega-CD internal BRAM (`$400000` CD BIOS/PRG/Word RAM) | `Mapper::MegaSdWritable` | `K10` — `official` |
| **Terraonion MegaSD > 8 MiB path (FW `1.05 R02+`)** | Observed running *Demons of Asteborg* (~15 MiB) | Unpublished | Unpublished | ≥ 15–16 MiB (exact ceiling unpublished) | Unpublished | Unpublished | Unpublished | `unknown` | `M4`, `M5` — `single-source` / `unknown` |
| **Krikzz Extended-SSF v2 (Mega EverDrive PRO)** | `SEGA SSF` at `$100` | `$A130F0–FE` **16-bit word writes** (`CTRL0` bits `P`(15), `W`(13), `L`(12), `C`(11, `#CART`)); see `C1` D2 / `U-0163` for low-byte alias question | 512 KiB; **5-bit** (`D4–D0`, 32 banks) | **16 MiB** (banks 0–30 ROM = 15.5 MiB + bank 31 backup RAM) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 31 = full **512 KiB** battery backup RAM | `Mapper::EverDrivePro` | `K2` — `official` |
| **Krikzz Extended-SSF v2 (Mega EverDrive X-series)** | `SEGA SSF` at `$100` | `$A130F0–FE` 16-bit word writes; `CTRL0` bits `P`(15), `X`(14, 32X), `W`(13), `L`(12) (plus `$A130E0–E6` SD/USB; `$A130D0–DA` math removed in later OS) | 512 KiB; **5-bit** (`D4–D0`, 32 banks; docs note "16 or 32 Mbyte depending on installed chip") | **16 MiB** (banks 30–31 reserved by OS) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 31 upper **256 KiB** battery SRAM | `Mapper::EverDriveX` | `K1` — `official` |
| **Krikzz Extended-SSF v2 (Mega EverDrive v1/v2)** | `SEGA SSF` at `$100` | Same `CTRL0`–`CTRL7` layout as X-series (math regs retained) | 512 KiB; **5-bit** (`D4–D0`) | **16 MiB** (banks 30–31 reserved by OS) | Yes (when `P=1`) | Yes (`W=1`, requires `P=1`) | Bank 28 first **32 KiB** copied to SD | `Mapper::EverDriveV2` | `K1` — `official` |
| **Krikzz `SSF-FS` (Dec 2026, PRO FW `v26.1202`)** | `SEGA SSF` at `$100` + guest startup detection | On PRO: banks 0–15 preloaded in PSRAM0, banks ≥ 16 LRU-cached from SD into 7 MiB (14-bank) PSRAM1 cache. On emulators and other carts: switches banks "as in the regular SSF mapper" (no register width specified in README) | 512 KiB; register width beyond standard SSF unspecified in `K11` | **Virtually unlimited** on PRO SD; "limited by the emulator" elsewhere | Per underlying mapper | Per underlying mapper | Extended-SSF bank 31 on EverDrive, or `$A130F1` bit 0 + `$200000` SRAM on emulators | Out of scope for header default (see §3.4, `U-0018`) | `K11`, `K12` — `official` for README behaviour; wider register width `unknown` |
| **Flatmap64 (`doragasu`)** | `SEGA MEGA DRIVE` with ROM end `$007FFFFF` and blank `$1B0` (no SRAM) | No bank registers; hardware ties `A22` to `#CART` so `$000000–$7FFFFF` maps continuously without colliding with Mega-CD | Flat linear | **8 MiB** | N/A | Flash `#WE` for CFI NOR save | Optional CFI NOR flash-save (`FL`, e.g. `$7D0000–$7EFFFF`, tracked in `U-0265`) | **Missing (`Mapper::Flatmap64`)** | `H2`, `H1` — `official` |
| **Pier Solar (`T-5740`)** | Product code `T-5740*` (8 MiB) | Custom `/TIME` banking + boot protection + `/TIME` SPI EEPROM (`$A13009`/`$A1300B`) | Custom | **8 MiB** | Custom | No | 25-series 512 Kbit-class (64 KiB) SPI EEPROM inside `Mapper::PierSolar` | `Mapper::PierSolar { boot_offset }` (already models SPI EEPROM) | `C1` (`P5`, `P6`, `X1`), `U-0168`, `U-0263` — `single-source` / `unknown` |
| **Paprium (WaterMelon)** | Revision profile (~10 MiB / 80 Mbit) | Custom replacement boundary in `cartridge.md` | Custom | **~10 MiB** (80 Mbit) | Custom | SDRAM | Custom | `Mapper::PapriumReplacement` | `C1` (`W1`, `W2`), `U-0169` — `single-source` / `unknown` |
| **Sonic & Knuckles Lock-On** | Revision / paired-cart profile | `$A130F1` D0 toggles 256 KiB UPMEM patch at `$300000–$3FFFFF` (see `cartridge.md`) | Base 2 MiB + top cart + 256 KiB patch | **4.25–5.25 MiB** combined | No | No | Inherited from locked top cart | `Mapper::LockOn` | `C1` (`L1`), `R2` (`sk`) — `hw-measured` / `consensus` |

Note: [cartridge.md](cartridge.md) (`C1`, citing its `K4`) also lists a `10M` mapper ID among
Mega EverDrive PRO's internal firmware IDs, with no public documentation of its
register or selection rules ([U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md)).
No loader selection rule reaches it, so it is out of scope for `top-cart`.

---

### 3.2 Terraonion MegaSD reference behaviour (and reconciliation with `cartridge.md`)

Terraonion's official **`MEGA SD DEV MANUAL REV.2`** (`K10`) and
**`MegaSD_user_manual.pdf`** (`M2`) are the authoritative primary sources for
MegaSD hardware modes. Terraonion's firmware binaries and full release notes
are gated behind a hardware serial-number login on Terraonion's support portal
(`M4`), so undocumented firmware heuristics cannot be verified directly and are
marked `unknown` below rather than guessed.

1. **Header-based detection (`K10` — `official`):**
   - **`SEGA MEGASD`** (space-padded to 16 bytes at `$100–$10F`): activates
     **ROM + Mega-CD Mode 1** hardware access. MegaSD loads the ROM (at
     `$000000–$3FFFFF`), loads the CD BIOS matching the disc's security sector
     (defaulting to EU if absent) at `$400000`, PRG RAM window at `$402000`,
     Word RAM at `$600000`, and CD ASIC registers at `$A12000`.
   - **`SEGA SSF2`** (at `$100–$10F`): activates the **MegaSD Enhanced SSF2**
     bank-switching mapper.
   - **Standard `SEGA MEGA DRIVE` / `SEGA GENESIS` + `.cue` in same folder:**
     activates the MD+ command overlay (`$03F7F6–$03FFFF`, opened by a single
     word write of `$CD54` to `$03F7FA`) without extra CD hardware.
   - **Undocumented strings (`SEGA SSF`, `SEGA DOA`, etc.):** not documented in
     `MegaSD_DEV_Manual.pdf` Rev. 2 (`K10`) or `MegaSD_user_manual.pdf` (`M2`).
     Community firmware summaries (`M4`, `M5`, `single-source`, lower confidence)
     record that **Firmware `1.05 R02`** added support for *Demons of Asteborg*
     (~15 MiB), confirming that MegaSD's firmware loader contains additional
     title/header handling beyond the published Rev. 2 DEV manual, but its
     exact detection rules are unpublished (`unknown`). Plutiedev (`H4`,
     `single-source` on this point) states that `SEGA SSF` enables the mapper on
     Mega EverDrive, MegaSD, and BlastEm, without giving MegaSD's register width
     or size limit. The *Astebros* demo (~15.5 MiB) declares `SEGA DOA` together
     with the SGDK `RA F8 20 $200000–$20FFFF` header (read from the corpus image
     during review, 2026-12-04); §2.5 sends it to the general > 4 MiB rule
     (`Mapper::Ssf`).

2. **Address map & max size per mode vs Sega standard mapper (`K10` — `official`):**
   - **`SEGA MEGASD` mode:** No banking mapper; **4 MiB maximum**. Writing
     `$57` (`'W'`) to `$A130FF` makes the 4 MiB ROM space read/write RAM.
   - **`SEGA SSF2` Enhanced SSF2 mode:** **8 MiB maximum** (16 × 512 KiB banks,
     **4-bit** bank register `D3–D0`, max `$0F`, vs Sega TB #20's **6-bit**
     32 MiB). Key differences from Sega TB #20 (`315-5779`):
     - `$A130F0` is a dedicated control byte (`P-W-----`: bit 7 `P` = protect
       unlock, bit 5 `W` = ROM/SRAM/PCM write enable).
     - `$A130F1` (`----RRRR`) remaps **window 0** (`$000000–$07FFFF`) instead of
       acting as the Sega SRAM latch (window 0 is fixed to bank 0 on `315-5779`).
       **Reconciliation with [cartridge.md](cartridge.md):** `K10` p. 8
       explicitly states that `$A130F0` and `$A130F1` can be written in a single
       16-bit write to `$A130F0` (setting `P`/`W` in the upper byte and bank 0
       in the lower byte atomically). The GPGX model summarized in `cartridge.md`
       (`K7`) leaves window 0 stuck at 0 on `$A130F0` writes and applies the
       bit 7 / bit 5 masks to the low byte on a word write — a documented
       divergence from the official Terraonion DEV manual.
     - `$A130F3`, `$A130F5`, `$A130F7`, `$A130F9`, `$A130FB`, `$A130FD` select
       windows 1–6 using 4 bits (`----RRRR`).
     - `$A130FF` (`S---RRRR`) selects window 7 (`$380000–$3FFFFF`): when `S=0`,
       4-bit ROM bank `0–15`; when `S=1`, `$80` maps **16 KiB odd-byte
       non-volatile SRAM** and `$81` maps the **Mega-CD RF5C164 PCM chip**
       (`$380001–$381FFF` odd-byte registers, `$382001–$383FFF` odd-byte wave
       memory). Writing to either `$80` or `$81` requires `W=1` in `$A130F0`.
     - **MD+ overlay ID reconciliation (`K10` p. 2):** `K10` specifies `$03F7F6 =
       $4241` (`"BA"`) and `$03F7F8 = $5445` (`"TE"`), which actually spell
       `"BATE"` even though `K10`'s prose contains a typo saying *"they form the
       word 'RATE'"* — explaining why `cartridge.md` observes `"BATE"` on MegaSD
       vs `"RATE"` on Mega EverDrive PRO.
     - **MD+ file/DMA commands `$1C–$21` (`K10` pp. 4–5):** Added in Firmware
       1.04; command `$1D` can DMA file bytes directly into MegaSD's physical
       ROM space (`$000000–$7FFFFF`, 8 MiB physical offset), and `K10` explicitly
       directs developers to use the SSF2 extended mapper to access data stored
       beyond `$400000`.

3. **Defaults for unannotated images > 4 MiB (`unknown`):**
   - Neither `MegaSD_DEV_Manual.pdf` Rev. 2 (`K10`), `MegaSD_user_manual.pdf`
     (`M2`), nor the Terraonion product page (`K7`) documents what MegaSD's
     loader does with an unannotated > 4 MiB ROM (standard `SEGA MEGA DRIVE` /
     `SEGA GENESIS` header, > 4 MiB). Community notes confirm MegaSD runs
     *Super Street Fighter II* (5 MiB) and *Demons of Asteborg* (~15 MiB as of
     FW `1.05 R02`, `M4`), showing an undocumented > 4 MiB / > 8 MiB path
     exists, but its default threshold, bank-register width, and size limit are
     **unpublished (`unknown`)** and tracked in
     [U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md).

4. **Saves (SRAM and EEPROM handling):**
   - **`SEGA MEGASD` mode (`K10`, `official`):** uses 8 KiB Mega-CD internal
     BRAM (auto-formatted on first run if no save file exists).
   - **`SEGA SSF2` mode (`K10`, `official`):** uses 16 KiB odd-byte NV-SRAM in
     special bank `$80` at `$380000–$3FFFFF` (`W=1` required; writes trigger
     SD card persistence).
   - **Standard ROMs with `RA` SRAM or serial EEPROM headers (`M2`, `K7`):**
     The product page (`K7`) and user manual (`M2`) advertise automatic SRAM
     and EEPROM save support per game, but **neither document specifies how
     MegaSD resolves ambiguous `RA E8 40` EEPROM headers** or malformed `RA`
     ranges. Whether MegaSD uses an internal checksum/serial table, header
     heuristics, or both is **unpublished (`unknown`)**.

---

### 3.3 Comparison with Krikzz Mega EverDrive PRO / X7 and the `SEGA SSF` header clash

Krikzz's public documentation (`K1`, `K2`, `K5`, `K11`, `K12`) provides a
verifiable contrast to MegaSD:

| Aspect | Terraonion MegaSD (`K7`, `K10`, `M2`, `M4`) | Krikzz Mega EverDrive PRO / X7 (`K1`, `K2`, `K5`, `K11`, `K12`) |
|---|---|---|
| **Header trigger for extended mapper** | `SEGA SSF2` (Enhanced SSF2, 8 MiB) and `SEGA MEGASD` (4 MiB Mode 1) | `SEGA SSF` (Extended-SSF v2, 16 MiB on PRO/X/v1-v2; also used by `SSF-FS` Dec 2026) |
| **Max ROM capacity** | 8 MiB documented in `SEGA SSF2` (`K10`); ≥ 15 MiB undocumented (`1.05 R02`, `M4`) | 16 MiB in Extended-SSF (`K1`, `K2`); **virtually unlimited** via `SSF-FS` SD bank-caching on PRO (`K11`, `K12` `v26.1202`) |
| **Slot 0 & `CTRL0` width** | `$A130F0` byte (`P/W`) + `$A130F1` byte (`D3–D0`), or one 16-bit write to `$A130F0` | `$A130F0` 16-bit word (`P/W/L/C` on PRO, `P/X/W/L` on X + `D4–D0`; see `C1` D2 / `U-0163` regarding low-byte alias) |
| **SRAM in extended mapper** | Special bank `$80` at `$A130FF` (16 KiB odd-byte NV-SRAM) | Bank 31 (512 KiB on PRO, upper 256 KiB on X; bank 28 first 32 KiB on v1/v2) |
| **Save handling on standard ROMs (SRAM/EEPROM ambiguity)** | Unpublished (`unknown`) | **Header + internal title database + user override menu** (`K5`, `K12`): official `MEGAOS` changelogs (`K12`) explicitly show per-title database fixes (*Wonder Boy V* and *Rockman Mega World Alt 1* in `MEGAOS-V4.11`, *Turma da Mônica* in `MEGAOS-V4.20`, `24C04`/`24X02` EEPROM support in `megapro-fw-v24.1129`) plus a **"Rom Configuration" manual override menu** (`MEGAOS-V4.20`) so users can override save type and region for unknown or homebrew images |

#### The critical `SEGA SSF` header clash (SGDK / Plutiedev vs Krikzz Extended-SSF)

Two major ecosystems emit `"SEGA SSF        "` at `$100–$10F` with
**mutually incompatible register expectations**:

1. **SGDK (`H2` showing the SGDK header template when banking is enabled) and
   Plutiedev (`H4`):** emit `"SEGA SSF        "` for the **Sega standard TB #20
   6-bit mapper** (`Mapper::Ssf`, up to **32 MiB**, bank 0 fixed, `$A130F1`
   D0/D1 SRAM latch at `$200000`). SGDK's default banking header emits
   `"SEGA SSF        "` together with `"RA" 0xF820 0x00200000..0x0020FFFF`
   (`H2`), and *Overdrive 2* (~8 MiB, no `RA`, read from corpus) expects the
   standard SSF mapper.
2. **Krikzz Extended-SSF v2 (`K1`, `K2`):** also specifies `"SEGA SSF"` at
   `$100` for its **5-bit, 16 MiB mapper** (`Mapper::EverDrivePro`, slot 0
   remappable, bank 31 backup RAM, no `$A130F1` SRAM latch).

Mapping an SGDK `SEGA SSF` + `RA` image to `Mapper::EverDrivePro` breaks
`$A130F1` SRAM enable and wraps any ROM above 16 MiB. Conversely, Krikzz's own
`SSF-FS` documentation (`K11`) explicitly specifies that the same `SEGA SSF`
binary runs on both Mega EverDrive PRO (SD-backed cache + bank-31 backup RAM)
and emulators (regular SSF banking + `$A130F1` bit 0 / `$200000` backup RAM) by
detecting the environment at startup. Defaulting `SEGA SSF` (≤ 32 MiB, with or
without `RA`) to `Mapper::Ssf` therefore serves SGDK, *Overdrive 2*, and
`SSF-FS` binaries cleanly, while keeping Krikzz Extended-SSF-only images on
explicit board selection (`Mapper::EverDrivePro` / `EverDriveX` / `EverDriveV2`).

---

### 3.4 Default rule for images > 4 MiB and capacity-overflow policy

1. **Documented Terraonion MegaSD strings (`K10`, `official`):**
   `SEGA SSF2` (`len <= 8 MiB`) → `Mapper::MegaSdSsf2`; `SEGA MEGASD`
   (`len <= 4 MiB`) → `Mapper::MegaSdWritable`. Do **not** adopt MegaSD's
   undocumented > 8 MiB or unannotated > 4 MiB behaviour because Terraonion has
   not published it (`unknown`).
2. **`SEGA SSF` (`len <= 32 MiB`, with or without `RA`):**
   **Loader policy:** select `Mapper::Ssf` (mapper evidence: `S2` `official`;
   header-clash rationale: `H2`, `H4`, `K11`). EverDrive extended mappers stay
   explicit-only.
3. **Any other system string (including `SEGA MEGA DRIVE`, `SEGA GENESIS`,
   `SEGA DOA`, and `SEGA MEGAWIFI`) with `len > 4 MiB`:**
   - **Flatmap64 (`4 MiB < len <= 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and
     `$1B0–$1B1` not `"RA"`):** select **`Mapper::Flatmap64`** (`H2` `official` Flatmap64 README
     documents `SEGA MEGA DRIVE`, ROM end `$007FFFFF`, blank `$1B0`, and no SRAM;
     verified corpus SSF images — *Super Street Fighter II*, *Demons of
     Asteborg*, *Astebros* demo, and *Overdrive 2* — all keep `$1A4 == $003FFFFF`,
     making `$1A4 == $007FFFFF` with `$1B0–$1B1` not `"RA"` a clean discriminator).
   - **Otherwise, `len <= 32 MiB`:** select **`Mapper::Ssf`** (mapper evidence:
     `S2` `official`, `H4` `consensus`; loader policy for unannotated > 4 MiB
     ROMs).
4. **Capacity-overflow policy — NEVER silently truncate:**
   Known-board capacities remain unchanged. Other images above 32 MiB follow
   the owner-approved bounded `SsfWide8` policy in §6.2 and
   [large-rom-mappers.md §6](large-rom-mappers.md). No public hardware claim
   extends Sega TB #20 beyond six bits. This decision supersedes earlier
   statements here that all > 32 MiB images require an explicit profile.

---

## 4. Runtime evidence and disambiguation

### 4.1 What cited public documentation describes

Only two runtime mechanisms appear in the inspected documentation:

1. **Legacy emulator write-watch for SSF (`H4`, `single-source`):** Plutiedev's
   *Beyond 4MB* guide notes that older emulators (citing Kega Fusion)
   auto-detect standard SSF banking when a running game writes to the bank
   registers (`$A130F3–$A130FF`). This is an emulator compatibility heuristic,
   not hardware behaviour.
2. **Guest-side startup detection in `SSF-FS` (`K11`, `official`):** Krikzz's
   `SSF-FS` README documents that a guest program using the SSF-FS interface
   automatically detects at initialization whether it is running on a Mega
   EverDrive PRO (selecting SD-backed bank caching and Extended-SSF bank-31
   backup RAM), an older Mega EverDrive (selecting regular bank switching with
   Extended-SSF bank-31 backup RAM), or an emulator (selecting regular SSF bank
   switching and `$A130F1` bit-0 / `$200000` backup RAM). This is the **guest
   program probing the cartridge**, not the loader probing the guest.

### 4.2 Runtime I²C EEPROM wiring disambiguation — negative result

**Nothing found.** None of the inspected hardware, flash-cart, PCB, or devkit
documents describe disambiguating I²C EEPROM wiring (Sega vs EA vs Acclaim16 vs
Acclaim32 vs Codemasters) or chip addressing mode (Mode 1 vs Mode 2 vs Mode 3)
at runtime from observed bus activity.

Sources explicitly inspected for runtime I²C disambiguation:
- Eke-Eke, *Serial EEPROM emulation* v1 (`E1`, July 2007) and *Serial EEPROMs
  in Sega Genesis / Mega Drive cartridges* v2 (`E2`, 2010-09-30) — static
  per-game tables.
- RetroShock physical PCB preservation XML & board index (`R2`).
- Krikzz Mega EverDrive PRO manual (`K5`), Extended-SSF documentation (`K1`,
  `K2`), `SSF-FS` README (`K11`), and official PRO/X firmware changelogs
  (`K12`) — selects the save/EEPROM configuration statically before game launch
  via header, internal title database, and the manual "Rom Configuration"
  override menu (`MEGAOS-V4.20`).
- Terraonion `MegaSD_DEV_Manual.pdf` Rev. 2 (`K10`), `MegaSD_user_manual.pdf`
  (`M2`), and product page (`K7`).
- Plutiedev (`B3`, `H4`), SGDK flash-save README (`H1`), Flatmap64 README
  (`H2`), and Black Falcon Games (`V1`).

Because physical cartridge boards are fixed hardware, inferring EEPROM wiring
or chip size at runtime from bus writes would be an **emulator heuristic rather
than hardware behaviour** — every documented flash-cart chooses the EEPROM
profile before boot. Per [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and
[HACKS.md](../../process/HACKS.md), no runtime I²C detection heuristic is
specified here; if any bus-activity inference heuristic were ever introduced,
it would have to be registered in `docs/hacks/REGISTRY.toml` (tracked as open
in [U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md)).

---

## 5. Known-exceptions board table (secondary deliverable)

The machine-readable table lives at
**[docs/specs/md/board-profiles.csv](board-profiles.csv)** (schema in §1.1). It
is strictly limited to:

1. Shipped titles whose physical board **differs from the loader default** for
   its header declaration (header collisions, parallel EEPROM, FRAM, J-Cart,
   SVP, Lock-On, 2-in-1 reset switch, `T-5740`);
2. Shipped titles whose header declaration is **missing or wrong** (`header KO`
   EEPROM titles and bad/missing `RA` SRAM titles); and
3. Competing source claims (`role=reference` or `role=unresolved` rows sharing a
   `disagreement_group` id) and companion chips of multi-chip boards.

Titles that work cleanly under the §2–§3 loader defaults — including *Wonder
Boy in Monster World*, *Wonder Boy V*, *Turma da Mônica na Terra dos Monstros*,
*Rockman: Mega World*, *Evander Holyfield*, *Greatest Heavyweights*, *Mega Man:
The Wily Wars*, *Dodge Danpei*, *Ninja Burai Densetsu*, and *Super Street
Fighter II* — are **intentionally omitted** from `board-profiles.csv`. Two
32X-mode EEPROM titles (*NFL Quarterback Club (32X)* and *NBA Jam: Tournament
Edition (32X)*) are noted in `known-bugs.md` (`B2`) and tracked under 32X save
access ([U-0262](../../unknowns/U-0262-md-32x-side-save-access.md)) rather than
this Mega Drive table.

### 5.1 *Turma da Mônica na Terra dos Monstros (Brazil)* provenance

- **Identity (`N1`):** Tectoy release (1994), 1 MiB (`1,048,576` bytes),
  product code `GM G-4060  -00`, header save declaration `RA E8 40
  $200001–$200001` (verified from corpus image header), CRC32 `F8288DE1`,
  SHA-1 `80FC2A6A6B8B943F781598094F3B5A5FE4F05EDE`.
- **Cited evidence (`K12`, `single-source`):** Krikzz's official Mega EverDrive
  PRO `MEGAOS-V4.20` (2024-02-27) changelog states: *"7) EEPROM save type
  assigned for 'Turma da Monica na Terra dos Monstros'"*.
- **Why no CSV row is needed:** No physical Tectoy cartridge PCB photograph or
  IC teardown was found in RetroShock (`R2`), Black Falcon Games (`V1`), or the
  other inspected sources; equivalence with Sega `171-6111A` / `Part::X24c01` /
  `Wiring::Sega` (confirmed by RetroShock `wboymw` for *Wonder Boy in Monster
  World*, `G-4060-00`) is inferred from the shared Westone codebase, `G-4060-00`
  serial, `RA E8 40 $200001–$200001` header, and `MEGAOS-V4.20`. Because the
  §2.1 default for exact `RA E8 40 $200001–$200001` already selects
  `Part::X24c01` / `Wiring::Sega`, *Turma da Mônica* is handled automatically
  without an exception row.

### 5.2 Missing `top-cart` types to build

Only three new board/save types are required by this specification and
[board-profiles.csv](board-profiles.csv):

| Missing `top-cart` type | Hardware requiring it | Citations |
|---|---|---|
| `Mapper::Flatmap64` | `doragasu` Flatmap64 — 8 MiB flat linear (`$000000–$7FFFFF` via `A22` tied to `#CART`) | `H2`, `H1` (`official`) |
| `ParallelKind::ParallelEeprom` | Accolade `ACSGEE1191 REV A` boards (*Summer Challenge* `KM28C16-15`, *Winter Challenge* `KM28C16-20`, *Jack Nicklaus' Power Challenge Golf*) — 2 KiB × 8 parallel EEPROM, battery-less; write-cycle timing stays `unknown` (needs a registered default per `HACKS.md`) | `R2`, `V1` (`hw-measured`) |
| `Mapper::Codemasters2In1` | Codemasters `SR16V7-2` (*2 Games on One Cart*: *Fantastic Dizzy* 512 KiB + *Cosmic Spacehead* Rev 1 1 MiB) — 7400 + 7474 reset-triggered ROM `/CE` toggle (paired board only) | `R2` (`hw-measured`) |

Explicitly **not** missing / **not** to build:
- `Mapper::Map10M`: no loader selection rule reaches it; out of scope (§3.1).
- `Save::SpiEeprom95320`: `Mapper::PierSolar` already models the 512 Kbit-class
  (64 KiB) 25-series SPI EEPROM per [cartridge.md](cartridge.md) (`P6`, `X1`;
  §2.4).

### 5.3 Source disagreements recorded separately

Where primary sources disagree on chip size, addressing mode, or PCB
configuration, **no value is averaged or discarded** — every variant is emitted
as its own row sharing a `disagreement_group` id in
[board-profiles.csv](board-profiles.csv):

1. ***NBA Jam: Tournament Edition* (`DG-NBAJAMTE`, `670125 REV 2`):** RetroShock
   physical PCB (`nbajamte`, `R2`, `hw-measured`) and GPGX (`I1`) specify
   **512 × 8 (`At24c04`, `role=exception`)**; Eke-Eke v1/v2 (`E1`, `E2`) and
   jgenesis (`I2`) specify **256 × 8 (`X24c02`, `role=reference`)**.
2. ***College Slam* (`DG-COLLSLAM`, `670127 REV 1`):** RetroShock's physical
   `670127 REV 1` inspection (`collslam`, `R2`, `hw-measured`) records
   **`256 × 8` (`X24c02`)**, whereas GPGX (`I1`) specifies **`24C65` (8 KiB
   Mode 3)** and Eke-Eke v1/v2 (`E1`, `E2`) specify **`24C64` (8 KiB Mode 3)**.
   Because Mode 2 and Mode 3 are wire-incompatible, all three rows carry
   `role=unresolved` (tracked in [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
3. ***Frank Thomas Big Hurt Baseball* (`DG-FRANKTHOMAS`) & *Brian Lara Cricket
   '96* / *Shane Warne Cricket* (`DG-BLARA96-0`, `DG-BLARA96-1`, `DG-SWARNE`):**
   GPGX (`I1`) models Microchip **`24C65` (8 KiB Mode 3, `role=exception`)**;
   Eke-Eke v1/v2 (`E1`, `E2`) list **`24C64` (8 KiB Mode 3, `role=reference`)**
   (tracked in [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
4. ***Brian Lara Cricket (1995)* (`DG-BLARA95-EU`, `DG-BLARA95-AU`):** Eke-Eke
   v2 (`E2`) specifies **`X24C01` (128 B Mode 1)**; GPGX (`I1`) specifies
   **`24C08` (1 KiB Mode 2)**. Because Mode 1 and Mode 2 are wire-incompatible,
   all rows carry `role=unresolved` (tracked in [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
5. ***Micro Machines 2: Turbo Tournament* (`DG-MICROMC2`):** Eke-Eke v1/v2
   (`E1`, `E2`) and jgenesis (`I2`) specify **`24C08` (1 KiB, blank init `$FF`,
   J-Cart)**; GPGX (`I1`) specifies **`24C16` (2 KiB, J-Cart)**; RetroShock
   (`micromc2`, `R2`) lists PCB `SR16V4-1` with Mask ROM only (no J-Cart/EEPROM)
   for the same ROM SHA-1. All three rows carry `role=unresolved` (tracked in
   [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
6. ***Blockbuster World Video Game Championship II (USA)*:** Eke-Eke v1 (2007,
   `E1`) listed Acclaim Type #2 `24C02`; Eke-Eke v2 (2010-09-30, `E2`) removed
   it; Black Falcon Games (`V1`) marks it **unconfirmed (possibly battery
   SRAM)**. Recorded as `role=unresolved`, `confidence=unknown` ([U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md)).
7. **Electronic Arts EEPROM bus decode (`PWA P10003/P10004`):** Eke-Eke
   (`E1`/`E2`) and GPGX (`I1`) decode odd byte `$200001` D7/D6; jgenesis (`I2`)
   decodes `$200000` (already recorded in [cartridge.md](cartridge.md) D4 and
   tracked in [U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md)).
8. ***Sonic the Hedgehog 3* (`DG-SONIC3-EU`, `DG-SONIC3-US`, `DG-SONIC3-JP`,
   `171-6658A`, Ramtron `FM1208S`):** RetroShock physical PCB (`sonic3`, `R2`)
   and the Ramtron `FM1208S` datasheet (`R3`) confirm **512 × 8-bit (4 Kbit,
   `role=exception`)**, whereas `cartridge.md` `R1` reported **2 KiB × 8-bit
   (`role=reference`)** (tracked in [U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md)).
9. ***Rockman: Mega World (Japan)* (omitted from CSV):** `E1`/`E2` and `K12`
   (`MEGAOS-V4.11`) note that both a serial-EEPROM printing and a
   traditional-SRAM printing exist, while the 2026-11-14 No-Intro DAT (`N1`)
   lists only one dump (`SHA-1 A435AC53…`), whose header carries `RA E8 40
   $200001–$200001` and is therefore already handled by the §2.1 default.

---

## 6. Implementation brief for `top-cart`

This section consolidates the complete implementation contract for `top-cart`
so an implementing agent has one place to read.

### 6.1 Selection order and provenance

Resolution order:

1. **Explicit board metadata** → `Provenance::Explicit`
2. **Verified revision profile** → `Provenance::Revision`
3. **Exception table lookup in [board-profiles.csv](board-profiles.csv)** by
   normalized image SHA-1:
   - If a unique `role=exception` row matches → select that board
     (`Provenance::Exception`, or `Provenance::SaveDisabled` if only its save device is unsupported).
   - `role=unresolved` and `role=reference` rows leave selection to the same header
     rules used for an absent image. An unresolved match can mark the resulting
     board as unverified. It has no effect on mapping, saves or state identity.
4. **Header default and size fallback** (§6.2) → `Provenance::HeaderDefault(rule_id)`,
   `Provenance::PlainLinear`, or `Provenance::Unverified(Some(WideSsfCompatibility))`
   for the bounded wide-SSF compatibility fallback. The desktop shows the board's provenance,
   including the unverified status and the saves-disabled fallback.
5. **Fallback** → `Selection::NeedsProfile`. The explained result identifies
   the missing mapping, with a known-unresolved reason when the catalog has
   an unresolved row and the header rules already require a profile.

**Capacity errors.** An image that exceeds its inferred mapper's capacity
returns `Selection::NeedsProfile`. An image that exceeds the capacity of an
explicit, revision or exception board returns `Selection::ImageTooLarge`.

### 6.2 Header default rules

Let `len` be the normalized image byte length and `sys` be `$100–$10F` with
trailing ASCII spaces trimmed:

1. `product` (`$183–$18A`) starts with `"T-5740"` → `NeedsProfile`.
2. `sys == "SEGA SSF2"`: `len <= 8 MiB` → `Mapper::MegaSdSsf2`, else
   `NeedsProfile`.
   `sys == "SEGA MEGASD"`: `len <= 4 MiB` → `Mapper::MegaSdWritable`, else
   `NeedsProfile` (unchanged).
3. **Owner compatibility decision (2026-12-09):** after the known-board
   rules above, images with `32 MiB < len <= 128 MiB`
   automatically select **`Mapper::SsfWide8`**, including `SEGA SSF`.
   This is an unverified compatibility profile (`single-source` behavior),
   not a wider Sega hardware claim. A partial final bank is accepted and zero-filled
   beyond its original bytes. Images over 128 MiB return
   `NeedsProfile(WideSsfCapacityExceeded)` with their own capacity sentence. Explicit
   choice `ssf-wide8` is also available in the per-game Cartridge board menu
   for otherwise valid nonempty images through 128 MiB, including small/partial images.
   See [large-rom-mappers.md §6](large-rom-mappers.md#6-implementation-outline-for-a-different-agent-project-proposal).
   For `sys == "SEGA SSF"`, `len <= 32 MiB` still selects `Mapper::Ssf`.
   Applies with or without `RA`; EverDrive extended mappers stay explicit-only.
4. Any other `sys` (including `SEGA DOA` and `SEGA MEGAWIFI`), when
   `len > 4 MiB`:
   - `len <= 8 MiB`, `$1A4–$1A7 == $007FFFFF`, and `$1B0–$1B1` is not `"RA"` →
     `Mapper::Flatmap64` (new). The test is on the two marker bytes only:
     `H2`'s header patch blanks `$1B0–$1B1` to two spaces but leaves the SGDK
     `$1B2–$1BB` bytes (`$F820`, `$200000`, `$20FFFF`) in place, so the loader
     must not parse `$1B2–$1BB` to decide this rule. An `FL` image here gets
     `Flatmap64` with saves disabled under rule 6;
   - else `len <= 32 MiB` → `Mapper::Ssf`;
   - else → rule 3's bounded compatibility profile or refusal.
   When `len <= 4 MiB` → existing logic (`Mapper::Linear`, or the
   `SF-001/002/004` mappers).
5. Save selection, after the mapper:
   - valid parallel `RA` → as today;
   - `RA` with `$1B2 ∈ {$E8, $A8}`, `$1B3 == $40`, and range **exactly**
     `$200001–$200001` →
     `Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))`,
     always non-volatile (bit 6 of `$1B2` ignored, see §2.1);
   - other serial-EEPROM `RA`, malformed `RA`, or `FL` → rule 6;
   - start `$FF0000` → `Save::None` (unchanged).
6. When the mapper can address the image and the save device is the only
   unsupported part, the loader selects that mapper with `Save::None` and
   `Provenance::SaveDisabled` ("save hardware unknown — saves disabled"). This
   also covers parallel-EEPROM exception rows pending timing evidence in
   U-0018. A supplied board can override the fallback.

### 6.3 Types to build vs types not to build

- **Build:**
  - `Mapper::Flatmap64` (8 MiB flat linear `$000000–$7FFFFF`, `#CART` tied to
    `A22`)
  - `ParallelKind::ParallelEeprom` (its write-cycle timing stays `unknown`, so
    any modeled timing default must be registered in `docs/hacks/REGISTRY.toml`)
  - `Mapper::Codemasters2In1` (for paired `SR16V7-2` profiles). Two-chip boards
    (`Codemasters2In1`, Sonic & Knuckles `LockOn`) are selectable **only** through
    explicit board metadata or a revision profile, never from a CSV row: the
    CSV rows for them stay `reference`, and combining several images into one
    load is out of scope for the table (decided by the orchestrator under the
    owner's delegation, re-check R2 on prior discussion).
  - Selection-provenance enum (`Explicit` | `Revision` | `Exception` |
    `HeaderDefault(rule_id)`) carried on `Selection::Board`
  - Typed `BoardProfileRow` parser for the structured [board-profiles.csv](board-profiles.csv)
    schema (§1.1)
- **Do NOT build:**
  - Hardware-backed wider SSF (unresolved; `SsfWide8` is only compatibility policy)
  - `Mapper::Map10M` (no selection rule reaches it; out of scope)
  - `Save::SpiEeprom95320` (512 Kbit-class SPI EEPROM is already modeled inside
    `Mapper::PierSolar`)

### 6.4 Required tests

- One synthetic header test per rule in §6.2 (rules 1–5).
- Boundary length tests at exactly `4 MiB`, `8 MiB`, `16 MiB`, and `32 MiB`,
  plus `+1` byte past each (`4 MiB + 1`, `8 MiB + 1`, `16 MiB + 1`,
  `32 MiB + 1`).
- CSV loader tests verifying schema parsing, unique `role=exception` lookup,
  `role=unresolved` matching the no-table header decision, and `role=reference`
  non-selection.

---

## 7. Claims, citations, and confidence

All confidence tags follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):
`hw-measured`, `official`, `consensus`, `single-source`, `unknown`. No emulator
source code was read for this research. All third-party hardware/driver/devkit
code citations and identifiers were removed during revision; this document cites
only documentation (manuals, READMEs, changelogs, datasheets, and physical PCB
preservation records) plus internal cross-references to
[cartridge.md](cartridge.md) (`C1`). Where a source already appears in
`cartridge.md`, this document reuses the **same key** verbatim; new sources use
non-colliding keys. `official` for third-party flash-cart, devkit, and
hardware-author documents means "authoritative for that vendor's own device or
convention", as in `cartridge.md`, not Sega documentation.

### 7.1 Keys shared verbatim with [cartridge.md](cartridge.md)

| Key | Source | Confidence notes |
|---|---|---|
| `S1` | Sega of America, *Genesis Software Development Manual* (1991), ROM header & external RAM layout (as cited in `cartridge.md`) | `official` |
| `S2` | Sega of America, *Genesis Technical Bulletin #20* — `315-5779` 32 MiB bank switch (as cited in `cartridge.md`) | `official` |
| `B2` | This repo, docs/research/known-bugs.md (cartridge save & mapper inventory) | `single-source` per report |
| `B3` | TMSS requirement & Sik / Plutiedev, *ROM Header* (`https://www.plutiedev.com/rom-header`) | `official` (TMSS), `consensus` (developer reference) |
| `G1`, `G2` | GPGX SRAM/mapper models as reconciled in `cartridge.md` | `single-source` (via `C1`) |
| `I1` | GPGX EEPROM table & Eke-Eke notes as reconciled in `cartridge.md` | `single-source` (via `C1`) |
| `I2` | jgenesis EEPROM table as reconciled in `cartridge.md` | `single-source` (via `C1`) |
| `I3`–`I5` | Xicor X24C01/02 & Microchip AT24C/24C65 datasheets (as cited in `cartridge.md`) | `official` |
| `K1` | Krikzz, *Mega EverDrive X-series* (`https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt`, 2014-09-22) & *v1* (`https://krikzz.com/pub/support/mega-everdrive/v1/dev/extended_ssf-v2.txt`) Extended-SSF v2 Specifications | `official` |
| `K2` | Krikzz, *Mega EverDrive PRO Extended-SSF Mapper Specification* (`https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/extended-ssf.md`, commit `80708be`, 2026-12-04; documentation only — `cartridge.md` cited earlier commit `7064f45`) | `official` |
| `K5` | Krikzz, *Mega EverDrive PRO User Manual* (`https://krikzz.com/pub/support/mega-everdrive/pro-series/mega-ed-pro-manual.pdf`) | `official` |
| `K7` | Terraonion MegaSD product page (`https://terraonion.com/en/product/megasd/index.html`) & GPGX MegaSD driver model (as reconciled in `cartridge.md`) | `official` (product scope), `single-source` (GPGX model via `C1`) |
| `K10` | Terraonion, *MEGA SD DEV MANUAL REV.2* (`https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf`, 9 pp., PDF created 2020-01-08; Wayback snapshot `https://web.archive.org/web/20230314184450/https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf`) | `official` |
| `L1`, `L2` | Lock-on & J-Cart specs as reconciled in `cartridge.md` | `single-source` / `consensus` (via `C1`) |
| `P5`, `P6`, `X1` | Pier Solar compatibility mapper & 25-series 512 Kbit-class SPI EEPROM as reconciled in `cartridge.md` | `single-source` (via `C1`) |
| `R1` | Sonic 3 FeRAM adapter / Radio 2005-11 Japanese PCB tracing / FM1808 datasheet (as cited in `cartridge.md`) | `single-source` (board), `official` (FM1808) |
| `R2` | RetroShock, *Mega Drive / Genesis PCB Preservation Project* (`http://retroshock.bplaced.net/mdg_pcb.html` and `http://retroshock.bplaced.net/downloads/megadriv.xml`, 583 licensed titles, 2015-04-04; also added to `cartridge.md`) | `hw-measured` (physical PCB inspection) |
| `R3` | Ramtron International, *FM1208S 4Kb Nonvolatile FRAM* datasheet (512 × 8-bit organization; also added to `cartridge.md`) | `official` |

### 7.2 New non-colliding keys introduced by this document

| Key | Source | Confidence notes |
|---|---|---|
| `C1` | This repo, [docs/specs/md/cartridge.md](cartridge.md) | Internal spec cross-reference |
| `E1` | Eke-Eke, *Serial EEPROM emulation* v1 (`gen_eeprom.pdf`, July 2007, `https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf`) | `consensus` / `single-source` |
| `E2` | Eke-Eke, *Serial EEPROMs in Sega Genesis / Mega Drive cartridges* v2 (`gen_eeprom.pdf`, 2010-09-30, 5 pp., Wayback Machine archive `https://web.archive.org/web/20130107164242/http://genplus-gx.googlecode.com/files/gen_eeprom.pdf`) | `consensus` / `single-source` |
| `K11` | Krikzz, *SSF-FS README* (`https://github.com/krikzz/mega-ed-pub/blob/afcca4b5eb2b46360125cf05fd492c09592704cb/ssf-fs/README.md`, added in `006cca4`, revised in `afcca4b`, 2026-12-04; documentation README only) | `official` for README statements |
| `K12` | Krikzz, Official *Mega EverDrive PRO* (`https://krikzz.com/pub/support/mega-everdrive/pro-series/firmware/changelog.txt`, through `mega-pro-fw-v26.1202`, incl. `MEGAOS-V4.11`, `MEGAOS-V4.20`, and `megapro-fw-v24.1129`) & *X-series* (`https://krikzz.com/pub/support/mega-everdrive/x3x5x7/OS/changelist.txt`) firmware changelogs | `official` (`single-source` for specific title DB entries) |
| `M2` | Terraonion, *MegaSD User Manual* (`MegaSD_user_manual.pdf`, archived 2022-04-30 from `downloads.terraonion.com`) | `official` |
| `M4` | MD Nomad / Japanese MegaSD firmware overview (`mdnomad.com`, covering FW `1.05 R02` *Demons of Asteborg* & serial-gated support portal) | `single-source` (lower confidence, community summary) |
| `M5` | RetroGamingBanter MegaSD firmware `1.06 R12` notes | `single-source` (lower confidence, community summary) |
| `H1` | Jesús Alonso (`doragasu`), *SGDK Flash Save Manager README* (`https://github.com/Stephane-D/SGDK/blob/394ceb05e28f86d29725397a4c58cf7b99fe63a4/src/ext/flash-save/README.md`, commit `394ceb0`, 2026-01-29) | `official` (devkit/hardware author) |
| `H2` | Jesús Alonso (`doragasu`), *Flatmap64* cartridge hardware README (`https://gitlab.com/doragasu/flatmap64/-/blob/7cbf3ca5ecba14c668f87765fb7a05601dfb894a/README.md`, commit `7cbf3ca5`, 2025-02-05) | `official` (hardware author) |
| `H4` | Sik / Plutiedev, *Beyond 4MB* (`https://www.plutiedev.com/beyond-4mb`) | `consensus` (developer reference) |
| `V1` | Black Falcon Games, *Console Save Types* & 2019-04-30 physical teardowns of Accolade *Summer Challenge* (`KM28C16-15`) and *Winter Challenge* (`KM28C16-20`) | `hw-measured` (physical teardown) / `single-source` (list) |
| `XB1` | Catapult patent US5624316A, physical cartridge backup utility and private image observations. `crates/top-cart/src/xband.rs` | `single-source` for the register bit, `consensus` for the bank exchange |
| `MN1` | archived project notes, *Tec Toy Mega Net (Brazil, 1995): cartridge, modem and online protocol* (`knowledge/topics/meganet-tectoy-protocol.md`, 2026-12), our own disassembly of the cartridge program; see `crates/top-cart/src/meganet.rs` | `single-source` (code reading, no hardware) |
| `N1` | No-Intro, *Sega - Mega Drive - Genesis* DAT v2026.11.14 (2,800 entries, `libretro-database`) | `consensus` (hash/identity reference only) |

---

## 8. Open questions

Generic loader-policy and > 32 MiB open questions are tracked in
[U-0018](../../unknowns/U-0018-md-large-rom-banking-save-fallback.md).
Component-specific unknowns remain in their dedicated files:
[U-0161](../../unknowns/U-0161-md-sram-fram-aperture-lanes.md) (SRAM/FRAM
capacity, aperture & unverified bad-`RA` PCBs),
[U-0162](../../unknowns/U-0162-md-eeprom-part-and-reset.md) (per-title EEPROM
chip/wiring disputes & reset),
[U-0163](../../unknowns/U-0163-md-everdrive-model-firmware-map.md) (EverDrive
model/firmware map),
[U-0164](../../unknowns/U-0164-md-lockon-residue-jcart-lanes.md) (Lock-On &
J-Cart),
[U-0167](../../unknowns/U-0167-md-flash-cart-command-matrix.md) (flash-cart
command matrix),
[U-0168](../../unknowns/U-0168-md-pier-solar-spi-protection.md) &
[U-0263](../../unknowns/U-0263-md-t5740-spi-wiring.md) (`T-5740` *Pier Solar*),
[U-0265](../../unknowns/U-0265-md-fl-cfi-part-profiles.md) (`FL` CFI part
tables), and
[U-0266](../../unknowns/U-0266-md-megawifi-cart-window.md) (`SEGA MEGAWIFI`
window & NOR).

## 9. Revision history

| Date | Author | Change |
|---|---|---|
| 2026-12-04 | Antigravity | Initial draft: loader default policy for all `NeedsProfile` classes, large-ROM banking catalog, Terraonion MegaSD Rev. 2 DEV manual analysis & Mega EverDrive PRO/X7 comparison, runtime-evidence audit, and `board-profiles.csv` known-exceptions table. |
| 2026-12-04 | Claude (Opus 5.5), cross-family review | Citation and wording fixes (`0485904`): corrected `M1`/`K10` page (p. 8) and URL, `K4` 24C04 release, `K6` paths, `K7` commits, `E1` header provenance, and `P2` MegaSD `SEGA SSF` note. |
| 2026-12-04 | Antigravity | Applied all prior discussion review findings and orchestrator rulings: dropped `FL` default (`NeedsProfile` pending `U-0265`); aligned Flatmap64 rule with `H2` (`$1A4 == $007FFFFF`, no valid `RA`) and unified `SEGA MEGAWIFI` handling; dropped `Mapper::SsfWide`, `Mapper::Map10M`, and `Save::SpiEeprom95320` (> 32 MiB stays `NeedsProfile`, speculative wider-SSF capacity figures removed from normative text, Pier Solar aligned with `Mapper::PierSolar` 512 Kbit-class SPI EEPROM); aligned citation keys with `cartridge.md`, pinned all Krikzz git links to commits, removed all Krikzz HDL/driver and SGDK code citations/identifiers, and added Wayback locator for Eke-Eke v2 (`E2`); redesigned `board-profiles.csv` to a loadable structured schema (one image per row, no `\|` alternatives, `disagreement_group` rows, removed non-exception Turma/Rockman rows) and documented schema at top (§1.1); consolidated the `top-cart` implementation brief in §6; tightened §2.1 EEPROM match to exact `$200001–$200001` and split loader policy from evidence confidence. |
| 2026-12-04 | Claude (Opus 5.5), re-check | Wording only: Flatmap64 test is `$1B0–$1B1` not `"RA"` (matches `H2` patch); `wiring` authoritative over the I²C bit/range columns and `save_chip` domain on exception rows; `E1` header-KO claims limited to titles `E1` lists; `K4` reached via `C1`. |
