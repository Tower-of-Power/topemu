// SPDX-License-Identifier: MPL-2.0
//! NXP LPC2101/2102/2103 (ARM7TDMI-S microcontroller) as used by the Atari 2600 Harmony
//! and Melody cartridges: memory map, flash wait states, the memory accelerator module
//! (MAM), SRAM and the timers that cartridge code reads.
//!
//! **A2600-specific.** Nothing here belongs to the shared ARM core ([`crate::armv4t`]).
//!
//! # Used in
//!
//! - Harmony and Melody cartridges: LPC2103 (32 KiB flash, 8 KiB SRAM) \[5]\[6]\[8].
//!   Stella groups LPC2101/2/3 as one "Harmony" class \[1]. CDFJ+ images larger than 32 KiB
//!   need an LPC213x-class part (64 to 512 KiB flash, 16 or 32 KiB SRAM); that part is only
//!   a placeholder in the references (U-1472).
//! - Not covered: the 2600 development cartridge (LPC2104/5/6, two flash banks, 60 MHz),
//!   Harmony Encore, `PlusCart` (STM32, Cortex-M).
//!
//! # Overview
//!
//! The chip holds the cartridge's whole program in on-chip flash, which the 6507 cannot
//! address. The ARM reads flash through the MAM, writes SRAM, and drives the 6507 bus
//! through GPIO ([`crate::harmony`]). Cartridge code only needs three things from the `SoC`:
//! the flash/SRAM map, a cycle cost per access, and a few peripheral registers (MAM
//! control, a free-running timer, the APB divider).
//!
//! # Address map
//!
//! ```text
//! 0x0000_0000 - 0x0000_7FFF   flash (LPC2103: 32 KiB; LPC2102 16, LPC2101 8)        \[8]\[6]
//! 0x4000_0000 - 0x4000_1FFF   SRAM, 8 KiB (LPC2102 4, LPC2101 2)                    \[8]\[6]
//! 0xE000_4000 - 0xE000_407F   timer 0 (TCR +0x04, TC +0x08)                         \[1]\[6]
//! 0xE000_8000 - 0xE000_807F   timer 1 (T1TCR 0xE000_8004, T1TC 0xE000_8008)         \[1]\[2]\[6]
//! 0xE002_C000 - 0xE002_C007   pin connect block
//! 0xE01F_C000                 MAMCR      0xE01F_C004  MAMTIM                        \[1]\[2]\[6]
//! 0xE01F_C080 - 0xE01F_C08F   PLL
//! 0xE01F_C100                 APBDIV                                                \[1]\[2]\[6]
//! 0xE01F_C1A0                 SCS
//! 0x3FFF_C000 - 0x3FFF_C01F   fast GPIO (the bus pins of the cartridge)             \[6]
//! 0xFFFF_F000 - 0xFFFF_FFFF   vectored interrupt controller
//! ```
//!
//! Only the rows with a citation among \[1]\[2] are touched by cartridge code in the
//! references; the others are the `SoC`'s own, implemented in MAME's `lpc210x` device
//! \[6] (single-source, `lpc210x.cpp:23-43`) and needed only if the resident driver is
//! ever executed (U-1461).
//!
//! # MAM registers
//!
//! ```text
//! 0xE01F_C000  MAMCR   0 = disabled, 1 = partially enabled, 2 = fully enabled
//! 0xE01F_C004  MAMTIM  flash access time in processor clocks (1 to 7); writable only while
//!                      MAMCR = 0; set before MAMCR
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Costs in core clocks.** One core clock is one ARM cycle at the chip's clock. SRAM
//!    and peripherals cost 1. A flash access costs **FC** clocks, 4 at 70 MHz and 3 at
//!    60 MHz (the flash access time is about 50 ns: FC is its length rounded up to whole
//!    clocks) \[1]\[2] (consensus: Stella's table `Thumbulator.hxx:205-212`; Gopher2600
//!    derives 50 ns and 10 ns per region, `architecture.go:154-161`, `arm.go:489-511`).
//!    The NXP errata asks for MAMTIM 3 above 40 MHz \[3] (official), which suggests FC = 3;
//!    the references use 4 and no hardware measurement settles it (U-1471).
//! 2. **Chip clock.** Both references use a fixed **70 MHz** for Harmony and Melody and
//!    ignore the PLL: Stella reads it from a table or detects it from a machine-code
//!    pattern in the driver (a 60 MHz pattern selects the 60 MHz row), Gopher2600 from a
//!    preference \[1]\[2] (consensus on 70 MHz, `Thumbulator.cxx:2924-2948`). The contract
//!    is 70,000,000 Hz with no PLL (U-1472).
//! 3. **MAM buffers.** Three buffers of **128 bits (16 bytes)**: instruction prefetch,
//!    branch trail, and data \[3] (official, errata sheet section 3.3). A line is
//!    16-byte aligned. The three modes \[3]\[2] (official for existence \[3], behaviour
//!    recalled from \[4]):
//!    - mode 0: every flash access costs FC;
//!    - mode 1: only sequential instruction fetches may hit; data and non-sequential
//!      fetches cost FC;
//!    - mode 2: instruction fetches (sequential and branch targets) and data reads may hit
//!      their buffer.
//!
//!    A hit costs 1 clock. Stella follows exactly this mode split (`Thumbulator.cxx:3142-3227`,
//!    S cycles: mode 0, or mode 1 for data, always FC; N cycles: below mode 2 always FC)
//!    and Gopher2600 too (`cycles_arm7tdmi.go:27-127`) (consensus on the split).
//! 4. **Buffer line size and hit rule.** Gopher2600 aligns lines to 16 bytes
//!    (`cycles.go:86-90`, matching the official 128 bits). Stella's code comment says
//!    "128-bit address line" but masks the address with 0x7F, which is **128 bytes**
//!    (`Thumbulator.cxx:2983,3023`): its buffers are eight times larger and hit
//!    far more often \[1]\[2] (divergence; the manual and Gopher2600 agree, so the
//!    contract is **16 bytes**; single-source (Gopher2600), supported by the recalled manual; U-1470).
//! 5. **Next-line prefetch.** The prefetch buffer fetches the following line while the
//!    current one is consumed, so sequential instruction fetches normally hit; a data
//!    access interrupts the prefetch and the next sequential fetch pays FC
//!    \[2] (single-source, `cycles.go:92-124`, `cycles_arm7tdmi.go:27-44`; recalled from
//!    the manual and plausible, not verified). Stella for a single-bank part does **not**
//!    model a speculative next line: every new line fetched costs FC even when
//!    sequential (`Thumbulator.cxx:2978-3010`). It models next-line prefetch only for the
//!    dual-bank LPC2104/5/6. The contract follows Gopher2600 here (U-1471).
//! 6. **Integer arithmetic.** Stella charges whole clocks. Gopher2600 uses fractional
//!    clocks for back-to-back N cycles (1.3 flash, 1.8 RAM) and for the final result
//!    ("cycle regulator") \[2] (single-source, `cycles_arm7tdmi.go:84-100`,
//!    `arm.go:513-514,1050`). `top-core` forbids floating point, so the contract uses
//!    whole clocks (Stella's model) and the totals feed [`crate::harmony`] as integers.
//! 7. **Flash window and driver area.** Flash holds, from address 0: the resident driver
//!    (ARM state, 2 KiB for CDF family, 3 KiB for DPC+), the custom ARM code, and
//!    program or data. Stella refuses reads and fetches below 0x750 (CDF family) or 0xC00
//!    (DPC+) as "invalid ROM" because it does not execute the driver; Gopher2600 treats
//!    accesses below 0x751 as null accesses (faults, `architecture.go:188`) \[1]\[2]
//!    (both place the boundary in the driver area just below the custom code base, not on
//!    the exact value: 0x750 is the lowest helper entry of the CDF driver, custom code starts
//!    at 0x800 or 0xC00; U-1475).
//! 8. **SRAM.** 8 KiB, zero cycle penalty. Stella additionally write-protects the driver's
//!    part of SRAM (DPC+ 0x28..0xBFF, CDF family driver area except the stream tables) and
//!    faults on a write there; Gopher2600 faults on out-of-range accesses only
//!    \[1]\[2] (`Thumbulator.cxx:581-616`). The protection is a developer aid, not
//!    hardware, and is not part of the contract.
//! 9. **SRAM hazard (errata MAM.1).** Running from flash with the MAM off or partial, a
//!    write to SRAM followed immediately by a read of the same location returns corrupt
//!    data (for example a stack push then pop). NXP's remedy is to set MAMTIM and
//!    MAMCR = 2 before any RAM access \[3] (official, errata sheet section 3.2). Neither
//!    reference models it (U-1473).
//! 10. **MAM mode 2 failure (errata MAM.2).** In mode 2, code execution from flash can fail
//!     depending on the code and its position in flash; the remedy is mode 1 \[3]
//!     (official, errata sheet section 3.3). The references start in different modes.
//!     Gopher2600 follows the driver and, for Harmony, begins in mode 1 (partial) because of
//!     that erratum; its CDFJ+ driver selects mode 2 \[2] (`architecture.go:179`,
//!     `cdf/version.go:158`, `mam.go:66-75`). Stella's developer settings start the chip as an
//!     LPC2103 in mode 2, and without them it counts nothing (its mode variable starts at 0)
//!     \[1] (`Settings.cxx:353-354`, `CartARM.cxx:38-54`, `Thumbulator.hxx:265`). In both,
//!     a write to MAMCR by the cartridge code changes the mode (Stella
//!     `Thumbulator.cxx:404-410,509-514`). The contract is **mode 2** until the program writes
//!     MAMCR (Stella developer default: reference emulator), recorded as a divergence
//!     (U-1471).
//! 11. **Timer 1 and timer 0.** Cartridge code reads **T1TC** (and T0TC in Stella) to
//!     measure elapsed time; custom code uses it to tell NTSC, PAL and SECAM apart
//!     \[1] (`Thumbulator.hxx:279`). T1TCR bit 0 enables counting. The counter value is the
//!     sum of: ARM clocks elapsed in earlier runs of ARM code (6507 cycles since the last run
//!     times the ARM-to-6507 clock ratio), ARM clocks in this run, and any written base
//!     \[1]\[2] (consensus, `Thumbulator.cxx:231-246,729-745`; Gopher2600 steps its timer
//!     models every 6507 cycle and every ARM instruction, `arm.go:566-587`,
//!     `timer/T1.go`). The timer counts peripheral clocks; PCLK equals CCLK divided by the
//!     APB divider (reset value: one quarter), but both references run it at CCLK
//!     (`architecture.go:197-205`) (U-1474).
//! 12. **APBDIV read.** Stella treats a **read of APBDIV (`0xE01F_C100`)** as the moment cycle
//!     counting begins when developer settings left it off (`Thumbulator.cxx:759-761`);
//!     this is a Stella debugging hook with no hardware meaning.
//! 13. **Illegal addresses.** Reads outside flash, SRAM and the peripheral windows fault in
//!     Stella and return a constant (0 for Harmony) in Gopher2600
//!     (`architecture.go:189-194`). On the chip an unmapped access is a data abort
//!     (U-1462).
//!
//! # Known unknowns
//!
//! - U-1470: MAM line size and how hits are decided (16 bytes vs Stella's 128-byte mask).
//! - U-1471: MAMTIM and FC at 70 MHz, default MAM mode, next-line prefetch.
//! - U-1472: the clock actually used on Harmony, Melody and the larger-flash parts.
//! - U-1473: the SRAM write-then-read hazard of the errata.
//! - U-1474: timer registers beyond TC/TCR, PCLK divider, and the timer's role in TV-standard
//!   detection.
//! - U-1475: flash and driver-area boundaries as seen by cartridge code.
//!
//! # References
//!
//! 1. Stella `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `src/emucore/Thumbulator.cxx` and
//!    `Thumbulator.hxx`, `CartARM.cxx`.
//! 2. Gopher2600 `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`,
//!    `hardware/memory/cartridge/arm/`.
//! 3. NXP, *LPC2103 errata sheet*, rev. 2, 1 March 2011, sections 3.2 (MAM.1) and 3.3
//!    (MAM.2), <https://www.nxp.com/docs/en/errata/ES_LPC2103.pdf> (opened; official).
//! 4. NXP, *UM10161 LPC2101/02/03 User Manual* (MAM chapter 3, APB divider chapter 12).
//!    Not opened (the available copy was truncated). Cited by Gopher2600 `doc.go:15-32`
//!    and `cycles.go:76-90`.
//! 5. MAME `c94e98df8fa5e863db1cd7eca379200a96936d6a`, `src/devices/bus/vcs/harmony_melody.cpp`
//!    (LPC2103 at 70 MHz, 32 KiB flash copied from the cartridge image).
//! 6. MAME same revision, `src/devices/cpu/arm7/lpc210x.cpp:23-43` (address map).
//! 7. ARM7TDMI-S: see [`crate::armv4t`].
//! 8. Part sizes: UM10161, recalled and consistent with \[6].
