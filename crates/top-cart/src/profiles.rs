// SPDX-License-Identifier: MPL-2.0
//! Mega Drive board-profile exception table — hashed per-image PCB assignments (`docs/specs/md/board-profiles.csv`).
//!
//! # Used in
//!
//! Loader selection in `crate::board`, step 3 of the resolution order.
//!
//! # Overview
//!
//! The CSV is strictly limited to shipped titles whose physical PCB differs from the loader default for its
//! header declaration, whose header is missing or wrong, or whose hardware remains unresolved. Titles that work
//! cleanly under the header defaults are intentionally omitted.
//!
//! # Register / port map
//!
//!
//!```text
//! Column | Type / domain | Rules & semantics
//! `sha1` | `^\[0-9A-F\]{40}$` | SHA-1 of the single normalized ROM image. Never `+`-joined; multi-chip boards are split into one row per ROM chip.
//! `crc32` | `^\[0-9A-F\]{8}$` | CRC32 of the same single normalized ROM image. Never `+`-joined.
//! `title` | string | Human-readable title (with chip suffix for split multi-chip boards).
//! `region` | string | Release region string (e.g. `USA`, `Europe`, `USA, Europe`, `World`, `Japan`).
//! `revision` | string | Revision / printing identifier (e.g. `Rev 0`, `Rev 1`, `Reprint A`).
//! `serial` | string | Cartridge product serial (e.g. `T-081326-00`, `MK-1079-00`).
//! `rom_size_bytes` | unsigned int | Byte length of this individual normalized ROM image.
//! `role` | `exception` \ | `reference` \ | `unresolved` | `exception`: concrete board assignment with a known mapper (**at most one** `exception` row per `sha1`). `unresolved`: known exception whose hardware is disputed or incomplete; leaves selection to the normal header rules (**zero** `exception` rows may share a `sha1` with an `unresolved` row). `reference`: informational row (competing source claim in a `disagreement_group`, or an individual chip of a multi-chip board); never auto-selected alone.
//! `disagreement_group` | empty or `DG-<id>` | Empty when sources agree. When sources disagree on a structured field, **no `A \ | B` values are written**; instead, one row per source claim is emitted sharing the same `disagreement_group` id (≥ 2 rows per group).
//! `mapper` | `Linear` \ | `Svp` \ | `LockOn` \ | `PierSolar` \ | `Codemasters2In1` \ | `Flatmap64` \ | `Ssf` \ | `MegaSdSsf2` \ | `MegaSdWritable` \ | `MegaNet` \ | `Xband` | Target `top_cart::Mapper` variant. `MegaNet` is the Tec Toy modem cartridge (meganet.md). See XBAND for the hash-only headerless exception and switched SRAM aperture.
//! `save_kind` | `none` \ | `sram` \ | `fram` \ | `parallel_eeprom` \ | `i2c_eeprom` \ | `spi_eeprom` \ | `flash` \ | `from_top_cart` \ | `unknown` | Save device class. `unknown` is permitted **only** when `role == unresolved`. `spi_eeprom` denotes the 512 Kbit-class SPI EEPROM built into `Mapper::PierSolar` (\[22\], \[23\]). `from_top_cart` denotes `Mapper::LockOn` inheriting the upper cart's save profile.
//! `save_chip` | structured part id or empty | Concrete chip identifier (`X24c01`, `X24c02`, `At24c02`, `At24c04`, `At24c08`, `At24c16`, `C24c65`, `24C64`, `KM28C16-15`, `KM28C16-20`, `2Kx8_parallel_eeprom`, `FM1208S`, `8Kx8_sram`, `25xxx_512kbit`). Empty when `save_kind` is `none`, `from_top_cart`, or `unknown`.
//! `wiring` | `Sega` \ | `Ea` \ | `Acclaim16` \ | `Acclaim32` \ | `Codemasters` \ | empty | Required iff `save_kind == i2c_eeprom`; empty otherwise.
//! `sda_in_bit` | int `0..7` or empty | Host-to-device SDA data bit index (required iff `save_kind == i2c_eeprom`).
//! `sda_out_bit` | int `0..7` or empty | Device-to-host SDA data bit index (required iff `save_kind == i2c_eeprom`; distinct from `sda_in_bit` on `Acclaim16` and `Codemasters`).
//! `scl_bit` | int `0..7` or empty | Host-to-device SCL clock bit index (required iff `save_kind == i2c_eeprom`).
//! `lane` | `Odd` \ | `Even` \ | `Both` \ | empty | Wired data bus lane; required iff `save_kind` ∈ {`sram`, `fram`, `parallel_eeprom`}; empty otherwise.
//! `save_start` | `0x\[0-9A-F\]{6}` or empty | Inclusive start byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise).
//! `save_end` | `0x\[0-9A-F\]{6}` or empty | Inclusive end byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise).
//! `save_size_bytes` | unsigned int or empty | Physical save capacity in bytes (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `spi_eeprom`, `flash`; empty otherwise).
//! `retained` | `true` \ | `false` \ | empty | Non-volatile retention flag (required whenever a save device is specified; empty for `none`, `from_top_cart`, `unknown`).
//! `jcart` | `true` \ | `false` | Whether Codemasters J-Cart extra controller ports are fitted. Always populated.
//! `confidence` | `hw-measured` \ | `official` \ | `consensus` \ | `single-source` \ | `unknown` | Evidence confidence per CLEAN-ROOM.md.
//! `source_keys` | `;`-delimited keys | Reference keys from §7 (reusing crates/top-cart/src/lib.rs keys verbatim where the source is the same).
//! `inferred` | `true` \ | `false` | `true` when the board/chip assignment on this row is inferred from a sibling revision or regional release rather than directly named or physically measured for this exact dump; `false` otherwise.
//! `notes` | string | Free-text provenance, PCB model, companion-chip SHA-1, and open-unknown links (`U-0161`, `U-0162`, `U-0168`, `U-0263`, `U-0018`). Contains no `\ | ` alternatives and no copied third-party code identifiers.
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **CSV schema.**
//!
//! board-profiles.csv is RFC 4180 UTF-8 CSV with a single
//! header row and **one normalized ROM image per row**. Every column is strongly
//! typed so `top-cart` can deserialize rows directly into a `BoardProfileRow`
//! without parsing prose:
//!
//!
//!```text
//! Column | Type / domain | Rules & semantics
//! `sha1` | `^\[0-9A-F\]{40}$` | SHA-1 of the single normalized ROM image. Never `+`-joined; multi-chip boards are split into one row per ROM chip.
//! `crc32` | `^\[0-9A-F\]{8}$` | CRC32 of the same single normalized ROM image. Never `+`-joined.
//! `title` | string | Human-readable title (with chip suffix for split multi-chip boards).
//! `region` | string | Release region string (e.g. `USA`, `Europe`, `USA, Europe`, `World`, `Japan`).
//! `revision` | string | Revision / printing identifier (e.g. `Rev 0`, `Rev 1`, `Reprint A`).
//! `serial` | string | Cartridge product serial (e.g. `T-081326-00`, `MK-1079-00`).
//! `rom_size_bytes` | unsigned int | Byte length of this individual normalized ROM image.
//! `role` | `exception` \ | `reference` \ | `unresolved` | `exception`: concrete board assignment with a known mapper (**at most one** `exception` row per `sha1`). `unresolved`: known exception whose hardware is disputed or incomplete; leaves selection to the normal header rules (**zero** `exception` rows may share a `sha1` with an `unresolved` row). `reference`: informational row (competing source claim in a `disagreement_group`, or an individual chip of a multi-chip board); never auto-selected alone.
//! `disagreement_group` | empty or `DG-<id>` | Empty when sources agree. When sources disagree on a structured field, **no `A \ | B` values are written**; instead, one row per source claim is emitted sharing the same `disagreement_group` id (≥ 2 rows per group).
//! `mapper` | `Linear` \ | `Svp` \ | `LockOn` \ | `PierSolar` \ | `Codemasters2In1` \ | `Flatmap64` \ | `Ssf` \ | `MegaSdSsf2` \ | `MegaSdWritable` \ | `MegaNet` \ | `Xband` | Target `top_cart::Mapper` variant. `MegaNet` is the Tec Toy modem cartridge (meganet.md). See XBAND for the hash-only headerless exception and switched SRAM aperture.
//! `save_kind` | `none` \ | `sram` \ | `fram` \ | `parallel_eeprom` \ | `i2c_eeprom` \ | `spi_eeprom` \ | `flash` \ | `from_top_cart` \ | `unknown` | Save device class. `unknown` is permitted **only** when `role == unresolved`. `spi_eeprom` denotes the 512 Kbit-class SPI EEPROM built into `Mapper::PierSolar` (\[22\], \[23\]). `from_top_cart` denotes `Mapper::LockOn` inheriting the upper cart's save profile.
//! `save_chip` | structured part id or empty | Concrete chip identifier (`X24c01`, `X24c02`, `At24c02`, `At24c04`, `At24c08`, `At24c16`, `C24c65`, `24C64`, `KM28C16-15`, `KM28C16-20`, `2Kx8_parallel_eeprom`, `FM1208S`, `8Kx8_sram`, `25xxx_512kbit`). Empty when `save_kind` is `none`, `from_top_cart`, or `unknown`.
//! `wiring` | `Sega` \ | `Ea` \ | `Acclaim16` \ | `Acclaim32` \ | `Codemasters` \ | empty | Required iff `save_kind == i2c_eeprom`; empty otherwise.
//! `sda_in_bit` | int `0..7` or empty | Host-to-device SDA data bit index (required iff `save_kind == i2c_eeprom`).
//! `sda_out_bit` | int `0..7` or empty | Device-to-host SDA data bit index (required iff `save_kind == i2c_eeprom`; distinct from `sda_in_bit` on `Acclaim16` and `Codemasters`).
//! `scl_bit` | int `0..7` or empty | Host-to-device SCL clock bit index (required iff `save_kind == i2c_eeprom`).
//! `lane` | `Odd` \ | `Even` \ | `Both` \ | empty | Wired data bus lane; required iff `save_kind` ∈ {`sram`, `fram`, `parallel_eeprom`}; empty otherwise.
//! `save_start` | `0x\[0-9A-F\]{6}` or empty | Inclusive start byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise).
//! `save_end` | `0x\[0-9A-F\]{6}` or empty | Inclusive end byte address of parallel save aperture or I²C port range (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `flash`; empty otherwise).
//! `save_size_bytes` | unsigned int or empty | Physical save capacity in bytes (required for `sram`, `fram`, `parallel_eeprom`, `i2c_eeprom`, `spi_eeprom`, `flash`; empty otherwise).
//! `retained` | `true` \ | `false` \ | empty | Non-volatile retention flag (required whenever a save device is specified; empty for `none`, `from_top_cart`, `unknown`).
//! `jcart` | `true` \ | `false` | Whether Codemasters J-Cart extra controller ports are fitted. Always populated.
//! `confidence` | `hw-measured` \ | `official` \ | `consensus` \ | `single-source` \ | `unknown` | Evidence confidence per CLEAN-ROOM.md.
//! `source_keys` | `;`-delimited keys | Reference keys from §7 (reusing crates/top-cart/src/lib.rs keys verbatim where the source is the same).
//! `inferred` | `true` \ | `false` | `true` when the board/chip assignment on this row is inferred from a sibling revision or regional release rather than directly named or physically measured for this exact dump; `false` otherwise.
//! `notes` | string | Free-text provenance, PCB model, companion-chip SHA-1, and open-unknown links (`U-0161`, `U-0162`, `U-0168`, `U-0263`, `U-0018`). Contains no `\ | ` alternatives and no copied third-party code identifiers.
//!```
//!
//! For `i2c_eeprom` rows, `wiring` is authoritative: the existing `top_cart::Wiring`
//! variant fixes the whole decode (which bytes carry each line, mirrors, and bit
//! positions). `sda_in_bit`, `sda_out_bit` and `scl_bit` are a documentary
//! cross-check and must equal the bit assignment crates/top-cart/src/lib.rs
//! gives for that wiring (a mismatch is a CSV error for a loader test to catch);
//! they cannot say which byte carries each line on `Acclaim32` or `Codemasters`,
//! so a decode is never built from them. `save_start`/`save_end` on these rows
//! record the declared port, not the decoded aperture. On `role=exception` rows,
//! `save_chip` for `i2c_eeprom` is always a `top_cart::Part` variant name
//! (`X24c01` … `C24c65`); other `save_chip` values (`24C64`, `FM1208S`,
//! `KM28C16-15`, `8Kx8_sram`, …) are documentary and map to no type.
//!
//! For parallel saves (`sram`, `fram`, `parallel_eeprom`), `ParallelSave::gate`
//! follows crates/top-cart/src/lib.rs D9 (`SaveGate::Standard { protect_wired: true }`)
//! unless a verified PCB profile under [U-0161]
//! establishes `SaveGate::Always`. The `parallel_eeprom` boards are that case: their
//! only logic is a 7400, which leaves no latch for `$A130F1`. For `i2c_eeprom` rows, `Eeprom::straps` defaults
//! to `0` pending physical strap confirmation ([U-0162]).
//!
//!
//! 2. **Selection order and provenance.**
//!
//! Resolution order:
//!
//! 1. **Explicit board metadata** → `Provenance::Explicit`
//! 2. **Verified revision profile** → `Provenance::Revision`
//! 3. **Exception table lookup in board-profiles.csv** by
//!    normalized image SHA-1:
//!    - If a unique `role=exception` row matches → select that board
//!      (`Provenance::Exception`).
//!    - `role=unresolved` and `role=reference` rows leave selection to the same header
//!      rules used for an absent image. An unresolved match can mark the resulting
//!      board as unverified. It has no effect on mapping, saves or state identity.
//! 4. **Header default and size fallback** (§6.2) → `Provenance::HeaderDefault(rule_id)`,
//!    `Provenance::PlainLinear`, or `Provenance::Unverified(Some(WideSsfCompatibility))`
//!    for the bounded wide-SSF compatibility fallback. The desktop shows the board's provenance,
//!    including the unverified status and the saves-disabled fallback.
//! 5. **Fallback** → `Selection::NeedsProfile`. The explained result identifies
//!    the missing mapping, with a known-unresolved reason when the catalog has
//!    an unresolved row and the header rules already require a profile.
//!
//! **Capacity errors.** An image that exceeds its inferred mapper's capacity
//! returns `Selection::NeedsProfile`. An image that exceeds the capacity of an
//! explicit, revision or exception board returns `Selection::ImageTooLarge`.
//!
//!
//! 3. **Runtime evidence and the I²C disambiguation negative result.**
//!
//! **4.1 What cited public documentation describes**
//!
//! Only two runtime mechanisms appear in the inspected documentation:
//!
//! 1. **Legacy emulator write-watch for SSF (\[36\], `single-source`):** Plutiedev's
//!    *Beyond 4MB* guide notes that older emulators (citing Kega Fusion)
//!    auto-detect standard SSF banking when a running game writes to the bank
//!    registers (`$A130F3–$A130FF`). This is an emulator compatibility heuristic,
//!    not hardware behaviour.
//! 2. **Guest-side startup detection in `SSF-FS` (\[29\], `official`):** Krikzz's
//!    `SSF-FS` README documents that a guest program using the SSF-FS interface
//!    automatically detects at initialization whether it is running on a Mega
//!    `EverDrive` PRO (selecting SD-backed bank caching and Extended-SSF bank-31
//!    backup RAM), an older Mega `EverDrive` (selecting regular bank switching with
//!    Extended-SSF bank-31 backup RAM), or an emulator (selecting regular SSF bank
//!    switching and `$A130F1` bit-0 / `$200000` backup RAM). This is the **guest
//!    program probing the cartridge**, not the loader probing the guest.
//!
//! **4.2 Runtime I²C EEPROM wiring disambiguation — negative result**
//!
//! **Nothing found.** None of the inspected hardware, flash-cart, PCB, or devkit
//! documents describe disambiguating I²C EEPROM wiring (Sega vs EA vs Acclaim16 vs
//! Acclaim32 vs Codemasters) or chip addressing mode (Mode 1 vs Mode 2 vs Mode 3)
//! at runtime from observed bus activity.
//!
//! Sources explicitly inspected for runtime I²C disambiguation:
//! - Eke-Eke, *Serial EEPROM emulation* v1 (\[27\], July 2007) and *Serial EEPROMs
//!   in Sega Genesis / Mega Drive cartridges* v2 (\[28\], 2010-09-30) — static
//!   per-game tables.
//! - `RetroShock` physical PCB preservation XML & board index (\[25\]).
//! - Krikzz Mega `EverDrive` PRO manual (\[16\]), Extended-SSF documentation (\[14\],
//!   \[15\]), `SSF-FS` README (\[29\]), and official PRO/X firmware changelogs
//!   (\[30\]) — selects the save/EEPROM configuration statically before game launch
//!   via header, internal title database, and the manual "Rom Configuration"
//!   override menu (`MEGAOS-V4.20`).
//! - Terraonion `MegaSD_DEV_Manual.pdf` Rev. 2 (\[18\]), `MegaSD_user_manual.pdf`
//!   (\[31\]), and product page (\[17\]).
//! - Plutiedev (\[4\], \[36\]), SGDK flash-save README (\[34\]), Flatmap64 README
//!   (\[35\]), and Black Falcon Games (\[37\]).
//!
//! Because physical cartridge boards are fixed hardware, inferring EEPROM wiring
//! or chip size at runtime from bus writes would be an **emulator heuristic rather
//! than hardware behaviour** — every documented flash-cart chooses the EEPROM
//! profile before boot. Per CLEAN-ROOM.md and
//! HACKS.md, no runtime I²C detection heuristic is
//! specified here; if any bus-activity inference heuristic were ever introduced,
//! it would have to be registered in `docs/hacks/REGISTRY.toml` (tracked as open
//! in [U-0018]).
//!
//!
//!
//! 4. **Known-exceptions scope and Turma da Mônica provenance.**
//!
//! The machine-readable table lives at
//! **docs/specs/md/board-profiles.csv** (schema in §1.1). It
//! is strictly limited to:
//!
//! 1. Shipped titles whose physical board **differs from the loader default** for
//!    its header declaration (header collisions, parallel EEPROM, FRAM, J-Cart,
//!    SVP, Lock-On, 2-in-1 reset switch, `T-5740`);
//! 2. Shipped titles whose header declaration is **missing or wrong** (`header KO`
//!    EEPROM titles and bad/missing `RA` SRAM titles); and
//! 3. Competing source claims (`role=reference` or `role=unresolved` rows sharing a
//!    `disagreement_group` id) and companion chips of multi-chip boards.
//!
//! Titles that work cleanly under the §2–§3 loader defaults — including *Wonder
//! Boy in Monster World*, *Wonder Boy V*, *Turma da Mônica na Terra dos Monstros*,
//! *Rockman: Mega World*, *Evander Holyfield*, *Greatest Heavyweights*, *Mega Man:
//! The Wily Wars*, *Dodge Danpei*, *Ninja Burai Densetsu*, and *Super Street
//! Fighter II* — are **intentionally omitted** from `board-profiles.csv`. Two
//! 32X-mode EEPROM titles (*NFL Quarterback Club (32X)* and *NBA Jam: Tournament
//! Edition (32X)*) are noted in `known-bugs.md` (\[3\]) and tracked under 32X save
//! access ([U-0262]) rather than
//! this Mega Drive table.
//!
//! **5.1 *Turma da Mônica na Terra dos Monstros (Brazil)* provenance**
//!
//! - **Identity (\[40\]):** Tectoy release (1994), 1 MiB (`1,048,576` bytes),
//!   product code `GM G-4060  -00`, header save declaration `RA E8 40
//!   $200001–$200001` (verified from corpus image header), CRC32 `F8288DE1`,
//!   SHA-1 `80FC2A6A6B8B943F781598094F3B5A5FE4F05EDE`.
//! - **Cited evidence (\[30\], `single-source`):** Krikzz's official Mega `EverDrive`
//!   PRO `MEGAOS-V4.20` (2024-02-27) changelog states: *"7) EEPROM save type
//!   assigned for 'Turma da Monica na Terra dos Monstros'"*.
//! - **Why no CSV row is needed:** No physical Tectoy cartridge PCB photograph or
//!   IC teardown was found in `RetroShock` (\[25\]), Black Falcon Games (\[37\]), or the
//!   other inspected sources; equivalence with Sega `171-6111A` / `Part::X24c01` /
//!   `Wiring::Sega` (confirmed by `RetroShock` `wboymw` for *Wonder Boy in Monster
//!   World*, `G-4060-00`) is inferred from the shared Westone codebase, `G-4060-00`
//!   serial, `RA E8 40 $200001–$200001` header, and `MEGAOS-V4.20`. Because the
//!   §2.1 default for exact `RA E8 40 $200001–$200001` already selects
//!   `Part::X24c01` / `Wiring::Sega`, *Turma da Mônica* is handled automatically
//!   without an exception row.
//!
//!
//! 5. **Missing top-cart types.**
//!
//! Only three new board/save types are required by this specification and
//! board-profiles.csv:
//!
//!
//!```text
//! Missing `top-cart` type | Hardware requiring it | Citations
//! `Mapper::Flatmap64` | `doragasu` Flatmap64 — 8 MiB flat linear (`$000000–$7FFFFF` via `A22` tied to `#CART`) | \[35\], \[34\] (`official`)
//! `ParallelKind::ParallelEeprom` | Accolade `ACSGEE1191 REV A` boards (*Summer Challenge* `KM28C16-15`, *Winter Challenge* `KM28C16-20`, *Jack Nicklaus' Power Challenge Golf*) — 2 KiB × 8 parallel EEPROM, battery-less; built in `eeprom::parallel` | \[25\], \[37\] (`hw-measured`)
//! `Mapper::Codemasters2In1` | Codemasters `SR16V7-2` (*2 Games on One Cart*: *Fantastic Dizzy* 512 KiB + *Cosmic Spacehead* Rev 1 1 MiB) — 7400 + 7474 reset-triggered ROM `/CE` toggle (paired board only); built in `reset_pair` | \[25\] (`hw-measured`)
//!```
//!
//! Explicitly **not** missing / **not** to build:
//! - `Mapper::Map10M`: no loader selection rule reaches it; out of scope (§3.1).
//! - `Save::SpiEeprom95320`: `Mapper::PierSolar` already models the 512 Kbit-class
//!   (64 KiB) 25-series SPI EEPROM per crates/top-cart/src/lib.rs (\[22\], \[23\];
//!   §2.4).
//!
//!
//! 6. **Source disagreements recorded as separate rows.**
//!
//! Where primary sources disagree on chip size, addressing mode, or PCB
//! configuration, **no value is averaged or discarded** — every variant is emitted
//! as its own row sharing a `disagreement_group` id in
//! board-profiles.csv:
//!
//! 1. ***NBA Jam: Tournament Edition* (`DG-NBAJAMTE`, `670125 REV 2`):** `RetroShock`
//!    physical PCB (`nbajamte`, \[25\], `hw-measured`) and GPGX (\[9\]) specify
//!    **512 × 8 (`At24c04`, `role=exception`)**; Eke-Eke v1/v2 (\[27\], \[28\]) and
//!    jgenesis (\[10\]) specify **256 × 8 (`X24c02`, `role=reference`)**.
//! 2. ***College Slam* (`DG-COLLSLAM`, `670127 REV 1`):** `RetroShock`'s physical
//!    `670127 REV 1` inspection (`collslam`, \[25\], `hw-measured`) records
//!    **`256 × 8` (`X24c02`, `role=reference`)**. BlastEm (\[42\]), GPGX (\[43\])
//!    and ares (\[44\]) agree on **`24C65` (8 KiB Mode 3, `role=exception`)**, and
//!    Eke-Eke v1/v2 (\[27\], \[28\]) list the same size and mode as `24C64`. Mode 2
//!    and Mode 3 are wire-incompatible, so the program works with only one of them
//!    (tracked in [U-0162]).
//! 3. ***Frank Thomas Big Hurt Baseball* (`DG-FRANKTHOMAS`) & *Brian Lara Cricket
//!    '96* / *Shane Warne Cricket* (`DG-BLARA96-0`, `DG-BLARA96-1`, `DG-SWARNE`):**
//!    GPGX (\[9\]) models Microchip **`24C65` (8 KiB Mode 3, `role=exception`)**;
//!    Eke-Eke v1/v2 (\[27\], \[28\]) list **`24C64` (8 KiB Mode 3, `role=reference`)**
//!    (tracked in [U-0162]).
//! 4. ***Brian Lara Cricket (1995)* (`DG-BLARA95-EU`, `DG-BLARA95-AU`):** Eke-Eke
//!    v2 (\[28\]) specifies **`X24C01` (128 B Mode 1, `role=reference`)**; BlastEm
//!    (\[42\]), GPGX (\[43\]) and, for the European image, ares (\[44\]) specify
//!    **`24C08` (1 KiB Mode 2, `role=exception`)** (tracked in [U-0162]).
//! 5. ***Micro Machines 2: Turbo Tournament* (`DG-MICROMC2`):** Eke-Eke v1/v2
//!    (\[27\], \[28\]) and jgenesis (\[10\]) specify **`24C08` (1 KiB, blank init `$FF`,
//!    J-Cart)**; BlastEm (\[42\]), GPGX (\[43\]) and ares (\[44\]) specify **`24C16`
//!    (2 KiB, J-Cart, `role=exception`)**; `RetroShock` (`micromc2`, \[25\]) lists PCB
//!    `SR16V4-1` with Mask ROM only (no J-Cart/EEPROM) for the same ROM SHA-1. The
//!    other two rows carry `role=reference` (tracked in [U-0162]).
//! 6. ***Blockbuster World Video Game Championship II (USA)*:** Eke-Eke v1 (2007,
//!    \[27\]) listed Acclaim Type #2 `24C02`; Eke-Eke v2 (2010-09-30, \[28\]) removed
//!    it; Black Falcon Games (\[37\]) marks it **unconfirmed (possibly battery
//!    SRAM)**. BlastEm (\[42\]), GPGX (\[43\]) and ares (\[44\]) agree on **`24C04`
//!    with the Acclaim Type #2 wiring (`role=exception`)** ([U-0018]).
//! 7. **Electronic Arts EEPROM bus decode (`PWA P10003/P10004`):** Eke-Eke
//!    (\[27\]/\[28\]) and GPGX (\[9\]) decode odd byte `$200001` D7/D6; jgenesis (\[10\])
//!    decodes `$200000` (already recorded in crates/top-cart/src/lib.rs D4 and
//!    tracked in [U-0162]).
//! 8. ***Sonic the Hedgehog 3* (`DG-SONIC3-EU`, `DG-SONIC3-US`, `DG-SONIC3-JP`,
//!    `171-6658A`, Ramtron `FM1208S`):** `RetroShock` physical PCB (`sonic3`, \[25\])
//!    and the Ramtron `FM1208S` datasheet (\[26\]) confirm **512 × 8-bit (4 Kbit,
//!    `role=exception`)**, whereas `crates/top-cart/src/lib.rs` \[24\] reported **2 KiB × 8-bit
//!    (`role=reference`)** (tracked in [U-0161]).
//! 9. ***Rockman: Mega World (Japan)* (omitted from CSV):** \[27\]/\[28\] and \[30\]
//!    (`MEGAOS-V4.11`) note that both a serial-EEPROM printing and a
//!    traditional-SRAM printing exist, while the 2026-11-14 No-Intro DAT (\[40\])
//!    lists only one dump (`SHA-1 A435AC53…`), whose header carries `RA E8 40
//!    $200001–$200001` and is therefore already handled by the §2.1 default.
//!
//!
//!
//! 7. **Rows taken from the reference emulators.**
//!
//! `CLEAN-ROOM.md` makes the behaviour that accurate emulators share the contract,
//! and takes the reference emulator (BlastEm for this system) where they differ.
//! The rows with the source key `BE` follow that rule. No board of theirs was
//! inspected with the same result, so a hardware record can still replace them.
//!
//! - Five parallel-SRAM rows carry the size that BlastEm (\[42\]) and ares (\[44\])
//!   agree on, and *Buck Rogers* has all three. GPGX (\[43\]) gives the other five
//!   its general 64 KiB overlay, which says nothing about the chip.
//! - BlastEm repeats these RAMs through `$200000–$3FFFFF`. The rows decode one copy
//!   from `$200001`, like the inspected `PWA P10002` board ([U-0161]).
//! - *PGA Tour Golf*, *Super Hydlide*, *FIFA Soccer 95 (Korea)* and *Psy-O-Blade*
//!   stay `unresolved`: BlastEm has no entry for them, and at most one of the others
//!   gives a size or they disagree.
//!
//!
//! 8. ***Pier Solar* (`T-5740`).**
//!
//! `PicoDrive` (\[21\]), GPGX (\[45\]) and MAME (\[46\]) all show the first 32 KiB of
//! the image as the boot slice, so the five rows select
//! `Mapper::PierSolar { boot_offset: 0 }`. None of them tells the releases apart.
//! `BlastEm` and ares do not model this board.
//!
//! The EEPROM is part of the mapper. Its 64 KiB size with 128-byte pages is
//! `single-source`: `PicoDrive` and GPGX share that code, and MAME names an `M95320`
//! (4 KiB, 32-byte pages) instead ([U-0168]).
//!
//!
//! 9. **Required tests.**
//!
//! - One synthetic header test per rule in §6.2 (rules 1–5).
//! - Boundary length tests at exactly `4 MiB`, `8 MiB`, `16 MiB`, and `32 MiB`,
//!   plus `+1` byte past each (`4 MiB + 1`, `8 MiB + 1`, `16 MiB + 1`,
//!   `32 MiB + 1`).
//! - CSV loader tests verifying schema parsing, unique `role=exception` lookup,
//!   `role=unresolved` matching the no-table header decision, and `role=reference`
//!   non-selection.
//!
//!
//!
//! # Known unknowns
//!
//! - [U-0018] — generic loader-policy fallback and unresolved hardware.
//! - [U-0161] — SRAM/FRAM capacity and aperture disputes.
//! - [U-0162] — per-title EEPROM chip/wiring disputes.
//! - [U-0168] — Pier Solar SPI part and protection handshake.
//! - [U-0263] — T-5740 SPI wiring.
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
//! 42. Save hardware by serial number (source key `BE`) | ref: BlastEm@3d3f23d70170:rom.db, romdb.c:1507–1545 | `single-source` alone, `consensus` where 43 or 44 agrees
//!
//! 43. Save hardware by serial number (source key `I1`, read again at this revision) | ref: Genesis-Plus-GX@6f6d34f4:core/cart_hw/eeprom_i2c.c:139–150, 748–888, `sram.c`:94–256 | as 42
//!
//! 44. Save hardware by image hash (source key `AR`) | ref: ares@99a40a48:mia/medium/mega-drive.cpp:329–395, 684–870 | as 42. Its entries were matched to our rows by title, not by hash
//!
//! 45. T-5740 selection, boot mirror and banks | ref: Genesis-Plus-GX@6f6d34f4:core/cart_hw/md_cart.c:577–590, 1595–1671 | `consensus` with 21 and 46 for the boot slice and the bank windows
//!
//! 46. T-5740 boards (source key `MA`) | ref: MAME@43299ee9:src/devices/bus/megadrive/cart/t5740.cpp:47–88, `stm95.cpp`:44–101 | as 45; `single-source` for the `M95320`
//!
//! [U-0018]: archived source
//! [U-0161]: archived source
//! [U-0162]: archived source
//! [U-0168]: archived source
//! [U-0263]: archived source

