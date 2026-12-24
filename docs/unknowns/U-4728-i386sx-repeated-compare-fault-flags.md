---
system: marty
component: "CPU"
question: "Which flags does the 80386SX leave when a repeated CMPS or SCAS faults after at least one element, and does it read a repeated instruction again between elements?"
impact: low
impact_note: "only a fault or self-modifying code inside a repeated string instruction can show it"
filed_from: "[top-i386](../../crates/top-i386/src/execute/strings.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4728 — repeated string instructions that fault or overwrite themselves

**Question** — Which flags does the 80386SX leave when a repeated `CMPS` or `SCAS` faults after at least one element, and does it read a repeated instruction again between elements?

**Why it matters** — A handler that inspects the saved flags sees the first. Code that fills memory over its own `REP STOS` sees the second.

**What the references say** — The Programmer's Reference Manual (`REP`) says that the count and the index registers describe the remaining work after a fault, and nothing about the flags. It does not say when the instruction bytes are read again. On a 386EX (`single-source (SingleStepTests)`) the flags of the last complete element stay, and an instruction that overwrites itself goes on with the bytes that the processor had already fetched.

**How it could be settled** — On an 80386SX: a `REPNE SCASW` whose second element crosses the segment limit, with a handler that stores the flags; and a `REP STOSB` that starts at its own address.

**Current implementation choice** — The flags of the last complete element stay, as on the 386EX. Each element fetches and decodes the instruction again, so an instruction that overwrites itself changes at once, unlike on the 386EX. The prefetch queue will change this.
