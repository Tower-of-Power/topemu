// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color cartridge boundary — 32-pin external bus, ROM header (`$0100–$014F`),
//! mapperless boards (`$00`/`$08`/`$09`), open-bus decay and power-on contract.
//!
//! # Used in
//!
//! All Game Boy family consoles sharing the 32-pin cartridge connector: DMG
//! (DMG-0 and later revisions), Game Boy Pocket and Light (MGB), Super Game
//! Boy and Super Game Boy 2 (SGB / SGB2), Game Boy Color (CGB) and Game Boy
//! Advance in Game Boy compatibility mode (AGB / AGS) \[1]\[2]\[3].
//!
//! # Overview
//!
//! A Game Boy cartridge is a pluggable daughterboard wired to the `SoC`'s
//! external parallel bus (`A0–A15`, `D0–D7`, `/RD`, `/WR`, `/CS`, `PHI`,
//! `/RST`, `VIN`, `VCC`, `GND`). The console reserves two address windows for
//! the cartridge:
//!
//! - `$0000–$7FFF` (32 KiB, active when `A15 = 0`): conventionally a fixed
//!   16 KiB ROM bank 0 (`$0000–$3FFF`) and a switchable 16 KiB ROM bank
//!   (`$4000–$7FFF`). Writes in this region normally target Memory Bank
//!   Controller (MBC) registers rather than ROM.
//! - `$A000–$BFFF` (8 KiB, active when `/CS = 0` and `A15..A13 = 101`):
//!   external SRAM, RTC registers, serial EEPROM, camera registers, IR ports
//!   or mapper-specific I/O \[2]\[3].
//!
//! **Clocking and determinism.** Most mappers are asynchronous or clocked by
//! CPU bus strobes; `MBC3`/`HuC3`/`TAMA5` carry an independent 32.768 kHz
//! quartz crystal for real-time clock (RTC) counting, and `MAC-GBD` (Pocket
//! Camera) and `MBC7` (accelerometer) consume the cartridge `PHI` clock
//! (1.048576 MHz normal speed, 2.097152 MHz CGB double speed; stopped during
//! `HALT` and `STOP`) \[1]\[2]. Inside `top-core`, **wall-clock time, host
//! randomness and thread timing are forbidden**:
//!
//! - RTC crystals advance strictly from the core scheduler time base
//!   (2^24 Hz ticks; 1 RTC second = 16,777,216 ticks = 4,194,304 T-cycles in
//!   normal speed, independent of CGB double speed). Offline elapsed time
//!   between sessions is supplied explicitly by the host at load/resume time
//!   (see `top_cart::gb`).
//! - Host-driven sensors (MBC7 accelerometer tilt, Pocket Camera 128×112 `L8`
//!   frames, external IR receive level) are injected deterministically by the
//!   session boundary at defined latch edges.
//! - Cartridge outputs (MBC5 rumble motor duty, HuC1/HuC3 IR LED, `HuC3` tone
//!   events) are exposed as transient effect signals and are never written to
//!   durable save files.
//! - Cartridge persistence exposes a dirty-confirm state (`battery_dirty` and
//!   mutable save buffers); `top-core` never performs host filesystem I/O.
//!
//! **Submodule map (one module per mapper family):**
//!
//! - Tier 1: [`mbc1`] (MBC1 and MBC1M), [`mbc2`] (MBC2), [`mbc3`] (MBC3,
//!   MBC3+RTC, MBC30), [`mbc5`] (MBC5 and rumble). Mapperless boards (`$00`,
//!   `$08`, `$09`) are specified in this module.
//! - Tier 2: [`mbc6`] (split banks + Macronix flash), [`mbc7`] (ADXL202E
//!   accelerometer + 93LC56/93LC66 EEPROM), [`camera`] (Pocket Camera
//!   `MAC-GBD` + `M64282FP`), [`huc`] (`HuC1` + `HuC3`), [`tama5`] (Bandai
//!   TAMA5/TAMA6 + TC8521AM), [`mmm01`] (MMM01 multicart), [`unlicensed`]
//!   (Wisdom Tree, Sachen MMC1/MMC2, Li Cheng, BBD, Hitek, NT Old/New, Sintax,
//!   M161, plus explicitly out-of-scope boards).
//!
//! # Register / port map
//!
//! ## Cartridge header (`$0100–$014F`)
//!
//! ```text
//! Address      Size  Field               Summary / hardware role
//! $0100-$0103   4 B  Entry point         Boot ROM jumps to $0100 after unmapping (typically NOP; JP $0150)
//! $0104-$0133  48 B  Nintendo logo       1bpp 48x8 bitmap (top half $0104-$011B, bottom $011C-$0133)
//! $0134-$0143  16 B  Title               Uppercase ASCII, $00-padded; shrunk on later carts (see below)
//! $013F-$0142   4 B  Manufacturer code   Optional 4-char uppercase ASCII on later DMG/CGB carts
//! $0143         1 B  CGB flag            Bit 7 = CGB enable ($80 dual, $C0 CGB-only; see note 1)
//! $0144-$0145   2 B  New licensee code   2-char ASCII publisher code, valid only when $014B == $33
//! $0146         1 B  SGB flag            $03 enables SGB packets only when $014B == $33
//! $0147         1 B  Cartridge type      Mapper / RAM / battery / RTC / sensor selector (table below)
//! $0148         1 B  ROM size            32 KiB << code for $00..$08 (2..512 banks); unofficial $52-$54
//! $0149         1 B  RAM size            $00=0, $01=unused/2KiB*, $02=8KiB, $03=32KiB, $04=128KiB, $05=64KiB
//! $014A         1 B  Destination code    $00=Japan (and possibly overseas), $01=Overseas only
//! $014B         1 B  Old licensee code   Pre-SGB 1-byte publisher; $33 delegates to $0144-$0145 & unlocks SGB
//! $014C         1 B  Mask ROM version    Software revision number (usually $00)
//! $014D         1 B  Header checksum     8-bit complement sum over $0134-$014C; checked by boot ROMs
//! $014E-$014F   2 B  Global checksum     Big-endian 16-bit byte sum of ROM excluding $014E-$014F; unchecked by handhelds
//! ```
//!
//! ## Cartridge type codes (`$0147`)
//!
//! ```text
//! Code  Licensed / documented board         TopEmu mapper module   Status
//! $00   ROM ONLY                            cart (this module)     Supported (Tier 1)
//! $01   MBC1                                mbc1                   Supported (Tier 1)
//! $02   MBC1+RAM                            mbc1                   Supported (Tier 1)
//! $03   MBC1+RAM+BATTERY                    mbc1                   Supported (Tier 1)
//! $05   MBC2                                mbc2                   Supported (Tier 1)
//! $06   MBC2+BATTERY                        mbc2                   Supported (Tier 1)
//! $08   ROM+RAM                             cart (this module)     Supported (Tier 1; see note 2)
//! $09   ROM+RAM+BATTERY                     cart (this module)     Supported (Tier 1; see note 2)
//! $0B   MMM01                               mmm01                  Supported (Tier 2)
//! $0C   MMM01+RAM                           mmm01                  Supported (Tier 2)
//! $0D   MMM01+RAM+BATTERY                   mmm01                  Supported (Tier 2)
//! $0F   MBC3+TIMER+BATTERY                  mbc3 (RTC variant)     Supported (Tier 1)
//! $10   MBC3+TIMER+RAM+BATTERY              mbc3 (RTC/MBC30)       Supported (Tier 1)
//! $11   MBC3                                mbc3 (no-RTC/MBC30)    Supported (Tier 1)
//! $12   MBC3+RAM                            mbc3 (no-RTC/MBC30)    Supported (Tier 1)
//! $13   MBC3+RAM+BATTERY                    mbc3 (no-RTC/MBC30)    Supported (Tier 1)
//! $15-$17 MBC4 (unreleased)                 -                      Unsupported (never shipped)
//! $19   MBC5                                mbc5                   Supported (Tier 1)
//! $1A   MBC5+RAM                            mbc5                   Supported (Tier 1)
//! $1B   MBC5+RAM+BATTERY                    mbc5                   Supported (Tier 1)
//! $1C   MBC5+RUMBLE                         mbc5 (rumble)          Supported (Tier 1)
//! $1D   MBC5+RUMBLE+RAM                     mbc5 (rumble)          Supported (Tier 1)
//! $1E   MBC5+RUMBLE+RAM+BATTERY             mbc5 (rumble)          Supported (Tier 1)
//! $20   MBC6                                mbc6                   Supported (Tier 2)
//! $22   MBC7+SENSOR+RUMBLE+RAM+BATTERY      mbc7                   Supported (Tier 2)
//! $FC   POCKET CAMERA                       camera                 Supported (Tier 2)
//! $FD   BANDAI TAMA5                        tama5                  Supported (Tier 2)
//! $FE   HuC3                                huc                    Supported (Tier 2)
//! $FF   HuC1+RAM+BATTERY                    huc                    Supported (Tier 2)
//! ```
//!
//! ## ROM size (`$0148`) and RAM size (`$0149`) codes
//!
//! ```text
//! $0148  ROM size   16 KiB banks   Notes
//! $00    32 KiB       2            Unbanked
//! $01    64 KiB       4
//! $02    128 KiB      8
//! $03    256 KiB     16
//! $04    512 KiB     32
//! $05    1 MiB       64
//! $06    2 MiB      128
//! $07    4 MiB      256
//! $08    8 MiB      512
//! $52    1.1 MiB     72            Unofficial docs only; no known cart or dump
//! $53    1.2 MiB     80            Unofficial docs only; no known cart or dump
//! $54    1.5 MiB     96            Unofficial docs only; no known cart or dump
//!
//! $0149  RAM size   8 KiB banks    Notes
//! $00    0            0            Also used by MBC2 (512x4 internal) and MBC7 (EEPROM)
//! $01    2 KiB*       partial      Never used in licensed carts; early PD homebrew only
//! $02    8 KiB        1
//! $03    32 KiB       4
//! $04    128 KiB     16            MBC5, Pocket Camera
//! $05    64 KiB       8            MBC30 (JP Pokemon Crystal)
//! ```
//!
//! ## External bus address map
//!
//! ```text
//! CPU window    Bus signals           Default role
//! $0000-$3FFF   A15=0, A14=0          ROM bank 0 (or X0 in MBC1/MMM01 mode 1); writes -> MBC regs
//! $4000-$7FFF   A15=0, A14=1          Switchable ROM bank (or split 8 KiB on MBC6/NT New); writes -> MBC regs
//! $A000-$BFFF   A15=1, /CS=0          Cart RAM, RTC, EEPROM, Camera regs, IR; open bus if disabled/absent
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Header verification and where headers lie.**
//!    - **Nintendo logo (`$0104–$0133`).** Encoded as 48 bytes (24 top-half
//!      bytes `$0104–$011B`, 24 bottom-half bytes `$011C–$0133`), each nibble
//!      storing 4 horizontal pixels MSB-left. DMG/MGB boot ROMs compare all
//!      48 bytes against their internal copy and lock up on mismatch; CGB and
//!      AGB boot ROMs copy all 48 bytes to HRAM but compare only the first
//!      24 bytes (`$0104–$011B`); SGB/SGB2 boot ROMs forward the header to
//!      the SNES BIOS, which performs the check (consensus \[2]\[6]).
//!    - **Header checksum (`$014D`).** Computed as `x = 0; for a in 0x0134..=0x014C
//!      { x = x.wrapping_sub(rom[a]).wrapping_sub(1); }`. Every official boot
//!      ROM checks `$014D` and locks up on mismatch. The global checksum
//!      (`$014E–$014F`, big-endian 16-bit sum of all ROM bytes except `$014E`
//!      and `$014F`) is never checked by any Game Boy console and is verified
//!      only by Pokémon Stadium's GB Tower (consensus \[2]).
//!    - **CGB flag (`$0143`) edge values.** Official values are `$00–$7F`
//!      (monochrome/title ASCII), `$80` (dual DMG+CGB) and `$C0` (CGB-only;
//!      bit 6 is ignored by CGB hardware). On real CGB/AGB boot ROMs, when
//!      bit 7 is set, the raw `$0143` byte is written directly to `KEY0`/`SYS`
//!      (`$FF4C`) \[1]\[2] (`BootROMs/cgb_boot.asm:871-876`, `Core/memory.c:1633-1638`,
//!      consensus). Consequently, non-standard bytes with bit 7 set behave as:
//!      - bit 2 (`$04`) set (e.g. `$84`, `$C4`): forces DMG compatibility mode
//!        even though bit 7 is set;
//!      - bit 3 (`$08`) set (e.g. `$88`, `$8C`): selects undocumented PGB
//!        external-LCD mode (disables CGB mode while keeping `OPRI` writable;
//!        see U-2064);
//!      - bits 2 and 3 clear (e.g. `$81`, `$A0`, `$C1`): enables normal CGB
//!        mode identically to `$80`/`$C0`.
//!    - **SGB flag (`$0146`).** Super Game Boy firmware ignores SGB command
//!      packets unless **both** `$0146 == $03` **and** `$014B == $33`
//!      (consensus \[2]\[5]). Checking `$0146` alone false-positives on ROMs
//!      with arbitrary `$0146`/`$014B` bytes (such as `rtc3test`, which sets
//!      `$0146 = $FF`, `$014B = $FF`).
//!    - **Contradictory and lying headers.** Real dumps and test ROMs violate
//!      the header specification in repeatable ways:
//!      - `$0148` can under-report or over-report the file size (for example,
//!        `gbmicrotest/mbc1_rom_banks.gb` declares `$0148 = $00` (32 KiB) and
//!        `$0149 = $04` (128 KiB) on a 2 MiB MBC1 image). Actual image extent
//!        always governs addressable ROM; `$0148` is advisory only.
//!      - `$0147` omits wiring distinctions that are invisible in the header
//!        byte: **MBC1M** multicarts declare `$01/$02/$03`; **MBC30** declares
//!        `$0F–$13`; **MBC7** does not distinguish 256 B (`93LC56`) vs 512 B
//!        (`93LC66`, *Command Master*) EEPROM; **Wisdom Tree** and several
//!        bootleg carts declare `$00` on >32 KiB ROMs.
//!      - `$0147` sometimes declares a RAM-less variant while `$0149 != $00`,
//!        or declares `$0149 = $01` (2 KiB, never fitted on licensed boards
//!        but emitted by early `(PD)` homebrew tools) \[1]\[2].
//!      - **MMM01** places the active boot header at `(rom_size - 32 KiB) + $0100`,
//!        while `$0100` holds the first sub-game's header \[1]\[2]\[6].
//!      - **Sachen MMC1/MMC2** hardware scrambles address bits `A0<->A6` and
//!        `A1<->A4` across `$0100–$01FF` and masks `A7=1` until unlocked \[4]\[5].
//!
//!      Resolver policy for every contradiction is specified in `top_cart::gb`.
//!
//! 2. **Mapperless boards (`$00`, `$08`, `$09`).**
//!    - **`$00` (ROM ONLY): Supported (Tier 1).** Maps up to 32 KiB linearly at
//!      `$0000–$7FFF`. All writes to `$0000–$7FFF` and `$A000–$BFFF` are
//!      ignored; reads from `$A000–$BFFF` return undriven open bus (consensus
//!      \[1]\[2]\[3]\[4]\[5]\[6]). If an image is shorter than 32 KiB, bytes
//!      beyond the image read `$FF` (`SameBoy` pads ROM buffers with `$FF` to a
//!      minimum of 32 KiB \[1] `Core/gb.c:302-329`).
//!    - **`$08` (ROM+RAM) and `$09` (ROM+RAM+BATTERY): Explicitly supported
//!      (Tier 1, linear unbanked RAM) with caveats.** No licensed Nintendo
//!      cartridge ever shipped with `$08` or `$09` \[2]. Reference emulators
//!      disagree sharply: `SameBoy` (`Core/mbc.c:17-18`, `Core/memory.c:411-415`)
//!      and mGBA (`src/gb/mbc.c:309-313`) allocate RAM but never enable
//!      `ram_enable`, making `$A000–$BFFF` unreachable; Gambatte
//!      (`cartridge.cpp:912-913`) misroutes `$08`/`$09` to MBC2; ares
//!      (`board/linear.cpp:22-37`) and Pan Docs (`nombc.md:5-8`) model a
//!      discrete address decoder exposing always-enabled linear RAM at
//!      `$A000–$BFFF` with no enable gate. `TopEmu` adopts the discrete-decoder
//!      model for explicit `$08`/`$09` boards: up to 8 KiB of unbanked,
//!      always-enabled SRAM at `$A000–$BFFF` (sized from `$0149`, wrapped by
//!      power-of-two mask if 2 KiB; open bus if `$0149 == $00`), volatile for
//!      `$08` and battery-backed for `$09`. Writes to `$0000–$7FFF` are
//!      ignored. Physical discrete-decoder behavior remains unmeasured on
//!      original silicon (single-source (ares/Pan Docs), U-2050).
//!
//! 3. **Open-bus and disabled-RAM reads.**
//!    When the CPU reads `$A000–$BFFF` with RAM disabled, RAM absent, or an
//!    unmapped RTC/I/O slot selected, no chip drives `D0–D7`. On hardware, bus
//!    capacitance briefly retains the last byte driven on the external main
//!    bus (`$0000–$7FFF`, `$A000–$BFFF`, and on DMG `$C000–$FDFF`) before
//!    drifting to `$FF` \[1]\[3].
//!    - **Contract (`single-source (SameBoy)`):** Track the last byte read or
//!      written on the main external bus (`bus == Main && addr < $FF00`) and a
//!      deterministic decay countdown of **12 half-T-cycles at 8 MHz** (= 6
//!      normal-speed T-cycles = 1.5 normal-speed M-cycles; 24 ticks in the
//!      2^24 Hz time base), after which the bus value decays to `$FF`
//!      (\[1] `Core/gb.c:186`, `Core/memory.c:760-767,1786-1789`,
//!      `Core/timing.c:553-562`). An open-bus read returns the current
//!      `data_bus` value without refreshing its decay timer.
//!    - **Exceptions:** Certain mappers actively drive `$A000–$BFFF` even when
//!      RAM is disabled or busy: Pocket Camera drives `$00` for SRAM reads
//!      while capturing (`camera`); MBC7 drives `$FF` for disabled/unmapped
//!      registers (`mbc7`); `HuC3` drives `$01` on status/unsupported mode reads
//!      in `SameBoy` (`huc`); MBC2 drives only `D3..D0`, leaving `D7..D4`
//!      undriven (contract: OR with `$F0`, see `mbc2` and U-2052).
//!    - **Disabled-RAM writes:** Silently ignored across all mappers; never
//!      set `battery_dirty`.
//!    - **Divergence:** mGBA uses a PC-delta heuristic (`cartBusDecay`);
//!      Gambatte and ares return constant `$FF` (ares returns `$01` for
//!      disabled `HuC3`). Exact decay curves vary by board and console revision
//!      (U-2051).
//!
//! 4. **Power-on state and reset classes.**
//!    All power-on register values are deterministic (no uninitialized host
//!    memory or RNG in `top-core`).
//!
//!    ```text
//!    Mapper          ROM0    ROM1   RAM bank  RAM en  Other power-on defaults
//!    ROM_ONLY        0       1      -         false   -
//!    ROM_RAM ($08/9) 0       1      0         true    Always-enabled linear SRAM
//!    MBC1 / MBC1M    0       1      0         false   bank_low=0 (eff. 1), bank_high=0, mode=0
//!    MBC2            0       1      0         false   rom_bank=0 (eff. 1)
//!    MBC3 / MBC30    0       1      0         false   rom_bank=0 (eff. 1), rtc_mapped=false, latch_armed=false
//!    MBC5            0       1      0         false   rom_bank_low=1, rom_bank_high=0, rumble=off
//!    MBC6            0       A=2,B=3 A=0,B=0  false   flash_en=false, flash_wp=protected, bankA/B=ROM
//!    MBC7            0       1      -         false   en1=false, en2=false, accel X/Y=$8000, latch_ready=true, eeprom DO=1
//!    Camera          0       1      0         false   regs_mapped=false, cam_regs[0..$35]=0, idle
//!    HuC1            0       1      0         true    ir_mode=false (RAM mode active)
//!    HuC3            0       1      0         false   mode=0 (RAM R/O), rom_bank=1, ram_bank=0
//!    TAMA5           0       0      -         -       select=0, ready=0 (until $0A selected)
//!    MMM01           last-2  last-1 0         false   locked=false (unmapped menu mode), masks=0
//!    Wisdom Tree     0       1      -         false   32 KiB bank 0 (power-on undefined on real 74LS377; 0 deterministic)
//!    Sachen MMC1/2   0       1      -         -       base=0, mask=0, rom_bank=1, locked=true (boot overlay active)
//!    ```
//!
//!    - **SRAM power-on fill:** Non-battery SRAM resets to `$FF` on power-on
//!      and hard reset; battery-backed SRAM initializes to `$FF` when no save
//!      file is loaded and is preserved across soft/quick resets (`SameBoy`
//!      `Core/mbc.c:236`, `Core/gb.c:1646-1648`, `single-source (SameBoy)`).
//!      Real uninitialized SRAM exhibits chip-dependent garbage patterns, which
//!      deterministic emulation fixes to `$FF` so games detect absent save
//!      signatures reliably.
//!    - **RTC across resets:** Battery-backed RTC registers persist across
//!      console resets (power comes from the cartridge coin cell, not `VCC`;
//!      consensus \[1]\[6]).
//!
//! 5. **Cross-mapper bus rules and wrapping.**
//!    - **ROM bank wrapping:** Physical mask ROMs are power-of-two sized; bank
//!      indices wrap via `(effective_addr) & (rom_pow2_size - 1)` when the
//!      image is a power of two (consensus \[1]\[3]\[4]\[5]\[6]). For
//!      non-power-of-two raw images (e.g. truncated or homebrew builds),
//!      `top-cart` rounds the addressable aperture up to the next power-of-two
//!      bank multiple (minimum 32 KiB) filled with `$FF`, while preserving the
//!      exact unmodified image bytes and length for hashing and identity
//!      (`top_cart::gb`).
//!    - **SRAM bank wrapping:** Power-of-two SRAM wraps via
//!      `((addr & 0x1FFF) + bank * 0x2000) & (ram_size - 1)`.
//!    - **OAM DMA and HDMA interaction:** On DMG, cartridge ROM/RAM and WRAM
//!      share the external main bus; on CGB, WRAM has a dedicated bus while
//!      cartridge ROM/RAM share `GB_BUS_MAIN` \[1] (`Core/memory.c:15-27`).
//!      Bus-conflict routing during OAM DMA and HDMA is owned by `top-core::gb::board`
//!      (R-SYS); the cartridge responds identically to CPU and DMA read strobes.
//!    - **`PHI` clock delivery:** The board must notify the cartridge of
//!      `PHI`-clocked M-cycles (suspended while `halted || stopped`) so
//!      `camera` capture timers and `mbc7` accelerometer windows advance on
//!      real `PHI` edges (normal and double speed).
//!
//! 6. **Cross-emulator divergence summary (`SameBoy` contract vs peers).**
//!
//!    ```text
//!    Topic                      SameBoy (contract)          Gambatte                   mGBA                       ares
//!    ROM+RAM ($08/$09)          RAM unreachable (NO_MBC)    Routed to MBC2             RAM unreachable (NONE)     Always-enabled Linear RAM (*)
//!    Open-bus read              data_bus, 12 half-T decay   Constant $FF               PC-distance decay          Constant $FF ($01 HuC3)
//!    MBC1 MODE write            Immediate effect            Delayed until bank write   Immediate effect           Immediate effect
//!    MBC1M RAM in mode 1        Forced to bank 0            Fixed bank 0               Uses bankHi & 3            Unbanked, no RAM gate
//!    MBC1M 00->01 adjust        Checks 5-bit bank_low       Checks 5-bit rombank       Checks 5-bit bankLo        Missing (4-bit direct)
//!    MBC2 addr decode           addr & $4100 ($0000/$0100)  addr & $6100 (bug: $2100)  addr & $C100 ($0000/$0100) addr < $4000, bit 8
//!    MBC2 .sav layout           512 B unpacked (1 B/cell)   512 B unpacked             256 B packed (2 cells/B)   256 B packed
//!    MBC3 RTC latch             Any $6000-$7FFF write       0 -> 1 transition (*)      0 -> 1 transition (*)      0 -> 1 transition (*)
//!    MBC3 live vs latched       Separate; write -> live     Base time + latch snapshot Single rtcRegs (no split)  Separate; write -> live
//!    MBC3 invalid S/M/H tick    Checks !=60/!=24 (no wrap)  Derived from unix time     Derived from unix time     Checks ==60/==24
//!    MBC5 RAM enable            Full 8-bit == $0A (*)       Low nibble == $0A          Only $00/$0A (ignores rest) Low nibble == $0A
//!    MBC5 rumble addr           $4000-$5FFF                 $4000-$4FFF only           $4000-$5FFF                $4000-$5FFF
//!    MBC6                       Unsupported                 Unsupported                Banking only (no flash wr) Banking only (no flash wr)
//!    MBC7 EEPROM size           256 B fixed                 Unsupported                256 B fixed                256 B / 512 B (Command M.)
//!    MBC7 EEPROM .sav order     Little-endian u16           Unsupported                Big-endian u16             Native M93LCx6 bytes
//!    MBC7 $Ax8x bits 5..2       Read as 0                   Unsupported                Read last written value    Read as 1
//!    MBC7 $Ax0x=$55 reset       Resets X/Y latch to $8000   Unsupported                Arms latch only            Resets X/Y latch to $81D0
//!    Camera capture SRAM        Evaluated on-the-fly read   Unsupported                Commits to SRAM at trigger Unsupported
//!    HuC1 $0000-$1FFF           $xE=IR, else RAM (always)   MBC1-like $xA enable       $0E=IR, else RAM           MBC1-like $xA enable
//!    HuC3 RTC protocol          Executes on $B write        Legacy modeflag model      Executes on $D commit (*)  No RTC/IR/speaker
//!    HuC3 save suffix           17 B packed struct          Base time (libretro)       136 B (256 nibbles + u64)  None
//!    TAMA5                      Unsupported                 Unsupported                4-page TC8521AM + 32 B RAM HLE BCD RTC + 32 B RAM
//!    MMM01                      Full regs + menu rotate     Unsupported                Simplified (no mux/masks)  Simplified (no mux/masks)
//!    Unlicensed mappers         None (except TPP1 homebrew) Sachen MMC1 only           12+ unlicensed boards      None
//!    ```
//!
//!    `(*)` marks cases where hardware measurements or multi-emulator consensus
//!    supersede a known simplification or gap in `SameBoy`; each override is
//!    justified in its respective submodule.
//!
//! # Known unknowns
//!
//! - `U-2050` — Discrete-decoder wiring and RAM gating of mapperless `$08`/`$09` boards.
//! - `U-2051` — Physical open-bus decay curve and console/cartridge variance.
//! - `U-2052` — MBC2 built-in RAM upper-nibble floating-bus electrical behavior.
//! - `U-2053` — MBC3 latch disarming on non-`$00`/`$01` writes and non-RTC `$08–$0C` decode.
//! - `U-2054` — MBC3 RTC 4 µs inter-access timing window and revision rollover edge cases.
//! - `U-2055` — MBC5 RAM enable register bit-width across silicon revisions.
//! - `U-2056` — MBC6 Macronix/Sharp flash timing, `/WP` decode width and status toggle bits.
//! - `U-2057` — MBC7 ROM bank 0 mapping, `$Ax8x` unused bits, 1.2 ms `PHI` noise and `.sav` endianness.
//! - `U-2058` — Pocket Camera mid-capture cancellation, `A005` calibration curve and progressive SRAM write timing.
//! - `U-2059` — `HuC1` ROM bank 0 behavior, RAM bank bit width and IR receiver timing.
//! - `U-2060` — `HuC3` undumped 4-bit MCU protocol (command `$2`, busy latency, tone frequencies).
//! - `U-2061` — Bandai TAMA5/TAMA6 undumped 2 KiB MCU ROM, exact command set and TC8521AM timing.
//! - `U-2062` — MMM01 unmapped-mode RAM access, `$4000–$7FFF` LSB and simultaneous mask+lock write.
//! - `U-2063` — Unlicensed mapper unconfirmed bit-swap tables, Rocket board and Sachen MMC2 CGB/AGB unlock count.
//! - `U-2064` — CGB header `$0143` PGB modes (`$88`/`$8C`) and incomplete printer/link peripheral metadata.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:1-292`, `Core/mbc.h:1-30`, `Core/memory.c:350-465,730-1310,1630-1645,1775-1800`,
//!    `Core/gb.c:175-190,300-340,760-1120,1640-1655`, `Core/timing.c:410-570`, `BootROMs/cgb_boot.asm:870-895`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/The_Cartridge_Header.md:1-451`, `src/nombc.md:1-8`, `src/CGB_Registers.md:1-233`,
//!    `src/Power_Up_Sequence.md:1-404`.
//! 3. Joonas Javanainen (Gekkio), [Game Boy: Complete Technical Reference (`gb-ctr`) at `8a7a0128e6`](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cartridges/intro.typ:1-47`, `appendix/external-bus.typ:1-222`.
//! 4. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:1-1185`.
//! 5. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:1-692`, `src/gb/memory.c:260-420`, `src/gb/gb.c:900-1150`.
//! 6. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/linear.cpp:1-44`, `mia/medium/game-boy.cpp:1-408`.
//! 7. `c-sp`, [gameboy-test-roms v7.0 (`8e1f6d7f3a`)](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0),
//!    `corpus/testroms/gb.sha1` (Mooneye `emulator-only/mbc*`, `rtc3test`, `mbc3-tester`, `gbmicrotest`).

