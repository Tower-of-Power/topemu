// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom miscellaneous cartridge enhancement chips —
//! S-DD1, SPC7110 + Epson RTC-4513, OBC1, and Sharp S-RTC.
//!
//! # Used in
//!
//! Retail Super Famicom and Super NES cartridges fitted with non-programmable
//! cartridge decompression, sprite-staging, banking, or real-time clock ASICs
//! \[1]\[2]\[3]\[6]\[8]\[10]:
//!
//! - **S-DD1** (100-pin Nintendo data decompression and MMC ASIC with integrated
//!   CIC lockout; pin 82 selects NTSC vs PAL CIC mode) — 2 retail titles:
//!   - *Star Ocean* (JP, 1996, tri-Ace / Enix; `SHVC-LN3B-01`, 6 MiB ROM,
//!     8 KiB battery-backed SRAM).
//!   - *Street Fighter Alpha 2* / *Street Fighter Zero 2* (JP/US/EU, 1996,
//!     Capcom; `SHVC-1N0N-01`, `SHVC-1N0N-10`, `SNSP-1N0N-10`, 4 MiB ROM,
//!     no SRAM).
//! - **SPC7110** (`SPC7110F0A`, 100-pin Seiko Epson data decompression,
//!   direct Data ROM port, hardware ALU, and banking ASIC) — 3 retail titles:
//!   - *Far East of Eden Zero* / *Tengai Makyou Zero* (JP, 1995, Red / Hudson
//!     Soft; `SHVC-LDH3C-01`, 1 MiB Program ROM + 4 MiB Data ROM = 5 MiB,
//!     8 KiB battery-backed SRAM, paired with **Epson RTC-4513**).
//!   - *Momotaro Dentetsu Happy* (JP, 1996, Hudson Soft; `SHVC-BDH3B-01` /
//!     `BDH3D-01` family, 1 MiB Program ROM + 2 MiB Data ROM = 3 MiB,
//!     8 KiB battery-backed SRAM, no RTC).
//!   - *Super Power League 4* (JP, 1996, Hudson Soft; `SHVC-BDH3B-01` /
//!     `BDH3D-01` family, 1 MiB Program ROM + 1 MiB Data ROM = 2 MiB,
//!     8 KiB battery-backed SRAM, no RTC).
//!   - Note: fan-translation 7 MiB images that map a 1 MiB expansion ROM at
//!     `$40–$4F:$0000–$FFFF` (`EXSPC7110-RAM-EPSONRTC`) are outside strict
//!     retail PCB wiring and require an explicit board/manifest profile (D8)
//!     \[1]\[2]\[3]\[10].
//! - **Epson RTC-4513** (serial 4-bit calendar real-time clock with built-in
//!   32.768 kHz quartz crystal) — 1 retail title:
//!   - *Far East of Eden Zero* (`SHVC-LDH3C-01`, attached behind SPC7110 at
//!     `$4840–$4842`).
//! - **OBC1** (80-pin Nintendo object-buffer helper ASIC paired with MAD-1) —
//!   1 retail title:
//!   - *Metal Combat: Falcon's Revenge* (US/EU, 1993, Intelligent Systems /
//!     Nintendo; Super Scope required; `SHVC-2E3M-01`, 2 MiB LoROM, 8 KiB
//!     battery-backed SRAM).
//! - **Sharp S-RTC** (24-pin Sharp calendar real-time clock with nominal
//!   32.768 kHz crystal; U-1578) — 1 retail title:
//!   - *Daikaijuu Monogatari II* (JP, 1996, Birthday / Hudson Soft;
//!     `SHVC-LJ3R-01`, 5 MiB ExHiROM, 8 KiB battery-backed SRAM).
//!
//! None of these five parts contain user-supplied internal firmware ROMs (D6)
//! \[1]\[10].
//!
//! # Overview
//!
//! These five enhancement parts attach directly to the SNES cartridge A-bus
//! without executing an independent general-purpose guest CPU:
//!
//! - **S-DD1** exposes a bankable 4 MiB HiROM-style window (`$C0–$FF`), fixed
//!   LoROM-style lower windows (`$00–$3F/$80–$BF:$8000–$FFFF`) with optional
//!   upper-half mirroring, and transparent DMA decompression driven by a
//!   context-adaptive Golomb-Rice binary decoder. It is paced by console bus
//!   cycles (`consensus` \[2]\[3]\[4]\[5]).
//! - **SPC7110** separates a fixed 1 MiB HiROM Program ROM from up to 4 MiB
//!   (retail; up to 8 MiB addressable) of Data ROM, adding a context-adaptive
//!   binary arithmetic tile decompressor (`$4800–$480C`, `$50`/`$58`), an
//!   auto-stepping Data ROM read port (`$4810–$481A`), a signed/unsigned
//!   hardware multiplier/divider (`$4820–$482F`), and 1 MiB bank registers
//!   (`$4830–$4834`). When paired with **Epson RTC-4513**, ports `$4840–$4842`
//!   bridge to the RTC's 3-wire 4-bit serial register file \[2]\[3]\[4]\[5]\[6].
//! - **OBC1** overlays an 8-byte register window (`$7FF0–$7FF7`) onto the
//!   cartridge's 8 KiB SRAM (`$6000–$7FFF`), translating indexed sprite writes
//!   into two selectable 544-byte (`$220`-byte) OAM staging buffers including
//!   read-modify-write packing of the 2-bit high-OAM attributes. It is purely
//!   bus-paced \[2]\[3]\[4]\[5]\[6].
//! - **Sharp S-RTC** attaches a 4-bit command/data port pair (`$2800–$2801`)
//!   to an ExHiROM board (`SHVC-LJ3R-01`), maintaining a 13-nibble Gregorian
//!   calendar clock advancing at 1 Hz from a nominal 32.768 kHz crystal
//!   \[3]\[4]\[5]\[6]\[7]\[9].
//!
//! **Clocking and determinism.** Inside `top-core`, host wall-clock time,
//! timezone queries, randomness, and thread timing are strictly forbidden
//! (AGENTS.md, epic #651 D3) \[10]. Both **RTC-4513** and **S-RTC** advance
//! strictly from the deterministic core scheduler timeline via exact rational
//! conversion against the S-CPU master clock (`945,000,000 / 44 Hz` NTSC,
//! `21,281,370 Hz` PAL). Offline elapsed time while the cartridge is powered
//! off is computed **once at load** by the host, passed into `top-core` as an
//! explicit unsigned second delta, and recorded in movie/replay headers so
//! replay never consults host clocks (note 21).
//!
//! # Register / port map
//!
//! Unless noted otherwise, chip registers live in banks `$00–$3F` and
//! `$80–$BF`. Unlisted addresses in `$4000–$4FFF` remain owned by the 5A22
//! console I/O space or return CPU open bus.
//!
//! ## S-DD1 memory and register map
//!
//! ```text
//! Window / Address                Dir  Size / Meaning
//! $00-$1F,$80-$9F : $8000-$FFFF   R    Fixed LoROM-style ROM (lower 1 MiB: bank * $8000 + off)
//! $20-$3F         : $8000-$FFFF   R    LoROM-style ROM ($100000-$1FFFFF); mirrors $00-$1F if $4805.7 = 1
//! $A0-$BF         : $8000-$FFFF   R    LoROM-style ROM ($100000-$1FFFFF); mirrors $80-$9F if $4807.7 = 1
//! $00-$3F,$80-$BF : $6000-$7FFF   R/W  8 KiB battery SRAM (SHVC-LN3B-01 only; absent on 1N0N)
//! $70-$73         : $0000-$FFFF   R/W  8 KiB battery SRAM mirror (SHVC-LN3B-01 only)
//! $C0-$CF         : $0000-$FFFF   R    1 MiB HiROM bank selected by $4804[3:0] (DMA-intercepted)
//! $D0-$DF         : $0000-$FFFF   R    1 MiB HiROM bank selected by $4805[3:0] (DMA-intercepted)
//! $E0-$EF         : $0000-$FFFF   R    1 MiB HiROM bank selected by $4806[3:0] (DMA-intercepted)
//! $F0-$FF         : $0000-$FFFF   R    1 MiB HiROM bank selected by $4807[3:0] (DMA-intercepted)
//!
//! Reg    Reset  Dir  Fields
//! $4800  $00    R/W  DMA channel arm mask (bits 7..0 = channels 7..0; persists across transfers)
//! $4801  $00    R/W  DMA active transfer mask (bits 7..0 = channels 7..0; bit clears on completion)
//! $4802  —      —    Unmapped / unknown (Star Ocean writes $00; see note 1, U-3035)
//! $4803  —      —    Unmapped / unknown (Star Ocean writes $00; see note 1, U-3035)
//! $4804  $00    R/W  [3:0] 1 MiB bank for $C0-$CF (bits 7..4: see note 1, U-3035)
//! $4805  $01    R/W  [7] mirror $20-$3F to $00-$1F; [3:0] 1 MiB bank for $D0-$DF
//! $4806  $02    R/W  [3:0] 1 MiB bank for $E0-$EF
//! $4807  $03    R/W  [7] mirror $A0-$BF to $80-$9F; [3:0] 1 MiB bank for $F0-$FF
//! $43x2-$43x4   W*   Snooped 24-bit A-bus DMA source address per channel x = 0..7 (forwarded to 5A22)
//! $43x5-$43x6   W*   Snooped 16-bit DMA transfer length per channel x = 0..7 (0 = 65,536; forwarded)
//! ```
//!
//! ## SPC7110 memory and register map
//!
//! ```text
//! Window / Address                Dir  Meaning
//! $00-$0F,$80-$8F : $8000-$FFFF   R    1 MiB Program ROM upper halves (HiROM stride)
//! $10-$3F,$90-$BF : $8000-$FFFF   R    Upper halves of Data ROM banks ($4831-$4833) or PRG mirror (note 9, U-3038)
//! $00-$3F,$80-$BF : $6000-$7FFF   R/W  8 KiB battery SRAM (gated by $4830.7; note 9, U-3038)
//! $C0-$CF         : $0000-$FFFF   R    1 MiB Program ROM (linear)
//! $D0-$DF         : $0000-$FFFF   R    1 MiB Data ROM bank selected by $4831[2:0] (or upper PROM if $4834.2)
//! $E0-$EF         : $0000-$FFFF   R    1 MiB Data ROM bank selected by $4832[2:0]
//! $F0-$FF         : $0000-$FFFF   R    1 MiB Data ROM bank selected by $4833[2:0]
//! $50             : $0000-$FFFF   R/W  Alias of $4800 (decompressed data port, for linear DMA)
//! $58             : $0000-$FFFF   R/W  Alias of $4808 (unused port; reads $00, writes ignored)
//!
//! Reg     Reset  Dir  Unit / Fields
//! $4800   —      R    DCU: read next decompressed byte, decrement 16-bit counter ($4809-$480A)
//! $4801   $00    R/W  DCU: directory base address bits [7:0] (in Data ROM)
//! $4802   $00    R/W  DCU: directory base address bits [15:8]
//! $4803   $00    R/W  DCU: directory base address bits [23:16] (7-bit in ares/bsnes; 8-bit in Mesen2)
//! $4804   $00    R/W  DCU: directory entry index (0..255); write latches mode and 24-bit source address
//! $4805   $00    R/W  DCU: initial skip/target row offset bits [7:0]
//! $4806   $00    R/W  DCU: initial skip/target row offset bits [15:8]; write triggers decompression start
//! $4807   $00    R/W  DCU: row skip/stride count (used when $480B.0 = 1)
//! $4808   $00    R/W  DCU: unused / unknown (reads $00, writes ignored; U-3039)
//! $4809   $00    R/W  DCU: decompressed length counter bits [7:0] (decremented on $4800/$50 read)
//! $480A   $00    R/W  DCU: decompressed length counter bits [15:8]
//! $480B   $00    R/W  DCU: flags [1:0] (b1 = enable $4805-$4806 initial seek, b0 = enable $4807 stride)
//! $480C   $00    R    DCU: status (b7 = 1 ready / data available, 0 busy/inactive; note 5, U-3037)
//! $4810   $00    R    Data port: return buffered Data ROM byte, then step pointer/offset and refill
//! $4811   $00    R/W  Data port: 24-bit Data ROM base pointer bits [7:0]
//! $4812   $00    R/W  Data port: 24-bit Data ROM base pointer bits [15:8]
//! $4813   $00    R/W  Data port: 24-bit Data ROM base pointer bits [23:16]; write refills $4810 buffer
//! $4814   $00    R/W  Data port: 16-bit adjust/offset bits [7:0]; write triggers base+=offset if $4818[6:5]=01
//! $4815   $00    R/W  Data port: 16-bit adjust/offset bits [15:8]; refills if $4818.1; adds if $4818[6:5]=10
//! $4816   $00    R/W  Data port: 16-bit step/stride bits [7:0]
//! $4817   $00    R/W  Data port: 16-bit step/stride bits [15:8]
//! $4818   $00    R/W  Data port: mode [6:0] (b0 step sel, b1 add offset on read, b2 sign-ext step,
//!                     b3 sign-ext offset, b4 step target 0=base/1=offset, b6..5 auto-add trigger); write refills
//! $481A   —      R    Data port: returns $00; triggers base+=offset and refill if $4818[6:5]=11
//! $4820   $00    R/W  ALU: 32-bit dividend / 16-bit multiplicand bits [7:0]
//! $4821   $00    R/W  ALU: 32-bit dividend / 16-bit multiplicand bits [15:8]
//! $4822   $00    R/W  ALU: 32-bit dividend bits [23:16]
//! $4823   $00    R/W  ALU: 32-bit dividend bits [31:24]
//! $4824   $00    R/W  ALU: 16-bit multiplier bits [7:0]
//! $4825   $00    R/W  ALU: 16-bit multiplier bits [15:8]; write triggers 16x16->32 multiply
//! $4826   $00    R/W  ALU: 16-bit divisor bits [7:0]
//! $4827   $00    R/W  ALU: 16-bit divisor bits [15:8]; write triggers 32/16->32Q+16R divide
//! $4828-$482B $00 R   ALU: 32-bit product or quotient (LE, bytes 0..3)
//! $482C-$482D $00 R   ALU: 16-bit division remainder (LE, bytes 0..1)
//! $482E   $00    R/W  ALU: mode [0] (0 = unsigned, 1 = signed; see note 8, U-3037)
//! $482F   $00    R    ALU: status (b7 = 1 busy / 0 ready; b0 latched on multiply; note 8, U-3037)
//! $4830   $00    R/W  MCU: [7] SRAM enable (1=on, 0=off); [2:0] bank 0 Data ROM select (unused with PROM)
//! $4831   $00    R/W  MCU: [2:0] 1 MiB Data ROM bank for $D0-$DF
//! $4832   $01    R/W  MCU: [2:0] 1 MiB Data ROM bank for $E0-$EF
//! $4833   $02    R/W  MCU: [2:0] 1 MiB Data ROM bank for $F0-$FF
//! $4834   $00    R/W  MCU: [2] 2 MiB PROM mode; [1:0] Data ROM size mask (0=1M, 1=2M, 2=4M, 3=8M)
//! $4840   $00    R/W  RTC-4513 chip enable (only on RTC boards; b0 = CE, 0=deselect, 1=select)
//! $4841   —      R/W  RTC-4513 4-bit serial command / register index / data port [3:0]
//! $4842   —      R    RTC-4513 ready status (b7 = 1 ready, 0 busy; bits 6..0 = 0)
//! ```
//!
//! ## Epson RTC-4513 internal 4-bit register file (accessed via `$4841`)
//!
//! ```text
//! Index  Bit 3   Bit 2   Bit 1   Bit 0   Meaning
//! $0     Sec3    Sec2    Sec1    Sec0    Seconds units (BCD 0..9)
//! $1     LOST    Sec6    Sec5    Sec4    Seconds tens (BCD 0..5); b3 = power-loss / battery flag
//! $2     Min3    Min2    Min1    Min0    Minutes units (BCD 0..9)
//! $3     WRAP    Min6    Min5    Min4    Minutes tens (BCD 0..5); b3 = tick-occurred flag (RO)
//! $4     Hr3     Hr2     Hr1     Hr0     Hours units (BCD 0..9)
//! $5     WRAP    PM/AM   Hr5     Hr4     Hours tens (0..2 in 24h; b0 only in 12h); b2=PM (0 in 24h); b3=WRAP
//! $6     Day3    Day2    Day1    Day0    Day units (BCD 0..9; user RAM when CAL/HW=0)
//! $7     WRAP    RAM     Day5    Day4    Day tens (BCD 0..3); b2=1-bit user RAM; b3=WRAP
//! $8     Mon3    Mon2    Mon1    Mon0    Month units (BCD 0..9; user RAM when CAL/HW=0)
//! $9     WRAP    RAM     RAM     Mon4    Month tens (BCD 0..1); b2..1=2-bit user RAM; b3=WRAP
//! $A     Yr3     Yr2     Yr1     Yr0     Year units (BCD 0..9; user RAM when CAL/HW=0)
//! $B     Yr7     Yr6     Yr5     Yr4     Year tens (BCD 0..9; user RAM when CAL/HW=0)
//! $C     WRAP    Wek2    Wek1    Wek0    Day of week (0..6; user RAM when CAL/HW=0); b3=WRAP
//! $D     30ADJ   IRQ-F   CAL/HW  HOLD    Control D (b3 30s round, b2 IRQ flag RO/ack, b1 calendar en, b0 hold)
//! $E     RATE1   RATE0   DUTY    MASK    Control E (b3..2 rate 1/64s|1s|1m|1h, b1 duty, b0 IRQ mask)
//! $F     TEST    24/12   STOP    RESET   Control F (b3 test, b2 1=24h/0=12h, b1 1=stop, b0 1=reset sec)
//! ```
//!
//! ## OBC1 memory and register map
//!
//! Mapped across `$00–$3F:$6000–$7FFF` and `$80–$BF:$6000–$7FFF` (plus
//! `$70–$71/$F0–$F1:$6000–$7FFF,$E000–$FFFF` on `SHVC-2E3M-01`; note 13).
//! Offsets below are relative to the 8 KiB SRAM window (`addr & $1FFF`).
//!
//! ```text
//! Offset  CPU Addr  Dir  Meaning
//! $0000-$1FEF       R/W  8 KiB battery SRAM (includes staging tables $1800-$1A1F and $1C00-$1E1F)
//! $1FF0   $7FF0     R/W  OAM low byte 0 (X low):    RAM[base + (index << 2) + 0]
//! $1FF1   $7FF1     R/W  OAM low byte 1 (Y):        RAM[base + (index << 2) + 1]
//! $1FF2   $7FF2     R/W  OAM low byte 2 (Tile):     RAM[base + (index << 2) + 2]
//! $1FF3   $7FF3     R/W  OAM low byte 3 (Attr):     RAM[base + (index << 2) + 3]
//! $1FF4   $7FF4     R/W  OAM high 2-bit entry:      RAM[base + $200 + (index >> 2)]
//!                        Write modifies only bits ((index & 3) * 2) .. +1; Read returns full byte
//! $1FF5   $7FF5     R/W  Base select (backed by RAM[$1FF5]): b0=0 -> $1C00 ($7C00), b0=1 -> $1800 ($7800)
//! $1FF6   $7FF6     R/W  Sprite index (backed by RAM[$1FF6]): [6:0] = object 0..127 (no auto-increment)
//! $1FF7   $7FF7     R/W  Backed by RAM[$1FF7] (unconfirmed control role; note 14, U-3042)
//! $1FF8-$1FFF       R/W  Direct 8 KiB SRAM bytes
//! ```
//!
//! ## Sharp S-RTC register map and 13-nibble time record
//!
//! Mapped at `$2800–$2801` in banks `$00–$3F` and `$80–$BF` on `SHVC-LJ3R-01`
//! (aliases within `$2800–$2FFF` remain U-1573) \[3]\[4]\[5]\[6]\[7]\[10].
//!
//! ```text
//! Address  Dir  Fields
//! $2800    R    4-bit data nibble [3:0] in Read state ($00 outside Read state; upper bits note 16, U-3043)
//! $2801    W    4-bit command or time nibble [3:0] (reads return CPU open bus)
//!
//! Nibble  Range    Encoding   Field
//! 0       0..9     BCD        Seconds units
//! 1       0..5     BCD        Seconds tens
//! 2       0..9     BCD        Minutes units
//! 3       0..5     BCD        Minutes tens
//! 4       0..9     BCD        Hours units (24-hour clock 00..23)
//! 5       0..2     BCD        Hours tens
//! 6       0..9     BCD        Day units (01..31)
//! 7       0..3     BCD        Day tens
//! 8       $1..$C   Binary     Month (1 = January .. 12 = December; NOT BCD)
//! 9       0..9     BCD        Year units
//! 10      0..9     BCD        Year tens
//! 11      $0..$F   Binary     Century offset: calendar year = 1000 + nibble11*100 + nibble10*10 + nibble9
//!                             ($9 = 19xx, $A = 20xx)
//! 12      0..6     Binary     Day of week (0 = Sunday .. 6 = Saturday; read-only, computed on write 11)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## S-DD1
//!
//! 1. **S-DD1 bank mapping, mirroring, and unmapped I/O.**
//!    At power-on and reset, `$4800 = $00`, `$4801 = $00`, and the four 1 MiB
//!    HiROM bank registers `$4804–$4807` initialize to `0, 1, 2, 3`
//!    (`consensus` \[2]\[3]\[4]\[5]). In banks `$C0–$FF`, bits `[3:0]` of
//!    `$4804–$4807` select a 1 MiB slice of ROM mapped linearly over
//!    `$C0–$CF`, `$D0–$DF`, `$E0–$EF`, and `$F0–$FF`, wrapped to physical ROM
//!    size (`consensus` \[2]\[3]\[4]\[5]). In banks `$00–$3F:$8000–$FFFF` and
//!    `$80–$BF:$8000–$FFFF`, ROM maps in LoROM 32 KiB pages from the lower
//!    2 MiB, except that setting `$4805` bit 7 forces `$20–$3F:$8000–$FFFF` to
//!    mirror `$00–$1F:$8000–$FFFF`, and setting `$4807` bit 7 forces
//!    `$A0–$BF:$8000–$FFFF` to mirror `$80–$9F:$8000–$FFFF` (`consensus`
//!    \[2]\[3]\[4]; MAME \[5] omits bit-7 mirroring).
//!
//!    - **Divergence on `$4804–$4807` readback and `$4802–$4803`/`$4808–$480F`:**
//!      Mesen2 retains all 8 bits written to `$4804–$4807` on readback and
//!      forwards reads of `$4802–$4803` and `$4808–$480F` to the console
//!      register handler (CPU open bus) \[2]. ares and bsnes v115 mask writes
//!      to `$4804–$4807` with `& $8F` (clearing bits `6..4`), alias `$4800–$480F`
//!      every 16 bytes, and fall through to ROM reads on `$4802–$4803` and
//!      `$4808–$480F` \[3]\[4]. MAME masks `$4804–$4807` to 3 bits (`& $07`)
//!      \[5]. **Contract (`single-source (Mesen2)`):** follow Mesen2's full
//!      8-bit storage on `$4804–$4807` (using bits `[3:0]` for bank index and
//!      bit 7 on `$4805`/`$4807` for mirroring) and CPU open-bus fallthrough
//!      on `$4802–$4803` and `$4808–$480F`; see U-3035.
//!    - **SRAM decoding (`SHVC-LN3B-01` vs `SHVC-1N0N`):** *Star Ocean*'s
//!      8 KiB battery-backed SRAM responds at `$00–$3F:$6000–$7FFF`,
//!      `$80–$BF:$6000–$7FFF`, and `$70–$73:$0000–$FFFF` (wrapped modulo
//!      8 KiB; `consensus` \[2]\[3]). *Street Fighter Alpha 2* (`1N0N`) has no
//!      SRAM and leaves those windows unclaimed.
//!
//! 2. **S-DD1 DMA interception mechanics.**
//!    The S-DD1 passively snoops A-bus writes to the 5A22 DMA parameter blocks
//!    `$43x2–$43x4` (24-bit source address `A1Tx`) and `$43x5–$43x6` (16-bit
//!    byte count `DASx`, where `$0000` represents 65,536 bytes) across all
//!    eight channels `x = 0..7` while forwarding the writes normally to the
//!    5A22 (`consensus` \[2]\[3]\[4]\[5]). Register `$4800` holds the
//!    persistent channel arm mask and `$4801` holds the one-shot active
//!    transfer mask; a channel is active for decompression iff bit `x` is set
//!    in `$4800 & $4801`.
//!
//!    On any read in `$C0–$FF:$0000–$FFFF` while `($4800 & $4801) != 0`, the
//!    chip scans channels `0..7` in ascending order for an active channel
//!    whose snooped 24-bit source address equals the bus read address. On the
//!    first matching read after reset or transfer completion, the decompressor
//!    initializes from that ROM address (read through the MMC bank mapping
//!    without re-entering interception). Each matching read returns one
//!    decompressed byte and decrements the snooped 16-bit length counter
//!    modulo 65,536 (`0` wraps to `65535`, yielding 65,536 bytes). When the
//!    length counter reaches `0`, the decompressor resets to its uninitialized
//!    state and bit `x` of `$4801` is cleared while `$4800` remains unchanged
//!    (`consensus` \[2]\[3]\[4]\[5]).
//!
//!    - **Streaming vs bulk decompression:** Mesen2, ares, and bsnes v115
//!      decode strictly byte-by-byte on demand (`consensus` \[2]\[3]\[4]),
//!      preserving mid-DMA determinism and savestate cut fidelity; MAME
//!      decompresses the full transfer into a 64 KiB buffer on the first byte
//!      \[5]. TopEmu adopts byte-by-byte streaming.
//!    - **Unsettled silicon edges:** retail software always configures fixed
//!      A-bus DMA (`$43x0.3 = 1`) targeting `$C0–$FF` on one active channel at
//!      a time. Emulators do not distinguish CPU reads from DMA reads at the
//!      matching address and add zero decompression wait states; see U-3036.
//!
//! 3. **S-DD1 adaptive Golomb-Rice decompression algorithm.**
//!    The hardware algorithm (reconstructed from silicon captures by Andreas
//!    Naive; `consensus` \[2]\[3]\[4]\[5]\[6]) comprises five stages reading
//!    compressed bytes sequentially from the MMC starting at the DMA source
//!    address `addr0`:
//!
//!    - **Stream header (byte 0 at `addr0`):**
//!      - Bits `[7:6]` select bitplane layout: `00` = 2bpp (planes 0/1),
//!        `01` = 8bpp (plane pairs 0/1, 2/3, 4/5, 6/7), `10` = 4bpp (plane
//!        pairs 0/1, 2/3), `11` = raw 8-plane byte mode.
//!      - Bits `[5:4]` select the 4-bit context mask extracted from the active
//!        bitplane's 16-bit shifted history register `H`:
//!        - `00`: `((H & $01C0) >> 5) | (H & $0001)` (bits 8, 7, 6, 0)
//!        - `01`: `((H & $0180) >> 5) | (H & $0001)` (bits 8, 7, 0; bit 1 = 0)
//!        - `10`: `((H & $00C0) >> 5) | (H & $0001)` (bits 7, 6, 0; bit 3 = 0)
//!        - `11`: `((H & $0180) >> 5) | (H & $0003)` (bits 8, 7, 1, 0)
//!      - Bits `[3:0]` of byte 0 are the first four bits of the MSB-first
//!        bitstream (initial bit cursor = 4 bits into `addr0`).
//!    - **Golomb-Rice run decoder (8 independent channels `k = 0..7`):**
//!      Each channel `k` holds `(mps_remaining: u8, pending_lps: bool)`,
//!      initially `(0, false)`. When both are zero, the channel pulls one
//!      codeword from the shared MSB-first bitstream:
//!      - Leading bit `0` (1 bit consumed): sets `mps_remaining = 2^k` and
//!        `pending_lps = false` (a full run of `2^k` most-probable symbols).
//!      - Leading bit `1` followed by `k` suffix bits `b_0, b_1, ..., b_{k-1}`
//!        read MSB-to-LSB (`1 + k` bits consumed): sets `pending_lps = true`
//!        and `mps_remaining = sum_{j=0}^{k-1} (1 - b_j) * 2^j` (the `k`-bit
//!        one's-complemented, bit-reversed unsigned value of the suffix;
//!        `0` for `k = 0`).
//!      Each request to channel `k` emits symbol `0` (MPS) and decrements
//!      `mps_remaining` if `mps_remaining > 0`, otherwise emits `1` (LPS) and
//!      clears `pending_lps`. It signals `end_of_run = (mps_remaining == 0 &&
//!      !pending_lps)`.
//!    - **Probability estimator (32 contexts, 33 evolution states):**
//!      Each context `0..31` holds `(state: 0..32, mps: 0..1)`, initialized to
//!      `(0, 0)`. Given context `c`, it queries Golomb channel `code_k(state)`
//!      for `sym` and `end_of_run`, and outputs `sym ^ mps`. Only when
//!      `end_of_run` is true does `c` update: on `sym == 0`, `state = next_mps`;
//!      on `sym == 1`, if `state < 2` then `mps ^= 1`, and `state = next_lps`.
//!      The silicon 33-state evolution table `(state: code_k, next_mps, next_lps)`
//!      (`hw-measured` / `consensus` \[2]\[3]\[4]\[5]\[6]):
//!
//!      ```text
//!       0:(0,25,25)  1:(0, 2, 1)  2:(0, 3, 1)  3:(0, 4, 2)  4:(0, 5, 3)
//!       5:(1, 6, 4)  6:(1, 7, 5)  7:(1, 8, 6)  8:(1, 9, 7)  9:(2,10, 8)
//!      10:(2,11, 9) 11:(2,12,10) 12:(2,13,11) 13:(3,14,12) 14:(3,15,13)
//!      15:(3,16,14) 16:(3,17,15) 17:(4,18,16) 18:(4,19,17) 19:(5,20,18)
//!      20:(5,21,19) 21:(6,22,20) 22:(6,23,21) 23:(7,24,22) 24:(7,24,23)
//!      25:(0,26, 1) 26:(1,27, 2) 27:(2,28, 4) 28:(3,29, 8) 29:(4,30,12)
//!      30:(5,31,16) 31:(6,32,18) 32:(7,24,22)
//!      ```
//!    - **Bitplane context cycling and byte output assembly:**
//!      Eight 16-bit history registers `H[0..7]` initialize to `0`, with a bit
//!      counter `bit_idx = 0`.
//!      - In planar modes `00` (2bpp), `01` (8bpp), and `10` (4bpp), each
//!        two-byte row pair decodes 8 pixel pairs MSB-first (bit 7 down to
//!        bit 0), alternating between the even plane `p` (assembled into the
//!        first returned byte) and the odd plane `p + 1` (buffered and returned
//!        on the subsequent read). Every 128 decoded bits (one 8-row tile plane
//!        pair = 16 bytes), mode `01` advances the base pair by `+2 mod 8`
//!        (`0/1 -> 2/3 -> 4/5 -> 6/7 -> 0/1`) and mode `10` toggles between
//!        pairs `0/1` and `2/3`. For each bit, the 5-bit context index is
//!        `((plane & 1) << 4) | masked_history(H[plane])`, and after decoding
//!        `H[plane] = (H[plane] << 1) | bit`.
//!      - In raw mode `11` (`$C0`), each output byte decodes 8 bits from planes
//!        `0, 1, 2, 3, 4, 5, 6, 7` in order (`plane = bit_idx & 7`), placing
//!        plane `p`'s bit into output bit `p` (LSB-first).
//!
//! ## SPC7110
//!
//! 4. **SPC7110 address aliases and ROM layout.**
//!    Retail SPC7110 cartridges contain a fixed 1 MiB Program ROM (`$000000–
//!    $0FFFFF` in the canonical image) followed by a 1, 2, or 4 MiB Data ROM
//!    (`$100000` onward) (`consensus` \[2]\[3]\[4]\[5]\[6]). Registers
//!    `$4800–$483F` (and `$4840–$4842` when RTC-4513 is present) decode in
//!    banks `$00–$3F` and `$80–$BF`. In addition, all accesses to bank `$50`
//!    (`$50:0000–$50:FFFF`) alias `$4800` (allowing normal incrementing A-bus
//!    DMA to stream decompressed bytes from `$50:0000`), and all accesses to
//!    bank `$58` (`$58:0000–$58:FFFF`) alias `$4808` (`consensus` \[2]\[3]\[4]).
//!
//! 5. **SPC7110 decompression unit (DCU) register protocol.**
//!    - Writing `$4804` immediately reads a 4-byte directory entry from Data
//!      ROM at `directory_base + index * 4`: `byte[0] & $03` latches the
//!      compression mode (`0` = 1bpp, `1` = 2bpp, `2` = 4bpp, `3` = invalid),
//!      and `byte[1..=3]` latches the **big-endian** 24-bit compressed stream
//!      origin in Data ROM (`consensus` \[2]\[3]\[4]; MAME \[5] defers the
//!      lookup to `$4806`).
//!    - Writing `$4806` (high byte of target row offset) triggers decompression
//!      start unless latched mode is `3` (invalid mode is a no-op; U-3039):
//!      the arithmetic coder resets at the latched origin, decodes one initial
//!      8-pixel row, and if `$480B` bit 1 is set decodes `target_offset`
//!      additional rows (`consensus` \[2]\[3]\[4]). The ready bit `$480C.7`
//!      becomes `1` and the tile byte cursor resets to `0`.
//!    - Each read of `$4800` (or `$50:xxxx`) decrements the 16-bit counter
//!      `$4809–$480A` (wrapping modulo 65,536; reaching zero does **not** halt
//!      streaming) and returns `$00` if `$480C.7 == 0`. When `$480C.7 == 1`
//!      and the tile byte cursor is `0`, the DCU fills a tile buffer of
//!      `8 * bpp` bytes (8, 16, or 32 bytes) from 8 consecutive decoded rows:
//!      - 1bpp (`bpp = 1`): `buf[row] = row_byte` (`row = 0..7`).
//!      - 2bpp (`bpp = 2`): `buf[row*2 + 0] = plane0`, `buf[row*2 + 1] = plane1`.
//!      - 4bpp (`bpp = 4`): `buf[row*2 + 0] = plane0`, `buf[row*2 + 1] = plane1`,
//!        `buf[row*2 + 16] = plane2`, `buf[row*2 + 17] = plane3` (standard SNES
//!        4bpp 8×8 tile layout).
//!      After storing each row, the DCU advances by `seek` decodes, where
//!      `seek = $4807` if `$480B.0 == 1` else `1` (`consensus` \[2]\[3]\[4];
//!      note `$4807 = 0` with `$480B.0 = 1` performs zero advances and repeats
//!      the same row; U-3039). Each `$4800` read returns `buf[cursor]` and
//!      increments `cursor = (cursor + 1) & (8 * bpp - 1)`.
//!    - **Divergence on `$480C.7` busy timing and clearing:** Mesen2 executes
//!      initialization synchronously on `$4806` write (`$480C.7` reads `1`
//!      immediately and stays `1` across reads) \[2]. ares and bsnes v115
//!      clear `$480C.7` on `$4806` write and raise it after 20 master clocks
//!      on a coprocessor thread, also keeping `$480C.7` set across reads
//!      \[3]\[4]. MAME clears `$480C.7` on read \[5]. **Contract
//!      (`single-source (Mesen2)`):** immediate completion on `$4806` write
//!      with persistent `$480C.7` across reads; see U-3037.
//!
//! 6. **SPC7110 context-adaptive binary arithmetic decompression algorithm.**
//!    The hardware engine (reconstructed by neviksti and refined by talarubi;
//!    `consensus` \[2]\[3]\[4]\[5]\[6]) is a Q-coder-family binary arithmetic
//!    decoder over an 8-bit interval:
//!
//!    - **Initialization:** clear all context entries `(state = 0, invert = 0)`,
//!      set `bpp = 1 << mode` (`1`, `2`, or `4`), `offset = origin`, `bits = 8`,
//!      `range = 256` (`0x100`), prefetch two big-endian bytes into 16-bit
//!      `input = (read_drom(origin) << 8) | read_drom(origin + 1)` (advancing
//!      `offset` by 2), set `output_bits = 0`, `pixel_shift = 0`, and initialize
//!      the 16-entry move-to-front (MTF) colour table to `[0, 1, 2, ..., 15]`.
//!    - **53-state probability evolution table `(lps_prob, next_mps, next_lps)`**
//!      (`hw-measured` / `consensus` \[2]\[3]\[4]\[5]\[6]):
//!
//!      ```text
//!       0:($5A, 1, 1)   1:($25, 2, 6)   2:($11, 3, 8)   3:($08, 4,10)   4:($03, 5,12)   5:($01, 5,15)
//!       6:($5A, 7, 7)   7:($3F, 8,19)   8:($2C, 9,21)   9:($20,10,22)  10:($17,11,23)  11:($11,12,25)
//!      12:($0C,13,26)  13:($09,14,28)  14:($07,15,29)  15:($05,16,31)  16:($04,17,32)  17:($03,18,34)
//!      18:($02, 5,35)  19:($5A,20,20)  20:($48,21,39)  21:($3A,22,40)  22:($2E,23,42)  23:($26,24,44)
//!      24:($1F,25,45)  25:($19,26,46)  26:($15,27,25)  27:($11,28,26)  28:($0E,29,26)  29:($0B,30,27)
//!      30:($09,31,28)  31:($08,32,29)  32:($07,33,30)  33:($05,34,31)  34:($04,35,33)  35:($04,36,33)
//!      36:($03,37,34)  37:($02,38,35)  38:($02, 5,36)  39:($58,40,39)  40:($4D,41,47)  41:($43,42,48)
//!      42:($3B,43,49)  43:($34,44,50)  44:($2E,45,51)  45:($29,46,44)  46:($25,24,45)  47:($56,48,47)
//!      48:($4F,49,47)  49:($47,50,48)  50:($41,51,49)  51:($3C,52,50)  52:($37,43,51)
//!      ```
//!    - **Binary arithmetic step for a selected context `ctx`:**
//!      Let `p = evolution[ctx.state].lps_prob`, `split = (range - p) as u8`.
//!      Compare `input >= (split << 8)`:
//!      - If `<` (`sym = MPS = 0`): `range = split`.
//!      - If `>=` (`sym = LPS = 1`): `range -= split`, `input -= (split << 8)`.
//!      Shift the decoded bit `(sym ^ ctx.invert)` into `output_bits` LSB.
//!      While `range <= 127` (`0x7F`): update `ctx.state = evolution[orig_state].next[sym]`
//!      (using the pre-loop table entry), shift `range <<= 1` and `input <<= 1`,
//!      decrement `bits`, and when `bits == 0` reset `bits = 8` and add the
//!      next Data ROM byte into `input`'s low byte. Finally, if `sym == LPS`
//!      and `p > 0x55` (`$5A`, `$58`, `$56`), toggle `ctx.invert ^= 1`.
//!    - **Per-row decode (8 pixels):**
//!      For each pixel `i = 0..7`:
//!      - For `bpp > 1`, extract three reference pixels from `pixel_shift`:
//!        - 2bpp: `a = (pixel_shift >> 2) & 3` (2 pixels back),
//!          `b = (pixel_shift >> 14) & 3` (8 pixels back, directly above),
//!          `c = (pixel_shift >> 16) & 3` (9 pixels back, upper-left).
//!        - 4bpp: `a = (pixel_shift >> 0) & 15` (1 pixel back, left),
//!          `b = (pixel_shift >> 28) & 15` (8 pixels back, directly above),
//!          `c = (pixel_shift >> 32) & 15` (9 pixels back, upper-left).
//!        Classify equality `diff`: `0` if `a == b == c`, `1` if `b == c != a`,
//!        `2` if `a == c != b`, `3` if `a == b != c`, `4` if all three differ.
//!        Move `a` to the front of the persistent MTF list; copy the list to a
//!        temporary lookup table `local_map` and move `c`, then `b`, then `a`
//!        to the front.
//!      - Decode `bpp` bitplanes (`plane = 0..bpp`): let `bit = 1 << plane`
//!        (for `bpp > 1`) or `1 << (i & 3)` (for `bpp == 1`), and
//!        `hist = output_bits & (bit - 1)`. Select context set:
//!        - 1bpp: `set = if i >= 4 { 1 } else { 0 }`;
//!        - 2bpp: `set = diff`;
//!        - 4bpp: `set = if plane >= 2 && hist <= 1 { diff } else { 0 }`.
//!        Run the arithmetic step on `context[set][bit + hist - 1]`.
//!      - Form `idx = output_bits & ((1 << bpp) - 1)`. In 1bpp, XOR `idx` with
//!        `(pixel_shift >> 15) & 1` (the pixel two rows above). Push
//!        `local_map[idx]` (for `bpp > 1`) or `idx` (for `bpp == 1`) into
//!        `pixel_shift = (pixel_shift << bpp) | value`.
//!    - **Planar output conversion:** after 8 pixels, 1bpp yields the low 8 bits
//!      directly; 2bpp deinterleaves the low 16 bits so pixel bit 1 (odd bits
//!      15,13,...,1) forms plane 0 and pixel bit 0 (even bits 14,12,...,0) forms
//!      plane 1; 4bpp applies two inverse-Morton deinterleave passes across the
//!      low 32 bits so pixel bit 3 (bits 31,27,...,3) forms plane 0, bit 2
//!      forms plane 1, bit 1 forms plane 2, and bit 0 forms plane 3 (`consensus`
//!      \[2]\[3]\[4]\[5]\[6]).
//!
//! 7. **SPC7110 direct Data ROM port (`$4810–$481A`).**
//!    The port maintains a 1-byte read prefetch buffer (`$4810`) filled from
//!    `DataROM[base + eff_offset]`, where `eff_offset` is `0` when `$4818.1 == 0`,
//!    otherwise `$4814–$4815` zero-extended (`$4818.3 == 0`) or sign-extended
//!    from 16 bits (`$4818.3 == 1`) (`consensus` \[2]\[3]\[4]):
//!
//!    - Writing `$4813` (base high byte) or `$4818` (mode; bit 7 forced 0)
//!      refills the `$4810` buffer.
//!    - Writing `$4814` (offset low byte) adds `eff_offset` (from full 16-bit
//!      `$4814–$4815`, sign-extended if `$4818.3`) to 24-bit `base` and refills
//!      the buffer when `$4818[6:5] == 01`.
//!    - Writing `$4815` (offset high byte) refills the buffer if `$4818.1 == 1`,
//!      and then adds `eff_offset` to `base` and refills if `$4818[6:5] == 10`.
//!    - Reading `$481A` returns `$00`; if `$4818[6:5] == 11`, it adds
//!      `eff_offset` to `base` and refills the buffer.
//!    - Reading `$4810` returns the currently buffered byte, then computes
//!      `step = if $4818.0 { $4816–$4817 } else { 1 }` (sign-extended from 16
//!      bits when `$4818.2 == 1`), adds `step` to either 16-bit `offset`
//!      (`$4818.4 == 1`, wrapping mod 65,536) or 24-bit `base` (`$4818.4 == 0`,
//!      wrapping mod 2^24; 23-bit in ares/bsnes), and refills the `$4810`
//!      buffer.
//!    - **Divergence vs MAME / older docs:** MAME gates `$4810`/`$481A` behind
//!      writing all three base bytes `$4811–$4813`, requires both `$4814` and
//!      `$4815` to be written before auto-add fires, uses 8-bit sign-extension
//!      for `$4818[6:5] == 01`, and returns Data ROM bytes on `$481A` \[5]\[6].
//!      Mesen2, ares, and bsnes v115 agree on the simpler hardware-verified
//!      buffer model above (`consensus` \[2]\[3]\[4]); see U-3038.
//!
//! 8. **SPC7110 hardware ALU (`$4820–$482F`).**
//!    - Writing `$4825` triggers `16 × 16 -> 32` multiplication of `$4820–$4821`
//!      and `$4824–$4825` into `$4828–$482B` (unsigned when `$482E.0 == 0`,
//!      two's-complement signed when `$482E.0 == 1`). Writing `$4827` triggers
//!      `32 ÷ 16` division of `$4820–$4823` by `$4826–$4827`, storing quotient
//!      in `$4828–$482B` and remainder in `$482C–$482D` (`consensus`
//!      \[2]\[3]\[4]\[5]).
//!    - **Division by zero:** both unsigned and signed division by `0` yield
//!      quotient `$00000000` and remainder `dividend & $FFFF` (`consensus`
//!      \[2]\[3]\[4]\[5]).
//!    - **Signed overflow (`$80000000 / -1`):** unmeasured on SPC7110 silicon
//!      and undefined/trapping in C++ host division (U-3037). The TopEmu core
//!      must never panic; adopt deterministic wrapping quotient `$80000000`
//!      and remainder `$0000` until hardware-measured.
//!    - **Divergences:**
//!      1. *Unsigned multiply operand width:* ares, bsnes v115, and MAME use
//!         the 16-bit multiplicand `$4820–$4821` for both unsigned and signed
//!         multiplication (`consensus` \[3]\[4]\[5]). Mesen2 (`Spc7110.cpp:323`)
//!         inadvertently multiplies the full 32-bit dividend register by the
//!         16-bit multiplier in unsigned mode (while casting to 16-bit in
//!         signed mode) \[2]. TopEmu adopts the 16-bit multiplicand
//!         (`consensus` \[3]\[4]\[5], recording the Mesen2 bug in U-3037).
//!      2. *Busy latency and `$482F` flags:* Mesen2 completes immediately with
//!         `$482F.7 = 0` and sets `$482F.0 = 1` on multiply (never clearing
//!         bit 0 on divide) \[2]. ares and bsnes v115 assert `$482F.7 = 1` for
//!         30 master clocks (multiply, also setting bit 0) or 40 master clocks
//!         (divide) \[3]\[4]. MAME sets `$482F = $80` and clears on read, and
//!         clears `$4820–$482D` when `$482E` is written \[5]. **Contract
//!         (`single-source (Mesen2)`):** immediate completion (`$482F.7 = 0`),
//!         `$482F.0` latched on multiply, and `$482E` writes only update bit 0
//!         without clearing operands/results; see U-3037.
//!
//! 9. **SPC7110 banking, Data ROM size masking, and SRAM enable (`$4830–$4834`).**
//!    - `$4831–$4833` (bits `[2:0]`, reset `0, 1, 2`) select 1 MiB Data ROM
//!      banks in `$D0–$DF`, `$E0–$EF`, and `$F0–$FF` (`consensus` \[2]\[3]\[4]\[5]).
//!    - `$4834` bits `[1:0]` configure addressable Data ROM window size
//!      (`1 MiB << ($4834 & 3)` = 1, 2, 4, or 8 MiB). Out-of-bounds Data ROM
//!      reads return `$00` in Mesen2 when `addr >= min(config_size, real_size)`
//!      \[2], whereas ares/bsnes mask `addr & (config_size - 1)`, return `$00`
//!      when `($4834 & 3) != 3 && (addr & $400000) != 0`, and mirror to
//!      physical Data ROM size \[3]\[4].
//!    - **Divergence on `$4830.7` SRAM gate and `$10–$3F/$90–$BF:$8000–$FFFF`:**
//!      ares, bsnes v115, and Fullsnes gate 8 KiB SRAM reads/writes on
//!      `$4830.7 == 1` (returning `$00` and ignoring writes when clear) and
//!      map `$10–$3F/$90–$BF:$8000–$FFFF` to the upper 32 KiB halves of the
//!      selected Data ROM banks `$4831–$4833` (or upper PROM in `$10–$1F`
//!      when `$4834.2 == 1`) \[3]\[4]\[6]. Mesen2 stores `$4830 & $87` without
//!      gating SRAM and maps `$00–$3F/$80–$BF:$8000–$FFFF` to Program ROM
//!      \[2]. Because `$4830.7` is the documented hardware SRAM `/CE` gate
//!      (exercised by *Far East of Eden Zero*'s startup self-test) and `$10–$3F`
//!      Data ROM upper-half mirroring is verified on hardware (`spc7110-mcu`),
//!      TopEmu records both divergences explicitly in U-3038; Stage 2 follows
//!      Mesen2's Data ROM size clipping while gating SRAM on `$4830.7` and
//!      exposing `$10–$3F/$90–$BF` Data ROM upper halves per hardware wiring
//!      (verify against *Far East of Eden Zero* self-test in `#930`).
//!
//! ## Epson RTC-4513 (attached to SPC7110)
//!
//! 10. **RTC-4513 serial protocol and busy status (`$4840–$4842`).**
//!     - Writing `$4840` controls chip enable (`CE`, bit 0; ares/bsnes retain
//!       2 bits `data & 3` and require `== 1` to select, returning that 2-bit
//!       chip-select latch on `$4840` read \[3]\[4]; Mesen2 checks `value & 1`
//!       and returns `$00` on `$4840` read \[2]). When `CE` deasserts (`!= 1`),
//!       the serial state machine returns to `ModeSelect`, and the `WRAP`,
//!       `RESET` (register `$F` bit 0), and `TEST` (register `$F` bit 3) flags
//!       clear (`consensus` \[2]\[3]\[4]\[6]\[8]).
//!     - While `CE` is asserted:
//!       1. First `$4841` write selects command nibble (`value & $0F`): `$03` =
//!          write mode, `$0C` = read mode; any other nibble is ignored in
//!          `ModeSelect` (`consensus` \[2]\[3]\[4]\[8]).
//!       2. Second `$4841` write sets the starting 4-bit register index
//!          (`$0..$F`) and transitions to `Write` or `Read` (`consensus`
//!          \[2]\[3]\[4]).
//!       3. Subsequent `$4841` writes (in `Write` mode) or reads (in `Read`
//!          mode) access register `index` and auto-increment
//!          `index = (index + 1) & $0F` (`consensus` \[2]\[3]\[4]\[5]\[8]).
//!          Reading `$4841` in `Write` mode returns the last written nibble in
//!          ares/bsnes \[3]\[4] and `$00` in Mesen2 \[2].
//!     - **Divergence on `$4842.7` serial ready timing:** Mesen2 always
//!       returns `$80` on `$4842` (instant ready) \[2]. ares and bsnes v115
//!       clear ready on each `$4841` transfer and raise `$4842.7 = 1` after
//!       8 ticks of a `32,768 × 64 = 2,097,152 Hz` clock (~3.81 µs, ~82 NTSC
//!       master clocks), ignoring `$4841` accesses while busy \[3]\[4]. MAME
//!       clears `$4842.7` on read \[5]. Because *Far East of Eden Zero* polls
//!       `$4842.7` in a wait loop and Mesen2 explicitly notes that its RTC-4513
//!       support is partial and omits most control flags \[2], ares/bsnes's
//!       full register/control model is adopted for RTC-4513 internal semantics
//!       while serial busy latency is tracked in U-3040.
//!
//! 11. **RTC-4513 control flags (`$D`, `$E`, `$F`) and interrupt timers.**
//!     Mesen2 omits `30ADJ`, `24/12`, `CAL/HW`, `WRAP`, `LOST`, and `$E`
//!     interrupt flags \[2]; full behaviour comes from the Epson RTC-4513
//!     datasheet \[8] corroborated by ares/bsnes \[3]\[4] (`official` /
//!     `consensus` \[3]\[4]\[8]):
//!     - **`HOLD` (`$D.0`):** freezes visible time/calendar register updates
//!       without stopping the oscillator. If at least one 1 Hz tick elapses
//!       while `HOLD == 1`, an internal pending-tick latch is set; clearing
//!       `HOLD` (`1 -> 0`) immediately advances the clock by one second and
//!       clears the latch.
//!     - **`CAL/HW` (`$D.1`):** `1` enables calendar rollover (`$6..$C`); `0`
//!       freezes `$6..$C` so those 24 bits + 3 weekday bits operate as general-
//!       purpose battery RAM while seconds/minutes/hours continue to tick.
//!     - **`IRQ-F` (`$D.2`, RO) and `$E` (`MASK`, `DUTY`, `RATE`):** periodic
//!       timer fires when neither `STOP` nor `RESET` is set at rate
//!       `0 = 1/64 s`, `1 = 1 s`, `2 = 1 min`, `3 = 1 h (3600 s)` (`official`
//!       \[8]; note ares/bsnes \[3]\[4] contain a typo firing `RATE = 3` at
//!       1440 s instead of 3600 s — TopEmu follows the official 3600 s period,
//!       U-3040). Reading `$D` returns `irq_flag & !irq_mask` in bit 2 and
//!       clears `irq_flag`; if `DUTY == 1`, `irq_flag` also auto-clears after
//!       `1/128 s` (7.8125 ms).
//!     - **`30ADJ` (`$D.3`):** writing `1` schedules a 30-second adjustment
//!       executed after `125 µs` (256 ticks at 2.097 MHz in ares/bsnes \[3]\[4]):
//!       if seconds tens `>= 3` (`>= 30 s`), increments minutes; always clears
//!       seconds to `00` and self-clears `30ADJ`.
//!     - **`RESET` (`$F.0`):** stops ticking and clears seconds to `00`;
//!       auto-cleared when `CE` goes low (`consensus` \[2]\[3]\[4]\[8]).
//!     - **`STOP` (`$F.1`):** `1` halts the oscillator/clock (time freezes);
//!       `0` runs normally (`official` \[8], `consensus` \[2]\[3]\[4]\[5];
//!       note Fullsnes \[6] has a parenthetical typo `(0=Stop, 1=Normal)` that
//!       contradicts its own prose "Stop clock while set").
//!     - **`24/12` (`$F.2`):** `1` selects 24-hour mode (`00..23`, forcing
//!       `PM/AM = 0`), `0` selects 12-hour mode (`01..12` with `PM/AM` in
//!       `$5.2`, masking `$5[1:0]` to 1 bit, flipping `PM/AM` on `11 -> 12` and
//!       rolling the day on `11 PM -> 12 AM`).
//!     - **`LOST` (`$1.3`):** set to `1` on factory cold boot / power loss;
//!       software clears it by writing `0` to `$1.3`.
//!     - **`WRAP` (bit 3 of `$3`, `$5`, `$7`, `$9`, `$C`, RO):** set to `1`
//!       whenever a 1 Hz tick advances the clock; cleared when `CE` goes low.
//!
//! 12. **RTC-4513 calendar, leap-year, and invalid-BCD rules.**
//!     - **Leap years:** pure 4-year cycle over 2-digit BCD years `00..99`:
//!       February has 29 days iff `(year_hi & 1 == 0 && year_lo % 4 == 0) ||
//!       (year_hi & 1 == 1 && (year_lo.wrapping_sub(2) & 3) == 0)` (`hw-measured`
//!       in ares/bsnes \[3]\[4]; `00` is a leap year).
//!     - **Weekday (`$C[2:0]`):** increments independently on every day rollover
//!       (`0->1->2->3->4->5->6->0`, and invalid `7->0`), preserving any
//!       game-chosen epoch mapping (`consensus` \[2]\[3]\[4]\[8]).
//!     - **Invalid BCD nibbles (`$A–$F`):** ares and bsnes v115 document
//!       hardware-measured ripple-counter wrap transitions on real RTC-4513
//!       silicon (for example, decimal units `0..8` and `12` increment by 1,
//!       while `9, 10, 11, 13, 14, 15` carry and wrap to `0` on odd / `1` on
//!       even, except seconds/minutes units which wrap to `0`; month lookup
//!       spans all 32 values of `(month_hi << 4) | month_lo`) \[3]\[4]. TopEmu
//!       adopts the hardware-measured BCD counter rules (never delegating to
//!       host `gmtime` as Mesen2 does); see U-3041.
//!
//! ## OBC1
//!
//! 13. **OBC1 staging RAM and address decode.**
//!     The 8 KiB battery-backed SRAM is mapped at `$00–$3F:$6000–$7FFF` and
//!     `$80–$BF:$6000–$7FFF` (`consensus` \[2]\[3]\[4]\[5]). On the retail PCB
//!     `SHVC-2E3M-01`, ares and bsnes v115 also decode mirrors at
//!     `$70–$71/$F0–$F1:$6000–$7FFF,$E000–$FFFF` (`single-source (ares/bsnes)`
//!     \[3]\[4]; Mesen2 omits the `$70–$71/$F0–$F1` mirrors \[2]; U-3042).
//!     The two 544-byte (`$220`-byte) OAM staging workspaces occupy SRAM
//!     offsets `$1800–$1A1F` (`$7800–$7A1F`) and `$1C00–$1E1F`
//!     (`$7C00–$7E1F`): each holds 512 bytes of low OAM (128 sprites × 4 bytes)
//!     followed immediately by 32 bytes of high OAM (`+ $200`, 4 sprites per
//!     byte, 2 bits per sprite). Direct CPU/DMA accesses to `$6000–$7FEF` and
//!     `$7FF8–$7FFF` read and write the underlying 8 KiB SRAM normally, so
//!     *Metal Combat* transfers the finished staging buffer straight to PPU
//!     OAM via standard DMA.
//!
//! 14. **OBC1 register translation, bit-packing, and `$7FF7`.**
//!     - `$7FF5` (stored in SRAM `$1FF5`) selects the active staging base via
//!       bit 0: `0` -> `$1C00` (`$7C00`), `1` -> `$1800` (`$7800`) (`consensus`
//!       \[2]\[3]\[4]\[5]\[7]).
//!     - `$7FF6` (stored in SRAM `$1FF6`) selects sprite index `0..127` via
//!       bits `[6:0]`. It never auto-increments (`consensus` \[2]\[3]\[4]\[5]).
//!     - `$7FF0–$7FF3` read and write the 4 low-OAM bytes at
//!       `base + (index << 2) + (0..3)` (`consensus` \[2]\[3]\[4]\[5]\[7]).
//!     - `$7FF4` targets the high-OAM byte at `base + $200 + (index >> 2)` with
//!       bit shift `shift = (index & 3) << 1`:
//!       - **Write:** read-modify-write replacing bits `[shift+1 : shift]` with
//!         `value & $03`, leaving the other 6 bits intact (`consensus`
//!         \[2]\[3]\[4]\[5]\[7]).
//!       - **Read:** returns the **full unshifted 8-bit byte** at
//!         `base + $200 + (index >> 2)` (`consensus` \[2]\[3]\[4]\[5]; FXPAK
//!         v1.12.0 \[7] returns the last written register latch instead;
//!         U-3042).
//!     - `$7FF5–$7FF7` read and write their backing SRAM bytes `$1FF5–$1FF7`
//!       with all 8 bits preserved (`consensus` \[2]\[3]\[4]\[5]). Because
//!       Mesen2 derives `base` and `index` live from SRAM `$1FF5`/`$1FF6` on
//!       every access while ares/bsnes latch them at power-on and on writes to
//!       `$7FF5`/`$7FF6`, both are identical for CPU execution; live reads
//!       from `$1FF5`/`$1FF6` also stay consistent after battery load or
//!       debugger edits. `$7FF7` has no verified side effect beyond storing
//!       SRAM byte `$1FF7` (U-3042).
//!
//! ## Sharp S-RTC
//!
//! 15. **S-RTC baseline authority and address decoding.**
//!     Mesen2 (`20ba206`) recognizes the S-RTC cartridge type byte in its
//!     header parser (`BaseCartridge.cpp:277`) but does **not** instantiate an
//!     S-RTC device (`BaseCartridge.cpp:526–570`) \[2]. Per
//!     `docs/process/CLEAN-ROOM.md` and `cart.rs`, **ares (`f14ca40`) and
//!     bsnes v115 (`8e80d2f`)** supply the primary baseline \[3]\[4],
//!     corroborated by **MAME 0.289** \[5], **FXPAK v1.12.0** \[7], and
//!     **Fullsnes** \[6]. Ports `$2800` (read) and `$2801` (write) decode in
//!     banks `$00–$3F` and `$80–$BF` on `SHVC-LJ3R-01`; potential mirrors
//!     across `$2800–$2FFF` are tracked in U-1573 \[10].
//!
//! 16. **S-RTC command, write, and read state machine.**
//!     The chip has four bus states — `Ready`, `Command`, `Read`, and `Write`
//!     — and an internal nibble cursor `index`. At power-on and reset,
//!     `state = Read` and `index = -1` (`consensus` \[3]\[4]\[5]\[7]).
//!     - **Writes to `$2801` (low nibble `v = data & $0F`):**
//!       - `v == $0D` (from any state): enter `Read` mode and set `index = -1`
//!         (`consensus` \[3]\[4]\[5]\[7]).
//!       - `v == $0E` (from any state): enter `Command` mode (`consensus`
//!         \[3]\[4]\[5]\[7]).
//!       - `v == $0F`: ignored (no-op in ares/bsnes/MAME; U-3043).
//!       - In `Command` state:
//!         - `v == $00`: enter `Write` mode and set `index = 0` (`consensus`
//!           \[3]\[4]\[5]\[7]).
//!         - `v == $04`: enter `Ready` (idle) mode, set `index = -1`, and
//!           clear all time registers (`sec/min/hr/day/mon/yr/dow`) to `0`
//!           (`consensus` \[3]\[4]\[5]; FXPAK v1.12.0 \[7] enters idle without
//!           clearing the time; U-3043).
//!         - Any other nibble (`$01–$03`, `$05–$0C`): enter `Ready` mode
//!           (hardware behaviour unknown; U-3043).
//!       - In `Write` state: for `0 <= index < 12`, write `v` into nibble
//!         `index` and increment `index`. Immediately after writing nibble 11
//!         (`index` becomes 12), automatically calculate and store `weekday`
//!         (nibble 12) from the written Gregorian date (`consensus`
//!         \[3]\[4]\[5]). Further writes while `index >= 12` are ignored until
//!         `$0D` or `$0E`.
//!     - **Reads from `$2800`:**
//!       - Outside `Read` state: returns `$00` (`consensus` \[3]\[4]\[5]\[7]).
//!       - In `Read` state:
//!         - When `index < 0` (`-1`): increments `index` to `0` and returns
//!           `$0F` (sync/ready marker).
//!         - When `0 <= index <= 12`: returns nibble `index` (`0..15`) and
//!           increments `index`.
//!         - When `index > 12` (`13`): resets `index = -1` and returns `$0F`
//!           (`consensus` \[3]\[4]\[5]; FXPAK \[7] returns `$0F` and sets
//!           pointer to `15`, where the next read latches time and returns
//!           `$0F`; U-3043).
//!       - Upper nibble `[7:4]` of `$2800` reads `0` in ares/bsnes/MAME/FXPAK
//!         (Fullsnes suspects open bus; U-3043). Reads from `$2801` return
//!         CPU open bus (`consensus` \[3]\[4]\[5]).
//!
//! 17. **S-RTC calendar rules and weekday rollover defect in references.**
//!     S-RTC runs a 24-hour clock (`00..23`), 1-based binary month (`$1..$C`),
//!     and 3-digit year `1000..2599` (`year = 1000 + nibble11*100 +
//!     nibble10*10 + nibble9`; retail *Daikaijuu Monogatari II* uses `$9` for
//!     19xx and `$A` for 20xx). Leap years follow the Gregorian rule
//!     (`(y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)`) and weekday is
//!     calculated from `1000-01-01 = Wednesday` (`consensus` \[3]\[4]; MAME
//!     \[5] clamps to `1900-01-01 = Monday`).
//!
//!     - **Important defect in ares / bsnes v115:** the day-rollover handler in
//!       both ares (`time.cpp:20–34`) and bsnes v115 (`time.cpp:20–34`) fails
//!       to increment `weekday` on midnight rollover \[3]\[4]. TopEmu fixes
//!       this defect by advancing `weekday = (weekday + 1) % 7` on every day
//!       rollover so multi-day emulation and offline catch-up keep `weekday`
//!       consistent with the date (U-3044 tracks silicon confirmation of
//!       century leap rules and invalid BCD nibbles).
//!
//! ## Deterministic RTC lifecycle (both RTC-4513 and S-RTC)
//!
//! 18. **Zero host wall clock inside `top-core` and exact scheduler ticking.**
//!     `top-core` must never invoke OS wall-clock, monotonic-clock, or
//!     timezone APIs (AGENTS.md, epic #651 D3) \[10]. While the console is
//!     powered on, both RTCs advance purely from the S-CPU master clock via
//!     exact rational phase accumulators (no floating-point arithmetic, zero
//!     long-term drift):
//!     - **NTSC (`945,000,000 / 44 Hz`):** 1 RTC second = `945,000,000`
//!       quarter-eleventh ticks (denominator `44`); equivalently 1 crystal
//!       tick at `32,768 Hz` = `945,000,000 / (44 * 32,768)` master clocks.
//!     - **PAL (`21,281,370 Hz`):** 1 RTC second = `21,281,370` exact master
//!       clocks; 1 crystal tick at `32,768 Hz` = `21,281,370 / 32,768` master
//!       clocks.
//!     Sub-second phase (in exact rational units) is part of the deterministic
//!     chip state and savestate cut, driving RTC-4513's `1/64 s` / `1/128 s` /
//!     `125 µs` (`30ADJ`) / serial-ready edges as well as 1 Hz calendar ticks.
//!
//! 19. **Cold-boot epoch policies.**
//!     When no persisted `.rtc` file exists for a cartridge, `top-core` requires
//!     an explicit [`RtcBootPolicy`] supplied by the session/host:
//!     - **`FactoryCold` (fresh or dead battery):**
//!       - **RTC-4513:** all time and control nibbles zeroed except
//!         `LOST ($1.3) = 1`, matching hardware power-loss state and ares/bsnes
//!         cold-boot initialization \[3]\[4] (causes *Far East of Eden Zero* to
//!         enter its clock-initialization / self-test prompt).
//!       - **S-RTC:** all time nibbles zeroed (`1000-00-00 00:00:00`,
//!         `weekday = 0`, `state = Read`, `index = -1`), matching ares/bsnes
//!         cold-boot initialization \[3]\[4].
//!     - **`FixedEpoch` (deterministic pre-initialized calendar):** canonical
//!       UTC-agnostic epoch **`2000-01-01 00:00:00` (Saturday, weekday = 6)**
//!       with sub-second phase `0`:
//!       - **RTC-4513:** `00:00:00`, `2000-01-01` (`year = 00, month = 01,
//!         day = 01, dow = 6`), `24/12 = 1`, `CAL/HW = 1`, `LOST = 0`,
//!         `STOP = 0`, `HOLD = 0`, `RESET = 0`, `WRAP = 0`.
//!       - **S-RTC:** `00:00:00`, `2000-01-01` (`century = $A, year = 00,
//!         month = $1, day = 01, dow = 6`), `state = Read`, `index = -1`.
//!     - **`ExplicitSeed`:** caller-provided full register image + sub-second
//!       phase (used when restoring persisted `.rtc` media, replaying a movie,
//!       or when an interactive frontend explicitly initializes a brand-new
//!       save from host local time **once** outside `top-core`).
//!
//! 20. **Power-off policy and hard-reset retention.**
//!     - **Hard reset (`RESET` pin):** preserves the battery-backed RTC
//!       calendar, control registers, and sub-second crystal phase. Only host
//!       bus interface latches reset: RTC-4513 deasserts `CE` (returning to
//!       `ModeSelect` and clearing `WRAP`, `RESET`, `TEST`), and S-RTC resets
//!       its bus FSM to `state = Read`, `index = -1`.
//!     - **Power-off ticking (live battery policy):** while powered off, the
//!       cartridge coin cell keeps the 32.768 kHz crystal running. Before
//!       applying offline elapsed seconds at next power-on:
//!       - **RTC-4513:** `CE` was low while powered off, so `WRAP`, `RESET`,
//!         and `TEST` are clear. If `STOP == 1`, zero seconds advance. If
//!         `HOLD == 1` and `offline_elapsed_secs >= 1`, registers stay frozen
//!         and the pending-tick latch is set (so releasing `HOLD` advances 1 s).
//!         If `CAL/HW == 0`, time-of-day advances modulo 86,400 s while day/
//!         month/year/weekday RAM stays unchanged. Otherwise, the calendar
//!         advances deterministically by `offline_elapsed_secs` using the
//!         RTC-4513 calendar rules.
//!       - **S-RTC:** advances deterministically by `offline_elapsed_secs`
//!         using the S-RTC calendar rules (including `weekday` rollover).
//!       - Implementations MUST fold multi-day / multi-year deltas with O(days)
//!         or O(years) calendar arithmetic (never an unbounded 1-second loop
//!         that could stall the host on multi-decade gaps).
//!     - **Frozen policy (replay / verify / netplay / tests):** passes
//!       `offline_elapsed_secs = 0` so no offline time elapses between sessions.
//!     - **Negative host delta:** if host wall time moved backward since the
//!       last save (`host_now < saved_unix_secs`), the host MUST clamp
//!       `offline_elapsed_secs` to `0` (never rewind the chip calendar).
//!
//! 21. **Persistence with confirmed writes and one-shot offline resolution.**
//!     - **Separate durable namespace:** persistent RTC state is stored in its
//!       own canonical, versioned [`RtcPersistRecord`] (separate from battery
//!       SRAM, `.rtc` role per `top-cart/src/snes/mod.rs` note 6) \[10].
//!     - **Dirty / generation-confirmed flush contract:** `top-core` never
//!       touches the host filesystem. Every guest write that mutates a
//!       battery-backed RTC register increments a monotonic
//!       `dirty_generation: u64` and sets `dirty = true`. When the host
//!       persists (periodically on dirty, or at session close to capture
//!       progressed time), it reads `(record, generation)` from `top-core`,
//!       wraps `record` with the host-side `saved_unix_secs` timestamp in an
//!       atomic write-temp + `fsync` + rename commit, and only after durable
//!       confirmation calls `confirm_flushed(generation)`. Inside `top-core`,
//!       `dirty` clears **only if** `generation == self.dirty_generation`, so
//!       guest writes arriving during an async disk flush are never lost.
//!     - **Resolve once at load, record for replay:** at cartridge load, the
//!       host computes `offline_elapsed_secs` **once** from the saved envelope
//!       and passes `(record, offline_elapsed_secs)` into `top-core`. `top-core`
//!       applies that delta deterministically during construction and exposes
//!       the resulting resolved boot seed. Movie/replay headers record that
//!       exact resolved boot seed (or `(record, offline_elapsed_secs)`);
//!       replay always boots from the recorded seed with zero host clock reads.
//!     - **Savestates, rewind, and run-ahead:** savestates serialize the
//!       complete live RTC state (registers, sub-second rational phase, bus
//!       FSM, pending busy/30ADJ/hold latches) and restore it verbatim without
//!       re-applying offline time or writing to durable `.rtc` storage.
//!
//! # Known unknowns
//!
//! - U-1573 — S-RTC register aliases within the `SHVC-LJ3R-01` `$2800–$2FFF`
//!   aperture (filed in #859).
//! - U-1578 — Sharp S-RTC 32.768 kHz oscillator identification (filed in #859).
//! - U-3035 — S-DD1 `$4802–$4803` purpose, `$4804–$4807` upper-bit readback
//!   masking, and `$4802–$4803`/`$4808–$480F` read behaviour.
//! - U-3036 — S-DD1 DMA-vs-CPU interception discrimination, non-fixed DMA
//!   addressing, multi-channel overlap, and decompression bus timing.
//! - U-3037 — SPC7110 DCU/ALU hardware busy durations, `$482F` flag clear
//!   rules, `$482E` reset side effects, unsigned multiply width, and signed
//!   `$80000000 / -1` division overflow.
//! - U-3038 — SPC7110 `$4810–$481A` activation/auto-add edge rules, `$4830.7`
//!   disabled-SRAM read value, `$10–$3F/$90–$BF` upper-half mapping, and
//!   `$4834` out-of-range Data ROM mirroring.
//! - U-3039 — SPC7110 DCU invalid mode `3`, `$4807 = 0` with stride enabled,
//!   `$4808` hardware function, and `$4800`/`$50` reads while inactive.
//! - U-3040 — Epson RTC-4513 `$4840` readback/width, `$4842.7` serial busy
//!   latency, `RATE = 3` hourly period, `30ADJ` latency, `TEST` mode, and
//!   live `24/12` switching behaviour.
//! - U-3041 — Epson RTC-4513 invalid-BCD counter ripple transitions and exact
//!   register contents on physical battery insertion (`LOST = 1`).
//! - U-3042 — OBC1 `$7FF7` hardware function, `$7FF4` readback and RMW
//!   prefetch hazards, and `$70–$71/$F0–$F1` mirror decoding on `SHVC-2E3M-01`.
//! - U-3043 — Sharp S-RTC undocumented command nibbles (`$01–$03`, `$05–$0C`,
//!   `$0F`), command `$04` time-clear behaviour, `$2800` upper-nibble reads,
//!   and post-index-12 read wrap.
//! - U-3044 — Sharp S-RTC century leap-year handling (`2100`), midnight
//!   day-of-week rollover, invalid BCD/month nibbles, and battery-loss cold
//!   state on `SHVC-LJ3R-01`.
//!
//! # References
//!
//! 1. TopEmu, [M-SNES epic #651](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (binding decisions D1–D12), [S-SNES-MISC #915](https://github.com/Tower-of-Power/topemu/issues/915),
//!    and implementation cut [X5-SNES-MISC #930](https://github.com/Tower-of-Power/topemu/issues/930).
//! 2. SourMesen, [Mesen2](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//!    pinned at `20ba206cef5ba207c21203176d02cb9f43dda9fb` (primary SNES
//!    reference per D1):
//!    `Core/SNES/BaseCartridge.cpp:270-296,526-570`,
//!    `Core/SNES/Coprocessors/SDD1/Sdd1.cpp:10-99`,
//!    `Core/SNES/Coprocessors/SDD1/Sdd1Mmc.cpp:15-75`,
//!    `Core/SNES/Coprocessors/SDD1/Sdd1Decomp.cpp:36-475`,
//!    `Core/SNES/Coprocessors/SPC7110/Spc7110.cpp:15-496`,
//!    `Core/SNES/Coprocessors/SPC7110/Spc7110Decomp.cpp:25-219`,
//!    `Core/SNES/Coprocessors/SPC7110/Rtc4513.cpp:11-199`,
//!    `Core/SNES/Coprocessors/OBC1/Obc1.cpp:7-78`.
//! 3. ares authors, [ares](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!    pinned at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`:
//!    `mia/Database/Super Famicom Boards.bml:392-399,464-471,532-565,722-732,757-770,892-899,923-969`,
//!    `ares/sfc/coprocessor/sdd1/sdd1.cpp:9-125`,
//!    `ares/sfc/coprocessor/sdd1/decompressor.cpp:7-282`,
//!    `ares/sfc/coprocessor/spc7110/spc7110.cpp:15-299`,
//!    `ares/sfc/coprocessor/spc7110/dcu.cpp:3-57`,
//!    `ares/sfc/coprocessor/spc7110/data.cpp:1-58`,
//!    `ares/sfc/coprocessor/spc7110/alu.cpp:1-83`,
//!    `ares/sfc/coprocessor/spc7110/decompressor.cpp:5-190`,
//!    `ares/sfc/coprocessor/epsonrtc/epsonrtc.cpp:10-194`,
//!    `ares/sfc/coprocessor/epsonrtc/memory.cpp:1-180`,
//!    `ares/sfc/coprocessor/epsonrtc/time.cpp:1-182`,
//!    `ares/sfc/coprocessor/obc1/obc1.cpp:8-64`,
//!    `ares/sfc/coprocessor/sharprtc/sharprtc.cpp:10-123`,
//!    `ares/sfc/coprocessor/sharprtc/memory.cpp:1-67`,
//!    `ares/sfc/coprocessor/sharprtc/time.cpp:1-83`.
//! 4. Near / byuu, [bsnes v115](https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc)
//!    pinned at `8e80d2f8a43e34a82931e25143b279e5fbcfaedc` (shares behavioural
//!    lineage with ares \[3] across `bsnes/sfc/coprocessor/{sdd1,spc7110,epsonrtc,obc1,sharprtc}/`).
//! 5. MAMEdev, [MAME 0.289](https://github.com/mamedev/mame/tree/mame0289/src/devices/bus/snes):
//!    `src/devices/bus/snes/sdd1.cpp:24-605`,
//!    `src/devices/bus/snes/spc7110.cpp:575-1694`,
//!    `src/devices/bus/snes/rom.cpp:203-286` (OBC1),
//!    `src/devices/bus/snes/rom21.cpp:80-256` (S-RTC).
//! 6. Martin Korth (nocash), [Fullsnes — SNES Hardware Specifications](https://problemkaputt.de/fullsnes.htm)
//!    (`fullsnes.txt:10589-11388`: OBC1, S-DD1, SPC7110, RTC-4513, S-RTC).
//! 7. ikari / project sd2snes, [FXPAK / sd2snes v1.12.0](https://github.com/mrehkopf/sd2snes/tree/d3cf84be83c8353834f438026cb94dedb7be019c)
//!    pinned at `d3cf84be83c8353834f438026cb94dedb7be019c`:
//!    `verilog/sd2snes_obc1/obc1.v:21-106`,
//!    `verilog/sd2snes_base/srtc.v:21-185`,
//!    `verilog/sd2snes_sdd1/SDD1.vhd:35-120`.
//! 8. Seiko Epson Corporation, *RTC-4513 Real-Time Clock Module Datasheet and
//!    Application Manual* (3-wire 4-bit serial interface, 32.768 kHz crystal,
//!    registers `$0–$F`, `30ADJ`, `HOLD`, `CAL/HW`, `STOP`, `RESET`, `24/12`,
//!    `RATE`, `DUTY`, `MASK`, `WRAP`, `LOST`).
//! 9. [SNESdev Wiki](https://snes.nesdev.org/wiki/SNESdev_Wiki) and
//!    [Snes Central PCB survey](https://snescentral.com/pcblisting.php)
//!    (`SHVC-1N0N-01/-10`, `SNSP-1N0N-10`, `SHVC-LN3B-01`, `SHVC-BDH3B-01`,
//!    `SHVC-LDH3C-01`, `SHVC-2E3M-01`, `SHVC-LJ3R-01`).
//! 10. TopEmu sibling Stage 1 specs: `crates/top-cart/src/snes/mod.rs` (#859),
//!     `crates/top-core/src/snes/cart.rs` (#859),
//!     `crates/top-core/src/snes/sys.rs` (#865), and
//!     `crates/top-core/src/snes/board.rs` (#778).
//!
//! ## Clean-room provenance
//!
//! Authored in Stage 1 by `gemini-4-neon` from pinned source inspection of
//! Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`), ares
//! (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), bsnes v115
//! (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`), MAME 0.289 (`mame0289`), and
//! FXPAK v1.12.0 (`d3cf84be83c8353834f438026cb94dedb7be019c`), cross-checked
//! against Fullsnes, Seiko Epson RTC-4513 documentation, and Snes Central PCB
//! records. No Nintendo or Catapult XBAND vendor source was opened, no snes9x
//! source code was read (snes9x compatibility tweaks are excluded per D1),
//! and no copyrighted ROM or firmware bytes were included. Per
//! `docs/process/CLEAN-ROOM.md` and `#915`, the Stage 1 author
//! (`gemini-4-neon`) may **not** implement `#930` (`X5-SNES-MISC`).
//!
//! ## Fixture list
//!
//! Project-authored test ROMs and deterministic core harness fixtures required
//! for `#930` (`X5-SNES-MISC`), each with exact observable outputs:
//!
//! - **`sdd1-banking-and-mirror`**: Synthetic 6 MiB S-DD1 ROM with unique
//!   bank tags in every 1 MiB slice and 8 KiB SRAM (`SHVC-LN3B-01` profile).
//!   Verify power-on `$4804–$4807 = 0,1,2,3`, switch each `$C0/$D0/$E0/$F0`
//!   window across banks `0..5` and check readback, toggle `$4805.7` and
//!   observe `$20:8000` mirror `$00:8000`, toggle `$4807.7` and observe
//!   `$A0:8000` mirror `$80:8000`, and verify SRAM aliasing across
//!   `$00:6000`, `$80:6000`, and `$70:0000`.
//! - **`sdd1-decomp-all-modes`**: Synthetic S-DD1 ROM containing project-
//!   authored compressed streams for all four bitplane modes (`00` 2bpp,
//!   `01` 8bpp, `10` 4bpp, `11` raw 8-plane) and all four context selectors
//!   (`00`–`30`), including both short transfers (e.g. 64 bytes) and a
//!   full 65,536-byte (`DAS = $0000`) fixed-address DMA transfer on channels
//!   0 and 7. Verify decompressed bytes match the golden plaintext byte-for-
//!   byte, `$4801` bit clears on completion while `$4800` stays set, a second
//!   transfer re-initializes cleanly without reprogramming `$4800`, and a
//!   mid-DMA savestate round-trip produces identical trailing bytes.
//! - **`spc7110-decomp-modes-and-seek`**: Synthetic 1 MiB PRG + 1 MiB Data ROM
//!   with directory table entries for modes `0` (1bpp), `1` (2bpp), `2` (4bpp),
//!   and `3` (invalid), containing known project-authored test patterns.
//!   Verify directory latching on `$4804` write, trigger on `$4806` write,
//!   exact planar tile bytes via both `$4800` and linear DMA from `$50:0000`,
//!   `$4809–$480A` decrement and wrap across `0 -> $FFFF` without halting,
//!   initial row seek (`$480B.1 = 1` with `$4805–$4806`), row stride
//!   (`$480B.0 = 1` with `$4807 = 2`), mode `3` no-op leaving `$480C.7 = 0`
//!   and `$4800` returning `$00`, and mid-tile savestate round-trip.
//! - **`spc7110-dataport-and-banking`**: Synthetic SPC7110 ROM exercising all
//!   `$4818` flag combinations: step 1 vs `$4816–$4817`, unsigned vs signed
//!   step (`$4818.2`), offset disabled vs unsigned/signed offset (`$4818.1`,
//!   `$4818.3`), incrementing base vs offset (`$4818.4`), and all four
//!   auto-add modes (`$4818[6:5] = 00/01/10/11` via `$4814`, `$4815`, and
//!   `$481A` read returning `$00`). Also verify `$4831–$4833` bank switches,
//!   `$4834` size-mask out-of-range reads returning `$00`, and `$4830.7`
//!   enabling/disabling 8 KiB SRAM.
//! - **`spc7110-alu-signed-unsigned-edge`**: Exercise `$4820–$482F` across
//!   unsigned and signed `16 × 16 -> 32` multiplies (explicitly setting
//!   non-zero `$4822–$4823` to verify upper 16 bits do NOT corrupt unsigned
//!   multiplication), unsigned and signed `32 ÷ 16` divisions with positive
//!   and negative operands, division by `0` returning quotient `0` and
//!   remainder `dividend & $FFFF`, signed overflow `$80000000 / -1` returning
//!   deterministic non-panicking `$80000000` / `$0000`, and `$482E` writes
//!   preserving `$4820–$482D`.
//! - **`obc1-oam-staging-and-rmw`**: Synthetic LoROM + OBC1 fixture testing
//!   both staging bases (`$7FF5.0 = 0 -> $7C00`, `1 -> $7800`), all 128
//!   indices (`$7FF6 = 0..127`), `$7FF0–$7FF3` writes matching direct SRAM
//!   reads, `$7FF4` 2-bit RMW across all 4 sub-shifts `0, 2, 4, 6` preserving
//!   the other 6 bits, `$7FF4` read returning the full unshifted byte,
//!   non-incrementing `$7FF6`, and `$7FF5–$7FF7` SRAM readback.
//! - **`srtc-protocol-and-calendar`**: Synthetic ExHiROM + S-RTC fixture
//!   verifying power-on `Read` state (`$2800` returns `$0F`, then 13 nibbles,
//!   then `$0F`), `$0E -> $00` 12-nibble write with automatic weekday
//!   computation (e.g. `2000-02-28` = Monday `1`, `1996-01-01` = Monday `1`),
//!   `$0E -> $04` reset to all zeroes, `$0D` re-entering `Read` from any
//!   state, `$0F` no-op, `$2800` returning `$00` outside `Read` state,
//!   `$2801` returning open bus, and leap-day rollover (`2000-02-28 23:59:59`
//!   -> `2000-02-29 00:00:00` Tuesday `2` -> `2000-03-01 00:00:00` Wednesday
//!   `3`; non-leap `1999-02-28` -> `1999-03-01`; century `2100-02-28` ->
//!   `2100-03-01`).
//! - **`rtc4513-protocol-controls-and-bcd`**: Synthetic SPC7110 + RTC-4513
//!   fixture verifying CE select/deselect (`$4840`), `$03` write / `$0C` read
//!   with modulo-16 register wrap (`$F -> $0`), `LOST` set on `FactoryCold`
//!   and cleared on `$1` write, `WRAP` set on 1 Hz tick and cleared on CE
//!   deselect, `HOLD` deferring a tick until release, `30ADJ` rounding down
//!   at `:29` and up at `:30`, `STOP` and `RESET` halting ticks, `CAL/HW = 0`
//!   preserving `$6..$C` as RAM across midnight, `12h` AM/PM rollover at
//!   `11:59:59 PM -> 12:00:00 AM` and `12:59:59 AM -> 01:00:00 AM`, `IRQ-F`
//!   acknowledge and `MASK`/`DUTY`/`RATE` (`1/64 s`, `1 s`, `1 min`, `1 h =
//!   3600 s`), leap year `00`/`96` vs non-leap `99`, and hardware-measured
//!   invalid-BCD carry transitions.
//! - **`rtc-lifecycle-determinism-and-persistence`**: Core-level harness
//!   covering BOTH RTC-4513 and S-RTC:
//!   1. `FactoryCold` vs `FixedEpoch` (`2000-01-01 00:00:00` Sat) boot seeds;
//!   2. Exact rational scheduler ticking across NTSC (`945/44 MHz`) and PAL
//!      (`21.281370 MHz`) for >10 emulated seconds with zero drift;
//!   3. Offline elapsed delta (`+86,400 s`, `+366 days` across leap Feb,
//!      `+10 years`, clamped negative delta `0`, and RTC-4513 `STOP`/`HOLD`/
//!      `CAL/HW = 0` power-off rules) resolved once at load;
//!   4. Dirty/generation confirmation: guest write sets `dirty` (gen `G`),
//!      second guest write bumps to `G + 1`, confirming stale `G` keeps
//!      `dirty == true`, confirming `G + 1` clears `dirty == false`;
//!   5. Hard reset preserves calendar time while resetting bus FSMs;
//!   6. Savestate round-trip + deterministic replay from recorded boot seed
//!      produces identical register read traces across repeated runs with
//!      zero host wall-clock access.

