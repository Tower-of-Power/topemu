// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color cartridge resolver — identification, heuristics, fixtures, save formats and hash fact table.
//!
//! # Used in
//!
//! Library scanning, cartridge opening, archive-member probing, board profile
//! resolution, and durable save import/export for the Game Boy family (DMG,
//! MGB, SGB/SGB2, CGB, AGB-GB) across `top-cart`, `top-content` and
//! `top-session` \[1]\[2]\[7]. Hardware bus and per-mapper behaviour live in
//! `top_core::gb::cart` (one module per mapper).
//!
//! # Overview
//!
//! This module specifies how arbitrary raw bytes (with optional host filename
//! hints) are turned into a validated `BoardProfile` for `top_core::gb::cart`,
//! how the bounded library scanner converges with full-digest launch
//! resolution, how unknown hashes are classified deterministically, how
//! malformed/contradictory inputs are tested, and how `.sav` / RTC / EEPROM /
//! Flash persistence interoperates cleanly with existing emulators without
//! leaking wall-clock or host-dependent state into `top-core`.
//!
//! **Strict separation of five orthogonal concepts (project contract):**
//!
//! ```text
//! Layer            Owned meaning                                       Never drives
//! 1. PayloadFamily Single native emulation family (`GbFamily`)         Mapper or UI shelf
//! 2. Mapper        Exact bank-controller silicon / wiring variant      Library label or console model
//! 3. Capabilities  Orthogonal hardware features (RAM/battery/RTC/...)  Library label alone
//! 4. BoardProfile  Resolved extents, wiring, reset & provenance        UI text
//! 5. LibraryLabel  UI shelf row ("Game Boy" vs "Game Boy Color")       Mapper, CGB mode, or save format
//! ```
//!
//! Keeping these five layers strictly separate prevents classic emulator bugs
//! such as choosing CGB mode solely from a `.gbc` filename, mis-mapping
//! MBC1M/MBC30 from a header byte, or conflating HuC3/TAMA5 RTC storage with
//! MBC3's 44/48-byte footer.
//!
//! # Register / port map
//!
//! ## Resolution precedence and two-stage convergence
//!
//! ```text
//! Stage        Input window                      Output                         Provenance tag
//! Scan         Prefix <= 32 KiB (HEAD=$8000)     PayloadFamily + LibraryLabel   Provisional(Prefix)
//!              + optional tail 32 KiB (MMM01)    + tentative Mapper/Caps
//!              + optional EOF 64 B (GBX footer)
//! Launch       Full uncompressed payload         Authoritative BoardProfile     ExplicitOverride
//!              (SHA-1 for fact_table.tsv,        + immutable SHA-256 identity   | FactTable(sha1)
//!               SHA-256 for save/state binding)  + warnings / diagnostics       | GbxFooter
//!                                                                               | Heuristic
//! ```
//!
//! ## Versioned hash fact table (`crates/top-cart/src/gb/fact_table.tsv`)
//!
//! ```text
//! Schema       topemu-gb-facts/v1 (UTF-8 TSV, lexicographically sorted by lowercase SHA-1)
//! Columns      sha1 | set | rom_bytes | mapper | ram_bytes | battery | rtc | peripherals | sgb | preferred_model | evidence
//! Coverage     3,490 unique whole-image SHA-1 rows:
//!                - 1,739 GB (MAME 0.289 gameboy.xml, CC0-1.0; 4 baddumps excluded)
//!                - 1,717 GBC (MAME 0.289 gbcolor.xml, CC0-1.0; 1 split-chip dendego2 excluded)
//!                - 34 TEST (c-sp/gameboy-test-roms v7.0, corpus/testroms/gb.sha1)
//! Limits       No-Intro (Aftermarket) & (Private) DATs not locally present (deferred).
//!              General retail `printer` and `link` flags unpopulated pending U-2064.
//! ```
//!
//! ## MBC3 / MBC30 RTC interoperability footer (44-byte VBA32 & 48-byte VBA64/BGB/SameBoy/mGBA)
//!
//! Strictly for **MBC3 with RTC** and **MBC30 with RTC** (never `HuC3` or TAMA5).
//! Appended immediately after the raw SRAM bytes (`ram_bytes`); all multi-byte
//! integers are **little-endian** \[1]\[5]:
//!
//! ```text
//! Offset  Size  Field                    Valid mask / notes
//! +$00    4 B   live_seconds   (u32 LE)  Byte 0 bits 5..0 (0..59; 60..63 valid-width)
//! +$04    4 B   live_minutes   (u32 LE)  Byte 0 bits 5..0 (0..59; 60..63 valid-width)
//! +$08    4 B   live_hours     (u32 LE)  Byte 0 bits 4..0 (0..23; 24..31 valid-width)
//! +$0C    4 B   live_days_lo   (u32 LE)  Byte 0 bits 7..0 (day bits 7..0)
//! +$10    4 B   live_days_hi   (u32 LE)  Byte 0 mask $C1 (bit 0=day8, bit 6=halt, bit 7=carry)
//! +$14    4 B   latch_seconds  (u32 LE)  Latched shadow seconds
//! +$18    4 B   latch_minutes  (u32 LE)  Latched shadow minutes
//! +$1C    4 B   latch_hours    (u32 LE)  Latched shadow hours
//! +$20    4 B   latch_days_lo  (u32 LE)  Latched shadow days low
//! +$24    4 B   latch_days_hi  (u32 LE)  Latched shadow days high
//! +$28    4 B   unix_timestamp (u32 LE)  44-byte footer (VBA32): Unix epoch seconds
//!   or    8 B   unix_timestamp (u64 LE)  48-byte footer (VBA64/BGB/SameBoy/mGBA): Unix epoch seconds
//! ```
//!
//! ## Separate durable layouts for non-MBC3 hardware
//!
//! ```text
//! Hardware    Canonical durable payload (never uses 44/48 B MBC3 footer)        Interop accepted on import
//! MBC2        512 B unpacked RAM (1 byte/cell, low nibble valid, $00..$0F)      512 B unpacked; 256 B packed (mGBA/ares)
//! MBC6        32 KiB SRAM + 1 MiB Flash + 256 B hidden + 1 B sec0_protect       mGBA (32 KiB + 1 MiB); ares split .ram/.flash
//! MBC7        256 B (93LC56) or 512 B (93LC66) EEPROM (see note 6 / U-2057)     256 B / 512 B raw (SameBoy LE16 / mGBA BE16)
//! HuC3        SRAM (32 KiB) + 128 B packed 256-nibble MCU regs + u64 LE epoch   mGBA 136 B suffix; SameBoy 17 B suffix
//! TAMA5       32 B TAMA6 RAM + 32 B packed 4x16-nibble TC8521AM + u64 LE epoch  mGBA 32+40 B; ares split 32 B .ram + 15 B .rtc
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Prefix-only scan path and convergence with full-digest launch.**
//!    - **Scan path (bounded I/O):** Library discovery reads at most
//!      `HEAD = $8000` (32 KiB) from the start of the candidate image (matching
//!      `crate::identify::HEAD`), plus two optional constant-size tail probes
//!      when `len >= $8000`: the final `64` bytes (to detect a verified GBX v1
//!      footer `"GBX!"`) and `len - $8000 + $0100..+$0050` (80 bytes, to detect
//!      an MMM01 tail menu header). Scan never reads or hashes multi-megabyte
//!      ROM bodies.
//!    - **Family recognition during scan:** Recognizes a Game Boy payload when
//!      any of the following holds:
//!      - valid Nintendo logo (`$0104–$0133`, or CGB top half `$0104–$011B`) at
//!        offset `$0104` or at MMM01 tail offset `len - $8000 + $0104`;
//!      - verified GBX v1 footer at EOF (`size == $40`, `version == 1`, magic
//!        `"GBX!"`);
//!      - Sachen MMC1/MMC2 scrambled logo signature (`$0104/$0144/$0114` or
//!        `$0184/$01C4/$0194` or descrambled logo checksums `5542` / `7484`)
//!        \[4]\[5];
//!      - explicit `.gb`/`.gbc` extension with length ≥ `$0150` and plausible
//!        header checksum `$014D` (for homebrew with custom non-Nintendo logos,
//!        while explicitly rejecting known foreign signatures like `NES\x1a`,
//!        GBA logo, Mega Drive, SMS `TMR SEGA`, archives, and boot ROMs of
//!        length `256` / `1008` / `2304` bytes).
//!    - **Launch convergence:** At launch, the loader reads the entire
//!      uncompressed payload (stripping a verified 64-byte GBX footer from the
//!      ROM body if present, never stripping arbitrary trailing bytes), computes
//!      both **SHA-1** (for `fact_table.tsv` lookup) and **SHA-256** (for
//!      `TopEmu` save/savestate identity), and resolves the authoritative
//!      `BoardProfile`. Any discrepancy between `Provisional(Prefix)` and the
//!      authoritative launch profile (for example `MBC1` -> `MBC1M`, `MBC3` ->
//!      `MBC30`, `MBC7` 256 B -> 512 B, `ROM_ONLY` -> `WISDOM_TREE`) updates
//!      the resolved profile cleanly without mutating the ROM bytes or hash.
//!    - **Never mutate ROM bytes:** Unlike `SameBoy`'s ISX loader (which patches
//!      `$014D`) or `SameBoy`'s MMM01 menu-at-start in-place rotation, `TopEmu`
//!      keeps the loaded ROM image strictly immutable so hashes remain stable.
//!
//! 2. **CGB flag (`$0143`) handling and special patterns.**
//!    The resolver classifies `$0143` into four distinct capability states
//!    rather than a boolean:
//!    - **`DmgOnly`** (`raw & $80 == 0`): includes ASCII title byte 16 on
//!      pre-CGB cartridges. `LibraryLabel` = `"Game Boy"` (unless fact table
//!      says otherwise); `preferred_model` = `SGB` if SGB-enhanced else `DMG`.
//!    - **`Dual`** (`raw == $80`): supports both DMG and CGB enhancements.
//!      `LibraryLabel` = `"Game Boy Color"` (or `"Game Boy"` per black-cart
//!      policy — kept purely as UI metadata); `preferred_model` = `CGB_DUAL`.
//!      When also SGB-enhanced (`$0146 == $03 && $014B == $33`), both
//!      `cgb_support = Dual` and `sgb_enhanced = true` are preserved.
//!    - **`CgbOnly`** (`raw == $C0`): requires CGB hardware; `LibraryLabel` =
//!      `"Game Boy Color"`, `preferred_model` = `CGB`.
//!    - **`NonStandardBit7(raw)`** (`raw & $80 != 0` and `raw ∉ {$80, $C0}`):
//!      Real CGB boot ROMs write `$0143` verbatim to `KEY0`/`SYS` (`$FF4C`)
//!      \[1]\[2]:
//!      - `(raw & $0C) == $04` (e.g. `$84`, `$C4`): enters DMG compatibility
//!        mode on CGB hardware (`cgb_mode = false`); emit diagnostic warning.
//!      - `(raw & $08) != 0` (e.g. `$88` PGB1, `$8C` PGB2): enters PGB
//!        external-LCD mode (`cgb_mode = false`, `OPRI` writable; U-2064);
//!        emit diagnostic warning.
//!      - `(raw & $0C) == $00` (e.g. `$81`, `$A0`, `$C1`): behaves as CGB mode
//!        on hardware; treat as `Dual` if bit 6 clear or `CgbOnly` if bit 6
//!        set, while retaining `NonStandardBit7(raw)` for diagnostics.
//!        Filenames (`.gb` vs `.gbc`) **never** override `$0143` or the fact table.
//!
//! 3. **Specified identification heuristic for unknown hashes.**
//!    When an image's SHA-1 is absent from `fact_table.tsv`, resolution follows
//!    this exact deterministic order:
//!    1. **Explicit override:** User-specified or manifest-specified mapper and
//!       RAM/RTC geometry win unconditionally. An unsupported explicit mapper
//!       returns `Err(UnsupportedMapper)` rather than silently falling back.
//!    2. **Verified GBX v1 footer:** If `len >= $40` and the last 16 bytes
//!       carry `footer_size = $40` (BE32), `version = 1` (BE32), and magic
//!       `"GBX!"`, parse the 4-byte mapper `FourCC`, battery/rumble/timer flags,
//!       ROM/RAM sizes, and mapper variables (matching mGBA `GBLoadGBX` \[5]
//!       `src/gb/gb.c:130-175`). Hash and map only the `gbx.rom_size` prefix.
//!    3. **Tail MMM01 detection:** If `len >= $8000`, bytes at
//!       `len - $8000 + $0104` carry a valid Nintendo logo, and
//!       `rom[len - $8000 + $0147] ∈ {$0B, $0C, $0D}` (or `$11` with matching
//!       logo per `SameBoy` `Core/mbc.c:152-157`), resolve as `MMM01` reading
//!       header metadata from `len - $8000 + $0100`.
//!       - *Legacy menu-at-start MMM01:* If `rom[$0147] ∈ {$0B, $0C, $0D}` at
//!         offset `$0100` (not at tail), resolve as `MMM01` with a logical
//!         `menu_at_start = true` bank-rotation flag (preserving immutable ROM
//!         bytes for hashing).
//!    4. **Unlicensed structural probes:**
//!       - *Sachen MMC1/MMC2:* Missing plain Nintendo logo at `$0104`, plus
//!         scrambled logo signature (`$0104=$CE, $0144=$ED, $0114=$66` or
//!         descrambled `$0184..$01B3` byte sum ∈ `{5542, 7484}` -> `SachenMmc1`;
//!         `$0184=$CE, $01C4=$ED, $0194=$66` -> `SachenMmc2`) \[4]\[5].
//!       - *Wisdom Tree:* `$0147 == $00`, `$0148 == $00`, `len > $8000`, and
//!         either zeroed `$00F0–$00FF`/`$0134–$014B` with `$014D == $E7` plus
//!         `"WISDOM" + ? + "TREE"` marker, or title `"WISDOM TREE"`, or proposed
//!         `$0147 == $C0 && $014A == $D1` \[2]\[5].
//!       - *Secondary-logo CRC32 at `$0184..$01B3` (48 bytes):* Matches mGBA's
//!         clean-room unlicensed detection (`Hitek`, `BBD`, `LiCheng`, `Sintax`,
//!         guarding against `"fixed"` dumps via `$7FFF != $01` or size check;
//!         \[5] `src/gb/mbc.c:200-241`).
//!    5. **Standard `$0147` dispatch with contradiction resolution:**
//!       - Map `$0147` per the cartridge type table in `top_core::gb::cart`.
//!       - If `$0147 == $00` and `len > $8000` (contradictory >32 KiB ROM-only):
//!         emit `ContradictoryHeader` warning and promote to `MBC3` (no RTC),
//!         matching `SameBoy` (`Core/mbc.c:167-170`) \[1].
//!       - If `$0147 ∈ {$01, $02, $03}` and `len >= $44000` and the 48-byte
//!         Nintendo logo at `$0104` matches `$40104` (and for ≥1 MiB also
//!         matches `$80104` or `$C0104`): promote to `MBC1M` \[1]\[5].
//!       - If `$0147 ∈ {$0F..$13}` and (`len > 2 MiB` or resolved `ram_bytes > 32 KiB`):
//!         promote to `MBC30` / `MBC30Rtc` \[1]\[6].
//!       - If `$0147` omits RAM (excluding `RomOnly`, `Mbc2`, `Mbc7`) while
//!         `$0149 != $00`: emit warning and allocate RAM per `$0149` (`SameBoy`
//!         `Core/mbc.c:177-184`) \[1].
//!       - RAM size from `$0149`: `$00 -> 0`, `$01 -> 2048` (with PD-homebrew
//!         warning \[1]\[2]), `$02 -> 8192`, `$03 -> 32768`, `$04 -> 131072`,
//!         `$05 -> 65536`; fixed overrides: `MBC2 -> 512`, `MBC6 -> 32768 + 1 MiB flash`,
//!         `MBC7 -> 256` (512 if title `"CMASTER"` + code `"KCEJ"` \[6]),
//!         `TAMA5 -> 32`.
//!       - Addressable ROM aperture: always derived from actual payload `len`,
//!         rounded up to the next power-of-two multiple of 16 KiB (minimum
//!         32 KiB) with `$FF` virtual fill beyond `len` (never clipping bytes
//!         to `$0148`, never altering the digest of the raw file).
//!       - Unknown `$0147` byte: return `Err(UnsupportedMapper(code))`.
//!
//! 4. **Fixtures specification (Stage 2 test suite; no ROM bytes committed).**
//!    Implementation tests construct minimal synthetic headers/images in code
//!    (zero copyrighted bytes) covering every edge class:
//!    - **Renamed inputs:** `.bin`, `.rom`, no extension, `.gb` carrying CGB-only
//!      (`$C0`), `.gbc` carrying DMG-only (`$00`), verifying that extension
//!      never overrides header/fact-table resolution.
//!    - **Headerless / tiny inputs:** `0 B` (`Foreign::Empty`), `256 B` /
//!      `1008 B` / `2304 B` boot ROMs (`Foreign::Firmware`), `320 B` (< `$0150`
//!      truncated header), `16 KiB` single-bank homebrew, custom non-Nintendo
//!      logo with valid `$014D` checksum.
//!    - **Malformed inputs:** bad `$014D` header checksum (accepted with
//!      warning — boot ROMs enforce lockup, resolver still identifies), bad
//!      `$014E–$014F` global checksum (ignored), invalid `$0147 = $55`
//!      (`UnsupportedMapper`), invalid `$0148 = $FF` / `$0149 = $FF`,
//!      corrupted/truncated `"GBX!"` footer.
//!    - **Truncated inputs:** non-bank-multiple `40 KiB` image (padded
//!      virtually to 64 KiB with `$FF`, raw hash preserved), `24 KiB` MMM01
//!      too short for 32 KiB tail menu.
//!    - **Contradictory inputs:** `$0147=$00` on 64 KiB (-> MBC3 + warning);
//!      `$0147=$01` with `$0149=$03` (-> MBC1+32 KiB RAM + warning); `$0148=$00`
//!      on 2 MiB (like `gbmicrotest/mbc1_rom_banks.gb` -> actual 2 MiB wins);
//!      `$0147=$11` on 4 MiB (like `mbc3-tester.gb` -> MBC30); `$0143 ∈ {$84,
//!      $88, $8C, $C4}` (`NonStandardBit7`); `$0146=$03` with `$014B=$00`
//!      (`sgb_enhanced = false`); MBC1M logo at `$40104`; MMM01 menu-at-end vs
//!      menu-at-start; unknown `$0149=$01` (2 KiB + warning).
//!
//! 5. **Save interoperability — `.sav`, MBC3 44/48-byte footers, and non-MBC3 durables.**
//!    - **Standard SRAM `.sav`:** Raw contiguous bytes matching `ram_bytes`
//!      (`2 KiB`, `8 KiB`, `32 KiB`, `64 KiB`, `128 KiB`). Short `.sav` files
//!      pad missing trailing SRAM bytes with `$FF`; oversize `.sav` without a
//!      recognized RTC footer emits a warning and reads only the first
//!      `ram_bytes` bytes (never truncating user files silently on load).
//!    - **MBC2 `.sav`:** Canonical export is **512 bytes unpacked** (1 byte
//!      per 4-bit cell, low nibble valid, high nibble `$00` or `$F0` — `TopEmu`
//!      exports `cell & $0F` masked cleanly, matching SameBoy/BGB/Gambatte
//!      read compatibility). Import accepts both **512 bytes unpacked** (taking
//!      `byte & $0F`) and **256 bytes packed** (even cell = `byte & $0F`, odd
//!      cell = `byte >> 4`, matching mGBA/ares) \[1]\[5]\[6].
//!    - **MBC3 / MBC30 RTC `.sav`:** Canonical export appends the **48-byte
//!      VBA64/BGB/SameBoy/mGBA footer** (five live u32 LE + five latched u32
//!      LE + u64 LE Unix timestamp) directly after SRAM (`ram_bytes + 48`, or
//!      bare `48` bytes for RAM-less `$0F` cartridges like `rtc3test`). Import
//!      accepts trailing lengths of:
//!      - `48` bytes (VBA64 / BGB / `SameBoy` / mGBA),
//!      - `44` bytes (VBA32: zero-extend u32 LE timestamp to u64),
//!      - `13` bytes (`SameBoy` 64-bit legacy packed `5 B rtc_real + 8 B time_t`)
//!        or `9` bytes (32-bit legacy), only when timestamp sanity passes,
//!      - `0` bytes (bare SRAM: initialize RTC halted/carry-set so games
//!        prompt to set the clock cleanly).
//!    - **`HuC3` durable save:** Never uses 44/48-byte MBC3 footers. Canonical
//!      export appends the **136-byte `HuC3` suffix** (`128` packed bytes = 256
//!      MCU nibbles + `u64` LE Unix timestamp, interoperable with mGBA
//!      `GBMBCHuC3SaveBuffer` \[5]). Import also accepts `SameBoy`'s **17-byte**
//!      `GB_huc3_rtc_time_t` suffix (`u64 epoch, u16 min, u16 days, u16
//!      alarm_min, u16 alarm_days, u8 alarm_en` \[1]), populating the
//!      corresponding MCU nibble locations `$10–$15` and `$58–$5F`.
//!    - **TAMA5 durable save:** Never uses 44/48-byte MBC3 footers. Canonical
//!      export is **72 bytes**: 32-byte TAMA6 internal RAM + **40-byte TAMA5
//!      RTC suffix** (four 8-byte packed `TC8521AM` pages + `u64` LE Unix
//!      timestamp, interoperable with mGBA `GBMBCTAMA5SaveBuffer` \[5]).
//!      Import also accepts ares's split 32-byte `.ram` + 15-byte `.rtc` \[6]
//!      (`single-source (ares)`, `ares/gb/cartridge/board/tama.cpp:20-60`):
//!      bytes `0..=5` hold BCD `year` (`00..99`), `month` (`01..12`), `day`
//!      (`01..31`), `hour` (`00..23` in 24-hour mode or `00..12` in 12-hour
//!      mode), `minute` (`00..59`), and `second` (`00..59`) with tens in the
//!      high nibble and ones in the low nibble; byte `6` packs meridian
//!      (`bit 0`: `0` = AM, `1` = PM), leap-year counter (`bits 2..=1`:
//!      `0..3`), hour mode (`bit 3`: `0` = 12-hour, `1` = 24-hour), and the
//!      test nibble (`bits 7..=4`); bytes `7..15` hold the `u64` little-endian
//!      Unix epoch timestamp. Imported split clocks enable the `TC8521AM` timer
//!      flag (`page0[$D].3 = 1`) and retain caller-supplied default nibbles for
//!      alarm and free-RAM pages.
//!    - **MBC6 durable save:** `TopEmu` versioned container storing 32 KiB SRAM +
//!      1 MiB Flash + 256-byte hidden region + 1-byte non-volatile sector-0
//!      protect flag. Import accepts mGBA's `32 KiB + 1 MiB` concatenated file
//!      (defaulting hidden region to `$FF` and sector-0 unprotected).
//!    - **MBC7 durable save:** 256 bytes (`93LC56`) or 512 bytes (`93LC66`).
//!      Because `SameBoy` stores 16-bit EEPROM words **little-endian** (`LE16`)
//!      while mGBA stores them **big-endian** (`BE16`), `TopEmu`'s native
//!      container records explicit word endianness (defaulting raw `.sav`
//!      interoperability to `SameBoy` `LE16` per D1, with explicit byte-swap
//!      option for mGBA `.sav` import/export; see U-2057).
//!
//! 6. **Clock regression, offline advancement and malformed timestamps.**
//!    All host wall-clock reads happen **exclusively in the host/save layer**,
//!    never inside `top-core`:
//!    - **Deterministic / headless mode (`host_epoch = None`):** Offline
//!      elapsed delta is `0`; RTC registers load verbatim without advancing.
//!    - **Normal forward elapsed time (`saved <= host_epoch`):**
//!      - If RTC is halted (`MBC3 DH.6 == 1` or `TAMA5 timer_en == 0`), do NOT
//!        advance counters; re-anchor timestamp to `host_epoch`.
//!      - Otherwise advance live counters by `delta = host_epoch - saved` in
//!        **O(1) arithmetic** (never an unbounded per-second/per-day loop,
//!        preventing `DoS` on corrupt huge timestamps like `u64::MAX`!). For
//!        MBC3, handle out-of-range starting `S`/`M`/`H` (`60..63`, `24..31`)
//!        faithfully over the first wrap before modular day/second reduction,
//!        setting sticky `DH.7` if total days cross 512.
//!    - **Clock regression (`saved > host_epoch`):**
//!      - Never underflow or step the RTC backwards!
//!      - Clamp offline elapsed delta to `0`, keep live/latched registers
//!        intact, re-anchor the saved timestamp to `host_epoch`, and emit a
//!        `ClockRegression` warning diagnostic. (Contrast `SameBoy` `Core/gb.c:1051-1055`,
//!        which discards the RTC and sets carry `$80` on any future timestamp,
//!        even a 1-second NTP adjustment \[1].)
//!    - **Malformed / pre-1997 timestamps (`saved < 852_076_800`, i.e. before
//!      1997-01-01T00:00:00Z) or invalid footer lengths:**
//!      - No Game Boy RTC cartridge existed before 1997; treat `< 852_076_800`
//!        or unrecognized trailing length as corrupt/absent RTC metadata
//!        (`SameBoy` `Core/gb.c:1057-1061` \[1]), preserve SRAM intact, emit a
//!        `MalformedRtcFooter` warning, initialize RTC with carry/reset hint
//!        (`MBC3 DH |= $80`, `HuC3 days=$FFFF/min=$FFF`, `TAMA5` default
//!        calendar), and anchor to `host_epoch`.
//!    - **Out-of-range register bytes in imported footers:** Mask each field
//!      to its hardware bit width (`MBC3: S&$3F, M&$3F, H&$1F, DL&$FF, DH&$C1`),
//!      discarding unused upper bits while preserving valid-width test values.
//!
//! # Known unknowns
//!
//! - `U-2050` — Discrete-decoder wiring of `$08`/`$09` ROM+RAM boards.
//! - `U-2057` — MBC7 `.sav` word endianness interop (`SameBoy` LE16 vs mGBA BE16).
//! - `U-2064` — CGB header `$0143` PGB modes (`$88`/`$8C`) and incomplete retail printer/link metadata in public CC0 catalogues.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:139-256`, `Core/gb.c:760-1120`, `Core/memory.c:1633-1638`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/The_Cartridge_Header.md:1-451`, `src/CGB_Registers.md:1-233`, `src/othermbc.md:86-113`.
//! 3. Joonas Javanainen (Gekkio), [gb-ctr at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/mbc1.typ:296-310`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:810-1000`, `libgambatte/src/mem/cartridge_libretro.cpp:1-94`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:109-692`, `src/gb/gb.c:130-350,900-1150`, `include/mgba/internal/gb/mbc.h:32-58`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `mia/medium/game-boy.cpp:1-408`, `ares/gb/cartridge/board/tama.cpp:20-60`.
//! 7. MAME 0.289 software lists (`gameboy.xml`, `gbcolor.xml`, CC0-1.0) and
//!    `c-sp/gameboy-test-roms v7.0` (`corpus/testroms/gb.sha1`).

