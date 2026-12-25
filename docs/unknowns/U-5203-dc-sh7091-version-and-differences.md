---
system: dc
component: "SH7091 processor"
question: "Which value does the processor version register of the SH7091 return, and does the part differ functionally from the SH7750 the manuals describe?"
impact: medium
impact_note: "boot ROM and system software probes; choice of manual revision for the core"
filed_from: "[SH-4 core](../../crates/top-sh7750/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5203 — SH7091 version register and differences from the SH7750

- **Question** — The console processor is marked SH7091. (a) What do PVR at `0xFF000030` and any related version registers read? (b) Is the part functionally an SH7750, an SH7750S, or something between (cache organisation, extra standby modes, the FSCA and FSRRA instructions, the double-precision FSQRT fix history)? (c) Which on-chip modules are bonded out and usable on the console board?
- **Why it matters** — The core must be written against one manual revision. System software reads the version register; a wrong value can select a wrong code path. The cache size decides how the operand-cache RAM mode maps.
- **What the references say** — The SH7750 Series Hardware Manual covers SH7750, SH7750S and SH7750R and lists their version register values; it does not mention the SH7091 (*official*, high). Dreamcast hardware wikis describe the SH7091 as an SH7750-family SH-4 at 200 MHz with the 8 KiB + 16 KiB caches of the original SH7750 and quote a version register value (*inferred*, medium; the quoted value is not repeated here until a second documentation source agrees). A public SH instruction summary (shared-ptr.com) lists FSCA and FSRRA for the SH-4A only, while Dreamcast homebrew libraries use both on the console (*inferred*, medium), so the SH7091 has instructions that the general SH-4 tables do not list.
- **How it could be settled** — A hardware test program that prints PVR and the neighbouring words, sizes the caches through the address arrays, and executes FSCA, FSRRA and the standby entries; or Sega developer documentation that states the base part.
- **Current implementation choice** — The crate follows the original SH7750 (8 KiB instruction cache, 16 KiB operand cache) and includes FSCA and FSRRA in the decode table. `peripherals::ccn::PVR` names the address; no read value is defined.
