---
system: tdo
component: "Register and memory protection"
question: "How do revision, reset, privilege and access width change MADAM register or fence behavior? (Cold-boot contract settled: `MADAMREV` writes ignored, `MSYSBits` 32-bit R/W drives RAM/fences, `STATUS` bit 0 W0C and `[7:4]` read-only; revision/MMU probes open.)"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1025 — Revision-specific MADAM register, fence and MMU decode

- **Question** — How do revision, reset, privilege and access width change MADAM register or fence behavior?
- **Why it matters** — Boot-time memory detection, cold-boot diagnostic writes, and guest data-abort handling depend on which accesses modify state, which drive data, and which fault.
- **What the references say** — `Opera Hardware Addresses` §§2.1–2.2 (pp. 6–16) distinguishes Green and Preen, specifies `MADAMREV` (`0x0000`) as read-only with harmless diagnostic writes, defines `MSYSBits` (`0x0004`) as R/W (preserved across soft reset) and `STATUS` (`0x0028`) with write-0-to-clear bit 0 and read-only CEL status `[7:4]`, and scales RAM fences to live `DRAMSIZE`/`VRAMSIZE` (`official`). MAME (`src/mame/misc/3do_madam.cpp:62–63,123–166,167–456`) leaves `MADAMREV` unmodified on write, models a writable `MSYSBits` driving dynamic RAM decode, and exposes generic MMU storage. Opera (`libopera/opera_madam.c:884–896,1047–1053,1054–1140`) leaves `MADAMREV` unmodified on write, treats `MSYSBits` as read-only, returns live CEL state for `STATUS`, and has minimal decode enforcement. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Probe aligned word read/write and reset state on Green, Preen and Anvil, then exercise supervisor/user writes on either side of a fence boundary. Record `MSYSBits` spare bits, MMIO `0x040`/`0x044`, and the abort latches.
- **Current implementation choice** — Use the documented Green word map: supervisor writes to `MADAMREV` (`0x0000`) are diagnostic strobes that never overwrite the ASIC ID (`official` + `consensus`); `MSYSBits` (`0x0004`) is full 32-bit R/W (preserved across soft reset) with `[6:0]` dynamically driving RAM decode and protection fences (`U-1001`); `STATUS` (`0x0028`) clears bit 0 (`DIAGRESBIT`) on write-0 while keeping `[7:4]` read-only live CEL status. Revision-specific spare bits, MMU translation, and Anvil differences remain open.

The documented fence geometries cover the legal RAM sizes. The bit
assignment for reserved `MSYSBits` encodings that clamp DRAM to 9–13 MiB
has no settled rule. With protection enabled, the core leaves user writes
to those DRAM layouts fenced pending a measurement.
