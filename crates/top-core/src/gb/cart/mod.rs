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
//! A Game Boy cartridge is a pluggable daughterboard wired to the SoC's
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
//! - Cartridge outputs (MBC5 rumble motor duty, HuC1/HuC3 IR LED, HuC3 tone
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
//!   `MAC-GBD` + `M64282FP`), [`huc`] (HuC1 + HuC3), [`tama5`] (Bandai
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
//!      Resolver policy for every contradiction is specified in `top_cart::gb`.
//!
//! 2. **Mapperless boards (`$00`, `$08`, `$09`).**
//!    - **`$00` (ROM ONLY): Supported (Tier 1).** Maps up to 32 KiB linearly at
//!      `$0000–$7FFF`. All writes to `$0000–$7FFF` and `$A000–$BFFF` are
//!      ignored; reads from `$A000–$BFFF` return undriven open bus (consensus
//!      \[1]\[2]\[3]\[4]\[5]\[6]). If an image is shorter than 32 KiB, bytes
//!      beyond the image read `$FF` (SameBoy pads ROM buffers with `$FF` to a
//!      minimum of 32 KiB \[1] `Core/gb.c:302-329`).
//!    - **`$08` (ROM+RAM) and `$09` (ROM+RAM+BATTERY): Explicitly supported
//!      (Tier 1, linear unbanked RAM) with caveats.** No licensed Nintendo
//!      cartridge ever shipped with `$08` or `$09` \[2]. Reference emulators
//!      disagree sharply: SameBoy (`Core/mbc.c:17-18`, `Core/memory.c:411-415`)
//!      and mGBA (`src/gb/mbc.c:309-313`) allocate RAM but never enable
//!      `ram_enable`, making `$A000–$BFFF` unreachable; Gambatte
//!      (`cartridge.cpp:912-913`) misroutes `$08`/`$09` to MBC2; ares
//!      (`board/linear.cpp:22-37`) and Pan Docs (`nombc.md:5-8`) model a
//!      discrete address decoder exposing always-enabled linear RAM at
//!      `$A000–$BFFF` with no enable gate. TopEmu adopts the discrete-decoder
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
//!      registers (`mbc7`); HuC3 drives `$01` on status/unsupported mode reads
//!      in SameBoy (`huc`); MBC2 drives only `D3..D0`, leaving `D7..D4`
//!      undriven (contract: OR with `$F0`, see `mbc2` and U-2052).
//!    - **Disabled-RAM writes:** Silently ignored across all mappers; never
//!      set `battery_dirty`.
//!    - **Divergence:** mGBA uses a PC-delta heuristic (`cartBusDecay`);
//!      Gambatte and ares return constant `$FF` (ares returns `$01` for
//!      disabled HuC3). Exact decay curves vary by board and console revision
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
//!      file is loaded and is preserved across soft/quick resets (SameBoy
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
//! 6. **Cross-emulator divergence summary (SameBoy contract vs peers).**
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
//!    supersede a known simplification or gap in SameBoy; each override is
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
//! - `U-2059` — HuC1 ROM bank 0 behavior, RAM bank bit width and IR receiver timing.
//! - `U-2060` — HuC3 undumped 4-bit MCU protocol (command `$2`, busy latency, tone frequencies).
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
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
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

pub mod camera;
pub mod huc;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;
pub mod mbc5;
pub mod mbc6;
pub mod mbc7;
pub mod mmm01;
pub mod tama5;
pub mod unlicensed;

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};

/// Cartridge mapper family seam.
///
/// CORE1 (`#782`) implements starter ROM-only (`$00`), ROM+RAM (`$08`/`$09`),
/// MBC1 (`$01–$03`) and MBC1M. `#790` CART1 appends the remaining tier-1 and
/// tier-2 variants here without altering `board.rs`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbMapperKind {
    /// `$00`: unbanked 32 KiB ROM, no external RAM.
    RomOnly = 0,
    /// `$08`/`$09`: unbanked 32 KiB ROM with always-enabled linear SRAM.
    RomRam = 1,
    /// `$01`/`$02`/`$03`: standard MBC1.
    Mbc1 = 2,
    /// `$01`/`$02`/`$03`: MBC1M multicart wiring (`BANK1` bit 4 disconnected).
    Mbc1m = 3,
}