pub mod sonar;

use alloc::{boxed::Box, vec::Vec};
use top_bus::av::Level;
use top_cart::gb::{self as resolver, BoardProfile, ClockWrite, Image, Options, ResolveError};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::{
    GbTimebase, Time,
    civil::{CivilTime, ClockAct},
};

use crate::SubmitError;

pub use mbc3::RtcSnapshot;
pub use resolver::RtcWarning;
pub use top_cart::gb::MapperKind as GbMapperKind;
pub use top_cart::gb::{MapperKind, UnsupportedMapper};
pub use top_cart::gb::{camera, huc, mbc1, mbc2, mbc3, mbc5, mbc6, mbc7, mmm01, tama5, unlicensed};

#[cfg(test)]
mod tests;

/// Cartridge image, geometry or persistence validation error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartError {
    TooSmall(usize),
    UnsupportedMapper(UnsupportedMapper),
    InvalidRamSizeCode(u8),
    InvalidGeometry,
    Resolution(ResolveError),
    SaveLengthMismatch { expected: usize, found: usize },
    NoRtc,
    InvalidRtcPhase,
    InvalidRtcCut,
    InvalidImportCut,
    InvalidDurableSave,
}

/// Immutable resolved cartridge geometry bound into machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbCartConfig {
    pub mapper: MapperKind,
    pub rom_banks: u16,
    pub ram_bytes: usize,
    pub battery: bool,
    pub cgb_flag: u8,
    pub header_checksum: u8,
    pub menu_at_start: bool,
}

