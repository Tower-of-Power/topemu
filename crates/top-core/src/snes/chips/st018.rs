// SPDX-License-Identifier: MPL-2.0
//! Seta ST018 (`D6984` / `ST0018`) — 32-bit `ARMv3` cartridge coprocessor for
//! the Super Famicom.
//!
//! # Used in
//!
//! Exactly one retail Super Famicom cartridge uses the ST018 (consensus
//! \[2]\[3]\[4]\[5]\[6]\[7]\[8]):
//!
//! - ***Hayazashi Nidan Morita Shougi 2*** (*早指し 二段 森田将棋2*, Seta /
//!   Random House, Japan-only, released 1995-05-26).
//! - **Serial / mask ROM**: `SHVC-A2MJ-JPN`, 512 KiB (4 Mbit) `LoROM`
//!   (`shvc-a2mj-0.u1`, CRC32 `dd852671`, SHA-1
//!   `b291ada870b9ec09326cd2f9470ea1519cbaa2e9`) \[6]\[8].
//! - **PCB**: `SHVC-1DE3B-01` (`(C) 1995 Nintendo`, 62-pin cartridge edge
//!   connector) with 8 KiB (64 Kbit) battery-backed SRAM \[6]\[7]\[8]:
//!   - `U1`: 512 KiB `LoROM` (`LH534BN6`, 32-pin; PCB silkscreen `4/8/16/32M`).
//!   - `U2`: 8 KiB SRAM (`LH52A64N`, 28-pin; PCB silkscreen `64K`).
//!   - `U3`: 160-pin Seta `ST018` (`D6984`, `(C)1994-5 SETA`; PCB silkscreen
//!     `ST0018/ST0019`, with double zero on the silkscreen).
//!   - `U4`: `74LS139A` dual 2-to-4 address decoder.
//!   - `U5`: `MM1026` 8-pin battery-supervisor IC (mounted on the PCB rear).
//!   - `U6`: `FA11B` NTSC CIC lockout IC.
//!   - `BATT`: `CR2032T` 3 V lithium cell backing `U2` SRAM.
//!   - `X1`: 3-pin packaged clock oscillator marked `[M]21440C` (`21.44 MHz`,
//!     PCB silkscreen `21.44MHz`) \[7]\[8].
//! - **Cartridge header signature**: `LoROM` map byte `$FFD5 = $30` (`FastROM`
//!   `LoROM`), cartridge type `$FFD6 = $F5` (ROM + custom coprocessor + RAM +
//!   battery), extended subtype byte `$FFBF = $02` (ST018) \[2]\[5]\[7].
//!   (Unlike the NEC `uPD96050`-based `ST010` and `ST011` on `SHVC-1DS0B-*`
//!   boards, which use `$FFD6 = $F6` and `$FFBF = $01` \[2]\[7].)
//!
//! # Overview
//!
//! The ST018 is an ASIC integrating a 32-bit, little-endian `ARMv3` (`ARM6`-
//! class) RISC processor core with on-die mask ROM (128 KiB program ROM plus
//! 32 KiB data ROM), 16 KiB of internal volatile work RAM, and an 8-bit
//! host-bridge interface mapped onto the SNES A-bus at `$3800–$3804`
//! (consensus \[2]\[3]\[4]\[5]\[7]). It executes the Shogi AI engine while the
//! console's 65C816 (`5A22`) manages graphics, audio, input, battery-backed
//! cartridge SRAM, and command exchange over the host mailbox latches \[7].
//!
//! **Clock domain.** The physical `SHVC-1DE3B-01` board populates a dedicated
//! `21.44 MHz` oscillator (`X1`), which ares, bsnes v115, and MAME use as the
//! nominal ST018 clock rate \[3]\[4]\[5]\[7]. Mesen2 instead steps the ST018
//! 1-to-1 against the console master clock (`21,477,270 Hz` NTSC in Mesen2,
//! `945/44 MHz = 21,477,272 8/11 Hz` exact NTSC nominal in `TopEmu`) \[2]\[10].
//! Whether the ASIC divides or multiplies `X1` internally and how wait states
//! scale effective IPC remain unmeasured on hardware (U-1576, U-3056).
//!
//! **Firmware roles (Epic #651 D6).** ST018 runs strictly as Low-Level
//! Emulation (LLE) from user-supplied, digest-verified internal ROM dumps
//! \[1]\[10]. Two logical roles are required before construction: a 128 KiB
//! program ROM (`snes-st018-program`) and a 32 KiB data ROM
//! (`snes-st018-data`), verified against the exact SHA-1 and SHA-256 digests
//! recorded in `corpus/firmware/snes-inventory.toml` \[11]. Missing, truncated,
//! or mismatched firmware returns a typed diagnostic; silent HLE is forbidden
//! \[1]. No firmware or ROM bytes are stored in this repository \[1].
//!
//! **Shared `crates/top-arm` reuse.** `TopEmu` already implements a reusable
//! little-endian ARM core in `crates/top-arm` (`ARMv4T` today, with the
//! `ARMv3` specification in `crates/top-arm/src/armv3.rs` for 3DO ARM60)
//! \[9]\[12]. As detailed in behaviour note 9, ST018 should **reuse
//! `crates/top-arm`** via a compact `ArmV3` architecture profile parameter
//! rather than duplicating an ARM CPU inside `top-core`.
//!
//! # Register / port map
//!
//! ## S-CPU (host) MMIO ports (`$00–$3F,$80–$BF:$3800–$38FF`)
//!
//! Decoded on `(addr & $FF06)` (`A0` ignored; `$3800–$3807` mirrored through
//! `$38FF`; consensus on port offsets and `addr & $FF06` \[2]\[3]\[4]\[5],
//! single-source aperture width divergence in U-3059). S-CPU accesses in
//! `$3000–$3FFF` run at Fast bus speed (6 master clocks, ~3.58 MHz NTSC)
//! \[2]\[10].
//!
//! ```text
//! Offset  Mask $FF06  Read (S-CPU)                                 Write (S-CPU)
//! $3800   $3800       Clear STAT.0; return ARM->SNES data latch    Ignored (no effect)
//! $3802   $3802       Clear STAT.2 (ack flag); return open bus*    Latch byte to SNES->ARM; set STAT.3
//! $3804   $3804       Return status register (STAT)                ARM reset control (see note 6)
//! $3806   $3806       No side effect; return open bus*             Ignored (no effect)
//! ```
//!
//! `*` Open-bus / empty-latch return values diverge across references: Mesen2
//! returns S-CPU MDR open bus on `$3802`/`$3806` and returns the last latched
//! byte on `$3800` even when `STAT.0 == 0` \[2]; ares and bsnes v115 return
//! `$00` on `$3802`/`$3806` and on `$3800` when `STAT.0 == 0` \[3]\[4]; MAME
//! returns `$FF` on `$3802`/`$3806` and the latched byte on `$3800` \[5]
//! (U-3059).
//!
//! ## Shared status register (`$3804.R` on S-CPU, `$4000_0020.R` on ARM)
//!
//! Bits 0, 2, 3, and 7 are consensus across Mesen2, ares, bsnes v115, MAME,
//! and nocash \[2]\[3]\[4]\[5]\[7]. Bits 1, 4, 5, and 6 are unverified on
//! hardware and read `0` in all four emulators (U-3057).
//!
//! ```text
//! Bit  Mask  Name          Meaning (0 / 1)                                     Confidence
//! 7    $80   READY         0 = ARM held in reset / booting, 1 = ARM ready      consensus [2][3][4][5][7]
//! 6    $40   BUSY/UNUSED   0 in all emulators; nocash notes [$FF41]-gated bit  single-source (fullsnes) [7], U-3057
//! 5    $20   VEC_REDIRECT  0 in all emulators; nocash notes $6000_00xx vector  single-source (fullsnes) [7], U-3057
//! 4    $10   FATAL         0 in all emulators; nocash notes fatal error flag   single-source (fullsnes) [7], U-3057
//! 3    $08   CPU_TO_ARM    1 = S-CPU wrote $3802, unread by ARM at $4000_0010  consensus [2][3][4][5][7]
//! 2    $04   SIGNAL / ACK  1 = ARM wrote $4000_0010, unacked by S-CPU $3802.R  consensus [2][3][4][5][7]
//! 1    $02   UNKNOWN       0 in all emulators; undocumented                    unknown, U-3057
//! 0    $01   ARM_TO_CPU    1 = ARM wrote $4000_0000, unread by S-CPU at $3800  consensus [2][3][4][5][7]
//! ```
//!
//! ## ARM-side 32-bit address map
//!
//! Mapped in eight 512 MiB windows (all multi-byte values little-endian).
//!
//! ```text
//! Region                     Size     Mirror mask  ARM Read (Mesen2 [2] / ares+bsnes [3][4])   ARM Write
//! $0000_0000–$1FFF_FFFF*     128 KiB  & $0001_FFFF Program ROM (32-bit / 8-bit)                Ignored
//! $2000_0000–$3FFF_FFFF*     —        —            $0000_0000 / pipeline.fetch (U-3056)        Ignored
//! $4000_0000–$5FFF_FFFF*     64 B     & $0000_003F Host-bridge I/O (table below)               Host-bridge I/O
//! $6000_0000–$7FFF_FFFF*     —        —            $0000_0000 / $4040_4001 (U-3056)            Ignored
//! $8000_0000–$9FFF_FFFF*     —        —            $0000_0000 / pipeline.fetch (U-3056)        Ignored
//! $A000_0000–$BFFF_FFFF*     32 KiB   & $0000_7FFF Data ROM (8-bit HW bus; see note 3)         Ignored
//! $C000_0000–$DFFF_FFFF*     —        —            $0000_0000 / pipeline.fetch (U-3056)        Ignored
//! $E000_0000–$FFFF_FFFF*     16 KiB   & $0000_3FFF Internal work RAM (volatile, R/W)           Work RAM (R/W)
//! ```
//!
//! `*` Decode granularity diverges: ares and bsnes v115 switch on
//! `addr & $E000_0000` (each region spans 512 MiB) \[3]\[4]; Mesen2 switches
//! on `addr >> 28` (only even top nibbles `$0/$4/$A/$E` hit, while odd top
//! nibbles `$1/$3/$5/$7/$9/$B/$D/$F` fall through to `0`) \[2]; MAME maps only
//! the unmirrored base spans (`$0000_0000..=$0001_FFFF`,
//! `$4000_0000..=$4000_002F`, `$A000_0000..=$A000_7FFF`,
//! `$E000_0000..=$E000_3FFF`) \[5] (U-3056).
//!
//! ## ARM-side I/O aperture (`$4000_0000` region, decoded on `addr & $3F`)
//!
//! ```text
//! Offset  ARM Read                                     ARM Write (low byte bits 7:0)
//! +$00    $00 (no side effect)                         Latch byte to ARM->SNES; set STAT.0
//! +$10    Clear STAT.3; return SNES->ARM data latch*   Set STAT.2 (signal/flag to S-CPU; value ignored)
//! +$20    Return status register (STAT)                Ignored in Mesen2/MAME; timer latch [7:0] in ares/bsnes (U-3057)
//! +$24    $00                                          Ignored in Mesen2/MAME; timer latch [15:8] in ares/bsnes (U-3057)
//! +$28    $00                                          Ignored in Mesen2/MAME; timer latch [23:16] in ares/bsnes (U-3057)
//! +$2A    $00                                          Ignored in Mesen2 (commented unknown); unmapped in ares/bsnes (U-3057)
//! +$2C    $00                                          Ignored in MAME; reload timer in ares/bsnes (U-3057)
//! Other   $00                                          Ignored
//! ```
//!
//! `*` On ARM reads from `$4000_0010` when `STAT.3 == 0`, Mesen2 and MAME
//! return the stored latch byte \[2]\[5], whereas ares and bsnes v115 return
//! `$00` \[3]\[4] (U-3059).
//!
//! ## Cartridge board memory map (`SHVC-1DE3B-01`)
//!
//! ```text
//! S-CPU banks : offset          Target                                  Notes
//! $00–$7D,$80–$FF : $8000–$FFFF 512 KiB LoROM (shvc-a2mj-0.u1)          16 banks mirrored across upper windows
//! $40–$6F,$C0–$EF : $0000–$7FFF LoROM lower mirror (board-dependent)    ares ARM-LOROM-RAM [3]
//! $70–$7D,$F0–$FF : $0000–$FFFF 8 KiB battery-backed SRAM (U2)          Mirrored every 8 KiB [3][6]
//! $00–$3F,$80–$BF : $3800–$38FF ST018 host MMIO ($3800/$3802/$3804)     6-clock Fast access [2][3][5]
//! ```
//!
//! ## Verified firmware role inventory (Epic #651 D6)
//!
//! Digests copied from `corpus/firmware/snes-inventory.toml` \[11] (zero raw
//! firmware bytes). Both split roles and an explicit combined 160 KiB
//! (`0x28000`) split recipe (`[0x00000..0x20000]` program +
//! `[0x20000..0x28000]` data) must verify each extracted role against these
//! digests before device construction \[1]\[10].
//!
//! ```text
//! Role ID             Size (bytes)  SHA-1                                     SHA-256
//! snes-st018-program  131,072       388e3721b94cd074d6ba0eca8616523d2118a6c3  6cceff3c6945bb2672040066d218efcd2f31492f3f5c28916c8e53435c2c887e
//! snes-st018-data      32,768       b19c0f8f207d62fdabf4bf71442826063bccc626  c67032238b7182696cb80cf41b61bacda91adb2120b5370bea20c9dbf5cc79b8
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`ARMv3` core profile, endianness, pipeline, and ISA boundaries.**
//!    The ST018 executes 32-bit little-endian (`BIGEND = 0`) ARM instructions
//!    with 32-bit program counter addressing, separate `CPSR`/`SPSR` status
//!    registers, a three-stage fetch/decode/execute pipeline (`R15` reads as
//!    `pc + 8` normally and `pc + 12` for register-shifted data processing and
//!    `STR`/`STM` of `R15`), and the standard ARM vector table starting at
//!    `$0000_0000` (reset enters Supervisor mode `SVC32` with `I = 1, F = 1`,
//!    fetching from `$0000_0000`) (consensus \[2]\[3]\[4]\[5]\[7], official for
//!    `ARMv3` \[9]). No external IRQ or FIQ source is wired into the ARM core
//!    by any emulator (the firmware polls `$4000_0020` in software)
//!    (consensus \[2]\[3]\[4]\[5]).
//!
//!    Architectural `ARMv3` (as documented for ARM60 in `top-arm::armv3` \[9])
//!    has **no Thumb state** (`CPSR[5]` reserved, no `BX`), **no halfword or
//!    signed byte/halfword transfers** (`LDRH`/`STRH`/`LDRSB`/`LDRSH`), **no
//!    64-bit long multiplies** (`UMULL`/`UMLAL`/`SMULL`/`SMLAL`), **no
//!    `System` mode** (`M[4:0] = 11111`), and a **2-bit Booth multiplier**
//!    costing `1S + mI` (`1 <= m <= 16`, all-zero early termination only, no
//!    extra `+1I` on `MLA`) \[9] (official for ARM60). nocash confirms that the
//!    ST018 firmware uses `ARMv3` 32-bit PC and `CPSR` and never uses `ARMv4`
//!    features (`BX`, `LDRH`, `Thumb`, `System` mode) \[7] (single-source
//!    `fullsnes`).
//!
//!    *Emulator divergences (tracked in U-3055 and U-1022)*:
//!    - **Mesen2** (`ArmV3Cpu.cpp:25–83,404–556,826–839`, `St018.cpp:175–192`)
//!      adapts its GBA `ARM7TDMI` decoder: it omits Thumb, `BX`, and halfword
//!      transfers and forces `M[4] = 1` (preventing 26-bit modes), **but**
//!      retains `Mode::System`, retains `UMULL`/`UMLAL`/`SMULL`/`SMLAL`, uses
//!      the GBA 8-bit multiplier cycle model (`1..=4` + `+1I` on `MLA`), and
//!      omits unaligned word `LDR` right-rotation (`St018::ReadCpu` masks
//!      `addr & !3` without rotating) \[2] (single-source Mesen2).
//!    - **ares** and **bsnes v115** inherit `ARM7TDMI`, force `CPSR.T = 0`
//!      before each instruction, keep `ARMv4` opcodes reachable if executed,
//!      and perform standard ARM unaligned word `LDR` right-rotation \[3]\[4].
//!    - **MAME 0.289** instantiates `ARM7` with a `TODO: ARMv3` comment \[5].
//!    - **Contract**: Target the architectural little-endian `ARMv3` profile
//!      (`BIGEND = 0`, `PROG32 = 1`, `DATA32 = 1`, no Thumb/`BX`/`Half`/`MulLong`/
//!      `System`, 2-bit Booth `1S + mI`, standard ARM unaligned `LDR`/`SWP`
//!      right-rotation and word-aligned `STR`), recording the Mesen2
//!      differences for differential-oracle comparison until hardware probes
//!      settle U-3055 and U-1022.
//!
//! 2. **Clock source, timebase, and scheduling cadence.**
//!    The `SHVC-1DE3B-01` PCB carries an independent `21.44 MHz` oscillator
//!    (`X1`, marked `[M]21440C`) \[7]\[8] (hw-measured PCB marking / single-source
//!    survey). ares, bsnes v115, and MAME all clock the ST018 at `21,440,000 Hz`
//!    (consensus among non-Mesen2 references \[3]\[4]\[5]). Mesen2 instead
//!    runs the ST018 cycle counter directly on the console master clock
//!    (`21,477,270 Hz` NTSC nominal in Mesen2; 1:1 with `GetMasterClock()`)
//!    \[2] (single-source Mesen2).
//!
//!    All four emulators charge a placeholder **1 ARM cycle per memory read,
//!    memory write, or internal/idle cycle** with zero region-dependent wait
//!    states (`St018.cpp:177,259,310`, `armdsp/memory.cpp:5,9,50`)
//!    (consensus placeholder \[2]\[3]\[4]\[5], explicitly noted as unverified
//!    in \[3]\[4]\[7]; U-3056). Following M-SNES policy D1 and `top-cart`
//!    \[1]\[10], adopt Mesen2's master-clock-locked cadence as the default
//!    differential baseline while keeping the `21,440,000 Hz` discrete
//!    oscillator rate representable as an explicit clock profile once hardware
//!    measurements settle U-1576 and U-3056.
//!
//! 3. **ARM-side 32-bit address map, bus widths, mirroring, and misaligned
//!    access.**
//!    The ARM core addresses three internal memory blocks and one I/O block:
//!    - `$0000_0000`: 128 KiB program ROM (`addr & 0x0001_FFFF`), read-only,
//!      32-bit bus; writes ignored (consensus \[2]\[3]\[4]\[5]\[7]).
//!    - `$4000_0000`: host-bridge I/O registers (`addr & 0x3F`)
//!      (consensus \[2]\[3]\[4]\[5]\[7]).
//!    - `$A000_0000`: 32 KiB data ROM (`addr & 0x0000_7FFF`), read-only;
//!      writes ignored (consensus \[2]\[3]\[4]\[5]\[7]). nocash observes that
//!      the hardware bus to the 32 KiB data ROM is 8-bit and that the retail
//!      firmware performs only 8-bit (`LDRB`) reads there; what silicon
//!      returns on a 32-bit (`LDR`) read is unknown \[7] (U-3056). Mesen2,
//!      ares, bsnes v115, and MAME assemble 32-bit little-endian words across
//!      four consecutive bytes in `$A000_0000` (consensus \[2]\[3]\[4]\[5]).
//!    - `$E000_0000`: 16 KiB volatile internal work RAM (`addr & 0x0000_3FFF`),
//!      32-bit and 8-bit read/write (consensus \[2]\[3]\[4]\[5]\[7]).
//!      Misaligned 32-bit `STR` writes mask the address to `addr & !3` (nocash
//!      notes a retail firmware bug that executes a misaligned word `STR` at
//!      offset `+2` expecting word alignment; consensus \[2]\[3]\[4]\[5]\[7]).
//!      Power-on contents of the 16 KiB work RAM follow the console's
//!      deterministic RAM initialization policy (zero-filled in the Mesen2
//!      default profile; randomized on power/reset in ares/bsnes)
//!      \[2]\[3]\[4]\[10].
//!
//!    *Unmapped regions and high-bit mirroring divergence (U-3056)*:
//!    - Mesen2 switches on `addr >> 28` and returns `0` for `$2000_0000`,
//!      `$6000_0000`, `$8000_0000`, `$C000_0000`, and all odd top nibbles
//!      (`$1/$3/$5/$7/$9/$B/$D/$F`) \[2] (single-source Mesen2).
//!    - ares and bsnes v115 switch on `addr & 0xE000_0000` (so each of the
//!      eight regions repeats across a full 512 MiB window), return the
//!      currently prefetched instruction word on `$2000_0000`, `$8000_0000`,
//!      and `$C000_0000`, and return constant `$4040_4001` on `$6000_0000`
//!      \[3]\[4] (shared-lineage consensus).
//!    - MAME maps only exact unmirrored base lengths and leaves unmapped gaps
//!      to MAME's default bus handler \[5].
//!    - nocash hypothesizes `$6000_0000` is an absent external ROM/EPROM
//!      aperture used when `STAT.5` redirects exceptions \[7].
//!    - **Contract**: Follow Mesen2's baseline (return `0` on unmapped reads,
//!      ignore writes) until hardware probes settle U-3056.
//!
//! 4. **Program ROM (128 KiB) and Data ROM (32 KiB) roles and D6 firmware
//!    binding.**
//!    Per Epic #651 D6 \[1] and the SNES cartridge content spec \[10]:
//!    - The ST018 requires two verified immutable ROM inputs:
//!      `snes-st018-program` (exactly `131,072` bytes, mapped at `$0000_0000`)
//!      and `snes-st018-data` (exactly `32,768` bytes, mapped at `$A000_0000`)
//!      \[11].
//!    - User dumps supplied as split files (`st018.program.rom` +
//!      `st018.data.rom`) or as a combined 160 KiB (`163,840`-byte) image
//!      (`st018.rom` / `ST018 (Japan) (Enhancement Chip).bin`, where bytes
//!      `0x00000..0x20000` are program ROM and `0x20000..0x28000` are data
//!      ROM) are normalized through an explicit, verified split recipe; **each
//!      extracted role must independently match its exact byte length and
//!      SHA-1/SHA-256 digest** before constructing the device \[1]\[10]\[11].
//!    - Unlike Mesen2 (which prompts for `st018.rom` by size `0x28000` alone
//!      and continues with uninitialized/zero ROM on failure \[2]), MAME
//!      (which also strips an appended `0x28000` tail from a cartridge image
//!      \[5]), and ares (which embeds a fallback firmware image \[3]), `TopEmu`
//!      **never bundles firmware**, **never strips an undeclared appended
//!      tail**, and **always returns a typed diagnostic**
//!      ([`St018FirmwareError`]) on missing, wrong-length, or digest-mismatched
//!      roles \[1]\[10]. Silent HLE is forbidden \[1].
//!
//! 5. **Host interface (`$3800–$3804`), bidirectional latches, and status
//!    register.**
//!    Communication between the 65C816 S-CPU and the ST018 ARM core passes
//!    through **two independent single-byte (1-deep) directional mailbox
//!    latches** (not multi-entry FIFOs) plus a 1-bit ARM-to-SNES signal/ack
//!    flag (consensus \[2]\[3]\[4]\[5]\[7]):
//!    - **S-CPU → ARM (`$3802.W` → `$4000_0010.R`, flag `STAT.3`)**:
//!      - S-CPU write to `$3802` stores the byte in the CPU-to-ARM latch and
//!        sets `STAT.3 = 1`. Writing while `STAT.3 == 1` overwrites the
//!        latched byte without stalling either CPU (consensus
//!        \[2]\[3]\[4]\[5]).
//!      - ARM read from `$4000_0010` clears `STAT.3 = 0` and returns the
//!        latched byte (Mesen2/MAME even when `STAT.3 == 0` \[2]\[5];
//!        ares/bsnes return `$00` when `STAT.3 == 0` \[3]\[4]; U-3059).
//!    - **ARM → S-CPU (`$4000_0000.W` → `$3800.R`, flag `STAT.0`)**:
//!      - ARM write to `$4000_0000` stores the low 8 bits in the ARM-to-CPU
//!        latch and sets `STAT.0 = 1`. Writing while `STAT.0 == 1` overwrites
//!        the latched byte (consensus \[2]\[3]\[4]\[5]).
//!      - S-CPU read from `$3800` clears `STAT.0 = 0` and returns the latched
//!        byte (Mesen2/MAME even when `STAT.0 == 0` \[2]\[5]; ares/bsnes
//!        return `$00` when `STAT.0 == 0` \[3]\[4]; U-3059).
//!    - **ARM → S-CPU signal/ack flag (`$4000_0010.W` → `$3802.R`, flag
//!      `STAT.2`)**:
//!      - Any ARM write to `$4000_0010` (data value ignored) sets `STAT.2 = 1`
//!        (consensus \[2]\[3]\[4]\[5]\[7]).
//!      - S-CPU read from `$3802` clears `STAT.2 = 0` and returns open bus in
//!        Mesen2 \[2] (`$00` in ares/bsnes \[3]\[4], `$FF` in MAME \[5];
//!        U-3059).
//!      - nocash notes `ST018` pin 12 connects to SNES cartridge `/IRQ` and
//!        may mirror `STAT.2`, but observes that *Hayazashi Nidan Morita
//!        Shougi 2* has a defective IRQ handler lacking acknowledgement and
//!        polls `STAT.2` instead \[7]. No emulator drives SNES `/IRQ` from
//!        `STAT.2` (consensus baseline \[2]\[3]\[4]\[5]; U-3059).
//!    - **Status register (`$3804.R` / `$4000_0020.R`)**:
//!      Both CPUs observe `(STAT.7 << 7) | (STAT.3 << 3) | (STAT.2 << 2) |
//!      STAT.0` (consensus \[2]\[3]\[4]\[5]). Bits 1, 4, 5, and 6 read `0`
//!      (U-3057).
//!    - **ARM writes to `$4000_0020..$4000_002C`**:
//!      Mesen2 ignores `$4000_0020/$24/$28/$2A` as unknown \[2]; MAME maps
//!      `$4000_0020..$4000_002F` as no-op writes \[5]; ares and bsnes v115
//!      latch a 24-bit value across `$4000_0020/$24/$28` and reload a
//!      countdown timer on `$4000_002C` that produces no observable side
//!      effect on underflow \[3]\[4]; nocash labels `$4000_0020/$24/$28/$2C`
//!      as Config 1–4 \[7]. Contract: treat writes in `$4000_0020..$4000_002F`
//!      as no-ops until U-3057 is settled on hardware.
//!    - **Host decode aperture and bus mirroring**:
//!      All references decode port selection on `addr & $FF06` (`A0` ignored,
//!      so `$3800/$3801`, `$3802/$3803`, `$3804/$3805`, `$3806/$3807` alias
//!      in pairs and repeat every 8 bytes across `$3800–$38FF` in banks
//!      `$00–$3F` and `$80–$BF`) (consensus \[2]\[3]\[4]\[5]). Mesen2 registers
//!      its handler over `$3000–$3FFF` and returns S-CPU open bus outside
//!      `$38xx`, which is externally identical to claiming `$3800–$38FF` and
//!      leaving `$3000–$37FF`/`$3900–$3FFF` unclaimed as console open bus
//!      (U-3059).
//!    - **Debugger peeks**: Side-effect-free `peek` on `$3800`/`$3802`/`$3804`
//!      and ARM `$4000_0010`/`$4000_0020` must return current latch/status
//!      bytes **without** clearing `STAT.0`/`STAT.2`/`STAT.3` and **without**
//!      advancing the ARM clock (consensus \[2]\[5]).
//!
//! 6. **Reset control (`$3804.W`), startup delay, and console `/RESET`
//!    semantics.**
//!    References diverge substantially on reset edges, `STAT.7` latency, and
//!    state cleared by reset (tracked in U-3058):
//!    - **Mesen2** (`St018.cpp:54–69,122–128,313–320`) \[2] (single-source
//!      Mesen2):
//!      - S-CPU write to `$3804` sets `ArmReset = (value != 0)`.
//!      - While `ArmReset == true`, ARM execution is halted (its cycle counter
//!        advances to the master clock without executing instructions) and
//!        `STAT.7 = 0`.
//!      - On the release transition (`ArmReset: true -> false`, i.e. writing
//!        `$00` while held in reset), Mesen2 calls `ArmV3Cpu::PowerOn(true)`
//!        (zeroing ARM registers, entering `SVC32` with `I=1, F=1`, refilling
//!        pipeline from `$0000_0000`, preserving `CycleCount`). `STAT.7`
//!        immediately reads `1` (`!ArmReset`) with zero startup delay.
//!      - Mailbox flags (`STAT.0`, `STAT.2`, `STAT.3`) and 16 KiB work RAM are
//!        not cleared by `$3804.W`.
//!      - **Mesen2 console-reset defect**: `St018::Reset()` is empty while
//!        `SnesMemoryManager::Reset()` zeroes `_masterClock`, leaving the
//!        ARM's `CycleCount` ahead of `_masterClock` after a console soft
//!        reset until `_masterClock` catches up \[2]. `TopEmu` must **not**
//!        reproduce this clock-skew stall.
//!    - **ares** and **bsnes v115** (`armdsp.cpp:21–33,47–66`, `io.cpp:39–43`)
//!      \[3]\[4] (shared-lineage consensus):
//!      - Mask `value & 1`; trigger `reset()` on the `0 -> 1` assertion edge,
//!        clearing `ready`, `signal`, `cputoarm.ready`, `armtocpu.ready`, and
//!        timer state.
//!      - After `$3804` bit 0 returns to `0`, the ARM executes a `65,536`-
//!        clock reset-sequence delay before setting `STAT.7 = 1` and fetching
//!        the first instruction.
//!      - Console Reset runs `armdsp.power()`, randomizing 16 KiB work RAM and
//!        re-running the `65,536`-clock boot delay.
//!    - **MAME 0.289** (`st018.cpp:43–48,69–75,138–141`) \[5]:
//!      - Masks `BIT(value, 0)`, drives `INPUT_LINE_RESET` directly, reports
//!        `STAT.7 = !m_copro_reset` (zero delay), leaves mailbox latches
//!        intact on `$3804.W`, and clears `m_signal` and `m_copro_reset` on
//!        `device_reset()`.
//!    - **nocash `fullsnes`** \[7]: annotates `$3804.W` as `$00` normal,
//!      `$01` hard reset, `$FF` soft reset (`?`).
//!    - **Contract**: Adopt Mesen2's `$3804.W` contract (`ArmReset = value != 0`,
//!      halt while held, reset ARM core on release to `$00`, immediate
//!      `STAT.7 = !ArmReset`, mailbox latches and 16 KiB work RAM preserved
//!      across `$3804.W`), and on console `/RESET` cleanly re-anchor the ST018
//!      cycle timeline to the console reset epoch while resetting the ARM core
//!      and host-bridge flags (preserving work RAM across warm reset or
//!      following board reset policy; U-3058).
//!
//! 7. **Conservative S-CPU ↔ ST018 synchronization contract.**
//!    Neither CPU inserts hardware wait states on the other's bus during
//!    mailbox accesses (no S-CPU `RDY` stall or ARM `nWAIT` handshaking is
//!    modeled in any reference; consensus \[2]\[3]\[4]\[5]). Following Epic
//!    #651's conservative synchronization rule \[1]:
//!    - **Synchronize ST018 up to the exact S-CPU master timestamp before
//!      evaluating every S-CPU read or write targeting `$3800–$38FF`**
//!      (including A-bus DMA/HDMA transfers targeting `$3800–$38FF`, if any).
//!      This matches Mesen2 (`Run()` at entry to `Read` and `Write` \[2]) and
//!      ares/bsnes (`cpu.synchronize(*this)` at entry to `read` and `write`
//!      \[3]\[4]) (consensus).
//!    - **Synchronize at end-of-frame, savestate/rewind cuts, console Reset,
//!      and debugger stop boundaries** so the ST018 never drifts arbitrarily
//!      far behind the S-CPU during long S-CPU-only stretches (consensus
//!      \[2]\[3]\[4]).
//!    - **No speculative lookahead** across unverified boundaries: ADR-0008
//!      lookahead may only be added later if proven identical at irregular
//!      cuts \[1].
//!    - **Instruction-boundary catch-up**: Catching up to `target_cycle`
//!      executes whole ARM instructions while `arm_cycles < target_cycle`
//!      (so `arm_cycles` may overshoot `target_cycle` by at most one ARM
//!      instruction's cycle count, matching Mesen2 `St018.cpp:67–69` \[2]).
//!      Because `top-core` is strictly deterministic, no wall-clock time,
//!      host thread timing, or host RNG may enter ST018 scheduling or RAM
//!      initialization \[1].
//!
//! 8. **Retail title and `SHVC-1DE3B-01` board profile.**
//!    *Hayazashi Nidan Morita Shougi 2* (`SHVC-A2MJ-JPN`, PCB `SHVC-1DE3B-01`)
//!    is the sole retail cartridge containing the ST018 \[6]\[7]\[8]. Key
//!    board and software-visible characteristics:
//!    - **Cartridge wiring**: 512 KiB `LoROM` mask ROM (`U1`), 8 KiB
//!      battery-backed SRAM (`U2`, CR2032T + `MM1026`), `74LS139A` address
//!      decoder (`U4`), `FA11B` NTSC CIC (`U6`), and `ST018` (`U3`) with its
//!      `21.44 MHz` oscillator (`X1`) \[6]\[7]\[8].
//!    - **Board identification**: Resolved via Epic #651 D8 precedence
//!      (explicit board > verified manifest > verified canonical PRG hash
//!      `b291ada870b9ec09326cd2f9470ea1519cbaa2e9` > header fallback `$FFD5 =
//!      $30`, `$FFD6 = $F5`, `$FFBF = $02`) \[1]\[10].
//!    - **Observable host/firmware command protocol (documentation only)**:
//!      nocash documents the high-level byte command protocol implemented by
//!      the retail ST018 mask ROM (commands `$A0–$B7`, `$F1–$F6`, including
//!      self-tests `$F1`/`$F2`, version queries `$A1`/`$A2`, board upload
//!      `$AA`, AI move queries `$A8`/`$A9`/`$AE`/`$B1–$B7`, and debug
//!      memory/ROM commands `$A3–$A5`/`$F3–$F6`) \[7]. `TopEmu` **never**
//!      implements HLE for these commands; they execute organically on the
//!      LLE `ARMv3` core from the user's verified program and data ROM dumps
//!      \[1].
//!
//! 9. **Concrete reuse assessment of `crates/top-arm`.**
//!    Inspection of `crates/top-arm` (`src/lib.rs`, `src/cpu.rs`, `src/arm.rs`,
//!    `src/alu.rs`, `src/bus.rs`, and `src/armv3.rs` \[9]\[12]) shows that
//!    `top-arm` already implements the vast majority of what ST018 needs, and
//!    ADR-0026 explicitly designates `top-arm::armv3` as the shared `ARMv3`
//!    core for both 3DO ARM60 and SNES ST018 \[13].
//!
//!    ```text
//!    Dimension            top-arm today (ARMv4T)        3DO ARM60 (armv3.rs)        SNES ST018 (this spec)
//!    Endianness (BIGEND)  Little-endian (0)             Big-endian (1)              Little-endian (0)
//!    Address width        32-bit only (M[4] forced 1)   PROG32=1, DATA32=1 (+26b)   PROG32=1, DATA32=1 (U-1022)
//!    Thumb / BX           Enabled (BIT_T, thumb.rs)     Absent (no T bit, no BX)    Absent (no T bit, no BX)
//!    Halfword / signed    Enabled (Class::Half)         Absent                      Absent
//!    64-bit MUL (MULL)    Enabled (Class::MulLong)      Absent                      Absent (Mesen2 divergence, U-3055)
//!    System mode (0x1F)   Enabled (Mode::System)        Absent (invalid mode)       Absent (Mesen2 divergence, U-3055)
//!    Multiply timing      8-bit (1..=4 + 1I on MLA)     2-bit Booth 1S+mI (1..=16)  2-bit Booth 1S+mI (U-3055)
//!    MUL Rd == Rm         Normal multiply               MUL -> 0 (ARM60 §4.6.1)     ARMv3 rule (U-3055)
//!    Coprocessors         All trap to Undefined ($04)   All trap to Undefined ($04) All trap to Undefined ($04)
//!    LDR/SWP unaligned    ROR by 8*(addr & 3)           ROR by 8*(addr & 3)         ROR by 8*(addr & 3) (Mesen2 skips)
//!    STR unaligned        Aligned word via Bus          Aligned word (BWACC U-1016) Aligned word (firmware bug note 3)
//!    SWP LOCK pin         lock=true on read & write     LOCK=1 on read & write      LOCK unused internally
//!    Bus abort / LATEABT  No fault return (U-1462)      Prefetch + LATEABT=1 abort  No external abort generator
//!    Bus trait            Bus::cycle(Cycle, u32) -> u32 Resumable + fault/receipts  Bus::cycle(Cycle, u32) -> u32
//!    Savestate            Pod on top_arm::State         Pod + resumable fields      Pod on top_arm::State
//!    ```
//!
//!    **Concrete gaps in `crates/top-arm` as currently merged**:
//!    - `arm.rs:48–106` (`classify` / `TABLE`) decodes `Class::Bx`,
//!      `Class::Half`, and `Class::MulLong` unconditionally; an `ARMv3` decode
//!      table (or profile gate) must map them to `Class::Undefined` (and mask
//!      `CPSR[5]` to `0` so `exec_thumb` is unreachable).
//!    - `cpu.rs:20–42,217–223` (`Mode::from_bits`, `set_cpsr`) accepts
//!      `Mode::System` (`0x1F`) and forces `value | 0x10`; `ARMv3` rejects
//!      `0x1F` and parameterizes 26-bit mode eligibility via `ArmV3Config`.
//!    - `alu.rs:60–78` and `arm.rs:373–394` (`multiply_cycles`, `arm_mul`)
//!      implement the ARM7TDMI 8-bit early-termination schedule (`1..=4`,
//!      `+1I` for `MLA`); `ARMv3` needs a 2-bit Booth helper (`1..=16`, no
//!      extra `+1I` for `MLA`, all-zero early exit only) and the `Rd == Rm`
//!      rule (`armv3.rs` note 2).
//!    - `bus.rs:58–68` (`Bus::cycle`) already fits ST018 cleanly with zero
//!      modification: ST018's `Bus` adapter can count 1 cycle per `cycle()`
//!      call (returning right-justified bytes/words from program ROM, data
//!      ROM, work RAM, or `$4000_0000` I/O) and drive `Cpu::step(&mut bus,
//!      Lines::default())`. If `top-arm::armv3` lands for 3DO first (issue
//!      #582, adding `ArmV3Config { big_endian, prog32, data32, late_abort }`
//!      and optional abort/resumable hooks), ST018 simply instantiates it
//!      with `big_endian: false, prog32: true, data32: true, late_abort:
//!      false` and never signals bus aborts.
//!
//!    **Recommendation**: **Reuse `crates/top-arm` directly** via a small
//!    architecture profile parameter (`ArmProfile::ArmV4T` vs
//!    `ArmProfile::ArmV3(ArmV3Config)`). Do **not** fork or reimplement an
//!    ARM core inside `top-core::snes::chips::st018`. Keep all SNES-specific
//!    state (128 KiB program ROM view, 32 KiB data ROM view, 16 KiB work RAM,
//!    `$4000_0000` internal I/O, `$3800–$3804` S-CPU bridge, clock adapter,
//!    and firmware role binding) inside `crates/top-core/src/snes/chips/st018.rs`.
//!
//! # Known unknowns
//!
//! - `U-3055` — ST018 `ARMv3` silicon profile (2-bit Booth vs 8-bit multiply,
//!   `MULL`/`MLAL`, coprocessors, unaligned `LDR`/`STR`, `PROG32`/`DATA32`/
//!   `LATEABT`).
//! - `U-3056` — ST018 internal ARM bus wait states, 8-bit data ROM word-read
//!   semantics, high-bit mirroring, and unmapped regions (`$2000_0000`,
//!   `$6000_0000`, `$8000_0000`, `$C000_0000`).
//! - `U-3057` — ARM writes to `$4000_0020..$4000_002C` (24-bit timer vs
//!   config registers) and silicon definitions of status bits 1, 4, 5, and 6.
//! - `U-3058` — `$3804.W` reset encoding (`$00`/`$01`/`$FF` vs bit 0 vs
//!   non-zero), `STAT.7` ready delay (instant vs 65,536 cycles), latch/RAM
//!   preservation across `$3804.W` and console `/RESET`.
//! - `U-3059` — `U4` (`74LS139A`) exact S-CPU decode aperture, empty-mailbox
//!   and `$3802`/`$3806` read values, and whether `STAT.2` drives SNES
//!   cartridge `/IRQ` via pin 12.
//! - Cross-references to earlier epics/specs:
//!   - `U-1022` — 26-bit mode usage on 3DO and ST018 `PROG32`/`DATA32`/
//!     `LATEABT` pin strapping (`crates/top-arm/src/armv3.rs`).
//!   - `U-1576` — Measured ST011 and ST018 execution clocks relative to board
//!     oscillators (`crates/top-cart/src/snes/mod.rs`).
//!
//! # References
//!
//! 1. `TopEmu` M-SNES epic and Stage 1 brief,
//!    <https://github.com/Tower-of-Power/topemu/issues/651> (binding decisions
//!    D1–D12, particularly D1, D6, D8, D10),
//!    <https://github.com/Tower-of-Power/topemu/issues/920> (S-SNES-ST018),
//!    and <https://github.com/Tower-of-Power/topemu/issues/939> (X8-SNES-ST018).
//! 2. `SourMesen`, Mesen2 pinned commit
//!    `20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//!    <https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb>:
//!    `Core/SNES/Coprocessors/ST018/St018.h:13–70`,
//!    `Core/SNES/Coprocessors/ST018/St018.cpp:13–331`,
//!    `Core/SNES/Coprocessors/ST018/St018Types.h:6–16`,
//!    `Core/SNES/Coprocessors/ST018/ArmV3Types.h:6–103`,
//!    `Core/SNES/Coprocessors/ST018/ArmV3Cpu.h:18–149`,
//!    `Core/SNES/Coprocessors/ST018/ArmV3Cpu.cpp:1–913`,
//!    `Core/SNES/BaseCartridge.cpp:280–305,560–562`,
//!    `Core/SNES/SnesMemoryManager.cpp:79–86`,
//!    `Core/Shared/FirmwareHelper.h:145–165`.
//! 3. ares contributors, ares pinned commit
//!    `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!    <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>:
//!    `ares/sfc/coprocessor/armdsp/armdsp.hpp:1–72`,
//!    `ares/sfc/coprocessor/armdsp/armdsp.cpp:1–67`,
//!    `ares/sfc/coprocessor/armdsp/memory.cpp:1–91`,
//!    `ares/sfc/coprocessor/armdsp/io.cpp:1–44`,
//!    `ares/sfc/cartridge/cartridge.cpp:29,50,77`,
//!    `ares/sfc/cartridge/load.cpp:44,297–325`,
//!    `ares/component/processor/arm7tdmi/memory.cpp:1–42`,
//!    `mia/Database/Super Famicom Boards.bml:604–616`,
//!    `mia/medium/super-famicom.cpp:880–882`.
//! 4. Near, bsnes v115 pinned commit
//!    `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`,
//!    <https://github.com/bsnes-emu/bsnes/tree/v115>:
//!    `bsnes/sfc/coprocessor/armdsp/armdsp.hpp:1–36`,
//!    `bsnes/sfc/coprocessor/armdsp/armdsp.cpp:1–109`,
//!    `bsnes/sfc/coprocessor/armdsp/memory.cpp:1–91`,
//!    `bsnes/sfc/coprocessor/armdsp/registers.hpp:1–22`.
//! 5. MAME 0.289 (`mame0289`),
//!    <https://github.com/mamedev/mame/tree/mame0289>:
//!    `src/devices/bus/snes/st018.h:1–56`,
//!    `src/devices/bus/snes/st018.cpp:1–157`,
//!    `src/devices/bus/snes/snes_slot.cpp:296,617–622,827–835,1019–1021`,
//!    `src/mame/nintendo/snes.cpp:1204–1207`.
//! 6. MAME 0.289 CC0 SNES software list,
//!    <https://github.com/mamedev/mame/blob/mame0289/hash/snes.xml>,
//!    `hash/snes.xml:171,15381–15412` (`moritas2`, `SHVC-A2MJ-JPN`,
//!    `SHVC-1DE3B-01`).
//! 7. Martin Korth (nocash), *Fullsnes — Nocash SNES Specs*,
//!    <https://problemkaputt.de/fullsnes.txt>,
//!    sections "SNES Memory Map" (`3800h-3804h`), "SNES Cart Header"
//!    (`F5h.02h`), and "SNES Cart Seta ST018 (pre-programmed ARM CPU)".
//! 8. Snes Central, `SHVC-1DE3B-01` PCB survey and *Hayazashi Nidan Morita
//!    Shougi 2* (`SHVC-A2MJ-JPN`) entry,
//!    <https://snescentral.com/pcblisting.php>; nocash board oscillator survey,
//!    <https://forums.nesdev.org/viewtopic.php?p=120320>.
//! 9. `TopEmu` shared `ARMv3` specification (`ARM60`, Zarlink `DS3553` Issue 4.2
//!    first-hand citations), `crates/top-arm/src/armv3.rs:1–647`.
//! 10. `TopEmu` SNES cartridge content and bus specs,
//!     `crates/top-cart/src/snes/mod.rs:243,275–292,304`,
//!     `crates/top-core/src/snes/cart.rs`, `crates/top-core/src/snes/board.rs`.
//! 11. `TopEmu` SNES firmware role hash inventory,
//!     `corpus/firmware/snes-inventory.toml:147–168` (`snes-st018-program`,
//!     `snes-st018-data`).
//! 12. `TopEmu` shared ARM crate implementation (`ARMv4T` baseline),
//!     `crates/top-arm/src/lib.rs:1–114`, `crates/top-arm/src/bus.rs:1–72`,
//!     `crates/top-arm/src/cpu.rs:1–514`, `crates/top-arm/src/arm.rs:1–660`,
//!     `crates/top-arm/src/alu.rs:1–78`.
//! 13. `TopEmu` ADR-0026 (`3DO as a native family`, shared `top-arm::armv3`
//!     ownership table), `docs/adr/0026-3do-family.md:43`.
//!
//! ## Clean-room provenance
//!
//! Stage 1 author: `gemini-4-neon` (Gemini Neon). Research used source
//! inspection of pinned Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`),
//! ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), bsnes v115
//! (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`), MAME 0.289, nocash
//! `fullsnes`, and Snes Central, under stock accuracy models with zero
//! runtime captures and zero compatibility hacks. `snes9x` was reserved for
//! black-box comparison only; no `snes9x` observation was collected in this
//! pass. No vendor source was opened, and zero firmware or ROM bytes were
//! inspected or copied. **Per `docs/process/CLEAN-ROOM.md` and Epic #651,
//! `gemini-4-neon` is excluded from implementing `#939` (`X8-SNES-ST018`) or
//! any ST018/ARMv3 code derived from this specification.**
//!
//! ## Fixture list
//!
//! All fixtures are project-authored synthetic test harnesses pairing a small
//! 65C816 S-CPU test ROM with synthetic 128 KiB program / 32 KiB data `ARMv3`
//! test images (never retail firmware bytes). `#939` must ship and verify:
//!
//! 1. **Firmware validation and D6 rejection (`st018_firmware_roles`)**:
//!    - Construct an ST018 device with a valid split pair and with a valid
//!      combined 160 KiB (`0x28000`) split recipe whose extracted digests match
//!      the expected role hashes: both succeed.
//!    - Supply (a) missing program ROM, (b) missing data ROM, (c) truncated or
//!      oversized role, (d) single-bit-flipped program ROM, and (e) swapped
//!      program/data roles: each fails before device construction with its
//!      typed [`St018FirmwareError`], never falling back to HLE.
//! 2. **Bidirectional mailbox and flag handshake (`st018_mailbox_roundtrip`)**:
//!    - Synthetic `ARMv3` program polls `$4000_0020` for `STAT.3 == 1`, reads
//!      byte `X` from `$4000_0010` (confirming `STAT.3` clears to `0`), writes
//!      `X ^ 0x5A` to `$4000_0000` (setting `STAT.0 = 1`), and writes `$01` to
//!      `$4000_0010` (setting `STAT.2 = 1`).
//!    - S-CPU writes `X` to `$3802` (and mirror `$3803`, `$3882`), polls
//!      `$3804` until bits 0 and 2 are both set (`$85`), reads `$3800`
//!      (observing `X ^ 0x5A` and `STAT.0` clearing to `$84`), reads `$3802`
//!      (observing S-CPU open bus and `STAT.2` clearing to `$80`), and repeats
//!      over a 16-byte sequence including overwrite-before-read cases.
//! 3. **Host address mirroring and side-effect-free peek
//!    (`st018_mirror_and_peek`)**:
//!    - Verify `$00:3800`, `$00:3801`, `$3F:38F8`, `$80:3800`, and `$BF:3801`
//!      all alias the ARM-to-SNES read port, and `$3806`/`$3807` return S-CPU
//!      open bus without mutating `STAT`.
//!    - Perform debugger `peek` on `$3800`, `$3802`, `$3804`, and ARM
//!      `$4000_0010`: confirm zero flag clears and zero ARM cycle advancement.
//! 4. **ARM memory map, mirroring, and misaligned access
//!    (`st018_arm_memory_map`)**:
//!    - Synthetic `ARMv3` program verifies little-endian byte and word reads in
//!      program ROM (`$0000_0000` mirrored at `$0002_0000`), byte and word
//!      reads in data ROM (`$A000_0000` mirrored at `$A000_8000`), byte and
//!      word reads/writes in 16 KiB work RAM (`$E000_0000` mirrored at
//!      `$E000_4000`), ignored writes to ROM windows, `0` reads on unmapped
//!      windows (`$2000_0000`, `$6000_0000`, `$8000_0000`, `$C000_0000`),
//!      aligned `STR` at `addr + 2` (writing `addr & !3`), and unaligned word
//!      `LDR` right-rotation, reporting a 32-bit CRC over `$3800`.
//! 5. **Reset hold/release and console soft-reset recovery
//!    (`st018_reset_semantics`)**:
//!    - S-CPU writes `$01` to `$3804`: confirm `STAT.7` drops to `0` and an
//!      ARM counter in `$E000_0000` stops incrementing while reset is held.
//!    - S-CPU writes `$00` to `$3804`: confirm `STAT.7` returns to `1`, ARM
//!      restarts from `$0000_0000` in `SVC32` (`I = 1, F = 1`), and work RAM
//!      survives `$3804` reset.
//!    - Trigger SNES console `/RESET` after running several frames: confirm
//!      ST018 re-anchors cleanly to the new master-clock epoch and completes a
//!      subsequent mailbox exchange (regression guard against Mesen2's empty
//!      `St018::Reset()` clock-skew stall).
//! 6. **`ARMv3` ISA profile conformance (`st018_armv3_profile`)**:
//!    - Verify `crates/top-arm` in `ARMv3` little-endian configuration passes
//!      the filtered 16-file `SingleStepTests/arm7tdmi` cross-check subset
//!      listed in `crates/top-arm/src/armv3.rs` note 14, traps `BX`,
//!      `LDRH`/`STRH`/`LDRSB`/`LDRSH`, `UMULL`/`UMLAL`/`SMULL`/`SMLAL`, and
//!      coprocessor opcodes to `$0000_0004` (`UND32`), rejects `Mode::System`
//!      (`0x1F`), keeps `CPSR[5] == 0`, and charges 2-bit Booth `1S + mI`
//!      (`1 <= m <= 16`) for `MUL`/`MLA`.
//! 7. **Conservative sync and savestate round-trip
//!    (`st018_sync_and_savestate`)**:
//!    - Execute an interleaved S-CPU/ARM handshake stream, snapshot and
//!      restore state mid-exchange (with `STAT.0`, `STAT.2`, and `STAT.3`
//!      variously set and ARM mid-loop in `$E000_0000`), and verify identical
//!      post-restore mailbox bytes, status history, and final ARM/S-CPU state
//!      hash against an uninterrupted reference run.