pub mod camera;
mod facts;
mod header;
pub mod huc;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;
pub mod mbc5;
pub mod mbc6;
pub mod mbc7;
pub mod mmm01;
mod save;
pub mod tama5;
pub mod unlicensed;

#[cfg(all(test, any(feature = "board-exceptions", feature = "identify")))]
mod tests;

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use sha1::{Digest, Sha1};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use sha2::Sha256;
use top_state::Pod;

/// What a guest's write did to a cartridge with a clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockWrite {
    /// Nothing that a save has to hold at once.
    Nothing,
    /// It changed saved data: memory, an alarm or a control bit.
    Data,
    /// It loaded the counters of the time or the date (ADR-0069 K3).
    Date,
}

pub use facts::{
    Classification, Fact, POCKET_SONAR_ROM_BYTES, POCKET_SONAR_SHA1, classify, inventory, lookup,
};
pub use save::{
    MBC6_FLASH_BYTES, MBC6_HIDDEN_BYTES, MBC6_SAVE_BYTES, MBC6_SRAM_BYTES, Mbc3RtcImport,
    Mbc6Import, RtcWarning, Tier2RtcImport, decode_huc3_rtc, decode_mbc3_rtc, decode_mbc6_save,
    decode_tama5_rtc, encode_huc3_rtc, encode_mbc3_rtc, encode_mbc6_save, encode_tama5_rtc,
};

