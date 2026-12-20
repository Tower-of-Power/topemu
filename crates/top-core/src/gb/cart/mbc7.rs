// SPDX-License-Identifier: MPL-2.0
//! MBC7 — Nintendo memory bank controller with ADXL202E 2-axis accelerometer and 93LC56/93LC66 Microwire EEPROM.
//!
//! # Used in
//!
//! Game Boy Color tilt-sensing cartridges (cartridge type `$22`, `$0149 = $00`):
//! - *Kirby Tilt 'n' Tumble* (USA) / *Korokoro Kirby* (Japan) — PCB `DMG-A40-01`
//!   with 1 MiB ROM, Analog Devices `ADXL202E`, and 256-byte (`93LC56`, 128 × 16-bit)
//!   EEPROM \[1]\[2]\[4]\[5].
//! - *Command Master* (Japan) — PCB `DMG-A47-01` with 2 MiB ROM, `ADXL202E`,
//!   and 512-byte (`93LC66`, 256 × 16-bit) EEPROM \[4]\[5].
//!
//! Despite header `$22` historically naming "RUMBLE", no licensed MBC7 board
//! includes a rumble motor \[2]\[5].
//!
//! # Overview
//!
//! MBC7 exposes standard 16 KiB ROM banking at `$4000–$7FFF` (up to 128 banks /
//! 2 MiB) and replaces directly mapped external SRAM at `$A000–$AFFF` with a
//! dual-gated register block controlling an `ADXL202E` 2-axis accelerometer
//! and a bit-banged 4-wire Microwire serial EEPROM (`93LC56` or `93LC66` wired
//! in 16-bit `ORG=1` mode) \[1]\[2]\[3]\[4].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name        Bits  Reset  Function
//! $0000-$1FFF   W    RAM_EN1     7..0  $00    Primary gate: $0A enables, any other value disables
//! $2000-$3FFF   W    ROMB        7..0  $01    ROM bank for $4000-$7FFF (see note 1)
//! $4000-$5FFF   W    RAM_EN2     7..0  $00    Secondary gate: $40 enables, any other value disables
//! $6000-$7FFF   W    -           -     -      Ignored
//! $A000-$AFFF   R/W  REGS        -     -      Decoded by addr[7:4] (bits 11..8 and 3..0 ignored); gated by EN1 & EN2
//! $B000-$BFFF   R/W  Unused      -     -      Reads return $FF; writes ignored
//! ```
//!
//! ## Register block (`$A000–$AFFF`, selected by `(addr >> 4) & $0F`)
//!
//! ```text
//! Nibble  Dir  Name        Reset   Function
//! $0      W    ACCEL_CLR   -       Write $55 to erase/arm latch (resets X/Y latch to $8000)
//! $1      W    ACCEL_LAT   -       Write $AA while armed to sample & latch X/Y accelerometer values
//! $2      R    ACCEL_XL    $00     Latched X low byte  (initial $8000; center $81D0; lower=right, higher=left)
//! $3      R    ACCEL_XH    $80     Latched X high byte
//! $4      R    ACCEL_YL    $00     Latched Y low byte  (initial $8000; center $81D0; lower=bottom, higher=top)
//! $5      R    ACCEL_YH    $80     Latched Y high byte
//! $6      R    ACCEL_Z?    $00     Always reads $00
//! $7      R    UNUSED      $FF     Always reads $FF
//! $8      R/W  EEPROM      $01     Bit 7=CS (R/W), Bit 6=CLK (R/W), Bit 1=DI (R/W), Bit 0=DO (R only)
//! $9-$F   R    UNUSED      $FF     Always reads $FF; writes ignored
//! ```
//!
//! ## 93LC56 / 93LC66 Microwire command table (16-bit `ORG=1` mode)
//!
//! Commands are shifted MSB-first into `DI` on rising edges of `CLK` while
//! `CS == 1`, preceded by a start bit `1` (10 command+address bits after start
//! bit on 93LC56/93LC66: 2-bit opcode + 8-bit address/sub-opcode; on 93LC56
//! `A7` is don't-care, on 93LC66 `A7..A0` addresses all 256 words) \[1]\[2]\[4]:
//!
//! ```text
//! Start + 10-bit frame   Mnemonic  Action
//! 1  10  A7 A6..A0       READ      Shift out 16-bit word at A[7:0] (A[6:0] on 93LC56) MSB-first on DO
//! 1  00  11 xxxxxx       EWEN      Enable erase/write operations (disabled at power-on)
//! 1  00  00 xxxxxx       EWDS      Disable erase/write operations
//! 1  01  A7 A6..A0       WRITE     Shift in 16 data bits MSB-first; write word if EWEN active
//! 1  11  A7 A6..A0       ERASE     Fill word at address with $FFFF if EWEN active
//! 1  00  10 xxxxxx       ERAL      Fill entire EEPROM with $FFFF if EWEN active
//! 1  00  01 xxxxxx       WRAL      Shift in 16 data bits MSB-first; fill entire EEPROM if EWEN active
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Dual RAM gate and ROM banking.**
//!    Both `RAM_EN1` (`$0000–$1FFF == $0A`) and `RAM_EN2` (`$4000–$5FFF == $40`)
//!    must be active to read or write `$A000–$AFFF`; otherwise reads return
//!    `$FF` and writes are ignored (consensus \[1]\[2]\[3]\[4]).
//!    - *Divergence (gates):* SameBoy (`Core/memory.c:882-887`) and mGBA
//!      (`mbc/mbc.c:340-366`) check full byte `value == $0A` for `RAM_EN1`;
//!      ares checks `(value & $0F) == $0A` and clears `RAM_EN2` whenever
//!      `RAM_EN1` is cleared \[4]. TopEmu follows SameBoy (`value == $0A` and
//!      independent `EN1`/`EN2` flags).
//!    - *Divergence (ROM bank 0):* SameBoy (`Core/mbc.c:102-104`) and mGBA
//!      (`mbc/mbc.c:352`) allow bank `0` directly (`0 -> 0`), whereas ares
//!      (`board/mbc7.cpp:62`) translates `0 -> 1`; Pan Docs notes bank `0`
//!      needs hardware confirmation (U-2057). TopEmu follows SameBoy (`0 -> 0`).
//!
//! 2. **Accelerometer latch protocol and host tilt input contract.**
//!    - Writing `$55` to `$Ax0x` arms the latch (`latch_ready = true`) and
//!      resets `x_latch` and `y_latch` to `$8000` (SameBoy `Core/memory.c:1129-1135`,
//!      Pan Docs `MBC7.md:32-37`). Writing `$AA` to `$Ax1x` while armed latches
//!      the current X/Y acceleration and disarms the latch (`latch_ready = false`);
//!      subsequent `$AA` writes without an intervening `$55` leave the latched
//!      values unchanged (consensus \[1]\[2]\[3]).
//!      *Divergence:* ares resets X/Y to `$81D0` on `$55` instead of `$8000`
//!      \[4]; SameBoy (`Core/memory.c:1138`) checks `value == $AA` without
//!      gating on `latch_ready` (still setting `latch_ready = false`). TopEmu
//!      enforces the hardware armed-only `$55 -> $AA` sequence with `$8000`
//!      reset.
//!    - **Host tilt input contract (deterministic):** The host session supplies
//!      signed normalized acceleration `(tilt_x, tilt_y)` in units of standard
//!      gravity (`g`, deterministic fixed-point or bounded `f32` clamped to
//!      `[-4.0, +4.0]`):
//!      - `tilt_x = 0.0, tilt_y = 0.0` (flat) latches `$81D0` on both axes.
//!      - `+1.0 g` shifts the reading by `+$70` (`112` counts):
//!        `latch = clamp(0x81D0 + round(0x70 * tilt), 0x0000, 0xFFFF)`
//!        (SameBoy `Core/memory.c:1140-1141`, Pan Docs `MBC7.md:27-30,47-53`).
//!      - Sign convention: lower X = tilt right, higher X = tilt left (`+tilt_x`
//!        = left); lower Y = tilt bottom/down, higher Y = tilt top/up (`+tilt_y`
//!        = up) \[2].
//!    - **1.2 ms `PHI` sampling constraint:** Real ADXL202E hardware relies on
//!      the cartridge `PHI` clock for ~1.2 ms after latching; entering `HALT`
//!      too soon stops `PHI` and injects noise \[2]. Core emulation latches
//!      cleanly on `$AA` and tracks physical `PHI`-stop noise in U-2057.
//!
//! 3. **93LC56 / 93LC66 Microwire EEPROM protocol.**
//!    - Writing `$Ax8x` updates `CS` (bit 7), `CLK` (bit 6), and `DI` (bit 1);
//!      bit 0 (`DO`) is read-only. Lowering `CS` (`1 -> 0`) resets the command
//!      shift register to idle; rising `CLK` (`0 -> 1`) while `CS == 1` shifts
//!      one bit in on `DI` and advances `DO` \[1]\[2]\[3]\[4].
//!    - After a valid `WRITE`, `ERASE`, `ERAL` or `WRAL` (only when `EWEN` is
//!      active), `DO` reports busy (`0`) for a settling period before returning
//!      RDY (`1`) on subsequent clocks/polls (SameBoy `Core/memory.c:1187-1231`
//!      uses shift-out `0` bits in `read_bits` to model settling; ares clocks
//!      `M93LCx6` at ~1 kHz) \[1]\[4].
//!    - **Capacity selection:** `93LC56` (256 bytes, 7-bit word address
//!      `cmd & $7F`, *Kirby Tilt 'n' Tumble* / *Korokoro Kirby*) vs `93LC66`
//!      (512 bytes, 8-bit word address `cmd & $FF`, *Command Master*). The
//!      header does not encode EEPROM capacity; `top_cart::gb` selects `256`
//!      vs `512` bytes from the fact table (or header title fallback `CMASTER`
//!      + `KCEJ`, defaulting to 256 bytes) \[4]\[5].
//!    - *Note on SameBoy `WRAL` bugs:* SameBoy (`Core/memory.c:1221,1228`)
//!      loops `0..0x7F` (missing word 127) and clears `eeprom_command` before
//!      testing `eeprom_command & 0x100` for settling time \[1]. TopEmu fills
//!      all `word_count` words (`128` or `256`) on `WRAL` and `ERAL`.
//!    - *Divergence (`$Ax8x` unused bits 5..2):* SameBoy (`Core/memory.c:366-367`)
//!      reads bits `5..2` as `0`; ares (`board/mbc7.cpp:150-153`) reads them
//!      as `1`; mGBA echoes written bits. TopEmu follows SameBoy (`0`) and
//!      tracks hardware verification in U-2057.
//!
//! 4. **EEPROM durability and `.sav` byte order.**
//!    EEPROM contents are durable (non-volatile, initialized to `$FF` when
//!    blank; `EWEN` write-enable latch is volatile and resets to disabled on
//!    power-on). **Endianness divergence:** SameBoy stores 16-bit EEPROM words
//!    little-endian (`LE16`, `Core/memory.c:1166,1214`), whereas mGBA stores
//!    them big-endian (`BE16`, `mbc/mbc.c:526-527,540-541`). See `top_cart::gb`
//!    for canonical storage and `.sav` import/export byte-order handling
//!    (U-2057).
//!
//! # Known unknowns
//!
//! - `U-2057` — MBC7 ROM bank 0 mapping, `$Ax8x` unused bits `5..2`, 1.2 ms `PHI`-halt noise, and `.sav` word endianness.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:102-104,193-195,269-274`, `Core/memory.c:356-370,881-887,1124-1237`.
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC7.md:1-145` (citing endrift GBDev thread #448 and Microchip 93LC56 datasheet).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:404-408`, `src/gb/mbc/mbc.c:339-562`.
//! 4. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc7.cpp:1-216`, `mia/medium/game-boy.cpp:283-294`.
//! 5. MAME 0.289 software list (`gbcolor.xml`, CC0-1.0), `commandm`, `kirbytlt`, `korokoro` (`DMG-A40-01` / `DMG-A47-01`).