/// Cartridge image or header validation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartError {
    /// Image is shorter than the `$0150`-byte Game Boy header.
    TooSmall(usize),
    /// Recognized or unknown `$0147` code not implemented in this cut.
    UnsupportedMapper(u8),
    /// Unrecognized `$0149` RAM size code.
    InvalidRamSizeCode(u8),
    /// Supplied durable RAM buffer does not match the resolved geometry.
    SaveLengthMismatch { expected: usize, found: usize },
}

/// Immutable resolved cartridge geometry bound into machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbCartConfig {
    pub mapper: GbMapperKind,
    /// Power-of-two number of 16 KiB ROM banks addressable on the board (`>= 2`).
    pub rom_banks: u16,
    /// External SRAM size in bytes (`0`, `2048`, `8192`, `32768`, `65536`, `131072`).
    pub ram_bytes: usize,
    /// Whether external SRAM is battery-backed (`MemClass::Durable`).
    pub battery: bool,
    /// Raw cartridge `$0143` CGB capability byte.
    pub cgb_flag: u8,
    /// Raw cartridge `$014D` header checksum byte.
    pub header_checksum: u8,
}

impl GbCartConfig {
    /// Resolve starter mapper geometry from the immutable ROM header bytes.
    ///
    /// # Errors
    /// Rejects images shorter than `$0150`, unimplemented `$0147` mapper codes,
    /// and invalid `$0149` RAM size codes.
    pub fn from_rom(rom: &[u8]) -> Result<Self, CartError> {
        if rom.len() < 0x0150 {
            return Err(CartError::TooSmall(rom.len()));
        }
        let cart_type = rom[0x0147];
        let ram_code = rom[0x0149];
        let declared_ram = match ram_code {
            0x00 => 0,
            0x01 => 2048,
            0x02 => 8192,
            0x03 => 32768,
            0x04 => 131_072,
            0x05 => 65536,
            other => return Err(CartError::InvalidRamSizeCode(other)),
        };

        let is_mbc1m = matches!(cart_type, 0x01..=0x03)
            && rom.len() >= 0x4_4000
            && rom[0x0104..0x0134] == rom[0x4_0104..0x4_0134];

        let (mapper, has_ram, battery) = match cart_type {
            0x00 => (GbMapperKind::RomOnly, false, false),
            0x01 => (
                if is_mbc1m {
                    GbMapperKind::Mbc1m
                } else {
                    GbMapperKind::Mbc1
                },
                declared_ram > 0,
                false,
            ),
            0x02 => (
                if is_mbc1m {
                    GbMapperKind::Mbc1m
                } else {
                    GbMapperKind::Mbc1
                },
                true,
                false,
            ),
            0x03 => (
                if is_mbc1m {
                    GbMapperKind::Mbc1m
                } else {
                    GbMapperKind::Mbc1
                },
                true,
                true,
            ),
            0x08 => (GbMapperKind::RomRam, true, false),
            0x09 => (GbMapperKind::RomRam, true, true),
            other => return Err(CartError::UnsupportedMapper(other)),
        };

        let ram_bytes = if has_ram { declared_ram } else { 0 };
        let banks_needed = rom.len().div_ceil(0x4000).max(2);
        let rom_banks = u16::try_from(banks_needed.next_power_of_two()).unwrap_or(512);

        Ok(Self {
            mapper,
            rom_banks,
            ram_bytes,
            battery,
            cgb_flag: rom[0x0143],
            header_checksum: rom[0x014d],
        })
    }
}

/// Mutable cartridge mapper state serialized under chunk `GBCT` v1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbCartScalars {
    #[id(1)]
    pub mapper: GbMapperKind,
    #[id(2)]
    pub mbc1: mbc1::Mbc1Regs,
    #[id(3)]
    pub battery_dirty: bool,
}