/// Stable wire identifiers shared by the resolver and the cartridge device.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum MapperKind {
    RomOnly = 0,
    RomRam = 1,
    Mbc1 = 2,
    Mbc1m = 3,
    Mbc2 = 4,
    Mbc3 = 5,
    Mbc3Rtc = 6,
    Mbc30 = 7,
    Mbc30Rtc = 8,
    Mbc5 = 9,
    Mbc5Rumble = 10,
    Mbc6 = 11,
    Mbc7 = 12,
    Mbc7Wide = 13,
    Camera = 14,
    Huc1 = 15,
    Huc3 = 16,
    Tama5 = 17,
    Mmm01 = 18,
    WisdomTree = 19,
    SachenMmc1 = 20,
    SachenMmc2 = 21,
    LiCheng = 22,
    Bbd = 23,
    Hitek = 24,
    NtOld1 = 25,
    NtOld2 = 26,
    NtNew = 27,
    Sintax = 28,
    M161 = 29,
    Mbc4 = 30,
    Tpp1 = 31,
    Rocket = 32,
    Rock8 = 33,
    Ggb81 = 34,
    Pkjd = 35,
    Vf001 = 36,
    Liebao = 37,
    Yong = 38,
    Chong = 39,
    SlMulti = 40,
    Lasama = 41,
    Sm3Sp = 42,
    Gbck003 = 43,
    NewGbChk = 44,
    Ems = 45,
    Bung = 46,
    TfBoot = 47,
    PocketSonar = 48,
}