/// Miscellaneous non-CPU SNES cartridge enhancement chip kind (#915).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MiscChipKind {
    /// Nintendo S-DD1 decompression and MMC ASIC (`$4800–$4807`, DMA snoop).
    Sdd1 = 0,
    /// Seiko Epson SPC7110 decompression, Data ROM port, ALU, and banking ASIC
    /// (`$4800–$483F`, `$50`/`$58`), without RTC-4513.
    Spc7110 = 1,
    /// Seiko Epson SPC7110 paired with Epson RTC-4513 (`$4800–$4842`).
    Spc7110Rtc4513 = 2,
    /// Nintendo OBC1 OAM staging helper (`$6000–$7FFF`, registers `$7FF0–$7FF7`).
    Obc1 = 3,
    /// Sharp S-RTC calendar clock on `SHVC-LJ3R-01` (`$2800–$2801`).
    SharpRtc = 4,
}

/// Real-time clock silicon type governed by the deterministic RTC lifecycle
/// contract (notes 18–21).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum RtcChipKind {
    /// Seiko Epson RTC-4513 behind SPC7110 (`$4840–$4842`).
    EpsonRtc4513 = 0,
    /// Sharp S-RTC on `SHVC-LJ3R-01` (`$2800–$2801`).
    SharpSrtc = 1,
}