use alloc::boxed::Box;
use top_arm::{
    Bus, Cycle, Dir, Kind, Lines, Size,
    armv3::{Arm60, Arm60Config, Arm60State},
};
use top_bus::Master;
pub(in crate::snes) use top_cart::snes::St018FirmwareError;
use top_cart::snes::{St018FirmwareSpec, VerifiedSt018Firmware};
use top_state::{MemBlock, MemClass, MemId, Pod, Stateful};

use crate::snes::machine::{offset, system_bank};

const MASTER: top_bus::MasterId = 0;
const CONFIG: Arm60Config = Arm60Config::st018(MASTER);
const RAM_BYTES: usize = 0x4000;
const ARM_TO_CPU: u8 = 0x01;
const SIGNAL: u8 = 0x04;
const CPU_TO_ARM: u8 = 0x08;
const READY: u8 = 0x80;

const RAM_ID: MemId = MemId {
    path: [0; 4],
    key: 26,
};

/// ARM continuation, bridge latches and the next console master cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(in crate::snes) struct St018Scalars {
    #[id(1)]
    pub(in crate::snes) arm: Arm60State,
    #[id(2)]
    pub(in crate::snes) next_cycle: u64,
    #[id(3)]
    held: bool,
    #[id(4)]
    flags: u8,
    #[id(5)]
    cpu_to_arm: u8,
    #[id(6)]
    arm_to_cpu: u8,
}

