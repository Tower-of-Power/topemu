// SPDX-License-Identifier: MPL-2.0
//! Ricoh 5A22 (S-CPU / S-CPU-A / S-CPU-B) and S-CPUN A (RF5A122) — SNES / Super Famicom CPU bus, DMA/HDMA, timers, math ALU and I/O.
//!
//! # Used in
//!
//! Super Nintendo Entertainment System (NTSC-U, PAL) and Super Famicom
//! (NTSC-J), across four documented main-CPU silicon steppings (`official`
//! \[7], `hw-measured` \[9]\[11], `consensus` \[1]\[2]\[3]):
//!
//! ```text
//! Stepping   Package / marking   RDNMI $4210[3:0]  Representative boards                Known DMA/HDMA quirks
//! S-CPU      5A22-01 (Rev 1)     1                 Early SHVC-CPU-01                    End-of-DMA/HDMA collision crash (§3.6);
//!                                                                                       WRAM refresh at H=530 (§2)
//! S-CPU-A    5A22-02 (Rev 2)     2                 Mid SHVC-CPU-01, SNS-CPU-GPM-01      Fixes Rev 1 crash; shifts refresh to ~538;
//!                                                                                       post-HDMA DMA failure after BBADx=$00
//!                                                                                       (INIDISP) (§3.6)
//! S-CPU-B    5A22-02 (Rev 2)     2                 SNS-CPU-GPM-02, SNS-CPU-RGB-01/02,   Fixes S-CPU-A BBADx=$00 DMA failure (§3.6);
//!                                                  SNS-CPU-APU-01                       default TopEmu baseline
//! S-CPUN A   RF5A122 (1-CHIP)    2                 SNS-CPU-1CHIP-01/02/03, SNN-CPU-01   Single-die CPU+PPU1+PPU2; free of Rev 1 and
//!                                                                                       S-CPU-A DMA/HDMA bugs (PPU diffs in #808)
//! ```
//!
//! **Critical revision identity rule:** `S-CPU-A`, `S-CPU-B`, and `S-CPUN A`
//! **all report version `2` in `RDNMI` (`$4210[3:0]`), yet differ in hardware
//! behaviour** (`hw-measured` \[9]\[11]). Named SNES board rows (epic #651
//! decision D4) therefore specify [`CpuStepping`] explicitly rather than
//! inferring it from the 4-bit version nibble alone.
//!
//! This module specifies the **Ricoh 5A22 / S-CPU motherboard wrapper** around
//! the WDC 65C816 core (`top-w65c816`): bus timing and `MEMSEL` `FastROM`,
//! WRAM and DRAM refresh stalls, General DMA and HDMA arbitration, hardware
//! multiply/divide ALU, internal H/V raster counters and NMI/IRQ generation,
//! controller serial ports and auto-joypad polling, external open bus (MDR),
//! and cold power-on / soft-reset state. S-PPU1/S-PPU2 belong to `top-sppu`
//! (#808), S-SMP/S-DSP to `top-spc700`/`top-sdsp` (#852), cartridge mappers to
//! #859, and console board rows / peripherals to #865.
//!
//! # Overview
//!
//! The 5A22 embeds a 65C816 core (`top-w65c816`) and connects it to two
//! external buses plus on-die peripherals (`official` \[7], `consensus`
//! \[1]\[2]\[3]\[4]):
//!
//! - **A-bus (24-bit address, 8-bit data):** reaches 128 KiB S-WRAM
//!   (`$7E0000–$7FFFFF`, with low 8 KiB mirrored in `$00–$3F,$80–$BF:$0000–$1FFF`),
//!   cartridge ROM/SRAM/coprocessors, and internal 5A22 I/O (`$4016–$4017`,
//!   `$4200–$421F`, `$4300–$437F`). Access cost is `6`, `8`, or `12` master
//!   clocks depending on address region and `MEMSEL` (`$420D`). Internal CPU
//!   cycles always take `6` master clocks.
//! - **B-bus (8-bit peripheral address `$2100–$21FF`, 8-bit data):** reaches
//!   S-PPU1/S-PPU2 (`$2100–$213F`), S-SMP APU I/O ports (`$2140–$217F`,
//!   4 ports mirrored every 4 bytes), the sequential WRAM access port
//!   (`$2180–$2183`), and cartridge B-bus extensions (MSU-1, SA-1, SGB). CPU
//!   B-bus accesses always take `6` master clocks.
//! - **DMA / HDMA unit:** 8 channels moving bytes directly between A-bus and
//!   B-bus at `8` master clocks per byte (`4` read + `4` write), stalling the
//!   65C816 core independently of WRAM DRAM refresh holds.
//! - **Math ALU:** unsigned `8×8 -> 16` multiplier (`8` CPU cycles) and
//!   unsigned `16÷8 -> 16q, 16r` divider (`16` CPU cycles).
//! - **Raster timing & interrupts:** 5A22-internal `H` and `V` counters
//!   clocked at master÷4 (separate from S-PPU2 dots!), generating `VBlank` NMI
//!   (`$4210`) and H/V Timer IRQ (`$4211`).
//! - **Controller I/O:** manual serial ports `$4016–$4017`, 8-bit GPIO
//!   `$4201`/`$4213` (bit 7 wired to PPU counter latch), and automatic `VBlank`
//!   controller polling into `$4218–$421F`.
//!
//! **Master clock domains and raster geometry** (epic #651 decision D3: two
//! independent time domains — S-CPU master clock vs APU `24,576,000 Hz`
//! domain — with exact rational conversion; `official` \[7], `consensus`
//! \[1]\[2]\[3]):
//!
//! ```text
//! Parameter                        NTSC (NTSC-U / NTSC-J)             PAL
//! Master crystal (exact rational)  6 * 315/88 MHz = 21,477,272.72 Hz  4.8 * 4,433,618.75 = 21,281,370 Hz
//! Mesen2 integer master rate [1]   21,477,270 Hz                      21,281,370 Hz
//! Standard scanline length         1,364 master clocks (340 PPU dots) 1,364 master clocks (340 PPU dots)
//! Special scanline length          1,360 clocks on line 240, odd      1,368 clocks on line 311, odd
//!                                  non-interlace field (short line)   interlace field (long line; U-1511)
//! Scanlines per field              262 (non-interlace / odd int.)     312 (non-interlace / odd int.)
//!                                  263 (even interlace field)         313 (even interlace field)
//! Visible scanlines (vdisp)        224 (239 when SETINI overscan=1)   224 (239 when SETINI overscan=1)
//! NMI / VBlank start scanline      225 (240 in overscan)              225 (240 in overscan)
//! WRAM refresh stall               40 master clocks / scanline        40 master clocks / scanline
//! CPU cycle speeds (master clocks) 6 (3.58 MHz), 8 (2.68 MHz), 12 (1.79 MHz)
//! DMA / HDMA transfer rate         8 master clocks / byte (2.68 MB/s)
//! ```
//!
//! **Evidence tags.** Confidence levels follow `docs/process/CLEAN-ROOM.md`
//! \[12]: `hw-measured`, `official`, `consensus` (Mesen2 \[1], ares \[2],
//! bsnes v115 \[3], MAME \[4] agree), `single-source (<name>)` (divergences
//! adopt Mesen2 \[1] per D1), and `unknown` ([U-1504]..[U-1512]). `snes9x`
//! \[5] is a comparison reference; its compatibility tweaks are excluded.
//!
//! # Register / port map
//!
//! ## 1. 24-bit A-bus memory & access-speed map
//!
//! Mirrors apply across banks `$00–$3F` and `$80–$BF` for low pages
//! `$0000–$7FFF` (`official` \[7], `consensus` \[1]\[2]\[3]):
//!
//! ```text
//! Banks        Pages         Speed (MEMSEL=0)  Speed (MEMSEL=1)  Mapping / owner
//! $00–$3F      $0000–$1FFF   8                 8                 Low 8 KiB S-WRAM mirror ($7E:0000–$7E:1FFF)
//!              $2000–$20FF   6                 6                 Open bus (cartridge/MSU-1 B-adjacent expansion)
//!              $2100–$21FF   6                 6                 B-bus: PPU ($2100–$213F), APU ($2140–$217F),
//!                                                                WRAM port ($2180–$2183), cart B-bus ($2184–$21FF)
//!              $2200–$3FFF   6                 6                 Open bus / cartridge expansion (e.g. SA-1)
//!              $4000–$41FF   12                12                Joypad serial ports ($4016–$4017); rest open bus
//!              $4200–$43FF   6                 6                 5A22 CPU MMIO ($4200–$421F) & DMA ($4300–$437F)
//!              $4400–$5FFF   6                 6                 Open bus / cartridge expansion
//!              $6000–$7FFF   8                 8                 Cartridge expansion / SRAM / open bus
//!              $8000–$FFFF   8                 8                 Cartridge ROM (always SlowROM in banks $00–$3F)
//! $40–$7D      $0000–$FFFF   8                 8                 Cartridge ROM / SRAM (always SlowROM)
//! $7E–$7F      $0000–$FFFF   8                 8                 128 KiB S-WRAM ($7E:0000–$7F:FFFF)
//! $80–$BF      $0000–$7FFF   same as $00–$3F   same as $00–$3F   System area mirror (WRAM/B-bus/5A22/cart)
//!              $8000–$FFFF   8                 6 (FastROM!)      Cartridge ROM (accelerated when MEMSEL.0 = 1)
//! $C0–$FF      $0000–$FFFF   8                 6 (FastROM!)      Cartridge ROM (accelerated when MEMSEL.0 = 1)
//! ```
//!
//! ## 2. 5A22 CPU MMIO registers (`$2180–$2183`, `$4016–$4017`, `$4200–$421F`)
//!
//! Column `Power` = deterministic power-on value (hardware-random fields
//! marked `*`, see §8); `Reset` = soft-reset value (`=` means preserved across
//! `/RESET`); `Open` = bits returning external MDR open bus on read.
//!
//! ```text
//! Addr    Name      Acc  Power   Reset   Open   Bit fields (MSB .. LSB) / semantics
//! $2180   WMDATA    R/W  RAM*    =       —      Read/write S-WRAM at WMADD; post-increments WMADD (17-bit wrap)
//! $2181   WMADDL    W    $00*    =       full   WRAM address bits [7:0]
//! $2182   WMADDM    W    $00*    =       full   WRAM address bits [15:8]
//! $2183   WMADDH    W    $00*    =       full   WRAM address bit [16] (bit 0 only)
//! $4016   JOYSER0   R/W  $00     $00     7..2   W: bit 0 = CPU OUT0 latch (strobes both ports, ORed w/ auto-poll)
//!                                               R: bits 7..2 = MDR[7:2]; bit 1 = P1 D1; bit 0 = P1 D0 (clocks P1)
//! $4017   JOYSER1   R    $1C     $1C     7..5   W: ignored. R: bits 7..5 = MDR[7:5]; bits 4..2 = 111 (tied GND!);
//!                                               bit 1 = P2 D1; bit 0 = P2 D0 (clocks P2)
//! $4200   NMITIMEN  W    $00     $00     full   7:NMI_EN  6:-  5:VIRQ_EN  4:HIRQ_EN  3..1:-  0:AUTO_JOY_EN
//! $4201   WRIO      W    $FF     =       full   7..0: Programmable I/O out-port (bit 7 1->0 latches PPU H/V!)
//! $4202   WRMPYA    W    $FF     =       full   7..0: Multiplicand A (unsigned 8-bit)
//! $4203   WRMPYB    W    $FF*    =       full   7..0: Multiplier B; writing clears RDMPY & starts 8-cycle multiply
//! $4204   WRDIVL    W    $FF     =       full   7..0: Dividend low byte [7:0]
//! $4205   WRDIVH    W    $FF     =       full   7..0: Dividend high byte [15:8]
//! $4206   WRDIVB    W    $FF*    =       full   7..0: Divisor; writing copies WRDIV->RDMPY & starts 16-cycle div
//! $4207   HTIMEL    W    $FF     =       full   7..0: H-IRQ timer target bits [7:0]
//! $4208   HTIMEH    W    $01     =       full   0: H-IRQ timer target bit [8] (9-bit target 0..511)
//! $4209   VTIMEL    W    $FF     =       full   7..0: V-IRQ timer target bits [7:0]
//! $420A   VTIMEH    W    $01     =       full   0: V-IRQ timer target bit [8] (9-bit target 0..511)
//! $420B   MDMAEN    W    $00     $00     full   7..0: General DMA channel enable bitmask (ch 7..0)
//! $420C   HDMAEN    W    $00     $00     full   7..0: HBlank DMA channel enable bitmask (ch 7..0)
//! $420D   MEMSEL    W    $00     $00     full   0: FastROM enable (0 = 8 clocks, 1 = 6 clocks in $80-$FF ROM)
//! $420E–  (unused)  —    —       —       full   Unmapped hole (reads return open bus, writes ignored)
//! $420F
//! $4210   RDNMI     R    $02/$01 $02/$01 6..4   7:NMI_FLAG (read-clears after H=6 hold); 6..4:MDR; 3..0:CPU_VER
//! $4211   TIMEUP    R    $00     $00     6..0   7:IRQ_FLAG (read-clears after 4-clk hold); 6..0:MDR
//! $4212   HVBJOY    R    $00     $00     5..1   7:VBLANK  6:HBLANK  5..1:MDR[5:1]  0:AUTO_JOY_BUSY
//! $4213   RDIO      R    $FF     =       —      7..0: Programmable I/O in-port (reflects WRIO & external pulls)
//! $4214   RDDIVL    R    $00*    =       —      7..0: Division quotient [7:0] (or shifted mul operand)
//! $4215   RDDIVH    R    $00*    =       —      7..0: Division quotient [15:8]
//! $4216   RDMPYL    R    $00*    =       —      7..0: Multiplication product [7:0] / division remainder [7:0]
//! $4217   RDMPYH    R    $00*    =       —      7..0: Multiplication product [15:8] / division remainder [15:8]
//! $4218–  JOY1L/H.. R    $00*    =       —      Auto-joypad 16-bit shift results: JOY1($4218-9), JOY2($421A-B),
//! $421F   JOY4L/H                               JOY3($421C-D), JOY4($421E-F) (low byte even, high byte odd)
//! ```
//!
//! ## 3. DMA / HDMA channel registers (`$4300–$437F`, channels `x = 0..=7`)
//!
//! Base address for channel `x` is `$4300 + (x << 4)`. All writable registers
//! power on to `$FF` and are **preserved across soft reset** (`official` \[7],
//! `consensus` \[1]\[2]\[3]; holes `$43xC–$43xE` return open bus):
//!
//! ```text
//! Offset  Addr     Name   Acc  Power  Reset  Bit fields (MSB .. LSB) / semantics
//! +$0     $43x0    DMAPx  R/W  $FF    =      7:DIR (0=A->B, 1=B->A)  6:HDMA_IND (0=direct, 1=indirect)
//!                                            5:UNUSED (R/W latch)  4:DEC (0=inc, 1=dec)  3:FIXED (1=no step)
//!                                            2..0:TRANSFER_MODE (0..7, see §3.1)
//! +$1     $43x1    BBADx  R/W  $FF    =      7..0: B-bus target register offset ($2100 | BBADx)
//! +$2     $43x2    A1TxL  R/W  $FF    =      7..0: A-bus address / HDMA table start [7:0]
//! +$3     $43x3    A1TxH  R/W  $FF    =      7..0: A-bus address / HDMA table start [15:8]
//! +$4     $43x4    A1Bx   R/W  $FF    =      7..0: A-bus bank / HDMA table bank [23:16] (never incremented!)
//! +$5     $43x5    DASxL  R/W  $FF    =      7..0: GPDMA byte count [7:0] ($0000=65536) / HDMA indirect addr [7:0]
//! +$6     $43x6    DASxH  R/W  $FF    =      7..0: GPDMA byte count [15:8] / HDMA indirect addr [15:8]
//! +$7     $43x7    DASBx  R/W  $FF    =      7..0: HDMA indirect data bank [23:16]
//! +$8     $43x8    A2AxL  R/W  $FF    =      7..0: HDMA current table pointer [7:0]
//! +$9     $43x9    A2AxH  R/W  $FF    =      7..0: HDMA current table pointer [15:8]
//! +$A     $43xA    NTRLx  R/W  $FF    =      7:REPEAT  6..0:LINE_COUNT (0 terminates channel for current frame)
//! +$B     $43xB    UNx    R/W  $FF    =      7..0: Unused general-purpose R/W storage byte (mirrored at +$F!)
//! +$C–$E  $43xC–E  —      —    —      —      Unmapped open bus (reads return MDR, writes ignored)
//! +$F     $43xF    UNx    R/W  $FF    =      Mirror of $43xB (same physical 8-bit latch)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. 5A22 bus timing and `MEMSEL` (`$420D`) `FastROM`
//!
//! 1. **Internal cycles (`VDA = 0, VPA = 0`):** Every internal CPU cycle
//!    always takes exactly **`6` master clocks** (`~3.58 MHz` NTSC),
//!    regardless of `MEMSEL` or the last accessed address (`official` \[7],
//!    `consensus` \[1]\[2]\[3] `SnesCpu.cpp:91–97`, `ares/sfc/cpu/memory.cpp:1–6`).
//! 2. **External access speeds (`6`, `8`, or `12` master clocks):** Driven
//!    purely by address region (Register map §1) and `MEMSEL.0` (`$420D`):
//!    - **`6` clocks (Fast):** `$00–$3F,$80–$BF:$2000–$3FFF` and `$4200–$5FFF`;
//!      plus `$80–$BF:$8000–$FFFF` and `$C0–$FF:$0000–$FFFF` when `MEMSEL.0 = 1`.
//!    - **`8` clocks (Slow):** S-WRAM (`$7E–$7F`, `$00–$3F,$80–$BF:$0000–$1FFF`),
//!      `$00–$3F,$80–$BF:$6000–$7FFF`, `$00–$3F:$8000–$FFFF`, `$40–$7D:$0000–$FFFF`;
//!      plus `$80–$BF:$8000–$FFFF` and `$C0–$FF:$0000–$FFFF` when `MEMSEL.0 = 0`.
//!    - **`12` clocks (Extra-slow):** `$00–$3F,$80–$BF:$4000–$41FF` (joypad
//!      serial I/O region).
//!
//!    (`official` \[7], `consensus` \[1]\[2]\[3] `SnesMemoryManager.cpp:89–128`,
//!    `ares/sfc/cpu/memory.cpp:29–41`.)
//! 3. **Intra-cycle read/write strobe split:** On a CPU **read** of speed `S`
//!    (`6`, `8`, or `12`), the 5A22 advances `S - 4` master clocks (`2`, `4`,
//!    or `8`), samples the target device/bus, and then advances the remaining
//!    `4` master clocks. On a CPU **write** of speed `S`, the 5A22 advances
//!    all `S` master clocks and commits the write at the end of the cycle
//!    (`consensus` \[1]\[2]\[3] `SnesMemoryManager.cpp:230–252,300–311,365–385`,
//!    `ares/sfc/cpu/memory.cpp:8–27`).
//!
//! ## 2. WRAM DRAM refresh stall (separate from DMA)
//!
//! 1. **Purpose and duration:** S-WRAM is dynamic RAM requiring refresh once
//!    every scanline. The 5A22 stalls the CPU (and any active DMA/HDMA!) for
//!    exactly **`40` master clocks** (`10` PPU dots) per scanline (`official`
//!    \[7], `hw-measured` \[9], `consensus` \[1]\[2]\[3]). On a logic analyzer,
//!    the physical refresh pin pulses five `8`-clock bursts in a `5`-high /
//!    `3`-low pattern (`ares` approximates `6+2` × 5; Mesen2 runs a single
//!    contiguous `40`-clock stall; [U-1504]).
//! 2. **Exact scanline position by CPU revision:**
//!    - **CPU Rev 1 (`S-CPU`, `5A22-01`):** triggers at `hClock = 530` on
//!      every scanline (`consensus` \[2]\[3] `ares/sfc/cpu/cpu.cpp:108`,
//!      `timing.cpp:63`; Mesen2 models Rev 2 only).
//!    - **CPU Rev 2 (`S-CPU-A`, `S-CPU-B`, `S-CPUN A`):** triggers at
//!      `hClock = 538 - (masterClock & 7)` (recomputed at scanline start,
//!      equivalent to `530 + 8 - dmaCounter()` in ares, spanning `531..=538`
//!      depending on the 8-clock phase at `hClock = 0`) (`consensus` \[1]\[2]\[3]
//!      `SnesMemoryManager.cpp:83,218`, `ares/sfc/cpu/timing.cpp:63`).
//! 3. **Independence from DMA holds:** WRAM refresh is an independent stall
//!    triggered by the scanline master-clock counter, NOT a DMA channel. It
//!    pauses both CPU execution and active DMA/HDMA bursts (see §3.5).
//!    Whether the 5A22 multiply/divide ALU advances during the 40-clock
//!    refresh stall is a Mesen2-vs-ares divergence tracked in [U-1504] and
//!    [U-1508].
//!
//! ## 3. DMA and HDMA controller
//!
//! ### 3.1 General DMA (`MDMAEN` `$420B`)
//!
//! 1. **Start latency and 8-clock alignment:** Writing a non-zero bitmask to
//!    `$420B` arms the corresponding channels (`DmaActive = true`) and holds
//!    the trigger for **1 full CPU cycle** (`_dmaStartDelay` / `dmaActive`
//!    latch) before halting the CPU (`consensus` \[1]\[2]\[3]
//!    `SnesDmaController.cpp:316–322,354–364`, `ares/sfc/cpu/timing.cpp:105–137`).
//!    Once halted:
//!    - **Start sync:** wait `2..=8` master clocks (`8 - (masterClock & 7)`)
//!      to align to a whole multiple of `8` master clocks since reset.
//!    - **Global DMA overhead:** `8` master clocks (paid once per `MDMAEN`
//!      batch).
//!    - **Per-channel overhead:** `8` master clocks for each active channel.
//!    - **Per-byte transfer:** `8` master clocks (`4` clocks read + `4` clocks
//!      write).
//!    - **End sync:** wait `2..=cpu_speed` master clocks
//!      (`cpu_speed - (total_dma_clocks % cpu_speed)`) to re-align to the
//!      paused CPU cycle's speed (`6`, `8`, or `12`) before resuming the CPU.
//!
//!    (`official` \[7], `consensus` \[1]\[2]\[3].)
//! 2. **Channel priority:** Active channels execute strictly in ascending
//!    order **`0 -> 1 -> 2 -> 3 -> 4 -> 5 -> 6 -> 7`** (`official` \[7],
//!    `consensus` \[1]\[2]\[3]).
//! 3. **Transfer modes (`DMAPx[2:0]`):** Controls the repeating 4-byte B-bus
//!    offset pattern added to `BBADx` (wrapping 8-bit within `$2100–$21FF`)
//!    and the HDMA unit length (`1`, `2`, or `4` bytes) (`official` \[7],
//!    `consensus` \[1]\[2]\[3]):
//!
//!    ```text
//!    Mode  HDMA bytes  B-bus offset sequence (mod 4)    Typical use
//!    0     1           +0                               1 reg, write once (e.g. $2100 INIDISP, $2180 WMDATA)
//!    1     2           +0, +1                           2 regs, write once (e.g. $2118/$2119 VRAM)
//!    2     2           +0, +0                           1 reg, write twice (e.g. $210D BG1HOFS, $2122 CGDATA)
//!    3     4           +0, +0, +1, +1                   2 regs, write twice each (e.g. BG scroll pair)
//!    4     4           +0, +1, +2, +3                   4 regs, write once each (e.g. window regs $2126–$2129)
//!    5     4           +0, +1, +0, +1                   2 regs, write twice alternating (undocumented)
//!    6     2           +0, +0                           Same as mode 2 (undocumented)
//!    7     4           +0, +0, +1, +1                   Same as mode 3 (undocumented)
//!    ```
//!
//! 4. **Address stepping & zero-length transfers:**
//!    - When `DMAPx.3` (`FIXED`) is `0`, `A1Tx` (`$43x2–$43x3`) increments
//!      (`+1` if `DMAPx.4 == 0`) or decrements (`-1` if `DMAPx.4 == 1`) after
//!      each byte, wrapping at 16 bits inside bank `A1Bx` (**`A1Bx` is NEVER
//!      incremented or decremented**). When `FIXED = 1`, `A1Tx` does not
//!      change.
//!    - `DASx` (`$43x5–$43x6`) decrements after each byte and stops when it
//!      reaches `0`. Consequently, **`DASx == $0000` transfers `65,536` bytes**
//!      (`$10000`, `524,288` master clocks of data!) (`official` \[7],
//!      `consensus` \[1]\[2]\[3]).
//! 5. **Post-DMA `irqLock`:** On the CPU cycle immediately following DMA or
//!    HDMA completion, `irqLock` suppresses NMI/IRQ edge dispatch for one
//!    cycle (`consensus` \[1]\[2]\[3] `SnesCpu.cpp:122–128`, `SnesCpu.Shared.h:335–355`,
//!    `ares/sfc/cpu/dma.cpp:20,31,39`). A CPU asleep in `WAI` keeps running
//!    idle cycles, so the lock ends there too and an NMI after the transfer
//!    still wakes it (`consensus` \[1]\[2]). `TopEmu` keeps no idle cycles in
//!    `WAI`. It ends the lock on the first master edge after the release, up to
//!    five clocks before the end of that idle cycle.
//!
//! ### 3.2 A-bus restrictions and WRAM↔WRAM through `$2180`
//!
//! 1. **A-bus cannot access B-bus or DMA registers:** During any DMA or HDMA
//!    access, A-bus reads from `$00–$3F,$80–$BF:$2100–$21FF`, `$420B`,
//!    `$420C`, or `$4300–$437F` are blocked (writes are ignored).
//!    - **Divergence (`U-1506`):** Mesen2 (`SnesMemoryManager.cpp:259–269,318–331`)
//!      returns external open bus (`_openBus`) on blocked A-bus reads and only
//!      blocks `$2100–$21FF`, `$420B`, `$420C`, and `$4300–$437F` (allowing
//!      `$4016/$4017` and non-DMA `$42xx`). `ares` (`dma.cpp:54–65`) blocks
//!      all of `$2100–$21FF`, `$4000–$41FF`, `$4200–$421F`, and `$4300–$437F`,
//!      and returns `$00`. **Provisional contract:** Mesen2 (`single-source
//!      (Mesen2)`), tracked in [U-1506].
//! 2. **WRAM → `$2180` (A→B where A is S-WRAM and B is `$2180`):** S-WRAM sits
//!    on a single physical memory bus and cannot simultaneously source A-bus
//!    and sink B-bus `$2180` (`WMDATA`). When `addressB == $2180` and
//!    `addressA` decodes to S-WRAM (`$7E–$7F:*` or `$00–$3F,$80–$BF:$0000–$1FFF`):
//!    - No write to `$2180` occurs and `WMADD` does **not** increment.
//!    - `8` master clocks are still consumed per byte, and `A1Tx`/`DASx`
//!      still step normally (`official` \[7], `consensus` \[1]\[2]\[3]
//!      `SnesDmaController.cpp:64–73`, `ares/sfc/cpu/dma.cpp:91–97`).
//! 3. **`$2180` → WRAM (B→A where A is S-WRAM and B is `$2180`):**
//!    - No read from `$2180` occurs (`WMADD` does **not** increment), `8`
//!      master clocks are consumed, and a write to S-WRAM at `addressA` DOES
//!      occur with invalid bus data!
//!    - **Divergence (`U-1506`):** Mesen2 (`SnesDmaController.cpp:54–63`)
//!      writes `$FF` to WRAM (`_memoryManager->WriteDma(addressBusA, 0xFF, true)`),
//!      whereas `ares` (`dma.cpp:68,101`) writes `$00`. **Provisional
//!      contract:** Mesen2 (`$FF`, `single-source (Mesen2)`), tracked in
//!      [U-1506].
//!
//! ### 3.3 HDMA initialization (`V = 0`) and per-line transfers (`HDMAEN` `$420C`)
//!
//! 1. **Frame initialization (`V = 0`):** Triggers once per frame on scanline
//!    `0` at `hClock = 12 + (masterClock & 7)` on Rev 2 (`consensus`
//!    \[1]\[2]\[3] `SnesMemoryManager.cpp:221`, `ares/sfc/cpu/timing.cpp:57`),
//!    or `12 + 8 - (masterClock & 7)` on Rev 1 (`ares/sfc/cpu/timing.cpp:57`;
//!    [U-1507]):
//!    - Clears `HdmaFinished = false` and `DoTransfer = false` for all 8
//!      channels unconditionally (required for *Aladdin* and *Super Ghouls 'n
//!      Ghosts*). If `HDMAEN == $00`, stops immediately with `0` stall clocks.
//!    - If `HDMAEN != $00`: runs start-sync (unless already inside GPDMA),
//!      charges **`8` master clocks** base overhead, sets `DoTransfer = true`
//!      on all 8 channels ([U-1507]), and for each enabled channel `0..=7`:
//!      1. Copies `A1Tx -> A2Ax` (`SrcAddress -> HdmaTableAddress`) and clears
//!         `DmaActive = false` (cancelling any same-channel GPDMA!).
//!      2. Reads 1 byte from `A1Bx:A2Ax++` into `NTRLx` (`$43xA`, `8` master
//!         clocks). If `NTRLx == 0`, sets `HdmaFinished = true`.
//!      3. If indirect mode (`DMAPx.6 == 1`): loads `DASx` from `A1Bx:A2Ax`:
//!         - Normal (`NTRLx != 0`): reads 2 bytes (`16` master clocks: low
//!           byte, then high byte).
//!         - Terminated (`NTRLx == 0`): reads 1 byte (`8` master clocks) into
//!           the high byte of `DASx` and sets low byte to `$00` (Mesen2 always
//!           when `NTRLx == 0` at init; ares checks `hdmaCompleted && hdmaFinished()`
//!           i.e. last active channel — tracked in [U-1507]).
//!    - Runs end-sync back to CPU clock (unless returning to GPDMA).
//!    - **Summary HDMA init cost** (excluding start/end sync): `8` base +
//!      `8` per direct channel (`16` per active indirect channel, `8` extra
//!      for direct/terminated indirect) — i.e., `18`–`24+` clocks including
//!      alignment (`official` \[7], `consensus` \[1]\[2]\[3]).
//! 2. **Per-line HDMA transfer (`0 <= V < vdisp`, `hClock = 1104` / dot 276):**
//!    Triggered on every visible scanline (`0..=223`, or `0..=238` in overscan)
//!    at `hClock = 1104` (`consensus` \[1]\[2]\[3] `SnesMemoryManager.cpp:203`,
//!    `ares/sfc/cpu/timing.cpp:69`). Note: Mesen2 enters whenever `HDMAEN != 0`
//!    (`SnesDmaController.cpp:211`), whereas ares enters only while
//!    `hdmaActive()` (`timing.cpp:41`, [U-1507]):
//!    - Runs start-sync (unless inside GPDMA) and charges **`8` master clocks**
//!      base overhead.
//!    - **Phase 1 — Data transfers (channels `0..=7`):** for each channel with
//!      `HDMAEN` bit set, clears `DmaActive = false`. If `!HdmaFinished` and
//!      `DoTransfer`, transfers `1`, `2`, or `4` bytes (by `DMAPx[2:0]`, `8`
//!      clocks/byte) from `A1Bx:A2Ax++` (direct) or `DASBx:DASx++` (indirect)
//!      to `$2100 | (BBADx + offset)`.
//!    - **Phase 2 — Line-counter advance & reload (channels `0..=7`):** for
//!      each enabled, unfinished channel:
//!      1. Decrements `NTRLx` (`$43xA`) by 1; sets `DoTransfer = (NTRLx & $80) != 0`.
//!      2. Always performs an **`8`-clock** read of the next byte at
//!         `A1Bx:A2Ax` (discarded if `(NTRLx & $7F) != 0`).
//!      3. If `(NTRLx & $7F) == 0`: latches the read byte into `NTRLx`,
//!         increments `A2Ax`; if indirect mode (`DMAPx.6 == 1`):
//!         - **Last-active-channel `NTRL == 0` oddity:** if `NTRLx == 0` AND
//!           no higher-numbered channel is still enabled and unfinished, reads
//!           only **1 byte (`8` clocks)** into `DASxH` and sets `DASxL = $00`
//!           (incrementing `A2Ax` by 1 instead of 2; `consensus` \[1]\[2]\[3],
//!           `SnesDmaController.cpp:271–278`, `ares/sfc/cpu/dma.cpp:154–159`,
//!           [U-1507]).
//!         - Otherwise reads **2 bytes (`16` clocks)** into `DASxL` then `DASxH`.
//!
//!         If `NTRLx == 0`, sets `HdmaFinished = true` (does NOT clear
//!         `$420C` bit, so the channel restarts automatically next frame).
//!         Sets `DoTransfer = true`.
//!    - Runs end-sync back to CPU clock (unless returning to GPDMA).
//!
//! ### 3.4 Interruption of general DMA by HDMA (same-channel & cross-channel)
//!
//! HDMA has strictly higher priority than GPDMA (`official` \[7], `consensus`
//! \[1]\[2]\[3]). If HDMA init (`V = 0, H ≈ 12`) or per-line HDMA (`V < vdisp,
//! H = 1104`) becomes due while GPDMA is running:
//!
//! - The controller preempts GPDMA cleanly on the next 8-clock boundary
//!   between GPDMA bytes without repeating `SyncStartDma`/`SyncEndDma`.
//! - **Same-channel interruption:** any channel whose bit is set in `HDMAEN`
//!   (`$420C`) has its `DmaActive` flag cleared by HDMA init or HDMA transfer,
//!   **permanently aborting** that channel's remaining GPDMA transfer! Its
//!   `A1Tx` stops at the interrupted address, `DASx` holds the remaining byte
//!   count (or is overwritten by HDMA's indirect pointer if `DMAPx.6 = 1`),
//!   and the channel does not resume GPDMA afterward (`consensus` \[1]\[2]\[3]
//!   `SnesDmaController.cpp:138,233`, `ares/sfc/cpu/dma.cpp:140,166`).
//! - **Different-channel interruption:** GPDMA channels NOT enabled in
//!   `HDMAEN` retain `DmaActive = true` and resume transferring their
//!   remaining bytes immediately after HDMA finishes (`consensus` \[1]\[2]\[3]).
//!
//! ### 3.5 Overlap with WRAM refresh
//!
//! Because WRAM refresh fires directly from the master-clock scanline event
//! (`hClock == dramRefreshPosition`), a GPDMA or HDMA burst that spans
//! `hClock ≈ 538` (Rev 2) or `530` (Rev 1) is **immediately paused for `40`
//! master clocks** (`consensus` \[1]\[2]\[3] `SnesMemoryManager.cpp:198–209`,
//! `ares/sfc/cpu/timing.cpp:21–29`). Because `40` is an exact multiple of `8`,
//! the 8-clock DMA phase is preserved across the refresh stall, while total
//! wall-clock DMA duration increases by `40` master clocks per scanline
//! crossed ([U-1506]).
//!
//! ### 3.6 Revision-specific DMA/HDMA hardware failures
//!
//! 1. **CPU Rev 1 (`S-CPU`, `5A22-01`, `RDNMI` version `1`) — end-of-DMA
//!    collision crash:** On early Rev 1 silicon, if a general-purpose DMA
//!    transfer finishes at the exact boundary when an HDMA init or transfer
//!    begins, an internal arbitration race can lock up / crash the 5A22 CPU
//!    or drop HDMA (`official` Nintendo manual Book I Ch. 25 \[7],
//!    `hw-measured` community test reports \[9]\[11]). Neither Mesen2 \[1] nor
//!    ares \[2] simulates the crash latch itself (ares models Rev 1's `H=530`
//!    refresh and `hdmaSetupPosition` timing only). Exact gate-level trigger
//!    conditions are tracked in [U-1505].
//! 2. **S-CPU-A (`5A22-02`, `RDNMI` version `2`) — DMA failure after HDMA
//!    involving `INIDISP` (`BBADx = $00`):** Fixed the Rev 1 collision crash,
//!    but introduced a silicon flaw where if an HDMA channel recently wrote to
//!    B-bus address `$00` (`BBADx = $00`, i.e. `$2100` `INIDISP`), a
//!    subsequent CPU-initiated general-purpose DMA can silently **fail** (0
//!    bytes transferred and `DASx` left unchanged) (`hw-measured` `SNESdev` /
//!    undisbeliever hardware testing \[9]\[11], [U-1505]).
//!    - Standard software workaround: use a 2-register write-once HDMA
//!      (`DMAPx = $01`) targeting `BBADx = $FF` (writing a dummy byte to
//!      `$21FF` followed by the identical byte to `$2100` `INIDISP`), which
//!      avoids `BBADx = $00` AND mitigates the separate 3-chip PPU mid-scanline
//!      `INIDISP` early-read glitch (`hw-measured` \[9]\[11]).
//! 3. **S-CPU-B (`5A22-02`, `RDNMI` version `2`) and S-CPUN A (`RF5A122`,
//!    `RDNMI` version `2`):** Both resolved the `S-CPU-A` `BBADx = $00`
//!    post-HDMA DMA failure while continuing to report version `2` in
//!    `$4210[3:0]` (`hw-measured` \[9]\[11]).
//! 4. **Provisional `TopEmu` contract:** Default board rows use `CpuStepping::SCpuB`
//!    (version `2`, bug-free), while exposing [`CpuStepping`] so Rev 1 timing
//!    (`H=530` refresh, Rev 1 HDMA init phase, `RDNMI` version `1`) is
//!    modelled cleanly and future guest-fault detectors (#967) or silicon
//!    captures ([U-1505]) can flag Rev 1 / S-CPU-A hazards.
//!
//! ## 4. Hardware multiply and divide units (`$4202–$4206`, `$4214–$4217`)
//!
//! Both units share the 16-bit result registers `RDDIV` (`$4214–$4215`) and
//! `RDMPY` (`$4216–$4217`) and execute bit-serially on internal CPU machine
//! cycles (`official` \[7], `consensus` \[1]\[2]\[3] `AluMulDiv.cpp:1–136`,
//! `ares/sfc/cpu/io.cpp:146–179`, `timing.cpp:74–90`):
//!
//! 1. **Unsigned `8×8 -> 16` Multiply (`WRMPYA` `$4202`, `WRMPYB` `$4203`):**
//!    - Writing `$4203` immediately clears `RDMPY = $0000`. If neither unit is
//!      currently busy, loads `RDDIV = (WRMPYB << 8) | WRMPYA`, `shift = WRMPYB`,
//!      and sets `mult_counter = 8`.
//!    - Each of the next **8 CPU cycles**: if `(RDDIV & 1) != 0`,
//!      `RDMPY += shift`; then `shift <<= 1` and `RDDIV >>= 1`.
//!    - After 8 CPU cycles, `RDMPY` holds `WRMPYA * WRMPYB` (`$0000..=$FE01`)
//!      and `RDDIV` holds `WRMPYB` (the upper byte shifted down 8 bits).
//! 2. **Unsigned `16÷8 -> 16q, 16r` Divide (`WRDIV` `$4204–$4205`, `WRDIVB` `$4206`):**
//!    - Writing `$4206` immediately copies `RDMPY = WRDIV`. If neither unit is
//!      busy, loads `shift = (WRDIVB << 16)` and sets `div_counter = 16`.
//!    - Each of the next **16 CPU cycles**: `shift >>= 1`; `RDDIV <<= 1`; if
//!      `RDMPY >= shift`, `RDMPY -= shift` and `RDDIV |= 1`.
//!    - After 16 CPU cycles, `RDDIV` holds the 16-bit quotient and `RDMPY`
//!      holds the 16-bit remainder.
//!    - **Divide by zero (`WRDIVB == $00`):** executes all 16 steps normally
//!      (`shift` stays `0`, so `RDMPY >= 0` is always true and subtracting `0`
//!      preserves `RDMPY`), yielding **`RDDIV = $FFFF` and `RDMPY = WRDIV`**
//!      (`official` \[7], `consensus` \[1]\[2]\[3]).
//! 3. **Result latency, early reads, and write-while-busy:**
//!    - Because CPU reads sample earlier within a CPU cycle than writes,
//!      reading `$4214–$4217` observes `1` fewer completed ALU step than a
//!      write on the same cycle (`AluMulDiv.cpp:19–22`; `ares` runs `aluEdge()`
//!      after `read()` and before `write()`). Reading before 8 (mul) or 16
//!      (div) CPU cycles have elapsed returns the exact **live intermediate
//!      shift-register value** (observable on hardware, `consensus` \[1]\[2]\[3]).
//!    - Triggering `$4203` or `$4206` while `mult_counter > 0 || div_counter > 0`
//!      still executes the immediate `RDMPY` clear/load, but does **not** start
//!      a new countdown. **Mesen2-specific quirk (`single-source (Mesen2)`):**
//!      a write to `$4203` on the exact final cycle of a running mul/div also
//!      overwrites `RDDIV = (val << 8) | WRMPYA` without starting a new
//!      multiply (`AluMulDiv.cpp:94–97`, [U-1508]).
//!    - **Divergence on refresh/DMA clocking (`U-1508`):** Mesen2 clocks the
//!      ALU strictly on CPU cycles (`_cpu->GetCycleCount()`, paused during
//!      DMA and WRAM refresh), whereas `ares` advances `aluEdge()` 5 times
//!      during each scanline's 40-clock WRAM refresh (`timing.cpp:23–28`).
//!      **Provisional contract:** Mesen2 (`single-source (Mesen2)`), tracked
//!      in [U-1504] and [U-1508].
//!
//! ## 5. NMI, H/V IRQ, `$4200`/`$4210`/`$4211`, and H-timer coordinates
//!
//! ### 5.1 5A22 H/V timer coordinates (separate from PPU dots!)
//!
//! The 5A22 does **NOT** read the S-PPU2's dot counter (`$213C/$213D`) for
//! H/V IRQs (`hw-measured` die schematics \[8], `consensus` \[1]\[2]):
//!
//! - **S-PPU2 dot counter:** on standard `1,364`-clock lines, dots `323`
//!   (`hClock 1292..=1297`) and `327` (`hClock 1310..=1315`) are **`6` master
//!   clocks wide** instead of `4`, yielding `340` PPU dots (`0..=339`). On
//!   NTSC non-interlace odd-field line `240` (`1,360` clocks), both long dots
//!   revert to `4` clocks (`340 × 4 = 1,360`). PAL interlace odd-field line
//!   `311` (`1,368` clocks) is tracked in [U-1511].
//! - **5A22 internal H/V counters:** clocked every **`4` master clocks** on
//!   the inverted master÷4 phase (`hClock = 2, 6, 10, 14, …`, `341` ticks per
//!   1,364-clock line!) and reset by the PPU's `HBlank` and `VBlank` output
//!   pins (`single-source (Mesen2)` from `rgalland` schematics \[1]\[8]
//!   `InternalRegisters.h:99–158`):
//!   - At `hClock = 2`: `_hCounter` increments (reaching `339` on standard
//!     lines). If `scanline == nmiScanline`, `_nmiFlag = true`; if
//!     `scanline == 0`, `_nmiFlag = false` and `_vCounter = 0` (PPU cleared
//!     `VBlank` at `H = 0`, sampled at `H = 2`).
//!   - At `hClock = 6`: PPU cleared `HBlank` at `H = 4`, sampled at `H = 6`,
//!     resetting `_hCounter = 0` and incrementing `_vCounter` (when
//!     `scanline > 0`). If `NMITIMEN.7 == 1 && scanline == nmiScanline`,
//!     triggers CPU NMI (`SetNmiFlag(1)`).
//!   - At `hClock = 10`: 4-clock reset pulse keeps `_hCounter = 0`.
//!   - At `hClock = 14, 18, …`: `_hCounter` increments `1, 2, …, 338` across
//!     the remainder of the scanline (and `339` at `hClock = 2` of the next
//!     scanline!).
//! - Because `_hCounter` is unaffected by PPU long dots `323`/`327`, **5A22
//!   `HTIME` coordinates diverge from PPU dot numbers past dot 323**!
//!
//! ### 5.2 NMI enable (`$4200.7`) and `RDNMI` (`$4210`)
//!
//! 1. **Flag set & automatic clear:** `RDNMI.7` (`_nmiFlag`) rises at `VBlank`
//!    start (`scanline == vdisp`, `hClock = 2`) and clears automatically at
//!    frame start (`scanline == 0`, `hClock = 2`) (`consensus` \[1]\[2]\[3]).
//! 2. **4-clock read-clear hold window:** Reading `$4210` returns
//!    `(_nmiFlag << 7) | (MDR & $70) | cpu_version` and clears `_nmiFlag` —
//!    **EXCEPT during `hClock 2..=5` on the NMI scanline**, when hardware
//!    forces `_nmiFlag` to remain `1` so a read during those 4 clocks returns
//!    bit 7 = `1` AND leaves `_nmiFlag` set (required by *Terranigma*;
//!    `consensus` \[1]\[2]\[3] `InternalRegisters.cpp:211–221`,
//!    `ares/sfc/cpu/irq.cpp:54–59`).
//! 3. **NMI trigger on `VBlank` vs mid-VBlank re-enable:**
//!    - If `NMITIMEN.7 == 1` at `hClock = 6` on the NMI scanline, an NMI is
//!      signalled to the 65C816 (`4`-clock delay after `_nmiFlag` rises at
//!      `H = 2`; [U-1509]).
//!    - Writing `$4200` with bit 7 transitioning `0 -> 1` **while `_nmiFlag`
//!      is already `1`** immediately queues an NMI (`SetNmiFlag(2)` in Mesen2,
//!      `nmiTransition = 1` with `irqLock = 1` in ares — allowing one more
//!      instruction or cycle before vectoring). Software must read `$4210`
//!      first to suppress spurious mid-VBlank NMIs (`official` \[7],
//!      `consensus` \[1]\[2]\[3]).
//!
//! ### 5.3 H/V Timer IRQ (`$4200[5:4]`, `$4207–$420A`, `$4211`)
//!
//! 1. **Modes (`NMITIMEN[5:4]`):**
//!    - `00`: IRQ disabled; **immediately clears `TIMEUP.7` (`_irqFlag`) and
//!      releases the CPU `/IRQ` line**.
//!    - `01`: H-IRQ — matches every scanline when `_hCounter == HTIME`.
//!    - `10`: V-IRQ — matches once per frame when `_vCounter == VTIME` (at
//!      `hClock = 2`/`6`).
//!    - `11`: HV-IRQ — matches when `_vCounter == VTIME && _hCounter == HTIME`.
//!
//!    (`official` \[7], `consensus` \[1]\[2]\[3].)
//! 2. **Edge detection and 8-clock (12-clock at `HTIME = 0`) pipeline delay:**
//!    The comparator is **rising-edge triggered** on the combined match level
//!    (`!prev_level && cur_level`). Writing `$4207–$420A` immediately
//!    re-evaluates the match level (required by *Shin Nihon Pro Wrestling '95*;
//!    `consensus` \[1]\[2]). In the provisional contract (Mesen2 \[1]
//!    `InternalRegisters.h:79–128`):
//!    - On a rising match edge, `_needIrq` loads `2` (`3` if `EnableHorizontalIrq
//!      && hClock == 6`, i.e. `HTIME == 0`).
//!    - `4` master clocks later (`_needIrq == 1`), `TIMEUP.7` (`_irqFlag`)
//!      rises.
//!    - `4` master clocks after that (`_needIrq == 0`), the CPU `IRQ` line
//!      asserts (total `8` master clocks, or `12` for `HTIME == 0`; [U-1509]).
//! 3. **4-clock read-clear hold on `$4211`:** Reading `$4211` returns
//!    `(_irqFlag << 7) | (MDR & $7F)` and clears `_irqFlag` and the CPU IRQ
//!    line — **except while `_needIrq != 0` (`status.irqHold` in ares)**,
//!    preserving the flag during its initial 4-clock hold window (`consensus`
//!    \[1]\[2]\[3]).
//! 4. **Last-dot-of-field suppression:** An IRQ configured for `V = 261` (NTSC)
//!    / `311` (PAL) and `H = 339` cannot trigger because `_vCounter` resets to
//!    `0` at `V = 0, H = 2` on the same tick `_hCounter` increments to `339`
//!    (`consensus` \[1]\[2], [U-1509]).
//!
//! ## 6. Auto-joypad read timing, manual `$4016/$4017` interaction, and `$4212`
//!
//! 1. **`HVBJOY` (`$4212`) status flags:**
//!    - Bit 7 (`VBLANK`): `1` when `scanline >= vdisp` (`225..=261` NTSC,
//!      `240..=261` overscan), else `0` (`consensus` \[1]\[2]\[3]).
//!    - Bit 6 (`HBLANK`): `0` during active horizontal display, `1` during
//!      `HBlank`. **Minor boundary divergence (`U-1511`):** Mesen2 clears bit 6
//!      for `hClock in 4..=1096` (dots `1..=274`, `InternalRegisters.cpp:240`),
//!      whereas `ares` sets bit 6 for `hClock <= 2 || hClock >= 1096`
//!      (`io.cpp:36`). Provisional contract: Mesen2 (`hClock < 4 || hClock > 1096`).
//!    - Bits `5..1`: external open bus (`MDR & $3E`).
//!    - Bit 0 (`AUTO_JOY_BUSY`): `1` while the 5A22 auto-joypad state machine
//!      is actively polling controllers.
//! 2. **Auto-joypad schedule (`4,224` master clocks ≈ 3.1 scanlines):**
//!    Driven by a `128`-master-clock state machine (`33` steps = `4,224` clocks
//!    of busy time; `consensus` \[1]\[2]\[3] corroborated by `undisbeliever`
//!    hardware tests \[9] and `rgalland` schematics \[8]; subtle phase offset
//!    in [U-1510]):
//!    - **Start alignment (Mesen2 contract, `InternalRegisters.cpp:54–144`):**
//!      On `VBlank` entry (`scanline == vdisp`), computes `range_start =
//!      vblank_start_clock + 130` (dot `32.5`), rounds up to the next
//!      multiple of `256` master clocks, and sets `step 0` at `128` clocks
//!      before that boundary (`autoReadClockStart`).
//!    - **Step 0 (`t = 0`, 128 clocks before `HVBJOY.0` rises):** sets
//!      internal `autoReadStrobe = NMITIMEN.0`. Physical controller `OUT0` is
//!      `cpu_latch_4016 | autoReadStrobe`! Any write to `$4200.0` during
//!      `t in 0..256` immediately updates `OUT0` (`consensus` \[1]\[2]\[9]).
//!    - **Step 1 (`t = 128`):** if `NMITIMEN.0 == 0`, aborts polling for the
//!      entire frame (`HVBJOY.0` never rises, `$4218–$421F` keep previous
//!      frame's values). If `NMITIMEN.0 == 1`, raises `HVBJOY.0 = 1` and
//!      zeroes `$4218–$421F` (`JOY1–JOY4 = $0000`).
//!    - **Step 2 (`t = 256`):** clears `autoReadStrobe = false` (releasing
//!      `OUT0` if `$4016.0 == 0`).
//!    - **Steps 3..=34 (`16` bits × `256` clocks = `4,096` clocks):**
//!      - If `NMITIMEN.0` is cleared (`0`) at any point from step 3 onward,
//!        polling aborts immediately for the rest of the frame, clearing
//!        `HVBJOY.0` and leaving partially-shifted bits in `$4218–$421F`!
//!      - Odd steps (`3, 5, …, 33`): emit one serial clock pulse to both
//!        controller ports and sample `Port1[1:0]` and `Port2[1:0]`.
//!      - Even steps (`4, 6, …, 34`): shift `JOY1..JOY4` left by 1 and insert
//!        `Port1.0 -> JOY1.0`, `Port2.0 -> JOY2.0`, `Port1.1 -> JOY3.0`,
//!        `Port2.1 -> JOY4.0`. At step `34`, clears `HVBJOY.0 = 0`.
//! 3. **Interaction with manual `$4016/$4017` reads and writes:**
//!    - **Wired-OR strobe (`$4016.0`):** Because `OUT0 = cpu_latch | auto_strobe`,
//!      if software leaves `$4016.0 = 1` across `VBlank`, controllers remain
//!      continuously latched and auto-joypad shifts button 0 (`B`) into all
//!      16 bits of `$4218–$421F` (`consensus` \[1]\[2]\[9]).
//!    - **Manual `$4016` / `$4017` read during `HVBJOY.0 == 1`:** Each CPU
//!      read of `$4016` (Port 1) or `$4017` (Port 2) drives the same physical
//!      serial clock line as the auto-reader! Reading manually mid-poll
//!      therefore **extra-clocks the controller shift register**, returning
//!      whichever bit is currently at the shift head AND shifting all
//!      subsequent auto-joypad bits left (corrupting `$4218–$421F` and pulling
//!      trailing `1`s into the low bits) (`hw-measured` \[9], `consensus`
//!      \[1]\[2], [U-1510]).
//!    - **Reading `$4218–$421F` during `HVBJOY.0 == 1`:** returns the live
//!      partially-shifted 16-bit registers without disturbing the shift clock
//!      (`consensus` \[1]\[2]).
//!    - **Writing `$4201` (`WRIO`) during `HVBJOY.0 == 1`:** immediately
//!      affects multitap port-select lines for subsequent auto-read clock
//!      pulses (Mesen2 catches up auto-joypad before latching `WRIO`,
//!      `InternalRegisters.cpp:323`).
//!
//! ## 7. Open bus (`MDR`) rules
//!
//! 1. **External MDR:** The 5A22 retains the last byte driven on the external
//!    data bus (`MDR` / `_openBus`). Normal reads and writes on A-bus or B-bus
//!    update `MDR`; reads from unmapped regions return `MDR` unmodified
//!    (`official` \[7], `consensus` \[1]\[2]\[3]).
//! 2. **Internal CPU register reads do NOT update `MDR`:** Reading 5A22
//!    internal registers (`$4016–$4017`, `$4210–$421F`, `$4300–$437F`) does
//!    not drive the external data bus, so `MDR` keeps its prior value (e.g.
//!    the high byte of the instruction's address operand `$42` or `$40`!).
//!    - **Minor range divergence (`U-1512`):** Mesen2 skips `_openBus` updates
//!      for all `_registerHandlerA` reads (`$4000–$4FFF`, `SnesMemoryManager.cpp:238`),
//!      whereas `ares` skips `r.mdr` updates for `$4000–$43FF` (`memory.cpp:17`).
//!      Both behave identically for all mapped registers and unmapped holes in
//!      `$4000–$4FFF` (since unmapped holes return `MDR` anyway!).
//! 3. **Partial open-bus bitmasks:**
//!    - `$4016`: bits `7..2` = `MDR[7:2]`; bits `1..0` = Port 1 data.
//!    - `$4017`: bits `7..5` = `MDR[7:5]`; bits `4..2` = `111` (pulled high
//!      via inverted grounded inputs); bits `1..0` = Port 2 data.
//!    - `$4210` (`RDNMI`): bit `7` = NMI flag; bits `6..4` = `MDR[6:4]`;
//!      bits `3..0` = CPU version (`1` or `2`).
//!    - `$4211` (`TIMEUP`): bit `7` = IRQ flag; bits `6..0` = `MDR[6:0]`.
//!    - `$4212` (`HVBJOY`): bits `7..6` = VBlank/HBlank; bits `5..1` =
//!      `MDR[5:1]`; bit `0` = auto-joypad busy.
//!
//!    (`consensus` \[1]\[2]\[3].)
//! 4. **DMA updates `MDR`:** Every byte transferred by GPDMA or HDMA updates
//!    `MDR` (`consensus` \[1]\[2] `SnesMemoryManager.cpp:270,324`,
//!    `ares/sfc/cpu/dma.cpp:63,68`).
//!
//! ## 8. Power-on and reset state (CPU, MMIO, WRAM) and deterministic policy
//!
//! ### 8.1 Hardware cold power-on vs soft reset (`/RESET`)
//!
//! ```text
//! Component / register      Cold power-on (hardware)            Soft reset (/RESET)
//! 65C816 E, M, X, I, D      E=1, M=1, X=1, I=1, D=0             E=1, M=1, X=1, I=1, D=0
//! 65C816 K, DBR, D, XH, YH  $00, $00, $0000, $00, $00           $00, $00, $0000, $00, $00
//! 65C816 SH                 $01                                 $01
//! 65C816 PC                 Loaded from [$00:FFFC..FFFD]        Loaded from [$00:FFFC..FFFD]
//! 65C816 A, XL, YL, SL,     UNDEFINED / RANDOM on silicon       Preserved (SL wraps in $01xx;
//!        P[7:6,1:0]         (canonical det.: 0,0,0,$FF,$34)     N/V/Z/C preserved)
//! 128 KiB S-WRAM            UNDEFINED / RANDOM DRAM cells       PRESERVED (untouched by /RESET)
//! $2181–$2183 WMADD         UNDEFINED (canonical det.: $000000) PRESERVED
//! $4200 NMITIMEN            $00                                 $00
//! $4201/$4213 WRIO/RDIO     $FF                                 PRESERVED
//! $4202 WRMPYA, $4204-5 DIV $FF, $FFFF                          PRESERVED
//! $4203 WRMPYB, $4206 DIVB  UNDEFINED (canonical: $FF)          PRESERVED
//! $4207–$420A HTIME/VTIME   $01FF, $01FF                        PRESERVED
//! $420B MDMAEN, $420C HDMA  $00, $00                            $00, $00 (active DMA aborted)
//! $420D MEMSEL              $00 (SlowROM 8-clock)               $00
//! $4210.7, $4211.7          0, 0                                0, 0
//! $4214–$421F ALU & JOY1-4  UNDEFINED (canonical: $0000)        PRESERVED (ALU counters cleared)
//! $43x0–$43xB,$43xF DMA     $FF (all 8 channels)                PRESERVED (DmaActive cleared)
//! $4016 CPU strobe latch    0                                   0
//! External MDR (open bus)   $00                                 $00 (Mesen2) / preserved (ares)
//! Startup delay             ~186 master clocks before 1st fetch ~186 master clocks before 1st fetch
//! ```
//!
//! (`official` \[7] for guaranteed reset registers and WRAM preservation;
//! `consensus` \[1]\[2]\[3] for `$FF` DMA/WRIO/HTIME/VTIME/WRMPYA/WRDIV init
//! and `186`-clock startup delay; hardware randomness and exact startup cycle
//! breakdown tracked in [U-1512].)
//!
//! ### 8.2 Deterministic seeded policy for `TopEmu` (`top-core` determinism rule)
//!
//! Per `AGENTS.md` and `CLEAN-ROOM.md`, `top-core` must NEVER read wall-clock
//! time, OS randomness, or thread timing. All hardware-undefined cold power-on
//! state (128 KiB S-WRAM, 65C816 `A`/`XL`/`YL`/`SL`/`P[7:6,1:0]`, `WMADD`,
//! `RDDIV`/`RDMPY`/`JOY1–4`) is governed by an explicit [`PowerOnPolicy`]:
//!
//! 1. **`PowerOnPolicy::Zeroed` (default & differential-oracle baseline):**
//!    Fills 128 KiB S-WRAM with `$00` and sets canonical deterministic power-on
//!    values (`A = 0, X = 0, Y = 0, S = $01FF, P = $34, WMADD = 0, RDDIV = 0,
//!    RDMPY = 0, JOY1–4 = 0, WRIO = $FF, WRMPYA = $FF, WRDIV = $FFFF,
//!    HTIME = VTIME = $01FF, $43x0–$43xB = $FF`). Matches Mesen2's
//!    `RamPowerOnState::AllZeros` required by `CLEAN-ROOM.md` for differential
//!    oracle comparisons!
//! 2. **`PowerOnPolicy::Seeded(u64)` (deterministic stress / uninitialized-RAM
//!    testing):** Derives all hardware-random cold power-on bytes (128 KiB
//!    S-WRAM plus the undefined register fields marked `*` above) from a pure
//!    integer `SplitMix64` stream seeded exclusively by the caller-supplied `u64`
//!    (never host entropy). Guaranteed-initialized hardware registers (`$4200`,
//!    `$420B–$420D`, `$43x0–$43xB = $FF`, `E=1, M=1, X=1, I=1, D=0, K=0,
//!    DBR=0, D=0, SH=$01`) always keep their hardware power-on values. The
//!    chosen policy and seed are serialized in savestate/replay headers.
//! 3. **Soft reset (`/RESET`):** Always preserves S-WRAM and all `=`-marked
//!    registers regardless of [`PowerOnPolicy`].
//!
//! ## 9. Reference emulator divergence summary
//!
//! ```text
//! Topic                     Mesen2 [1] (contract)           ares [2] / bsnes v115 [3]       MAME 5a22 [4]
//! CPU revision selectable   Rev 2 hardcoded ($4210=2)       Rev 1 or Rev 2 setting          Rev 2 default
//! WRAM refresh stall        Contiguous 40 clk @ 538-(mc&7)  5x(6+2) @ 530 (v1) / 538-dc(v2) Timer/event approx.
//! ALU ticked on refresh     No (CPU cycles only)            Yes (5 aluEdge() per refresh)   No / instant or cyc
//! ALU write on last cycle   WRMPYB updates RDDIV w/o start  Ignored while busy              Simplified
//! DMA A-bus forbidden       Blocks $21xx,$420B/C,$43xx;     Blocks $21xx,$4000-437F;        Blocks B-bus/DMA;
//!                           reads return MDR                reads return $00                returns $00/open
//! DMA $2180 -> WRAM         Writes $FF to WRAM (no WMADD++) Writes $00 to WRAM (no WMADD++) Suppresses / $00
//! HDMA per-line entry       Runs if HDMAEN != 0             Runs if any channel hdmaActive  Per-scanline timer
//! HDMA init indirect NTRL=0 1-byte load whenever NTRL==0    1-byte load only if last active Matches ares/bsnes
//! H/V IRQ model             Explicit 5A22 H/V counters      PPUcounter(10) lookback         Scanline/H timers
//! HTIME == 0 extra delay    +4 clocks (_needIrq = 3)        Standard offset                 Not modelled
//! HVBJOY.6 HBlank window    !(hClock in 4..=1096)           hClock <= 2 || hClock >= 1096   Dot threshold
//! Auto-joypad start phase   256-align(vbl+130) - 128        hcounter 130..=384 & (cpu&255)=0 VBlank timer
//! Internal reg MDR update   Skipped for $4000–$4FFF         Skipped for $4000–$43FF         Partial open bus
//! ```
//!
//! ## 10. Required fixtures (Stage 2 verification plan for `#876` and `#878`)
//!
//! Project-authored `ca65` test ROMs / deterministic board harnesses (per
//! `#698` and `#778`), each asserting exact observable results:
//!
//! ```text
//! Fixture                          Scenario / inputs                                    Expected observable result
//! ----------------------------------------------------------------------------------------------------------------------------
//! 1. bus-speed-memsel              Timed loops in $00:8000 (Slow), $80:8000 & $C0:0000  MEMSEL=0: all ROM 8 clk; MEMSEL=1: $80/$C0
//!                                  (Fast), WRAM $7E, B-bus $21xx, $4016, internal ops,  drop to 6 clk while $00:8000=8, WRAM=8,
//!                                  with MEMSEL=0 vs MEMSEL=1 (measured via H/V latch).  $4016=12, internal cycles=6.
//! 2. dma-general-align-priority    GPDMA 1/2/4/16 bytes across all 8 master-clock       Exact master-clock cost: sync(2..8) + 8 +
//!                                  phases; multi-channel ch0..ch7 to same B-bus reg;    8*Nch + 8*bytes + end_sync; ch7 wins final
//!                                  zero-length transfer (DASx = $0000) to WRAM/VRAM.    write (0..7 order); DASx=$0000 moves 65,536B
//!                                                                                       and wraps DASx back to $0000.
//! 3. dma-abus-and-wram-2180        GPDMA A-bus reading $21xx/$420B/$420C/$43xx;         Forbidden A-bus reads yield MDR (writes no-op);
//!                                  WRAM -> $2180 (A->B); $2180 -> WRAM (B->A) with      WRAM->$2180: target WRAM & WMADD unchanged,
//!                                  known sentinel bytes and WMADD tracking.             8 clk/byte; $2180->WRAM: WMADD unchanged,
//!                                                                                       dest WRAM overwritten with $FF (Mesen2).
//! 4. hdma-init-line-and-abort      V=0 HDMA init + active-line direct & indirect HDMA   Exact init & per-line cycle costs; last-ch
//!                                  (modes 0..7); last-active-ch NTRL=0 indirect reload; NTRL=0 advances A2Ax by +1 & sets DASxL=$00;
//!                                  long GPDMA on ch0+ch1 preempted by HDMA on ch0.      ch0 GPDMA permanently aborted, ch1 resumes
//!                                                                                       to completion after HDMA finishes.
//! 5. dma-refresh-overlap           Long GPDMA and mid-line timed transfers crossing     Exact +40 master clocks per scanline crossed;
//!                                  hClock 530 (Rev 1) and 538-(mc&7) (Rev 2).           8-clock DMA phase preserved; zero dropped bytes.
//! 6. dma-revision-witnesses        Board rows S-CPU (v1), S-CPU-A, S-CPU-B, S-CPUN A:   RDNMI[3:0] = 1 on v1, 2 on A/B/1CHIP; refresh
//!                                  check RDNMI version, refresh H-pos (530 vs 538),     pos 530 (v1) vs ~538 (v2); safe $21FF mode 1
//!                                  and witness programs for v1 end-of-DMA/HDMA overlap  HDMA updates INIDISP cleanly on all steppings;
//!                                  and S-CPU-A BBADx=$00 vs BBADx=$FF mode-1 pattern.   hazard patterns logged for #967 / U-1505.
//! 7. alu-mul-div-latency           Read $4214–$4217 at CPU cycles 1..8 after WRMPYB     Exact intermediate shift states at cycles 1..7
//!                                  and 1..16 after WRDIVB; divide-by-zero ($1234 / 0);  (mul) & 1..15 (div); final product/quotient/rem
//!                                  re-trigger write mid-computation & on final cycle.   at cycles 8/16; div-by-0 -> RDDIV=$FFFF,
//!                                                                                       RDMPY=$1234; busy write blocked (last-cyc quirk).
//! 8. nmi-irq-edge-t-minus-1-t-t+1  Phase-sweep $4210 reads, $4200.7 0->1 enable,        $4210 read at H=2..5 sees 1 and stays 1, at H>=6
//!                                  $4211 reads, and HTIME/VTIME writes at t-1, t, t+1   clears; $4200.7 0->1 during VBlank fires NMI;
//!                                  across NMI (H=2/6), H-IRQ, V-IRQ, HV-IRQ, HTIME=0,   IRQ sets $4211 at +4 clk and vectors at +8 clk
//!                                  PPU dot > 323 divergence, and V=261,H=339 last dot.  (+12 for HTIME=0); V=261,H=339 suppressed;
//!                                                                                       HTIME > 323 tracks 4-clk grid, not PPU dots.
//! 9. auto-joypad-vs-manual-read    Enable $4200.0 at VBlank; poll $4212.0; test (a)     (a) HVBJOY.0 high 4,224 clk, exact 16-bit JOY1..4;
//!                                  clean poll, (b) $4016.0=1 held across VBlank, (c)    (b) all 16 bits = button B; (c) manual read
//!                                  manual $4016/$4017 read mid-poll, (d) $4200.0=0      extra-clocks shifter & shifts JOY1/2 left;
//!                                  mid-poll abort, (e) $4201 WRIO toggle mid-poll.      (d) abort clears HVBJOY.0 w/ partial data;
//!                                                                                       (e) multitap switch takes effect on next bit.
//! 10. open-bus-and-power-reset     Read $4016/$4017/$4210/$4211/$4212 & holes after     MDR preserved across internal reads; exact
//!                                  known bus values; compare PowerOnPolicy::Zeroed vs   bitmasks ($4017[4:2]=111); Zeroed matches
//!                                  Seeded(u64); trigger soft /RESET after dirty WRAM.   Mesen2; Seeded deterministic; /RESET preserves
//!                                                                                       WRAM, $43xx, WRIO, ALU, HTIME/VTIME & clears
//!                                                                                       $4200/$420B/$420C/$420D.
//! ```
//!
//! ## Board 1 implementation
//!
//! The composition uses the contiguous 40-clock refresh interval and clocks
//! the arithmetic unit on completed S-CPU cycles (U-1504, U-1508). IRQ flag,
//! pin and sample stages advance independently (U-1509). Its deterministic
//! startup wait includes the cold CPU reset sequence in the nominal
//! 186-clock budget (U-1512). General DMA uses the provisional A-bus decode
//! and WRAM conflict value described in §3.2 (U-1506).
//!
//! # Known unknowns
//!
//! - [U-1504] — 5A22 WRAM refresh 5-3 burst pattern, rev 1 vs rev 2 position, and ALU ticking during refresh.
//! - [U-1505] — 5A22 revision DMA/HDMA hardware failures (S-CPU v1 collision and S-CPU-A `INIDISP` post-HDMA DMA bug).
//! - [U-1506] — 5A22 DMA A-bus restriction readback (`$00` vs MDR), `$2180`→WRAM value (`$FF` vs `$00`), and refresh overlap.
//! - [U-1507] — 5A22 HDMA init `DoTransfer` on disabled channels, `NTRL=0` indirect low byte, and per-line entry gate.
//! - [U-1508] — 5A22 multiply/divide ALU clocking during DMA/refresh and write-on-last-cycle behaviour.
//! - [U-1509] — 5A22 H/V IRQ `HTIME=0` extra delay, 8-clock IRQ / 4-clock NMI gate path, and `V=0,H=339` double-trigger.
//! - [U-1510] — 5A22 auto-joypad start phase alignment and mid-poll `$4016/$4017`/`$4200.0` races.
//! - [U-1511] — 5A22 `HVBJOY` (`$4212.6`) `HBlank` exact edge and PAL 1,368-clock interlaced scanline dot stretch.
//! - [U-1512] — 5A22 internal-register MDR isolation bounds, cold power-on state, and exact 186-clock reset startup sequence.
//!
//! # References
//!
//! 1. Sour and contributors, [Mesen2 at `20ba206cef5b`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//!    (SNES reference emulator, D1): `Core/SNES/SnesMemoryManager.h:1–116`,
//!    `SnesMemoryManager.cpp:1–489`, `DmaControllerTypes.h:1–34`,
//!    `SnesDmaController.h:1–63`, `SnesDmaController.cpp:1–826`,
//!    `InternalRegisters.h:1–161`, `InternalRegisters.cpp:1–425`,
//!    `AluMulDiv.h:1–33`, `AluMulDiv.cpp:1–136`, `RegisterHandlerA.h:1–70`,
//!    `RegisterHandlerB.cpp:1–100`, `SnesControlManager.cpp:1–173`,
//!    `SnesConsole.cpp:1–589`, `SnesPpu.cpp:95–116,412–495`.
//! 2. ares authors, [ares at `f14ca4059b78`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!    (independent comparison voice): `ares/sfc/cpu/cpu.hpp:1–264`,
//!    `cpu.cpp:1–115`, `dma.cpp:1–190`, `io.cpp:1–283`, `irq.cpp:1–93`,
//!    `memory.cpp:1–46`, `timing.cpp:1–195`,
//!    `ares/sfc/ppu/counter/counter.hpp:1–55`, `counter/inline.hpp:1–88`,
//!    `ares/sfc/system/system.cpp:1–144`.
//! 3. Near and contributors, *bsnes v115* (`bsnes/sfc/cpu/*`; shared lineage
//!    with ares \[2], comparison voice for cycle-stepped DMA/timing/ALU).
//! 4. MAME contributors, `src/mame/nintendo/snes.cpp` and
//!    `src/devices/cpu/g65816/` (`_5a22_device`; comparison voice).
//! 5. `snes9x` (may be read, no code copied; compatibility tweaks excluded from
//!    contract per `CLEAN-ROOM.md`).
//! 6. Anomie (Brad Martin), *SNES Hardware Registers* (`regs.txt`) and
//!    *SNES Timing* (`timing.txt`), plus Martin Korth (`nocash`), *Fullsnes*
//!    (community hardware documentation).
//! 7. Nintendo Co., Ltd., *Super Nintendo Entertainment System Development
//!    Manual, Book I* (period official developer manual): 5A22 memory map,
//!    register reset values, DMA/HDMA restrictions, and Book I Ch. 25 Rev 1
//!    DMA/HDMA collision advisory.
//! 8. `rgalland`, [SNES_S-CPU_Schematics](https://github.com/rgalland/SNES_S-CPU_Schematics)
//!    (gate-level reverse-engineering of decapped S-CPU-B silicon: H/V IRQ
//!    counter clock/reset circuit and auto-joypad state machine).
//! 9. Marcus Rowe (`undisbeliever`),
//!    [snes-test-roms](https://github.com/undisbeliever/snes-test-roms) and
//!    hardware notes on auto-joypad timing and the S-CPU-A `INIDISP`
//!    (`BBADx = $00`) post-HDMA DMA failure bug.
//! 10. Western Design Center (WDC), *W65C816S Datasheet* (bus/pin timing).
//! 11. `SNESdev` Wiki (`NESdev`), [Timing](https://snes.nesdev.org/wiki/Timing),
//!     [DMA registers](https://snes.nesdev.org/wiki/DMA_registers),
//!     [Interrupts](https://snes.nesdev.org/wiki/Interrupts),
//!     [Controller reading](https://snes.nesdev.org/wiki/Controller_reading),
//!     and [S-CPU revisions](https://snes.nesdev.org/wiki/Hardware_revisions).
//! 12. Tower of Power, [CLEAN-ROOM.md][clean-room], M-SNES epic #651
//!     (decisions D1, D2, D3, D4, D9, D10, D12), and issue #778.
//!
//! ## Clean-room provenance
//!
//! Stage 1 research for S-SNES-CPU (#778, epic #651) was authored by
//! `gemini-4-neon` from pinned Mesen2 (`20ba206cef5b`), pinned ares
//! (`f14ca4059b78`), public SNESdev/Anomie/Fullsnes/`undisbeliever`/`rgalland`
//! hardware documentation, and bsnes/MAME comparison notes, written wholly in
//! our own words with zero copied code or emulator-only identifiers. No vendor
//! source was opened and no ROM, BIOS, firmware, or memory dump was inspected.
//! Per `docs/process/CLEAN-ROOM.md`, the Stage 1 author (`gemini-4-neon`)
//! may also implement `#871`, `#876`, or `#878`. Those Stage 2
//! implementations are written from this specification and the test
//! fixtures, and copy no reference code.
//!
//! [clean-room]: ../../../docs/process/CLEAN-ROOM.md
//! [U-1504]: ../../../docs/unknowns/U-1504-snes-5a22-wram-refresh-pattern-and-alu-tick.md
//! [U-1505]: ../../../docs/unknowns/U-1505-snes-5a22-revision-dma-hdma-bugs.md
//! [U-1506]: ../../../docs/unknowns/U-1506-snes-5a22-dma-abus-restrictions-and-refresh-overlap.md
//! [U-1507]: ../../../docs/unknowns/U-1507-snes-5a22-hdma-init-and-last-channel-reload.md
//! [U-1508]: ../../../docs/unknowns/U-1508-snes-5a22-mul-div-alu-clocking-and-last-cycle.md
//! [U-1509]: ../../../docs/unknowns/U-1509-snes-5a22-hv-irq-and-nmi-pipeline-delays.md
//! [U-1510]: ../../../docs/unknowns/U-1510-snes-5a22-auto-joypad-phase-and-manual-race.md
//! [U-1511]: ../../../docs/unknowns/U-1511-snes-5a22-hvbjoy-hblank-and-pal-1368-line.md
//! [U-1512]: ../../../docs/unknowns/U-1512-snes-5a22-mdr-isolation-and-power-reset-state.md

