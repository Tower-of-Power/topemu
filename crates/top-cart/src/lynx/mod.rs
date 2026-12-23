// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx media formats (`.lnx`, `LNX2`, `.lyx`, BLL `.o`), header
//! validation, identification heuristic, ambiguity policy, fixtures and SHA-1
//! fact table.
//!
//! # Used in
//!
//! Library scanning, cartridge opening, archive-member probing, board-profile
//! resolution, and durable `.e2p` / NVRAM save import/export for the Atari
//! Lynx family (`Lynx I`, `Lynx II`) across `top-cart`, `top-content`, and
//! `top-session` \[1]\[2]\[4]. Bus-level cartridge hardware, shift register,
//! ripple counter, bank strobes, `AUDIN` wiring, and `93Cxx` Microwire EEPROM
//! protocols live in `cart`.
//!
//! # Overview
//!
//! Atari Lynx software circulates in three primary file formats:
//!
//! - **`.lnx` (64-byte headered cartridge container):** Originated by Handy
//!   (`"LYNX"` magic, version 1), later extended with trailing bytes for
//!   `AUDIN`, `93Cxx` EEPROM geometry, and SD flashcart API flags, plus the
//!   Gearlynx `"LNX2"` variant with per-bank descriptors \[1]\[2]\[5].
//! - **`.lyx` (raw headerless ROM dump):** Raw mask-ROM bytes with no header
//!   (standard for MAME `hash/lynx.xml` and No-Intro commercial archives;
//!   typically `64 KiB`–`512 KiB`, or `1 MiB` when `AUDIN`-banked) \[1]\[2]\[4].
//! - **BLL `.o` (`BS93` direct RAM executable):** 10-byte big-endian header
//!   carrying a RAM load address and total length, originally transferred over
//!   `ComLynx` to a running BLL stub on real hardware; loaded straight into DRAM
//!   under a registered hack boundary (decision D8; `docs/process/HACKS.md`)
//!   \[1]\[2]\[6]\[8].
//!
//! **Strict separation of orthogonal layers:**
//!
//! ```text
//! Layer            Owned meaning                                       Never drives
//! 1. Container     Byte envelope (.lnx / LNX2 / .lyx / BLL .o)         Cartridge PCB wiring alone
//! 2. BoardProfile  Bank page sizes, AUDIN, Bank-1 RAM, EEPROM, SD API  UI display label
//! 3. Orientation   Geometric display rotation (None / CW90 / CCW90)    Cartridge addressing
//! 4. BootMode      Stock 512 B boot ROM vs BLL direct-load hack (D8)   ROM hash identity
//! 5. Identity      Immutable SHA-1 (catalogue) + SHA-256 (saves/state) Never mutated by padding
//! ```
//!
//! # Register / port map
//!
//! ## `.lnx` v1 64-byte header layout (`$00–$3F`)
//!
//! Multi-byte integers are **little-endian** \[1]\[2]\[5]\[6]:
//!
//! ```text
//! Offset  Size  Field            Encoding / notes
//! $00     4 B   magic            ASCII "LYNX" ($4C $59 $4E $58)
//! $04     2 B   bank0_page_size  u16 LE; bytes per page on CART0 (256, 512, 1024, 2048; 256 pages)
//! $06     2 B   bank1_page_size  u16 LE; bytes per page on CART1 (0 if unused; 256 pages)
//! $08     2 B   version          u16 LE; must be 1
//! $0A     32 B  name             ASCII cartridge name, $00-padded (not guaranteed NUL-terminated)
//! $2A     16 B  manufacturer     ASCII manufacturer name, $00-padded
//! $3A     1 B   rotation         0=None, 1=CW 90 deg (Gearlynx/MAME RIGHT), 2=CCW 90 deg (LEFT)
//! $3B     1 B   audin            Extension (0 on old headers): bit 0 = 1 enables AUDIN bank ext
//! $3C     1 B   eeprom           Extension (0 on old headers):
//!                                  bits 2..0: 0=none, 1=93C46, 2=93C56, 3=93C66, 4=93C76, 5=93C86
//!                                  bit 6 ($40): SD-card save / SD API present
//!                                  bit 7 ($80): 0 = 16-bit org (ORG=VCC), 1 = 8-bit org (ORG=VSS)
//!                                  bits 5..3: must be 0
//! $3D     2 B   reserved         Reserved spare bytes (expect $00 $00)
//! $3F     1 B   sd_api           Gearlynx extension (only when $3C bit 6 = 1):
//!                                  0 = RetroHQ GameDrive/LynxSD, 1 = BennVenn ElCheapoSD (U-2257)
//! ```
//!
//! ## `LNX2` 64-byte header variant (`$00–$3F`, `single-source (Gearlynx)`)
//!
//! Replaces `$04–$07` with four 1-byte bank descriptors for `BANK0`, `BANK0A`,
//! `BANK1`, and `BANK1A` \[1] (`U-2257`):
//!
//! ```text
//! Offset  Size  Field         Encoding
//! $00     4 B   magic         ASCII "LNX2" ($4C $4E $58 $32)
//! $04..07 4x1 B bank[0..3]    bits 7..6: 0=Unused, 1=RAM_PERSISTENT, 2=RAM, 3=ROM
//!                             bits 5..3: block_count = 2 << ((b >> 3) & 7)   (2..256 blocks)
//!                             bits 2..0: block_size  = 16 << (b & 7)         (16..2048 B/block)
//! $08     2 B   version       u16 LE; must be 1
//! $0A..39 48 B  name / mfr    Same 32 B name + 16 B manufacturer as LNX v1
//! $3A     1 B   rotation      Same as LNX v1 (0=None, 1=CW90, 2=CCW90)
//! $3B     1 B   flags         bit 0: 1 = prefers/requires Lynx II model
//! $3C     1 B   eeprom        Same bit layout as LNX v1 $3C
//! $3D     1 B   reserved      Reserved ($00)
//! $3E     1 B   custom        Custom cartridge byte
//! $3F     1 B   sd_api        Same as LNX v1 $3F
//! ```
//!
//! ## BLL `.o` (`BS93`) 10-byte executable header (`$00–$09`)
//!
//! Multi-byte integers are **big-endian** (unlike the 65SC02 CPU and `.lnx`
//! headers!) \[1]\[2]\[4]\[6]\[8]:
//!
//! ```text
//! Offset  Size  Field         Encoding / validation rule
//! $00     2 B   magic         Bytes $80 $08 (little-endian word $0880 in ca65)
//! $02     2 B   load_address  u16 BE; 65SC02 DRAM load & entry address (e.g. $0200 or $0400)
//! $04     2 B   total_length  u16 BE; total file size INCLUDING this 10-byte header (> 10)
//! $06     4 B   signature     ASCII "BS93" ($42 $53 $39 $33)
//! $0A..   N B   payload       Executable machine code of length (total_length - 10)
//! ```
//!
//! ## Versioned SHA-1 fact table (`crates/top-cart/src/lynx/catalogue.tsv`)
//!
//! ```text
//! Schema    topemu-lynx-facts/v1 (UTF-8 TSV, unique lowercase SHA-1, lexicographically sorted)
//! Columns   sha1 | id | title | format | size_bytes | bank0_page_size | bank1_page_size |
//!           bank1_nvram_bytes | audin | eeprom | rotation | comlynx_players |
//!           frame_rate_hz | evidence | confidence
//! Coverage  141 unique SHA-1 rows:
//!             - 119 LYX from MAME hash/lynx.xml (CC0-1.0, rev 043dda967f580d5d926124c2f866b9e5ce46f663)
//!             -  19 LNX from drhelius/lynx-tests v1.4.9 (rev b583dc43d532d3c41563a6fa35420614fbcead89)
//!             -   3 LNX from AtariLynx/programming-tutorial (rev 04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3)
//! Limits    No-Intro (Aftermarket) & (Private) DATs and standalone BLL .o community archives are
//!           not locally available on the research host and await owner-corpus ingestion (U-2259).
//!           Per-title runtime LCD frame rates are marked `unknown` pending stock-boot-ROM live
//!           oracle capture (except `refresh-rate.lnx` default 59.90 Hz).
//! ```
//!
//! ## Firmware rejection table (never treated as cartridges)
//!
//! ```text
//! Length  SHA-1                                     Classification       Notes
//! 512 B   e4ed47fae31693e016b081c6bda48da5b70d7ccb  Foreign::Firmware    Stock Atari Lynx boot ROM ($FFF9=$80)
//! 512 B   de60f2263851bbe10e5801ef8f6c357a4bc077e6  Foreign::Firmware    Alternate dump differing only at $1F9
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`.lnx` v1 header validation and legacy headers lacking extensions.**
//!    - Require total length `> 64` bytes, magic `"LYNX"`, and `version == 1`.
//!      Reject `version != 1` as `InvalidImage` (do not fall through to raw
//!      `.lyx` if `"LYNX"` magic is present with a corrupt version!).
//!    - Standard page sizes for `bank0_page_size` and `bank1_page_size` are
//!      powers of two in `{0, 256, 512, 1024, 2048}` (and `32` for 8 KiB
//!      Bank-1 NVRAM); `bank0_page_size == 0 && bank1_page_size == 0` is
//!      invalid unless overridden by the catalogue or user (D6).
//!    - *Rotation byte `$3A` terminology trap:* Classic Handy/Mednafen/cc65
//!      source comments label `$3A = 1` as `"LEFT"` and `$3A = 2` as `"RIGHT"`
//!      (describing how a player turns the handheld), whereas Gearlynx \[1]
//!      and MAME \[4] label `$3A = 1` as `"RIGHT"` (**90° clockwise** display
//!      transform `(x, y) -> (101 - y, x)`, used by *Klax* and *Gauntlet*) and
//!      `$3A = 2` as `"LEFT"` (**90° counter-clockwise** display transform
//!      `(x, y) -> (y, 159 - x)`, used by *NFL Football*, *Lexis*, *Centipede*,
//!      and *Raiden*). `TopEmu` eliminates this ambiguity by using explicit
//!      geometric enum names `None`, `Cw90` (`$3A = 1`), and `Ccw90` (`$3A = 2`).
//!      Any `$3A > 2` emits a warning and falls back to `None`. Confidence:
//!      `consensus` on pixel geometry across Gearlynx \[1], MAME \[4], and
//!      Holani \[3].
//!    - *Legacy headers lacking `$3B`/`$3C`/`$3F`:* Older `.lnx` archives
//!      generated by Handy-era tools zero bytes `$3B..$3F` even when the
//!      underlying cartridge uses `AUDIN` banking (*Alpine Games*), a `93C46`
//!      EEPROM (*`MegaPak` 1*), or 8 KiB Bank-1 NVRAM (*Eye of the Beholder*).
//!      Therefore, after validating the `.lnx` header, the resolver **always**
//!      computes the SHA-1 of the stripped payload as well and cross-checks
//!      `catalogue.tsv` (note 5 below) \[1]\[5].
//!    - *EEPROM byte `$3C` bit 7 polarity:* Bit 7 = `0` selects **16-bit**
//!      organization (`ORG = VCC`, the Lynx homebrew standard), and bit 7 = `1`
//!      selects **8-bit** organization (`ORG = VSS`). Gearlynx \[1] and Felix
//!      \[2] agree (`consensus`); Holani \[3] (`src/cartridge/mod.rs:334-345`)
//!      accidentally inverts bit 7 and must not be followed. If bits `5..3`
//!      are non-zero or `(byte & 7) > 5`, reject or emit an invalid-EEPROM
//!      diagnostic (`$3C = $80` with `base == 0` is treated by Gearlynx \[1]
//!      as `93C46` 8-bit, whereas `$3C = $40` marks SD-only without EEPROM).
//!    - *Bank payload layout inside `.lnx`:* After the 64-byte header, bank
//!      payloads appear contiguously in order: `BANK0` (`bank0_page_size * 256`),
//!      `BANK1` (`bank1_page_size * 256`), and when `AUDIN` is set, `BANK0A`
//!      (`bank0_page_size * 256`) followed by `BANK1A` (`bank1_page_size * 256`).
//!      Short trailing payloads (common in cc65 test ROMs like `audio.lnx` at
//!      `6,505` bytes with `bank0_page_size = 1024`) are **virtually padded**
//!      with `$FF` to the bank size at access time without modifying the raw
//!      image buffer or its SHA-1/SHA-256 digest \[1]\[2]. Confidence:
//!      `consensus` (Gearlynx \[1], Felix \[2]).
//!
//! 2. **`.lyx` raw dump conventions and power-of-two sizing.**
//!    Raw `.lyx` files carry no header and represent the linear mask-ROM
//!    contents as wired to Bank 0 (or Bank 0 + Bank 0A when `AUDIN`-banked):
//!    - Standard commercial sizes: `64 KiB` (`256 B` pages), `128 KiB`
//!      (`512 B` pages), `256 KiB` (`1024 B` pages), and `512 KiB` (`2048 B`
//!      pages).
//!    - `AUDIN`-banked raw dumps: `512 KiB` structured as two `256 KiB` halves
//!      (`bank0_page_size = 1024`, `AUDIN = 1`, e.g. *Alpine Games*), or
//!      `1 MiB` (`1,048,576` bytes) structured as two `512 KiB` halves
//!      (`bank0_page_size = 2048`, `AUDIN = 1`) \[1]\[3]\[4].
//!    - Maximum accepted cartridge ROM payload is `2 MiB` (`2,097,152` bytes,
//!      covering 4 full `512 KiB` banks: `BANK0`, `BANK1`, `BANK0A`, `BANK1A`),
//!      matching Gearlynx's `GLYNX_MAX_ROM_SIZE` \[1].
//!    - Non-power-of-two raw files (or truncated dumps) are never resized in
//!      place; out-of-range reads return `$FF` while preserving the exact raw
//!      file digest.
//!
//! 3. **BLL `.o` (`BS93`) validation and registered hack boundary (D8).**
//!    Before mutating any console RAM or register state, the loader must
//!    validate the 10-byte BLL header strictly:
//!    - Require `file.len() > 10`, bytes `$06..$09 == "BS93"`, and check bytes
//!      `$00..$01 == [$80, $08]` (warn or reject if `$80 $08` magic is missing;
//!      note Gearlynx \[1] warns while Felix \[2] and MAME \[4] check only
//!      `"BS93"` — `TopEmu` requires `$80 $08` + `"BS93"` for positive magic
//!      identification so random bytes cannot mis-identify as BLL).
//!    - Decode `load_addr = u16::from_be_bytes([b[2], b[3]])` and
//!      `total_len = u16::from_be_bytes([b[4], b[5]])`.
//!    - Validate `total_len > 10`, `payload_len = total_len - 10`, and
//!      `file.len() >= total_len` (reject truncated BLL images rather than
//!      loading partial code).
//!    - Validate the DRAM target range **before any write**:
//!      `load_addr as usize + payload_len as usize <= 0x10000`, and reject
//!      images whose payload overlaps hardware I/O or boot ROM/vector space
//!      (`>= $FC00`) unless explicitly permitted, because wrapping around
//!      `$FFFF -> $0000` (as Gearlynx \[1] does) or writing the 10-byte header
//!      at `load_addr - 10` (as Felix \[2] does) silently corrupts zero page
//!      or stack RAM (`U-2258`).
//!    - **Registered hack boundary (D8):** Direct RAM loading of a BLL `.o`
//!      file bypasses the stock 512-byte boot ROM and synthesizes post-boot
//!      CPU (`PC = load_addr`, `S = $FF`, `P = $34`) and Mikey display/timer
//!      registers (`TIM0BKUP = $9E`, `TIM0CTLA = $18`, `TIM2BKUP = $68`,
//!      `TIM2CTLA = $1F`, `DISPCTL = $09`, `PBKUP = $29`, `MAPCTL = $0C`,
//!      following Gearlynx \[1]). Per epic decision D8 and
//!      `docs/process/HACKS.md`, this boot-ROM bypass must be gated by a
//!      registered, visible, disable-able hack ID at Stage 2 (`U-2258`).
//!
//! 4. **Boot ROM media contract vs Epyx headerless development carts.**
//!    - Stock cartridges (`.lnx` and `.lyx`) boot exclusively through the
//!      owner-supplied 512-byte stock boot ROM: byte 0 of Bank 0 encodes
//!      `block_count = 256 - byte0` (`1..=5`), followed by `51 × block_count`
//!      RSA-encrypted bytes that decrypt with modulus `N` and `e = 3` into
//!      `50 × block_count` plaintext bytes at `$0200` (ending with per-block
//!      marker `$15` and running accumulator `0`). Felix \[2] uses this exact
//!      RSA decryption check as a structural probe to validate raw `.lyx`
//!      images (`ImageCart.cpp:74-96`).
//!    - *Epyx headerless development cartridges:* A small set of early
//!      development/prototype dumps begin with `410` or `512` leading `$00`
//!      bytes before the encrypted Epyx frame. Gearlynx \[1] detects
//!      `>= 410` leading zeros, decrypts the frame directly into `$0200`, and
//!      bypasses the boot ROM identically to BLL. `TopEmu` classifies such
//!      images explicitly (never silently bypassing the boot ROM without
//!      reporting the registered boot-bypass hack boundary; `U-2258`).
//!
//! 5. **Identification heuristic, ambiguity rule, and explicit override (D6).**
//!    Resolution follows a strict, deterministic precedence order:
//!    1. **Explicit override (D6):** User-specified or manifest-specified
//!       format, bank geometry, `AUDIN`, EEPROM, Bank-1 NVRAM, rotation, or
//!       console model wins unconditionally. An unsupported explicit option
//!       (such as an unimplemented SD-card command API) returns a structured
//!       error rather than silently falling back.
//!    2. **Foreign / firmware rejection:** Reject empty files (`0 B`), known
//!       archive containers (`ZIP`, `7z`, `RAR`, `gzip`), other console
//!       signatures, and the 512-byte stock Lynx boot ROM digests (classified
//!       as `Foreign::Firmware`).
//!    3. **Hash-first catalogue lookup (`catalogue.tsv`):**
//!       - Compute the SHA-1 of the complete uncompressed image and look up
//!         `catalogue.tsv`.
//!       - If the image carries a valid 64-byte `.lnx` v1 header and the full
//!         file SHA-1 is absent, also compute the SHA-1 of the payload slice
//!         `&bytes[64..]` and look up `catalogue.tsv`.
//!       - When a catalogue hit matches a `.lnx`-headered file, cross-validate
//!         every header field against the catalogue row: if an old header
//!         omits `AUDIN`, EEPROM, NVRAM, or rotation (or contradicts the
//!         catalogue), adopt the catalogue's hardware profile and emit a
//!         `HeaderCatalogueMismatch` diagnostic warning.
//!    4. **Container magic dispatch (unlisted hashes):**
//!       - `"LNX2"` (len `> 64`, version `1`): parse 4 bank descriptors,
//!         EEPROM, Lynx II flag, rotation, and SD API (`U-2257`).
//!       - `"LYNX"` (len `> 64`, version `1`): parse LNX v1 header, validate
//!         page sizes, rotation, `AUDIN`, EEPROM, and SD API.
//!       - `[$80, $08]` + `"BS93"` at `$06..$09` (len `> 10`): validate BLL
//!         `.o` length and DRAM range; resolve as `BootMode::BllDirectLoad`
//!         (subject to the D8 registered hack gate).
//!    5. **Unlisted raw `.lyx` structural probe & ambiguity rule (never guess silently):**
//!       - Probe whether offset `0` carries a valid stock encrypted boot frame
//!         (`1 <= (256 - b0) <= 5`, length `>= 1 + 51 * block_count`, RSA
//!         sanity byte `$15` per block, final accumulator `== 0`) \[2], or an
//!         Epyx headerless frame (`410`/`512` leading `$00` bytes).
//!       - If the image is an unlisted raw `.lyx`:
//!         - `64 KiB` (`$10000`) -> `bank0_page_size = 256` (unambiguous single bank).
//!         - `128 KiB` (`$20000`) -> `bank0_page_size = 512` (provisional, warn
//!           if EEPROM/rotation unknown).
//!         - `256 KiB` (`$40000`) -> `bank0_page_size = 1024` (provisional,
//!           emit `AmbiguousRawGeometry` note because `2×128 KiB` Bank 0/1 or
//!           EEPROM cannot be inferred from raw bytes).
//!         - `512 KiB` (`$80000`) -> **inherently ambiguous** between single-bank
//!           `2048 B` pages (standard 512 KiB ROM) and `AUDIN`-banked `2×256 KiB`
//!           (`1024 B` pages, e.g. *Alpine Games*)! Emit `AmbiguousRawGeometry`
//!           diagnostic (defaulting provisionally to `bank0_page_size = 2048`,
//!           `AUDIN = false` only when caller allows provisional fallback, or
//!           requiring explicit override in strict mode).
//!         - `1 MiB` (`$100000`) -> `bank0_page_size = 2048`, `AUDIN = true`
//!           (`2×512 KiB`), with `AmbiguousRawGeometry` warning (could also be
//!           `BANK0 + BANK1` on a custom dual-chip board).
//!         - Any other size without a valid header or encrypted boot frame ->
//!           return `Err(Foreign::NotCartridge)` or `Err(AmbiguousMedia)`
//!           instead of guessing!
//!    - Host filename extensions (`.lnx`, `.lyx`, `.o`, `.bin`) are advisory
//!      hints only and **never** override magic bytes, catalogue facts, or
//!      explicit overrides.
//!
//! 6. **Durable save interoperability (`.e2p` EEPROM and Bank-1 NVRAM).**
//!    - *Serial EEPROM (`.e2p`):* Raw binary dump whose exact length matches
//!      the chip capacity (`128 B` for `93C46`, `256 B` for `93C56`, `512 B`
//!      for `93C66`, `1024 B` for `93C76`, `2048 B` for `93C86`). For 16-bit
//!      organization (`ORG = VCC`), words are stored **little-endian**
//!      (`low byte, high byte`), matching Gearlynx \[1], Felix \[2], and
//!      `RetroHQ` LynxSD/GameDrive `.e2p` files (`consensus`). Missing save
//!      files initialize every cell to `$FF` (`$FFFF` per word). Short files
//!      emit a warning and `$FF`-pad remaining cells; oversized files emit a
//!      warning and refuse silent truncation.
//!    - *Bank-1 NVRAM (`8 KiB`, e.g. *Eye of the Beholder*):* Raw `8,192`-byte
//!      buffer initialized to `$00` when absent (matching Gearlynx \[1]),
//!      persisted separately from serial `.e2p` saves.
//!
//! 7. **Required fixtures and test ROMs for Stage 2 implementers.**
//!    Stage 2 implementers must prove this spec using **synthetic in-code unit
//!    fixtures** (zero copyrighted bytes committed) plus the **project-authored
//!    and public corpus ROMs** listed below:
//!
//!    - **Synthetic container & edge-case fixtures (in-code `top-cart` tests):**
//!      1. Valid LNX v1 headers across all page sizes (`256`, `512`, `1024`,
//!         `2048`), rotations (`0`, `1` -> `Cw90`, `2` -> `Ccw90`, invalid `3`),
//!         `AUDIN` (`0`/`1`), and all 10 EEPROM modes (`93C46`–`93C86` × `x16`/`x8`),
//!         verifying bit 7 = `0` is 16-bit and bit 7 = `1` is 8-bit.
//!      2. Legacy LNX v1 header (`$3B..$3F == 0`) wrapping a known catalogue
//!         payload digest (verifying catalogue cross-check restores `AUDIN`,
//!         EEPROM, NVRAM, or rotation and emits `HeaderCatalogueMismatch`).
//!      3. `LNX2` header with mixed `ROM`, volatile `RAM`, persistent `RAM`,
//!         `AUDIN` alternate banks, and Lynx II flag (`$3B` bit 0).
//!      4. Truncated/malformed headers: `0 B` (`Foreign::Empty`), `64 B` LNX
//!         with zero payload, `"LYNX"` with `version = 2`, invalid `$3C`
//!         reserved bits (`$38`), 512-byte boot ROM digests (`Foreign::Firmware`).
//!      5. BLL `.o` (`BS93`) fixtures: valid big-endian load at `$0400`,
//!         truncated file (`file.len() < total_length`), `total_length <= 10`,
//!         wrap-past-`$10000` (`load_addr = $FF00, payload = $0200`) rejected
//!         before any RAM mutation, and overlap with `$FC00–$FFFF` rejected.
//!      6. Raw `.lyx` ambiguity fixtures: `64 KiB`/`128 KiB`/`256 KiB`/
//!         `512 KiB`/`1 MiB` unlisted payloads verifying `AmbiguousRawGeometry`
//!         reporting and explicit override precedence (D6), plus renamed
//!         extensions (`.bin`, `.rom`, `.lyx` carrying `"LYNX"` magic).
//!      7. Hardware bus & EEPROM synthetic fixtures (`top-core`): shift-register
//!         rising-edge clocking (`SYSCTL1.0` + `IODAT.1`), counter hold/reset
//!         while strobe high, counter increment on both `RCART0`/`RCART1` reads
//!         and writes, `AUDIN` Bank 0/0A switching, `Eye of the Beholder` 8 KiB
//!         Bank-1 RAM persistence, and full `EWEN -> WRITE -> busy poll -> READ
//!         -> ERASE -> EWDS` Microwire sequences for `93C46`/`66`/`86` (x16
//!         and x8) plus `.e2p` LE16 round-trip.
//!    - **Project-authored fixtures (`testroms/lynx/`, built via pinned cc65 \[8]):**
//!      - `mailbox.lnx`: 64-byte LNX v1 header + 256 KiB Bank 0 (`1024 B`
//!        pages) with pre-encrypted `cc65` first-stage loader; boots through
//!        the stock 512-byte boot ROM to `$0200` and writes `54 4F 50 01 42`
//!        at RAM `$0080–$0084`.
//!      - `mailbox.o`: 10-byte `BS93` BLL executable (`$80 $08`, load `$0400`);
//!        proves BLL direct-load validation and hack-gated execution, writing
//!        the identical mailbox signature at `$0080–$0084`.
//!    - **Public hardware-test & tutorial corpus (`corpus/testroms/lynx.sha1`):**
//!      - All 19 `drhelius/lynx-tests` v1.4.9 `.lnx` binaries (short-payload
//!        `2,399`–`10,649 B` images declaring `bank0_page_size = 1024`,
//!        proving virtual `$FF` padding without hash mutation; `memio.lnx`
//!        and `cpu.lnx` exercise boot + register readback; `refresh-rate.lnx`
//!        is backed by published Lynx II 100 MHz logic-analyzer captures \[7];
//!        `page-mode.lnx`, `timers.lnx`/`timers2.lnx`, and `sprites1..5.lnx`
//!        carry published upstream hardware guides/measurements \[7];
//!        `uart4.lnx` exercises 2-console `ComLynx`).
//!      - All 3 `AtariLynx/programming-tutorial` `.lnx` probes (`interrupts`,
//!        `math`, `serial`; interactive probes, no published hardware capture).
//!    - **External commercial/homebrew verification targets (by SHA-1 only;
//!      not in repo, pending owner corpus):**
//!      - *Klax* (`a1d2dc0771f4a30e539ab3261a21cc71adc71550`) and *NFL Football*
//!        (`caea445bddcf75bcbe13920718279220d1acb869`) — `cw90` vs `ccw90`
//!        rotation catalogue resolution on raw `.lyx`.
//!      - *Alpine Games* (`fb71ad96f0730f88acd7d51eaa761e475a015d6c`) — `512 KiB`
//!        `AUDIN`-banked `2×256 KiB` + `93C46` 16-bit EEPROM.
//!      - *`MegaPak` 1* (`c961b618021e37cf71104f4f7a04f5ea3e0ccb06`) — `93C46`
//!        16-bit EEPROM without `AUDIN` banking.
//!      - *Eye of the Beholder* (`c06fc630278f618b09388ebf05e4f131cb3b8794`) —
//!        `8 KiB` persistent Bank-1 NVRAM.
//!
//! # Known unknowns
//!
//! - `U-2256` — On-board cartridge RAM/NVRAM (*Eye of the Beholder* 8 KiB Bank 1, `LNX2` RAM banks) and homebrew parallel NOR flash writes.
//! - `U-2257` — Extended LNX/LNX2 header SD-API bytes and deterministic virtual-SD boundary for `GameDrive` / `ElCheapoSD`.
//! - `U-2258` — Post-load CPU/Mikey state for BLL `.o` direct RAM executables and Epyx headerless development cartridges.
//! - `U-2259` — Missing No-Intro (Aftermarket)/(Private) digests, unverified homebrew EEPROM/ComLynx metadata, and per-title LCD frame rates.
//!
//! # References
//!
//! 1. Ignacio Sanchez, [Gearlynx at `29d44b8045`](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9):
//!    `src/types.h:122-178`, `src/media.h:22-257`,
//!    `src/media.cpp:200-320,440-580,820-1299,1530-1651`,
//!    `src/lcd_screen.cpp:35-72`, `src/game_db.h:1-165`,
//!    `src/gearlynx_core.cpp:1286-1348`.
//! 2. laoo, [Felix at `f5a9cda3d0`](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9):
//!    `libFelix/ImageCart.cpp:1-130`, `libFelix/ImageBS93.cpp:1-58`,
//!    `libFelix/ImageProperties.hpp:1-64`, `libFelix/ImageProperties.cpp:1-109`,
//!    `libFelix/Encryption.cpp:1-51`, `libFelix/Core.cpp:52-143`.
//! 3. `LLeny`, [Holani at `7871f5cc6a`](https://github.com/LLeny/holani/tree/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338)
//!    (Stage 1 research-only comparison):
//!    `src/cartridge/mod.rs:64-375`, `src/cartridge/lnx_header.rs:1-112`.
//! 4. MAME contributors, [MAME at `043dda967f`](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663):
//!    `hash/lynx.xml` (CC0-1.0, 119 entries), `src/mame/atari/lynx.cpp:130-176`,
//!    `src/mame/atari/lynx_m.cpp:2004-2122`.
//! 5. Mednafen / Handy (`1.32.1`, legacy comparison via `beetle-lynx-libretro`):
//!    `mednafen/lynx/cart.h:45-70`, `mednafen/lynx/cart.cpp:150-385`.
//! 6. Karri Kaksonen, [cc65 Lynx target library at `555282497c`](https://github.com/cc65/cc65/tree/555282497c3ecf8b313d87d5973093af19c35bd5):
//!    `libsrc/lynx/bllhdr.s:1-20`, `libsrc/lynx/exehdr.s:1-25`.
//! 7. `drhelius/lynx-tests` v1.4.9 (`b583dc43d532d3c41563a6fa35420614fbcead89`,
//!    `corpus/testroms/lynx.sha1`), `AtariLynx/programming-tutorial`
//!    (`04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3`), and `TopEmu` documentation
//!    (`testroms/lynx/README.md`, `docs/tools/LYNX-ORACLE.md`).
//! 8. `TopEmu` project-authored mailbox fixtures and cc65 bootstrap notes:
//!    `testroms/lynx/mailbox.s`, `testroms/lynx/bll.cfg`,
//!    `testroms/lynx/cart.cfg`, and `docs/tools/CC65-LYNX.md`.