impl Default for St018Scalars {
    fn default() -> Self {
        Self::cold(0)
    }
}

impl St018Scalars {
    #[must_use]
    pub(in crate::snes) const fn cold(master: u64) -> Self {
        Self {
            arm: Arm60::power_on(CONFIG),
            next_cycle: master,
            held: false,
            flags: 0,
            cpu_to_arm: 0,
            arm_to_cpu: 0,
        }
    }

    #[must_use]
    pub(in crate::snes) fn valid(&self, master: u64) -> bool {
        // A whole instruction may cross the cut. Allow a 16-register transfer
        // or a full Booth multiply, plus the initial/branch refill.
        (master.saturating_sub(1)..=master.saturating_add(20)).contains(&self.next_cycle)
            && self.arm.cpsr & 0x10 != 0
            && self.flags & !(ARM_TO_CPU | SIGNAL | CPU_TO_ARM) == 0
            && Arm60::from_st018_state(MASTER, self.arm).now() <= self.next_cycle
            && Arm60::validate(&self.arm, &CONFIG).is_ok()
            && self.pc().is_some()
    }

    #[must_use]
    pub(in crate::snes) const fn pc(&self) -> Option<u32> {
        Arm60::from_st018_state(MASTER, self.arm).synchronous_pc()
    }

