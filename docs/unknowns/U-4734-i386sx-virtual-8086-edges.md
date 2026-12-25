---
system: marty
component: "CPU"
question: "What does an 80386SX push when a 16-bit interrupt gate leaves virtual 8086 mode, and does it allow a port whose permission bit is in the last byte of the task state segment?"
impact: low
impact_note: "visible only to a system program that ignores two warnings of the data sheet"
filed_from: "[top-i386](../../crates/top-i386/src/execute/gate.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4734 — edges of virtual 8086 mode

**Question** — What does an 80386SX push when a 16-bit interrupt gate leaves virtual 8086 mode, and does it allow a port whose permission bit is in the last byte of the task state segment?

**Why it matters** — The first decides the frame that a 16-bit handler finds. The second decides whether an access to one of eight ports faults when the bitmap has no byte of ones behind it.

**What the references say** — The SX data sheet (240187-008, section 4.5) wants 32-bit gates out of virtual 8086 mode, because a 16-bit one saves only the low half of the flags and loses `VM`. It does not say what happens to the data segments. It also wants a byte of ones behind the bitmap and inside the limit, without a reason, and calls ports outside the map refused. The 80386 Programmer's Reference Manual (1986, section 8.3.2) does not ask for that byte: in its example a limit of the map base plus 31 maps the first 256 ports, the last byte included.

**How it could be settled** — A test program on an 80386SX that takes an interrupt out of virtual 8086 mode through a 16-bit gate and dumps the frame, and that reads a port whose permission bit is clear in the last byte inside the limit.

**Current implementation choice** — A 16-bit gate pushes the same nine values as a 32-bit one, each in 16 bits, and makes the data segments null. The processor reads two bytes of the bitmap for every access, and refuses the port if either is outside the limit. A map with its byte of ones works the same under both descriptions.