/// Stored byte length of each stock boot ROM.
pub const BOOT_ROM_LEN: u64 = 512;

/// Stock boot ROM digests from ADR-0027 §9.1, with the primary dump first.
pub const BOOT_ROM_SHA1: [&str; 2] = [
    "e4ed47fae31693e016b081c6bda48da5b70d7ccb",
    "de60f2263851bbe10e5801ef8f6c357a4bc077e6",
];

/// Check the two fixed fields of a BLL signature and require a payload byte.
#[must_use]
pub fn has_bll_signature(prefix: &[u8], len: u64) -> bool {
    len > 10 && prefix.starts_with(&[0x80, 0x08]) && prefix.get(6..10) == Some(b"BS93")
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod cart;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
mod catalogue;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
mod resolver;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
mod save;

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use catalogue::{CatalogueEntry, CatalogueStatus, classify_sha1, lookup_sha1};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use resolver::{
    Bank, BankKind, BoardProfile, BootMode, Eeprom, EepromChip, EepromOrg, Foreign, Format,
    Geometry, HeaderError, Model, RawBootProbe, ResolveError, ResolveOptions, Resolved, Rotation,
    SdApi, Warning, probe_raw_boot, resolve, verify_rsa_boot_frame,
};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub use save::{
    SaveError, SaveImport, SaveWarning, e2p_read_word_le, e2p_write_word_le, export_e2p,
    import_bank1_nvram, import_e2p, import_lnx2_ram, import_save_bytes,
};

#[cfg(all(test, any(feature = "board-exceptions", feature = "identify")))]
mod tests;