    #[must_use]
    pub(in crate::snes) fn prefetched_opcode(&self, address: u32) -> Option<u32> {
        let arm = Arm60::from_st018_state(MASTER, self.arm);
        if arm.synchronous_pc() == Some(address) {
            arm.synchronous_opcode()
        } else {
            None
        }
    }

    #[must_use]
    pub(in crate::snes) fn runnable(&mut self, target: u64) -> bool {
        if self.held {
            self.next_cycle = self.next_cycle.max(target);
        }
        self.next_cycle < target
    }

    const fn status(&self) -> u8 {
        self.flags | if self.held { 0 } else { READY }
    }

    #[must_use]
    pub(in crate::snes) const fn peek_host(&self, reg: u16, mdr: u8) -> u8 {
        match reg & 6 {
            0 => self.arm_to_cpu,
            4 => self.status(),
            _ => mdr,
        }
    }

    #[must_use]
    pub(in crate::snes) fn read_host(&mut self, reg: u16, mdr: u8) -> u8 {
        let data = self.peek_host(reg, mdr);
        match reg & 6 {
            0 => self.flags &= !ARM_TO_CPU,
            2 => self.flags &= !SIGNAL,
            _ => {}
        }
        data
    }

    pub(in crate::snes) fn write_host(&mut self, reg: u16, data: u8) {
        match reg & 6 {
            2 => {
                self.cpu_to_arm = data;
                self.flags |= CPU_TO_ARM;
            }
            4 => {
                if self.held && data == 0 {
                    self.arm = Arm60::power_on(CONFIG);
                }
                self.held = data != 0;
            }
            _ => {}
        }
    }
}

