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

**What the references say** — The Programmer's Reference Manual, section 10.1, defines the low bits and PG and leaves the others undefined. Geartowns starts them as ones (`7FFFFFF0h`), `single-source (Geartowns)`; it gives no measurement.

**How it could be settled** — Read CR0 with `SMSW` and `MOV` as the first instructions of a boot disc on a real console, and publish the run log.

**Current implementation choice** — They start at zero.
