---
system: marty
component: "CPU"
question: "What do the undefined bits of CR0 read after a reset of the 80386SX?"
impact: low
impact_note: "visible only to software that prints or tests the raw register"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4719 — undefined CR0 bits at reset

**Question** — What do the undefined bits of CR0 read after a reset of the 80386SX?

**Why it matters** — Only software that prints or tests the raw register can see it.

**What the references say** — The Intel386 SX data sheet (240187-008, table 2.8) gives `uuuuuu10H`: the low byte is `10h`, with ET set, and the rest is undefined. Geartowns starts them as ones (`7FFFFFF0h`), `single-source (Geartowns)`; it gives no measurement.

**How it could be settled** — Read CR0 with `MOV` in code at the reset vector of a board with this processor, before any firmware writes it, and publish the run log. A boot disc runs too late.

**Current implementation choice** — The low byte is `10h`; the undefined bits start at zero.