#[must_use]
pub(in crate::snes) fn is_host_window(address: u32) -> bool {
    system_bank(address) && offset(address) & 0xff00 == 0x3800
}

pub(in crate::snes) struct St018 {
    pub(in crate::snes) ram: MemBlock,
    pub(in crate::snes) program: Box<[u8]>,
    pub(in crate::snes) data: Box<[u8]>,
    pub(in crate::snes) identity: St018FirmwareSpec,
}

impl St018 {
    #[must_use]
    pub(in crate::snes) fn new(firmware: VerifiedSt018Firmware) -> Self {
        let (program, data, identity) = firmware.into_parts();
        Self {
            ram: MemBlock::new(RAM_ID, MemClass::Volatile, RAM_BYTES),
            program,
            data,
            identity,
        }
    }

    pub(in crate::snes) fn step(&mut self, s: &mut St018Scalars) {
        let mut arm = Arm60::from_st018_state(MASTER, s.arm);
        let before = arm.now();
        arm.step_bus(&mut ArmBus { chip: self, s }, Lines::default());
        s.next_cycle = s.next_cycle.saturating_add(arm.now() - before);
        s.arm = *arm.state();
    }

    #[must_use]
    pub(in crate::snes) fn peek(&self, s: &St018Scalars, address: u32, size: Size) -> u32 {
        match address >> 28 {
            0x0 => read_mirrored(&self.program, address, size),
            0x4 => match address & 0x3f {
                0x10 => u32::from(s.cpu_to_arm),
                0x20 => u32::from(s.status()),
                _ => 0,
            },
            0xa => read_mirrored(&self.data, address, size),
            0xe => read_mirrored(self.ram.bytes(), address, size),
            _ => 0,
        }
    }
}

