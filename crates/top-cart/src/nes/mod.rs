// SPDX-License-Identifier: MPL-2.0
//! NES / Famicom cartridge images, board contract, and tier-1 boards.
//!
//! # Used in
//!
//! Cartridge container parsing, library scanning, archive-member probing,
//! staged board/timing/console resolution, machine identity construction,
//! durable battery-save import/export, and the tier-1 cartridge board
//! implementations for the NES / Famicom / Famicom Disk System family (M-NES,
//! epic `#353`) across `top-cart`, `top-content`, `top-core::nes`, and
//! `top-session`. Famicom Disk System disk images and drive/adapter hardware
//! (`C12`) and expansion audio synthesizers (`C9`: Sunsoft 5B, VRC6, VRC7,
//! MMC5, N163, FDS audio) are separate companion units that plug into the
//! board seam specified here \[1]\[2]\[10].
//!
//! # Overview
//!
//! Unlike cartridges with an internal ROM header (such as Mega Drive or Game
//! Boy), NES and Famicom cartridges carry no standardized in-ROM metadata:
//! PRG-ROM, CHR-ROM/CHR-RAM, PRG-RAM, nametable wiring (`CIRAM A10` / `/CS`),
//! and banking ASICs are physical PCB choices. Software therefore circulates
//! in wrapper containers (`iNES 1.0`, `NES 2.0`, `UNIF`) or as headerless
//! raw dumps identified solely by cryptographic hash \[1]\[3]\[4]\[5].
//!
//! **Strict separation of orthogonal resolution layers (Plan D6):**
//!
//! ```text
//! Layer            Owned meaning                                         Never drives
//! 1. Container     Byte envelope (iNES 1.0 / NES 2.0 / UNIF / Headerless) Hardware timing alone
//! 2. Timing        CPU/PPU clock family (NTSC / PAL / Dendy / MultiRegion) Console form factor
//! 3. Console       Physical host (NES vs Famicom; Vs/PC10 refused here)   Mapper wiring alone
//! 4. BoardProfile  Mapper, submapper, mirroring, RAM/NVRAM, bus conflicts  UI display shelf
//!                  and expansion-audio presence
//! 5. Identity      Immutable SHA-256 payload digest + resolved hardware   Filename or host path
//! ```
//!
//! **Board-to-console seam (Plan D4 & D6):** The cartridge interface in
//! `top-core::nes` is designed from day one to accommodate `MMC3`, `MMC5`,
//! and `FDS` without changing core bus signatures. It uses closed-enum
//! dispatch over concrete board variants on the hot path, separates full
//! CPU/PPU bus observation from address ownership and data driving, passes
//! monotonic CPU `M2` timestamps, exposes a side-effect-free `peek` path for
//! debuggers, and forwards expansion-audio register strobes to sibling audio
//! units owned by `top-core::nes` rather than embedding audio mixers inside
//! cartridge bank logic \[1]\[2]\[11].
//!
//! # Register / port map
//!
//! ## iNES 1.0 and NES 2.0 16-byte header (`$00–$0F`)
//!
//! ```text
//! Byte  Archaic iNES          iNES 1.0 (clean)              NES 2.0 ((b7 & $0C) == $08)
//! $00   $4E ('N')             $4E ('N')                     $4E ('N')
//! $01   $45 ('E')             $45 ('E')                     $45 ('E')
//! $02   $53 ('S')             $53 ('S')                     $53 ('S')
//! $03   $1A (MS-DOS EOF)      $1A (MS-DOS EOF)              $1A (MS-DOS EOF)
//! $04   PRG-ROM x 16 KiB      PRG-ROM x 16 KiB (0 -> 256)   PRG-ROM LSB (or exp/mul if b9[3:0]==$F)
//! $05   CHR-ROM x 8 KiB       CHR-ROM x 8 KiB (0 = CHR-RAM) CHR-ROM LSB (or exp/mul if b9[7:4]==$F)
//! $06   NNNN FTBM             NNNN FTBM                     NNNN FTBM
//!       7..4: mapper[3:0]     7..4: mapper[3:0]             7..4: mapper[3:0]
//!       3: 4-screen VRAM      3: 4-screen VRAM              3: 4-screen VRAM
//!       2: 512 B trainer      2: 512 B trainer ($7000-$71FF) 2: 512 B trainer ($7000-$71FF)
//!       1: battery present    1: battery present            1: battery/non-volatile memory present
//!       0: 0=H-mirr, 1=V-mirr 0: 0=H-mirr, 1=V-mirr         0: 0=H-mirr, 1=V-mirr (ignored if F=1)
//! $07   Ignored (dirty)       NNNN 00PV                     NNNN 10CC
//!                             7..4: mapper[7:4]             7..4: mapper[7:4]
//!                             3..2: 00                      3..2: 10 (NES 2.0 identifier)
//!                             1: PlayChoice-10              1..0: console type:
//!                             0: Vs. Unisystem                0=NES/FC/Dendy, 1=Vs, 2=PC10, 3=Ext(b13)
//! $08   Ignored               PRG-RAM x 8 KiB (0 -> 8 KiB)  SSSS MMMM
//!                                                           7..4: submapper[3:0] (0..15)
//!                                                           3..0: mapper[11:8] (12-bit mapper 0..4095)
//! $09   Ignored               .... ...T (0=NTSC, 1=PAL)     CCCC PPPP (CHR[11:8], PRG[11:8]; $F=exp)
//! $0A   Ignored               Unofficial TV/PRG-RAM byte    pppp PPPP (PRG-NVRAM, PRG-RAM shift)
//! $0B   Ignored               Must be $00                   cccc CCCC (CHR-NVRAM, CHR-RAM shift)
//! $0C   Ignored               Must be $00                   .... ..TT (0=NTSC,1=PAL,2=Multi,3=Dendy)
//! $0D   Ignored               Must be $00                   Vs: MMMM PPPP (hw, PPU) | Ext: .... CCCC
//! $0E   Ignored               Must be $00                   .... ..RR (misc ROM count, 0..3)
//! $0F   Ignored               Must be $00                   .DDD DDDD (default expansion device)
//! ```
//!
//! Shift-count formula for NES 2.0 bytes `$0A` and `$0B`: nibble `0` means `0`
//! bytes (absent); nibble `n` in `1..=14` means `64 << n` bytes (`128` B to
//! `1 MiB`); nibble `15` is reserved/invalid \[1]\[3].
//!
//! Exponent-multiplier formula when NES 2.0 byte `$09` nibble is `$F`: split
//! the corresponding count byte (`$04` or `$05`) into `exponent = count >> 2`
//! (`0..63`) and `multiplier = count & 3` (`0..3`); size in bytes is
//! `(2 * multiplier + 1) << exponent` (guarded against `u64` overflow and
//! validated against container length) \[1]\[2]\[3].
//!
//! ## UNIF container layout (32-byte header + chunks)
//!
//! ```text
//! Header (32 B)   $00..$03: ASCII "UNIF" | $04..$07: LE32 revision | $08..$1F: reserved ($00)
//! Chunk framing   4 B ASCII FourCC | 4 B LE32 payload length N | N B payload (no alignment pad)
//!
//! FourCC      Status       Payload format & loader meaning
//! MAPR        Required     NUL-terminated UTF-8 board string (e.g. "NES-SNROM", "HVC-UNROM")
//! PRG0..PRGF  PRG0 req.    Raw PRG-ROM chip images, concatenated in ascending hex index 0..F
//! CHR0..CHRF  Optional     Raw CHR-ROM chip images, concatenated in ascending hex index 0..F
//! MIRR        Optional     1 B: 0=H (A11), 1=V (A10), 2=1-screen A (GND), 3=1-screen B (VCC),
//!                          4=4-screen (EXT), 5=mapper-controlled (PCB)
//! BATR        Optional     1 B: non-zero indicates battery-backed RAM present
//! TVCI        Optional     1 B: 0=NTSC, 1=PAL, 2=NTSC+PAL (MultiRegion)
//! NAME        Optional     NUL-terminated UTF-8 display title (diagnostic metadata only)
//! DINF        Optional     204 B dump record: 100 B dumper, 1 B day, 1 B month, LE16 year,
//!                          100 B dumping software (diagnostic metadata only)
//! WRTR        Legacy       NUL-terminated dumper string (deprecated in favour of DINF; ignored)
//! PCKn/CCKn   Optional     Per-chip CRC32 checksums (optional integrity check; non-authoritative)
//! ```
//!
//! ## Board contract seam (console <-> cartridge in `top-core::nes`)
//!
//! ```text
//! Operation                 Direction        Contract / separation rule
//! observe_cpu(addr, rw, d,  Console -> Cart  Called on EVERY CPU cycle ($0000-$FFFF, incl. $2000-$2002
//!             m2_cycle)                      for MMC5 PPU snooping); never mutates host RAM/PPU/APU
//! read_cpu(addr, open_bus,  Console <-> Cart Ownership & readback strictly separate from observation:
//!          m2_cycle)                         returns Driven(u8) | Partial { value, mask } | OpenBus
//! write_cpu(addr, val,      Console -> Cart  Applies board bus-conflict AND where enabled before latch
//!           m2_cycle)                        commit; gates PRG-RAM writes by enable/write-protect bits
//! observe_ppu_addr(addr14,  Console -> Cart  Called on EVERY 14-bit PPU address-pin change (rendering
//!                  m2_cycle)                 fetches, $2006 2nd write, $2007 increment, rendering off);
//!                                            preserves raw $3000-$3EFF address before CIRAM mirroring
//! read_ppu(addr14, strobe)  Console <-> Cart Routes CHR-ROM/RAM, CIRAM A10 & /CS, or ExRAM/fill bytes;
//!                                            post-fetch latches (MMC2/4) update after byte is sampled
//! write_ppu(addr14, val)    Console -> Cart  Routes CHR-RAM, CIRAM, or ExRAM writes under board gating
//! tick_m2(m2_cycle)         Console -> Cart  Monotonic M2 timestamp step for cycle IRQs (FME-7, VRC4, FDS)
//! irq_asserted() -> bool    Cart -> Console  Active-low /IRQ wire-OR contribution (sampled by scheduler)
//! peek_cpu / peek_ppu       Debugger -> Cart Strictly side-effect-free (0 latch flips, 0 A12/IRQ clocks)
//! audio_strobe()            Cart -> Audio    Forwards register writes + M2 tick to sibling audio unit (D4)
//! nvram_dirty / commit      Cart -> Session  Tracks dirty pages; flushes ONLY confirmed durable writes
//! ```
//!
//! ## Tier-1 board register summary
//!
//! ```text
//! Mapper  Board / ASIC      Submappers     CPU register space        PRG / CHR granularity        IRQ / Mirroring
//! 0       NROM              0              None (optional $6000 RAM) 16K/32K fixed / 8K fixed     None / H or V pad
//! 1       MMC1 (SxROM)      0, 5 (SEROM)   $8000-$FFFF 5-bit serial  16K or 32K / 4K or 8K        None / 1A,1B,V,H
//! 2       UxROM             0, 1, 2        $8000-$FFFF (conflicts*)  16K + 16K fix / 8K CHR-RAM   None / H or V pad
//! 3       CNROM             0, 1, 2        $8000-$FFFF (conflicts*)  16K/32K fix / 8K CHR-ROM     None / H or V pad
//! 4       MMC3 / MMC6 /     0 (Sharp B/C), $8000-$FFFF even/odd      8K+8K+16K fix / 2K*2+1K*4    A12 scanline /
//!         MC-ACC            1 (MMC6),      (mask $E001)                                           V, H, or 4-screen
//!                           3 (MC-ACC),
//!                           4 (MMC3A/NEC)
//! 7       AxROM             0, 1, 2        $8000-$FFFF (conflicts*)  32K / 8K CHR-RAM             None / 1-screen A/B
//! 9       MMC2 (PxROM)      0              $A000-$FFFF (mask $F000)  8K + 24K fix / 4K+4K latched None / V or H
//! 10      MMC4 (FxROM)      0              $A000-$FFFF (mask $F000)  16K + 16K fix / 4K+4K latch  None / V or H
//! 11      Color Dreams      0, 1, 2        $8000-$FFFF (conflicts*)  32K / 8K CHR                 None / H or V pad
//! 21/22/  Konami VRC2 /     See VRC2/4     $8000-$FFFF (A0/A1 pins   8K+8K+16K fix / 8x 1K CHR    VRC4 scanline/cycle
//! 23/25   VRC4              table below    scrambled per submapper)  (VRC4 swaps $8000/$C000)     VRC2: V/H; VRC4:+1A/1B
//! 34      BNROM / NINA-001  0, 1 (NINA),   NINA: $7FFD-$7FFF (RAM)   32K / NINA 4K+4K, BNROM 8K   None / H or V pad
//!                           2 (BNROM)      BNROM: $8000-$FFFF (BC)                                (NINA: H pad)
//! 66      GxROM / MHROM     0, 1, 2        $8000-$FFFF (conflicts*)  32K / 8K CHR                 None / H or V pad
//! 69      Sunsoft FME-7     0              $8000-$9FFF cmd,          8K*3+8K fix + $6000 ROM/RAM  16-bit M2 down-cnt /
//!         (5B audio -> C9)                 $A000-$BFFF param         / 8x 1K CHR                  V, H, 1A, 1B
//! 71      Camerica BF909x   0, 1 (BF9097)  $C000-$FFFF PRG;          16K + 16K fix / 8K CHR-RAM   None / H,V or 1-scr
//!                                          $8000-$9FFF mirr (sub 1)                               (sub 1 Fire Hawk)
//! 206     DxROM / Namco 108 0              $8000-$9FFF (mask $E001)  8K+8K+16K fix / 2K*2+1K*4    None / H,V,4-scr pad
//! ```
//!
//! (`*` Bus conflicts are selected by NES 2.0 submapper: `1` = no conflicts,
//! `2` = bitwise AND conflicts; see §6 and `U-1143` for submapper `0` rules.)
//!
//! ## Konami VRC2 / VRC4 pin-wiring submapper table (Mappers 21, 22, 23, 25)
//!
//! All VRC2/VRC4 boards decode register groups on CPU `A15..A12` (`$8000–$F000`)
//! and route two lower CPU address lines to chip `A0` (register bit 0) and
//! `A1` (register bit 1) \[1]\[2]\[7]:
//!
//! ```text
//! Mapper  Submapper  Variant  Chip  Pin A0 (reg bit 0)  Pin A1 (reg bit 1)  Canonical offsets  Special notes
//! 21      1          VRC4a    VRC4  CPU A1              CPU A2              +$00,$02,$04,$06   IRQ + WRAM
//! 21      2          VRC4c    VRC4  CPU A6              CPU A7              +$00,$40,$80,$C0   IRQ + WRAM
//! 21      0          Legacy   VRC4  CPU A1 | A6         CPU A2 | A7         Combined OR        Labelled inferred
//! 22      0          VRC2a    VRC2  CPU A1              CPU A0              +$00,$02,$01,$03   CHR bank >> 1; no IRQ
//! 23      1          VRC4f    VRC4  CPU A0              CPU A1              +$00,$01,$02,$03   IRQ + WRAM
//! 23      2          VRC4e    VRC4  CPU A2              CPU A3              +$00,$04,$08,$0C   IRQ + WRAM
//! 23      3          VRC2b    VRC2  CPU A0              CPU A1              +$00,$01,$02,$03   1-bit latch; no IRQ
//! 23      0          Legacy   VRC4* CPU A0 | A2         CPU A1 | A3         Combined OR        Labelled inferred
//! 25      1          VRC4b    VRC4  CPU A1              CPU A0              +$00,$02,$01,$03   IRQ + WRAM
//! 25      2          VRC4d    VRC4  CPU A3              CPU A2              +$00,$08,$04,$0C   IRQ + WRAM
//! 25      3          VRC2c    VRC2  CPU A1              CPU A0              +$00,$02,$01,$03   1-bit latch; no IRQ
//! 25      0          Legacy   VRC4* CPU A1 | A3         CPU A0 | A2         Combined OR        Labelled inferred
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Container and image formats
//!
//! 1. **iNES 1.0 and archaic/dirty header cleaning (`consensus` \[1]\[3]).**
//!    - Valid iNES containers begin with the 4-byte magic `NES\x1A` (`$4E $45 $53 $1A`)
//!      and have a fixed 16-byte header followed by an optional 512-byte trainer
//!      (when byte 6 bit 2 is set, loaded into `$7000–$71FF` of PRG-RAM/work RAM
//!      if present), then PRG-ROM bytes, then CHR-ROM bytes \[1]\[3].
//!    - Header classification follows the `NESdev` clean-header hierarchy
//!      (`consensus` \[1]\[3]):
//!      - **NES 2.0:** `(byte7 & $0C) == $08` **and** the declared PRG + CHR +
//!        trainer (+ misc ROMs) size fits within the file (does not exceed the
//!        remaining payload length).
//!      - **Clean iNES 1.0:** `(byte7 & $0C) == $00` **and** bytes `$0C–$0F` are
//!        all `$00`. Mapper ID uses `(byte7 & $F0) | (byte6 >> 4)` (8-bit);
//!        byte 7 bits 0 and 1 identify Vs. System and PlayChoice-10 respectively;
//!        byte 9 bit 0 hints PAL when `1`.
//!      - **Archaic / dirty iNES (e.g., `"DiskDude!"`):** Any other header
//!        (such as `(byte7 & $0C) == $04`, where ASCII `'D'` = `$44`, or non-zero
//!        tool signatures in bytes `$0C–$0F`). Bytes `$07–$0F` are ignored and
//!        zeroed logically; mapper ID uses only the low nibble `byte6 >> 4`
//!        (`0..15`), and the loader emits a diagnostic warning that dirty header
//!        bytes were sanitized \[3]. Note: Mesen2 (`NesHeader.cpp:85-93`) checks
//!        only `(byte7 & $0C) == $00` without testing bytes `$0C–$0F` for zero;
//!        `TopEmu` applies the stricter `NESdev` zero check on `$0C–$0F` so trailing
//!        garbage whose byte 7 happens to have bits 3..2 == `00` cannot corrupt
//!        the upper mapper nibble (`consensus` \[1]\[3]).
//!    - In iNES 1.0 / archaic iNES, a PRG count byte of `0` represents `256`
//!      16 KiB units (`4 MiB`), matching Mesen2 (`NesHeader.cpp:120-121`), while
//!      a CHR count byte of `0` denotes CHR-RAM (no CHR-ROM present). A PRG-ROM
//!      size of `0` is rejected as an invalid image \[1].
//!    - Payload length validation: if `16 + trainer + prg_bytes + chr_bytes`
//!      exceeds file size, reject with a typed truncation error; if trailing
//!      bytes remain (and NES 2.0 byte 14 misc ROMs are `0`), accept the image
//!      with a warning diagnostic and hash the canonical payload (PRG + CHR
//!      excluding the 16-byte header, while keeping container digest metadata
//!      distinct) \[1]\[2].
//!
//! 2. **NES 2.0 full field semantics (`official` / `consensus` \[1]\[2]\[3]).**
//!    - **Mapper and submapper:** 12-bit mapper
//!      `((byte8 & $0F) << 8) | (byte7 & $F0) | (byte6 >> 4)` (`0..4095`) and
//!      4-bit submapper `byte8 >> 4` (`0..15`) \[1]\[2]\[3].
//!    - **PRG-ROM and CHR-ROM sizes:** When the low nibble of byte 9 (`PRG MSB`)
//!      is `$0..$E`, `prg_bytes = (((byte9 & $0F) << 8) | byte4) * 16384`. When
//!      `(byte9 & $0F) == $0F`, use exponent-multiplier notation:
//!      `e = byte4 >> 2`, `m = (byte4 & 3) * 2 + 1`, `prg_bytes = m << e`.
//!      CHR-ROM applies the same rule with `byte9 >> 4` and `byte5` using
//!      8192-byte units for `$0..$E` \[1]\[2]\[3]. Reject `e >= 60` or overflow
//!      exceeding the container size (deliberately stricter than Mesen2, which
//!      clamps exponents above 60 to 60 at `NesHeader.cpp:96-99`).
//!    - **PRG-RAM, PRG-NVRAM, CHR-RAM, CHR-NVRAM:** Byte 10 low nibble encodes
//!      volatile PRG-RAM, byte 10 high nibble encodes non-volatile PRG-NVRAM /
//!      EEPROM; byte 11 low nibble encodes volatile CHR-RAM, byte 11 high nibble
//!      encodes non-volatile CHR-NVRAM. Value `0` means `0` bytes; `1..=14`
//!      means `64 << n` bytes; `15` is rejected as invalid \[1]\[2]\[3]. In
//!      NES 2.0, RAM/NVRAM sizes are authoritative (zero means genuinely absent,
//!      unlike iNES 1.0 where omitted sizes default per board) \[1]\[3].
//!    - **Console type (byte 7 bits 1..0 and byte 13):**
//!      - `0`: Regular NES / Famicom / Dendy.
//!      - `1`: Nintendo Vs. System; byte 13 high nibble = Vs. hardware type
//!        (`0..6`), low nibble = Vs. PPU model (`2C03`/`2C04A–D`/`2C05A–E`)
//!        \[1]\[3]. Refused with a typed diagnostic pointing to `#315`.
//!      - `2`: Nintendo PlayChoice-10. Refused with a typed diagnostic pointing
//!        to `#316`.
//!      - `3`: Extended console type given by byte 13 bits 3..0 (`$0` regular,
//!        `$1` Vs., `$2` PC10, `$3` decimal-mode Famiclone, `$4` EPSM, `$5–$A`
//!        VT01/02/03/09/32/369, `$B` UMC UM6578, `$C` Famicom Network System,
//!        `$D–$F` reserved) \[1]\[2]\[3]. Values other than `$0` are refused
//!        with a typed extended-console diagnostic.
//!    - **CPU/PPU timing (byte 12 bits 1..0):** `0` = RP2C02 (`NTSC`), `1` =
//!      RP2C07 (`PAL`), `2` = `MultiRegion`, `3` = UA6538 (`Dendy`). Note that
//!      ares (`mia/medium/famicom.cpp:212-217`) leaves `Dendy` (`3`) unmapped,
//!      whereas Mesen2 (`NesHeader.cpp:32-36`) and NES 2.0 map all four values
//!      explicitly (`consensus` \[1]\[3]).
//!    - **Miscellaneous ROMs (byte 14 bits 1..0):** Count (`0..3`) of extra
//!      non-PRG/non-CHR ROM blocks appended after CHR-ROM (e.g., PlayChoice-10
//!      INST-ROM/PROM or embedded microcontroller ROMs) \[3]. Note that Mesen2
//!      (`iNesLoader.cpp:29-45`, consuming header fields without reading byte 14
//!      anywhere in the loader) does not parse byte 14 explicitly; `TopEmu`
//!      validates byte 14 and emits an unsupported-misc-ROM diagnostic when a
//!      board does not consume misc ROM blocks (`consensus` \[3]).
//!    - **Default expansion device (byte 15 bits 6..0):** Encodes expected
//!      controllers/peripherals (`$00` unspecified, `$01` standard NES/Famicom
//!      controllers, `$02` NES Four Score, `$03` Famicom 4-Player Adapter,
//!      `$08` Zapper, `$0B/$0C` Power Pad, `$0D/$0E` Family Trainer, `$0F` NES
//!      Arkanoid, `$10` Famicom Arkanoid, `$20` Famicom Data Recorder, `$23`
//!      Family BASIC Keyboard, etc. up to `$2D`+ \[1]\[3]). Unsupported
//!      peripherals surface a typed diagnostic without silently miswiring input.
//!
//! 3. **UNIF container format (`consensus` \[1]\[2]\[4]).**
//!    - Begins with 4-byte magic `"UNIF"` followed by a 4-byte LE revision and
//!      24 reserved bytes (`32` bytes total) \[1]\[2]\[4].
//!    - Remaining bytes are sequential chunks of `[4-byte FourCC][LE32 len][payload]`.
//!      Any truncated chunk header or out-of-bounds length fails validation.
//!    - `PRG0..PRGF` and `CHR0..CHRF` are concatenated in index order `0..15`.
//!      (Note ares `mia/medium/famicom.cpp:883-895` only parses `0..7`, whereas
//!      UNIF and Mesen2 `UnifLoader.cpp:79-95` support `0..F`.) At least one
//!      non-empty `PRGn` chunk and a non-empty `MAPR` chunk are required \[1]\[4].
//!    - **Board-name mapping contract:** Normalize `MAPR` by trimming NUL and
//!      whitespace, and map full board strings first (so board-specific hardware
//!      such as `NES-HKROM` -> `4.1` MMC6, `NES-SEROM`/`NES-SHROM`/`NES-SH1ROM`
//!      -> `1.5`, `NES-TKSROM`/`NES-TLSROM` -> `118`, `NES-TQROM` -> `119`,
//!      `CAMERICA-BF9097` -> `71.1`, `AVE-NINA-001` -> `34.1`, `NES-BNROM` ->
//!      `34.2`, `SUNSOFT-5B` -> `69` + `expansion_audio = true` vs
//!      `SUNSOFT-FME-7` -> `69` + `expansion_audio = false` preserve exact
//!      submapper and capability distinctions), then match stripped prefixes
//!      (`NES-`, `HVC-`, `UNL-`, `BTL-`, `BMC-`) for canonical board names
//!      (`NROM`/`NROM-128`/`NROM-256`/`RROM` -> `0`, `SAROM`..`SXROM` -> `1`,
//!      `UNROM`/`UOROM` -> `2`, `CNROM` -> `3`, `TBROM`..`TVROM` -> `4`,
//!      `ANROM`/`AMROM`/`AOROM` -> `7`, `PNROM`/`PEEOROM` -> `9`,
//!      `FJROM`/`FKROM` -> `10`, `MHROM`/`GNROM` -> `66`, `DRROM`/`DE1ROM` ->
//!      `206`) \[1]\[2]\[4]. Unrecognized `MAPR` strings fail with a typed
//!      unsupported-board diagnostic rather than falling back to NROM.
//!    - `MIRR` (`0..5`), `BATR` (non-zero -> battery), and `TVCI` (`0` NTSC,
//!      `1` PAL, `2` `MultiRegion`) populate container metadata; `NAME`, `DINF`,
//!      and deprecated `WRTR` are non-authoritative metadata only \[1]\[4].
//!
//! 4. **Headerless dumps (`project contract`, compare \[1]\[2]).**
//!    - Raw dumps lacking `"NES\x1A"` or `"UNIF"` magic are **never** classified
//!      by file length, PRG/CHR byte patterns, or 6502 reset-vector heuristics.
//!    - A headerless dump is accepted by the NES loader **only** when its
//!      full-payload cryptographic digest (`SHA-256`, or `SHA-1` for MAME/No-Intro
//!      fact-table interoperability) matches a verified entry in the hash table.
//!    - Whereas Mesen2 (`RomLoader.cpp:63-69`) looks up headerless files by
//!      32-bit CRC32, `TopEmu` requires cryptographic SHA-256/SHA-1 identity to
//!      eliminate collision risk (`project contract`).
//!
//! ## 2. Staged loader rules (Plan D6)
//!
//! 1. **Stage 1 — Container validation and family classification (`project contract`).**
//!    - Validate container framing and classify as `NesContainer::INes1`,
//!      `NesContainer::Nes2`, `NesContainer::Unif`, or `NesContainer::Headerless`
//!      (only on verified hash match).
//!    - Preserve `crates/top-cart/src/identify.rs:198-199` (`Foreign::OtherSystem("NES")`)
//!      for non-NES callers and preserve `Foreign::OtherSystem` refusal for any
//!      payload the NES loader cannot validate (including archives, disc images,
//!      other consoles, `NSF`/`NSFE`/`STBX` audio/study containers, or raw
//!      unrecognized binaries). FDS images (`FDS\x1A` / `\x01*NINTENDO-HVC*`)
//!      are classified distinctly and routed to the `C12` FDS loader rather than
//!      the cartridge board loader \[1].
//!
//! 2. **Stage 2 — Independent resolution of `timing` and `console` (Plan D6).**
//!    - `Timing` (`Ntsc`, `Pal`, `Dendy`, `MultiRegion`) and `Console` (`Nes`,
//!      `Famicom`) are resolved as **two separate fields**, never collapsed into
//!      a single enum like Mesen2's `GameSystem` (`NesHeader.cpp:29-70`).
//!    - Strict precedence order (highest to lowest):
//!      1. **Explicit user choice** (per-game override or host setting).
//!      2. **Verified hash correction** (keyed by full PRG+CHR payload SHA-256).
//!         A hash correction row may override **only** these hardware metadata
//!         fields (and never ROM payload bytes):
//!         - `board` / `mapper` / `submapper`
//!         - `timing` (`Ntsc` / `Pal` / `Dendy` / `MultiRegion`)
//!         - `console` (`Nes` / `Famicom`)
//!         - `mirroring` (`Horizontal` / `Vertical` / `SingleScreenA` /
//!           `SingleScreenB` / `FourScreen` / `MapperControlled`)
//!         - `prg_ram_bytes`, `prg_nvram_bytes`, `chr_ram_bytes`,
//!           `chr_nvram_bytes`, `battery`
//!         - `bus_conflicts` (`bool`)
//!         - `expansion_audio` (`bool`)
//!         - `default_expansion_device`
//!           Hash correction rows follow the **ADR-0015 A-SG** two-tier policy
//!           (`docs/adr/0015-sms-gg-family.md` §"System resolution, board
//!           resolution and persistence") \[10]:
//!         - **Board-evidence exception:** ties the payload SHA-256 to confirmed
//!           PCB/cartridge wiring (e.g., `NesCartDB` / No-Intro / MAME `nes.xml`
//!           PCB record).
//!         - **Provisional compatibility exception:** allowed only when no
//!           structural rule (such as NES 2.0 header bytes) can decide, PCB
//!           evidence for that payload is unavailable, and a repeatable test
//!           demonstrates failure on the default wiring and recovery on the
//!           selected wiring under identical inputs. Each provisional row must
//!           record full SHA-256, issue/build, observed failure/recovery class,
//!           and a linked unknown; UI/logs report "chosen by compatibility
//!           exception" and permit explicit override. **Retirement rules:**
//!           promote to board-evidence once PCB wiring is confirmed, replace
//!           when a structural rule can decide, or remove if the observation
//!           stops reproducing.
//!      3. **NES 2.0 header bytes 7, 12, and 15** (and UNIF `TVCI` when UNIF):
//!         - Byte 7 (+ byte 13): console class (`Regular` vs refused Vs/PC10/Ext).
//!         - Byte 12 bits 1..0: `Timing` (`0` = `Ntsc`, `1` = `Pal`, `2` =
//!           `MultiRegion`, `3` = `Dendy`).
//!         - Byte 15 bits 6..0: `default_expansion_device` — Famicom-only
//!           expansion devices (such as `$03` 4-Player Adapter, `$0D/$0E`
//!           Family Trainer, `$10` Famicom Arkanoid, `$12` Konami Hyper Shot,
//!           `$13` Pachinko, `$14` Exciting Boxing, `$15` Jissen Mahjong, `$16`
//!           Party Tap, `$17` Oeka Kids Tablet, `$20` Data Recorder, `$21`
//!           Turbo File, `$23` Family BASIC Keyboard) select `Console::Famicom`,
//!           while NES-only devices (`$02` Four Score, `$0B/$0C` Power Pad,
//!           `$0F` NES Arkanoid) select `Console::Nes` \[1]\[3].
//!      4. **Deterministic default:**
//!         - `Timing::MultiRegion` resolves to effective runtime timing `Ntsc`
//!           (unless user selected `Pal` or `Dendy`).
//!         - Ambiguous `Ntsc` console resolves to `Console::Famicom` when
//!           verified region metadata is Japan **or** the resolved board has
//!           `expansion_audio == true`; otherwise `Console::Nes`.
//!         - `Pal` resolves to `Console::Nes`; `Dendy` resolves to Famicom-style
//!           controller/expansion profile under `Timing::Dendy`.
//!         - **Never sniff filenames** for `(E)`, `(Europe)`, `(J)`, or `(Vs)`
//!           tags (unlike Mesen2 `RomLoader.cpp:82-92`, which mutates system
//!           selection from filename substrings; filename metadata is forbidden
//!           from influencing machine identity in `TopEmu`).
//!
//! 3. **Stage 3 — Board selection and provenance (`project contract`).**
//!    - **Explicit board override:** validated against image geometry (PRG-ROM
//!      size non-zero and within board addressing capability, CHR-ROM vs CHR-RAM
//!      compatibility, trainer fit into PRG-RAM, valid RAM/NVRAM extents). Any
//!      incompatible override fails atomically with a typed geometry error.
//!    - **Automatic selection:** uses verified hash correction, NES 2.0 mapper +
//!      submapper, or UNIF `MAPR` mapping with provenance `HashVerified`,
//!      `Nes2Header`, or `UnifBoard`.
//!    - **iNES 1.0 inference:** whenever board selection, submapper defaults
//!      (e.g., Mapper 34 `BNROM` vs `NINA-001` from `chr_rom_bytes > 0`, Mapper
//!      2/3/7/66 bus conflicts, VRC2/4 submapper `0` combined-OR pin decode,
//!      implicit 8 KiB WRAM/CHR-RAM sizes, or `Timing` from iNES 1.0 byte 9)
//!      relies on legacy iNES 1.0 heuristics without a verified hash entry, the
//!      resolved profile MUST tag provenance as **`Inferred`** so UI, logs, and
//!      compatibility sweeps distinguish inferred runs from verified headers.
//!
//! 4. **Stage 4 — Typed diagnostics and refusals (`project contract`).**
//!    - Return distinct, structured error variants (never silent NROM fallback)
//!      for:
//!      - `UnsupportedConsole::VsSystem { ppu, hardware }` (tracked in `#315`)
//!      - `UnsupportedConsole::PlayChoice10` (tracked in `#316`)
//!      - `UnsupportedConsole::Extended(code)` (e.g., EPSM, `VTxx`, UM6578, FNS)
//!      - `UnsupportedBoard { mapper, submapper }` / `UnsupportedUnifBoard(String)`
//!      - `UnsupportedSubmapper { mapper, submapper }` (explicitly refuses
//!        unknown/unqualified submappers rather than guessing)
//!      - The text of the two refusals above names the board family when the
//!        header census knows it (`loader/families.rs`, `#2131`).
//!      - `UnsupportedPeripheral(code)` (warning or refusal per host policy)
//!      - `InvalidImage` (truncated, zero PRG, invalid shift `15`, bad UNIF chunk)
//!      - `Foreign::OtherSystem` (preserved for any non-NES / unvalidated input)
//!
//! 5. **Stage 5 — Immutable machine identity (`project contract`).**
//!    - Every constructed NES session records in its savestate/replay/netplay
//!      identity: full payload `SHA-256`, container type, resolved `Timing`,
//!      `Console`, `BoardId` (mapper + submapper / variant), initial/fixed
//!      `Mirroring`, `prg_ram_bytes`, `prg_nvram_bytes`, `chr_ram_bytes`,
//!      `chr_nvram_bytes`, `battery`, `bus_conflicts`, `expansion_audio`,
//!      `default_expansion_device`, cold-boot preset version, and behaviour
//!      epoch. Filename and resolver provenance remain diagnostic only \[10].
//!
//! ## 3. Board contract (MMC3, MMC5, and FDS ready from day one)
//!
//! 1. **CPU bus observation vs ownership (`consensus` \[1]\[2]\[11]).**
//!    - The CPU bus delivers `observe_cpu(addr, rw, data, m2_cycle)` to the
//!      cartridge on **every** CPU bus cycle across the full 16-bit space
//!      `$0000–$FFFF` — explicitly including internal PPU registers `$2000–$2002`
//!      (mirrored through `$3FFF`). `MMC5` physically snoops CPU writes to
//!      `$2000` (sprite height bit 5) and `$2001` (rendering enable bits 4..3)
//!      and reads of `$2002` / reset vectors to synchronize its scanline counter
//!      and split-screen/8x16 sprite bank switching (`MMC5.h:185,340,369`,
//!      `Mmc5MemoryHandler.h:26-30`) \[1].
//!    - **Address ownership and data driving** are strictly separate from
//!      observation:
//!      - For `$0000–$401F`, internal RAM, PPU, and APU own the bus; the
//!        cartridge observes only and never drives readback data.
//!      - For `$4020–$FFFF` (`FDS` registers start at `$4020`, `MMC5` registers
//!        at `$5000–$5FFF`, PRG-RAM at `$6000–$7FFF`, PRG-ROM at `$8000–$FFFF`),
//!        the cartridge returns either `Driven(byte)`, `Partial { value, mask }`
//!        (for open-bus-mixed registers such as VRC2's 1-bit latch at `$6000`
//!        driving only D0, or FDS status registers), or `OpenBus` (passing the
//!        CPU's last data-bus byte unchanged) \[1]\[2].
//!    - **Bus-conflict resolution:** When a board with `bus_conflicts == true`
//!      receives a CPU write to a ROM-mapped register address (`$8000–$FFFF`),
//!      the effective data byte latched by the mapper is `written_byte & rom_byte`,
//!      where `rom_byte` is the PRG-ROM byte currently mapped at `addr`
//!      (`BaseMapper.cpp:887-893`) \[1]. A debugger watchpoint hook may report
//!      `written_byte != rom_byte` without mutating emulation state.
//!
//! 2. **PPU bus address observation vs data routing (`hw-measured` / `consensus` \[1]\[2]).**
//!    - The PPU invokes `observe_ppu_addr(addr14, m2_cycle)` on **every**
//!      transition of the 14-bit external PPU address bus (`A13..A0`), not only
//!      on `/RD` or `/WR` strobes. In particular, when rendering is disabled (or
//!      during `VBlank` lines `240–260`), the PPU places its internal VRAM address
//!      register `v` directly onto `A13..A0` on:
//!      - the second write to `$2006` (after the 2–3 dot `t -> v` update delay),
//!      - every `$2007` read or write auto-increment (`+1` or `+32`),
//!      - transitioning from rendering enabled to disabled via `$2001` (`NesPpu.cpp:1414,1438,1489`) \[1].
//!        `MMC3`'s `A12` scanline counter depends directly on these address-only
//!        transitions (`mmc3_test_2` test 3 `3-A12_clocking.nes`) \[1]\[9].
//!    - Raw addresses in `$3000–$3EFF` MUST be delivered to `observe_ppu_addr`
//!      before CIRAM nametable mirroring maps them onto `$2000–$2EFF`, so `A12`
//!      (`$1000`) edges are never distorted (`NesPpu.cpp:647-652`, `BaseMapper.cpp:799-805`) \[1].
//!    - Data routing (`read_ppu` / `write_ppu`) is driven by `/RD` and `/WR`
//!      strobes separately from address observation, allowing boards to:
//!      - map CHR-ROM and/or CHR-RAM across `$0000–$1FFF`,
//!      - drive `CIRAM A10` and `CIRAM /CS` for horizontal, vertical,
//!        single-screen A/B, or 4-screen cart VRAM mirroring (`$2000–$3EFF`),
//!      - supply per-tile `ExRAM` nametable bytes, fill-mode bytes, or
//!        substituted attribute bytes (`MMC5`),
//!      - update post-fetch tile latches (`MMC2` / `MMC4`) **after** the
//!        triggering byte has been returned on `/RD`.
//!
//! 3. **M2 timestamps, `/IRQ`, `peek`, and closed-enum composition (`project contract` \[1]\[11]).**
//!    - **M2 timestamps:** Every CPU cycle advances a monotonic `u64` M2 cycle
//!      counter supplied to the board. Boards use it for cycle-counting IRQs
//!      (`FME-7`, `VRC4`, `FDS`), `A12` M2-low duration filtering (`MMC3`), and
//!      consecutive-write suppression (`MMC1`). No wall-clock time or host RNG
//!      is ever permitted inside `top-core`.
//!    - **`/IRQ` output:** The board exposes a level-sensitive boolean
//!      `irq_asserted()` representing its active-low `/IRQ` open-collector wire
//!      contribution; `top-core::nes` wire-ORs it with APU frame and DMC IRQ
//!      sources.
//!    - **Side-effect-free `peek`:** `peek_cpu(addr)` and `peek_ppu(addr)` read
//!      mapped ROM/RAM/nametable bytes for the debugger and memory viewer with
//!      **zero** side effects — never clocking `A12`, flipping `MMC2`/`MMC4`
//!      latches, clearing IRQs, advancing `MMC5` fetch state, or stepping `FDS`
//!      disk positions (`BaseMapper.cpp:866-880,944-950`) \[1].
//!    - **Closed enum dispatch and sibling expansion audio (Plan D4):**
//!      `top-core::nes` dispatches cartridge operations through a closed enum
//!      over concrete board structs (no per-cycle `dyn Trait` vtable indirection).
//!      Expansion audio generators (`Sunsoft5bAudio`, `Vrc6Audio`, `Vrc7Audio`,
//!      `Mmc5Audio`, `N163Audio`, `FdsAudio` — implemented in `C9`/`C12`) live
//!      as sibling units in `top-core::nes`, receiving forwarded register write
//!      strobes and M2 clocks from the board when `expansion_audio == true`.
//!
//! ## 4. Persistence and battery-backed RAM rules
//!
//! 1. **Volatile vs non-volatile geometry (`consensus` \[1]\[10]).**
//!    - Only regions explicitly classified as non-volatile (`prg_nvram_bytes > 0`
//!      or `chr_nvram_bytes > 0` in NES 2.0, or `battery == true` with board
//!      save RAM in iNES 1.0 / UNIF / verified hash) create durable save files.
//!    - Volatile `PRG-RAM` and `CHR-RAM` belong exclusively to savestates
//!      (`Slot` / `Positional` / `File`) and emit zero bytes on durable save
//!      paths (`RETRO_MEMORY_SAVE_RAM` length `0` when no battery is present)
//!      \[10].
//!    - Save file size must equal the resolved non-volatile region size
//!      (`prg_nvram_bytes`, with separate `.chr.sav` or typed chunk for
//!      `chr_nvram_bytes` if present). Save keys bind `(family = NES, full
//!      payload SHA-256, non-volatile geometry / mapper aperture)` so changing
//!      host display settings or filenames shares the same save while different
//!      RAM geometries remain isolated \[10].
//!
//! 2. **Confirmed-write durability and dirty tracking (`project contract` \[10]).**
//!    - Cartridge writes to enabled, non-write-protected NVRAM set a dirty flag
//!      (tracked per page/region in machine state).
//!    - Only **confirmed durable writes** at committed frame/session boundaries
//!      may flush to host storage. Speculative run-ahead, lookahead, rewind, or
//!      rolled-back execution frames must NEVER write to disk (ADR-0003 §10,
//!      ADR-0015) \[10].
//!    - Power-on fill for volatile RAM and virgin (uncreated) NVRAM uses a
//!      deterministic, versioned cold-boot byte (`$00` default; see `U-1147`),
//!      never host randomness.
//!    - **Deferred non-volatile media:** Serial EEPROMs (e.g., Bandai `LZ93D50`
//!      `24C01`/`24C02` on Mappers `16`/`157`/`159`) are deferred to `C10` /
//!      tier-2 boards. Famicom Disk System writable disk deltas use a separate
//!      sidecar patch/delta format cross-referenced to `C12` rather than raw
//!      SRAM persistence \[1].
//!
//! ## 5. Expansion-audio board gating notes (audio gated to C9)
//!
//! 1. **Mapper 69 — Silent Sunsoft FME-7 / 5A vs audible Sunsoft 5B (`hw-measured` \[6]).**
//!    - Sunsoft `FME-7`, `5A`, and `5B` share iNES Mapper 69 and identical
//!      banking/IRQ registers (`$8000–$BFFF`). Only the `Sunsoft 5B` ASIC
//!      (used commercially by *Gimmick!*) populates the internal YM2149F-derived
//!      PSG core and external cartridge audio mixing circuit (`$C000–$FFFF`).
//!    - Standard `FME-7` and `5A` boards (*Batman: Return of the Joker*,
//!      *Hebereke*, *Ufouria*, *Gremlins 2*) are electrically silent on
//!      `$C000–$FFFF`. Board identity therefore carries an explicit
//!      `expansion_audio: bool` capability flag: `false` for silent `FME-7`/`5A`
//!      boards (ignoring `$C000–$FFFF` audio strobes and NOT triggering the
//!      Famicom auto-console heuristic) and `true` for `5B` boards (forwarding
//!      `$C000–$FFFF` strobes to the sibling `C9` 5B audio unit once C9 lands).
//!      Note that both Mesen2 (`SunsoftFme7.h:28,128-130`) and ares
//!      (`sunsoft-5b.cpp:110-118`) unconditionally instantiate the 5B synth on
//!      Mapper 69; `TopEmu` gates it by board capability.
//!
//! 2. **Mapper 85 — Konami VRC7 boards lacking audio circuitry (`hw-measured` \[6]).**
//!    - Although `VRC7` is a tier-2 mapper (audio gated to `C9`), its board
//!      gating rule belongs to the same `expansion_audio` contract: *Lagrange
//!      Point* populates the 3.58 MHz ceramic resonator and analog mix circuit
//!      for the internal OPLL-derived FM synth (`expansion_audio = true`),
//!      whereas *Tiny Toon Adventures 2: Trouble in Wackyland* uses a `VRC7`
//!      chip on a PCB that omits the oscillator and audio mix path
//!      (`expansion_audio = false`, silent on `$9010`/`$9030`) \[6]. Never infer
//!      expansion audio presence solely from the mapper number when silent PCB
//!      variants exist.
//!
//! ## 6. Tier-1 board specifications
//!
//! ### 6.1 Mapper 0 — `NROM` (`consensus` \[1]\[2]\[6])
//!
//! - **PRG-ROM:** `16 KiB` (`NROM-128`, mirrored across `$8000–$BFFF` and
//!   `$C000–$FFFF`) or `32 KiB` (`NROM-256`, linear across `$8000–$FFFF`)
//!   (`NROM.h:8-17`, `hvc-nrom.cpp:27-32`) \[1]\[2].
//! - **CHR:** `8 KiB` fixed CHR-ROM or `8 KiB` CHR-RAM at PPU `$0000–$1FFF`.
//! - **Mirroring:** Hardwired horizontal or vertical solder pads (never
//!   software-switchable).
//! - **Optional Family BASIC WRAM:** Standard `NROM` has no `$6000–$7FFF` RAM
//!   (returns CPU open bus). When NES 2.0 byte 10 or a verified hash entry
//!   declares `2 KiB`, `4 KiB`, or `8 KiB` of PRG-RAM/PRG-NVRAM (e.g., *Family
//!   BASIC* `2 KiB` / `4 KiB` battery-backed RAM), map it at `$6000–$7FFF`
//!   mirrored to fill the `8 KiB` window \[1]\[2]\[6].
//! - **Bus conflicts / IRQ / Registers:** None; writes to `$8000–$FFFF` have no
//!   effect.
//!
//! ### 6.2 Mapper 1 — `MMC1` / `SxROM` (`consensus` \[1]\[2]\[6], edge details `U-1140`)
//!
//! - **Serial shift interface (`$8000–$FFFF`):**
//!   - 5-bit shift register (`SR`) and write counter (`0..4`).
//!   - **Consecutive-write filter:** On a read-modify-write instruction (e.g.,
//!     `INC $E000`), the 6502 performs two writes on consecutive CPU cycles.
//!     `MMC1` ignores a write occurring on the immediately following CPU M2
//!     cycle (`m2_cycle - last_write_cycle < 2`). In Mesen2 (`MMC1.h:201-210`),
//!     a write with bit 7 set (`reset`) bypasses the filter (required by
//!     *Shinsenden*), whereas ares (`hvc-sxrom.cpp:162-164`) suppresses all
//!     consecutive writes including reset. `TopEmu` adopts Mesen2's baseline
//!     (`single-source (Mesen2)`) and tracks silicon confirmation in `U-1140`.
//!   - **Bit 7 = `1` (reset):** Clears shift count (`0`) and shift register,
//!     and forces Control bits 3..2 to `11` (`PRG mode 3`: `$8000` switchable,
//!     `$C000` fixed to last bank). Other Control bits and bank registers are
//!     unchanged (`MMC1.h:34-43`, `hvc-sxrom.cpp:166-169`) \[1]\[2].
//!   - **Bit 7 = `0` (data):** Shifts `bit 0` into bit 4 of the 5-bit shift
//!     register (`sr = (sr >> 1) | ((val & 1) << 4)`). On the 5th write, the
//!     address of that 5th write selects the target internal register via
//!     `addr & $E000`, commits the 5-bit value, and resets the shift register
//!     \[1]\[2].
//! - **Internal registers (5-bit values):**
//!   - **`$8000–$9FFF` (Control):**
//!     - Bits 1..0 — Mirroring: `0` = 1-screen A (`$2000`), `1` = 1-screen B
//!       (`$2400`), `2` = Vertical, `3` = Horizontal.
//!     - Bits 3..2 — PRG ROM bank mode: `0` or `1` = 32 KiB mode at `$8000–$FFFF`
//!       (bank = `prg_reg & $FE`); `2` = fix first 16 KiB bank (`0`) at `$8000`,
//!       switch 16 KiB at `$C000`; `3` = switch 16 KiB at `$8000`, fix last
//!       16 KiB bank (`$0F`) at `$C000`.
//!     - Bit 4 — CHR bank mode: `0` = single 8 KiB bank at `$0000–$1FFF`
//!       (`chr0 & $1E`); `1` = two independent 4 KiB banks (`chr0` at `$0000`,
//!       `chr1` at `$1000`).
//!   - **`$A000–$BFFF` (CHR bank 0):** 5-bit bank select `chr0` (`0..31`).
//!   - **`$C000–$DFFF` (CHR bank 1):** 5-bit bank select `chr1` (`0..31`,
//!     ignored in 8 KiB CHR mode).
//!   - **`$E000–$FFFF` (PRG bank & RAM disable):**
//!     - Bits 3..0 — 4-bit PRG bank (`0..15`).
//!     - Bit 4 — PRG-RAM chip-enable disable on `MMC1B`/`MMC1C` (`0` = enabled,
//!       `1` = disabled, returning CPU open bus in Mesen2 `BaseMapper.cpp:854-864` vs
//!       `$00` in ares `hvc-sxrom.cpp:134-141`; see `U-1140`). On **`MMC1A`** (also
//!       assigned iNES Mapper `155`, `MMC1_155.h:7-12`), PRG-RAM is always
//!       enabled \[1]\[2], and bit 4 changes the fixed bank instead (quirk 5 of
//!       `mmc1.rs`).
//! - **Board wiring variants (`SxROM` family):**
//!   - **`SEROM` / `SHROM` / `SH1ROM` (NES 2.0 Submapper 5):** Fixed 32 KiB
//!     PRG-ROM (`PRG A14` wired directly to `CPU A14`; PRG banking bits ignored)
//!     (`MMC1.h:153-156`) \[1]\[5].
//!   - **`SNROM`:** 8 KiB CHR-RAM + 8 KiB PRG-RAM; on real PCBs `CHR A16`
//!     (bit 4 of CHR bank register) acts as an additional active-low PRG-RAM
//!     enable (`bit 4 == 1` disables PRG-RAM; implemented in ares
//!     `hvc-sxrom.cpp:136-138,152-154`, omitted in Mesen2 `MMC1.h`; see `U-1140`).
//!   - **`SOROM`:** 16 KiB PRG-RAM split into two 8 KiB chips selected by CHR
//!     bit 3 (`CHR A15`): in Mesen2 (`MMC1.h:136-139`), bit 3 = `0` selects the
//!     8 KiB battery-backed save RAM and bit 3 = `1` selects the 8 KiB volatile
//!     work RAM (`single-source (Mesen2)`, `U-1140`).
//!   - **`SUROM`:** 512 KiB PRG-ROM + 8 KiB CHR-RAM + 8 KiB PRG-RAM; CHR bit 4
//!     (`CHR A16`) selects the outer 256 KiB PRG-ROM half (`PRG A18`)
//!     (`MMC1.h:123-129`) \[1].
//!   - **`SXROM`:** 512 KiB PRG-ROM + 8 KiB CHR-RAM + 32 KiB PRG-RAM; CHR bits
//!     3..2 select one of four 8 KiB PRG-RAM banks and CHR bit 4 selects the
//!     outer 256 KiB PRG-ROM half (`MMC1.h:133-135`, `hvc-sxrom.cpp:103-105,111-113`)
//!     \[1]\[2].
//! - **Power-on state:** Control bits 3..2 forced to `11` (`PRG mode 3`); on
//!   `MMC1B` WRAM defaults disabled (`$E000.4 = 1`) (`MMC1.h:186-194`); see
//!   `U-1147`.
//!
//! ### 6.3 Mapper 2 — `UxROM` (`consensus` \[1]\[2]\[5])
//!
//! - **Registers (`$8000–$FFFF`):** Single write register selects the 16 KiB
//!   PRG-ROM bank at `$8000–$BFFF` (low bits modulo PRG bank count; 3 bits on
//!   `UNROM`, 4 bits on `UOROM`, up to 8 bits for oversize). `$C000–$FFFF` is
//!   permanently fixed to the last 16 KiB bank (`-1`) (`UNROM.h:8-25`,
//!   `hvc-uxrom.cpp:42-55`) \[1]\[2].
//! - **CHR & Mirroring:** Fixed 8 KiB CHR-RAM (or CHR-ROM if supplied);
//!   hardwired H/V mirroring.
//! - **Bus conflicts by submapper:** Submapper `1` = no bus conflicts;
//!   Submapper `2` = bitwise AND bus conflicts (`UNROM.h:20`); Submapper `0` =
//!   no conflicts by default (`inferred`, unless overridden by verified hash;
//!   see `U-1143`).
//! - **Power-on state:** `$8000` bank `0`, `$C000` last bank (`-1`).
//!
//! ### 6.4 Mapper 3 — `CNROM` (`consensus` \[1]\[2]\[5])
//!
//! - **Registers (`$8000–$FFFF`):** Single write register selects an 8 KiB
//!   CHR-ROM bank at PPU `$0000–$1FFF` (2 bits on standard 32 KiB `CNROM`,
//!   full byte modulo CHR bank count for oversize) (`CNROM.h:8-22`,
//!   `hvc-cnrom.cpp:43-48`) \[1]\[2].
//! - **PRG & Mirroring:** Fixed 16 KiB (mirrored) or 32 KiB PRG-ROM; hardwired
//!   H/V mirroring.
//! - **Bus conflicts by submapper:** Submapper `1` = no conflicts; Submapper
//!   `2` = bitwise AND conflicts (`CNROM.h:17`); Submapper `0` = Mesen2
//!   defaults to no conflicts unless overridden by DB (ares `hvc-cnrom.cpp:43-48`
//!   always enables AND conflicts). `TopEmu` follows Mesen2 for submapper `0`
//!   (`inferred`) and relies on NES 2.0 submapper `2` or verified hash rows
//!   for conflict-dependent titles such as *Cybernoid* (`U-1143`).
//!
//! ### 6.5 Mapper 4 — `MMC3` / `MMC6` / `MC-ACC` (`hw-measured` / `consensus` \[1]\[2]\[5]\[6]\[9])
//!
//! - **Register map (decoded by `addr & $E001` across `$8000–$FFFF`):**
//!   - **`$8000` (even) — Bank select:**
//!     - Bits 2..0: target bank register `R0..R7` for `$8001`.
//!     - Bit 5: `MMC6` only (submapper 1) — master PRG-RAM enable (`1` = enable
//!       `$7000–$7FFF` decode and `$A001` protection; `0` = disable) \[1]\[2].
//!     - Bit 6: PRG ROM bank mode (`0`: `$8000=R6`, `$A000=R7`, `$C000=-2`,
//!       `$E000=-1`; `1`: `$8000=-2`, `$A000=R7`, `$C000=R6`, `$E000=-1`).
//!     - Bit 7: CHR A12 inversion (`0`: 2 KiB `R0`/`R1` at `$0000–$0FFF` and
//!       1 KiB `R2–R5` at `$1000–$1FFF`; `1`: 1 KiB `R2–R5` at `$0000–$0FFF`
//!       and 2 KiB `R0`/`R1` at `$1000–$1FFF`).
//!   - **`$8001` (odd) — Bank data:** Updates `R[bank_select]`. `R0` and `R1`
//!     ignore bit 0 (`value & $FE`, aligning 2 KiB banks); `R6` and `R7` use
//!     bits 5..0 (`value & $3F`, up to 512 KiB PRG-ROM) (`MMC3.h:215-222`,
//!     `hvc-txrom.cpp:113-123`) \[1]\[2].
//!   - **`$A000` (even) — Mirroring:** Bit 0: `0` = Vertical, `1` = Horizontal.
//!     Ignored when 4-screen VRAM is indicated by container/board (`TVROM` /
//!     `TR1ROM`) (`MMC3.h:81-88`) \[1].
//!   - **`$A001` (odd) — PRG-RAM protect:**
//!     - Standard `MMC3` (submappers 0, 3, 4): bit 7 = chip enable (`1` =
//!       enabled, `0` = disabled/open bus); bit 6 = write protect (`1` =
//!       read-only when enabled, `0` = read/write) (`MMC3.h:157-175`) \[1]\[2].
//!     - **`MMC6` (submapper 1, `HVC-HKROM`):** `1 KiB` internal PRG-RAM at
//!       `$7000–$73FF`, mirrored four times across `$7000–$7FFF`, split into
//!       two independent 512-byte halves (`$7000–$71FF` low half, `$7200–$73FF`
//!       high half) gated by `$8000` bit 5 (`MMC3.h:142-156`,
//!       `hvc-hkrom.cpp:44-53,70-76,79-87,104-110`) \[1]\[2]:
//!       - Bit 4: low half write enable (requires bit 5 also set on hardware)
//!       - Bit 5: low half read enable
//!       - Bit 6: high half write enable (requires bit 7 also set on hardware)
//!       - Bit 7: high half read enable
//!       - Divergent readback/clear behaviour between Mesen2 (open bus on any
//!         disabled half; retains `$A001`) and ares (`$00` when the other half
//!         is readable, open bus when both disabled; clears `$A001` when
//!         `$8000.5 = 0`) is tracked in `U-1142`.
//!   - **`$C000` (even) — IRQ latch:** Stores 8-bit reload value (`irq_latch`).
//!   - **`$C001` (odd) — IRQ reload:** Clears `irq_counter = 0` and sets
//!     `irq_reload = true` so the next qualified `A12` clock reloads from
//!     `irq_latch` (`MMC3.h:238-241`) \[1].
//!   - **`$E000` (even) — IRQ disable:** Disables IRQ (`irq_enabled = false`)
//!     and immediately acknowledges/releases `/IRQ` (`MMC3.h:243-246`) \[1]\[2].
//!   - **`$E001` (odd) — IRQ enable:** Enables IRQ (`irq_enabled = true`)
//!     without modifying the counter or latch (`MMC3.h:248-250`) \[1]\[2].
//! - **Filtered PPU `A12` edge detector (`hw-measured` \[1]\[6]\[9], `U-1141`):**
//!   - Sharp/NEC `MMC3` clocks its scanline counter on a rising edge (`0 -> 1`)
//!     of PPU `A12` only after `A12` has remained low (`0`) for at least
//!     **3 falling edges of CPU `M2`** (`m2_cycle - a12_low_m2 >= 3` in Mesen2
//!     `MMC3.h:298-307`; compare ares `hvc-txrom.cpp:240-241` which uses a fixed
//!     6-cycle post-rise cooldown). During standard rendering with BG at `$0000`
//!     and 8x8 sprites at `$1000`, this yields one clock per visible/pre-render
//!     scanline around dot 260, and also clocks on manual `$2006`/`$2007` `A12`
//!     toggles when rendering is off \[1]\[6].
//! - **Per-submapper IRQ revision behaviour (automatic zero reload vs explicit
//!   zero reload, `hw-measured` \[1]\[5]\[6]\[9]):**
//!   On a qualified `A12` rising edge, capture `prev_counter = irq_counter`:
//!   1. If `irq_counter == 0 || irq_reload`: `irq_counter = irq_latch`.
//!      Else: `irq_counter -= 1`.
//!   2. **Submapper 0 — Sharp `MMC3B` / `MMC3C` ("Normal" / "New" behaviour):**
//!      Assert `/IRQ` if `irq_counter == 0 && irq_enabled` (`MMC3.h:328-330`)
//!      \[1]\[6]. Thus when `irq_latch == 0`, **both** an explicit `$C001`
//!      reload (`irq_reload == true`) **and** every subsequent automatic zero
//!      reload (`prev_counter == 0`) reload `0` and assert `/IRQ` on **every**
//!      scanline!
//!   3. **Submapper 4 — Sharp `MMC3A` and all NEC `MMC3B`/`MMC3C` ("Alternate"
//!      / "Old" behaviour):**
//!      Assert `/IRQ` **only** if `(prev_counter > 0 || irq_reload) &&
//!      irq_counter == 0 && irq_enabled` (`MMC3.h:323-326`) \[1]\[6]. Thus
//!      when `irq_latch == 0`:
//!      - An **explicit zero reload** (after writing `$C001`, so
//!        `irq_reload == true`) reloads `0` and asserts `/IRQ` **once**.
//!      - Subsequent **automatic zero reloads** (`prev_counter == 0` with
//!        `irq_reload == false`) reload `0` and do **NOT** assert `/IRQ`!
//!        Only a `1 -> 0` decrement or a new explicit `$C001` write can trigger
//!        another IRQ.
//!   4. Clear `irq_reload = false` after evaluation.
//!   5. **Submapper 3 — Acclaim `MC-ACC`:** Replaces the `M2`-low filter with
//!      a divide-by-8 prescaler on PPU `A12` **falling** edges (`1 -> 0`),
//!      clocking the `MMC3` counter on edge `1` of every `8` edges (`1..8`
//!      modulo 8), with `$C001` resetting the prescaler pulse counter to `0`
//!      (`McAcc.h:22-52`, `single-source (Mesen2)` vs ares rising-edge
//!      divergence in `hvc-txrom.cpp:226-234`; see `U-1141`).
//!   6. **Unknown submappers (e.g., `2`, `5..15`):** Refused explicitly with
//!      `UnsupportedSubmapper { mapper: 4, submapper }` until qualified by a
//!      dedicated spec and hardware evidence (never silently aliased to
//!      submapper 0).
//!
//! ### 6.6 Mapper 7 — `AxROM` (`consensus` \[1]\[2]\[5])
//!
//! - **Registers (`$8000–$FFFF`):**
//!   - Bits 2..0 (bits 3..0 for oversize 512 KiB): 32 KiB PRG-ROM bank at
//!     `$8000–$FFFF` (`AXROM.h:20-25`, `hvc-axrom.cpp:38-42`) \[1]\[2].
//!   - Bit 4: single-screen nametable select (`0` = Screen A / `CIRAM A10 = 0`,
//!     `1` = Screen B / `CIRAM A10 = 1`).
//! - **CHR:** Fixed 8 KiB CHR-RAM.
//! - **Bus conflicts by submapper:** Submapper `1` = no conflicts (`ANROM`
//!   conflict-free / homebrew); Submapper `2` = bitwise AND conflicts (`AOROM`
//!   / `AMROM` / standard `ANROM`); Submapper `0` = no conflicts by default
//!   (`inferred`, matching Mesen2 `AXROM.h:18`, unless overridden by verified
//!   hash; `U-1143`).
//!
//! ### 6.7 Mapper 9 — `MMC2` / `PxROM` (`hw-measured` / `consensus` \[1]\[2]\[6])
//!
//! - **PRG-ROM:** `$8000–$9FFF` switchable 8 KiB bank (`$A000` bits 3..0);
//!   `$A000–$FFFF` permanently fixed to the last three 8 KiB banks (`-3`, `-2`,
//!   `-1`) (`MMC2.h:39-42,61-63`, `hvc-pxrom.cpp:36-45`) \[1]\[2].
//! - **PRG-RAM:** Optional 8 KiB at `$6000–$7FFF` (`PEEOROM` / NES 2.0 byte 10).
//! - **Registers (decoded on `addr & $F000`):**
//!   - `$A000–$AFFF`: PRG 8 KiB bank (bits 3..0).
//!   - `$B000–$BFFF`: CHR `$0000` 4 KiB bank when left latch == `$FD` (bits 4..0).
//!   - `$C000–$CFFF`: CHR `$0000` 4 KiB bank when left latch == `$FE` (bits 4..0).
//!   - `$D000–$DFFF`: CHR `$1000` 4 KiB bank when right latch == `$FD` (bits 4..0).
//!   - `$E000–$EFFF`: CHR `$1000` 4 KiB bank when right latch == `$FE` (bits 4..0).
//!   - `$F000–$FFFF`: Mirroring bit 0 (`0` = Vertical, `1` = Horizontal).
//! - **PPU tile latches (`hw-measured` \[1]\[6]):** Two independent 1-bit
//!   latches (`left` for `$0000–$0FFF`, `right` for `$1000–$1FFF`) switch
//!   **after** the triggering PPU read completes (so the triggering tile byte is
//!   fetched from the old bank and the next fetch sees the new bank)
//!   (`MMC2.h:111-129`) \[1]:
//!   - Exact `$0FD8` -> `left = $FD`; exact `$0FE8` -> `left = $FE` (single
//!     addresses, NOT 8-byte ranges — ares `hvc-pxrom.cpp:69-70` widens these
//!     to `$0FD8–$0FDF` / `$0FE8–$0FEF`, diverging from `MMC2` silicon!).
//!   - Range `$1FD8–$1FDF` -> `right = $FD`; range `$1FE8–$1FEF` -> `right = $FE`.
//! - **Power-on:** Latches default to `$FE` (`1`) in Mesen2 (`MMC2.h:31-33`).
//!
//! ### 6.8 Mapper 10 — `MMC4` / `FxROM` (`consensus` \[1]\[2]\[6])
//!
//! - Identical to `MMC2` except:
//!   - **PRG-ROM:** `$8000–$BFFF` switchable **16 KiB** bank (`$A000` bits 3..0);
//!     `$C000–$FFFF` permanently fixed to the last 16 KiB bank (`-1`)
//!     (`MMC4.h:8,22`, `hvc-fxrom.cpp:35-36`) \[1]\[2].
//!   - **PRG-RAM:** Standard 8 KiB at `$6000–$7FFF` (battery-backed on `FKROM`).
//!   - **PPU tile latches:** **Both** pattern tables trigger on 8-byte ranges
//!     after the fetch completes (`MMC4.h:33-46`, `hvc-fxrom.cpp:61-62`) \[1]\[2]:
//!     - `$0FD8–$0FDF` -> `left = $FD`; `$0FE8–$0FEF` -> `left = $FE`.
//!     - `$1FD8–$1FDF` -> `right = $FD`; `$1FE8–$1FEF` -> `right = $FE`.
//!
//! ### 6.9 Mapper 11 — `Color Dreams` (`consensus` \[1]\[2]\[5])
//!
//! - **Registers (`$8000–$FFFF`):** Single write register:
//!   - Bits 1..0 (bits 3..0 for oversize): 32 KiB PRG-ROM bank at `$8000–$FFFF`.
//!   - Bits 7..4: 8 KiB CHR-ROM bank at `$0000–$1FFF` (`ColorDreams.h:26-27`,
//!     `colordreams-74x377.cpp:29-30`) \[1]\[2].
//! - **Mirroring:** Hardwired H/V solder pads.
//! - **Bus conflicts:** Enabled (bitwise AND) by default (Mesen2
//!   `ColorDreams.h:10` returns `HasBusConflicts() == true` unconditionally,
//!   relying on database overrides only). Per NES 2.0 submapper policy \[5],
//!   `TopEmu` disables conflicts on submapper `1` (e.g., *Free Fall* prototype)
//!   and enforces AND conflicts on submapper `2` and submapper `0` (`U-1143`).
//!
//! ### 6.10 Mapper 34 — `BNROM` vs `NINA-001` (`consensus` \[1]\[2]\[5])
//!
//! - **Submapper 2 (`BNROM`):**
//!   - `$8000–$FFFF` write selects 32 KiB PRG-ROM bank (2 bits on original
//!     128 KiB `BNROM`, full 8 bits supported for oversize) (`BnRom.h:19-21`,
//!     `hvc-bnrom.cpp:27-29`) \[1]\[2].
//!   - Fixed 8 KiB CHR-RAM; hardwired H/V mirroring; bitwise AND bus conflicts
//!     enabled (`BnRom.h:10`).
//! - **Submapper 1 (`AVE NINA-001` / `NINA-002`):**
//!   - 8 KiB PRG-RAM mapped at `$6000–$7FFF`; **no bus conflicts**.
//!   - Registers decoded at exact CPU addresses `$7FFD`, `$7FFE`, `$7FFF`, and
//!     writes **also pass through** to the underlying PRG-RAM bytes
//!     (`Nina01.h:18-26`, `ave-nina-001.cpp:30-35`) \[1]\[2]:
//!     - `$7FFD`: 32 KiB PRG-ROM bank (bit 0).
//!     - `$7FFE`: 4 KiB CHR-ROM bank at `$0000–$0FFF` (bits 3..0).
//!     - `$7FFF`: 4 KiB CHR-ROM bank at `$1000–$1FFF` (bits 3..0).
//!   - Hardwired horizontal mirroring (note ares `ave-nina-001.cpp:39-40` wires
//!     `(n11)address` = vertical mirroring, diverging from `NINA-001` hardware
//!     and iNES header mirroring used by Mesen2 `BaseMapper.cpp:730`).
//! - **Submapper 0 (legacy iNES 1.0 fallback, labelled `inferred`):**
//!   Selects `NINA-001` if `chr_rom_bytes > 0`, otherwise `BNROM`
//!   (`MapperFactory.cpp:322`, `mia/medium/famicom.cpp:426-434`) \[1]\[2].
//!
//! ### 6.11 Mapper 66 — `GxROM` / `MHROM` (`consensus` \[1]\[2]\[6])
//!
//! - **Registers (`$8000–$FFFF`):** Single write register (`GxRom.h:17-21`,
//!   `hvc-gxrom.cpp:35-38`) \[1]\[2]:
//!   - Bits 5..4: 32 KiB PRG-ROM bank at `$8000–$FFFF` (`0..3`).
//!   - Bits 1..0: 8 KiB CHR-ROM bank at `$0000–$1FFF` (`0..3`).
//! - **Mirroring:** Hardwired H/V solder pads.
//! - **Bus conflicts:** Commercial `GNROM`/`MHROM` PCBs exhibit bitwise AND bus
//!   conflicts (`hw-measured` \[6]). Note both Mesen2 (`GxRom.h:1-22`, unless
//!   overridden by DB) and ares (`hvc-gxrom.cpp:35-39`) omit bus conflicts by
//!   default; `TopEmu` honours NES 2.0 submapper `1` (no conflicts) / `2` (AND
//!   conflicts) and tracks submapper `0` policy in `U-1143`.
//!
//! ### 6.12 Mapper 71 — `Camerica` / `BF909x` (`consensus` \[1]\[2]\[5], `U-1145`)
//!
//! - **Standard (`BF9093`, submapper 0):**
//!   - `$C000–$FFFF` (and `$8000–$BFFF` when not in `BF9097` mode) selects a
//!     16 KiB PRG-ROM bank at `$8000–$BFFF`; `$C000–$FFFF` is permanently fixed
//!     to the last 16 KiB bank (`-1`) (`BF909x.h:15-40`,
//!     `camerica-bf909x.cpp:32-60`) \[1]\[2].
//!   - Fixed 8 KiB CHR-RAM; hardwired H/V mirroring; **no bus conflicts**.
//! - **`Fire Hawk` (`BF9097`, NES 2.0 submapper 1):**
//!   - `$C000–$FFFF` writes select the 16 KiB PRG bank at `$8000–$BFFF`.
//!   - Mirroring register (`$8000–$9FFF` in `NESdev` and ares
//!     `camerica-bf909x.cpp:54-55,62-64`, `$8000–$BFFF` in Mesen2 `BF909x.h:35-38`)
//!     selects single-screen mirroring via bit 4. Mesen2 and ares disagree on
//!     bit 4 polarity (`1 -> Screen A` in Mesen2 vs `1 -> Screen B` in ares)
//!     and decode range; `TopEmu` adopts Mesen2 as baseline for submapper `1`
//!     while avoiding unprompted auto-detection mutation in strict NES 2.0 mode
//!     (`U-1145`).
//!
//! ### 6.13 Mapper 206 — `DxROM` / `Namco 108` / `Tengen MIMIC-1` (`consensus` \[1]\[2]\[6], `U-1146`)
//!
//! - **Registers:** Decoded at `$8000–$9FFF` (mask `$E001`: even = bank select
//!   `R0..R7` in bits 2..0, odd = bank data; bits 7..6 of `$8000` do not exist
//!   and are ignored) (`namco-118.cpp:52-69`, compare Mesen2 `Namco108.h:17-18`
//!   which aliases `$8000–$FFFF` via `addr & $8001`; see `U-1146`) \[1]\[2]\[6].
//! - **PRG-ROM (4-bit banks, max 128 KiB):** Always fixed layout: `$8000 = R6`,
//!   `$A000 = R7`, `$C000 = -2`, `$E000 = -1`.
//! - **CHR-ROM (6-bit banks, max 64 KiB):** Always fixed layout: 2 KiB `R0`
//!   (`& $3E`) at `$0000–$07FF`, 2 KiB `R1` (`& $3E`) at `$0800–$0FFF`, and
//!   1 KiB `R2–R5` (`& $3F`) at `$1000–$1FFF` \[2]\[6].
//! - **IRQ, PRG-RAM, Mirroring:** **No IRQ** (must never inherit `MMC3` IRQ
//!   hooks!), **no PRG-RAM**, and hardwired H/V or 4-screen (`DRROM`, e.g.,
//!   *Gauntlet*) mirroring only \[1]\[2]\[6].
//!
//! ### 6.14 Mapper 69 — `Sunsoft FME-7` (control/PRG/CHR/WRAM/IRQ only; 5B audio gated to C9) (`hw-measured` / `consensus` \[1]\[6])
//!
//! - **Registers (decoded by `addr & $E000`):**
//!   - **`$8000–$9FFF`:** 4-bit command register (`cmd = value & $0F`).
//!   - **`$A000–$BFFF`:** Parameter write for the selected `cmd`
//!     (`SunsoftFme7.h:81-124`) \[1]\[6]:
//!     - `cmd $0..$7`: Eight independent 1 KiB CHR banks (`0..255`) covering
//!       PPU `$0000–$1FFF`.
//!     - `cmd $8`: PRG bank 0 at CPU `$6000–$7FFF`: bits 5..0 = 8 KiB bank
//!       index; bit 6 = `0` maps PRG-ROM, `1` maps PRG-RAM; bit 7 = RAM chip
//!       enable when bit 6 == `1` (`0` = disabled / open bus, `1` = read/write)
//!       (`SunsoftFme7.h:71-79`) \[1]\[6].
//!     - `cmd $9..$B`: Three switchable 8 KiB PRG-ROM banks (bits 5..0) at
//!       `$8000–$9FFF`, `$A000–$BFFF`, and `$C000–$DFFF`. `$E000–$FFFF` is
//!       permanently fixed to the last 8 KiB PRG-ROM bank (`-1`).
//!     - `cmd $C`: Mirroring (bits 1..0): `0` = Vertical, `1` = Horizontal,
//!       `2` = 1-screen A, `3` = 1-screen B.
//!     - `cmd $D`: IRQ control: **bit 0 = IRQ enable**, **bit 7 = IRQ counter
//!       decrement enable**; **any** write to `cmd $D` unconditionally
//!       acknowledges/clears `/IRQ` (`SunsoftFme7.h:112-116`) \[1]\[6]. (Note:
//!       ares `sunsoft-5b.cpp:82-86,101-104` swaps bits 0 and 7 and only clears IRQ
//!       when bit 7 == 0, and also requires exact `$8000`/`$A000` addresses —
//!       a known bug in ares at pinned commit `f14ca405`.)
//!     - `cmd $E`: IRQ 16-bit counter low byte (`counter[7:0]`).
//!     - `cmd $F`: IRQ 16-bit counter high byte (`counter[15:8]`).
//!   - **`$C000–$DFFF` and `$E000–$FFFF`:** Audio register select/write;
//!     ignored on silent `FME-7`/`5A` boards, forwarded to the sibling `C9`
//!     Sunsoft 5B audio unit when `expansion_audio == true` (§5.1).
//! - **Cycle IRQ counter:** On every CPU M2 cycle while `counter_enabled` is
//!   true, decrement the 16-bit `irq_counter` by 1. When it underflows from
//!   `$0000` to `$FFFF`, assert `/IRQ` if `irq_enabled` is true (`SunsoftFme7.h:55-66`)
//!   \[1]\[6]. The counter wraps freely and continues decrementing while enabled.
//! - **Power-on:** `$E000–$FFFF` fixed to last bank (`-1`), IRQ disabled and
//!   stopped (`SunsoftFme7.h:26-39`).
//!
//! ### 6.15 Mappers 21, 22, 23, 25 — Konami `VRC2` and `VRC4` (`consensus` \[1]\[2]\[5]\[7], `U-1144`)
//!
//! - **Address translation:** Extract `(A1, A0)` from CPU address lines per the
//!   VRC2/VRC4 submapper table above to form canonical register
//!   `(addr & $F000) | (A1 << 1) | A0` \[1]\[2]\[7]. Submapper `0` on Mappers
//!   21, 23, and 25 ORs the paired board address lines as a legacy fallback and
//!   MUST be tagged `Inferred`. Note Mesen2 (`VRC2_4.h:54-59`) omits an
//!   explicit `case 1` for `23.1` (`VRC4f`), whereas NES 2.0 and `TopEmu`
//!   implement `23.1` explicitly as `VRC4f` (`A0 = CPU A0`, `A1 = CPU A1`)
//!   \[5]\[7].
//! - **PRG-ROM banking (8 KiB banks, bits 4..0 -> up to 256 KiB):**
//!   - `$8000–$8003`: `prg_reg0` (bits 4..0).
//!   - `$A000–$A003`: `prg_reg1` (bits 4..0, always mapped to `$A000–$BFFF`).
//!   - `VRC2` (`prg_mode` fixed `0`) and `VRC4` (`prg_mode == 0`):
//!     `$8000 = prg_reg0`, `$A000 = prg_reg1`, `$C000 = -2`, `$E000 = -1`.
//!   - `VRC4` (`prg_mode == 1`, set via `$9002`/`$9003` bit 1):
//!     `$8000 = -2`, `$A000 = prg_reg1`, `$C000 = prg_reg0`, `$E000 = -1`
//!     (`VRC2_4.h:121-142`, `konami-vrc4.cpp:58-63`) \[1]\[2].
//! - **CHR-ROM banking (eight 1 KiB banks at `$B000–$E003`):**
//!   - Each of the 8 banks `k = 0..7` uses a pair of registers:
//!     - Low nibble (`$B000/$B002/$C000/$C002/$D000/$D002/$E000/$E002`):
//!       bits 3..0 of `chr[k]`.
//!     - High bits (`$B001/$B003/$C001/$C003/$D001/$D003/$E001/$E003`):
//!       5 bits (`value & $1F`, 9-bit bank -> 512 KiB on `VRC4`, matching
//!       Mesen2 `VRC2_4.h:180-190`; compare ares `konami-vrc4.cpp:92-107`
//!       which truncates to 8 bits / 256 KiB).
//!   - **`VRC2a` (Mapper 22) quirk:** Hardware ignores bit 0 of every CHR bank
//!     register; the effective 1 KiB CHR page is `chr[k] >> 1` (`VRC2_4.h:125-128`,
//!     `konami-vrc2.cpp:105-108`) \[1]\[2].
//! - **Mirroring & `$9000–$9003` decode:**
//!   - **`VRC2`:** All of `$9000–$9003` write 1-bit mirroring (`bit 0`: `0` =
//!     Vertical, `1` = Horizontal); there is no PRG swap mode (`VRC2_4.h:163-177`,
//!     `konami-vrc2.cpp:72-74`) \[1]\[2].
//!   - **`VRC4`:** `$9000–$9001` write 2-bit mirroring (`0` = Vertical, `1` =
//!     Horizontal, `2` = 1-screen A, `3` = 1-screen B); `$9002–$9003` write
//!     PRG swap mode in bit 1 (and WRAM enable in bit 0 on hardware; see
//!     `U-1144`) \[1]\[2]\[7].
//! - **`$6000–$7FFF` (VRC2 1-bit Microwire latch vs VRC4 WRAM):**
//!   - On `VRC2` boards with **zero** WRAM/SRAM populated, `$6000–$6FFF` hosts
//!     a 1-bit latch (residual Microwire interface on pins 16–19): writes store
//!     `latch = value & 1`, and reads return `(open_bus & $FE) | latch`
//!     (`VRC2_4.h:145-157`, `konami-vrc2.cpp:38,58`; see `U-1144`) \[1]\[2]\[7].
//!   - On `VRC4` (and `VRC2` boards equipped with external WRAM), `$6000–$7FFF`
//!     maps up to 8 KiB PRG-RAM/PRG-NVRAM.
//! - **`VRC4` IRQ (`$F000–$F003`, absent on `VRC2`, `hw-measured` / `consensus` \[1]\[2]):**
//!   - `$F000`: `irq_latch[3:0] = value & $0F`.
//!   - `$F001`: `irq_latch[7:4] = value & $0F`.
//!   - `$F002`: IRQ control (`bit 0` = `enable_after_ack`, `bit 1` = `enabled`,
//!     `bit 2` = `cycle_mode`). Any write clears `/IRQ`; if `enabled == 1`,
//!     loads `irq_counter = irq_latch` and `prescaler = 341` (`VrcIrq.h:76-87`,
//!     `konami-vrc4.cpp:108-119`) \[1]\[2].
//!   - `$F003`: Acknowledge: clears `/IRQ` and copies `enabled = enable_after_ack`
//!     (`VrcIrq.h:90-94`, `konami-vrc4.cpp:120-123`) \[1]\[2].
//!   - **Clocking (every CPU M2 cycle when `enabled == 1`):**
//!     - In **scanline mode (`cycle_mode == 0`)**: subtract `3` from `prescaler`.
//!       When `prescaler <= 0`, add `341` to `prescaler` and clock `irq_counter`
//!       (approximating 113.667 CPU cycles = 341 PPU dots per NTSC scanline).
//!     - In **cycle mode (`cycle_mode == 1`)**: clock `irq_counter` on every M2
//!       cycle.
//!     - **Counter clock:** if `irq_counter == $FF`, reload `irq_counter =
//!       irq_latch` and assert `/IRQ`; else increment `irq_counter += 1`
//!       (`VrcIrq.h:45-60`, `konami-vrc4.cpp:26-50`) \[1]\[2].
//!
//! ## 7. Verification test ROMs (`corpus/testroms/nes.sha256`)
//!
//! Implementation verification uses the pinned SHA-256 digests in
//! `corpus/testroms/nes.sha256` \[8]\[9]:
//!
//! - **Holy Mapperel v0.02** (`holy-mapperel-bin-0.02.7z` SHA-256
//!   `70f85671e21f293599baebb662faeb06a4c04e9c9ceb283d96d4197f09e4ce7a`) \[8]:
//!   - Mapper 0 (`NROM`): `M0_P32K_C8K_V.nes` (`16ad2760079963170df9f4f0ad60b87419402fd89ab832037639fe8b54e6d6fc`),
//!     `M0_P32K_CR8K_V.nes` (`1a33ba05af3e7b392e4c320034c618aa903bf9446c49b3d1cba0851f9905d919`).
//!   - Mapper 1 (`MMC1`): `M1_P128K.nes` (`d02b15ed43c87141f5cbd728ebdddb54332c9c74959ae78667f6012439f00834`),
//!     `M1_P128K_C128K_S8K.nes` (`2263d212fe9c8e857f89c846962e7e78f3ba885e1413644b94e50cfff65ecd08`),
//!     `M1_P512K_CR8K_S32K.nes` (`7db5b5191ce842d44a5a8cb132a58d7116741053d4bd0f8a5def832be80e655a`),
//!     `M1_P512K_S8K.nes` (`d9ae34427b0c73033426c5310f1bfa66ababf00567c9aa83267f8b23ebac9fcf`).
//!   - Mapper 2 (`UxROM`): `M2_P128K_V.nes` (`81bd36f2a0aa1ce80e0dfae5a44cc16a1c3ed230b5f2ffdcaf9ac19945687bae`),
//!     `M2_P128K_CR8K_V.nes` (`c7e83755bd9adbb7c705ea9f29535442af7390444632f9f824fcf4c00632069b`).
//!   - Mapper 3 (`CNROM`): `M3_P32K_C32K_H.nes` (`499891c6d8c7a1e7631bdc601d9d624938842735f92fe1fda7b19ef9fae514b7`).
//!   - Mapper 4 (`MMC3`): `M4_P128K.nes` (`b145558f6d301fd294e3e7641a7a1c414d9f743b1f89aace324c61b72c082e36`),
//!     `M4_P256K_C256K.nes` (`278041824af3a0530d6a1367fa1a1d3bb544d2dd1e97ad8372673f7fe0379b17`).
//!   - Mapper 7 (`AxROM`): `M7_P128K.nes` (`e4a63a3e290e7cf3eb8539d7144a4a26cc448dcc4c06d4e865642f6f10c13afb`).
//!   - Mapper 9 (`MMC2`): `M9_P128K_C64K.nes` (`19ab7c11d4b68a88e37d76d83c9076785fa87e68da4b21ab5a8f5cd32dac7696`).
//!   - Mapper 10 (`MMC4`): `M10_P128K_C64K_S8K.nes` (`adcb2f6e4b67795a99ea0515cf71e3ef30f1b37e5a42643048342e19a14b33b7`),
//!     `M10_P128K_C64K_W8K.nes` (`8fd3397559d50f36823ec1b4a15d4795cfa5a43d5334a463e45480cf894e4898`).
//!   - Mapper 11 (`Color Dreams`): `M11_P64K_C64K_V.nes` (`ce96c35263788dec062aed329d951b351415a48bd1681cd7c6eb7328a342c321`).
//!   - Mapper 34 (`BNROM`): `M34_P128K_H.nes` (`1b9efae66c5cc34bba56a3eab2b3f95f17b558b871c7df631000a7715bb8cc0c`).
//!   - Mapper 66 (`GxROM`): `M66_P64K_C16K_V.nes` (`e62c4e897063fbf71e5bd3901dfb39fe04082150d0fb9291cc6756e08a688496`).
//!   - Mapper 69 (`FME-7`): `M69_P128K_C64K_S8K.nes` (`c913e1e1c27df0f2cff0d31a1b4310626a77894bb2fdb1e8623f35827ecd153c`),
//!     `M69_P128K_C64K_W8K.nes` (`212497a73e3164d27b7b43227bc71abb529c07dae09602068761f983e9696f5b`).
//! - **Blargg `mmc3_test_2` (`nes-test-roms` `95d8f621`)** \[9]:
//!   - `1-clocking.nes` (`b06d8a97f0ca672be92c841d6af7d1e650696e86e9cc0cf6eeb90d67a6ab499b`)
//!   - `2-details.nes` (`e7af16c764b119e60effb7b1cfeec3dd8e2e657041283693cdbbeedb4081f1e3`)
//!   - `3-A12_clocking.nes` (`b375f15b9f9d372c8084b9c50928be9e41a3ac48be831ce82d203c18891433ad`)
//!   - `4-scanline_timing.nes` (`14a220b9d1272acc7a820ab38e9762a7cdf2d54c65e753be87f23dfcaf1bb845`)
//!   - `5-MMC3.nes` (`e0824123d60b83868dac1189b28250f8e10376a01be468a5a74aa59937cb32ca`)
//!   - `6-MMC3_alt.nes` (`56698b6918453d161a8d4e51f66e363d6966b054939c8176c53c401a6b55269b`)
//! - **Blargg `mmc3_irq_tests` (`nes-test-roms` `95d8f621`)** \[9]:
//!   - `1.Clocking.nes` (`699d0644bd2b6ff4c9ba598c9609f4a3da536594b6363585b2caf82cf337ac88`)
//!   - `2.Details.nes` (`0af95238b69806c072c28aed0fa8ad812157dfee928a6c9cea8d5420268baade`)
//!   - `3.A12_clocking.nes` (`3b936e1079f12bdc5e55aa82def017ddc76fd79e3879ff0478d41ca718302e7c`)
//!   - `4.Scanline_timing.nes` (`3369e8f73a96ec97918c6c9440804a369a19256c57df91e62881555f21528894`)
//!   - `5.MMC3_rev_A.nes` (`6b662c2d08ee4094d89b6d1ddde330e47f81929fb642dc217b6e4c33f8926944`)
//!   - `6.MMC3_rev_B.nes` (`d8a2af42cdafe8046b36109e6f6ff71ca0d7f5d62c7d5953e0aa1d1828a86088`)
//!
//! # Known unknowns
//!
//! - `U-1140` (`docs/unknowns/U-1140-nes-mmc1-consecutive-write-reset-and-surom-chr-a16.md`): MMC1 consecutive-write reset bypass, SNROM CHR bit-4 RAM disable, SOROM battery polarity, and SUROM/SXROM 4 KiB CHR-line muxing.
//! - `U-1141` (`docs/unknowns/U-1141-nes-mmc3-a12-filter-and-c001-double-write-revisions.md`): MMC3 A12 M2-low filter phase across Sharp/NEC revisions, MC-ACC falling vs rising A12 edge polarity, and consecutive `$C001` write glitch.
//! - `U-1142` (`docs/unknowns/U-1142-nes-mmc6-disabled-half-readback-and-a001-gating.md`): MMC6 disabled-half `$00` vs open-bus readback and `$8000` bit-5 `$A001` gating/clearing.
//! - `U-1143` (`docs/unknowns/U-1143-nes-discrete-bus-conflicts-default-and-analog-dominance.md`): Discrete-board submapper 0 bus-conflict default and analog pull-down dominance.
//! - `U-1144` (`docs/unknowns/U-1144-nes-vrc2-vrc4-wram-enable-microwire-and-poweron.md`): VRC4 `$9002` bit-0 WRAM enable, VRC2 1-bit Microwire latch address range, and VRC2/VRC4 power-on state.
//! - `U-1145` (`docs/unknowns/U-1145-nes-bf9097-mirroring-polarity-and-decode-range.md`): Camerica `BF9097` (Mapper 71 submapper 1) mirroring bit-4 polarity and `$8000–$9FFF` vs `$8000–$BFFF` decode range.
//! - `U-1146` (`docs/unknowns/U-1146-nes-dxrom-namco108-decode-mask-and-poweron.md`): `DxROM` / Namco 108 (Mapper 206) `$8000–$9FFF` vs `$8000–$FFFF` decode mask and power-on `R0–R7` state.
//! - `U-1147` (`docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`): Tier-1 board power-on latch/RAM undefined state and soft-reset (`M2`-only) retention.
//!
//! # References
//!
//! 1. **Mesen2** (`SourMesen`), <https://github.com/SourMesen/Mesen2>, pinned commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`:
//!    - `Core/NES/NesHeader.h:1-52`, `Core/NES/NesHeader.cpp:6-251` (iNES 1.0 / NES 2.0 parsing, sizes, console/timing/expansion device)
//!    - `Core/NES/Loaders/RomLoader.cpp:20-95`, `Core/NES/Loaders/iNesLoader.cpp:11-157`, `Core/NES/Loaders/UnifLoader.cpp:12-371`
//!    - `Core/NES/GameDatabase.cpp:1-300`, `Core/NES/MapperFactory.cpp:277-669`, `Core/NES/NesTypes.h:383-471`
//!    - `Core/NES/BaseMapper.h:1-280`, `Core/NES/BaseMapper.cpp:1-1050` (CPU/PPU bus hooks, bus conflicts, battery, peek, nametables)
//!    - `Core/NES/NesConsole.cpp:385-393`, `Core/NES/NesPpu.cpp:635-665,1400-1495` (M2 cycle clock, PPU address-pin notifications)
//!    - `Core/NES/Mappers/A12Watcher.h:1-55`, `Core/NES/Mappers/Nintendo/NROM.h:1-18`, `MMC1.h:1-212`, `MMC1_155.h:1-14`, `UNROM.h:1-26`, `CNROM.h:1-23`, `MMC3.h:1-336`, `AXROM.h:1-26`, `MMC2.h:1-133`, `MMC4.h:1-48`, `GxRom.h:1-22`, `MMC5.h:1-160,340-490`, `Mmc5MemoryHandler.h:1-31`
//!    - `Core/NES/Mappers/Mmc3Variants/McAcc.h:1-55`, `Core/NES/Mappers/Unlicensed/ColorDreams.h:1-29`, `Nina01.h:1-28`, `Core/NES/Mappers/Irem/BnRom.h:1-23`, `Core/NES/Mappers/Codemasters/BF909x.h:1-47`, `Core/NES/Mappers/Namco/Namco108.h:1-29`, `Core/NES/Mappers/Sunsoft/SunsoftFme7.h:1-134`, `Core/NES/Mappers/Konami/VRC2_4.h:1-322`, `VrcIrq.h:1-95`, `VRC7.h:1-113`, `Core/NES/Mappers/FDS/Fds.h:1-120`
//! 2. **ares** (ares-emulator), <https://github.com/ares-emulator/ares>, pinned commit `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`:
//!    - `mia/medium/famicom.cpp:1-967` (iNES 1.0, NES 2.0, UNIF, SHA-256 database lookup)
//!    - `ares/fc/cartridge/cartridge.cpp:1-82`, `ares/fc/cartridge/board/board.hpp:1-39`
//!    - `ares/fc/cartridge/board/hvc-nrom.cpp:1-68`, `hvc-sxrom.cpp:1-241`, `hvc-uxrom.cpp:1-87`, `hvc-cnrom.cpp:1-92`, `hvc-txrom.cpp:1-296`, `hvc-hkrom.cpp:1-204`, `hvc-axrom.cpp:1-68`, `hvc-pxrom.cpp:1-106`, `hvc-fxrom.cpp:1-98`, `colordreams-74x377.cpp:1-66`, `hvc-bnrom.cpp:1-61`, `ave-nina-001.cpp:1-63`, `hvc-gxrom.cpp:1-74`, `camerica-bf909x.cpp:1-99`, `namco-118.cpp:1-132`, `sunsoft-5b.cpp:1-179`, `konami-vrc2.cpp:1-143`, `konami-vrc4.cpp:1-188`, `konami-vrc7.cpp:1-206`
//! 3. **`NESdev` Wiki — iNES and NES 2.0 specifications**, <https://www.nesdev.org/wiki/INES> and <https://www.nesdev.org/wiki/NES_2.0> (header layout, DiskDude/dirty-header cleaning, exponent-multiplier ROM sizing, shift-count RAM/NVRAM, console/timing/misc/expansion device bytes).
//! 4. **`NESdev` Wiki — UNIF specification**, <https://www.nesdev.org/wiki/UNIF> (32-byte header, `MAPR`/`PRGn`/`CHRn`/`MIRR`/`BATR`/`TVCI`/`NAME`/`DINF`/`WRTR` chunk formats).
//! 5. **`NESdev` Wiki — NES 2.0 Submappers**, <https://www.nesdev.org/wiki/NES_2.0_submappers> (submappers for Mappers `001`, `002`, `003`, `004`, `007`, `011`, `021`, `023`, `025`, `034`, `066`, `071`).
//! 6. **`NESdev` Wiki — Tier-1 Mapper Hardware References**, <https://www.nesdev.org/wiki/MMC1>, <https://www.nesdev.org/wiki/MMC2>, <https://www.nesdev.org/wiki/MMC3>, <https://www.nesdev.org/wiki/MMC4>, <https://www.nesdev.org/wiki/INES_Mapper_071>, <https://www.nesdev.org/wiki/INES_Mapper_206>, <https://www.nesdev.org/wiki/Sunsoft_FME-7>, <https://www.nesdev.org/wiki/VRC7>.
//! 7. **`NESdev` Wiki — Konami VRC2 and VRC4**, <https://www.nesdev.org/wiki/VRC2_and_VRC4> (40-pin DIP pinout, A0/A1 PCB wiring variants, `$9002` WRAM control, VRC2 Microwire 1-bit latch).
//! 8. **Holy Mapperel v0.02** (Damian Yerrick / pinobatch), <https://github.com/pinobatch/holy-mapperel/releases/tag/v0.02>, pinned digests in `corpus/testroms/nes.sha256:7-46`.
//! 9. **nes-test-roms** (`mmc3_test_2` and `mmc3_irq_tests` by Shay Green / blargg), <https://github.com/christopherpow/nes-test-roms> at commit `95d8f621ae55cee0d09b91519a8989ae0e64753b`, pinned digests in `corpus/testroms/nes.sha256:98-109`.
//! 10. **`TopEmu` ADR-0015 (SMS/GG/SG-1000 family & A-SG compatibility-exception policy)**, `docs/adr/0015-sms-gg-family.md:478-545`, and **Cartridge Identification**, `crates/top-cart/src/identify.rs:198-199`.
//! 11. **`TopEmu` Clean-Room Policy**, `docs/process/CLEAN-ROOM.md` (research, spec, then code; no copied code; NES reference emulator baseline).
//!
//! # Provenance
//!
//! - **Stage 1 researcher:** `gemini-4-neon` (issue `#513`, epic `#353`).
//! - **Clean-room boundary:** This specification was authored from external
//!   reference emulators (Mesen2 `b9fa69dd`, ares `f14ca405`) and public
//!   `NESdev` hardware documentation. Per `docs/process/CLEAN-ROOM.md`, the
//!   researcher who produced this specification may also implement this
//!   component; no reference code is copied.
//! - **Vendor source exposure:** Zero original vendor source code was read or
//!   referenced.
pub mod board;
pub mod discrete;
pub mod mmc1;
pub mod mmc24;
pub mod mmc3;
pub mod mmc5;

pub use board::{NESC_CHUNK, NESC_VERSION, NesCartState};
pub mod expansion;
pub mod fds;
pub mod fme7;
pub mod n163;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod nrom;

pub mod container;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod corrections;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod loader;
#[cfg(all(test, any(feature = "board-exceptions", feature = "identify")))]
mod loader_tests;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod save;
pub mod tier2;
pub mod vrc24;
pub mod vrc6;
pub mod vrc7;