impl From<BoardProfile> for GbCartConfig {
    fn from(profile: BoardProfile) -> Self {
        Self {
            mapper: profile.mapper,
            rom_banks: profile.rom_banks,
            ram_bytes: profile.ram_bytes,
            battery: profile.battery,
            cgb_flag: profile.cgb_flag,
            header_checksum: profile.header_checksum,
            menu_at_start: profile.menu_at_start,
        }
    }
}

impl GbCartConfig {
    /// Resolve a ROM for a caller that has selected the Game Boy family.
    ///
    /// # Errors
    /// Returns typed errors for invalid media or unsupported mappers.
    pub fn from_rom(rom: &[u8]) -> Result<Self, CartError> {
        let options = Options {
            assume_gb: true,
            ..Options::default()
        };
        Ok(resolve_rom(rom, options)?.profile.into())
    }

    fn validate(self, rom_len: usize) -> Result<(), CartError> {
        if !self.mapper.supported() {
            return Err(CartError::UnsupportedMapper(UnsupportedMapper::Known(
                self.mapper,
            )));
        }
        let ram_valid = match self.mapper {
            MapperKind::RomOnly => self.ram_bytes == 0,
            MapperKind::RomRam => matches!(self.ram_bytes, 0 | 2048 | 8192),
            MapperKind::Mbc2 => self.ram_bytes == 512,
            MapperKind::Mbc6 => self.ram_bytes == resolver::MBC6_SRAM_BYTES && self.battery,
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => {
                self.ram_bytes == self.mapper.eeprom_bytes()
                    && self.battery
                    && self.rom_banks <= 128
            }
            MapperKind::Tama5 => self.ram_bytes == 32 && self.battery,
            MapperKind::PocketSonar => self.ram_bytes == 0 && !self.battery,
            MapperKind::WisdomTree | MapperKind::M161 | MapperKind::SachenMmc1 => {
                self.ram_bytes == 0
            }
            _ => matches!(self.ram_bytes, 0 | 2048 | 8192 | 32768 | 65536 | 131_072),
        };
        let expected_banks = rom_len.div_ceil(0x4000).max(2).checked_next_power_of_two();
        if !ram_valid
            || (self.menu_at_start && self.mapper != MapperKind::Mmm01)
            || expected_banks != Some(usize::from(self.rom_banks))
            || rom_len == 0
        {
            return Err(CartError::InvalidGeometry);
        }
        Ok(())
    }
}

/// Mutable cartridge hardware state serialized under `GBCT` v2.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[retired(3)]
pub struct GbCartScalars {
    #[id(1)]
    pub mapper: MapperKind,
    #[id(2)]
    pub mbc1: mbc1::Mbc1Regs,
    // ID 3 was the CORE1 dirty flag. Writer bookkeeping is host-side.
    #[id(4)]
    mbc2: mbc2::Registers,
    #[id(5)]
    mbc3: mbc3::Registers,
    #[id(6)]
    mbc5: mbc5::Registers,
    #[id(7)]
    rtc: RtcSnapshot,
    /// The registers with which an MBC3 clock started. Nothing reads them back,
    /// so the phase of this record counts how often the date of a clock was set
    /// (ADR-0069 K3), for each clock chip. The record is part of the layouts of
    /// `SNES`, of a pair and of four consoles, which so stay as they are.
    #[id(8)]
    rtc_start: Option<RtcSnapshot>,
    #[id(9)]
    huc: huc::Registers,
    #[id(10)]
    tama5: tama5::Registers,
    #[id(11)]
    mbc6: mbc6::Registers,
    #[id(12)]
    mmm01: mmm01::Registers,
    #[id(13)]
    unlicensed: unlicensed::Registers,
    #[id(14)]
    mbc7: mbc7::Registers,
    #[id(15)]
    camera: camera::CameraRegs,
    #[id(16)]
    sonar: sonar::SonarRegs,
}