impl MapperKind {
    #[must_use]
    pub const fn tier1(self) -> bool {
        (self as u8) <= Self::Mbc5Rumble as u8
    }

    #[must_use]
    pub const fn supported(self) -> bool {
        self.tier1() || self.tier2()
    }

    #[must_use]
    pub const fn tier2(self) -> bool {
        matches!(
            self,
            Self::Mbc6
                | Self::Mbc7
                | Self::Mbc7Wide
                | Self::Camera
                | Self::Huc1
                | Self::Huc3
                | Self::Tama5
                | Self::Mmm01
                | Self::PocketSonar
        ) || self.is_unlicensed_tier2()
    }

    /// Capacity of the mapper's serial EEPROM, or zero when absent.
    #[must_use]
    pub const fn eeprom_bytes(self) -> usize {
        match self {
            Self::Mbc7 => 256,
            Self::Mbc7Wide => 512,
            _ => 0,
        }
    }

    #[must_use]
    pub const fn is_unlicensed_tier2(self) -> bool {
        matches!(
            self,
            Self::WisdomTree
                | Self::SachenMmc1
                | Self::SachenMmc2
                | Self::LiCheng
                | Self::Bbd
                | Self::Hitek
                | Self::NtOld1
                | Self::NtOld2
                | Self::NtNew
                | Self::Sintax
                | Self::M161
        )
    }