/// Ricoh 5A22 / S-CPUN A main-CPU silicon stepping (Used in, §3.6).
///
/// `SCpuA`, `SCpuB`, and `SCpunA` all report version `2` in `RDNMI`
/// (`$4210[3:0]`), yet differ in DMA/HDMA hardware errata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CpuStepping {
    /// Original `S-CPU` (`5A22-01`, `RDNMI` version `1`, WRAM refresh at `H=530`).
    SCpuRev1 = 0,
    /// Early Rev 2 `S-CPU-A` (`5A22-02`, `RDNMI` version `2`, `INIDISP` HDMA/DMA erratum).
    SCpuA = 1,
    /// Revised Rev 2 `S-CPU-B` (`5A22-02`, `RDNMI` version `2`, default `TopEmu` baseline).
    SCpuB = 2,
    /// Integrated 1-CHIP `S-CPUN A` (`RF5A122`, `RDNMI` version `2`).
    SCpunA = 3,
}

/// Deterministic cold power-on initialization policy for hardware-undefined
/// S-WRAM and 5A22/65C816 state (§8.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnPolicy {
    /// Zero-filled 128 KiB S-WRAM and canonical power-on registers (default /
    /// Mesen2 differential-oracle baseline).
    Zeroed,
    /// Deterministic `SplitMix64` initialization of hardware-undefined S-WRAM
    /// and register fields from an explicit caller-supplied seed.
    Seeded(u64),
}

/// 5A22 CPU bus cycle duration in master clocks (§1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BusSpeed {
    /// Fast access or internal CPU cycle (`6` master clocks, ~3.58 MHz NTSC).
    Fast = 6,
    /// Slow access (WRAM, `SlowROM`, expansion; `8` master clocks, ~2.68 MHz NTSC).
    Slow = 8,
    /// Extra-slow joypad I/O window (`$4000–$41FF`; `12` master clocks, ~1.79 MHz NTSC).
    ExtraSlow = 12,
}
