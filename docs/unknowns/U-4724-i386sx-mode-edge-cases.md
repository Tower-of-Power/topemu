---
system: marty
component: "CPU"
question: "Does the 80386SX keep the interrupt flag when a trap gate leaves virtual 8086 mode, and does it keep address bit 20 when a real-mode address passes 1 MiB?"
impact: medium
impact_note: "the interrupt flag decides whether a monitor can be interrupted; bit 20 decides what real-mode code reads above 1 MiB"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4724 — trap gates from virtual 8086 mode, and address bit 20

**Question** — Does the 80386SX keep the interrupt flag when a trap gate leaves virtual 8086 mode, and does it keep address bit 20 when a real-mode address passes 1 MiB?

**Why it matters** — The first decides whether a virtual 8086 monitor can be interrupted at its entry. The second decides what real-mode code reads above 1 MiB.

**What the references say** — The Programmer's Reference Manual clears the flag for interrupt gates only (p. 17-71) and keeps the carry in bit 20 (p. 14-1). The SX data sheet (240187-008) clears the flag for both gate types (p. 38) and describes a 20-bit address (p. 22).

**How it could be settled** — A test program on an 80386SX whose board does not mask address line 20.

**Current implementation choice** — Both follow the manual: a trap gate keeps the flag, and the address is not cut at 1 MiB.