impl GbCartScalars {
    #[must_use]
    pub const fn cold(mapper: GbMapperKind) -> Self {
        Self {
            mapper,
            mbc1: mbc1::Mbc1Regs::cold(),
            battery_dirty: false,
        }
    }
}

impl Stateful for GbCartScalars {
    type Scalars = GbCartScalars;
    type Config = GbMapperKind;
    const CHUNK: [u8; 4] = *b"GBCT";
    const VERSION: u16 = 1;

    fn config(&self) -> &GbMapperKind {
        &self.mapper
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, expected: &GbMapperKind) -> Result<(), StateError> {
        if s.mapper != *expected || !s.mbc1.valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Mounted Game Boy cartridge instance owned by the board.
pub struct GbCart {
    config: GbCartConfig,
    rom: Box<[u8]>,
    ram: Option<MemBlock>,
    scalars: GbCartScalars,
}

impl GbCart {
    /// Mount a cartridge from immutable ROM bytes and optional durable SRAM bytes.
    ///
    /// Fresh SRAM is filled with `$FF`; supplied durable bytes are copied verbatim
    /// and never overwritten by console resets (quirk 4).
    ///
    /// # Errors
    /// Propagates header validation errors or save-length mismatches.
    pub fn new(rom: Box<[u8]>, save_ram: Option<&[u8]>, ram_id: MemId) -> Result<Self, CartError> {
        let config = GbCartConfig::from_rom(&rom)?;
        Self::with_config(config, rom, save_ram, ram_id)
    }

    /// Mount a cartridge with an explicitly resolved [`GbCartConfig`].
    ///
    /// # Errors
    /// Rejects a mismatched durable save length.
    pub fn with_config(
        config: GbCartConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        ram_id: MemId,
    ) -> Result<Self, CartError> {
        let ram = if config.ram_bytes > 0 {
            let class = if config.battery {
                MemClass::Durable
            } else {
                MemClass::Volatile
            };
            let mut block = MemBlock::new(ram_id, class, config.ram_bytes);
            let filled = block.fill(0, config.ram_bytes, 0xff);
            debug_assert!(filled, "cartridge RAM fill in bounds");
            if let Some(bytes) = save_ram {
                if bytes.len() != config.ram_bytes {
                    return Err(CartError::SaveLengthMismatch {
                        expected: config.ram_bytes,
                        found: bytes.len(),
                    });
                }
                let copied = block.write(0, bytes);
                debug_assert!(copied, "validated save RAM length");
            }
            Some(block)
        } else {
            if let Some(bytes) = save_ram {
                if !bytes.is_empty() {
                    return Err(CartError::SaveLengthMismatch {
                        expected: 0,
                        found: bytes.len(),
                    });
                }
            }
            None
        };

        Ok(Self {
            scalars: GbCartScalars::cold(config.mapper),
            config,
            rom,
            ram,
        })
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

    pub const fn restore(&mut self, src: &GbCartScalars) {
        self.scalars = *src;
    }

    /// Reset mapper registers and non-battery volatile RAM, preserving battery-backed SRAM.
    pub fn reset(&mut self) {
        let dirty = self.scalars.battery_dirty;
        self.scalars = GbCartScalars::cold(self.config.mapper);
        if self.config.battery {
            self.scalars.battery_dirty = dirty;
        } else if let Some(ram) = &mut self.ram {
            let len = ram.len();
            let filled = ram.fill(0, len, 0xff);
            debug_assert!(filled, "volatile cart RAM reset in bounds");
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
        self.ram.as_ref().map_or(&[], MemBlock::bytes)
    }

    #[must_use]
    pub const fn battery_dirty(&self) -> bool {
        self.scalars.battery_dirty
    }

    pub const fn confirm_battery(&mut self) {
        self.scalars.battery_dirty = false;
    }

    /// Side-effect-free raw ROM read at a physical offset (`$FF` past EOF).
    #[must_use]
    pub fn peek_rom_raw(&self, offset: usize) -> u8 {
        self.rom.get(offset).copied().unwrap_or(0xff)
    }

    /// Read from `$0000–$7FFF` through the active mapper's ROM bank windows.
    #[must_use]
    pub fn read_rom(&self, addr: u16) -> u8 {
        let bank = match self.config.mapper {
            GbMapperKind::RomOnly | GbMapperKind::RomRam => u16::from(addr >= 0x4000),
            GbMapperKind::Mbc1 => {
                if addr < 0x4000 {
                    self.scalars.mbc1.rom0_bank(false, self.config.rom_banks)
                } else {
                    self.scalars.mbc1.rom1_bank(false, self.config.rom_banks)
                }
            }
            GbMapperKind::Mbc1m => {
                if addr < 0x4000 {
                    self.scalars.mbc1.rom0_bank(true, self.config.rom_banks)
                } else {
                    self.scalars.mbc1.rom1_bank(true, self.config.rom_banks)
                }
            }
        };
        let offset = (usize::from(bank) << 14) | usize::from(addr & 0x3fff);
        self.peek_rom_raw(offset)
    }

    /// Write to `$0000–$7FFF` (MBC control registers).
    pub const fn write_rom(&mut self, addr: u16, value: u8) {
        match self.config.mapper {
            GbMapperKind::RomOnly | GbMapperKind::RomRam => {}
            GbMapperKind::Mbc1 | GbMapperKind::Mbc1m => {
                self.scalars.mbc1.write_reg(addr, value);
            }
        }
    }

    fn ram_offset(&self, addr: u16) -> Option<usize> {
        let ram = self.ram.as_ref()?;
        let len = ram.len();
        if len == 0 {
            return None;
        }
        let enabled = match self.config.mapper {
            GbMapperKind::RomOnly => false,
            GbMapperKind::RomRam => true,
            GbMapperKind::Mbc1 | GbMapperKind::Mbc1m => self.scalars.mbc1.ram_enable,
        };
        if !enabled {
            return None;
        }
        let ram_banks = u16::try_from((len / 0x2000).max(1)).unwrap_or(1);
        let bank = match self.config.mapper {
            GbMapperKind::RomOnly | GbMapperKind::RomRam => 0,
            GbMapperKind::Mbc1 => self.scalars.mbc1.ram_bank(false, ram_banks),
            GbMapperKind::Mbc1m => self.scalars.mbc1.ram_bank(true, ram_banks),
        };
        let raw = (usize::from(bank) << 13) | usize::from(addr & 0x1fff);
        Some(raw & (len - 1))
    }

    /// Read from `$A000–$BFFF`. Returns `open_bus` when SRAM is disabled or absent.
    #[must_use]
    pub fn read_ram(&self, addr: u16, open_bus: u8) -> u8 {
        let Some(offset) = self.ram_offset(addr) else {
            return open_bus;
        };
        self.ram
            .as_ref()
            .and_then(|ram| ram.get(offset))
            .unwrap_or(open_bus)
    }

    /// Write to `$A000–$BFFF`. Silently ignored when SRAM is disabled or absent.
    pub fn write_ram(&mut self, addr: u16, value: u8) {
        let Some(offset) = self.ram_offset(addr) else {
            return;
        };
        if let Some(ram) = &mut self.ram {
            let written = ram.set(offset, value);
            debug_assert!(written, "masked cart RAM offset in bounds");
            if self.config.battery {
                self.scalars.battery_dirty = true;
            }
        }
    }

    /// Seam for `#790` / Tier 2: deliver cartridge `PHI` M-cycles (suspended in HALT/STOP).
    pub const fn clock_phi(&mut self, _m_cycles: u32) {}

    /// Seam for `#790` / Tier 2: advance fitted 32.768 kHz RTC crystals in `DomainId::Gb` ticks.
    pub const fn tick_rtc(&mut self, _gb_ticks: u64) {}
}