impl GbCartScalars {
    #[must_use]
    pub fn cold(mapper: MapperKind) -> Self {
        Self {
            mapper,
            mbc1: mbc1::Mbc1Regs::cold(),
            mbc2: mbc2::Registers::ZERO,
            mbc3: mbc3::Registers::ZERO,
            mbc5: mbc5::Registers::COLD,
            rtc: RtcSnapshot::ZERO,
            rtc_start: None,
            huc: huc::Registers::COLD,
            tama5: tama5::Registers::cold(),
            mbc6: mbc6::Registers::COLD,
            mmm01: mmm01::Registers::ZERO,
            unlicensed: unlicensed::Registers::cold(mapper),
            mbc7: mbc7::Registers::COLD,
            camera: camera::CameraRegs::cold(),
            sonar: sonar::SonarRegs::cold(),
        }
    }

    fn date_writes(&self) -> u32 {
        self.rtc_start.map_or(0, |start| start.phase)
    }

    /// The count wraps where a phase does, so the record stays a valid one.
    fn count_date_write(&mut self) {
        let start = self.rtc_start.get_or_insert(RtcSnapshot::ZERO);
        let wraps = u64::from(start.phase) + 1 == GbTimebase::TICKS_PER_SECOND;
        start.phase = if wraps { 0 } else { start.phase + 1 };
    }

    fn valid(&self, expected: MapperKind) -> bool {
        if self.mapper != expected || !expected.supported() {
            return false;
        }
        let cold = Self::cold(expected);
        let mbc3 = matches!(
            expected,
            MapperKind::Mbc3 | MapperKind::Mbc3Rtc | MapperKind::Mbc30 | MapperKind::Mbc30Rtc
        );
        (if matches!(expected, MapperKind::Mbc1 | MapperKind::Mbc1m) {
            self.mbc1.valid()
        } else {
            self.mbc1 == cold.mbc1
        }) && (if expected == MapperKind::Mbc2 {
            self.mbc2.valid()
        } else {
            self.mbc2 == cold.mbc2
        }) && (if mbc3 {
            self.mbc3
                .valid(expected.is_mbc30(), expected.has_mbc3_clock())
        } else {
            self.mbc3 == cold.mbc3
        }) && (if uses_mbc5_registers(expected) {
            self.mbc5.valid(has_rumble(expected))
        } else {
            self.mbc5 == cold.mbc5
        }) && (if expected.has_mbc3_clock() {
            self.rtc.valid()
        } else {
            self.rtc == cold.rtc
        }) && self
            .rtc_start
            .is_none_or(|start| expected.has_rtc_clock() && start.valid())
            && self.valid_tier2(expected, &cold)
    }

    fn valid_tier2(&self, expected: MapperKind, cold: &Self) -> bool {
        (if matches!(expected, MapperKind::Huc1 | MapperKind::Huc3) {
            self.huc.valid(expected)
        } else {
            self.huc == cold.huc
        }) && (if expected == MapperKind::Tama5 {
            self.tama5.valid()
        } else {
            self.tama5 == cold.tama5
        }) && (if expected == MapperKind::Mbc6 {
            self.mbc6.valid()
        } else {
            self.mbc6 == cold.mbc6
        }) && (if expected == MapperKind::Mmm01 {
            self.mmm01.valid()
        } else {
            self.mmm01 == cold.mmm01
        }) && (if expected.eeprom_bytes() != 0 {
            self.mbc7.valid(expected.eeprom_bytes())
        } else {
            self.mbc7 == cold.mbc7
        }) && (if expected == MapperKind::Camera {
            self.camera.valid()
        } else {
            self.camera == cold.camera
        }) && (if expected == MapperKind::PocketSonar {
            self.sonar.valid()
        } else {
            self.sonar == cold.sonar
        }) && self.unlicensed.valid(expected)
    }
}

const fn has_rumble(mapper: MapperKind) -> bool {
    matches!(mapper, MapperKind::Mbc5Rumble | MapperKind::NtOld2)
}

const fn uses_mbc5_registers(mapper: MapperKind) -> bool {
    matches!(
        mapper,
        MapperKind::Mbc5
            | MapperKind::Mbc5Rumble
            | MapperKind::LiCheng
            | MapperKind::Bbd
            | MapperKind::Hitek
            | MapperKind::NtOld1
            | MapperKind::NtOld2
            | MapperKind::NtNew
            | MapperKind::Sintax
    )
}

/// Cartridge register and wiring information for inspection tools.
pub trait CartInspect {
    fn active_rom_banks(&self) -> [u16; 2];
    fn active_ram_bank(&self) -> Option<u8>;
    fn ram_enabled(&self) -> bool;
    fn rtc_snapshot(&self) -> Option<RtcSnapshot>;
    fn cartridge_features(&self) -> CartFeatures;

    /// Read-only RTC inspection across MBC3/MBC30, `HuC3`, and TAMA5 clocks.
    fn rtc_inspect(&self) -> Option<CartRtcInspect> {
        self.rtc_snapshot().map(CartRtcInspect::Mbc3)
    }

    /// Read-only serial EEPROM inspection when the cartridge fits one (MBC7).
    fn eeprom_inspect(&self) -> Option<CartEepromInspect> {
        None
    }

    /// Read-only sensor/optical peripheral inspection (MBC7 tilt, Pocket Camera, `HuC` IR).
    fn sensor_inspect(&self) -> Option<CartSensorInspect> {
        None
    }

    /// Read-only MBC6 split-bank and sector-0 write-protect state, when mounted.
    fn mbc6_split_banks(&self) -> Option<([u8; 2], [u8; 2], bool)> {
        None
    }

    /// Read-only rumble motor activity when the cartridge reports rumble capability.
    fn rumble_active(&self) -> Option<bool> {
        None
    }

    /// Read-only Pocket Sonar state when a Pocket Sonar cartridge is mounted.
    fn sonar_inspect(&self) -> Option<CartSonarInspect> {
        None
    }
}

/// Read-only Pocket Sonar cartridge state for inspection tools.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartSonarInspect {
    pub rom_bank: u8,
    pub sonar_mode: bool,
    pub ping_high: bool,
    pub sample_latch: u8,
    pub current_len: u16,
    pub active_len: u16,
    pub active_cursor: u16,
    pub pending_events: u8,
}

/// Read-only cartridge RTC state across supported Game Boy clock chips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartRtcInspect {
    /// MBC3 / MBC30 live and latched registers (`[S, M, H, DL, DH]`) plus sub-second phase.
    Mbc3(RtcSnapshot),
    /// `HuC3` live (`$10..$16`) and latched (`$00..$06`) minute/day counters and mode latch.
    Huc3 {
        live_minutes: u16,
        live_days: u16,
        latched_minutes: u16,
        latched_days: u16,
        mode: u8,
    },
    /// Bandai TAMA5 `TC8521AM` BCD calendar clock readout.
    Tama5 {
        second: u8,
        minute: u8,
        hour: u8,
        day: u8,
        month: u8,
        year: u8,
        weekday: u8,
        timer_enabled: bool,
        hour_24: bool,
    },
}

/// Read-only serial Microwire EEPROM inspection (MBC7 `93LC56` / `93LC66`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartEepromInspect {
    pub capacity_bytes: usize,
    pub enabled: bool,
    /// Raw `$Ax8x` pin byte when the dual gate is enabled (`CS`, `CLK`, `DI`, `DO`).
    pub pins_raw: Option<u8>,
}

/// Read-only cartridge sensor and optical transceiver inspection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartSensorInspect {
    /// MBC7 `ADXL202E` 2-axis accelerometer state.
    Accelerometer {
        tilt_x: i16,
        tilt_y: i16,
        latched_x: Option<u16>,
        latched_y: Option<u16>,
    },
    /// Pocket Camera `MAC-GBD` + `M64282FP` sensor register state.
    Camera {
        regs_mapped: bool,
        capturing: bool,
        capture_m_cycles: u32,
        has_host_frame: bool,
        capture_reg: u8,
        gain_edge: u8,
        exposure: u16,
        edge_inv: u8,
        zero_cal: u8,
    },
    /// `HuC1` / `HuC3` infrared transceiver state.
    Infrared {
        mode: u8,
        ir_out: bool,
        ir_in: bool,
        speaker_capable: bool,
    },
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "cartridge hardware feature flags"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartFeatures {
    pub battery: bool,
    pub sram_bytes: usize,
    pub rtc: bool,
    pub rumble: bool,
    pub eeprom_bytes: usize,
    pub tilt: bool,
    pub camera: bool,
    pub flash_bytes: usize,
    pub infrared: bool,
    pub speaker: bool,
    pub sonar: bool,
}

/// Detached save payload and its writer confirmation token.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DurableSnapshot {
    pub generation: u64,
    pub sram: Box<[u8]>,
    pub rtc: Option<RtcSnapshot>,
    pub extra: DurableExtra,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DurableExtra {
    None,
    Huc3(Box<[u8; 256]>),
    Tama5([u8; 64]),
    Mbc6 {
        flash_and_hidden: Box<[u8]>,
        protected: bool,
    },
}