use sha1::{Digest, Sha1};

use crate::board::ProfileMatch;
use crate::lock_on::{Chip, Chips};

use crate::{
    Board, Eeprom, Image, Lane, Mapper, ParallelKind, ParallelSave, Part, Provenance, Save,
    SaveGate, Wiring,
};

#[derive(Clone, Copy)]
enum ProfileSave {
    None,
    Serial(Part, Wiring),
    Parallel(ParallelSave),
}

#[derive(Clone, Copy)]
struct Profile {
    mapper: Mapper,
    save: ProfileSave,
    jcart: bool,
}

struct BoardProfileRow {
    sha1: [u8; 20],
    bytes: u32,
    profile: Option<Profile>,
}

#[allow(clippy::unreadable_literal)] // Generated from the documented CSV.
const ROWS: &[BoardProfileRow] = include!(concat!(env!("OUT_DIR"), "/board_profiles.rs"));

/// The two ROM chips of the lock-on board, from its `reference` rows.
pub(super) const LOCK_ON: Chips = include!(concat!(env!("OUT_DIR"), "/lock_on.rs"));

pub(super) fn lookup(image: &Image, ticks_per_ms: u32) -> ProfileMatch {
    lookup_in(ROWS, image, ticks_per_ms)
}

#[cfg(feature = "identify")]
pub(super) fn headerless_xband(bytes: &[u8]) -> bool {
    find(ROWS, Sha1::digest(bytes).into()).is_some_and(|row| {
        row.bytes as usize == bytes.len()
            && row
                .profile
                .is_some_and(|profile| profile.mapper == Mapper::Xband)
    })
}