fn read_mirrored(bytes: &[u8], address: u32, size: Size) -> u32 {
    // All three memories have nonzero power-of-two extents of at least four
    // bytes. Address alignment ensures multi-byte accesses never straddle.
    let width = usize::from(size as u8);
    let at = usize::try_from(address & 0x1_ffff).unwrap_or_default() & (bytes.len() - 1);
    let start = at & !(width - 1);
    let mut word = [0; 4];
    word[..width].copy_from_slice(&bytes[start..start + width]);
    u32::from_le_bytes(word)
}

struct ArmBus<'a> {
    chip: &'a mut St018,
    s: &'a mut St018Scalars,
}

impl Bus for ArmBus<'_> {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        if cycle.kind == Kind::I {
            return 0;
        }
        let width = usize::from(cycle.size as u8);
        let address = cycle.address & !(u32::from(cycle.size as u8) - 1);
        let io = address >> 28 == 4;
        let port = address & 0x3f;
        match cycle.dir {
            Dir::Read => {
                let value = self.chip.peek(self.s, address, cycle.size);
                if io && port == 0x10 {
                    self.s.flags &= !CPU_TO_ARM;
                }
                value
            }
            Dir::Write => {
                let bytes = value.to_le_bytes();
                if io {
                    match port {
                        0 => {
                            self.s.arm_to_cpu = bytes[0];
                            self.s.flags |= ARM_TO_CPU;
                        }
                        0x10 => self.s.flags |= SIGNAL,
                        _ => {}
                    }
                } else if address >> 28 == 0xe {
                    let at = usize::from(u16::try_from(address & 0x3fff).unwrap_or_default());
                    let _ = self.chip.ram.write(at, &bytes[..width]);
                }
                0
            }
        }
    }
}