/// Deterministic cold-boot and session-load policy for SNES cartridge RTCs
/// (notes 19–21; zero host wall-clock access inside `top-core`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcBootPolicy {
    /// Uninitialized / fresh battery state (`LOST = 1` on RTC-4513; zeroed
    /// time registers on S-RTC).
    FactoryCold,
    /// Deterministic pre-initialized calendar at `2000-01-01 00:00:00`
    /// (Saturday, weekday `6`), sub-second phase `0`.
    FixedEpoch,
    /// Explicit persisted or replay-recorded RTC image plus a single
    /// host-resolved offline elapsed delta applied once at construction.
    ExplicitSeed {
        /// Canonical persisted RTC state record.
        record: RtcPersistRecord,
        /// Non-negative offline seconds elapsed since `record` was saved
        /// (`0` under frozen/replay/verify policies or clamped negative delta).
        offline_elapsed_secs: u64,
    },
}

/// Canonical, versioned persistent RTC payload exchanged with the host
/// persistence boundary (separate from battery SRAM; note 21).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcPersistRecord {
    /// Format version for append-only persistence compatibility.
    pub version: u8,
    /// Which RTC silicon produced this record.
    pub chip: RtcChipKind,
    /// Packed 4-bit register nibbles (`$0..$F` for RTC-4513; nibbles `0..12`
    /// plus 3 zero-padded nibbles for S-RTC).
    pub nibbles: [u8; 16],
    /// Sub-second crystal phase in `32,768 Hz` ticks (`0..32_768`).
    pub subsecond_ticks: u16,
}

/// Generation-tracked dirty state for confirmed RTC persistence writes
/// (note 21).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcDirtyState {
    /// Whether battery-backed RTC registers have unconfirmed guest mutations.
    pub dirty: bool,
    /// Monotonically increasing write generation bumped on every durable
    /// register mutation; host flush confirmation clears `dirty` only on an
    /// exact generation match.
    pub generation: u64,
}

/// Skeleton handle for the S-DD1 enhancement chip (implemented in `#930`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sdd1;

/// Skeleton handle for the SPC7110 enhancement chip (implemented in `#930`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Spc7110;

/// Skeleton handle for the Epson RTC-4513 calendar clock (implemented in `#930`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rtc4513;

/// Skeleton handle for the OBC1 sprite-staging chip (implemented in `#930`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Obc1;

/// Skeleton handle for the Sharp S-RTC calendar clock (implemented in `#930`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SharpRtc;