impl DurableSnapshot {
    /// Encode detached data. `epoch` is the host time beside the clock, in UTC
    /// seconds.
    ///
    /// # Errors
    /// Rejects inconsistent MBC6 snapshot geometry.
    pub fn encode(&self, epoch: u64) -> Result<Vec<u8>, CartError> {
        if let DurableExtra::Mbc6 {
            flash_and_hidden,
            protected,
        } = &self.extra
        {
            return resolver::encode_mbc6_save(&self.sram, flash_and_hidden, *protected)
                .ok_or(CartError::InvalidDurableSave);
        }
        let mut bytes = self.sram.to_vec();
        match &self.extra {
            DurableExtra::None => {
                if let Some(rtc) = self.rtc {
                    bytes.extend_from_slice(&resolver::encode_mbc3_rtc(
                        rtc.live,
                        rtc.latched,
                        epoch,
                    ));
                }
            }
            DurableExtra::Huc3(registers) => {
                bytes.extend_from_slice(&resolver::encode_huc3_rtc(registers, epoch));
            }
            DurableExtra::Tama5(pages) => {
                bytes.extend_from_slice(&resolver::encode_tama5_rtc(pages, epoch));
            }
            DurableExtra::Mbc6 { .. } => unreachable!(),
        }
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DurableImport {
    pub sram: SramImport,
    /// The host time beside the saved clock, in UTC seconds. `None` without a
    /// usable saved clock.
    pub stamp: Option<u64>,
    pub warning: Option<RtcWarning>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SramImport {
    pub missing_bytes: usize,
    pub surplus_bytes: usize,
}

/// Mounted Game Boy cartridge owned by the board.
pub struct GbCart {
    config: GbCartConfig,
    rom: Box<[u8]>,
    ram: Option<MemBlock>,
    scalars: GbCartScalars,
    generation: u64,
    confirmed: u64,
    saved_sram: Box<[u8]>,
    saved_clock: SavedClock,
}

/// What the last confirmed save holds beside its memory. The cells that count
/// by themselves are left out: a clock that only ticks needs no write
/// (ADR-0069 K4).
struct SavedClock {
    date_writes: u32,
    /// The control bits of an MBC3 clock.
    control: u8,
    extra: DurableExtra,
}

impl GbCart {
    /// Resolve and mount immutable ROM bytes with optional exact-size save RAM.
    ///
    /// # Errors
    /// Returns typed errors for invalid media, mapper, geometry or save length.
    pub fn new(
        mut rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        ram_id: MemId,
    ) -> Result<Self, CartError> {
        let options = Options {
            assume_gb: true,
            ..Options::default()
        };
        let resolution = resolve_rom(&rom, options)?;
        let profile = resolution.profile;
        if profile.rom_bytes != rom.len() {
            rom = Box::from(&rom[..profile.rom_bytes]);
        }
        Self::with_config(profile.into(), rom, save_ram, ram_id)
    }

    /// Mount immutable ROM bytes with an already resolved geometry.
    ///
    /// # Errors
    /// Returns typed errors for unsupported geometry or invalid save length.
    pub fn with_config(
        config: GbCartConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        ram_id: MemId,
    ) -> Result<Self, CartError> {
        config.validate(rom.len())?;
        if let Some(bytes) = save_ram
            && !matches!(
                config.mapper,
                MapperKind::Huc3 | MapperKind::Tama5 | MapperKind::Mbc6
            )
            && bytes.len() != config.ram_bytes
            && !(config.mapper == MapperKind::Mbc2 && bytes.len() == 256)
        {
            return Err(CartError::SaveLengthMismatch {
                expected: config.ram_bytes,
                found: bytes.len(),
            });
        }
        let ram = (config.ram_bytes != 0 || config.mapper == MapperKind::Camera).then(|| {
            MemBlock::new(
                ram_id,
                if config.battery {
                    MemClass::Durable
                } else {
                    MemClass::Volatile
                },
                // Keep mapper-local volatile/flash staging in the cartridge
                // memory instance so board snapshots capture them with SRAM.
                config.ram_bytes
                    + match config.mapper {
                        MapperKind::Mbc6 => {
                            resolver::MBC6_FLASH_BYTES + resolver::MBC6_HIDDEN_BYTES
                        }
                        MapperKind::Camera => camera::EXTRA_BLOCK_BYTES,
                        _ => 0,
                    },
            )
        });
        let mut cart = Self {
            config,
            rom,
            ram,
            scalars: GbCartScalars::cold(config.mapper),
            generation: 0,
            confirmed: 0,
            saved_sram: Box::default(),
            saved_clock: SavedClock {
                date_writes: 0,
                control: 0,
                extra: DurableExtra::None,
            },
        };
        if matches!(
            config.mapper,
            MapperKind::Huc3 | MapperKind::Tama5 | MapperKind::Mbc6
        ) {
            cart.import_durable(save_ram.unwrap_or(&[]))?;
        } else {
            cart.import_sram(save_ram.unwrap_or(&[]));
        }
        Ok(cart)
    }

    #[must_use]
    pub const fn config(&self) -> GbCartConfig {
        self.config
    }

    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    #[must_use]
    pub const fn scalars(&self) -> GbCartScalars {
        self.scalars
    }

    /// Restore validated hardware registers and invalidate earlier writer confirmations.
    ///
    /// # Errors
    /// Rejects invalid registers and mapper mismatches.
    pub fn restore(&mut self, src: &GbCartScalars) -> Result<(), StateError> {
        <Self as Stateful>::validate(src, &self.config)?;
        self.load_scalars(src);
        Ok(())
    }

    pub fn reset(&mut self) {
        let previous = self.scalars;
        self.scalars = GbCartScalars::cold(self.config.mapper);
        self.scalars.rtc = previous.rtc;
        self.scalars.rtc_start = previous.rtc_start;
        self.scalars.huc = previous.huc;
        self.scalars.huc.reset();
        self.scalars.tama5.clock = previous.tama5.clock;
        self.scalars.mbc6 = previous.mbc6;
        self.scalars.mbc6.reset();
        self.scalars.mbc7.tilt = previous.mbc7.tilt;
        self.scalars.camera = previous.camera;
        self.scalars.camera.reset();
        self.scalars.sonar = previous.sonar;
        self.scalars.sonar.reset();
        if !self.config.battery
            && let Some(ram) = &mut self.ram
        {
            let fill = if self.config.mapper == MapperKind::Mbc2 {
                0x0f
            } else {
                0xff
            };
            let len = if self.config.mapper == MapperKind::Camera {
                self.config.ram_bytes
            } else {
                ram.len()
            };
            let _ = ram.fill(0, len, fill);
        }
        if self.config.mapper == MapperKind::Camera
            && let Some(ram) = &mut self.ram
        {
            let _ = ram.fill(
                self.config.ram_bytes + camera::FRAME_PIXELS,
                camera::FRAME_PIXELS,
                0,
            );
        }
    }

    #[must_use]
    pub const fn ram_block(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    #[must_use]
    pub const fn ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut()
    }

    #[must_use]
    pub fn ram_bytes(&self) -> &[u8] {
        self.ram
            .as_ref()
            .map_or(&[], |ram| &ram.bytes()[..self.config.ram_bytes])
    }

    #[must_use]
    pub const fn battery_dirty(&self) -> bool {
        self.generation != self.confirmed
    }

    #[must_use]
    pub const fn dirty_generation(&self) -> Option<u64> {
        if self.battery_dirty() {
            Some(self.generation)
        } else {
            None
        }
    }

    /// Export the current candidate if it differs from the last confirmed one.
    /// The session owns confirmation and file I/O.
    #[must_use]
    pub fn durable_snapshot(&self) -> Option<DurableSnapshot> {
        self.battery_dirty().then(|| self.durable_now())
    }

    /// Export what a save holds now, with the clock as it stands.
    #[must_use]
    pub fn durable_now(&self) -> DurableSnapshot {
        DurableSnapshot {
            generation: self.generation,
            sram: self.export_sram(),
            rtc: self.rtc_snapshot(),
            extra: self.durable_extra(),
        }
    }

    /// How often the guest set the date of the clock (ADR-0069 K3).
    #[must_use]
    pub fn date_writes(&self) -> u32 {
        self.scalars.date_writes()
    }

    /// Acknowledge the exact snapshot written by the confirmed session writer.
    pub fn confirm_saved(&mut self, generation: u64) -> bool {
        if self.dirty_generation() == Some(generation) {
            self.confirm_battery();
            true
        } else {
            false
        }
    }

    pub fn confirm_battery(&mut self) {
        self.saved_sram = self.export_sram();
        self.saved_clock = SavedClock {
            date_writes: self.date_writes(),
            control: self.scalars.rtc.control(),
            extra: self.durable_extra(),
        };
        self.confirmed = self.generation;
    }

    fn durable_extra(&self) -> DurableExtra {
        match self.config.mapper {
            MapperKind::Huc3 => DurableExtra::Huc3(Box::new(self.scalars.huc.mcu)),
            MapperKind::Tama5 => DurableExtra::Tama5(self.scalars.tama5.clock.pages),
            MapperKind::Mbc6 => DurableExtra::Mbc6 {
                flash_and_hidden: Box::from(self.flash_and_hidden()),
                protected: self.scalars.mbc6.protected,
            },
            _ => DurableExtra::None,
        }
    }

    fn flash_and_hidden(&self) -> &[u8] {
        self.ram
            .as_ref()
            .map_or(&[], |ram| &ram.bytes()[self.config.ram_bytes..])
    }

    fn clock_matches_saved(&self) -> bool {
        self.saved_clock.date_writes == self.date_writes()
            && self.saved_clock.control == self.scalars.rtc.control()
            && self.extra_matches_saved()
    }

    fn extra_matches_saved(&self) -> bool {
        // The cells that do not count by themselves.
        fn same(saved: &[u8], now: &[u8], counts: impl Fn(usize) -> bool) -> bool {
            saved == now || (0..saved.len()).all(|cell| saved[cell] == now[cell] || counts(cell))
        }
        match &self.saved_clock.extra {
            DurableExtra::None => !matches!(
                self.config.mapper,
                MapperKind::Mbc6 | MapperKind::Huc3 | MapperKind::Tama5
            ),
            DurableExtra::Huc3(mcu) => same(&**mcu, &self.scalars.huc.mcu, huc::Registers::counts),
            DurableExtra::Tama5(pages) => {
                same(pages, &self.scalars.tama5.clock.pages, tama5::Clock::counts)
            }
            DurableExtra::Mbc6 {
                flash_and_hidden,
                protected,
            } => {
                flash_and_hidden.as_ref() == self.flash_and_hidden()
                    && *protected == self.scalars.mbc6.protected
            }
        }
    }

    /// Seed durable cartridge data. A saved clock takes its registers and does
    /// not go on from them: [`Self::advance_rtc_offline`] does that.
    ///
    /// # Errors
    /// Rejects invalid MBC6 container metadata or an incorrect EEPROM capacity.
    pub fn import_durable(&mut self, data: &[u8]) -> Result<DurableImport, CartError> {
        if self.config.mapper == MapperKind::Mbc6 {
            return self.import_mbc6(data);
        }
        let eeprom_bytes = self.config.mapper.eeprom_bytes();
        if eeprom_bytes != 0 && data.len() != eeprom_bytes {
            return Err(CartError::SaveLengthMismatch {
                expected: eeprom_bytes,
                found: data.len(),
            });
        }
        if !self.config.mapper.has_rtc_clock() {
            return Ok(DurableImport {
                sram: self.import_sram(data),
                stamp: None,
                warning: None,
            });
        }
        let (ram, footer) = data.split_at(data.len().min(self.config.ram_bytes));
        let sram = self.import_sram(ram);
        let (stamp, warning) = match self.config.mapper {
            MapperKind::Huc3 => {
                let import = resolver::decode_huc3_rtc(footer);
                self.scalars.huc.import(import.registers);
                (import.stamp, import.warning)
            }
            MapperKind::Tama5 => {
                let import = resolver::decode_tama5_rtc(footer, tama5::Clock::cold().pages);
                self.scalars.tama5.clock.import(import.registers);
                (import.stamp, import.warning)
            }
            _ => {
                let import = resolver::decode_mbc3_rtc(footer);
                self.set_rtc_start(RtcSnapshot {
                    live: import.live,
                    latched: import.latched,
                    ..RtcSnapshot::ZERO
                })?;
                (import.stamp, import.warning)
            }
        };
        self.confirm_battery();
        Ok(DurableImport {
            sram,
            stamp,
            warning,
        })
    }

    fn import_mbc6(&mut self, data: &[u8]) -> Result<DurableImport, CartError> {
        let import = resolver::decode_mbc6_save(data);
        if import.is_none() && data.len() > self.config.ram_bytes {
            return Err(CartError::InvalidDurableSave);
        }
        self.seed_mbc6(data, import)
    }

    /// Seed MBC6 from exact-size split SRAM and flash arrays.
    ///
    /// # Errors
    /// Rejects another mapper or incorrectly sized arrays.
    pub fn import_mbc6_split(
        &mut self,
        sram: &[u8],
        flash: &[u8],
    ) -> Result<DurableImport, CartError> {
        if self.config.mapper != MapperKind::Mbc6 {
            return Err(CartError::InvalidGeometry);
        }
        let import =
            resolver::Mbc6Import::from_split(sram, flash).ok_or(CartError::InvalidDurableSave)?;
        self.seed_mbc6(sram, Some(import))
    }

    fn seed_mbc6(
        &mut self,
        data: &[u8],
        import: Option<resolver::Mbc6Import<'_>>,
    ) -> Result<DurableImport, CartError> {
        let sram = self.import_sram(import.map_or(data, |save| save.sram));
        let mem = self.ram.as_mut().ok_or(CartError::InvalidGeometry)?;
        let offset = self.config.ram_bytes;
        let _ = mem.fill(offset, mem.len() - offset, 0xff);
        if let Some(save) = import {
            let _ = mem.write(offset, save.flash);
            if let Some(hidden) = save.hidden {
                let _ = mem.write(offset + resolver::MBC6_FLASH_BYTES, hidden);
            }
        }
        self.scalars.mbc6.protected = import.is_some_and(|save| save.sector_zero_protected);
        self.confirm_battery();
        Ok(DurableImport {
            sram,
            stamp: None,
            warning: None,
        })
    }

    fn export_sram(&self) -> Box<[u8]> {
        match self.config.mapper {
            MapperKind::Mbc2 if self.config.battery => {
                self.ram_bytes().iter().map(|byte| byte & 0x0f).collect()
            }
            _ if self.config.battery => Box::from(self.ram_bytes()),
            _ => Box::default(),
        }
    }

    /// Seed SRAM, padding absent bytes and reporting unexpected surplus.
    pub fn import_sram(&mut self, data: &[u8]) -> SramImport {
        let expected = self.config.ram_bytes;
        let mbc2 = self.config.mapper == MapperKind::Mbc2;
        let packed = mbc2 && data.len() == 256;
        if let Some(ram) = &mut self.ram {
            if mbc2 {
                for index in 0..expected {
                    let byte = if packed {
                        data[index / 2] >> ((index & 1) * 4)
                    } else {
                        data.get(index).copied().unwrap_or(0xff)
                    };
                    let _ = ram.set(index, byte & 0x0f);
                }
            } else {
                let copied = expected.min(data.len());
                let _ = ram.write(0, &data[..copied]);
                let _ = ram.fill(copied, expected - copied, 0xff);
            }
            self.saved_sram = self.export_sram();
            self.invalidate_writer();
        }
        SramImport {
            missing_bytes: if packed {
                0
            } else {
                expected.saturating_sub(data.len())
            },
            surplus_bytes: data.len().saturating_sub(expected),
        }
    }

    /// Seed the live and latched RTC registers, retaining the fractional emulated phase.
    ///
    /// # Errors
    /// Rejects a missing RTC or a phase outside one emulated second.
    pub fn import_rtc(&mut self, rtc: RtcSnapshot) -> Result<(), CartError> {
        self.scalars.rtc = self.normalized_rtc(rtc)?;
        self.saved_clock.control = self.scalars.rtc.control();
        self.invalidate_writer();
        Ok(())
    }

    /// Apply the normalized RTC start input and retain it across savestates.
    ///
    /// # Errors
    /// Rejects a missing RTC or a phase outside one emulated second.
    pub fn set_rtc_start(&mut self, rtc: RtcSnapshot) -> Result<(), CartError> {
        self.import_rtc(rtc)?;
        self.scalars.rtc_start = Some(self.scalars.rtc);
        self.saved_clock.date_writes = self.date_writes();
        Ok(())
    }

    fn normalized_rtc(&self, rtc: RtcSnapshot) -> Result<RtcSnapshot, CartError> {
        if !self.config.mapper.has_mbc3_clock() {
            return Err(CartError::NoRtc);
        }
        let normalized = rtc.normalized();
        if !normalized.valid() {
            return Err(CartError::InvalidRtcPhase);
        }
        Ok(normalized)
    }

    /// Go on by the seconds that the clock was away.
    pub fn advance_rtc_offline(&mut self, elapsed_seconds: u64) {
        match self.config.mapper {
            MapperKind::Huc3 => self.scalars.huc.advance(elapsed_seconds),
            MapperKind::Tama5 => self.scalars.tama5.clock.advance(elapsed_seconds),
            mapper if mapper.has_mbc3_clock() => self.scalars.rtc.advance(elapsed_seconds),
            _ => false,
        };
    }

    /// Set the clock to a date, as if the guest had. Only TAMA5 has one; the
    /// other clocks count days, and nothing changes there.
    pub fn set_rtc_date(&mut self, date: CivilTime) {
        if self.config.mapper == MapperKind::Tama5 {
            self.scalars.tama5.clock.set_date(&date.civil());
            self.wrote(ClockWrite::Date);
        }
    }

    /// Change the clock while the machine runs. `false` without a clock, and
    /// for a date on a clock that has none. The change goes into the save.
    pub fn change_clock(&mut self, act: ClockAct) -> bool {
        match act {
            ClockAct::Set(date) if self.config.mapper == MapperKind::Tama5 => {
                self.set_rtc_date(date);
            }
            ClockAct::Advance(seconds) if self.config.mapper.has_rtc_clock() => {
                self.advance_rtc_offline(seconds);
                self.mark_dirty();
            }
            _ => return false,
        }
        true
    }

    #[inline]
    pub fn tick_rtc(&mut self, gb_ticks: u64) {
        match self.config.mapper {
            MapperKind::Huc3 => self.scalars.huc.tick(gb_ticks),
            MapperKind::Tama5 => self.scalars.tama5.clock.tick(gb_ticks),
            mapper if mapper.has_mbc3_clock() => self.scalars.rtc.tick(gb_ticks),
            _ => false,
        };
    }

    fn wrote(&mut self, write: ClockWrite) {
        if write == ClockWrite::Date {
            self.scalars.count_date_write();
        }
        if write != ClockWrite::Nothing {
            self.mark_dirty();
        }
    }

    fn mark_dirty(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn invalidate_writer(&mut self) {
        // Restoring speculative or retained state always revokes old tokens.
        // Compare with the last acknowledged data so recovery of a retained
        // cut cannot erase pending changes. Only the session can commit it.
        self.mark_dirty();
        let same_sram = !self.config.battery || self.saved_sram.as_ref() == self.ram_bytes();
        if same_sram && self.clock_matches_saved() {
            self.confirmed = self.generation;
        }
    }

    /// Buffer the latest canonical `128 × 112` `L8` frame for a Pocket Camera cartridge.
    /// Does not modify SRAM or interrupt an active capture; latched at the next `CAPTURE` `0 -> 1` edge.
    pub fn set_camera_frame(&mut self, frame: &[u8; camera::FRAME_PIXELS]) {
        if self.config.mapper == MapperKind::Camera
            && let Some(ram) = &mut self.ram
        {
            self.scalars
                .camera
                .set_host_frame(ram, self.config.ram_bytes, frame);
        }
    }

    /// Admit a timestamped `0..=256`-byte Pocket Sonar water-column profile event.
    ///
    /// # Errors
    /// Rejects non-sonar cartridges, foreign/terminal/past timestamps, payloads
    /// longer than 256 bytes, and full queues atomically.
    pub fn submit_sonar_profile(
        &mut self,
        at: Time,
        cut: Time,
        samples: &[u8],
    ) -> Result<(), SubmitError> {
        if self.config.mapper != MapperKind::PocketSonar {
            return Err(SubmitError::Invalid);
        }
        self.scalars.sonar.submit_profile(at, cut, samples)
    }

    /// Earliest scheduled Pocket Sonar profile update tick, if any.
    #[must_use]
    pub const fn next_sonar_event_at(&self) -> Option<u64> {
        if matches!(self.config.mapper, MapperKind::PocketSonar) {
            self.scalars.sonar.next_event_at()
        } else {
            None
        }
    }

    /// Apply all Pocket Sonar profile updates due at `at` before that tick's cartridge strobe.
    pub fn apply_sonar_events(&mut self, at: u64) {
        if self.config.mapper == MapperKind::PocketSonar {
            self.scalars.sonar.apply_due_events(at);
        }
    }

    /// Read-only view of Pocket Sonar register and profile state, when mounted.
    #[must_use]
    pub const fn sonar_regs(&self) -> Option<&sonar::SonarRegs> {
        if matches!(self.config.mapper, MapperKind::PocketSonar) {
            Some(&self.scalars.sonar)
        } else {
            None
        }
    }

    /// Whether a Pocket Camera capture is currently active (`CAPTURE` bit 0 == `1`).
    #[must_use]
    pub const fn camera_capturing(&self) -> bool {
        matches!(self.config.mapper, MapperKind::Camera) && self.scalars.camera.capturing()
    }

    /// Whether this cartridge mapper requires per-tick RTC or rumble updates.
    #[inline]
    #[must_use]
    pub const fn needs_live_tick(&self) -> bool {
        matches!(
            self.config.mapper,
            MapperKind::Huc3 | MapperKind::Tama5 | MapperKind::Mbc5Rumble
        ) || self.config.mapper.has_mbc3_clock()
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub const fn is_camera(&self) -> bool {
        matches!(self.config.mapper, MapperKind::Camera)
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub const fn needs_bus_observe(&self) -> bool {
        self.config.mapper.is_unlicensed_tier2()
    }

    /// Seam for devices clocked from cartridge PHI, suspended during HALT/STOP.
    #[inline]
    pub fn clock_phi(&mut self, m_cycles: u32) {
        if self.config.mapper == MapperKind::Camera
            && let Some(ram) = &mut self.ram
            && self
                .scalars
                .camera
                .clock_phi(ram, self.config.ram_bytes, m_cycles)
            && self.config.battery
        {
            self.mark_dirty();
        }
    }

    #[must_use]
    #[inline]
    pub fn peek_rom_raw(&self, offset: usize) -> u8 {
        self.rom.get(offset).copied().unwrap_or(0xff)
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub fn read_rom(&self, addr: u16) -> u8 {
        let mapper = self.config.mapper;
        if matches!(mapper, MapperKind::RomOnly | MapperKind::RomRam) {
            return self.peek_rom_raw(usize::from(addr));
        }
        if mapper == MapperKind::Mbc6 && (0x4000..=0x7fff).contains(&addr) {
            let (window, offset) = self.scalars.mbc6.window(addr);
            if let Some(byte) = self
                .ram
                .as_ref()
                .and_then(|mem| self.scalars.mbc6.flash_read(mem, window, offset))
            {
                return byte;
            }
            let mask = usize::from(self.config.rom_banks) * 0x4000 - 1;
            return self.peek_rom_raw(offset & mask);
        }
        let bank = usize::from(self.rom_bank(addr >= 0x4000));
        if mapper.is_unlicensed_tier2() {
            let offset = self.scalars.unlicensed.rom_offset(
                mapper,
                addr,
                bank,
                usize::from(self.config.rom_banks),
            );
            return self
                .scalars
                .unlicensed
                .read(mapper, addr, self.peek_rom_raw(offset));
        }
        let offset = usize::from(addr & 0x3fff);
        if mapper == MapperKind::Mmm01 && self.config.menu_at_start {
            let size = usize::from(self.config.rom_banks) * 0x4000;
            return self.peek_rom_raw((bank * 0x4000 + offset + 0x8000) & (size - 1));
        }
        if mapper == MapperKind::Mmm01 && !self.scalars.mmm01.locked() {
            return self.peek_rom_raw(self.rom.len().saturating_sub(0x8000) + usize::from(addr));
        }
        self.peek_rom_raw(bank * 0x4000 + offset)
    }

    #[inline]
    fn rom_bank(&self, upper: bool) -> u16 {
        self.selected_rom_bank(upper) & (self.config.rom_banks - 1)
    }

    #[inline]
    fn selected_rom_bank(&self, upper: bool) -> u16 {
        let mapper = self.config.mapper;
        let mbc1m = mapper == MapperKind::Mbc1m;
        match mapper {
            MapperKind::RomOnly | MapperKind::RomRam => u16::from(upper),
            MapperKind::Mbc1 | MapperKind::Mbc1m => {
                // Decode with all seven mapper bank bits before board mirroring.
                if upper {
                    self.scalars.mbc1.rom1_bank(mbc1m, 128)
                } else {
                    self.scalars.mbc1.rom0_bank(mbc1m, 128)
                }
            }
            MapperKind::Mmm01 => self.scalars.mmm01.rom_bank(upper, self.config.rom_banks),
            mapper if mapper.is_unlicensed_tier2() => {
                self.scalars
                    .unlicensed
                    .rom_bank(mapper, upper, self.scalars.mbc5)
            }
            _ if !upper => 0,
            MapperKind::Huc1 | MapperKind::Huc3 => u16::from(self.scalars.huc.rom_bank),
            MapperKind::Tama5 => u16::from(self.scalars.tama5.rom_bank),
            MapperKind::Mbc6 => u16::from(self.scalars.mbc6.rom_banks[0] / 2),
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => u16::from(self.scalars.mbc7.rom_bank),
            MapperKind::Mbc2 => self.scalars.mbc2.bank(),
            MapperKind::Mbc3 | MapperKind::Mbc3Rtc | MapperKind::Mbc30 | MapperKind::Mbc30Rtc => {
                self.scalars.mbc3.bank()
            }
            MapperKind::Mbc5 | MapperKind::Mbc5Rumble => self.scalars.mbc5.rom_bank,
            MapperKind::Camera => u16::from(self.scalars.camera.rom_bank),
            MapperKind::PocketSonar => u16::from(self.scalars.sonar.rom_bank),
            _ => 0,
        }
    }

    pub(super) fn selected_rom_offset(&self, addr: u16) -> Option<usize> {
        let mapper = self.config.mapper;
        if mapper == MapperKind::Mbc6 && addr >= 0x4000 {
            let (window, offset) = self.scalars.mbc6.window(addr);
            let flash = self
                .ram
                .as_ref()
                .and_then(|ram| self.scalars.mbc6.flash_read(ram, window, offset));
            return flash.is_none().then_some(offset);
        }
        let bank = usize::from(self.selected_rom_bank(addr >= 0x4000));
        if mapper.is_unlicensed_tier2() {
            return Some(self.scalars.unlicensed.rom_offset(mapper, addr, bank, 1024));
        }
        let offset = bank * 0x4000 + usize::from(addr & 0x3fff);
        Some(
            if mapper == MapperKind::Mmm01 && self.config.menu_at_start {
                (offset + 0x8000) & (usize::from(self.config.rom_banks) * 0x4000 - 1)
            } else if mapper == MapperKind::Mmm01 && !self.scalars.mmm01.locked() {
                self.rom.len().saturating_sub(0x8000) + usize::from(addr)
            } else {
                offset
            },
        )
    }

    pub(super) fn selected_sram_bank(&self, addr: u16) -> Option<(u8, usize)> {
        let mapper = self.config.mapper;
        // The HuC command and IR windows are peripheral ports, outside SRAM.
        if (mapper == MapperKind::Huc1 && self.scalars.huc.mode == 0xe)
            || (mapper == MapperKind::Huc3 && matches!(self.scalars.huc.mode, 0xb..=0xe))
        {
            return None;
        }
        if mapper == MapperKind::Mbc6 && self.config.ram_bytes != 0 {
            Some((
                self.scalars.mbc6.ram_banks[usize::from(addr >= 0xb000)],
                0x1000,
            ))
        } else {
            Some((self.selected_ram_bank()?, 0x2000))
        }
    }

    fn selected_ram_bank(&self) -> Option<u8> {
        if self.config.ram_bytes == 0 {
            return None;
        }
        let bank = match self.config.mapper {
            MapperKind::Mbc1 if self.scalars.mbc1.mode => self.scalars.mbc1.bank2,
            MapperKind::RomRam
            | MapperKind::Mbc2
            | MapperKind::Mbc1
            | MapperKind::Mbc1m
            | MapperKind::SachenMmc2 => 0,
            MapperKind::Mbc3 | MapperKind::Mbc3Rtc | MapperKind::Mbc30 | MapperKind::Mbc30Rtc => {
                self.scalars.mbc3.ram_bank(self.config.mapper.is_mbc30())?
            }
            MapperKind::Huc1 | MapperKind::Huc3 => self.scalars.huc.ram_bank,
            MapperKind::Mmm01 => self.scalars.mmm01.ram_bank(),
            MapperKind::Mbc6 => self.scalars.mbc6.ram_banks[0],
            MapperKind::Camera => {
                (!self.scalars.camera.regs_mapped).then_some(self.scalars.camera.ram_bank)?
            }
            mapper if uses_mbc5_registers(mapper) => self.scalars.mbc5.ram_bank,
            _ => return None,
        };
        Some(bank)
    }

    pub(super) fn sram_gate_blocks(&self, addr: u16, read: bool) -> bool {
        self.selected_sram_bank(addr).is_some() && self.ram_offset(addr, read).is_none()
    }

    pub(super) fn sram_needs_disabling(&self) -> bool {
        self.config.battery
            && self.config.ram_bytes != 0
            && !matches!(
                self.config.mapper,
                MapperKind::RomRam | MapperKind::SachenMmc2
            )
            && self.ram_enabled()
            && self.selected_sram_bank(0xa000).is_some()
    }

    /// Write to the mapper's ROM-window control registers.
    pub fn write_rom(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        match mapper {
            MapperKind::Mbc1 | MapperKind::Mbc1m => self.scalars.mbc1.write_reg(addr, value),
            MapperKind::Mbc2 => self.scalars.mbc2.write(addr, value),
            MapperKind::Mbc3 | MapperKind::Mbc3Rtc | MapperKind::Mbc30 | MapperKind::Mbc30Rtc => {
                let latch = self.scalars.mbc3.write(
                    addr,
                    value,
                    mapper.is_mbc30(),
                    mapper.has_mbc3_clock(),
                );
                if latch {
                    self.scalars.rtc.latch();
                }
            }
            MapperKind::Mbc5 | MapperKind::Mbc5Rumble => {
                self.scalars
                    .mbc5
                    .write(addr, value, mapper == MapperKind::Mbc5Rumble);
            }
            MapperKind::Huc1 | MapperKind::Huc3 => self.scalars.huc.write_rom(mapper, addr, value),
            MapperKind::Mmm01 => self.scalars.mmm01.write(addr, value),
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => self.scalars.mbc7.write_rom(addr, value),
            MapperKind::Mbc6 => {
                if let Some(mem) = &mut self.ram
                    && self.scalars.mbc6.write(mem, addr, value)
                {
                    self.mark_dirty();
                }
            }
            MapperKind::Camera => self.scalars.camera.write_rom(addr, value),
            MapperKind::PocketSonar => self.scalars.sonar.write_rom(addr, value),
            mapper if mapper.is_unlicensed_tier2() => {
                self.scalars
                    .unlicensed
                    .write(&mut self.scalars.mbc5, mapper, addr, value);
            }
            _ => {}
        }
    }

    /// Deliver a live bus access to the Sachen logo sequencer.
    #[inline]
    pub(super) fn observe_bus(&mut self, addr: u16, read: bool) {
        if !self.config.mapper.is_unlicensed_tier2() {
            return;
        }
        self.scalars.unlicensed.observe(addr, read);
    }

    /// Set the recorded accelerometer sample in units of 1/8192 g per axis.
    pub fn set_tilt(&mut self, x: i16, y: i16) {
        if self.config.mapper.eeprom_bytes() != 0 {
            self.scalars.mbc7.tilt = [x, y];
        }
    }

    /// Supply the optical signal from a connected peer. The default is dark.
    pub fn set_ir_input(&mut self, light: bool) {
        if matches!(self.config.mapper, MapperKind::Huc1 | MapperKind::Huc3) {
            self.scalars.huc.ir_in = light;
        }
    }

    /// Current cartridge LED drive, if this mapper has an IR port.
    #[must_use]
    pub const fn ir_output(&self) -> Option<bool> {
        if matches!(self.config.mapper, MapperKind::Huc1 | MapperKind::Huc3) {
            Some(self.scalars.huc.ir_out)
        } else {
            None
        }
    }

    /// Consume the pending `HuC3` piezo tone selection, if any.
    pub fn take_tone(&mut self) -> Option<u8> {
        self.scalars.huc.tone.take()
    }

    fn ram_offset(&self, addr: u16, read: bool) -> Option<usize> {
        let read_only = read
            && ((self.config.mapper == MapperKind::Huc3 && self.scalars.huc.mode == 0)
                || (self.config.mapper == MapperKind::Camera && !self.scalars.camera.regs_mapped));
        if !(0xa000..=0xbfff).contains(&addr) || !(self.ram_enabled() || read_only) {
            return None;
        }
        if self.config.mapper == MapperKind::Mbc6 {
            let bank = self.scalars.mbc6.ram_banks[usize::from(addr >= 0xb000)];
            return Some(usize::from(bank) * 0x1000 + usize::from(addr & 0xfff));
        }
        let bank = self.active_ram_bank()?;
        let raw = (usize::from(bank) << 13) | usize::from(addr & 0x1fff);
        Some(raw & (self.config.ram_bytes - 1))
    }

    fn rtc_register(&self, addr: u16) -> Option<usize> {
        if self.config.mapper.has_mbc3_clock() && (0xa000..=0xbfff).contains(&addr) {
            self.scalars.mbc3.rtc_register()
        } else {
            None
        }
    }

    /// Return the byte driven by the cartridge, if any.
    #[must_use]
    pub fn read_ram_driven(&self, addr: u16) -> Option<u8> {
        if !(0xa000..=0xbfff).contains(&addr) {
            return None;
        }
        match self.config.mapper {
            MapperKind::Huc1 | MapperKind::Huc3 => {
                if let Some(value) = self.scalars.huc.read_port(self.config.mapper) {
                    return Some(value);
                }
            }
            MapperKind::Tama5 => return Some(self.scalars.tama5.read(addr)),
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => return Some(self.scalars.mbc7.read(addr)),
            MapperKind::Camera => {
                if let Some(value) = self.scalars.camera.read_mapped(addr) {
                    return Some(value);
                }
            }
            MapperKind::PocketSonar => return Some(self.scalars.sonar.peek_sample()),
            _ => {}
        }
        if let Some(register) = self.rtc_register(addr) {
            return Some(self.scalars.rtc.latched[register]);
        }
        let byte = self.ram.as_ref()?.get(self.ram_offset(addr, true)?)?;
        Some(if self.config.mapper == MapperKind::Mbc2 {
            0xf0 | (byte & 0x0f)
        } else {
            byte
        })
    }

    /// Perform a live bus read from `$A000–$BFFF`, advancing read-paced cartridge
    /// devices such as Pocket Sonar while returning `None` when undriven.
    pub fn read_ram_bus_driven(&mut self, addr: u16) -> Option<u8> {
        if self.config.mapper == MapperKind::PocketSonar && (0xa000..=0xbfff).contains(&addr) {
            return Some(self.scalars.sonar.read_sample());
        }
        self.read_ram_driven(addr)
    }

    /// Perform a live bus read from `$A000–$BFFF`, returning `open_bus` when undriven.
    pub fn read_ram_bus(&mut self, addr: u16, open_bus: u8) -> u8 {
        self.read_ram_bus_driven(addr).unwrap_or(open_bus)
    }

    #[must_use]
    pub fn read_ram(&self, addr: u16, open_bus: u8) -> u8 {
        self.read_ram_driven(addr).unwrap_or(open_bus)
    }

    pub fn write_ram(&mut self, addr: u16, value: u8) {
        if !(0xa000..=0xbfff).contains(&addr) {
            return;
        }
        let write = match self.config.mapper {
            MapperKind::Huc1 | MapperKind::Huc3 if !self.ram_enabled() => {
                Some(self.scalars.huc.write_port(value))
            }
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => {
                let changed = self
                    .ram
                    .as_mut()
                    .is_some_and(|ram| self.scalars.mbc7.write(ram, addr, value));
                Some(if changed {
                    ClockWrite::Data
                } else {
                    ClockWrite::Nothing
                })
            }
            MapperKind::Tama5 => {
                let ram = self.ram.as_mut();
                Some(ram.map_or(ClockWrite::Nothing, |ram| {
                    self.scalars.tama5.write(ram, addr, value)
                }))
            }
            MapperKind::Camera => {
                if self.scalars.camera.regs_mapped {
                    if let Some(ram) = &mut self.ram {
                        self.scalars
                            .camera
                            .write_reg(ram, self.config.ram_bytes, addr, value);
                    }
                    return;
                }
                if self.scalars.camera.capturing() {
                    return;
                }
                None
            }
            MapperKind::PocketSonar => return,
            _ => None,
        };
        if let Some(write) = write {
            self.wrote(write);
            return;
        }
        if let Some(register) = self.rtc_register(addr) {
            let write = self.scalars.rtc.write(register, value);
            self.wrote(write);
            return;
        }
        let Some(offset) = self.ram_offset(addr, false) else {
            return;
        };
        let value = if self.config.mapper == MapperKind::Mbc2 {
            value & 0x0f
        } else {
            value
        };
        if let Some(ram) = &mut self.ram
            && ram.get(offset) != Some(value)
            && ram.set(offset, value)
            && self.config.battery
        {
            self.mark_dirty();
        }
    }

    #[inline]
    pub(super) fn tick_rumble(&mut self, elapsed: u64) {
        if has_rumble(self.config.mapper) {
            self.scalars.mbc5.tick(elapsed);
        }
    }

    pub(super) fn finish_rumble_field(&mut self) {
        if has_rumble(self.config.mapper) {
            self.scalars.mbc5.finish_field();
        }
    }

    /// Retained motor duty level for the last completed logical field.
    #[must_use]
    pub fn rumble_field_level(&self, port: u32) -> Option<Level> {
        has_rumble(self.config.mapper).then(|| self.scalars.mbc5.field_level(port))
    }

    /// Current retained motor level for the outward effect sink.
    #[must_use]
    pub fn rumble_level(&self, port: u32) -> Option<Level> {
        has_rumble(self.config.mapper).then(|| self.scalars.mbc5.level(port))
    }
}

fn resolve_rom(rom: &[u8], options: Options<'_>) -> Result<resolver::Resolution, CartError> {
    let resolution = resolver::resolve(Image::Full(rom), options).map_err(|error| match error {
        ResolveError::Empty | ResolveError::TruncatedHeader => CartError::TooSmall(rom.len()),
        ResolveError::UnsupportedMapper(mapper) => CartError::UnsupportedMapper(mapper),
        ResolveError::InvalidRamSizeCode(code) => CartError::InvalidRamSizeCode(code),
        error => CartError::Resolution(error),
    })?;
    resolution
        .profile
        .require_supported()
        .map_err(CartError::UnsupportedMapper)?;
    Ok(resolution)
}

impl CartInspect for GbCart {
    fn active_rom_banks(&self) -> [u16; 2] {
        [self.rom_bank(false), self.rom_bank(true)]
    }

    fn active_ram_bank(&self) -> Option<u8> {
        let bank = self.selected_ram_bank()?;
        if self.config.mapper == MapperKind::Mbc6 {
            return Some(bank);
        }
        Some(bank & ((self.config.ram_bytes / 0x2000).max(1) - 1).to_le_bytes()[0])
    }

    fn ram_enabled(&self) -> bool {
        match self.config.mapper {
            MapperKind::RomRam => true,
            MapperKind::Mbc1 | MapperKind::Mbc1m => self.scalars.mbc1.ram_enable,
            MapperKind::Mbc2 => self.scalars.mbc2.ram_enable,
            MapperKind::Mbc3 | MapperKind::Mbc3Rtc | MapperKind::Mbc30 | MapperKind::Mbc30Rtc => {
                self.scalars.mbc3.ram_enable
            }
            MapperKind::Huc1 => self.scalars.huc.mode == 0,
            MapperKind::Huc3 => self.scalars.huc.mode == 0xa,
            MapperKind::Mmm01 => self.scalars.mmm01.ram_enabled(),
            MapperKind::Mbc6 => self.scalars.mbc6.ram_enabled,
            MapperKind::Mbc7 | MapperKind::Mbc7Wide => self.scalars.mbc7.enabled(),
            MapperKind::Camera => {
                self.scalars.camera.ram_write_enable && !self.scalars.camera.regs_mapped
            }
            MapperKind::SachenMmc2 => self.config.ram_bytes != 0,
            mapper if uses_mbc5_registers(mapper) => self.scalars.mbc5.ram_enable,
            _ => false,
        }
    }

    fn rtc_snapshot(&self) -> Option<RtcSnapshot> {
        self.config
            .mapper
            .has_mbc3_clock()
            .then_some(self.scalars.rtc)
    }

    fn cartridge_features(&self) -> CartFeatures {
        let eeprom_bytes = self.config.mapper.eeprom_bytes();
        CartFeatures {
            battery: self.config.battery,
            sram_bytes: self.config.ram_bytes - eeprom_bytes,
            rtc: self.config.mapper.has_rtc_clock(),
            rumble: has_rumble(self.config.mapper),
            eeprom_bytes,
            tilt: eeprom_bytes != 0,
            camera: self.config.mapper == MapperKind::Camera,
            flash_bytes: if self.config.mapper == MapperKind::Mbc6 {
                resolver::MBC6_FLASH_BYTES
            } else {
                0
            },
            infrared: matches!(self.config.mapper, MapperKind::Huc1 | MapperKind::Huc3),
            speaker: self.config.mapper == MapperKind::Huc3,
            sonar: self.config.mapper == MapperKind::PocketSonar,
        }
    }

    fn rtc_inspect(&self) -> Option<CartRtcInspect> {
        if self.config.mapper.has_mbc3_clock() {
            return Some(CartRtcInspect::Mbc3(self.scalars.rtc));
        }
        match self.config.mapper {
            MapperKind::Huc3 => {
                let mcu = &self.scalars.huc.mcu;
                let nib3 = |base: usize| {
                    u16::from(mcu[base] & 0x0f)
                        | (u16::from(mcu[base + 1] & 0x0f) << 4)
                        | (u16::from(mcu[base + 2] & 0x0f) << 8)
                };
                let nib4 = |base: usize| nib3(base) | (u16::from(mcu[base + 3] & 0x0f) << 12);
                Some(CartRtcInspect::Huc3 {
                    live_minutes: nib3(0x10),
                    live_days: nib4(0x13),
                    latched_minutes: nib3(0x00),
                    latched_days: nib4(0x03),
                    mode: self.scalars.huc.mode,
                })
            }
            MapperKind::Tama5 => {
                let p = &self.scalars.tama5.clock.pages;
                let bcd = |idx: usize| p[idx].saturating_add(p[idx + 1].saturating_mul(10));
                let hour_24 = (p[0x1a] & 1) != 0;
                let hour = if hour_24 {
                    bcd(4).min(23)
                } else {
                    (p[4].saturating_add((p[5] & 1).saturating_mul(10)) % 12)
                        .saturating_add((p[5] >> 1).saturating_mul(12))
                };
                Some(CartRtcInspect::Tama5 {
                    second: bcd(0),
                    minute: bcd(2),
                    hour,
                    day: bcd(7),
                    month: bcd(9),
                    year: bcd(11),
                    weekday: p[6],
                    timer_enabled: (p[13] & 8) != 0,
                    hour_24,
                })
            }
            _ => None,
        }
    }

    fn eeprom_inspect(&self) -> Option<CartEepromInspect> {
        let capacity_bytes = self.config.mapper.eeprom_bytes();
        if capacity_bytes == 0 {
            return None;
        }
        let enabled = self.scalars.mbc7.enabled();
        Some(CartEepromInspect {
            capacity_bytes,
            enabled,
            pins_raw: enabled.then(|| self.scalars.mbc7.read(0xa080)),
        })
    }

    fn sensor_inspect(&self) -> Option<CartSensorInspect> {
        if self.config.mapper.eeprom_bytes() != 0 {
            let mbc7 = &self.scalars.mbc7;
            let enabled = mbc7.enabled();
            let latched_x =
                enabled.then(|| u16::from_le_bytes([mbc7.read(0xa020), mbc7.read(0xa030)]));
            let latched_y =
                enabled.then(|| u16::from_le_bytes([mbc7.read(0xa040), mbc7.read(0xa050)]));
            return Some(CartSensorInspect::Accelerometer {
                tilt_x: mbc7.tilt[0],
                tilt_y: mbc7.tilt[1],
                latched_x,
                latched_y,
            });
        }
        match self.config.mapper {
            MapperKind::Camera => {
                let cam = &self.scalars.camera;
                Some(CartSensorInspect::Camera {
                    regs_mapped: cam.regs_mapped,
                    capturing: cam.capturing(),
                    capture_m_cycles: cam.capture_m_cycles(),
                    has_host_frame: cam.has_host_frame,
                    capture_reg: cam.cam_reg(0).unwrap_or(0),
                    gain_edge: cam.cam_reg(1).unwrap_or(0),
                    exposure: u16::from_be_bytes([
                        cam.cam_reg(2).unwrap_or(0),
                        cam.cam_reg(3).unwrap_or(0),
                    ]),
                    edge_inv: cam.cam_reg(4).unwrap_or(0),
                    zero_cal: cam.cam_reg(5).unwrap_or(0),
                })
            }
            MapperKind::Huc1 | MapperKind::Huc3 => Some(CartSensorInspect::Infrared {
                mode: self.scalars.huc.mode,
                ir_out: self.scalars.huc.ir_out,
                ir_in: self.scalars.huc.ir_in,
                speaker_capable: self.config.mapper == MapperKind::Huc3,
            }),
            _ => None,
        }
    }

    fn mbc6_split_banks(&self) -> Option<([u8; 2], [u8; 2], bool)> {
        (self.config.mapper == MapperKind::Mbc6).then_some((
            self.scalars.mbc6.rom_banks,
            self.scalars.mbc6.ram_banks,
            self.scalars.mbc6.protected,
        ))
    }

    fn rumble_active(&self) -> Option<bool> {
        has_rumble(self.config.mapper).then(|| {
            matches!(
                self.rumble_level(0),
                Some(Level::Rumble { strength, .. }) if strength != 0
            )
        })
    }

    fn sonar_inspect(&self) -> Option<CartSonarInspect> {
        (self.config.mapper == MapperKind::PocketSonar).then_some(CartSonarInspect {
            rom_bank: self.scalars.sonar.rom_bank,
            sonar_mode: self.scalars.sonar.sonar_mode,
            ping_high: self.scalars.sonar.ping_high,
            sample_latch: self.scalars.sonar.sample_latch,
            current_len: self.scalars.sonar.current_len,
            active_len: self.scalars.sonar.active_len,
            active_cursor: self.scalars.sonar.active_cursor,
            pending_events: self.scalars.sonar.event_len,
        })
    }
}

impl Stateful for GbCart {
    type Scalars = GbCartScalars;
    type Config = GbCartConfig;
    const CHUNK: [u8; 4] = *b"GBCT";
    const VERSION: u16 = 2;

    fn config(&self) -> &GbCartConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut GbCartScalars) {
        *out = self.scalars;
    }

    fn load_scalars(&mut self, src: &GbCartScalars) {
        self.scalars = *src;
        self.invalidate_writer();
    }

    fn validate(s: &GbCartScalars, config: &GbCartConfig) -> Result<(), StateError> {
        if s.valid(config.mapper) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(ram) = &self.ram {
            f(ram);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(ram) = &mut self.ram {
            f(ram);
        }
    }
}
