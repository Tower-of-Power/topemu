---
system: snes
component: "ST018 ARMv3 core"
question: "Which ARM6-family silicon profile does ST018 implement (2-bit Booth vs 8-bit multiply, MULL/MLAL, coprocessors, unaligned LDR/STR, PROG32/DATA32/LATEABT)?"
impact: medium
impact_note: "governs ARM cycle timing, unaligned access behaviour, and shared `top-arm` parameterization."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3055 — ST018 ARMv3 silicon profile, multiplier timing, unaligned access, and unallocated opcodes

- System — `snes`
- Impact — medium
- Source keys and contract — [ST018 specification](../../crates/top-core/src/snes/chips/st018.rs), S-SNES-ST018 #920, M-SNES epic #651, cross-ref [U-1022](U-1022-arm60-mode26-and-st018-pin-strapping.md)

## Question

Which exact ARM6-family (`ARMv3`) macrocell is integrated inside the Seta ST018 (`D6984`) ASIC — specifically:
1. Does its multiplier implement the ARM60 2-bit Booth schedule (`1S + mI`, `1 <= m <= 16`, no extra `+1I` on `MLA`, all-zero early exit only) or a faster ARM7M/ARM7TDMI 8-bit multiplier?
2. Do 64-bit long multiplies (`UMULL`/`UMLAL`/`SMULL`/`SMLAL`), `ARMv4` halfword/signed loads, `System` mode (`M = 11111`), or internal coprocessors (`CP14`/`CP15`) exist or trap as Undefined?
3. Does a misaligned word `LDR`/`SWP` rotate right by `8 * (addr & 3)` and does a misaligned word `STR` write to `addr & !3` on silicon (relevant to the firmware's known misaligned `STR` at `+2`)?
4. How are `PROG32`, `DATA32`, and `LATEABT` strapped internally (extending U-1022)?

## Why it matters

Reference emulators diverge significantly on the ARM core profile underneath ST018, and the choice determines both exact cycle timing and how `crates/top-arm` parameterizes its shared `ARMv3` core for 3DO ARM60 and SNES ST018.

## What the references say

- Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`, `Core/SNES/Coprocessors/ST018/ArmV3Cpu.cpp:25-83,404-556,826-839`, `St018.cpp:175-192`): models a custom GBA-derived `ArmV3Cpu` that disables Thumb and halfword transfers, forces `M[4] = 1`, includes `System` mode and `UMULL`/`UMLAL`/`SMULL`/`SMLAL`, uses GBA 8-bit multiplier timing (`1..=4` + `+1I` on `MLA`), and omits unaligned word `LDR` rotation (`single-source (Mesen2)`).
- ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/sfc/coprocessor/armdsp/armdsp.hpp:1-8`, `armdsp.cpp:35-38`, `ares/component/processor/arm7tdmi/memory.cpp:12-32`) and bsnes v115 (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`, `bsnes/sfc/coprocessor/armdsp/armdsp.hpp:1-8`, `armdsp.cpp:35-38`): inherit `ARM7TDMI`, force `CPSR.T = 0` each instruction, and apply standard ARM word `LDR` right-rotation (`consensus` between ares and bsnes v115; same codebase lineage).
- MAME 0.289 (`src/devices/bus/snes/st018.cpp:104`): instantiates `ARM7` with an explicit `TODO: ARMv3` note (`single-source (MAME)`).
- nocash `fullsnes` ("SNES Cart Seta ST018"): observes that the retail firmware uses ARMv3 32-bit PC and `CPSR` without `ARMv4` instructions (`BX`, `LDRH`, `Thumb`, `System` mode), notes a firmware misaligned `STR` bug expecting word alignment (`addr & !3`), and leaves multiplier/coprocessor extensions unknown (`single-source (fullsnes)`).
- Zarlink `ARM60 Data Sheet` (`DS3553` Issue 4.2, cited in `crates/top-arm/src/armv3.rs` notes 1–2, 11): defines architectural `ARMv3` as 2-bit Booth `1S + mI` (`1..=16`), no `Thumb`/`BX`/`LDRH`/`MULL`/`System` mode, and standard `LDR`/`SWP` right-rotation (`official` for ARM60, unverified for ST018 silicon).

## How it could be settled

Use the ST018 firmware's RAM-write command (`$A5`, documented by nocash) on a real `SHVC-1DE3B-01` cartridge to upload tiny ARM probes that time `MUL`/`MLA` across `Rs` bit widths, test `UMULL`/`LDRH`/`MRC`/`MRS`/`MSR` traps, probe `LDR`/`STR` at `+1`/`+2`/`+3`, and test `M[4] = 0` 26-bit mode entry.

## Current implementation choice

Use `crates/top-arm` parameterized to the architectural little-endian `ARMv3` profile (`BIGEND = 0`, `PROG32 = 1`, `DATA32 = 1`, `T = 0`, no Thumb/`BX`/`LDRH`/`MULL`/`System` mode, 2-bit Booth `1S + mI` multiplier, standard `LDR`/`SWP` right-rotation and aligned `STR`), documenting the Mesen2 `ArmV3Cpu` divergences (`MULL`, 8-bit multiplier cycles, no `LDR` rotation) as differential-oracle comparison notes until hardware probes settle them.