    const fn incomplete_mapper_spec(self) -> bool {
        matches!(
            self,
            Self::Bbd | Self::Hitek | Self::NtOld1 | Self::NtOld2 | Self::Sintax
        )
    }

    #[must_use]
    pub const fn has_rtc_clock(self) -> bool {
        self.has_mbc3_clock() || matches!(self, Self::Huc3 | Self::Tama5)
    }

    #[must_use]
    pub const fn has_mbc3_clock(self) -> bool {
        matches!(self, Self::Mbc3Rtc | Self::Mbc30Rtc)
    }

    #[must_use]
    pub const fn is_mbc30(self) -> bool {
        matches!(self, Self::Mbc30 | Self::Mbc30Rtc)
    }
}

/// A recognized mapper or header/footer identifier outside the executable set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedMapper {
    Known(MapperKind),
    Header(u8),
    Gbx([u8; 4]),
    Fact(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadFamily {
    GbFamily,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryLabel {
    GameBoy,
    GameBoyColor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CgbSupport {
    DmgOnly,
    Dual,
    CgbOnly,
    NonStandardBit7(u8),
}

impl CgbSupport {
    #[must_use]
    pub const fn from_flag(raw: u8) -> Self {
        match raw {
            0..=0x7f => Self::DmgOnly,
            0x80 => Self::Dual,
            0xc0 => Self::CgbOnly,
            other => Self::NonStandardBit7(other),
        }
    }

    #[must_use]
    pub const fn native_mode(self) -> bool {
        match self {
            Self::DmgOnly => false,
            Self::Dual | Self::CgbOnly => true,
            Self::NonStandardBit7(raw) => raw & 0x0c == 0,
        }
    }

    #[must_use]
    pub const fn label(self) -> LibraryLabel {
        if self.native_mode() {
            LibraryLabel::GameBoyColor
        } else {
            LibraryLabel::GameBoy
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreferredModel {
    Dmg,
    Sgb,
    Cgb,
    CgbDual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcKind {
    Mbc3,
    Huc3,
    Tama5,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "cartridge peripheral capability flags"
)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Peripherals {
    pub rumble: bool,
    pub infrared: bool,
    pub speaker: bool,
    pub camera: bool,
    pub printer: bool,
    pub tilt: bool,
    pub eeprom_bytes: usize,
    pub flash_bytes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capabilities {
    pub cgb: CgbSupport,
    pub sgb: bool,
    pub battery: bool,
    pub rtc: Option<RtcKind>,
    pub peripherals: Peripherals,
}

/// An explicit mapper and geometry override, with header capabilities retained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardOverride {
    pub mapper: MapperKind,
    pub ram_bytes: usize,
    pub battery: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    ExplicitOverride,
    FactTable([u8; 20]),
    GbxFooter,
    Header,
    Heuristic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    pub mapper: MapperKind,
    pub rom_bytes: usize,
    pub rom_banks: u16,
    pub ram_bytes: usize,
    pub battery: bool,
    pub cgb_flag: u8,
    pub header_checksum: u8,
    pub preferred_model: PreferredModel,
    pub provenance: Provenance,
    pub menu_at_start: bool,
    pub gbx_mapper_data: Option<[u8; 32]>,
}

impl BoardProfile {
    /// Require an executable mapper before mounting a board.
    ///
    /// # Errors
    /// Returns the recognized mapper when its implementation is deferred.
    pub const fn require_supported(self) -> Result<Self, UnsupportedMapper> {
        if self.mapper.supported() {
            Ok(self)
        } else {
            Err(UnsupportedMapper::Known(self.mapper))
        }
    }

    /// Require a Tier 1 mapper.
    ///
    /// # Errors
    /// Returns the recognized mapper when its implementation is deferred.
    pub const fn require_tier1(self) -> Result<Self, UnsupportedMapper> {
        if self.mapper.tier1() {
            Ok(self)
        } else {
            Err(UnsupportedMapper::Known(self.mapper))
        }
    }
}

#[allow(clippy::struct_excessive_bools, reason = "resolver diagnostic flags")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Diagnostics {
    pub bad_header_checksum: bool,
    pub invalid_rom_size_code: bool,
    pub invalid_ram_size_code: bool,
    pub contradictory_rom_size: bool,
    pub contradictory_ram: bool,
    pub legacy_2k_ram: bool,
    pub malformed_gbx: bool,
    /// The clean-room spec omits protection table entries for the resolved mapper.
    pub incomplete_mapper_spec: bool,
    pub nonstandard_cgb: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Digests {
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub family: PayloadFamily,
    pub capabilities: Capabilities,
    pub label: LibraryLabel,
    pub profile: BoardProfile,
    pub diagnostics: Diagnostics,
    /// Absent for bounded scans, whose profile remains provisional.
    pub digests: Option<Digests>,
}

pub const HEAD: usize = 0x8000;

#[derive(Clone, Copy, Debug)]
pub enum Image<'a> {
    Full(&'a [u8]),
    Prefix {
        head: &'a [u8],
        len: usize,
        /// Optional 80 bytes at `len - HEAD + $0100`.
        tail_header: Option<&'a [u8; 0x50]>,
        /// Optional final 64 bytes.
        footer: Option<&'a [u8; 64]>,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    pub extension: Option<&'a str>,
    /// The caller has explicitly selected the native Game Boy family.
    pub assume_gb: bool,
    pub board_override: Option<BoardOverride>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveError {
    Empty,
    Firmware,
    Foreign,
    TruncatedHeader,
    InvalidRamSizeCode(u8),
    ImageTooLarge,
    UnsupportedMapper(UnsupportedMapper),
}

/// Resolve a bounded scan or a complete immutable cartridge image.
///
/// # Errors
/// Returns typed errors for foreign, incomplete or unresolvable inputs.
pub fn resolve(image: Image<'_>, options: Options<'_>) -> Result<Resolution, ResolveError> {
    let (head, len, tail, footer, full) = match image {
        Image::Full(bytes) => (
            bytes,
            bytes.len(),
            tail_header(bytes),
            bytes.last_chunk(),
            Some(bytes),
        ),
        Image::Prefix {
            head,
            len,
            tail_header,
            footer,
        } => (
            &head[..head.len().min(len).min(HEAD)],
            len,
            tail_header,
            footer,
            None,
        ),
    };
    if len == 0 {
        return Err(ResolveError::Empty);
    }
    if matches!(len, 256 | 1008 | 2304) {
        return Err(ResolveError::Firmware);
    }
    let gbx = footer.and_then(|footer| header::Gbx::parse(footer, len));
    let len = gbx.as_ref().map_or(len, |footer| footer.rom_bytes);
    let bytes = full.map(|bytes| &bytes[..len]);
    let digests = compute_digests(bytes);
    let fact = digests
        .and_then(|d| lookup(d.sha1))
        .filter(|fact| fact.rom_bytes == len);
    let tail = bytes
        .map_or(tail, tail_header)
        .filter(|tail| header::mmm01(*tail) && (len > HEAD || tail[0x47] != 0x11));
    let head = &head[..head.len().min(len)];
    let header = header::Header::parse(head, tail);
    let trusted =
        options.assume_gb || options.board_override.is_some() || fact.is_some() || gbx.is_some();
    if !trusted {
        header::recognize(head, len, header, options.extension)?;
    }
    let mut diagnostics = header.diagnostics(len);
    diagnostics.malformed_gbx = gbx.is_none() && footer.is_some_and(|f| f.ends_with(b"GBX!"));
    let (wiring, provenance) = choose_wiring(
        head,
        len,
        header,
        &mut diagnostics,
        options.board_override,
        fact,
        gbx.as_ref(),
    )?;
    diagnostics.incomplete_mapper_spec = wiring.mapper.incomplete_mapper_spec();
    let rom_banks = aperture_banks(len)?;
    let cgb = header.cgb();
    let sgb = fact.map_or(header.sgb, |fact| fact.sgb);
    let label = fact.map_or_else(|| cgb.label(), |fact| fact.label(cgb));
    let hardware_fact = fact.filter(|_| options.board_override.is_none());
    let peripherals = hardware_fact.map_or_else(
        || header::peripherals(wiring.mapper),
        |fact| fact.peripherals,
    );
    let capabilities = Capabilities {
        cgb,
        sgb,
        battery: wiring.battery,
        rtc: hardware_fact.map_or_else(|| header::rtc(wiring.mapper), |fact| fact.rtc),
        peripherals,
    };
    let profile = BoardProfile {
        mapper: wiring.mapper,
        rom_bytes: len,
        rom_banks,
        ram_bytes: wiring.ram_bytes,
        battery: wiring.battery,
        cgb_flag: header.cgb_flag,
        header_checksum: header.checksum,
        preferred_model: if wiring.mapper == MapperKind::PocketSonar {
            PreferredModel::Dmg
        } else {
            fact.map_or_else(|| header.preferred_model(sgb), |fact| fact.preferred_model)
        },
        provenance,
        menu_at_start: wiring.mapper == MapperKind::Mmm01
            && tail.is_none()
            && matches!(head.get(0x147), Some(0x0b..=0x0d)),
        gbx_mapper_data: gbx.as_ref().map(|footer| footer.mapper_data),
    };
    Ok(Resolution {
        family: PayloadFamily::GbFamily,
        capabilities,
        label,
        profile,
        diagnostics,
        digests,
    })
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn compute_digests(bytes: Option<&[u8]>) -> Option<Digests> {
    bytes.map(|bytes| Digests {
        sha1: Sha1::digest(bytes).into(),
        sha256: Sha256::digest(bytes).into(),
    })
}

#[cfg(not(any(feature = "board-exceptions", feature = "identify")))]
const fn compute_digests(_bytes: Option<&[u8]>) -> Option<Digests> {
    None
}

fn aperture_banks(len: usize) -> Result<u16, ResolveError> {
    len.div_ceil(0x4000)
        .max(2)
        .checked_next_power_of_two()
        .and_then(|banks| u16::try_from(banks).ok())
        .ok_or(ResolveError::ImageTooLarge)
}

fn choose_wiring(
    head: &[u8],
    len: usize,
    header: header::Header,
    diagnostics: &mut Diagnostics,
    board_override: Option<BoardOverride>,
    fact: Option<Fact>,
    gbx: Option<&header::Gbx>,
) -> Result<(BoardOverride, Provenance), ResolveError> {
    if let Some(config) = board_override {
        if !config.mapper.supported() {
            return Err(ResolveError::UnsupportedMapper(UnsupportedMapper::Known(
                config.mapper,
            )));
        }
        Ok((config, Provenance::ExplicitOverride))
    } else if let Some(fact) = fact {
        Ok((fact.wiring()?, Provenance::FactTable(fact.sha1)))
    } else if let Some(gbx) = gbx {
        Ok((gbx.wiring()?, Provenance::GbxFooter))
    } else {
        header::wiring(head, len, header, diagnostics)
    }
}

fn tail_header(bytes: &[u8]) -> Option<&[u8; 0x50]> {
    let start = bytes.len().checked_sub(HEAD)? + 0x100;
    bytes[start..].first_chunk()
}

// The outer scanner can route a family even when no executable mapper exists.
#[cfg(feature = "identify")]
pub(crate) fn prefix_label(head: &[u8], len: u64, extension: Option<&str>) -> Option<LibraryLabel> {
    let len = usize::try_from(len).ok()?;
    if matches!(len, 256 | 1008 | 2304) {
        return None;
    }
    let head = &head[..head.len().min(len).min(HEAD)];
    let header = header::Header::parse(head, None);
    header::recognize(head, len, header, extension).ok()?;
    Some(header.cgb().label())
}