fn lookup_in(rows: &[BoardProfileRow], image: &Image, ticks_per_ms: u32) -> ProfileMatch {
    let len = image.bytes().len();
    if !rows.iter().any(|row| row.bytes as usize == len) {
        return ProfileMatch::None;
    }
    let sha1 = <[u8; 20]>::from(Sha1::digest(image.bytes()));
    let Some(row) = find(rows, sha1).filter(|row| row.bytes as usize == len) else {
        return ProfileMatch::None;
    };
    let Some(profile) = row.profile else {
        return ProfileMatch::Unresolved;
    };
    ProfileMatch::Exception(profile.board(ticks_per_ms))
}

impl Profile {
    fn board(self, ticks_per_ms: u32) -> Board {
        let save = match self.save {
            ProfileSave::None => Save::None,
            ProfileSave::Serial(part, wiring) => {
                Save::Eeprom(Eeprom::new(part, wiring, 0, ticks_per_ms))
            }
            ProfileSave::Parallel(save) => Save::Parallel(save),
        };
        Board {
            mapper: self.mapper,
            save,
            jcart: self.jcart,
            provenance: Provenance::Exception,
            ..Board::linear(ticks_per_ms)
        }
    }
}

fn find(rows: &[BoardProfileRow], sha1: [u8; 20]) -> Option<&BoardProfileRow> {
    rows.binary_search_by_key(&sha1, |row| row.sha1)
        .ok()
        .map(|index| &rows[index])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, HeaderRule, ProfileReason, SelectionError};

    #[test]
    fn embedded_table_distinguishes_exceptions_disputes_and_references() {
        assert!(ROWS.windows(2).all(|rows| rows[0].sha1 < rows[1].sha1));
        // Hash identifiers from board-profiles.csv. The tests use no dumps.
        let nba_jam = [
            0x99, 0xc5, 0xbc, 0x57, 0xfd, 0xea, 0x7f, 0x9d, 0xf0, 0xcd, 0x8d, 0xec, 0x54, 0x16,
            0x0b, 0x16, 0x23, 0x42, 0x34, 0x4d,
        ];
        let college_slam = [
            0x0d, 0xbb, 0xe7, 0x40, 0xb1, 0x40, 0x77, 0xfe, 0x86, 0x48, 0x95, 0x5f, 0x7e, 0x17,
            0x96, 0x5e, 0xa2, 0x5f, 0x38, 0x2a,
        ];
        let fantastic_dizzy_chip = [
            0xb3, 0x20, 0x17, 0x4d, 0x3b, 0x43, 0xf3, 0x0b, 0x47, 0x78, 0x18, 0xa2, 0x7b, 0x4d,
            0xa3, 0x04, 0x62, 0xa5, 0x20, 0x03,
        ];
        assert!(matches!(
            find(ROWS, nba_jam).unwrap().profile,
            Some(Profile {
                save: ProfileSave::Serial(Part::X24c02, Wiring::Acclaim16),
                ..
            })
        ));
        assert!(matches!(
            find(ROWS, college_slam).unwrap().profile,
            Some(Profile {
                save: ProfileSave::Serial(Part::C24c65, Wiring::Acclaim32),
                jcart: false,
                ..
            })
        ));
        let pga_tour_golf = [
            0x73, 0x93, 0x5b, 0xfb, 0xdf, 0x63, 0xd3, 0x40, 0x02, 0x84, 0xa1, 0x6e, 0x46, 0x42,
            0x86, 0xb7, 0x63, 0x09, 0x64, 0xaa,
        ];
        assert!(find(ROWS, pga_tour_golf).unwrap().profile.is_none());
        assert!(find(ROWS, fantastic_dizzy_chip).is_none());
        // Re-check R2 on prior discussion: two-chip boards come only from explicit or
        // revision profiles; their CSV chip rows stay `reference`, and the build
        // script skips paired mappers whatever role a row carries.
        let sonic_knuckles_base = [
            0x88, 0xd6, 0x49, 0x9d, 0x87, 0x4d, 0xcb, 0x57, 0x21, 0xff, 0x58, 0xd7, 0x6f, 0xe1,
            0xb9, 0xaf, 0x81, 0x11, 0x92, 0xe3,
        ];
        assert!(find(ROWS, sonic_knuckles_base).is_none());
        assert!(ROWS.iter().all(|row| {
            row.profile
                .is_none_or(|profile| !matches!(profile.mapper, Mapper::LockOn { .. }))
        }));
    }

    // consensus (BlastEm and ares, see the module header): the sizes. The first
    // four bytes of a hash identify the row.
    #[test]
    fn reference_emulator_rows_select_their_saves() {
        let board = |prefix: u32| {
            let mut rows = ROWS
                .iter()
                .filter(|row| row.sha1[..4] == prefix.to_be_bytes());
            let board = rows.next().unwrap().profile.unwrap().board(1000);
            assert!(rows.next().is_none());
            assert_eq!(board.mapper, Mapper::Linear);
            assert_eq!(board.provenance, Provenance::Exception);
            board
        };
        for (prefix, bytes) in [
            (0x89c3_9f00, 0x2000),
            (0x8881_2ae4, 0x8000),
            (0x52e7_ade2, 0x8000),
            (0x6771_e9b6, 0x8000),
            (0x761e_0903, 0x4000),
            (0x89b9_8867, 0x2000),
        ] {
            assert_eq!(
                board(prefix).save,
                Save::Parallel(ParallelSave {
                    kind: ParallelKind::Sram,
                    start: 0x20_0001,
                    end: 0x20_0000 + 2 * bytes - 1,
                    bytes,
                    lane: Lane::Odd,
                    retained: true,
                    gate: SaveGate::Standard {
                        protect_wired: true,
                    },
                    other_lane_rom: true,
                })
            );
        }
        for (prefix, part, wiring, jcart) in [
            (0x1a06_213a, Part::At24c04, Wiring::Acclaim32, false),
            (0x0f4b_ec98, Part::At24c08, Wiring::Codemasters, false),
            (0x032e_b1a1, Part::At24c08, Wiring::Codemasters, false),
            (0xab29_077a, Part::At24c16, Wiring::Codemasters, true),
        ] {
            let board = board(prefix);
            assert_eq!(board.save, Save::Eeprom(Eeprom::new(part, wiring, 0, 1000)));
            assert_eq!(board.jcart, jcart);
        }
    }

    // consensus (PicoDrive, Genesis Plus GX and MAME, see the module header).
    #[test]
    fn pier_solar_releases_start_from_the_first_slice() {
        // Full normalized SHA-1s, including Reprint A from the compatibility sweep.
        for sha1 in [
            [
                0x09, 0x90, 0xe7, 0xdd, 0x11, 0x6d, 0xab, 0x35, 0xca, 0x37, 0x20, 0x18, 0x3c, 0xc9,
                0x91, 0x4c, 0x4b, 0xcc, 0x44, 0x6a,
            ],
            [
                0x78, 0x15, 0xbd, 0xa3, 0xbf, 0x03, 0x61, 0x41, 0xac, 0x8b, 0xac, 0xda, 0x09, 0xec,
                0x91, 0x52, 0xdf, 0x60, 0x5b, 0x83,
            ],
            [
                0x59, 0xf7, 0x55, 0x77, 0x25, 0xa7, 0x40, 0x32, 0x2f, 0xa9, 0x24, 0x02, 0xe1, 0x3c,
                0x98, 0x82, 0x3f, 0x79, 0x5a, 0xa9,
            ],
            [
                0x2e, 0x2b, 0x03, 0xcd, 0xf5, 0x86, 0x62, 0xb4, 0x50, 0xac, 0x09, 0xe9, 0x88, 0x3d,
                0x57, 0x67, 0xce, 0x2b, 0xe3, 0x50,
            ],
            [
                0x2e, 0x77, 0x10, 0xb1, 0x95, 0x65, 0x14, 0xc2, 0x7b, 0xe2, 0x4d, 0xb0, 0x00, 0xe6,
                0x0d, 0x3c, 0x3a, 0x1d, 0xc2, 0xd8,
            ],
        ] {
            let row = find(ROWS, sha1).unwrap();
            assert_eq!(row.bytes, 0x80_0000);
            let board = row.profile.unwrap().board(1000);
            assert_eq!(board.mapper, Mapper::PierSolar { boot_offset: 0 });
            // The mapper contains the EEPROM.
            assert_eq!(board.save, Save::None);
            assert_eq!(board.provenance, Provenance::Exception);
        }
    }

    #[test]
    fn xband_profile_selects_two_lane_retained_sram() {
        let sha1 = [
            0xf4, 0xd9, 0xc4, 0xe2, 0xb0, 0x9f, 0x1c, 0xb9, 0xba, 0x91, 0x37, 0xb5, 0xcd, 0xc4,
            0xf5, 0xe9, 0x2d, 0x8d, 0x8b, 0xd6,
        ];
        let row = find(ROWS, sha1).unwrap();
        let board = row.profile.unwrap().board(1000);
        assert_eq!(row.bytes, 0x8_0000);
        assert_eq!(board.mapper, Mapper::Xband);
        assert!(matches!(
            board.save,
            Save::Parallel(ParallelSave {
                kind: ParallelKind::Sram,
                start: 0x20_0000,
                end: 0x20_ffff,
                bytes: 0x1_0000,
                lane: Lane::Both,
                retained: true,
                gate: SaveGate::Always,
                ..
            })
        ));
    }

    #[test]
    fn mega_net_hash_selects_the_modem_board() {
        // Mega Net (Brazil) (Program), 256 KiB. A hash identifier only.
        let sha1 = [
            0x79, 0x69, 0xfe, 0x1b, 0x43, 0xd2, 0x9b, 0x65, 0xa1, 0xe2, 0x4e, 0x11, 0x8f, 0x4a,
            0x6f, 0xea, 0x27, 0x43, 0x7e, 0x9c,
        ];
        let row = find(ROWS, sha1).unwrap();
        assert_eq!(row.bytes, 0x4_0000);
        let board = row.profile.unwrap().board(1000);
        assert_eq!(board.mapper, Mapper::MegaNet);
        assert_eq!(board.save, Save::None);
        assert_eq!(board.provenance, Provenance::Exception);
    }

    #[test]
    fn accolade_exceptions_select_the_parallel_eeprom() {
        // Summer Challenge, Winter Challenge revisions 0 and 1, and
        // Jack Nicklaus' Power Challenge Golf. These are hash identifiers.
        for sha1 in [
            [
                0x28, 0xd1, 0x8b, 0xa3, 0xd2, 0xac, 0x3f, 0x8f, 0xec, 0xe0, 0xbf, 0x65, 0x2e, 0x87,
                0xd4, 0x91, 0xc5, 0x65, 0xb8, 0xdf,
            ],
            [
                0xd2, 0xaf, 0xa7, 0x82, 0xf8, 0xd0, 0x5a, 0xfc, 0x0c, 0x3a, 0x3d, 0x66, 0x84, 0xbd,
                0x49, 0x66, 0x03, 0x47, 0x05, 0xc6,
            ],
            [
                0x6c, 0x94, 0x8c, 0x98, 0xbb, 0xf5, 0x2b, 0x84, 0x9f, 0xfa, 0x19, 0x20, 0xe1, 0x27,
                0xc7, 0x4a, 0xe0, 0x4d, 0x75, 0xd1,
            ],
            [
                0x8d, 0x7e, 0xdf, 0xe8, 0x7d, 0xa7, 0x32, 0xec, 0xd9, 0x82, 0x0a, 0x6a, 0xfb, 0xb9,
                0xc5, 0x70, 0x0c, 0xce, 0x43, 0xb2,
            ],
        ] {
            let profile = find(ROWS, sha1).unwrap().profile.unwrap();
            let board = profile.board(1000);
            assert_eq!(board.mapper, Mapper::Linear);
            assert_eq!(
                board.save,
                Save::Parallel(ParallelSave {
                    kind: ParallelKind::ParallelEeprom,
                    start: 0x20_0001,
                    end: 0x20_0fff,
                    bytes: 2048,
                    lane: Lane::Odd,
                    retained: true,
                    gate: SaveGate::Always,
                    other_lane_rom: true,
                })
            );
            assert_eq!(board.provenance, Provenance::Exception);
        }
    }

    #[test]
    fn normalized_digest_lookup_respects_profile_precedence() {
        let mut raw = [0; 0x200];
        raw[0x1b0..0x1bc].copy_from_slice(b"RA\xe8\x40\x00\x20\x00\x01\x00\x20\x00\x01");
        let image = Image::load(&raw, Format::Raw).unwrap();
        let mut row = BoardProfileRow {
            sha1: Sha1::digest(raw).into(),
            bytes: 0x200,
            profile: Some(Profile {
                mapper: Mapper::Linear,
                save: ProfileSave::Serial(Part::X24c02, Wiring::Acclaim16),
                jcart: false,
            }),
        };
        let select = |row: &BoardProfileRow, explicit, revision| {
            Board::select_with_lookup(&image, 1000, explicit, revision, |image, ms| {
                lookup_in(core::slice::from_ref(row), image, ms)
            })
        };
        let Ok(board) = select(&row, None, None) else {
            panic!("exception board was not selected");
        };
        assert_eq!(board.provenance, Provenance::Exception);
        assert_eq!(
            board.save,
            Save::Eeprom(Eeprom::new(Part::X24c02, Wiring::Acclaim16, 0, 1000))
        );
        let linear = Board::linear(1000);
        let explicit = Some(linear);
        let revision = Some(Board {
            mapper: Mapper::Ssf,
            ..linear
        });
        assert!(
            matches!(select(&row, explicit, revision), Ok(board) if board.provenance == Provenance::Explicit && board.mapper == Mapper::Linear)
        );
        assert!(
            matches!(select(&row, None, revision), Ok(board) if board.provenance == Provenance::Revision && board.mapper == Mapper::Ssf)
        );

        row.sha1[0] ^= 1;
        assert!(
            matches!(select(&row, None, None), Ok(board) if board.provenance == Provenance::HeaderDefault(HeaderRule::SegaEeprom))
        );
    }
    #[test]
    fn unresolved_catalog_hash_selects_the_same_board_as_no_table() {
        let cases = [[0; 0x200], {
            let mut header = [0; 0x200];
            header[0x1b0..0x1bc].copy_from_slice(b"RA\xe8\x40\x00\x20\x00\x01\x00\x20\x00\x01");
            header
        }];
        for raw in cases {
            let image = Image::load(&raw, Format::Raw).unwrap();
            let select = |rows| {
                Board::select_with_lookup(&image, 1000, None, None, |image, ms| {
                    lookup_in(rows, image, ms)
                })
            };
            let unresolved = [BoardProfileRow {
                sha1: Sha1::digest(raw).into(),
                bytes: 0x200,
                profile: None,
            }];
            let default = select(&[]).unwrap();
            let marked = select(&unresolved).unwrap();
            let rule = match default.provenance {
                Provenance::HeaderDefault(rule) => Some(rule),
                Provenance::PlainLinear => None,
                other => panic!("unexpected default {other:?}"),
            };
            assert_eq!(marked.provenance, Provenance::Unverified(rule));
            assert_eq!(marked.fingerprint(0), default.fingerprint(0));
            assert_eq!(
                Board {
                    provenance: default.provenance,
                    ..marked
                },
                default
            );
        }
    }

    #[test]
    fn unresolved_catalog_does_not_turn_a_missing_mapper_into_a_board() {
        let mut raw = [0; 0x200];
        raw[0x183..0x189].copy_from_slice(b"T-5740");
        let image = Image::load(&raw, Format::Raw).unwrap();
        let select = |lookup| Board::select_with_lookup(&image, 1000, None, None, |_, _| lookup);
        assert_eq!(
            select(ProfileMatch::None),
            Err(SelectionError::NeedsProfile(ProfileReason::SerialEeprom))
        );
        assert_eq!(
            select(ProfileMatch::Unresolved),
            Err(SelectionError::NeedsProfile(ProfileReason::KnownUnresolved))
        );
    }
}
